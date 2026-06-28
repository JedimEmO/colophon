//! Medium tests for the videos / projects / profile surfaces (mirroring the
//! posts coverage), plus the "empty string clears the field" update semantics.

use std::sync::Arc;

use axum::http::StatusCode;
use axum_test::TestServer;
use colophon_api::{Profile, Project, ProjectListResponse, SiteSettings, Video, VideoListResponse};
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
async fn video_create_list_and_public_read() {
    let server = test_server().await;

    let created = server
        .post("/api/v1/admin/videos")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "title": "Full-Rust CMS",
            "youtube_id": "dQw4w9WgXcQ",
            "description_markdown": "Some **bold** intro.",
            "tags": ["rust"],
            "publish": true
        }))
        .await;
    created.assert_status(StatusCode::CREATED);
    let video: Video = created.json();
    assert_eq!(video.slug, "full-rust-cms");
    assert!(video.description_html.contains("<strong>bold</strong>"));

    // public read by slug + list
    let fetched: Video = server.get("/api/v1/videos/full-rust-cms").await.json();
    assert_eq!(fetched.id, video.id);
    let list: VideoListResponse = server.get("/api/v1/videos").await.json();
    assert_eq!(list.total, 1);
}

#[tokio::test]
async fn video_drafts_hidden_from_public() {
    let server = test_server().await;
    server
        .post("/api/v1/admin/videos")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "title": "Draft", "youtube_id": "x", "description_markdown": "d",
            "tags": [], "publish": false
        }))
        .await
        .assert_status(StatusCode::CREATED);

    server
        .get("/api/v1/videos/draft")
        .await
        .assert_status_not_found();
    let public: VideoListResponse = server.get("/api/v1/videos").await.json();
    assert_eq!(public.total, 0);
    let admin: VideoListResponse = server
        .get("/api/v1/admin/videos")
        .authorization_bearer(TOKEN)
        .await
        .json();
    assert_eq!(admin.total, 1);
}

#[tokio::test]
async fn duplicate_slug_is_conflict() {
    let server = test_server().await;
    let body = json!({
        "title": "Same", "youtube_id": "a", "description_markdown": "x",
        "tags": [], "publish": true
    });
    server
        .post("/api/v1/admin/videos")
        .authorization_bearer(TOKEN)
        .json(&body)
        .await
        .assert_status(StatusCode::CREATED);
    // identical title -> identical derived slug -> 409
    server
        .post("/api/v1/admin/videos")
        .authorization_bearer(TOKEN)
        .json(&body)
        .await
        .assert_status(StatusCode::CONFLICT);
}

#[tokio::test]
async fn project_create_and_public_read() {
    let server = test_server().await;
    let created = server
        .post("/api/v1/admin/projects")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "name": "rust-api-stack",
            "tagline": "Typed APIs over Axum",
            "body_markdown": "A framework.",
            "screenshot_ids": [],
            "tech_stack": ["rust", "axum"],
            "featured": true,
            "publish": true
        }))
        .await;
    created.assert_status(StatusCode::CREATED);
    let project: Project = created.json();
    assert_eq!(project.slug, "rust-api-stack");
    assert!(project.featured);

    let list: ProjectListResponse = server.get("/api/v1/projects").await.json();
    assert_eq!(list.total, 1);
    // tech_stack acts as the project tag filter
    let filtered: ProjectListResponse = server.get("/api/v1/projects?tag=axum").await.json();
    assert_eq!(filtered.total, 1);
    let empty: ProjectListResponse = server.get("/api/v1/projects?tag=nope").await.json();
    assert_eq!(empty.total, 0);
}

#[tokio::test]
async fn empty_string_clears_nullable_field() {
    let server = test_server().await;
    let project: Project = server
        .post("/api/v1/admin/projects")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "name": "P", "tagline": "has a tagline", "body_markdown": "b",
            "screenshot_ids": [], "tech_stack": [], "featured": false, "publish": true
        }))
        .await
        .json();
    assert_eq!(project.tagline.as_deref(), Some("has a tagline"));

    // absent tagline -> unchanged
    let unchanged: Project = server
        .put(&format!("/api/v1/admin/projects/{}", project.id))
        .authorization_bearer(TOKEN)
        .json(&json!({ "name": "P2" }))
        .await
        .json();
    assert_eq!(unchanged.tagline.as_deref(), Some("has a tagline"));

    // explicit empty tagline -> cleared
    let cleared: Project = server
        .put(&format!("/api/v1/admin/projects/{}", project.id))
        .authorization_bearer(TOKEN)
        .json(&json!({ "tagline": "" }))
        .await
        .json();
    assert_eq!(cleared.tagline, None);
}

#[tokio::test]
async fn profile_update_and_public_read() {
    let server = test_server().await;
    let updated: Profile = server
        .put("/api/v1/admin/profile")
        .authorization_bearer(TOKEN)
        .json(&json!({
            "display_name": "Ada Lovelace",
            "headline": "Writing in the open",
            "bio_markdown": "Hi, I'm **Ada**."
        }))
        .await
        .json();
    assert_eq!(updated.display_name, "Ada Lovelace");
    assert!(updated.bio_html.contains("<strong>Ada</strong>"));

    let public: Profile = server.get("/api/v1/profile").await.json();
    assert_eq!(public.headline.as_deref(), Some("Writing in the open"));

    // profile write requires auth
    server
        .put("/api/v1/admin/profile")
        .json(&json!({ "display_name": "nope" }))
        .await
        .assert_status_unauthorized();
}

#[tokio::test]
async fn site_settings_default_update_and_merge() {
    let server = test_server().await;

    // Public read returns the shipped defaults when nothing is customized.
    let def: SiteSettings = server.get("/api/v1/site").await.json();
    assert_eq!(def.nav_brand, "colophon");

    // Write requires auth.
    server
        .put("/api/v1/admin/site")
        .json(&json!({ "hero_title": "X" }))
        .await
        .assert_status_unauthorized();

    // A partial update changes only the provided fields.
    let updated: SiteSettings = server
        .put("/api/v1/admin/site")
        .authorization_bearer(TOKEN)
        .json(&json!({ "hero_title": "Hello world", "footer_text": "© test" }))
        .await
        .json();
    assert_eq!(updated.hero_title, "Hello world");
    assert_eq!(updated.footer_text, "© test");
    // Untouched fields keep their defaults (merge-over-default).
    assert_eq!(
        updated.hero_highlight,
        SiteSettings::default().hero_highlight
    );

    // Persisted and merged on the next public read.
    let reread: SiteSettings = server.get("/api/v1/site").await.json();
    assert_eq!(reread.hero_title, "Hello world");
    assert_eq!(reread.nav_brand, "colophon");
}
