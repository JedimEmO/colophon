//! Auth providers. `StaticTokenAuthProvider` serves dev/test; `CmsAuthProvider`
//! layers the optional dev token over the real GitHub JWT chain (M3).

use std::collections::HashSet;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use ras_auth_core::{AuthError, AuthFuture, AuthProvider, AuthenticatedUser};
use ras_identity_session::JwtAuthProvider;

use crate::oauth::OAuthDiscovery;

/// Extract a `Bearer <token>` value from request headers.
pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::to_string)
}

/// State for the `/mcp` auth middleware: the auth provider plus optional OAuth
/// discovery info (present when the MCP OAuth authorization server is enabled).
#[derive(Clone)]
pub struct McpAuthState {
    pub auth: CmsAuthProvider,
    pub oauth: Option<OAuthDiscovery>,
}

/// Build the 401 for `/mcp`, adding a `WWW-Authenticate` header pointing MCP
/// clients at the OAuth protected-resource metadata when OAuth is enabled — this
/// is what triggers the browser login flow in clients like Claude Code.
fn mcp_unauthorized(oauth: Option<&OAuthDiscovery>, headers: &HeaderMap) -> Response {
    let mut resp = StatusCode::UNAUTHORIZED.into_response();
    if let Some(disc) = oauth {
        let base = crate::oauth::resolve_base_url(disc.public_base_url.as_deref(), headers);
        let value =
            format!("Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource\"");
        if let Ok(hv) = HeaderValue::from_str(&value) {
            resp.headers_mut().insert(header::WWW_AUTHENTICATE, hv);
        }
    }
    resp
}

/// Like [`require_content_write`] but for the `/mcp` endpoint: a missing/invalid
/// token yields a 401 carrying `WWW-Authenticate` so OAuth-capable MCP clients
/// can discover the authorization server and open a browser to log in.
pub async fn require_content_write_mcp(
    State(state): State<McpAuthState>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(token) = bearer_token(req.headers()) else {
        return mcp_unauthorized(state.oauth.as_ref(), req.headers());
    };
    match state.auth.authenticate(token).await {
        Ok(user) if user.permissions.contains("content:write") => {
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Ok(_) => StatusCode::FORBIDDEN.into_response(),
        Err(_) => mcp_unauthorized(state.oauth.as_ref(), req.headers()),
    }
}

/// Authenticates a single fixed bearer token, granting a fixed permission set.
/// Used for local development (`DEV_API_TOKEN`) and integration tests.
#[derive(Clone)]
pub struct StaticTokenAuthProvider {
    token: String,
    user_id: String,
    permissions: HashSet<String>,
}

impl StaticTokenAuthProvider {
    pub fn new(
        token: impl Into<String>,
        user_id: impl Into<String>,
        permissions: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            token: token.into(),
            user_id: user_id.into(),
            permissions: permissions.into_iter().collect(),
        }
    }
}

impl AuthProvider for StaticTokenAuthProvider {
    fn authenticate(&self, token: String) -> AuthFuture<'_> {
        let expected = self.token.clone();
        let user_id = self.user_id.clone();
        let permissions = self.permissions.clone();
        Box::pin(async move {
            if token == expected {
                Ok(AuthenticatedUser {
                    user_id,
                    permissions,
                    metadata: None,
                })
            } else {
                Err(AuthError::InvalidToken)
            }
        })
    }
}

/// The application auth provider: an optional dev token tried first, then the
/// real GitHub-backed JWT provider.
#[derive(Clone)]
pub struct CmsAuthProvider {
    dev: Option<StaticTokenAuthProvider>,
    jwt: Option<JwtAuthProvider>,
}

impl CmsAuthProvider {
    pub fn new(dev: Option<StaticTokenAuthProvider>, jwt: Option<JwtAuthProvider>) -> Self {
        Self { dev, jwt }
    }
}

impl AuthProvider for CmsAuthProvider {
    fn authenticate(&self, token: String) -> AuthFuture<'_> {
        Box::pin(async move {
            if let Some(dev) = &self.dev
                && let Ok(user) = dev.authenticate(token.clone()).await
            {
                return Ok(user);
            }
            if let Some(jwt) = &self.jwt {
                return jwt.authenticate(token).await;
            }
            Err(AuthError::InvalidToken)
        })
    }
}
