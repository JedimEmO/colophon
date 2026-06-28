//! The transport-boundary implementation of the generated `CmsServiceTrait`:
//! maps DTOs ↔ persistence, renders markdown at write time, enforces draft
//! visibility.
//!
//! Design note: the shared `colophon_api` DTOs double as the persistence/"domain"
//! types — there is no separate domain model. This is a deliberate
//! simplification for a single-author CMS (one source of truth, less mapping);
//! the tradeoff is that an API-contract change ripples directly into the
//! repositories. The clean port boundary lives in `repo.rs`.

use std::sync::Arc;

use colophon_api::{
    CmsServiceTrait, CreatePostRequest, CreateProjectRequest, CreateVideoRequest, HealthResponse,
    MeResponse, Post, PostListResponse, PostSummary, Profile, Project, ProjectListResponse,
    ProjectSummary, RenderRequest, RenderResponse, SiteSettings, UpdatePostRequest,
    UpdateProfileRequest, UpdateProjectRequest, UpdateSiteSettingsRequest, UpdateVideoRequest,
    Video, VideoListResponse, VideoSummary,
};
use ras_auth_core::AuthenticatedUser;
use ras_rest_core::{RestError, RestResponse, RestResult};

use crate::markdown::MarkdownRenderer;
use crate::repo::{
    ContentRepository, ListFilter, ProfileRepository, Publishable, RepoError,
    SiteSettingsRepository, StatusFilter, Visibility,
};

const EXCERPT_CHARS: usize = 200;
const DEFAULT_PER_PAGE: u32 = 20;

pub struct CmsServiceImpl {
    posts: Arc<dyn ContentRepository<Post>>,
    videos: Arc<dyn ContentRepository<Video>>,
    projects: Arc<dyn ContentRepository<Project>>,
    profile: Arc<dyn ProfileRepository>,
    site: Arc<dyn SiteSettingsRepository>,
    renderer: Arc<dyn MarkdownRenderer>,
}

impl CmsServiceImpl {
    pub fn new(
        posts: Arc<dyn ContentRepository<Post>>,
        videos: Arc<dyn ContentRepository<Video>>,
        projects: Arc<dyn ContentRepository<Project>>,
        profile: Arc<dyn ProfileRepository>,
        site: Arc<dyn SiteSettingsRepository>,
        renderer: Arc<dyn MarkdownRenderer>,
    ) -> Self {
        Self {
            posts,
            videos,
            projects,
            profile,
            site,
            renderer,
        }
    }
}

// ---- helpers ---------------------------------------------------------------

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "post".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_status(status: Option<String>) -> StatusFilter {
    match status.as_deref() {
        Some("draft") => StatusFilter::Draft,
        Some("published") => StatusFilter::Published,
        _ => StatusFilter::All,
    }
}

fn map_repo_err(err: RepoError) -> RestError {
    match err {
        RepoError::DuplicateSlug(slug) => {
            RestError::conflict(format!("slug '{slug}' is already in use"))
        }
        other => {
            tracing::error!(error = %other, "repository error");
            RestError::internal_server_error("internal error")
        }
    }
}

/// Merge an optional text update into the current value:
/// - `None` (field absent) leaves the field unchanged;
/// - `Some("")` (explicitly empty/whitespace) clears it to `None`;
/// - `Some(value)` sets it.
///
/// This gives the editor a way to actually *clear* nullable fields (excerpt,
/// cover image, tagline, …), instead of "absent == empty == unchanged".
fn merge_opt(current: Option<String>, incoming: Option<String>) -> Option<String> {
    match incoming {
        None => current,
        Some(s) if s.trim().is_empty() => None,
        Some(s) => Some(s),
    }
}

/// Load one item by id or return a 404 with the entity name.
async fn load_or_404<T>(
    repo: &dyn ContentRepository<T>,
    id: &str,
    entity: &str,
) -> Result<T, RestError> {
    repo.get_by_id(id)
        .await
        .map_err(map_repo_err)?
        .ok_or_else(|| RestError::not_found(format!("{entity} not found")))
}

