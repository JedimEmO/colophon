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
// Access control (per-document ACLs)
// ---------------------------------------------------------------------------

/// One ACL grant. Serialized as a compact string so the on-disk JSON and the SQL
/// access-filter vocabulary are identical: `"public"`, `"aud:<id>"`,
/// `"role:<id>"`, `"user:<subject>"`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
pub enum Grant {
    /// Anyone, including anonymous visitors (meaningful for `read`).
    Public,
    Audience(String),
    Role(String),
    User(String),
}

impl Grant {
    /// The compact token used both in the stored JSON and the SQL access filter.
    pub fn as_token(&self) -> String {
        match self {
            Grant::Public => "public".to_string(),
            Grant::Audience(a) => format!("aud:{a}"),
            Grant::Role(r) => format!("role:{r}"),
            Grant::User(u) => format!("user:{u}"),
        }
    }

    /// Parse a token; an unknown/unprefixed value is treated as a role (lenient).
    pub fn from_token(s: &str) -> Self {
        if s == "public" {
            Grant::Public
        } else if let Some(a) = s.strip_prefix("aud:") {
            Grant::Audience(a.to_string())
        } else if let Some(r) = s.strip_prefix("role:") {
            Grant::Role(r.to_string())
        } else if let Some(u) = s.strip_prefix("user:") {
            Grant::User(u.to_string())
        } else {
            Grant::Role(s.to_string())
        }
    }
}

impl From<Grant> for String {
    fn from(g: Grant) -> String {
        g.as_token()
    }
}

impl From<String> for Grant {
    fn from(s: String) -> Grant {
        Grant::from_token(&s)
    }
}

// Manual schema (the `into`/`from` serde shim precludes the derive): a Grant is a
// string on the wire.
impl schemars::JsonSchema for Grant {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Grant".into()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}

/// Per-document access control: who may read, who may write. The shipped default
/// is world-readable, editor-writable. `read: []` (no `public`) means
/// "admins/owners only". Read grants gate the public reads + the query layer;
/// write grants gate edits/deletes/publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Acl {
    #[serde(default)]
    pub read: Vec<Grant>,
    #[serde(default)]
    pub write: Vec<Grant>,
}

impl Default for Acl {
    fn default() -> Self {
        Self {
            read: vec![Grant::Public],
            write: vec![Grant::Role("editor".to_string())],
        }
    }
}

// ---------------------------------------------------------------------------
// Blog posts
// ---------------------------------------------------------------------------

/// A full blog post, including both the markdown source (for the editor) and the
/// pre-rendered, sanitized HTML (what the public site displays).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Post {
    pub id: String,
    #[serde(default)]
    pub acl: Acl,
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
    #[serde(default)]
    pub acl: Acl,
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
    /// Access control. Omitted ⇒ the shipped default (public-read, editor-write).
    #[serde(default)]
    pub acl: Option<Acl>,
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
    /// Replace the ACL. Omitted ⇒ unchanged.
    #[serde(default)]
    pub acl: Option<Acl>,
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
    #[serde(default)]
    pub acl: Acl,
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
    #[serde(default)]
    pub acl: Acl,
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
    #[serde(default)]
    pub acl: Option<Acl>,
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
    #[serde(default)]
    pub acl: Option<Acl>,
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
    #[serde(default)]
    pub acl: Acl,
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
    #[serde(default)]
    pub acl: Acl,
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
    #[serde(default)]
    pub acl: Option<Acl>,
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
    #[serde(default)]
    pub acl: Option<Acl>,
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
    /// The caller's roles + audiences (resolved by the Principal port) — the
    /// admin UI uses these to populate the ACL grant pickers.
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub audiences: Vec<String>,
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

// ---------------------------------------------------------------------------
// Typed query layer (a strongly-typed, Sanity-flavored content query)
// ---------------------------------------------------------------------------
//
// The query is a real typed struct (not a parsed string, not arbitrary JSON).
// Filter / order / slice operate over a closed, whitelisted field set, so the
// server can compile it to safe parameterized SQL. Projection trims the returned
// fields; the response rows are dynamic JSON that the client re-types via the
// fallible [`QueryResponse::typed`].

/// Which content collection a query targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ContentType {
    Post,
    Video,
    Project,
}

/// A comparison operand. Tagged so the wire form stays strongly typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ScalarValue {
    Str(String),
    Int(i64),
    Bool(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Asc,
    Desc,
}

