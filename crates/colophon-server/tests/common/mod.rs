//! Shared harness for the ACL + query suites: an in-memory server with a
//! multi-token auth provider (an admin, and a "premium" member), so tests can
//! exercise anonymous / member / admin visibility against one database.
//!
//! Each test binary compiles this module independently, so not every helper is
//! used by every binary — silence the resulting dead-code noise.
#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;

use axum_test::TestServer;
use colophon_api::MediaServiceBuilder;
use colophon_server::access::Authorizer;
use colophon_server::build_router;
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::media::{MediaGuardState, MediaServiceImpl, MediaStorage, media_acl_guard};
use colophon_server::service::CmsServiceImpl;
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use ras_auth_core::{AuthError, AuthFuture, AuthProvider, AuthenticatedUser};
use sqlx::sqlite::SqlitePool;

pub const ADMIN: &str = "admin-token";
/// A member whose identity metadata grants the `premium` audience (no admin).
pub const MEMBER: &str = "member-token";

/// Maps each known bearer token to a fixed authenticated user.
#[derive(Clone)]
pub struct MultiTokenAuth(pub Arc<HashMap<String, AuthenticatedUser>>);

impl AuthProvider for MultiTokenAuth {
    fn authenticate(&self, token: String) -> AuthFuture<'_> {
        let user = self.0.get(&token).cloned();
        Box::pin(async move { user.ok_or(AuthError::InvalidToken) })
    }
}

pub fn make_auth() -> MultiTokenAuth {
    let mut users = HashMap::new();
    users.insert(
        ADMIN.to_string(),
        AuthenticatedUser {
            user_id: "admin".into(),
            permissions: std::iter::once("content:write".to_string()).collect(),
            metadata: None,
        },
    );
    users.insert(
        MEMBER.to_string(),
        AuthenticatedUser {
            user_id: "member".into(),
            permissions: Default::default(),
            metadata: Some(serde_json::json!({ "audiences": ["premium"] })),
        },
    );
    MultiTokenAuth(Arc::new(users))
}

pub async fn server() -> TestServer {
    build(None).await
}

pub async fn server_with_authorizer(authorizer: Arc<dyn Authorizer>) -> TestServer {
    build(Some(authorizer)).await
}

async fn build(authorizer: Option<Arc<dyn Authorizer>>) -> TestServer {
    let pool = memory_pool().await.expect("pool");
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let mut service = service_from_pool(pool, renderer);
    if let Some(a) = authorizer {
        service = service.with_authorizer(a);
    }
    TestServer::new(build_router(service, make_auth())).expect("server")
}

/// The CMS router **and** the ACL-guarded media router merged (as `main.rs`
/// assembles them), plus a handle to the guard's service + the pool — so tests
/// can drive media access control *and* poke the DB (e.g. the reconcile backfill).
pub struct MediaHarness {
    pub server: TestServer,
    pub service: Arc<CmsServiceImpl>,
    pub pool: SqlitePool,
}

pub async fn media_harness() -> MediaHarness {
    let pool = memory_pool().await.expect("pool");
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let cms_service = service_from_pool(pool.clone(), renderer.clone());
    let guard_service = Arc::new(service_from_pool(pool.clone(), renderer.clone()));
    let dir = std::env::temp_dir().join(format!("colophon-media-test-{}", uuid::Uuid::now_v7()));
    let storage = Arc::new(MediaStorage::new(dir, pool.clone()));
    let media_router = MediaServiceBuilder::new(MediaServiceImpl::new(storage))
        .auth_provider(make_auth())
        .build()
        .layer(axum::middleware::from_fn_with_state(
            MediaGuardState {
                service: guard_service.clone(),
                auth: Arc::new(make_auth()),
            },
            media_acl_guard,
        ));
    let app = build_router(cms_service, make_auth()).merge(media_router);
    MediaHarness {
        server: TestServer::new(app).expect("server"),
        service: guard_service,
        pool,
    }
}

/// Convenience: just the server (most media tests don't need the handle).
pub async fn server_with_media() -> TestServer {
    media_harness().await.server
}
