//! Medium tests: drive the real generated router over an in-memory SQLite DB
//! with a static-token auth provider. Asserts auth gating + draft visibility.

use std::sync::Arc;

use axum_test::TestServer;
use colophon_api::{Post, PostListResponse};
use colophon_server::auth::StaticTokenAuthProvider;
use colophon_server::build_router;
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use serde_json::json;

const TOKEN: &str = "test-token";

async fn test_server() -> TestServer {
    let pool = memory_pool().await.expect("memory pool");
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let service = service_from_pool(pool, renderer);
    let auth = StaticTokenAuthProvider::new(TOKEN, "tester", ["content:write".to_string()]);
    TestServer::new(build_router(service, auth)).expect("test server")
}

#[tokio::test]
async fn health_is_public() {
    let server = test_server().await;
    server.get("/api/v1/health").await.assert_status_ok();
}

#[tokio::test]
async fn creating_a_post_requires_auth() {
    let server = test_server().await;
    let body = json!({ "title": "Hello", "body_markdown": "hi", "tags": [], "publish": true });

    // no token -> 401
    server
        .post("/api/v1/admin/posts")
        .json(&body)
        .await
        .assert_status_unauthorized();

    // wrong token -> 401
    server
        .post("/api/v1/admin/posts")
        .authorization_bearer("nope")
        .json(&body)
        .await
        .assert_status_unauthorized();
}

#[tokio::test]
async fn create_renders_markdown_and_publishes() {
    let server = test_server().await;
    let body = json!({
        "title": "My First Post!",
        "body_markdown": "# Heading\n\nSome **bold** text and `code`.",
        "tags": ["rust", "web"],
        "publish": true
    });

    let created = server
        .post("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .json(&body)
        .await;
    created.assert_status(axum::http::StatusCode::CREATED);
    let post: Post = created.json();

    assert_eq!(post.slug, "my-first-post");
    assert!(post.published);
    assert!(post.published_at.is_some());
    assert!(post.body_html.contains("<strong>bold</strong>"));
    assert!(post.body_html.contains("<h1>"));
    assert!(post.excerpt.is_some());
    assert_eq!(post.tags, vec!["rust".to_string(), "web".to_string()]);

    // public read by slug
    let fetched: Post = server.get("/api/v1/posts/my-first-post").await.json();
    assert_eq!(fetched.id, post.id);
}

#[tokio::test]
async fn drafts_are_hidden_from_the_public_but_visible_to_admin() {
    let server = test_server().await;

    // a published post
    server
        .post("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .json(&json!({ "title": "Published", "body_markdown": "p", "tags": [], "publish": true }))
        .await
        .assert_status(axum::http::StatusCode::CREATED);

    // a draft
    let draft: Post = server
        .post("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .json(&json!({ "title": "Draft", "body_markdown": "d", "tags": [], "publish": false }))
        .await
        .json();

    // public: draft slug -> 404
    server
        .get("/api/v1/posts/draft")
        .await
        .assert_status_not_found();

    // public list excludes the draft
    let public: PostListResponse = server.get("/api/v1/posts").await.json();
    assert_eq!(public.total, 1);

    // admin list (all) includes both; (draft) includes one
    let all: PostListResponse = server
        .get("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .await
        .json();
    assert_eq!(all.total, 2);

    let drafts: PostListResponse = server
        .get("/api/v1/admin/posts?status=draft")
        .authorization_bearer(TOKEN)
        .await
        .json();
    assert_eq!(drafts.total, 1);

    // publish the draft -> public list now has 2
    server
        .post(&format!("/api/v1/admin/posts/{}/publish", draft.id))
        .authorization_bearer(TOKEN)
        .await
        .assert_status_ok();
    let public: PostListResponse = server.get("/api/v1/posts").await.json();
    assert_eq!(public.total, 2);
}

#[tokio::test]
async fn update_and_delete_round_trip() {
    let server = test_server().await;
    let post: Post = server
        .post("/api/v1/admin/posts")
        .authorization_bearer(TOKEN)
        .json(&json!({ "title": "Original", "body_markdown": "x", "tags": [], "publish": true }))
        .await
        .json();

    // update title
    let updated: Post = server
        .put(&format!("/api/v1/admin/posts/{}", post.id))
        .authorization_bearer(TOKEN)
        .json(&json!({ "title": "Renamed" }))
        .await
        .json();
    assert_eq!(updated.title, "Renamed");
    assert_eq!(updated.id, post.id);

    // delete
    server
        .delete(&format!("/api/v1/admin/posts/{}", post.id))
        .authorization_bearer(TOKEN)
        .await
        .assert_status_ok();

    // admin get -> 404
    server
        .get(&format!("/api/v1/admin/posts/{}", post.id))
        .authorization_bearer(TOKEN)
        .await
        .assert_status_not_found();
}