/// The closed, whitelisted set of queryable fields (the shared content envelope).
/// A closed enum *is* the column whitelist — an unknown field fails to
/// deserialize (422) before any SQL is built. Type-specific fields are a
/// documented follow-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueryField {
    Id,
    Slug,
    Title,
    Tags,
    Published,
    PublishedAt,
    CreatedAt,
    UpdatedAt,
}

/// A typed predicate tree. Not a string — the server lowers it to parameterized
/// SQL (scalars bound, identifiers from the closed `QueryField` whitelist).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    All,
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
    Compare {
        field: QueryField,
        op: CompareOp,
        value: ScalarValue,
    },
    In {
        field: QueryField,
        values: Vec<ScalarValue>,
    },
    /// JSON-array membership (e.g. `tags` contains a value).
    Contains {
        field: QueryField,
        value: ScalarValue,
    },
    IsDefined {
        field: QueryField,
    },
    IsNull {
        field: QueryField,
    },
    /// Case-insensitive substring match on a text field.
    Matches {
        field: QueryField,
        pattern: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sort {
    pub field: QueryField,
    pub direction: Direction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Slice {
    pub offset: u32,
    pub limit: u32,
}

impl Default for Slice {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 20,
        }
    }
}

/// A typed content query. `filter`/`order`/`slice`/`projection` are all optional.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Query {
    pub content_type: ContentType,
    #[serde(default)]
    pub filter: Option<Filter>,
    #[serde(default)]
    pub order: Vec<Sort>,
    #[serde(default)]
    pub slice: Slice,
    /// Fields to return. `None` ⇒ all (shared) fields. Projection makes the rows
    /// partial, hence the fallible client-side typing.
    #[serde(default)]
    pub projection: Option<Vec<QueryField>>,
}

/// A query result. Rows are dynamic JSON (because projection makes the shape
/// vary); each row carries a `_type` discriminator. Re-type with [`Self::typed`].
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct QueryResponse {
    pub items: Vec<serde_json::Value>,
    pub total: u64,
}

impl QueryResponse {
    /// Re-type the dynamic rows into a caller-chosen struct — **fallible**: a row
    /// that doesn't satisfy `T` (e.g. a field the projection omitted) is an error.
    /// Use the full `Post`/`Video`/`Project` for un-projected queries, or a struct
    /// matching your projection.
    pub fn typed<T: serde::de::DeserializeOwned>(&self) -> Result<Vec<T>, serde_json::Error> {
        self.items
            .iter()
            .cloned()
            .map(serde_json::from_value)
            .collect()
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_without_acl_defaults_to_public_read() {
        // An older backup / payload has no `acl` field — it must restore as public.
        let json = r#"{
            "id":"1","slug":"s","title":"t","excerpt":null,"body_markdown":"",
            "body_html":"","tags":[],"cover_image_id":null,"published":true,
            "published_at":null,"created_at":"","updated_at":""
        }"#;
        let post: Post = serde_json::from_str(json).unwrap();
        assert_eq!(post.acl, Acl::default());
        assert!(post.acl.read.contains(&Grant::Public));
    }

    #[test]
    fn grant_token_roundtrips() {
        for token in ["public", "aud:premium", "role:editor", "user:42"] {
            assert_eq!(Grant::from_token(token).as_token(), token);
        }
    }
}

rest_service!({
    service_name: CmsService,
    base_path: "/api/v1",
    openapi: true,
    serve_docs: true,
    docs_path: "/docs",
    endpoints: [
        // ---- public reads (published only) ----
        GET OPTIONAL_AUTH posts
            ? tag: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> PostListResponse,
        GET OPTIONAL_AUTH posts/{slug: String}() -> Post,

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
        GET OPTIONAL_AUTH videos
            ? tag: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> VideoListResponse,
        GET OPTIONAL_AUTH videos/{slug: String}() -> Video,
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
        GET OPTIONAL_AUTH projects
            ? tag: Option<String> & page: Option<u32> & per_page: Option<u32>
            () -> ProjectListResponse,
        GET OPTIONAL_AUTH projects/{slug: String}() -> Project,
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

        // ---- typed query (anonymous ⇒ public only; richer for authed members) ----
        POST OPTIONAL_AUTH query(Query) -> QueryResponse,

        // ---- liveness ----
        GET UNAUTHORIZED health() -> HealthResponse,
    ]
});