/// Generic publish/unpublish handler shared by all content types.
async fn set_published<T: Publishable + Send>(
    repo: &dyn ContentRepository<T>,
    id: &str,
    entity: &str,
    published: bool,
) -> RestResult<T> {
    let mut item = load_or_404(repo, id, entity).await?;
    item.apply_published(published, &now_rfc3339());
    repo.update(&item).await.map_err(map_repo_err)?;
    Ok(RestResponse::ok(item))
}

/// Generic delete handler shared by all content types.
async fn delete_or_404<T>(
    repo: &dyn ContentRepository<T>,
    id: &str,
    entity: &str,
) -> RestResult<()> {
    if repo.delete(id).await.map_err(map_repo_err)? {
        Ok(RestResponse::ok(()))
    } else {
        Err(RestError::not_found(format!("{entity} not found")))
    }
}

fn to_summary(post: Post) -> PostSummary {
    PostSummary {
        id: post.id,
        slug: post.slug,
        title: post.title,
        excerpt: post.excerpt,
        tags: post.tags,
        cover_image_id: post.cover_image_id,
        published: post.published,
        published_at: post.published_at,
    }
}

fn to_video_summary(v: Video) -> VideoSummary {
    VideoSummary {
        id: v.id,
        slug: v.slug,
        title: v.title,
        youtube_id: v.youtube_id,
        thumbnail_url: v.thumbnail_url,
        tags: v.tags,
        published: v.published,
        published_at: v.published_at,
    }
}

fn to_project_summary(p: Project) -> ProjectSummary {
    ProjectSummary {
        id: p.id,
        slug: p.slug,
        name: p.name,
        tagline: p.tagline,
        repo_url: p.repo_url,
        live_url: p.live_url,
        cover_image_id: p.cover_image_id,
        tech_stack: p.tech_stack,
        featured: p.featured,
        published: p.published,
        published_at: p.published_at,
    }
}

impl CmsServiceImpl {
    async fn list_posts(
        &self,
        status: StatusFilter,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<PostListResponse> {
        let page = page.unwrap_or(1).max(1);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, 100);
        let filter = ListFilter {
            status,
            tag,
            page,
            per_page,
        };
        let (posts, total) = self.posts.list(&filter).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(PostListResponse {
            items: posts.into_iter().map(to_summary).collect(),
            total,
            page,
            per_page,
        }))
    }

    async fn list_videos(
        &self,
        status: StatusFilter,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<VideoListResponse> {
        let page = page.unwrap_or(1).max(1);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, 100);
        let filter = ListFilter {
            status,
            tag,
            page,
            per_page,
        };
        let (videos, total) = self.videos.list(&filter).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(VideoListResponse {
            items: videos.into_iter().map(to_video_summary).collect(),
            total,
            page,
            per_page,
        }))
    }

    async fn list_projects(
        &self,
        status: StatusFilter,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<ProjectListResponse> {
        let page = page.unwrap_or(1).max(1);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, 100);
        let filter = ListFilter {
            status,
            tag,
            page,
            per_page,
        };
        let (projects, total) = self.projects.list(&filter).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(ProjectListResponse {
            items: projects.into_iter().map(to_project_summary).collect(),
            total,
            page,
            per_page,
        }))
    }
}

#[async_trait::async_trait]
impl CmsServiceTrait for CmsServiceImpl {
    async fn get_health(&self) -> RestResult<HealthResponse> {
        Ok(RestResponse::ok(HealthResponse {
            status: "ok".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }))
    }

    async fn post_admin_render(
        &self,
        _user: &AuthenticatedUser,
        request: RenderRequest,
    ) -> RestResult<RenderResponse> {
        Ok(RestResponse::ok(RenderResponse {
            html: self.renderer.render(&request.markdown),
        }))
    }

