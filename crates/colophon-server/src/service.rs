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
use colophon_api::{CompareOp, ContentType, Filter, Query, QueryField, QueryResponse, ScalarValue};
use ras_auth_core::{AuthenticatedUser, Caller};
use ras_rest_core::{RestError, RestResponse, RestResult};

use crate::access::{
    AccessPredicate, Action, Authorizer, DefaultAuthorizer, DefaultPrincipalResolver, Principal,
    PrincipalResolver,
};
use crate::markdown::MarkdownRenderer;
use crate::media_refs::MediaReferenceRepository;
use crate::query::compile;
use crate::repo::{
    ContentRepository, HasAcl, ListFilter, ProfileRepository, Publishable, RepoError,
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
    media_refs: Arc<dyn MediaReferenceRepository>,
    authorizer: Arc<dyn Authorizer>,
    resolver: Arc<dyn PrincipalResolver>,
}

impl CmsServiceImpl {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        posts: Arc<dyn ContentRepository<Post>>,
        videos: Arc<dyn ContentRepository<Video>>,
        projects: Arc<dyn ContentRepository<Project>>,
        profile: Arc<dyn ProfileRepository>,
        site: Arc<dyn SiteSettingsRepository>,
        renderer: Arc<dyn MarkdownRenderer>,
        media_refs: Arc<dyn MediaReferenceRepository>,
    ) -> Self {
        Self {
            posts,
            videos,
            projects,
            profile,
            site,
            renderer,
            media_refs,
            authorizer: Arc::new(DefaultAuthorizer),
            resolver: Arc::new(DefaultPrincipalResolver),
        }
    }

    /// Replace the authorization policy (the `Authorizer` port).
    pub fn with_authorizer(mut self, authorizer: Arc<dyn Authorizer>) -> Self {
        self.authorizer = authorizer;
        self
    }

    /// Replace the identity→principal mapping (the `PrincipalResolver` port).
    pub fn with_principal_resolver(mut self, resolver: Arc<dyn PrincipalResolver>) -> Self {
        self.resolver = resolver;
        self
    }

    /// Authorize a write-class action on a loaded item, or 403.
    fn authorize_write<T: HasAcl>(
        &self,
        user: &AuthenticatedUser,
        item: &T,
        action: Action,
    ) -> Result<(), RestError> {
        let principal = self.resolver.resolve(user);
        if self.authorizer.authorize(&principal, item.acl(), action) {
            Ok(())
        } else {
            Err(RestError::forbidden("insufficient access to this item"))
        }
    }

    /// Run a typed query with an explicit access predicate. Public callers pass
    /// the current principal's read predicate; MCP/admin pass `AllowAll`.
    pub async fn query_with(
        &self,
        mut query: Query,
        access: AccessPredicate,
        published_only: bool,
    ) -> RestResult<QueryResponse> {
        // Draft floor: non-privileged callers see only published content. The
        // access predicate gates audience/ACL, not publication state, so the
        // query layer (unlike the list/slug paths) needs this added explicitly.
        if published_only {
            let floor = Filter::Compare {
                field: QueryField::Published,
                op: CompareOp::Eq,
                value: ScalarValue::Bool(true),
            };
            query.filter = Some(match query.filter.take() {
                Some(existing) => Filter::And(vec![floor, existing]),
                None => floor,
            });
        }
        let spec = compile(&query).map_err(|e| RestError::bad_request(e.to_string()))?;
        let ct = query.content_type;
        let projection = query.projection.as_deref();
        let (items, total) = match ct {
            ContentType::Post => {
                let (docs, total) = self
                    .posts
                    .query(&spec, &access)
                    .await
                    .map_err(map_repo_err)?;
                (project_rows(&docs, "post", projection, ct)?, total)
            }
            ContentType::Video => {
                let (docs, total) = self
                    .videos
                    .query(&spec, &access)
                    .await
                    .map_err(map_repo_err)?;
                (project_rows(&docs, "video", projection, ct)?, total)
            }
            ContentType::Project => {
                let (docs, total) = self
                    .projects
                    .query(&spec, &access)
                    .await
                    .map_err(map_repo_err)?;
                (project_rows(&docs, "project", projection, ct)?, total)
            }
        };
        Ok(RestResponse::ok(QueryResponse { items, total }))
    }

    // ---- media reference tracking (for the download guard) ----

    async fn sync_post_media(&self, post: &Post) {
        let ids = media_ids(post.cover_image_id.as_deref(), &[], &post.body_markdown);
        if let Err(e) = self.media_refs.set_references("post", &post.id, &ids).await {
            tracing::warn!(error = %e, "failed to sync post media references");
        }
    }

    async fn sync_video_media(&self, video: &Video) {
        let ids = media_ids(None, &[], &video.description_markdown);
        if let Err(e) = self
            .media_refs
            .set_references("video", &video.id, &ids)
            .await
        {
            tracing::warn!(error = %e, "failed to sync video media references");
        }
    }

    async fn sync_project_media(&self, project: &Project) {
        let ids = media_ids(
            project.cover_image_id.as_deref(),
            &project.screenshot_ids,
            &project.body_markdown,
        );
        if let Err(e) = self
            .media_refs
            .set_references("project", &project.id, &ids)
            .await
        {
            tracing::warn!(error = %e, "failed to sync project media references");
        }
    }

    async fn clear_media(&self, content_id: &str) {
        if let Err(e) = self.media_refs.clear_references(content_id).await {
            tracing::warn!(error = %e, "failed to clear media references");
        }
    }

    /// Whether a principal may download a media blob: admins always; otherwise iff
    /// some referencing content's **live** ACL admits them. No referrer ⇒ denied.
    pub async fn media_allows_read(&self, file_id: &str, principal: &Principal) -> bool {
        if principal.is_admin {
            return true;
        }
        let referrers = match self.media_refs.referrers(file_id).await {
            Ok(r) => r,
            Err(e) => {
                tracing::error!(error = %e, "media referrers lookup failed");
                return false;
            }
        };
        for (content_type, id) in referrers {
            let acl = match content_type.as_str() {
                "post" => self
                    .posts
                    .get_by_id(&id)
                    .await
                    .ok()
                    .flatten()
                    .map(|p| p.acl),
                "video" => self
                    .videos
                    .get_by_id(&id)
                    .await
                    .ok()
                    .flatten()
                    .map(|v| v.acl),
                "project" => self
                    .projects
                    .get_by_id(&id)
                    .await
                    .ok()
                    .flatten()
                    .map(|p| p.acl),
                _ => None,
            };
            if let Some(acl) = acl
                && self.authorizer.authorize(principal, &acl, Action::Read)
            {
                return true;
            }
        }
        false
    }

    /// Resolve a principal from an authenticated user (for the media guard).
    pub fn principal_of(&self, user: &AuthenticatedUser) -> Principal {
        self.resolver.resolve(user)
    }

    /// Rebuild the media-reference table from all content (startup backfill +
    /// drift heal). Cheap at single-author scale.
    pub async fn reconcile_media_references(&self) -> anyhow::Result<()> {
        self.media_refs.clear_all().await?;
        let mut page = 1;
        loop {
            let (items, total) = self.posts.list(&reconcile_filter(page)).await?;
            for p in &items {
                self.sync_post_media(p).await;
            }
            if items.is_empty() || (page as u64) * 100 >= total {
                break;
            }
            page += 1;
        }
        let mut page = 1;
        loop {
            let (items, total) = self.videos.list(&reconcile_filter(page)).await?;
            for v in &items {
                self.sync_video_media(v).await;
            }
            if items.is_empty() || (page as u64) * 100 >= total {
                break;
            }
            page += 1;
        }
        let mut page = 1;
        loop {
            let (items, total) = self.projects.list(&reconcile_filter(page)).await?;
            for p in &items {
                self.sync_project_media(p).await;
            }
            if items.is_empty() || (page as u64) * 100 >= total {
                break;
            }
            page += 1;
        }
        Ok(())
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

/// Generic publish/unpublish handler shared by all content types. Authorizes the
/// caller against the item's write ACL before mutating.
async fn set_published<T: Publishable + HasAcl + Send>(
    repo: &dyn ContentRepository<T>,
    id: &str,
    entity: &str,
    published: bool,
    authz: &dyn Authorizer,
    principal: &Principal,
) -> RestResult<T> {
    let mut item = load_or_404(repo, id, entity).await?;
    if !authz.authorize(principal, item.acl(), Action::Publish) {
        return Err(RestError::forbidden("insufficient access to this item"));
    }
    item.apply_published(published, &now_rfc3339());
    repo.update(&item).await.map_err(map_repo_err)?;
    Ok(RestResponse::ok(item))
}

/// Generic delete handler shared by all content types. Loads the item first so
/// the caller can be authorized against its write ACL.
async fn delete_or_404<T: HasAcl>(
    repo: &dyn ContentRepository<T>,
    id: &str,
    entity: &str,
    authz: &dyn Authorizer,
    principal: &Principal,
) -> RestResult<()> {
    let item = load_or_404(repo, id, entity).await?;
    if !authz.authorize(principal, item.acl(), Action::Delete) {
        return Err(RestError::forbidden("insufficient access to this item"));
    }
    if repo.delete(id).await.map_err(map_repo_err)? {
        Ok(RestResponse::ok(()))
    } else {
        Err(RestError::not_found(format!("{entity} not found")))
    }
}

fn to_summary(post: Post) -> PostSummary {
    PostSummary {
        id: post.id,
        acl: post.acl,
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
        acl: v.acl,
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
        acl: p.acl,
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

/// Serialize query result docs to JSON, trim to the projected fields (if any),
/// and tag each row with `_type`. Projection keys are the whitelisted columns.
fn project_rows<T: serde::Serialize>(
    docs: &[T],
    type_name: &str,
    projection: Option<&[QueryField]>,
    ct: ContentType,
) -> Result<Vec<serde_json::Value>, RestError> {
    let keep: Option<std::collections::HashSet<&str>> = projection.map(|fields| {
        fields
            .iter()
            .map(|f| crate::query::column_for(*f, ct))
            .collect()
    });
    docs.iter()
        .map(|doc| {
            let mut value = serde_json::to_value(doc)
                .map_err(|_| RestError::internal_server_error("serialize error"))?;
            if let serde_json::Value::Object(map) = &mut value {
                if let Some(keep) = &keep {
                    map.retain(|k, _| keep.contains(k.as_str()));
                }
                map.insert(
                    "_type".to_string(),
                    serde_json::Value::String(type_name.to_string()),
                );
            }
            Ok(value)
        })
        .collect()
}

/// The media ids a content item references: its cover image, any extra ids
/// (project screenshots), and ids embedded in the markdown body
/// (`/api/media/download/<id>`).
fn media_ids(cover: Option<&str>, extra: &[String], markdown: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    if let Some(c) = cover.filter(|c| !c.trim().is_empty()) {
        ids.push(c.to_string());
    }
    ids.extend(extra.iter().filter(|e| !e.trim().is_empty()).cloned());
    const PREFIX: &str = "/api/media/download/";
    let mut rest = markdown;
    while let Some(i) = rest.find(PREFIX) {
        let after = &rest[i + PREFIX.len()..];
        let id: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        rest = &after[id.len()..];
        if !id.is_empty() {
            ids.push(id);
        }
    }
    ids.sort();
    ids.dedup();
    ids
}

fn reconcile_filter(page: u32) -> ListFilter {
    ListFilter {
        status: StatusFilter::All,
        tag: None,
        page,
        per_page: 100,
        access: AccessPredicate::AllowAll,
    }
}

impl CmsServiceImpl {
    /// Resolve a colophon [`Principal`] from an `OPTIONAL_AUTH` caller: the
    /// authenticated user (if any) mapped through the resolver, else anonymous.
    /// Fail-closed — no/invalid credential ⇒ anonymous ⇒ public-only.
    fn principal_of_caller(&self, caller: &Caller) -> Principal {
        caller
            .authenticated()
            .map(|user| self.resolver.resolve(user))
            .unwrap_or_default()
    }

    /// The read-access predicate for an `OPTIONAL_AUTH` caller — public list reads
    /// pass this; admin reads pass `AccessPredicate::AllowAll`.
    fn read_access(&self, caller: &Caller) -> AccessPredicate {
        self.authorizer
            .read_predicate(&self.principal_of_caller(caller))
    }

    async fn list_posts(
        &self,
        status: StatusFilter,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
        access: AccessPredicate,
    ) -> RestResult<PostListResponse> {
        let page = page.unwrap_or(1).max(1);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, 100);
        let filter = ListFilter {
            status,
            tag,
            page,
            per_page,
            access,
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
        access: AccessPredicate,
    ) -> RestResult<VideoListResponse> {
        let page = page.unwrap_or(1).max(1);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, 100);
        let filter = ListFilter {
            status,
            tag,
            page,
            per_page,
            access,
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
        access: AccessPredicate,
    ) -> RestResult<ProjectListResponse> {
        let page = page.unwrap_or(1).max(1);
        let per_page = per_page.unwrap_or(DEFAULT_PER_PAGE).clamp(1, 100);
        let filter = ListFilter {
            status,
            tag,
            page,
            per_page,
            access,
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
        let principal = self.resolver.resolve(user);
        let mut roles: Vec<String> = principal.roles.iter().cloned().collect();
        roles.sort();
        let mut audiences: Vec<String> = principal.audiences.iter().cloned().collect();
        audiences.sort();
        Ok(RestResponse::ok(MeResponse {
            subject: user.user_id.clone(),
            roles,
            audiences,
            display_name: field("name").or_else(|| login.clone()),
            avatar_url: field("avatar_url"),
            login,
            is_admin: principal.is_admin,
            permissions,
        }))
    }

    async fn post_query(&self, caller: Caller, body: Query) -> RestResult<QueryResponse> {
        let principal = self.principal_of_caller(&caller);
        let access = self.authorizer.read_predicate(&principal);
        self.query_with(body, access, !principal.is_admin).await
    }

    // ---- public reads (published only) ----

    async fn get_posts(
        &self,
        caller: Caller,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<PostListResponse> {
        self.list_posts(
            StatusFilter::Published,
            tag,
            page,
            per_page,
            self.read_access(&caller),
        )
        .await
    }

    async fn get_posts_by_slug(&self, caller: Caller, slug: String) -> RestResult<Post> {
        let post = self
            .posts
            .get_by_slug(&slug, Visibility::PublishedOnly)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("post not found"))?;
        if !self
            .authorizer
            .authorize(&self.principal_of_caller(&caller), &post.acl, Action::Read)
        {
            return Err(RestError::not_found("post not found"));
        }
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
        self.list_posts(
            parse_status(status),
            None,
            page,
            per_page,
            AccessPredicate::AllowAll,
        )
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
            acl: request.acl.unwrap_or_default(),
            published: request.publish,
            published_at: request.publish.then(|| now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.posts.create(&post).await.map_err(map_repo_err)?;
        self.sync_post_media(&post).await;
        Ok(RestResponse::created(post))
    }

    async fn put_admin_posts_by_id(
        &self,
        user: &AuthenticatedUser,
        id: String,
        request: UpdatePostRequest,
    ) -> RestResult<Post> {
        let mut post = self
            .posts
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("post not found"))?;
        self.authorize_write(user, &post, Action::Write)?;
        if let Some(acl) = request.acl {
            post.acl = acl;
        }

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
        self.sync_post_media(&post).await;
        Ok(RestResponse::ok(post))
    }

    async fn delete_admin_posts_by_id(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<()> {
        let principal = self.resolver.resolve(user);
        let result = delete_or_404(
            self.posts.as_ref(),
            &id,
            "post",
            self.authorizer.as_ref(),
            &principal,
        )
        .await?;
        self.clear_media(&id).await;
        Ok(result)
    }

    async fn post_admin_posts_by_id_publish(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Post> {
        let principal = self.resolver.resolve(user);
        set_published(
            self.posts.as_ref(),
            &id,
            "post",
            true,
            self.authorizer.as_ref(),
            &principal,
        )
        .await
    }

    async fn post_admin_posts_by_id_unpublish(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Post> {
        let principal = self.resolver.resolve(user);
        set_published(
            self.posts.as_ref(),
            &id,
            "post",
            false,
            self.authorizer.as_ref(),
            &principal,
        )
        .await
    }

    // ===================== VIDEOS =====================

    async fn get_videos(
        &self,
        caller: Caller,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<VideoListResponse> {
        self.list_videos(
            StatusFilter::Published,
            tag,
            page,
            per_page,
            self.read_access(&caller),
        )
        .await
    }

    async fn get_videos_by_slug(&self, caller: Caller, slug: String) -> RestResult<Video> {
        let video = self
            .videos
            .get_by_slug(&slug, Visibility::PublishedOnly)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("video not found"))?;
        if !self
            .authorizer
            .authorize(&self.principal_of_caller(&caller), &video.acl, Action::Read)
        {
            return Err(RestError::not_found("video not found"));
        }
        Ok(RestResponse::ok(video))
    }

    async fn get_admin_videos(
        &self,
        _user: &AuthenticatedUser,
        status: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<VideoListResponse> {
        self.list_videos(
            parse_status(status),
            None,
            page,
            per_page,
            AccessPredicate::AllowAll,
        )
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
            acl: request.acl.unwrap_or_default(),
            published: request.publish,
            published_at: request.publish.then(|| now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.videos.create(&video).await.map_err(map_repo_err)?;
        self.sync_video_media(&video).await;
        Ok(RestResponse::created(video))
    }

    async fn put_admin_videos_by_id(
        &self,
        user: &AuthenticatedUser,
        id: String,
        request: UpdateVideoRequest,
    ) -> RestResult<Video> {
        let mut video = self
            .videos
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("video not found"))?;
        self.authorize_write(user, &video, Action::Write)?;
        if let Some(acl) = request.acl {
            video.acl = acl;
        }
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
        self.sync_video_media(&video).await;
        Ok(RestResponse::ok(video))
    }

    async fn delete_admin_videos_by_id(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<()> {
        let principal = self.resolver.resolve(user);
        let result = delete_or_404(
            self.videos.as_ref(),
            &id,
            "video",
            self.authorizer.as_ref(),
            &principal,
        )
        .await?;
        self.clear_media(&id).await;
        Ok(result)
    }

    async fn post_admin_videos_by_id_publish(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Video> {
        let principal = self.resolver.resolve(user);
        set_published(
            self.videos.as_ref(),
            &id,
            "video",
            true,
            self.authorizer.as_ref(),
            &principal,
        )
        .await
    }

    async fn post_admin_videos_by_id_unpublish(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Video> {
        let principal = self.resolver.resolve(user);
        set_published(
            self.videos.as_ref(),
            &id,
            "video",
            false,
            self.authorizer.as_ref(),
            &principal,
        )
        .await
    }

    // ===================== PROJECTS =====================

    async fn get_projects(
        &self,
        caller: Caller,
        tag: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<ProjectListResponse> {
        self.list_projects(
            StatusFilter::Published,
            tag,
            page,
            per_page,
            self.read_access(&caller),
        )
        .await
    }

    async fn get_projects_by_slug(&self, caller: Caller, slug: String) -> RestResult<Project> {
        let project = self
            .projects
            .get_by_slug(&slug, Visibility::PublishedOnly)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("project not found"))?;
        if !self.authorizer.authorize(
            &self.principal_of_caller(&caller),
            &project.acl,
            Action::Read,
        ) {
            return Err(RestError::not_found("project not found"));
        }
        Ok(RestResponse::ok(project))
    }

    async fn get_admin_projects(
        &self,
        _user: &AuthenticatedUser,
        status: Option<String>,
        page: Option<u32>,
        per_page: Option<u32>,
    ) -> RestResult<ProjectListResponse> {
        self.list_projects(
            parse_status(status),
            None,
            page,
            per_page,
            AccessPredicate::AllowAll,
        )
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
            acl: request.acl.unwrap_or_default(),
            published: request.publish,
            published_at: request.publish.then(|| now.clone()),
            created_at: now.clone(),
            updated_at: now,
        };
        self.projects.create(&project).await.map_err(map_repo_err)?;
        self.sync_project_media(&project).await;
        Ok(RestResponse::created(project))
    }

    async fn put_admin_projects_by_id(
        &self,
        user: &AuthenticatedUser,
        id: String,
        request: UpdateProjectRequest,
    ) -> RestResult<Project> {
        let mut project = self
            .projects
            .get_by_id(&id)
            .await
            .map_err(map_repo_err)?
            .ok_or_else(|| RestError::not_found("project not found"))?;
        self.authorize_write(user, &project, Action::Write)?;
        if let Some(acl) = request.acl {
            project.acl = acl;
        }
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
        self.sync_project_media(&project).await;
        Ok(RestResponse::ok(project))
    }

    async fn delete_admin_projects_by_id(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<()> {
        let principal = self.resolver.resolve(user);
        let result = delete_or_404(
            self.projects.as_ref(),
            &id,
            "project",
            self.authorizer.as_ref(),
            &principal,
        )
        .await?;
        self.clear_media(&id).await;
        Ok(result)
    }

    async fn post_admin_projects_by_id_publish(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Project> {
        let principal = self.resolver.resolve(user);
        set_published(
            self.projects.as_ref(),
            &id,
            "project",
            true,
            self.authorizer.as_ref(),
            &principal,
        )
        .await
    }

    async fn post_admin_projects_by_id_unpublish(
        &self,
        user: &AuthenticatedUser,
        id: String,
    ) -> RestResult<Project> {
        let principal = self.resolver.resolve(user);
        set_published(
            self.projects.as_ref(),
            &id,
            "project",
            false,
            self.authorizer.as_ref(),
            &principal,
        )
        .await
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
