//! Exercises the real JWT chain (SessionService → JwtAuthProvider) and the
//! permission enforcement matrix without needing live GitHub: a fake identity
//! provider mints tokens for arbitrary subjects, and the allowlist grants
//! `content:write` only to subject "1".

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use axum::http::StatusCode;
use axum_test::TestServer;
use colophon_api::MeResponse;
use colophon_server::auth::CmsAuthProvider;
use colophon_server::build_router;
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::permissions::GitHubAllowlistPermissions;
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use ras_identity_core::{IdentityProvider, IdentityResult, VerifiedIdentity};
use ras_identity_session::{JwtAlgorithm, JwtAuthProvider, SessionConfig, SessionService};
use serde_json::json;

struct FakeIdp;

#[async_trait]
impl IdentityProvider for FakeIdp {
    fn provider_id(&self) -> &str {
        "fake"
    }
    async fn verify(&self, payload: serde_json::Value) -> IdentityResult<VerifiedIdentity> {
        let subject = payload["subject"].as_str().unwrap_or_default().to_string();
        let login = payload["login"].as_str().unwrap_or("user").to_string();
        Ok(VerifiedIdentity {
            provider_id: "fake".to_string(),
            subject,
            email: None,
            display_name: Some(login.clone()),
            metadata: Some(json!({ "login": login })),
        })
    }
}

/// Returns (server, admin_jwt, non_admin_jwt).
async fn setup() -> (TestServer, String, String) {
    let pool = memory_pool().await.unwrap();
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let service = service_from_pool(pool, renderer);

    let config = SessionConfig {
        jwt_secret: "colophon-test-jwt-secret-0123456789abcd".to_string(),
        jwt_ttl: chrono::Duration::hours(1),
        refresh_enabled: false,
        enforce_active_sessions: false,
        algorithm: JwtAlgorithm::HS256,
    };
    let perms = Arc::new(GitHubAllowlistPermissions::new(
        HashSet::from(["1".to_string()]),
        HashSet::new(),
    ));
    let session = Arc::new(SessionService::new(config).unwrap().with_permissions(perms));
    session.register_provider(Box::new(FakeIdp)).await;

    let admin = session
        .begin_session("fake", json!({ "subject": "1", "login": "admin" }))
        .await
        .unwrap();
    let user = session
        .begin_session("fake", json!({ "subject": "2", "login": "rando" }))
        .await
        .unwrap();

    let auth = CmsAuthProvider::new(None, Some(JwtAuthProvider::new(session)));
    let server = TestServer::new(build_router(service, auth)).unwrap();
    (server, admin, user)
}

#[tokio::test]
async fn write_enforces_401_403_2xx() {
    let (server, admin, user) = setup().await;
    let body = json!({ "title": "X", "body_markdown": "x", "tags": [], "publish": true });

    server
        .post("/api/v1/admin/posts")
        .json(&body)
        .await
        .assert_status_unauthorized(); // no token

    server
        .post("/api/v1/admin/posts")
        .authorization_bearer(&user)
        .json(&body)
        .await
        .assert_status_forbidden(); // authed, not admin

    server
        .post("/api/v1/admin/posts")
        .authorization_bearer(&admin)
        .json(&body)
        .await
        .assert_status(StatusCode::CREATED); // admin
}

#[tokio::test]
async fn me_reports_identity_and_admin_flag() {
    let (server, admin, user) = setup().await;

    server.get("/api/v1/me").await.assert_status_unauthorized();

    let me_admin: MeResponse = server
        .get("/api/v1/me")
        .authorization_bearer(&admin)
        .await
        .json();
    assert_eq!(me_admin.subject, "1");
    assert!(me_admin.is_admin);
    assert_eq!(me_admin.login.as_deref(), Some("admin"));

    let me_user: MeResponse = server
        .get("/api/v1/me")
        .authorization_bearer(&user)
        .await
        .json();
    assert_eq!(me_user.subject, "2");
    assert!(!me_user.is_admin);
}
