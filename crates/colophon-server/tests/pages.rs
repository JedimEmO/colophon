//! Public pages at their own addresses: the document carries what a link
//! preview shows, and never describes something the public may not read.

mod common;

use std::sync::Arc;

use axum::http::StatusCode;
use axum_test::TestServer;
use colophon_server::build_router;
use colophon_server::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use colophon_server::pages::{self, PageMeta};
use colophon_server::service_from_pool;
use colophon_server::sqlite::memory_pool;
use common::{ADMIN, make_auth};
use serde_json::json;

const INDEX: &str = "<head><title>The Site</title></head><body>app</body>";

/// The API and the pages over one database, serving a small built SPA.
async fn site(card: bool) -> TestServer {
    let dist = std::env::temp_dir().join(format!("colophon-pages-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(dist.join("games")).unwrap();
    std::fs::write(dist.join("index.html"), INDEX).unwrap();
    std::fs::write(dist.join("robots.txt"), "robots").unwrap();
    if card {
        std::fs::write(dist.join("card.jpg"), "jpg").unwrap();
    }
    let pool = memory_pool().await.unwrap();
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    let host = |path: &str| {
        (path == "/games").then(|| PageMeta {
            title: "Games".into(),
            ..PageMeta::default()
        })
    };
    let pages = pages::router(
        Arc::new(service_from_pool(pool.clone(), renderer.clone())),
        Arc::new(host),
        Some("https://site.example/".into()),
        dist.to_str().unwrap(),
    );
    let api = build_router(service_from_pool(pool, renderer), make_auth());
    TestServer::new(api.fallback_service(pages)).unwrap()
}

async fn publish(s: &TestServer, kind: &str, body: serde_json::Value) {
    s.post(&format!("/api/v1/admin/{kind}"))
        .authorization_bearer(ADMIN)
        .json(&body)
        .await
        .assert_status(StatusCode::CREATED);
}

fn has(html: &str, property: &str, content: &str) {
    let tag = format!("<meta property=\"{property}\" content=\"{content}\">");
    assert!(html.contains(&tag), "no {tag} in {html}");
}

#[tokio::test]
async fn a_post_describes_itself() {
    let s = site(true).await;
    publish(
        &s,
        "posts",
        json!({ "title": "Cats & \"dogs\"", "slug": "cats", "excerpt": "<b>Both</b>",
                "body_markdown": "x", "tags": [], "publish": true }),
    )
    .await;

    let response = s.get("/blog/cats").await;
    response.assert_status_ok();
    let html = response.text();
    assert!(html.contains("<title>Cats &amp; &quot;dogs&quot; | The Site</title>"));
    assert!(html.contains("<body>app</body>"));
    has(&html, "og:title", "Cats &amp; &quot;dogs&quot;");
    has(&html, "og:description", "&lt;b&gt;Both&lt;/b&gt;");
    has(&html, "og:type", "article");
    has(&html, "og:url", "https://site.example/blog/cats");
    has(&html, "og:image", "https://site.example/card.jpg");
    assert!(html.contains("summary_large_image"));

    // The same page, so the same address for it.
    let slash = s.get("/blog/cats/").await.text();
    has(&slash, "og:url", "https://site.example/blog/cats");
}

#[tokio::test]
async fn a_post_without_an_excerpt_gets_one_and_its_cover_is_the_picture() {
    let s = site(false).await;
    publish(
        &s,
        "posts",
        json!({ "title": "T", "body_markdown": "The *first* words.",
                "tags": [], "publish": true, "cover_image_id": "abc" }),
    )
    .await;
    let html = s.get("/blog/t").await.text();
    has(&html, "og:description", "The first words.");
    has(
        &html,
        "og:image",
        "https://site.example/api/media/download/abc",
    );
}

#[tokio::test]
async fn drafts_and_restricted_posts_are_not_described() {
    let s = site(false).await;
    for body in [
        json!({ "title": "Secret draft", "slug": "draft", "body_markdown": "x", "tags": [], "publish": false }),
        json!({ "title": "Secret members", "slug": "members", "body_markdown": "x", "tags": [], "publish": true,
                "acl": { "read": ["aud:premium"], "write": ["role:editor"] } }),
    ] {
        publish(&s, "posts", body).await;
    }
    let missing = s.get("/blog/missing").await;
    missing.assert_status_not_found();
    for path in ["/blog/draft", "/blog/members"] {
        let response = s.get(path).await;
        response.assert_status_not_found();
        assert_eq!(response.text(), missing.text());
    }
}

#[tokio::test]
async fn every_kind_of_page_has_an_address() {
    let s = site(false).await;
    publish(
        &s,
        "projects",
        json!({ "name": "Widget", "slug": "widget", "tagline": "Turns", "body_markdown": "x",
                "screenshot_ids": [], "tech_stack": [], "featured": false, "publish": true }),
    )
    .await;
    for path in ["/", "/blog", "/tag/rust", "/videos", "/projects", "/about"] {
        let response = s.get(path).await;
        response.assert_status_ok();
        let url = format!("https://site.example{path}");
        has(&response.text(), "og:url", &url);
    }
    has(&s.get("/").await.text(), "og:title", "The Site");
    has(
        &s.get("/projects/widget").await.text(),
        "og:description",
        "Turns",
    );
    // A host's own page, though the build has a directory by that name.
    let games = s.get("/games").await;
    games.assert_status_ok();
    has(&games.text(), "og:title", "Games");
}

#[tokio::test]
async fn files_and_unknown_paths_are_as_built() {
    let s = site(false).await;
    assert_eq!(s.get("/robots.txt").await.text(), "robots");
    let unknown = s.get("/nope").await;
    unknown.assert_status_not_found();
    assert_eq!(unknown.text(), INDEX);
}
