//! Auth HTTP routes. `/auth/login` always exists and routes to whatever's
//! available: GitHub OAuth2 if configured, otherwise the dev token (local
//! authoring), otherwise an error back to the admin page.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use ras_identity_session::SessionService;
use serde::Deserialize;

use crate::github::GithubIdentityProvider;
use crate::oauth::{OAuthState, redirect_with_params};

#[derive(Clone, Default)]
pub struct AuthState {
    pub session_service: Option<Arc<SessionService>>,
    pub github: Option<Arc<GithubIdentityProvider>>,
    pub dev_token: Option<String>,
    /// Present when the MCP OAuth authorization server is enabled — lets the
    /// shared callback finish an MCP login by minting an authorization code.
    pub oauth: Option<Arc<OAuthState>>,
    /// Set the session cookie with `Secure` + the `__Host-` prefix (production).
    pub cookie_secure: bool,
    /// Session cookie lifetime in seconds (matched to the JWT TTL).
    pub session_ttl_secs: i64,
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

// The token (and any error flag) are delivered in the URL *fragment*, never the
// query string: fragments are not sent to the server, so the JWT never lands in
// access logs, proxy logs, or the `Referer` header. The SPA reads it from the
// hash, lifts it into sessionStorage, and strips it. `#/admin?token=…` keeps the
// hash route intact (the client router ignores the `?…` portion).
async fn login(State(state): State<AuthState>) -> Response {
    if let Some(github) = &state.github {
        Redirect::to(&github.start_flow()).into_response()
    } else if let Some(token) = &state.dev_token {
        // No GitHub configured: log straight in with the dev token (local dev).
        // Also set the session cookie so `<img>` media loads authenticate.
        let cookie = session_cookie(token, state.cookie_secure, state.session_ttl_secs);
        redirect_with_cookie(&format!("/#/admin?token={token}"), &cookie)
    } else {
        Redirect::to("/#/admin?auth_error=no_provider").into_response()
    }
}

async fn callback(State(state): State<AuthState>, Query(query): Query<CallbackQuery>) -> Response {
    let Some(session_service) = &state.session_service else {
        return Redirect::to("/#/admin?auth_error=no_provider").into_response();
    };
    let (Some(code), Some(csrf_state), None) = (query.code, query.state, query.error.as_ref())
    else {
        return Redirect::to("/#/admin?auth_error=1").into_response();
    };

    // Is this leg of the flow an MCP OAuth authorization request? It is iff the
    // GitHub `state` matches a pending authorization we parked in `/oauth/authorize`.
    let mcp_pending = state
        .oauth
        .as_ref()
        .and_then(|o| o.take_pending(&csrf_state));

    let payload = serde_json::json!({ "code": code, "state": csrf_state });
    let session = session_service.begin_session("github", payload).await;

    match (mcp_pending, session) {
        // MCP flow: mint an authorization code bound to the JWT + PKCE, then
        // hand control back to the MCP client's redirect_uri.
        (Some(pending), Ok(token)) => {
            let oauth = state.oauth.as_ref().expect("pending implies oauth enabled");
            let auth_code =
                oauth.issue_code(token, pending.code_challenge, pending.redirect_uri.clone());
            let mut params: Vec<(&str, &str)> = vec![("code", &auth_code)];
            if let Some(s) = &pending.client_state {
                params.push(("state", s));
            }
            Redirect::to(&redirect_with_params(&pending.redirect_uri, &params)).into_response()
        }
        (Some(pending), Err(e)) => {
            tracing::error!(error = %e, "MCP OAuth begin_session failed");
            let mut params: Vec<(&str, &str)> = vec![("error", "access_denied")];
            if let Some(s) = &pending.client_state {
                params.push(("state", s));
            }
            Redirect::to(&redirect_with_params(&pending.redirect_uri, &params)).into_response()
        }
        // Normal SPA admin login — set the session cookie (so `<img>` media loads
        // authenticate) and hand the JWT to the SPA via the URL fragment.
        (None, Ok(token)) => {
            let cookie = session_cookie(&token, state.cookie_secure, state.session_ttl_secs);
            redirect_with_cookie(&format!("/#/admin?token={token}"), &cookie)
        }
        (None, Err(e)) => {
            tracing::error!(error = %e, "OAuth2 begin_session failed");
            Redirect::to("/#/admin?auth_error=1").into_response()
        }
    }
}

/// Clear the session cookie (logout). The SPA navigates here because the httpOnly
/// cookie cannot be cleared from JavaScript.
async fn logout(State(state): State<AuthState>) -> Response {
    redirect_with_cookie("/", &clear_session_cookie(state.cookie_secure))
}

fn cookie_name(secure: bool) -> (&'static str, &'static str) {
    if secure {
        ("__Host-colophon_session", "; Secure")
    } else {
        ("colophon_session", "")
    }
}

/// httpOnly, SameSite=Lax, Path=/ session cookie carrying the bearer token. Lax +
/// same-origin means `<img src="/api/media/download/…">` sends it automatically.
fn session_cookie(token: &str, secure: bool, ttl_secs: i64) -> String {
    let (name, secure_attr) = cookie_name(secure);
    format!("{name}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={ttl_secs}{secure_attr}")
}

fn clear_session_cookie(secure: bool) -> String {
    let (name, secure_attr) = cookie_name(secure);
    format!("{name}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure_attr}")
}

fn redirect_with_cookie(location: &str, cookie: &str) -> Response {
    Response::builder()
        .status(StatusCode::SEE_OTHER)
        .header(header::LOCATION, location)
        .header(header::SET_COOKIE, cookie)
        .body(Body::empty())
        .expect("valid redirect response")
}

/// Always-mounted auth routes. `/auth/dev-login` is kept as an explicit alias.
pub fn auth_router(state: AuthState) -> Router {
    Router::new()
        .route("/auth/login", get(login))
        .route("/auth/dev-login", get(login))
        .route("/auth/callback", get(callback))
        .route("/auth/logout", get(logout))
        .with_state(state)
}
