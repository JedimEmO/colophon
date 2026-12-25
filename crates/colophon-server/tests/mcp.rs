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
use colophon_server::media::{MediaStorage, UploadTickets, ticket_router};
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
    let service = Arc::new(service_from_pool(pool.clone(), renderer));
    let dir = std::env::temp_dir().join(format!("cms-mcp-test-{}", uuid::Uuid::now_v7()));
    let uploads = Arc::new(UploadTickets::new(Arc::new(MediaStorage::new(dir, pool))));
    let auth = CmsAuthProvider::new(
        Some(StaticTokenAuthProvider::new(
            TOKEN,
            "tester",
            ["content:write".to_string()],
        )),
        None,
    );
    // Empty allowed-hosts disables Host validation (avoids ephemeral-port flakiness).
    let app = mcp_router(service, uploads.clone(), None, auth, vec![], oauth)
        .merge(ticket_router(uploads));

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

/// Calls a tool the way a client does, and returns its structured result.
async fn call_tool(url: &str, name: &str, arguments: serde_json::Value) -> serde_json::Value {
    let client = reqwest::Client::new();
    let post = |session: Option<String>, body: serde_json::Value| {
        let mut request = client
            .post(url)
            .bearer_auth(TOKEN)
            .header("accept", "application/json, text/event-stream")
            .json(&body);
        if let Some(session) = session {
            request = request.header("mcp-session-id", session);
        }
        async move { request.send().await.unwrap() }
    };
    let hello = post(None, initialize_body()).await;
    let session = hello.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_string();
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    post(Some(session.clone()), ready).await;
    let call = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": { "name": name, "arguments": arguments }
    });
    // A call's stream ends with its answer.
    let events = post(Some(session), call).await.text().await.unwrap();
    let answer: serde_json::Value = events
        .lines()
        .filter_map(|line| serde_json::from_str(line.strip_prefix("data:")?.trim()).ok())
        .find(|message: &serde_json::Value| message["id"] == 2)
        .unwrap_or_else(|| panic!("no answer in {events}"));
    answer["result"]["structuredContent"].clone()
}

#[tokio::test]
async fn upload_image_gives_an_address_for_one_image() {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\ncolophon-test-pixels";
    let mcp = spawn_mcp().await;
    let client = reqwest::Client::new();
    let put = |url: String, body: &'static [u8]| client.put(url).body(body).send();

    let args = json!({ "file_name": "pixel.png" });
    let answer = call_tool(&mcp, "upload_image", args.clone()).await;
    let address = answer["upload_url"].as_str().unwrap().to_string();
    assert!(address.starts_with(mcp.strip_suffix("/mcp").unwrap()));

    let sent = put(address.clone(), PNG).await.unwrap();
    assert_eq!(sent.status(), 200);
    let upload: serde_json::Value = sent.json().await.unwrap();
    assert_eq!(upload["file_name"], "pixel.png");
    assert!(!upload["file_id"].as_str().unwrap().is_empty());

    // It works once, and nobody can make one up.
    assert_eq!(put(address.clone(), PNG).await.unwrap().status(), 404);
    let (upload_path, _) = address.rsplit_once('/').unwrap();
    let guess = format!("{upload_path}/{}", uuid::Uuid::new_v4());
    assert_eq!(put(guess, PNG).await.unwrap().status(), 404);

    let answer = call_tool(&mcp, "upload_image", args).await;
    let address = answer["upload_url"].as_str().unwrap().to_string();
    assert_eq!(put(address, b"<html>").await.unwrap().status(), 400);
}
