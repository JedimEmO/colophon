//! A minimal OAuth 2.1 authorization server implementing the **MCP
//! Authorization** spec, so MCP clients (e.g. Claude Code) connect to `/mcp`
//! with a browser login instead of a hand-pasted JWT.
//!
//! It does not authenticate users itself — it **bridges to the existing GitHub
//! login**: `/oauth/authorize` redirects to GitHub, and the shared
//! `/auth/callback` (see [`crate::auth_routes`]) mints the normal CMS JWT and
//! hands back an authorization code via [`OAuthState::issue_code`]. The token
//! endpoint then returns that JWT as the access token — so everything downstream
//! of `/mcp` (the `CmsAuthProvider` → `JwtAuthProvider` chain) is unchanged.
//!
//! Public clients only (PKCE S256 mandatory, no client secrets). No refresh
//! tokens: when the JWT expires (~`JWT_TTL_HOURS`) the client re-runs the
//! one-click browser flow. All state is in-process, matching the app's
//! single-instance design; it's lost on restart and clients transparently
//! re-register.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{Form, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::Engine;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tower_http::cors::{Any, CorsLayer};

use crate::github::GithubIdentityProvider;

const WRITE: &str = "content:write";
/// Authorization codes are single-use and very short-lived.
const CODE_TTL: Duration = Duration::from_secs(60);
/// A pending authorize→GitHub→callback round-trip (matches the GitHub state TTL).
const PENDING_TTL: Duration = Duration::from_secs(600);
/// Dynamically-registered clients are swept after this long.
const CLIENT_TTL: Duration = Duration::from_secs(24 * 60 * 60);

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct RegisteredClient {
    redirect_uris: Vec<String>,
    created: Instant,
}

/// A pending MCP authorization request, parked while the user logs in at GitHub.
/// Keyed by the `state` we hand GitHub, so the callback can recover it.
pub struct PendingAuthz {
    pub redirect_uri: String,
    pub code_challenge: String,
    /// The client's own `state` (echoed back on the final redirect).
    pub client_state: Option<String>,
    created: Instant,
}

struct IssuedCode {
    jwt: String,
    code_challenge: String,
    redirect_uri: String,
    created: Instant,
}

/// The authorization-server state shared by the `/oauth/*` handlers and the
/// `/auth/callback` bridge.
pub struct OAuthState {
    github: Arc<GithubIdentityProvider>,
    public_base_url: Option<String>,
    jwt_ttl_seconds: i64,
    clients: Mutex<HashMap<String, RegisteredClient>>,
    pending: Mutex<HashMap<String, PendingAuthz>>,
    codes: Mutex<HashMap<String, IssuedCode>>,
}

impl OAuthState {
    pub fn new(
        github: Arc<GithubIdentityProvider>,
        public_base_url: Option<String>,
        jwt_ttl_seconds: i64,
    ) -> Self {
        Self {
            github,
            public_base_url,
            jwt_ttl_seconds,
            clients: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            codes: Mutex::new(HashMap::new()),
        }
    }

    fn register_client(&self, redirect_uris: Vec<String>) -> String {
        let client_id = uuid::Uuid::new_v4().to_string();
        let mut clients = self.clients.lock().unwrap();
        clients.retain(|_, c| c.created.elapsed() < CLIENT_TTL);
        clients.insert(
            client_id.clone(),
            RegisteredClient {
                redirect_uris,
                created: Instant::now(),
            },
        );
        client_id
    }

    fn client_allows(&self, client_id: &str, redirect_uri: &str) -> bool {
        let clients = self.clients.lock().unwrap();
        clients
            .get(client_id)
            .is_some_and(|c| c.redirect_uris.iter().any(|u| u == redirect_uri))
    }

    fn put_pending(&self, state: String, pending: PendingAuthz) {
        let mut p = self.pending.lock().unwrap();
        p.retain(|_, v| v.created.elapsed() < PENDING_TTL);
        p.insert(state, pending);
    }

    /// Remove and return the pending authorization for `state`, if it exists and
    /// hasn't expired. Returning `Some` is how the callback detects an MCP flow.
    pub fn take_pending(&self, state: &str) -> Option<PendingAuthz> {
        let mut p = self.pending.lock().unwrap();
        p.retain(|_, v| v.created.elapsed() < PENDING_TTL);
        p.remove(state)
    }

    /// Mint a single-use authorization code bound to the issued JWT + PKCE
    /// challenge + redirect_uri. Called by the callback after a successful login.
    pub fn issue_code(&self, jwt: String, code_challenge: String, redirect_uri: String) -> String {
        let code = uuid::Uuid::new_v4().to_string();
        let mut codes = self.codes.lock().unwrap();
        codes.retain(|_, c| c.created.elapsed() < CODE_TTL);
        codes.insert(
            code.clone(),
            IssuedCode {
                jwt,
                code_challenge,
                redirect_uri,
                created: Instant::now(),
            },
        );
        code
    }

