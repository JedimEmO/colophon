//! Authenticated MCP (Model Context Protocol) server over streamable HTTP,
//! exposing the CMS as tools. Mounted at `/mcp`, gated by a Bearer-token
//! middleware that reuses [`CmsAuthProvider`] and requires `content:write`.
//! Tools call straight into [`CmsServiceImpl`] so they share all the REST
//! behaviour (slugify, markdown render, draft visibility, 404/409 mapping).

use std::sync::Arc;

use axum::{Router, http::request::Parts};
use ras_auth_core::AuthenticatedUser;
use ras_rest_core::RestError;
use rmcp::{
    ErrorData as McpError, Json, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{ServerCapabilities, ServerInfo},
    schemars, tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::auth::CmsAuthProvider;
use crate::media::UploadTickets;
use crate::oauth::resolve_base_url;
use crate::service::CmsServiceImpl;
use colophon_api::{
    CmsServiceTrait, CreatePostRequest, CreateProjectRequest, CreateVideoRequest, MeResponse, Post,
    PostListResponse, Profile, Project, ProjectListResponse, Query, QueryResponse, RenderRequest,
    RenderResponse, SiteSettings, UpdatePostRequest, UpdateProfileRequest, UpdateProjectRequest,
    UpdateSiteSettingsRequest, UpdateVideoRequest, Video, VideoListResponse,
};

const WRITE: &str = "content:write";

#[derive(Clone)]
pub struct CmsTools {
    service: Arc<CmsServiceImpl>,
    uploads: Arc<UploadTickets>,
    public_base_url: Option<String>,
    // Read by the `#[tool_handler]`-generated dispatch (dead-code pass misses it).
    #[allow(dead_code)]
    tool_router: ToolRouter<Self>,
}

/// Map a `RestError` from the service layer onto an MCP error.
fn rest_to_mcp(e: RestError) -> McpError {
    match e.status {
        400 | 404 | 409 | 422 => McpError::invalid_params(e.message, None),
        _ => McpError::internal_error(e.message, None),
    }
}

/// A placeholder admin identity for service calls (the service ignores it;
/// authorization is already enforced by the `/mcp` middleware).
fn admin_user() -> AuthenticatedUser {
    AuthenticatedUser {
        user_id: "mcp".to_string(),
        permissions: std::iter::once(WRITE.to_string()).collect(),
        metadata: None,
    }
}

/// The real authenticated identity the middleware stashed, if present.
fn user_from(ctx: &rmcp::service::RequestContext<RoleServer>) -> AuthenticatedUser {
    ctx.extensions
        .get::<Parts>()
        .and_then(|p| p.extensions.get::<AuthenticatedUser>())
        .cloned()
        .unwrap_or_else(admin_user)
}

#[tool_router]
impl CmsTools {
    pub fn new(
        service: Arc<CmsServiceImpl>,
        uploads: Arc<UploadTickets>,
        public_base_url: Option<String>,
    ) -> Self {
        Self {
            service,
            uploads,
            public_base_url,
            tool_router: Self::tool_router(),
        }
    }

    // ---- posts ----

    #[tool(
        description = "List posts including drafts. Optional status (draft|published) + paging."
    )]
    async fn list_posts(
        &self,
        Parameters(a): Parameters<ListArgs>,
    ) -> Result<Json<PostListResponse>, McpError> {
        let resp = self
            .service
            .get_admin_posts(&admin_user(), a.status, a.page, a.per_page)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Get a single post by id (includes drafts).")]
    async fn get_post(&self, Parameters(a): Parameters<IdArg>) -> Result<Json<Post>, McpError> {
        let resp = self
            .service
            .get_admin_posts_by_id(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Create a post. Send markdown only; the server renders + sanitizes HTML.")]
    async fn create_post(
        &self,
        Parameters(req): Parameters<CreatePostRequest>,
    ) -> Result<Json<Post>, McpError> {
        let resp = self
            .service
            .post_admin_posts(&admin_user(), req)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(
        description = "Update a post by id. Only the provided fields change; empty string clears."
    )]
    async fn update_post(
        &self,
        Parameters(a): Parameters<UpdatePostArgs>,
    ) -> Result<Json<Post>, McpError> {
        let resp = self
            .service
            .put_admin_posts_by_id(&admin_user(), a.id, a.patch)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Publish a post by id.")]
    async fn publish_post(&self, Parameters(a): Parameters<IdArg>) -> Result<Json<Post>, McpError> {
        let resp = self
            .service
            .post_admin_posts_by_id_publish(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Unpublish a post by id (revert to draft).")]
    async fn unpublish_post(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Post>, McpError> {
        let resp = self
            .service
            .post_admin_posts_by_id_unpublish(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Delete a post by id.")]
    async fn delete_post(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Deleted>, McpError> {
        let id = a.id.clone();
        self.service
            .delete_admin_posts_by_id(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(Deleted { deleted: true, id }))
    }

    // ---- videos ----

    #[tool(description = "List videos including drafts. Optional status + paging.")]
    async fn list_videos(
        &self,
        Parameters(a): Parameters<ListArgs>,
    ) -> Result<Json<VideoListResponse>, McpError> {
        let resp = self
            .service
            .get_admin_videos(&admin_user(), a.status, a.page, a.per_page)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Get a single video by id (includes drafts).")]
    async fn get_video(&self, Parameters(a): Parameters<IdArg>) -> Result<Json<Video>, McpError> {
        let resp = self
            .service
            .get_admin_videos_by_id(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Create a video (title + youtube_id + markdown description).")]
    async fn create_video(
        &self,
        Parameters(req): Parameters<CreateVideoRequest>,
    ) -> Result<Json<Video>, McpError> {
        let resp = self
            .service
            .post_admin_videos(&admin_user(), req)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Update a video by id. Only provided fields change; empty string clears.")]
    async fn update_video(
        &self,
        Parameters(a): Parameters<UpdateVideoArgs>,
    ) -> Result<Json<Video>, McpError> {
        let resp = self
            .service
            .put_admin_videos_by_id(&admin_user(), a.id, a.patch)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Publish a video by id.")]
    async fn publish_video(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Video>, McpError> {
        let resp = self
            .service
            .post_admin_videos_by_id_publish(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Unpublish a video by id (revert to draft).")]
    async fn unpublish_video(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Video>, McpError> {
        let resp = self
            .service
            .post_admin_videos_by_id_unpublish(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Delete a video by id.")]
    async fn delete_video(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Deleted>, McpError> {
        let id = a.id.clone();
        self.service
            .delete_admin_videos_by_id(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(Deleted { deleted: true, id }))
    }

    // ---- projects ----

    #[tool(description = "List projects including drafts. Optional status + paging.")]
    async fn list_projects(
        &self,
        Parameters(a): Parameters<ListArgs>,
    ) -> Result<Json<ProjectListResponse>, McpError> {
        let resp = self
            .service
            .get_admin_projects(&admin_user(), a.status, a.page, a.per_page)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Get a single project by id (includes drafts).")]
    async fn get_project(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Project>, McpError> {
        let resp = self
            .service
            .get_admin_projects_by_id(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Create a project (name + markdown body + repo/live urls + tech stack).")]
    async fn create_project(
        &self,
        Parameters(req): Parameters<CreateProjectRequest>,
    ) -> Result<Json<Project>, McpError> {
        let resp = self
            .service
            .post_admin_projects(&admin_user(), req)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(
        description = "Update a project by id. Only provided fields change; empty string clears."
    )]
    async fn update_project(
        &self,
        Parameters(a): Parameters<UpdateProjectArgs>,
    ) -> Result<Json<Project>, McpError> {
        let resp = self
            .service
            .put_admin_projects_by_id(&admin_user(), a.id, a.patch)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Publish a project by id.")]
    async fn publish_project(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Project>, McpError> {
        let resp = self
            .service
            .post_admin_projects_by_id_publish(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Unpublish a project by id (revert to draft).")]
    async fn unpublish_project(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Project>, McpError> {
        let resp = self
            .service
            .post_admin_projects_by_id_unpublish(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Delete a project by id.")]
    async fn delete_project(
        &self,
        Parameters(a): Parameters<IdArg>,
    ) -> Result<Json<Deleted>, McpError> {
        let id = a.id.clone();
        self.service
            .delete_admin_projects_by_id(&admin_user(), a.id)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(Deleted { deleted: true, id }))
    }

    // ---- profile + site + misc ----

    #[tool(description = "Get the about/profile (display name, headline, bio, socials).")]
    async fn get_profile(&self) -> Result<Json<Profile>, McpError> {
        let resp = self.service.get_profile().await.map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(
        description = "Update the about/profile. Only provided fields change; empty string clears."
    )]
    async fn update_profile(
        &self,
        Parameters(req): Parameters<UpdateProfileRequest>,
    ) -> Result<Json<Profile>, McpError> {
        let resp = self
            .service
            .put_admin_profile(&admin_user(), req)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Get the editable site settings (home hero, nav, footer, page headers).")]
    async fn get_site(&self) -> Result<Json<SiteSettings>, McpError> {
        let resp = self.service.get_site().await.map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(
        description = "Update site settings (front-page copy + chrome). Only provided fields change."
    )]
    async fn update_site(
        &self,
        Parameters(req): Parameters<UpdateSiteSettingsRequest>,
    ) -> Result<Json<SiteSettings>, McpError> {
        let resp = self
            .service
            .put_admin_site(&admin_user(), req)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(
        description = "Get a one-time address to upload an image to (PNG, JPEG, WebP or GIF, up \
                       to 10 MiB, valid for 10 minutes). Send the file as the raw body of a PUT, \
                       e.g. `curl -T photo.jpg <upload_url>`. The answer has a `file_id`: use it \
                       as `cover_image_id` or in `screenshot_ids`, or show the image in markdown \
                       with `![alt](/api/media/download/<file_id>)`."
    )]
    async fn upload_image(
        &self,
        Parameters(a): Parameters<UploadImageArgs>,
        ctx: rmcp::service::RequestContext<RoleServer>,
    ) -> Result<Json<UploadAddress>, McpError> {
        let headers = ctx
            .extensions
            .get::<Parts>()
            .map(|parts| parts.headers.clone())
            .unwrap_or_default();
        let origin = resolve_base_url(self.public_base_url.as_deref(), &headers);
        let path = self.uploads.issue(a.file_name);
        Ok(Json(UploadAddress {
            upload_url: format!("{origin}{path}"),
        }))
    }

    #[tool(description = "Render markdown to sanitized HTML using the site's pipeline.")]
    async fn render_markdown(
        &self,
        Parameters(req): Parameters<RenderRequest>,
    ) -> Result<Json<RenderResponse>, McpError> {
        let resp = self
            .service
            .post_admin_render(&admin_user(), req)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(description = "Return the authenticated identity calling this MCP server.")]
    async fn whoami(
        &self,
        ctx: rmcp::service::RequestContext<RoleServer>,
    ) -> Result<Json<MeResponse>, McpError> {
        let user = user_from(&ctx);
        let resp = self.service.get_me(&user).await.map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }

    #[tool(
        description = "Run a typed query over a content collection. The query is a struct: \
                       content_type (post|video|project) + optional filter (and/or/not, compare, \
                       in, contains, is_defined/is_null, matches), order, slice, and projection. \
                       Runs with admin scope (drafts + all audiences). Rows are JSON objects, each \
                       tagged with `_type`."
    )]
    async fn query(
        &self,
        Parameters(q): Parameters<Query>,
    ) -> Result<Json<QueryResponse>, McpError> {
        let resp = self
            .service
            .query_with(q, crate::access::AccessPredicate::AllowAll, false)
            .await
            .map_err(rest_to_mcp)?;
        Ok(Json(resp.body))
    }
}

#[tool_handler]
impl ServerHandler for CmsTools {
    fn get_info(&self) -> ServerInfo {
        // `ServerInfo` is `#[non_exhaustive]`; start from Default and set fields.
        let mut info = ServerInfo::default();
        info.instructions = Some(
            "colophon CMS authoring tools. All operations require an admin bearer token."
                .to_string(),
        );
        info.capabilities = ServerCapabilities::builder().enable_tools().build();
        info
    }
}

// ---------------------------------------------------------------------------
// Argument wrappers (only where a tool needs an id + body or filters)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IdArg {
    /// Opaque content id (UUID).
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListArgs {
    /// Filter by publication status: "draft", "published", or omit for all.
    pub status: Option<String>,
    pub page: Option<u32>,
    pub per_page: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdatePostArgs {
    pub id: String,
    pub patch: UpdatePostRequest,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateVideoArgs {
    pub id: String,
    pub patch: UpdateVideoRequest,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateProjectArgs {
    pub id: String,
    pub patch: UpdateProjectRequest,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UploadImageArgs {
    /// The name to keep the image under, e.g. "photo.jpg".
    pub file_name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UploadAddress {
    pub upload_url: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Deleted {
    pub deleted: bool,
    pub id: String,
}

// ---------------------------------------------------------------------------
// HTTP wiring (Bearer `content:write` via the shared auth middleware)
// ---------------------------------------------------------------------------

/// Build the `/mcp` streamable-HTTP router, auth-gated and reusing the service.
/// When `oauth` is `Some`, an unauthenticated request gets a `WWW-Authenticate`
/// header so MCP clients can discover the OAuth server and log in via browser;
/// `None` keeps the bare-401 behaviour (local dev / tests).
pub fn mcp_router(
    service: Arc<CmsServiceImpl>,
    uploads: Arc<UploadTickets>,
    public_base_url: Option<String>,
    auth: CmsAuthProvider,
    allowed_hosts: Vec<String>,
    oauth: Option<crate::oauth::OAuthDiscovery>,
) -> Router {
    let config = StreamableHttpServerConfig::default().with_allowed_hosts(allowed_hosts);
    let svc = StreamableHttpService::new(
        move || {
            Ok(CmsTools::new(
                service.clone(),
                uploads.clone(),
                public_base_url.clone(),
            ))
        },
        Arc::new(LocalSessionManager::default()),
        config,
    );
    let state = crate::auth::McpAuthState { auth, oauth };
    Router::new()
        .nest_service("/mcp", svc)
        .layer(axum::middleware::from_fn_with_state(
            state,
            crate::auth::require_content_write_mcp,
        ))
}
