//! Demo content seeding (gated by `SEED_DEMO`). Idempotent: only inserts into a
//! table when it's empty. Goes through the real repos + renderer so markdown is
//! rendered exactly as authored content would be.

use colophon_api::{Acl, Post, Profile, Project, SocialLink, Video};
use sqlx::sqlite::SqlitePool;

use crate::access::AccessPredicate;
use crate::markdown::MarkdownRenderer;
use crate::profile_repo::SqliteProfileRepository;
use crate::projects_repo::SqliteProjectRepository;
use crate::repo::{ContentRepository, ListFilter, ProfileRepository, StatusFilter};
use crate::sqlite::SqlitePostRepository;
use crate::videos_repo::SqliteVideoRepository;

fn id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn ago(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339()
}

fn list_all() -> ListFilter {
    ListFilter {
        status: StatusFilter::All,
        tag: None,
        page: 1,
        per_page: 1,
        access: AccessPredicate::AllowAll,
    }
}

pub async fn seed_demo(pool: &SqlitePool, renderer: &dyn MarkdownRenderer) -> anyhow::Result<()> {
    let posts = SqlitePostRepository::new(pool.clone());
    let videos = SqliteVideoRepository::new(pool.clone());
    let projects = SqliteProjectRepository::new(pool.clone());
    let profile = SqliteProfileRepository::new(pool.clone());

    if posts.list(&list_all()).await?.1 == 0 {
        for (i, (slug, title, tags, body)) in demo_posts().into_iter().enumerate() {
            let when = ago(i as i64 * 6);
            posts
                .create(&Post {
                    id: id(),
                    slug: slug.to_string(),
                    title: title.to_string(),
                    excerpt: Some(renderer.excerpt(body, 200)),
                    body_html: renderer.render(body),
                    body_markdown: body.to_string(),
                    tags: tags.iter().map(|s| s.to_string()).collect(),
                    cover_image_id: None,
                    acl: Acl::default(),
                    published: true,
                    published_at: Some(when.clone()),
                    created_at: when.clone(),
                    updated_at: when,
                })
                .await?;
        }
        tracing::info!("seeded demo posts");
    }

    if videos.list(&list_all()).await?.1 == 0 {
        for (i, (slug, title, youtube_id, tags, desc)) in demo_videos().into_iter().enumerate() {
            let when = ago(i as i64 * 9);
            videos
                .create(&Video {
                    id: id(),
                    slug: slug.to_string(),
                    title: title.to_string(),
                    youtube_id: youtube_id.to_string(),
                    description_html: renderer.render(desc),
                    description_markdown: desc.to_string(),
                    thumbnail_url: None,
                    duration_seconds: None,
                    tags: tags.iter().map(|s| s.to_string()).collect(),
                    acl: Acl::default(),
                    published: true,
                    published_at: Some(when.clone()),
                    created_at: when.clone(),
                    updated_at: when,
                })
                .await?;
        }
        tracing::info!("seeded demo videos");
    }

    if projects.list(&list_all()).await?.1 == 0 {
        for (i, p) in demo_projects().into_iter().enumerate() {
            let when = ago(i as i64 * 12);
            projects
                .create(&Project {
                    id: id(),
                    slug: p.slug.to_string(),
                    name: p.name.to_string(),
                    tagline: Some(p.tagline.to_string()),
                    body_html: renderer.render(p.body),
                    body_markdown: p.body.to_string(),
                    repo_url: p.repo_url.map(str::to_string),
                    live_url: p.live_url.map(str::to_string),
                    cover_image_id: None,
                    screenshot_ids: Vec::new(),
                    tech_stack: p.tech.iter().map(|s| s.to_string()).collect(),
                    featured: p.featured,
                    acl: Acl::default(),
                    published: true,
                    published_at: Some(when.clone()),
                    created_at: when.clone(),
                    updated_at: when,
                })
                .await?;
        }
        tracing::info!("seeded demo projects");
    }

    let current = profile.get().await?;
    if current.bio_markdown.trim().is_empty() {
        let bio = "This is the demo profile for a **colophon** site. Edit it from the admin UI \
                   (or via the MCP tools) to make it your own. colophon is an open-source, \
                   full-Rust CMS: an Axum + SQLite backend and a WebAssembly admin UI sharing one \
                   typed API contract.";
        profile
            .update(&Profile {
                display_name: "Demo Author".to_string(),
                headline: Some("Publishing with colophon.".to_string()),
                bio_html: renderer.render(bio),
                bio_markdown: bio.to_string(),
                avatar_image_id: None,
                email: Some("author@example.com".to_string()),
                social_links: vec![SocialLink {
                    label: "GitHub".to_string(),
                    url: "https://github.com/".to_string(),
                    icon: None,
                }],
                updated_at: ago(0),
            })
            .await?;
        tracing::info!("seeded profile");
    }

    Ok(())
}

