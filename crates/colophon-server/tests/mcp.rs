//! Tests for the authenticated MCP endpoint: Bearer gating + the streamable-HTTP
//! handshake. The tool *bodies* are thin wrappers over `CmsServiceImpl`, which is
//! already covered by the posts/content/media tests; here we verify the auth
//! middleware and that the rmcp handshake is wired up (initialize → session).
//!
//! Driven over a real loopback socket with `reqwest`: response headers arrive
//! before the (streaming SSE) body, so we assert status + `Mcp-Session-Id`
//! without consuming the body (which would block on the open SSE stream).

use std::sync::Arc;

use colophon_server::auth::{CmsAuthProvider, StaticTokenAuthProvider};
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::mcp::mcp_router;
use colophon_server::oauth::OAuthDiscovery;
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use serde_json::json;
use tokio::net::TcpListener;

const TOKEN: &str = "test-token";

/// Spawn the `/mcp` router on an ephemeral loopback port; returns the URL.
async fn spawn_mcp() -> String {
    spawn_mcp_with_oauth(None).await
}

async fn spawn_mcp_with_oauth(oauth: Option<OAuthDiscovery>) -> String {
    let pool = memory_pool().await.expect("memory pool");
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let service = Arc::new(service_from_pool(pool, renderer));
    let auth = CmsAuthProvider::new(
        Some(StaticTokenAuthProvider::new(
            TOKEN,
            "tester",
            ["content:write".to_string()],
        )),
        None,
    );
    // Empty allowed-hosts disables Host validation (avoids ephemeral-port flakiness).
    let app = mcp_router(service, auth, vec![], oauth);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}/mcp")
}

fn initialize_body() -> serde_json::Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "cms-test", "version": "0" }
        }
    })
}

#[tokio::test]
async fn mcp_requires_bearer() {
    let url = spawn_mcp().await;
    let client = reqwest::Client::new();

    // No Authorization header -> 401. With OAuth off there's no WWW-Authenticate.
    let resp = client
        .post(&url)
        .header("accept", "application/json, text/event-stream")
        .json(&initialize_body())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    assert!(resp.headers().get("www-authenticate").is_none());

    // Wrong token -> 401.
    let resp = client
        .post(&url)
        .bearer_auth("nope")
        .header("accept", "application/json, text/event-stream")
        .json(&initialize_body())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_401_advertises_oauth_when_enabled() {
    let url = spawn_mcp_with_oauth(Some(OAuthDiscovery {
        public_base_url: Some("https://example.test".to_string()),
    }))
    .await;
    let client = reqwest::Client::new();

    let resp = client
        .post(&url)
        .header("accept", "application/json, text/event-stream")
        .json(&initialize_body())
        .send()
        .await
        .unwrap();

    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
    let www = resp
        .headers()
        .get("www-authenticate")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    assert!(
        www.contains(
            r#"resource_metadata="https://example.test/.well-known/oauth-protected-resource""#
        ),
        "expected OAuth discovery in WWW-Authenticate, got: {www:?}"
    );
}

#[tokio::test]
async fn mcp_initialize_succeeds_with_admin_token() {
    let url = spawn_mcp().await;
    let client = reqwest::Client::new();

    let resp = client
        .post(&url)
        .bearer_auth(TOKEN)
        .header("accept", "application/json, text/event-stream")
        .json(&initialize_body())
        .send()
        .await
        .unwrap();

    // Authorized: the rmcp streamable-HTTP handshake returns 200 + a session id.
    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    assert!(
        resp.headers().get("mcp-session-id").is_some(),
        "expected an Mcp-Session-Id header on initialize, got: {:?}",
        resp.headers()
    );
    // Intentionally do not read the (open SSE) body.
}