    fn take_code(&self, code: &str) -> Option<IssuedCode> {
        let mut codes = self.codes.lock().unwrap();
        codes.retain(|_, c| c.created.elapsed() < CODE_TTL);
        codes.remove(code)
    }
}

/// Marker passed to the `/mcp` auth middleware: when present, a 401 advertises
/// OAuth discovery via `WWW-Authenticate`. The inner override mirrors
/// `PUBLIC_BASE_URL`.
#[derive(Clone, Default)]
pub struct OAuthDiscovery {
    pub public_base_url: Option<String>,
}

// ---------------------------------------------------------------------------
// Base-URL resolution (one source of truth for every advertised URL)
// ---------------------------------------------------------------------------

fn first_header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(|s| {
        s.split(',')
            .next()
            .unwrap_or(s)
            .trim()
            .trim_end_matches('/')
            .to_string()
    })
}

/// The public origin of this deployment. Uses `PUBLIC_BASE_URL` when set,
/// otherwise derives from `X-Forwarded-Proto`/`X-Forwarded-Host` (set by Caddy)
/// falling back to `Host`.
pub fn resolve_base_url(public_base_url: Option<&str>, headers: &HeaderMap) -> String {
    if let Some(b) = public_base_url {
        return b.trim_end_matches('/').to_string();
    }
    let proto = first_header(headers, "x-forwarded-proto").unwrap_or_else(|| "http".to_string());
    let host = first_header(headers, "x-forwarded-host")
        .or_else(|| first_header(headers, "host"))
        .unwrap_or_else(|| "localhost".to_string());
    format!("{proto}://{host}")
}

// ---------------------------------------------------------------------------
// Small response helpers
// ---------------------------------------------------------------------------

fn no_store() -> [(header::HeaderName, HeaderValue); 1] {
    [(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))]
}

fn json_ok(value: serde_json::Value) -> Response {
    (no_store(), Json(value)).into_response()
}

fn error_json(status: StatusCode, error: &str, desc: &str) -> Response {
    (
        status,
        no_store(),
        Json(json!({ "error": error, "error_description": desc })),
    )
        .into_response()
}

/// Build `base?…params` (URL-encoded), preserving any existing query on `base`.
pub fn redirect_with_params(base: &str, params: &[(&str, &str)]) -> String {
    match reqwest::Url::parse_with_params(base, params) {
        Ok(u) => u.to_string(),
        Err(_) => base.to_string(),
    }
}

fn redirect_error(redirect_uri: &str, client_state: Option<&str>, error: &str) -> Response {
    let mut params: Vec<(&str, &str)> = vec![("error", error)];
    if let Some(s) = client_state {
        params.push(("state", s));
    }
    Redirect::to(&redirect_with_params(redirect_uri, &params)).into_response()
}

// ---------------------------------------------------------------------------
// Discovery: protected-resource + authorization-server metadata
// ---------------------------------------------------------------------------

async fn protected_resource(State(st): State<Arc<OAuthState>>, headers: HeaderMap) -> Response {
    let base = resolve_base_url(st.public_base_url.as_deref(), &headers);
    json_ok(json!({
        "resource": format!("{base}/mcp"),
        "authorization_servers": [base],
        "scopes_supported": [WRITE],
        "bearer_methods_supported": ["header"],
    }))
}

async fn authorization_server(State(st): State<Arc<OAuthState>>, headers: HeaderMap) -> Response {
    let base = resolve_base_url(st.public_base_url.as_deref(), &headers);
    json_ok(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/oauth/authorize"),
        "token_endpoint": format!("{base}/oauth/token"),
        "registration_endpoint": format!("{base}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": [WRITE],
    }))
}

// ---------------------------------------------------------------------------
// Dynamic Client Registration (RFC 7591) — public clients only
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RegisterRequest {
    #[serde(default)]
    redirect_uris: Vec<String>,
}

async fn register(State(st): State<Arc<OAuthState>>, Json(req): Json<RegisterRequest>) -> Response {
    if req.redirect_uris.is_empty() {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_redirect_uri",
            "at least one redirect_uri is required",
        );
    }
    let client_id = st.register_client(req.redirect_uris.clone());
    (
        StatusCode::CREATED,
        no_store(),
        Json(json!({
            "client_id": client_id,
            "redirect_uris": req.redirect_uris,
            "token_endpoint_auth_method": "none",
            "grant_types": ["authorization_code"],
            "response_types": ["code"],
        })),
    )
        .into_response()
}

// ---------------------------------------------------------------------------
// Authorize — park the request, then bounce the browser to GitHub
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct AuthorizeQuery {
    response_type: Option<String>,
    client_id: Option<String>,
    redirect_uri: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    state: Option<String>,
    #[allow(dead_code)]
    scope: Option<String>,
}