fn demo_posts() -> Vec<(
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
)> {
    vec![
        (
            "hello-world",
            "Hello, world",
            &["welcome"],
            "Welcome to **colophon** — a small, fast CMS written entirely in Rust.\n\n\
             This is a demo post, seeded with `SEED_DEMO=true`. Sign in to the admin UI to edit \
             or delete it, then start writing your own.\n\n\
             Posts are written in markdown, rendered and sanitized server-side, and served from a \
             single Rust binary.",
        ),
        (
            "markdown-and-code",
            "Markdown and syntax highlighting",
            &["markdown", "rust"],
            "colophon renders markdown with `pulldown-cmark`, highlights code with `syntect`, and \
             sanitizes the result with `ammonia` — all at write time, so reads are just static HTML.\n\n\
             ```rust\nfn main() {\n    println!(\"hello from colophon\");\n}\n```\n\n\
             Tables, task lists, and footnotes are supported too.",
        ),
        (
            "one-rust-binary-spa-and-api",
            "A SPA and an API from one Rust binary",
            &["rust", "axum", "sqlite"],
            "In production a colophon site is a single binary. Axum serves the JSON API under \
             `/api`, the auth routes under `/auth`, and falls back to a `ServeDir` that hosts the \
             built WebAssembly admin UI.\n\n\
             SQLite (via sqlx) keeps the data layer dependency-free — one file on disk, or fully \
             in-memory for demos. Deploy is: copy a binary and a `.db` file.",
        ),
    ]
}

fn demo_videos() -> Vec<(
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
)> {
    vec![
        (
            "intro-screencast",
            "colophon: a five-minute tour",
            "dQw4w9WgXcQ",
            &["demo"],
            "A quick tour of the colophon admin UI: writing a post, live markdown preview, and \
             publishing. (Demo video — swap in your own.)",
        ),
        (
            "self-hosting-colophon",
            "Self-hosting colophon",
            "9bZkp7q19f0",
            &["ops"],
            "Deploying colophon behind a reverse proxy with automatic HTTPS — one container and \
             one SQLite file.",
        ),
    ]
}

struct DemoProject {
    slug: &'static str,
    name: &'static str,
    tagline: &'static str,
    body: &'static str,
    repo_url: Option<&'static str>,
    live_url: Option<&'static str>,
    tech: &'static [&'static str],
    featured: bool,
}

fn demo_projects() -> Vec<DemoProject> {
    vec![
        DemoProject {
            slug: "colophon",
            name: "colophon",
            tagline: "A full-Rust CMS with one typed API contract.",
            body: "An open-source CMS: an Axum + SQLite backend, a WebAssembly admin UI, a typed \
                   API contract shared by both sides, GitHub OAuth2 auth, and an authenticated MCP \
                   server for AI-assisted authoring.",
            repo_url: Some("https://github.com/"),
            live_url: None,
            tech: &["rust", "axum", "wasm"],
            featured: true,
        },
        DemoProject {
            slug: "example-blog",
            name: "Example blog",
            tagline: "A demo site built with colophon.",
            body: "A sample project entry. Projects have a tagline, a markdown body, a tech-stack \
                   list (rendered as pills), optional repo and live links, and a 'featured' flag.",
            repo_url: None,
            live_url: Some("https://example.com"),
            tech: &["rust", "sqlite"],
            featured: false,
        },
    ]
}