    async fn get_me(&self, user: &AuthenticatedUser) -> RestResult<MeResponse> {
        let meta = user.metadata.as_ref();
        let field = |key: &str| {
            meta.and_then(|m| m.get(key))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        let login = field("login");
        let mut permissions: Vec<String> = user.permissions.iter().cloned().collect();
        permissions.sort();
        Ok(RestResponse::ok(MeResponse {
            subject: user.user_id.clone(),
            display_name: field("name").or_else(|| login.clone()),
            avatar_url: field("avatar_url"),
            login,
            is_admin: user.permissions.contains("content:write"),
            permissions,
        }))
    }

    // ---- public reads (published only) ----

    async fn get_posts(
        &self,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<PostListResponse> {
        self.list_posts(StatusFilter::Published, tag, page, per_page)
            .await
    }

    async fn get_posts_by_slug(&self, slug: String) -> RestResult<Post> {
        let post = self
            .posts
            .get_by_slug(&slug, Visibility::PublishedOnly)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("post not found"))?;
        Ok(RestResponse::ok(post))
    }

    // ---- admin (content:write) ----

    async fn get_admin_posts(
        &self,
        _user: &AuthenticatedUser,
        status: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<PostListResponse> {
        self.list_posts(parse_status(status), None, page, per_page)
            .await
    }

    async fn get_admin_posts_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Post> {
        let post = self
            .posts
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("post not found"))?;
        Ok(RestResponse::ok(post))
    }

    async fn post_admin_posts(
        &self,
        _user: &AuthenticatedUser,
        request: CreatePostRequest,
    ) -> RestResult<Post> {
        if request.title.trim().is_empty() {
            return Err(RestError::bad_request("title is required"));
        }
        let now = now_rfc3339();
        let slug = request
            .slug
            .filter(|s| !s.trim().is_empty())
            .map(|s| slugify(&s))
            .unwrap_or_else(|| slugify(&request.title));
        let excerpt = request
            .excerpt
            .filter(|e| !e.trim().is_empty())
            .or_else(|| Some(self.renderer.excerpt(&request.body_markdown, EXCERPT_CHARS)));
        let post = Post {
            id: new_id(),
            slug,
            title: request.title,
            excerpt,
            body_html: self.renderer.render(&request.body_markdown),
            body_markdown: request.body_markdown,
            tags: request.tags,
            cover_image_id: request.cover_image_id,
            published: request.publish,
            published_at: request.publish.then(|| now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.posts.create(&post).await.map_err(map_repo_err)?;
        Ok(RestResponse::created(post))
    }

    async fn put_admin_posts_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
        request: UpdatePostRequest,
    ) -> RestResult<Post> {
        let mut post = self
            .posts
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("post not found"))?;

        if let Some(title) = request.title {
            post.title = title;
        }
        if let Some(slug) = request.slug.filter(|s| !s.trim().is_empty()) {
            post.slug = slugify(&slug);
        }
        post.excerpt = merge_opt(post.excerpt, request.excerpt);
        if let Some(markdown) = request.body_markdown {
            post.body_html = self.renderer.render(&markdown);
            if post.excerpt.is_none() {
                post.excerpt = Some(self.renderer.excerpt(&markdown, EXCERPT_CHARS));
            }
            post.body_markdown = markdown;
        }
        if let Some(tags) = request.tags {
            post.tags = tags;
        }
        post.cover_image_id = merge_opt(post.cover_image_id, request.cover_image_id);
        post.updated_at = now_rfc3339();

        self.posts.update(&post).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(post))
    }

    async fn delete_admin_posts_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<()> {
        delete_or_404(self.posts.as_ref(), &id, "post").await
    }

