//! Per-document ACL enforcement: anonymous vs member vs admin visibility, and
//! that the `Authorizer` policy port is honored when a host overrides it.

mod common;

use std::collections::HashMap;
use std::sync::Arc;

use axum::http::StatusCode;
use axum_test::TestServer;
use colophon_api::{
    Acl, MeResponse, Post, PostListResponse, ProjectListResponse, VideoListResponse,
};
use colophon_server::access::{AccessPredicate, Action, Authorizer, Principal, PrincipalResolver};
use colophon_server::build_router;
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use ras_auth_core::AuthenticatedUser;
use serde_json::json;

use common::{ADMIN, MEMBER, MultiTokenAuth, server, server_with_authorizer};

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
    s.get("/api/v1/posts/members-only").await.assert_status_ok();
}

#[tokio::test]
async fn me_reports_roles_and_audiences() {
    let s = server().await;

    let me: MeResponse = s
        .get("/api/v1/me")
        .authorization_bearer(MEMBER)
        .await
        .json();
    assert!(!me.is_admin);
    assert!(me.audiences.contains(&"premium".to_string()));

    let me_admin: MeResponse = s.get("/api/v1/me").authorization_bearer(ADMIN).await.json();
    assert!(me_admin.is_admin);
    assert!(me_admin.roles.contains(&"admin".to_string()));
}

#[tokio::test]
async fn update_preserves_acl_when_omitted() {
    let s = server().await;
    let post: Post = s
        .post("/api/v1/admin/posts")
        .authorization_bearer(ADMIN)
        .json(&json!({
            "title": "Secret", "body_markdown": "x", "tags": [], "publish": true,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] }
        }))
        .await
        .json();

    // An update that omits `acl` must not change it.
    s.put(&format!("/api/v1/admin/posts/{}", post.id))
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "Secret Renamed" }))
        .await
        .assert_status_ok();

    s.get("/api/v1/posts/secret")
        .await
        .assert_status_not_found();
    s.get("/api/v1/posts/secret")
        .authorization_bearer(MEMBER)
        .await
        .assert_status_ok();
}

#[tokio::test]
async fn videos_and_projects_respect_acl() {
    let s = server().await;
    let restricted = json!({ "read": ["aud:premium"], "write": ["role:editor"] });

    s.post("/api/v1/admin/videos")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "PubVid", "youtube_id": "a", "description_markdown": "", "tags": [], "publish": true }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/videos")
        .authorization_bearer(ADMIN)
        .json(&json!({ "title": "SecVid", "youtube_id": "b", "description_markdown": "", "tags": [], "publish": true, "acl": restricted }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/projects")
        .authorization_bearer(ADMIN)
        .json(&json!({ "name": "PubProj", "body_markdown": "", "tech_stack": [], "screenshot_ids": [], "featured": false, "publish": true }))
        .await
        .assert_status(StatusCode::CREATED);
    s.post("/api/v1/admin/projects")
        .authorization_bearer(ADMIN)
        .json(&json!({ "name": "SecProj", "body_markdown": "", "tech_stack": [], "screenshot_ids": [], "featured": false, "publish": true, "acl": restricted }))
        .await
        .assert_status(StatusCode::CREATED);

    // Anonymous sees only the public one of each.
    assert_eq!(
        s.get("/api/v1/videos")
            .await
            .json::<VideoListResponse>()
            .total,
        1
    );
    assert_eq!(
        s.get("/api/v1/projects")
            .await
            .json::<ProjectListResponse>()
            .total,
        1
    );
    // A premium member sees both videos.
    assert_eq!(
        s.get("/api/v1/videos")
            .authorization_bearer(MEMBER)
            .await
            .json::<VideoListResponse>()
            .total,
        2
    );
}

// --- write-ACL enforcement (multi-editor) ------------------------------------
//
// A host resolver that reserves admin for `role:admin` (so a `content:write`
// editor is NOT an admin and is subject to the per-document write ACL).

struct StaffResolver;

impl PrincipalResolver for StaffResolver {
    fn resolve(&self, user: &AuthenticatedUser) -> Principal {
        let roles: std::collections::HashSet<String> = user
            .metadata
            .as_ref()
            .and_then(|m| m.get("roles"))
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let is_admin = roles.contains("admin");
        Principal {
            subject: user.user_id.clone(),
            roles,
            audiences: Default::default(),
            is_admin,
        }
    }
}

const EDITOR: &str = "editor-token";
const STAFF_ADMIN: &str = "staff-admin-token";

async fn staff_server() -> TestServer {
    let pool = memory_pool().await.expect("pool");
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let service =
        service_from_pool(pool, renderer).with_principal_resolver(Arc::new(StaffResolver));
    let staff = |sub: &str, role: &str| AuthenticatedUser {
        user_id: sub.to_string(),
        permissions: std::iter::once("content:write".to_string()).collect(),
        metadata: Some(json!({ "roles": [role] })),
    };
    let mut users = HashMap::new();
    users.insert(EDITOR.to_string(), staff("ed", "editor"));
    users.insert(STAFF_ADMIN.to_string(), staff("ad", "admin"));
    TestServer::new(build_router(service, MultiTokenAuth(Arc::new(users)))).expect("server")
}

#[tokio::test]
async fn write_acl_gates_non_admin_editors() {
    let s = staff_server().await;

    // An editor-writable post and an admin-only post (created by the admin).
    let editor_post: Post = s
        .post("/api/v1/admin/posts")
        .authorization_bearer(STAFF_ADMIN)
        .json(
            &json!({ "title": "Editor Doc", "body_markdown": "x", "tags": [], "publish": false,
            "acl": { "read": ["public"], "write": ["role:editor"] } }),
        )
        .await
        .json();
    let admin_post: Post = s
        .post("/api/v1/admin/posts")
        .authorization_bearer(STAFF_ADMIN)
        .json(
            &json!({ "title": "Admin Doc", "body_markdown": "x", "tags": [], "publish": false,
            "acl": { "read": ["public"], "write": ["role:admin"] } }),
        )
        .await
        .json();

    // The editor can write the editor-writable post...
    s.put(&format!("/api/v1/admin/posts/{}", editor_post.id))
        .authorization_bearer(EDITOR)
        .json(&json!({ "title": "Edited" }))
        .await
        .assert_status_ok();
    // ...but not the admin-only one (403), nor delete/publish it.
    s.put(&format!("/api/v1/admin/posts/{}", admin_post.id))
        .authorization_bearer(EDITOR)
        .json(&json!({ "title": "Nope" }))
        .await
        .assert_status_forbidden();
    s.delete(&format!("/api/v1/admin/posts/{}", admin_post.id))
        .authorization_bearer(EDITOR)
        .await
        .assert_status_forbidden();
    s.post(&format!("/api/v1/admin/posts/{}/publish", admin_post.id))
        .authorization_bearer(EDITOR)
        .await
        .assert_status_forbidden();

    // The admin bypasses the write ACL entirely.
    s.put(&format!("/api/v1/admin/posts/{}", admin_post.id))
        .authorization_bearer(STAFF_ADMIN)
        .json(&json!({ "title": "Admin edited" }))
        .await
        .assert_status_ok();
}
