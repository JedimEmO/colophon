//! Per-document ACL enforcement: anonymous vs member vs admin visibility, and
//! that the `Authorizer` policy port is honored when a host overrides it.

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use axum_test::TestServer;
use colophon_api::{Acl, PostListResponse};
use colophon_server::access::{AccessPredicate, Action, Authorizer, Principal};
use serde_json::json;

use common::{ADMIN, MEMBER, server, server_with_authorizer};

/// One world-readable post + one restricted to the `premium` audience (both published).
async fn seed_public_and_restricted(s: &TestServer) {
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Public", "body_markdown": "p", "tags": [], "publish": true }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({
            "title": "Members Only", "body_markdown": "m", "tags": [], "publish": true,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] }
        }))
        .await
        .assert_status(StatusCode::CREATED);
}

#[tokio::test]
async fn anonymous_sees_only_public() {
    let s = server().await;
    seed_public_and_restricted(&s).await;

    let list: PostListResponse = s.get("/api/v1/posts").await.json();
    assert_eq!(list.total, 1);
    assert_eq!(list.items[0].slug, "public");

    s.get("/api/v1/posts/members-only")
        .await
        .assert_status_not_found();
    s.get("/api/v1/posts/public").await.assert_status_ok();
}

#[tokio::test]
async fn member_sees_their_audience() {
    let s = server().await;
    seed_public_and_restricted(&s).await;

    let list: PostListResponse = s
        .get("/api/v1/posts")
        .authorization_bearer(MEMBER)
        .await
        .json();
    assert_eq!(list.total, 2);

    s.get("/api/v1/posts/members-only")
        .authorization_bearer(MEMBER)
        .await
        .assert_status_ok();
}

#[tokio::test]
async fn admin_bypasses_acls() {
    let s = server().await;
    seed_public_and_restricted(&s).await;
    s.get("/api/v1/posts/members-only")
        .authorization_bearer(ADMIN)
        .await
        .assert_status_ok();
}

/// A permissive custom policy: everything is readable. Proves the host's
/// `Authorizer` replaces the default (anonymous now sees restricted content).
struct AllowAllAuthorizer;

impl Authorizer for AllowAllAuthorizer {
    fn authorize(&self, _p: &Principal, _acl: &Acl, _a: Action) -> bool {
        true
    }
    fn read_predicate(&self, _p: &Principal) -> AccessPredicate {
        AccessPredicate::AllowAll
    }
}

#[tokio::test]
async fn host_authorizer_override_is_honored() {
    let s = server_with_authorizer(Arc::new(AllowAllAuthorizer)).await;
    seed_public_and_restricted(&s).await;

    let list: PostListResponse = s.get("/api/v1/posts").await.json();
    assert_eq!(list.total, 2);
    s.get("/api/v1/posts/members-only")
        .await
        .assert_status_ok();
}