    async fn post_admin_posts_by_id_publish(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Post> {
        set_published(self.posts.as_ref(), &id, "post", true).await
    }

    async fn post_admin_posts_by_id_unpublish(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Post> {
        set_published(self.posts.as_ref(), &id, "post", false).await
    }

    // ===================== VIDEOS =====================

    async fn get_videos(
        &self,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<VideoListResponse> {
        self.list_videos(StatusFilter::Published, tag, page, per_page)
            .await
    }

    async fn get_videos_by_slug(&self, slug: String) -> RestResult<Video> {
        let video = self
            .videos
            .get_by_slug(&slug, Visibility::PublishedOnly)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("video not found"))?;
        Ok(RestResponse::ok(video))
    }

    async fn get_admin_videos(
        &self,
        _user: &AuthenticatedUser,
        status: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<VideoListResponse> {
        self.list_videos(parse_status(status), None, page, per_page)
            .await
    }

    async fn get_admin_videos_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Video> {
        let video = self
            .videos
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("video not found"))?;
        Ok(RestResponse::ok(video))
    }

    async fn post_admin_videos(
        &self,
        _user: &AuthenticatedUser,
        request: CreateVideoRequest,
    ) -> RestResult<Video> {
        if request.title.trim().is_empty() {
            return Err(RestError::bad_request("title is required"));
        }
        let now = now_rfc3339();
        let slug = request
            .slug
            .filter(|s| !s.trim().is_empty())
            .map(|s| slugify(&s))
            .unwrap_or_else(|| slugify(&request.title));
        let video = Video {
            id: new_id(),
            slug,
            title: request.title,
            youtube_id: request.youtube_id,
            description_html: self.renderer.render(&request.description_markdown),
            description_markdown: request.description_markdown,
            thumbnail_url: request.thumbnail_url,
            duration_seconds: request.duration_seconds,
            tags: request.tags,
            published: request.publish,
            published_at: request.publish.then(|| now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.videos.create(&video).await.map_err(map_repo_err)?;
        Ok(RestResponse::created(video))
    }

    async fn put_admin_videos_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
        request: UpdateVideoRequest,
    ) -> RestResult<Video> {
        let mut video = self
            .videos
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("video not found"))?;
        if let Some(title) = request.title {
            video.title = title;
        }
        if let Some(slug) = request.slug.filter(|s| !s.trim().is_empty()) {
            video.slug = slugify(&slug);
        }
        if let Some(youtube_id) = request.youtube_id {
            video.youtube_id = youtube_id;
        }
        if let Some(markdown) = request.description_markdown {
            video.description_html = self.renderer.render(&markdown);
            video.description_markdown = markdown;
        }
        video.thumbnail_url = merge_opt(video.thumbnail_url, request.thumbnail_url);
        if let Some(dur) = request.duration_seconds {
            video.duration_seconds = Some(dur);
        }
        if let Some(tags) = request.tags {
            video.tags = tags;
        }
        video.updated_at = now_rfc3339();
        self.videos.update(&video).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(video))
    }

    async fn delete_admin_videos_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<()> {
        delete_or_404(self.videos.as_ref(), &id, "video").await
    }

    async fn post_admin_videos_by_id_publish(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Video> {
        set_published(self.videos.as_ref(), &id, "video", true).await
    }

    async fn post_admin_videos_by_id_unpublish(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Video> {
        set_published(self.videos.as_ref(), &id, "video", false).await
    }

    // ===================== PROJECTS =====================

    async fn get_projects(
        &self,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<ProjectListResponse> {
        self.list_projects(StatusFilter::Published, tag, page, per_page)
            .await
    }

    async fn get_projects_by_slug(&self, slug: String) -> RestResult<Project> {
        let project = self
            .projects
            .get_by_slug(&slug, Visibility::PublishedOnly)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("project not found"))?;
        Ok(RestResponse::ok(project))
    }

    async fn get_admin_projects(
        &self,
        _user: &AuthenticatedUser,
        status: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<ProjectListResponse> {
        self.list_projects(parse_status(status), None, page, per_page)
            .await
    }

    async fn get_admin_projects_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Project> {
        let project = self
            .projects
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("project not found"))?;
        Ok(RestResponse::ok(project))
    }

    async fn post_admin_projects(
        &self,
        _user: &AuthenticatedUser,
        request: CreateProjectRequest,
    ) -> RestResult<Project> {
        if request.name.trim().is_empty() {
            return Err(RestError::bad_request("name is required"));
        }
        let now = now_rfc3339();
        let slug = request
            .slug
            .filter(|s| !s.trim().is_empty())
            .map(|s| slugify(&s))
            .unwrap_or_else(|| slugify(&request.name));
        let project = Project {
            id: new_id(),
            slug,
            name: request.name,
            tagline: request.tagline,
            body_html: self.renderer.render(&request.body_markdown),
            body_markdown: request.body_markdown,
            repo_url: request.repo_url,
            live_url: request.live_url,
            cover_image_id: request.cover_image_id,
            screenshot_ids: request.screenshot_ids,
            tech_stack: request.tech_stack,
            featured: request.featured,
            published: request.publish,
            published_at: request.publish.then(|| now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.projects.create(&project).await.map_err(map_repo_err)?;
        Ok(RestResponse::created(project))
    }

    async fn put_admin_projects_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
        request: UpdateProjectRequest,
    ) -> RestResult<Project> {
        let mut project = self
            .projects
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("project not found"))?;
        if let Some(name) = request.name {
            project.name = name;
        }
        if let Some(slug) = request.slug.filter(|s| !s.trim().is_empty()) {
            project.slug = slugify(&slug);
        }
        project.tagline = merge_opt(project.tagline, request.tagline);
        if let Some(markdown) = request.body_markdown {
            project.body_html = self.renderer.render(&markdown);
            project.body_markdown = markdown;
        }
        project.repo_url = merge_opt(project.repo_url, request.repo_url);
        project.live_url = merge_opt(project.live_url, request.live_url);
        project.cover_image_id = merge_opt(project.cover_image_id, request.cover_image_id);
        if let Some(shots) = request.screenshot_ids {
            project.screenshot_ids = shots;
        }
        if let Some(tech) = request.tech_stack {
            project.tech_stack = tech;
        }
        if let Some(featured) = request.featured {
            project.featured = featured;
        }
        project.updated_at = now_rfc3339();
        self.projects.update(&project).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(project))
    }

    async fn delete_admin_projects_by_id(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<()> {
        delete_or_404(self.projects.as_ref(), &id, "project").await
    }

    async fn post_admin_projects_by_id_publish(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Project> {
        set_published(self.projects.as_ref(), &id, "project", true).await
    }

    async fn post_admin_projects_by_id_unpublish(
        &self,
        _user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Project> {
        set_published(self.projects.as_ref(), &id, "project", false).await
    }

    // ===================== PROFILE =====================

    async fn get_profile(&self) -> RestResult<Profile> {
        let profile = self.profile.get().await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(profile))
    }

    async fn put_admin_profile(
        &self,
        _user: &AuthenticatedUser,
        request: UpdateProfileRequest,
    ) -> RestResult<Profile> {
        let mut profile = self.profile.get().await.map_err(map_repo_err)?;
        if let Some(name) = request.display_name.filter(|n| !n.trim().is_empty()) {
            profile.display_name = name;
        }
        profile.headline = merge_opt(profile.headline, request.headline);
        if let Some(markdown) = request.bio_markdown {
            profile.bio_html = self.renderer.render(&markdown);
            profile.bio_markdown = markdown;
        }
        profile.avatar_image_id = merge_opt(profile.avatar_image_id, request.avatar_image_id);
        profile.email = merge_opt(profile.email, request.email);
        if let Some(links) = request.social_links {
            profile.social_links = links;
        }
        profile.updated_at = now_rfc3339();
        self.profile.update(&profile).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(profile))
    }

    // ===================== SITE SETTINGS =====================

    async fn get_site(&self) -> RestResult<SiteSettings> {
        let settings = self.site.get().await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(settings))
    }

    async fn put_admin_site(
        &self,
        _user: &AuthenticatedUser,
        request: UpdateSiteSettingsRequest,
    ) -> RestResult<SiteSettings> {
        let mut s = self.site.get().await.map_err(map_repo_err)?;
        // Each present field overwrites; absent fields are left unchanged.
        macro_rules! apply {
            ($($field:ident),+ $(,)?) => {$(
                if let Some(v) = request.$field {
                    s.$field = v;
                }
            )+};
        }
        apply!(
            nav_brand,
            footer_text,
            hero_kicker,
            hero_title,
            hero_highlight,
            hero_subtitle,
            hero_primary_label,
            hero_primary_href,
            hero_secondary_label,
            hero_secondary_href,
            home_writing_title,
            home_video_title,
            home_projects_title,
            cta_title,
            cta_highlight,
            cta_subtitle,
            blog_title,
            blog_subtitle,
            videos_title,
            videos_subtitle,
            projects_title,
            projects_subtitle,
            about_title,
            about_subtitle,
        );
        self.site.update(&s).await.map_err(map_repo_err)?;
        Ok(RestResponse::ok(s))
    }
}
