//! Backup/restore over the `file_service!` BackupService: auth gating + a full
//! round-trip (back up one DB, restore the archive into a fresh DB, confirm the
//! content transferred) driven through the real generated routers.

use std::path::PathBuf;
use std::sync::Arc;

use axum::http::StatusCode;
use axum_test::TestServer;
use axum_test::multipart::{MultipartForm, Part};
use colophon_api::{BackupServiceBuilder, Grant, Post, PostListResponse, RestoreSummary};
use colophon_server::auth::StaticTokenAuthProvider;
use colophon_server::backup::BackupServiceImpl;
use colophon_server::build_router;
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use serde_json::json;
use sqlx::sqlite::SqlitePool;

const TOKEN: &str = "test-token";

fn auth() -> StaticTokenAuthProvider {
    StaticTokenAuthProvider::new(TOKEN, "tester", ["content:write".to_string()])
}

fn tmp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("cms-backup-test-{}", uuid::Uuid::now_v7()))
}

/// CmsService (REST) + BackupService merged over one pool, like production.
fn app(pool: SqlitePool, dir: PathBuf) -> TestServer {
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let cms = build_router(service_from_pool(pool.clone(), renderer), auth());
    let backup = BackupServiceBuilder::new(BackupServiceImpl::new(pool, dir))
        .auth_provider(auth())
        .build();
    TestServer::new(cms.merge(backup)).expect("test server")
}

#[tokio::test]
async fn backup_requires_auth() {
    let server = app(memory_pool().await.unwrap(), tmp_dir());
    server
        .get("/api/v1/admin/backup")
        .await
        .assert_status_unauthorized();
}

#[tokio::test]
async fn backup_then_restore_round_trip() {
    // --- source DB: create a published post, then back up ---
    let src = memory_pool().await.unwrap();
    let server_a = app(src, tmp_dir());
    server_a
        .post("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "title": "Backed up post",
            "body_markdown": "survives a **restore**",
            "tags": ["backup"],
            "publish": true
        }))
        .await
        .assert_status(StatusCode::CREATED);

    let dl = server_a
        .get("/api/v1/admin/backup")
        .authorization_bearer(TOKEN)
        .await;
    dl.assert_status_ok();
    assert!(
        dl.header(axum::http::header::CONTENT_TYPE)
            .to_str()
            .unwrap()
            .starts_with("application/gzip")
    );
    let archive = dl.as_bytes().to_vec();
    assert_eq!(&archive[0..2], b"\x1f\x8b", "expected a gzip stream");

    // --- fresh DB: restore the archive, then confirm the post is present ---
    let server_b = app(memory_pool().await.unwrap(), tmp_dir());

    // public read is empty before restore
    server_b
        .get("/api/v1/posts/backed-up-post")
        .await
        .assert_status_not_found();

    let form = MultipartForm::new().add_part(
        "file",
        Part::bytes(archive)
            .file_name("backup.tar.gz")
            .mime_type("application/gzip"),
    );
    let restore = server_b
        .post("/api/v1/admin/restore")
        .authorization_bearer(TOKEN)
        .multipart(form)
        .await;
    restore.assert_status_ok();
    let summary: RestoreSummary = restore.json();
    assert_eq!(summary.posts, 1);

    // the restored post is now served publicly, with rendered HTML intact
    let post: Post = server_b.get("/api/v1/posts/backed-up-post").await.json();
    assert_eq!(post.title, "Backed up post");
    assert!(post.body_html.contains("<strong>restore</strong>"));

    // restore requires auth too
    let form = MultipartForm::new().add_part("file", Part::bytes(vec![1, 2, 3]).file_name("x"));
    server_b
        .post("/api/v1/admin/restore")
        .multipart(form)
        .await
        .assert_status_unauthorized();
}

#[tokio::test]
async fn restore_preserves_acl() {
    let server_a = app(memory_pool().await.unwrap(), tmp_dir());
    server_a
        .post("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "title": "Members Backup", "body_markdown": "x", "tags": [], "publish": true,
            "acl": { "read": ["aud:premium"], "write": ["role:editor"] }
        }))
        .await
        .assert_status(StatusCode::CREATED);
    let archive = server_a
        .get("/api/v1/admin/backup")
        .authorization_bearer(TOKEN)
        .await
        .as_bytes()
        .to_vec();

    let server_b = app(memory_pool().await.unwrap(), tmp_dir());
    let form = MultipartForm::new().add_part(
        "file",
        Part::bytes(archive)
            .file_name("backup.tar.gz")
            .mime_type("application/gzip"),
    );
    server_b
        .post("/api/v1/admin/restore")
        .authorization_bearer(TOKEN)
        .multipart(form)
        .await
        .assert_status_ok();

    // Still restricted after restore (anonymous 404) — the ACL round-tripped and
    // was not reset to the public default.
    server_b
        .get("/api/v1/posts/members-backup")
        .await
        .assert_status_not_found();
    let posts: PostListResponse = server_b
        .get("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .await
        .json();
    let restored = posts
        .items
        .iter()
        .find(|p| p.slug == "members-backup")
        .expect("restored post");
    assert!(
        restored
            .acl
            .read
            .iter()
            .any(|g| matches!(g, Grant::Audience(a) if a == "premium"))
    );
}