async fn authorize(State(st): State<Arc<OAuthState>>, Query(q): Query<AuthorizeQuery>) -> Response {
    let (Some(client_id), Some(redirect_uri)) = (q.client_id, q.redirect_uri) else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "client_id and redirect_uri are required",
        );
    };
    // Only once the client + redirect_uri are validated is it safe to report
    // further errors by redirecting back to the client (open-redirect guard).
    if !st.client_allows(&client_id, &redirect_uri) {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_client",
            "unknown client_id or unregistered redirect_uri",
        );
    }
    let client_state = q.state.clone();
    let cs = client_state.as_deref();

    if q.response_type.as_deref() != Some("code") {
        return redirect_error(&redirect_uri, cs, "unsupported_response_type");
    }
    let Some(code_challenge) = q.code_challenge.filter(|c| !c.is_empty()) else {
        return redirect_error(&redirect_uri, cs, "invalid_request");
    };
    if q.code_challenge_method.as_deref() != Some("S256") {
        // PKCE S256 is mandatory; reject "plain" and anything else.
        return redirect_error(&redirect_uri, cs, "invalid_request");
    }

    let login_state = uuid::Uuid::new_v4().to_string();
    st.put_pending(
        login_state.clone(),
        PendingAuthz {
            redirect_uri,
            code_challenge,
            client_state: q.state,
            created: Instant::now(),
        },
    );
    Redirect::to(&st.github.start_flow_with_state(login_state)).into_response()
}

// ---------------------------------------------------------------------------
// Token — exchange the authorization code (+ PKCE verifier) for the JWT
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct TokenForm {
    grant_type: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    redirect_uri: Option<String>,
    #[allow(dead_code)]
    client_id: Option<String>,
}

async fn token(State(st): State<Arc<OAuthState>>, Form(f): Form<TokenForm>) -> Response {
    if f.grant_type.as_deref() != Some("authorization_code") {
        return error_json(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
            "only authorization_code is supported",
        );
    }
    let (Some(code), Some(verifier), Some(redirect_uri)) =
        (f.code, f.code_verifier, f.redirect_uri)
    else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "code, code_verifier and redirect_uri are required",
        );
    };
    let Some(issued) = st.take_code(&code) else {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "unknown or already-used authorization code",
        );
    };
    if issued.created.elapsed() > CODE_TTL {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "authorization code expired",
        );
    }
    if redirect_uri != issued.redirect_uri {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "redirect_uri mismatch",
        );
    }
    if !verify_pkce(&verifier, &issued.code_challenge) {
        return error_json(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "PKCE verification failed",
        );
    }
    json_ok(json!({
        "access_token": issued.jwt,
        "token_type": "Bearer",
        "expires_in": st.jwt_ttl_seconds,
        "scope": WRITE,
    }))
}

/// PKCE S256: `base64url(sha256(verifier)) == challenge`, compared in constant time.
fn verify_pkce(verifier: &str, challenge: &str) -> bool {
    let digest = Sha256::digest(verifier.as_bytes());
    let computed = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);
    constant_time_eq(computed.as_bytes(), challenge.as_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

/// Build the OAuth discovery + authorization-server routes. Permissive CORS so
/// browser-based MCP clients can read the (public) discovery documents.
pub fn oauth_router(state: Arc<OAuthState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);
    Router::new()
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource),
        )
        .route(
            "/.well-known/oauth-authorization-server",
            get(authorization_server),
        )
        .route(
            "/.well-known/oauth-authorization-server/mcp",
            get(authorization_server),
        )
        .route(
            "/.well-known/openid-configuration",
            get(authorization_server),
        )
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/token", post(token))
        .with_state(state)
        .layer(cors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_s256_known_vector() {
        // From RFC 7636 Appendix B.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert!(verify_pkce(verifier, challenge));
        assert!(!verify_pkce("wrong-verifier", challenge));
    }

    #[test]
    fn base_url_prefers_explicit_then_forwarded_then_host() {
        let mut h = HeaderMap::new();
        // Explicit override wins, trailing slash trimmed.
        assert_eq!(
            resolve_base_url(Some("https://example.com/"), &h),
            "https://example.com"
        );
        // Forwarded headers (Caddy) next.
        h.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        h.insert("x-forwarded-host", HeaderValue::from_static("example.com"));
        h.insert(header::HOST, HeaderValue::from_static("cms:3000"));
        assert_eq!(resolve_base_url(None, &h), "https://example.com");
        // Host fallback when no forwarded headers.
        let mut h2 = HeaderMap::new();
        h2.insert(header::HOST, HeaderValue::from_static("localhost:3000"));
        assert_eq!(resolve_base_url(None, &h2), "http://localhost:3000");
    }
}
