//! Auth HTTP routes. `/auth/login` always exists and routes to whatever's
//! available: GitHub OAuth2 if configured, otherwise the dev token (local
//! authoring), otherwise an error back to the admin page.

use std::sync::Arc;

use axum::{
    Router,
    extract::{Query, State},
    response::Redirect,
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
async fn login(State(state): State<AuthState>) -> Redirect {
    if let Some(github) = &state.github {
        Redirect::to(&github.start_flow())
    } else if let Some(token) = &state.dev_token {
        // No GitHub configured: log straight in with the dev token (local dev).
        Redirect::to(&format!("/#/admin?token={token}"))
    } else {
        Redirect::to("/#/admin?auth_error=no_provider")
    }
}

async fn callback(State(state): State<AuthState>, Query(query): Query<CallbackQuery>) -> Redirect {
    let Some(session_service) = &state.session_service else {
        return Redirect::to("/#/admin?auth_error=no_provider");
    };
    let (Some(code), Some(csrf_state), None) = (query.code, query.state, query.error.as_ref())
    else {
        return Redirect::to("/#/admin?auth_error=1");
    };

    // Is this leg of the flow an MCP OAuth authorization request? It is iff the
    // GitHub `state` matches a pending authorization we parked in `/oauth/authorize`.
    let mcp_pending = state.oauth.as_ref().and_then(|o| o.take_pending(&csrf_state));

    let payload = serde_json::json!({ "code": code, "state": csrf_state });
    let session = session_service.begin_session("github", payload).await;

    match (mcp_pending, session) {
        // MCP flow: mint an authorization code bound to the JWT + PKCE, then
        // hand control back to the MCP client's redirect_uri.
        (Some(pending), Ok(token)) => {
            let oauth = state.oauth.as_ref().expect("pending implies oauth enabled");
            let auth_code = oauth.issue_code(token, pending.code_challenge, pending.redirect_uri.clone());
            let mut params: Vec<(&str, &str)> = vec![("code", &auth_code)];
            if let Some(s) = &pending.client_state {
                params.push(("state", s));
            }
            Redirect::to(&redirect_with_params(&pending.redirect_uri, &params))
        }
        (Some(pending), Err(e)) => {
            tracing::error!(error = %e, "MCP OAuth begin_session failed");
            let mut params: Vec<(&str, &str)> = vec![("error", "access_denied")];
            if let Some(s) = &pending.client_state {
                params.push(("state", s));
            }
            Redirect::to(&redirect_with_params(&pending.redirect_uri, &params))
        }
        // Normal SPA admin login.
        (None, Ok(token)) => Redirect::to(&format!("/#/admin?token={token}")),
        (None, Err(e)) => {
            tracing::error!(error = %e, "OAuth2 begin_session failed");
            Redirect::to("/#/admin?auth_error=1")
        }
    }
}

/// Always-mounted auth routes. `/auth/dev-login` is kept as an explicit alias.
pub fn auth_router(state: AuthState) -> Router {
    Router::new()
        .route("/auth/login", get(login))
        .route("/auth/dev-login", get(login))
        .route("/auth/callback", get(callback))
        .with_state(state)
}
