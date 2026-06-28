//! Shared API contract for colophon — the `rest_service!` / `file_service!` blocks
//! and all DTOs. Compiles native (server) and wasm32 (client).
//!
//! This crate compiles for both the native backend (`feature = "server"`, which
//! generates the Axum router + service trait) and the wasm32 frontend
//! (`feature = "client"`, which generates a typed HTTP client). The DTOs and the
//! `rest_service!` block are the single source of truth shared by both sides.
//!
//! Routing convention: public reads live at `/<resource>` and
//! `/<resource>/{slug}`; every admin/write operation lives under
//! `/admin/<resource>` keyed by opaque `id`. Keeping admin ops on a distinct
//! path avoids an axum route conflict (a single `/posts/{x}` position cannot bind
//! two different param names) and keeps the public surface slug-addressable.

use ras_file_macro::file_service;
use ras_rest_macro::rest_service;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Blog posts
// ---------------------------------------------------------------------------

/// A full blog post, including both the markdown source (for the editor) and the
/// pre-rendered, sanitized HTML (what the public site displays).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Post {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub excerpt: Option<String>,
    pub body_markdown: String,
    pub body_html: String,
    pub tags: Vec<String>,
    pub cover_image_id: Option<String>,
    pub published: bool,
    pub published_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Lightweight post for list views (no full body).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PostSummary {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub excerpt: Option<String>,
    pub tags: Vec<String>,
    pub cover_image_id: Option<String>,
    pub published: bool,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PostListResponse {
    pub items: Vec<PostSummary>,
    pub total: u64,
    pub page: u32,
    pub per_page: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreatePostRequest {
    pub title: String,
    /// If omitted, the server derives a slug from the title.
    pub slug: Option<String>,
    pub excerpt: Option<String>,
    /// Client sends markdown only; the server renders + sanitizes HTML.
    pub body_markdown: String,
    pub tags: Vec<String>,
    pub cover_image_id: Option<String>,
    /// Create as published vs. draft.
    pub publish: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdatePostRequest {
    pub title: Option<String>,
    pub slug: Option<String>,
    pub excerpt: Option<String>,
    pub body_markdown: Option<String>,
    pub tags: Option<Vec<String>>,
    pub cover_image_id: Option<String>,
}

// ---------------------------------------------------------------------------
// YouTube videos
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Video {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub youtube_id: String,
    pub description_markdown: String,
    pub description_html: String,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u32>,
    pub tags: Vec<String>,
    pub published: bool,
    pub published_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VideoSummary {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub youtube_id: String,
    pub thumbnail_url: Option<String>,
    pub tags: Vec<String>,
    pub published: bool,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct VideoListResponse {
    pub items: Vec<VideoSummary>,
    pub total: u64,
    pub page: u32,
    pub per_page: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateVideoRequest {
    pub title: String,
    pub slug: Option<String>,
    pub youtube_id: String,
    pub description_markdown: String,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u32>,
    pub tags: Vec<String>,
    pub publish: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateVideoRequest {
    pub title: Option<String>,
    pub slug: Option<String>,
    pub youtube_id: Option<String>,
    pub description_markdown: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<u32>,
    pub tags: Option<Vec<String>>,
}

// ---------------------------------------------------------------------------
// Projects / portfolio
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub tagline: Option<String>,
    pub body_markdown: String,
    pub body_html: String,
    pub repo_url: Option<String>,
    pub live_url: Option<String>,
    pub cover_image_id: Option<String>,
    pub screenshot_ids: Vec<String>,
    pub tech_stack: Vec<String>,
    pub featured: bool,
    pub published: bool,
    pub published_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProjectSummary {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub tagline: Option<String>,
    pub repo_url: Option<String>,
    pub live_url: Option<String>,
    pub cover_image_id: Option<String>,
    pub tech_stack: Vec<String>,
    pub featured: bool,
    pub published: bool,
    pub published_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ProjectListResponse {
    pub items: Vec<ProjectSummary>,
    pub total: u64,
    pub page: u32,
    pub per_page: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateProjectRequest {
    pub name: String,
    pub slug: Option<String>,
    pub tagline: Option<String>,
    pub body_markdown: String,
    pub repo_url: Option<String>,
    pub live_url: Option<String>,
    pub cover_image_id: Option<String>,
    pub screenshot_ids: Vec<String>,
    pub tech_stack: Vec<String>,
    pub featured: bool,
    pub publish: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateProjectRequest {
    pub name: Option<String>,
    pub slug: Option<String>,
    pub tagline: Option<String>,
    pub body_markdown: Option<String>,
    pub repo_url: Option<String>,
    pub live_url: Option<String>,
    pub cover_image_id: Option<String>,
    pub screenshot_ids: Option<Vec<String>>,
    pub tech_stack: Option<Vec<String>>,
    pub featured: Option<bool>,
}

// ---------------------------------------------------------------------------
// Profile / about (singleton)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocialLink {
    pub label: String,
    pub url: String,
    pub icon: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub display_name: String,
    pub headline: Option<String>,
    pub bio_markdown: String,
    pub bio_html: String,
    pub avatar_image_id: Option<String>,
    pub email: Option<String>,
    pub social_links: Vec<SocialLink>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UpdateProfileRequest {
    pub display_name: Option<String>,
    pub headline: Option<String>,
    pub bio_markdown: Option<String>,
    pub avatar_image_id: Option<String>,
    pub email: Option<String>,
    pub social_links: Option<Vec<SocialLink>>,
}

// ---------------------------------------------------------------------------
// Site settings (singleton) — editable front-page copy + chrome
// ---------------------------------------------------------------------------

/// Editable site-wide copy: the home hero, home section titles, the final CTA,
/// the nav brand + footer, and each public page's header. Plain text rendered
/// verbatim (no markdown). [`SiteSettings::default`] holds the shipped copy and
/// is the fallback when nothing has been customized.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SiteSettings {
    // Branding / chrome
    pub nav_brand: String,
    pub footer_text: String,
    // Home hero
    pub hero_kicker: String,
    pub hero_title: String,
    pub hero_highlight: String,
    pub hero_subtitle: String,
    pub hero_primary_label: String,
    pub hero_primary_href: String,
    pub hero_secondary_label: String,
    pub hero_secondary_href: String,
    // Home section titles
    pub home_writing_title: String,
    pub home_video_title: String,
    pub home_projects_title: String,
    // Home final CTA
    pub cta_title: String,
    pub cta_highlight: String,
    pub cta_subtitle: String,
    // Public page headers (title + subtitle)
    pub blog_title: String,
    pub blog_subtitle: String,
    pub videos_title: String,
    pub videos_subtitle: String,
    pub projects_title: String,
    pub projects_subtitle: String,
    pub about_title: String,
    pub about_subtitle: String,
}

impl Default for SiteSettings {
    fn default() -> Self {
        Self {
            nav_brand: "colophon".into(),
            footer_text: "Built with colophon — a full-Rust CMS.".into(),
            hero_kicker: "// a small, fast, full-Rust CMS".into(),
            hero_title: "Publish with".into(),
            hero_highlight: "colophon.".into(),
            hero_subtitle: "An open-source CMS: an Axum + SQLite backend and a WebAssembly admin \
                            UI sharing one typed API contract. Write in markdown, publish in a click."
                .into(),
            hero_primary_label: "Read the blog".into(),
            hero_primary_href: "#/blog".into(),
            hero_secondary_label: "Projects".into(),
            hero_secondary_href: "#/projects".into(),
            home_writing_title: "Latest posts".into(),
            home_video_title: "Latest videos".into(),
            home_projects_title: "Projects".into(),
            cta_title: "Built with".into(),
            cta_highlight: "colophon.".into(),
            cta_subtitle: "Clone the repo, run one command, and start publishing.".into(),
            blog_title: "Writing".into(),
            blog_subtitle: "Posts published with colophon".into(),
            videos_title: "Videos".into(),
            videos_subtitle: "Talks and screencasts".into(),
            projects_title: "Projects".into(),
            projects_subtitle: "Things built with colophon".into(),
            about_title: "About".into(),
            about_subtitle: "About this site".into(),
        }
    }
}

/// Partial update for [`SiteSettings`]; absent fields are left unchanged.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct UpdateSiteSettingsRequest {
    pub nav_brand: Option<String>,
    pub footer_text: Option<String>,
    pub hero_kicker: Option<String>,
    pub hero_title: Option<String>,
    pub hero_highlight: Option<String>,
    pub hero_subtitle: Option<String>,
    pub hero_primary_label: Option<String>,
    pub hero_primary_href: Option<String>,
    pub hero_secondary_label: Option<String>,
    pub hero_secondary_href: Option<String>,
    pub home_writing_title: Option<String>,
    pub home_video_title: Option<String>,
    pub home_projects_title: Option<String>,
    pub cta_title: Option<String>,
    pub cta_highlight: Option<String>,
    pub cta_subtitle: Option<String>,
    pub blog_title: Option<String>,
    pub blog_subtitle: Option<String>,
    pub videos_title: Option<String>,
    pub videos_subtitle: Option<String>,
    pub projects_title: Option<String>,
    pub projects_subtitle: Option<String>,
    pub about_title: Option<String>,
    pub about_subtitle: Option<String>,
}

// ---------------------------------------------------------------------------
// Misc
// ---------------------------------------------------------------------------

/// Render a markdown fragment to HTML (admin preview, exact published output).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RenderRequest {
    pub markdown: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RenderResponse {
    pub html: String,
}

/// The authenticated identity, for the admin UI to decide what to show.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MeResponse {
    pub subject: String,
    pub login: Option<String>,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub is_admin: bool,
    pub permissions: Vec<String>,
}

/// Liveness probe payload.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// Result of a media upload.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UploadResponse {
    pub file_id: String,
    pub file_name: String,
    pub size: u64,
}

/// Counts of records re-inserted by a restore.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RestoreSummary {
    pub posts: u64,
    pub videos: u64,
    pub projects: u64,
    pub media: u64,
}

// Image uploads: admin-gated upload, public ranged download (so `<img>` works
// for anonymous visitors). The public URL is `/api/media/download/{file_id}`.
file_service!({
    service_name: MediaService,
    base_path: "/api/media",
    openapi: true,
    endpoints: [
        UPLOAD WITH_PERMISSIONS(["content:write"]) upload multipart {
            max_total_bytes: 10485760,
            reject_unknown_fields: true,
            parts: [
                file file {
                    required: true,
                    max_count: 1,
                    max_bytes: 10485760,
                    content_types: ["image/png", "image/jpeg", "image/webp", "image/gif"],
                    filename: required,
                },
            ],
        } -> UploadResponse,
        DOWNLOAD UNAUTHORIZED download/{file_id: String} {
            content_types: ["application/octet-stream"],
            ranges: true,
        },
    ]
});

// Full-site backup/restore (admin only). `backup` downloads a gzipped tar of
// all content + media; `restore` uploads it back. Routes: /api/v1/admin/backup
// and /api/v1/admin/restore.
file_service!({
    service_name: BackupService,
    base_path: "/api/v1/admin",
    openapi: true,
    endpoints: [
        DOWNLOAD WITH_PERMISSIONS(["content:write"]) backup {
            content_types: ["application/gzip"],
            ranges: false,
        },
        UPLOAD WITH_PERMISSIONS(["content:write"]) restore multipart {
            max_total_bytes: 67108864,
            reject_unknown_fields: true,
            parts: [
                file file {
                    required: true,
                    max_count: 1,
                    max_bytes: 67108864,
                    content_types: [
                        "application/gzip",
                        "application/x-gzip",
                        "application/octet-stream"
                    ],
                    filename: required,
                },
            ],
        } -> RestoreSummary,
    ]
});

rest_service!({
    service_name: CmsService,
    base_path: "/api/v1",
    openapi: true,
    serve_docs: true,
    docs_path: "/docs",
    endpoints: [
        // ---- public reads (published only) ----
        GET UNAUTHORIZED posts
            ? tag: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> PostListResponse,
        GET UNAUTHORIZED posts/{slug: String}() -> Post,

        // ---- admin (content:write) ----
        GET    WITH_PERMISSIONS(["content:write"]) admin/posts
            ? status: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> PostListResponse,
        GET    WITH_PERMISSIONS(["content:write"]) admin/posts/{id: String}() -> Post,
        POST   WITH_PERMISSIONS(["content:write"]) admin/posts(CreatePostRequest) -> Post,
        PUT    WITH_PERMISSIONS(["content:write"]) admin/posts/{id: String}(UpdatePostRequest) -> Post,
        DELETE WITH_PERMISSIONS(["content:write"]) admin/posts/{id: String}() -> (),
        POST   WITH_PERMISSIONS(["content:write"]) admin/posts/{id: String}/publish() -> Post,
        POST   WITH_PERMISSIONS(["content:write"]) admin/posts/{id: String}/unpublish() -> Post,

        // ---- videos: public reads ----
        GET UNAUTHORIZED videos
            ? tag: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> VideoListResponse,
        GET UNAUTHORIZED videos/{slug: String}() -> Video,
        // ---- videos: admin ----
        GET    WITH_PERMISSIONS(["content:write"]) admin/videos
            ? status: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> VideoListResponse,
        GET    WITH_PERMISSIONS(["content:write"]) admin/videos/{id: String}() -> Video,
        POST   WITH_PERMISSIONS(["content:write"]) admin/videos(CreateVideoRequest) -> Video,
        PUT    WITH_PERMISSIONS(["content:write"]) admin/videos/{id: String}(UpdateVideoRequest) -> Video,
        DELETE WITH_PERMISSIONS(["content:write"]) admin/videos/{id: String}() -> (),
        POST   WITH_PERMISSIONS(["content:write"]) admin/videos/{id: String}/publish() -> Video,
        POST   WITH_PERMISSIONS(["content:write"]) admin/videos/{id: String}/unpublish() -> Video,

        // ---- projects: public reads ----
        GET UNAUTHORIZED projects
            ? tag: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> ProjectListResponse,
        GET UNAUTHORIZED projects/{slug: String}() -> Project,
        // ---- projects: admin ----
        GET    WITH_PERMISSIONS(["content:write"]) admin/projects
            ? status: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> ProjectListResponse,
        GET    WITH_PERMISSIONS(["content:write"]) admin/projects/{id: String}() -> Project,
        POST   WITH_PERMISSIONS(["content:write"]) admin/projects(CreateProjectRequest) -> Project,
        PUT    WITH_PERMISSIONS(["content:write"]) admin/projects/{id: String}(UpdateProjectRequest) -> Project,
        DELETE WITH_PERMISSIONS(["content:write"]) admin/projects/{id: String}() -> (),
        POST   WITH_PERMISSIONS(["content:write"]) admin/projects/{id: String}/publish() -> Project,
        POST   WITH_PERMISSIONS(["content:write"]) admin/projects/{id: String}/unpublish() -> Project,

        // ---- profile / about ----
        GET UNAUTHORIZED profile() -> Profile,
        PUT WITH_PERMISSIONS(["content:write"]) admin/profile(UpdateProfileRequest) -> Profile,

        // ---- site settings (editable front-page copy + chrome) ----
        GET UNAUTHORIZED site() -> SiteSettings,
        PUT WITH_PERMISSIONS(["content:write"]) admin/site(UpdateSiteSettingsRequest) -> SiteSettings,

        // ---- admin markdown preview (exact server render) ----
        POST WITH_PERMISSIONS(["content:write"]) admin/render(RenderRequest) -> RenderResponse,

        // ---- session echo (any authenticated user) ----
        GET WITH_PERMISSIONS([]) me() -> MeResponse,

        // ---- liveness ----
        GET UNAUTHORIZED health() -> HealthResponse,
    ]
});
