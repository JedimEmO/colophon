//! The session cookie set at login (so `<img>` media loads authenticate) and
//! cleared at logout.

use axum::http::header;
use axum_test::TestServer;
use colophon_server::auth_routes::{AuthState, auth_router};

fn server() -> TestServer {
    let state = AuthState {
        dev_token: Some("dev".to_string()),
        cookie_secure: false, // dev: plain http, no Secure/__Host-
        session_ttl_secs: 3600,
        ..Default::default()
    };
    TestServer::new(auth_router(state)).expect("server")
}

#[tokio::test]
async fn login_sets_a_session_cookie() {
    let resp = server().get("/auth/dev-login").await;
    let cookie = resp.header(header::SET_COOKIE);
    let cookie = cookie.to_str().unwrap();
    assert!(cookie.contains("colophon_session=dev"), "got: {cookie}");
    assert!(cookie.contains("HttpOnly"));
    assert!(cookie.contains("SameSite=Lax"));
    assert!(cookie.contains("Path=/"));
}

#[tokio::test]
async fn logout_clears_the_session_cookie() {
    let resp = server().get("/auth/logout").await;
    let cookie = resp.header(header::SET_COOKIE);
    let cookie = cookie.to_str().unwrap();
    assert!(cookie.contains("colophon_session="), "got: {cookie}");
    assert!(
        cookie.contains("Max-Age=0"),
        "expected an expiring cookie: {cookie}"
    );
}
