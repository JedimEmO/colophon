//! Tests for the MCP OAuth2 authorization server: discovery metadata, Dynamic
//! Client Registration, and the `/oauth/authorize` validation + GitHub bounce.
//! The full code→token round-trip needs a real GitHub login, so it's covered by
//! the PKCE unit test in `src/oauth.rs` plus manual verification; here we cover
//! everything reachable without an upstream IdP.

use std::sync::Arc;

use colophon_server::github::GithubIdentityProvider;
use colophon_server::oauth::{OAuthState, oauth_router};
use serde_json::{Value, json};
use tokio::net::TcpListener;

const BASE: &str = "https://example.test";

/// Spawn the OAuth router on an ephemeral loopback port; returns its base URL.
async fn spawn() -> String {
    let github = Arc::new(GithubIdentityProvider::new(
        "client-id".to_string(),
        "client-secret".to_string(),
        "http://localhost/auth/callback".to_string(),
    ));
    let state = Arc::new(OAuthState::new(github, Some(BASE.to_string()), 8 * 3600));
    let app = oauth_router(state);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

fn no_redirect_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

#[tokio::test]
async fn protected_resource_metadata() {
    let base = spawn().await;
    let body: Value = reqwest::get(format!("{base}/.well-known/oauth-protected-resource"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["resource"], format!("{BASE}/mcp"));
    assert_eq!(body["authorization_servers"][0], BASE);
    assert_eq!(body["scopes_supported"][0], "content:write");

    // The `/mcp`-suffixed alias resolves to the same document.
    let aliased = reqwest::get(format!("{base}/.well-known/oauth-protected-resource/mcp"))
        .await
        .unwrap();
    assert_eq!(aliased.status(), 200);
}

#[tokio::test]
async fn authorization_server_metadata() {
    let base = spawn().await;
    let body: Value = reqwest::get(format!("{base}/.well-known/oauth-authorization-server"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["issuer"], BASE);
    assert_eq!(
        body["authorization_endpoint"],
        format!("{BASE}/oauth/authorize")
    );
    assert_eq!(body["token_endpoint"], format!("{BASE}/oauth/token"));
    assert_eq!(
        body["registration_endpoint"],
        format!("{BASE}/oauth/register")
    );
    assert_eq!(body["code_challenge_methods_supported"][0], "S256");
    assert_eq!(body["token_endpoint_auth_methods_supported"][0], "none");
}

#[tokio::test]
async fn dcr_registers_a_public_client() {
    let base = spawn().await;
    let client = reqwest::Client::new();

    let resp = client
        .post(format!("{base}/oauth/register"))
        .json(&json!({
            "redirect_uris": ["http://localhost:9000/callback"],
            "client_name": "Claude Code",
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 201);
    let body: Value = resp.json().await.unwrap();
    assert!(!body["client_id"].as_str().unwrap().is_empty());
    assert_eq!(body["token_endpoint_auth_method"], "none");

    // Missing redirect_uris is rejected.
    let resp = client
        .post(format!("{base}/oauth/register"))
        .json(&json!({ "client_name": "x" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["error"], "invalid_redirect_uri");
}

#[tokio::test]
async fn authorize_unknown_client_is_rejected() {
    let base = spawn().await;
    let client = no_redirect_client();
    let resp = client
        .get(format!(
            "{base}/oauth/authorize?response_type=code&client_id=nope\
             &redirect_uri=http://localhost:9000/cb&code_challenge=abc\
             &code_challenge_method=S256&state=xyz"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["error"], "invalid_client");
}

#[tokio::test]
async fn authorize_happy_path_redirects_to_github() {
    let base = spawn().await;
    let client = no_redirect_client();

    // Register, then drive a valid authorize for that client.
    let reg: Value = client
        .post(format!("{base}/oauth/register"))
        .json(&json!({ "redirect_uris": ["http://localhost:9000/cb"] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let client_id = reg["client_id"].as_str().unwrap();

    let resp = client
        .get(format!(
            "{base}/oauth/authorize?response_type=code&client_id={client_id}\
             &redirect_uri=http://localhost:9000/cb&code_challenge=abc\
             &code_challenge_method=S256&state=xyz"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 303);
    let location = resp.headers()["location"].to_str().unwrap();
    assert!(
        location.starts_with("https://github.com/login/oauth/authorize"),
        "expected a bounce to GitHub, got: {location}"
    );
}

#[tokio::test]
async fn authorize_rejects_plain_pkce_via_redirect() {
    let base = spawn().await;
    let client = no_redirect_client();

    let reg: Value = client
        .post(format!("{base}/oauth/register"))
        .json(&json!({ "redirect_uris": ["http://localhost:9000/cb"] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let client_id = reg["client_id"].as_str().unwrap();

    // Valid client + redirect_uri but PKCE method "plain" -> error redirect back.
    let resp = client
        .get(format!(
            "{base}/oauth/authorize?response_type=code&client_id={client_id}\
             &redirect_uri=http://localhost:9000/cb&code_challenge=abc\
             &code_challenge_method=plain&state=xyz"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 303);
    let location = resp.headers()["location"].to_str().unwrap();
    assert!(
        location.starts_with("http://localhost:9000/cb"),
        "got: {location}"
    );
    assert!(
        location.contains("error=invalid_request"),
        "got: {location}"
    );
    assert!(location.contains("state=xyz"), "got: {location}");
}
