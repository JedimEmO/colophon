//! colophon CMS backend library. Exposes the modules and a router builder so
//! integration tests can construct the real Axum app with a test auth provider
//! and an in-memory database.

pub mod access;
pub mod auth;
pub mod auth_routes;
pub mod backup;
pub mod config;
pub mod github;
pub mod markdown;
pub mod mcp;
pub mod media;
pub mod media_refs;
pub mod oauth;
pub mod pages;
pub mod permissions;
pub mod profile_repo;
pub mod projects_repo;
pub mod query;
pub mod repo;
pub mod seed;
pub mod service;
pub mod site_repo;
pub mod sqlite;
pub mod videos_repo;

use std::sync::Arc;

use anyhow::{Result, anyhow};
use axum::Router;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use colophon_api::CmsServiceBuilder;
use ras_auth_core::AuthProvider;
use ras_identity_session::{JwtAlgorithm, JwtAuthProvider, SessionConfig, SessionService};
use sqlx::sqlite::SqlitePool;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;

use crate::auth::{CmsAuthProvider, StaticTokenAuthProvider};
use crate::auth_routes::{AuthState, auth_router};
use crate::config::AppConfig;
use crate::github::GithubIdentityProvider;
use crate::markdown::{MarkdownRenderer, PulldownSyntectRenderer};
use crate::media::{MediaServiceImpl, MediaStorage};
use crate::media_refs::SqliteMediaReferenceRepository;
use crate::permissions::GitHubAllowlistPermissions;
use crate::profile_repo::SqliteProfileRepository;
use crate::projects_repo::SqliteProjectRepository;
use crate::service::CmsServiceImpl;
use crate::site_repo::SqliteSiteSettingsRepository;
use crate::sqlite::{SqlitePostRepository, init_pool};
use crate::videos_repo::SqliteVideoRepository;

/// Assemble the CMS service with SQLite-backed repositories sharing one pool.
pub fn service_from_pool(pool: SqlitePool, renderer: Arc<dyn MarkdownRenderer>) -> CmsServiceImpl {
    CmsServiceImpl::new(
        Arc::new(SqlitePostRepository::new(pool.clone())),
        Arc::new(SqliteVideoRepository::new(pool.clone())),
        Arc::new(SqliteProjectRepository::new(pool.clone())),
        Arc::new(SqliteProfileRepository::new(pool.clone())),
        Arc::new(SqliteSiteSettingsRepository::new(pool.clone())),
        renderer,
        Arc::new(SqliteMediaReferenceRepository::new(pool)),
    )
}

/// Build the Axum router for the CMS service with the given auth provider.
///
/// Public reads/query are declared `OPTIONAL_AUTH` in the contract, so RAS
/// resolves the optional caller per-request (bearer if present, never rejecting)
/// and hands it to the read handlers as a `ras_auth_core::Caller`. No middleware
/// or task-local is needed — the service maps the caller to a principal and
/// applies per-document access control directly.
pub fn build_router<A: AuthProvider + 'static>(service: CmsServiceImpl, auth: A) -> Router {
    CmsServiceBuilder::new(service).auth_provider(auth).build()
}

/// Assemble and serve the full colophon application from a resolved config.
///
/// This is the batteries-included host entrypoint: it wires the data pool,
/// domain service, media upload/download (ACL-guarded), the authenticated MCP
/// server, GitHub OAuth2 + MCP OAuth, backup/restore, the SPA fallback, and the
/// security-header/CSP layers, then serves with graceful shutdown. A host binary
/// only needs `run(AppConfig::from_env()).await` (see `main.rs`).
pub async fn run(cfg: AppConfig) -> Result<()> {
    run_with(cfg, Host::default()).await
}

/// What a host adds to colophon.
pub struct Host {
    /// Describes the SPA's public pages that colophon doesn't know, so they work
    /// at their own address and get a link preview.
    pub pages: pages::HostPages,
    /// Routes of the host's own. They get the security headers, but no
    /// authentication; a path that colophon already serves panics at startup.
    pub routes: Router,
}

impl Default for Host {
    fn default() -> Self {
        Self {
            pages: Arc::new(|_| None),
            routes: Router::new(),
        }
    }
}

/// [`run`], for a host with pages or routes of its own.
pub async fn run_with(cfg: AppConfig, host: Host) -> Result<()> {
    // --- data + domain ---
    let pool = init_pool(&cfg.database_url).await?;
    let renderer: Arc<dyn MarkdownRenderer> = Arc::new(PulldownSyntectRenderer::new());
    if cfg.seed_demo {
        crate::seed::seed_demo(&pool, renderer.as_ref()).await?;
    }
    let media_storage = Arc::new(MediaStorage::new(cfg.uploads_dir.clone(), pool.clone()));
    let service = service_from_pool(pool.clone(), renderer.clone());
    // A shared service instance (same pool) for the MCP tools + the media guard.
    let mcp_service = Arc::new(service_from_pool(pool.clone(), renderer.clone()));
    // Backfill/heal the media-reference table from existing content, so the
    // download guard can derive each blob's access from the content using it.
    mcp_service.reconcile_media_references().await?;

    let page_service = mcp_service.clone();

    // The dev bearer token is a static god-mode credential — refuse to honor it
    // outside development, even if it's left set in the environment.
    let dev_api_token = match (cfg.dev_api_token.clone(), cfg.is_dev()) {
        (Some(_), false) => {
            tracing::error!(
                "DEV_API_TOKEN is set but APP_ENV != development — ignoring it (static-token \
                 auth is disabled in production)"
            );
            None
        }
        (token, _) => token,
    };
    if dev_api_token.is_some() {
        tracing::warn!("DEV_API_TOKEN set: bearer writes enabled for local authoring");
    }

    // --- GitHub OAuth2 chain (optional) ---
    let mut session_service_opt = None;
    let mut github_opt = None;
    if let (Some(client_id), Some(client_secret)) = (
        cfg.github_client_id.clone(),
        cfg.github_client_secret.clone(),
    ) {
        let jwt_secret = cfg
            .jwt_secret
            .clone()
            .ok_or_else(|| anyhow!("JWT_SECRET is required when GitHub OAuth2 is configured"))?;
        if cfg.admin_github_ids.is_empty() && cfg.admin_github_logins.is_empty() {
            tracing::warn!("no ADMIN_GITHUB_IDS/LOGINS set — nobody will get content:write");
        }

        let session_config = SessionConfig {
            jwt_secret,
            jwt_ttl: chrono::Duration::hours(cfg.jwt_ttl_hours),
            refresh_enabled: false,
            enforce_active_sessions: false,
            algorithm: JwtAlgorithm::HS256,
        };
        let perms = Arc::new(GitHubAllowlistPermissions::new(
            cfg.admin_github_ids.clone(),
            cfg.admin_github_logins.clone(),
        ));
        let session_service =
            Arc::new(SessionService::new(session_config)?.with_permissions(perms));

        let github = Arc::new(GithubIdentityProvider::new(
            client_id,
            client_secret,
            cfg.redirect_uri.clone(),
        ));
        session_service
            .register_provider(Box::new((*github).clone()))
            .await;

        session_service_opt = Some(session_service);
        github_opt = Some(github);
        tracing::info!("GitHub OAuth2 enabled — admin login at /auth/login");
    } else if dev_api_token.is_some() {
        tracing::warn!("GitHub OAuth2 not configured — /auth/login uses DEV_API_TOKEN (local dev)");
    } else {
        tracing::warn!(
            "no auth configured (set GITHUB_CLIENT_ID/SECRET + JWT_SECRET, or DEV_API_TOKEN)"
        );
    }

    // Auth provider factory — the REST and media routers each need their own.
    let make_auth = || {
        let dev = dev_api_token
            .clone()
            .map(|t| StaticTokenAuthProvider::new(t, "dev-admin", ["content:write".to_string()]));
        let jwt = session_service_opt.clone().map(JwtAuthProvider::new);
        CmsAuthProvider::new(dev, jwt)
    };

    // MCP OAuth2 authorization server (browser login for MCP clients). Bridges
    // to the same GitHub login, so it only exists when GitHub OAuth2 is wired up.
    let oauth_state: Option<Arc<crate::oauth::OAuthState>> = if cfg.mcp_oauth_enabled {
        github_opt.clone().map(|gh| {
            Arc::new(crate::oauth::OAuthState::new(
                gh,
                cfg.public_base_url.clone(),
                cfg.jwt_ttl_hours * 3600,
            ))
        })
    } else {
        None
    };

    let mut app = build_router(service, make_auth());

    // Media upload/download. Upload is admin-gated by the macro; download is
    // ACL-guarded (cookie or bearer) so a restricted post's images are protected
    // — a blob is served only to a caller some referencing content admits.
    let media_router =
        colophon_api::MediaServiceBuilder::new(MediaServiceImpl::new(media_storage.clone()))
            .auth_provider(make_auth())
            .build()
            .layer(axum::middleware::from_fn_with_state(
                crate::media::MediaGuardState {
                    service: mcp_service.clone(),
                    auth: Arc::new(make_auth()),
                },
                crate::media::media_acl_guard,
            ));
    app = app.merge(media_router);

    // Authenticated MCP server at /mcp (Bearer content:write). Built before the
    // auth router consumes `session_service_opt` (make_auth borrows it). Merged
    // before the global layers so security headers / tracing / dev-CORS wrap it.
    if cfg.mcp_enabled {
        // When OAuth is on, a 401 from /mcp advertises the authorization server.
        let mcp_oauth = oauth_state.as_ref().map(|_| crate::oauth::OAuthDiscovery {
            public_base_url: cfg.public_base_url.clone(),
        });
        let uploads = Arc::new(crate::media::UploadTickets::new(media_storage));
        app = app.merge(crate::media::ticket_router(uploads.clone()));
        app = app.merge(crate::mcp::mcp_router(
            mcp_service,
            uploads,
            cfg.public_base_url.clone(),
            make_auth(),
            cfg.mcp_allowed_hosts.clone(),
            mcp_oauth,
        ));
        tracing::info!("MCP server enabled at /mcp (Bearer content:write)");
    }

    // OAuth2 discovery + authorization endpoints for MCP clients.
    if let Some(oauth) = &oauth_state {
        app = app.merge(crate::oauth::oauth_router(oauth.clone()));
        tracing::info!("MCP OAuth enabled — browser login at /oauth/authorize");
    }

    // Backup / restore over the API — a file_service! (auth via the macro,
    // content:write), routes /api/v1/admin/backup + /restore.
    let backup_router = colophon_api::BackupServiceBuilder::new(
        crate::backup::BackupServiceImpl::new(pool.clone(), cfg.uploads_dir.clone().into()),
    )
    .auth_provider(make_auth())
    .build();
    app = app.merge(backup_router);

    // Always mount auth routes; /auth/login routes to GitHub or the dev token.
    app = app.merge(auth_router(AuthState {
        session_service: session_service_opt,
        github: github_opt,
        dev_token: dev_api_token.clone(),
        oauth: oauth_state,
        // `__Host-`/`Secure` cookie in production; plain over http in dev.
        cookie_secure: !cfg.is_dev(),
        session_ttl_secs: cfg.jwt_ttl_hours * 3600,
    }));

    app = app.merge(host.routes);

    // Serve the built SPA; /api/* and /auth/* take precedence (merged above).
    let spa = pages::router(
        page_service,
        host.pages,
        cfg.public_base_url.clone(),
        &cfg.frontend_dist,
    );
    app = app.fallback_service(spa).layer(TraceLayer::new_for_http());

    // Hide the OpenAPI docs/spec outside development (they're baked in at compile
    // time via `serve_docs: true`, so gate them at the edge).
    if !cfg.is_dev() {
        app = app.layer(middleware::from_fn(block_docs));
    }

    // Security headers on every response (incl. the SPA document and media).
    // The CSP carries a hash of Trunk's inline bootstrap so `script-src` needs
    // no `'unsafe-inline'`; it's computed once from the built index.html.
    let csp = HeaderValue::from_str(&build_csp(&cfg.frontend_dist, &cfg.frame_src))
        .unwrap_or_else(|_| HeaderValue::from_static("default-src 'self'"));
    app = app.layer(middleware::from_fn(move |req, next| {
        let csp = csp.clone();
        security_headers(req, next, csp)
    }));

    // In dev the SPA is served from a separate Trunk origin, so allow CORS.
    if cfg.is_dev() {
        app = app.layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods(Any)
                .allow_headers(Any),
        );
    }

    let addr = format!("{}:{}", cfg.bind_host, cfg.bind_port);
    tracing::info!("colophon listening on http://{addr}");
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

/// Resolve on Ctrl-C (SIGINT) *or* SIGTERM, so `systemctl stop`/Docker stop
/// (which send SIGTERM) still trigger the graceful WAL-checkpoint shutdown.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "could not install SIGTERM handler");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}

/// Build the Content-Security-Policy for the single-origin production deploy.
/// Permits the wasm bundle, dwind's injected styles, same-origin (self-hosted)
/// fonts and media, and YouTube embeds — and nothing else (no external scripts,
/// no framing, no third-party origins), except that `frame_src` adds origins the
/// SPA may embed. `script-src` includes a sha256 of Trunk's
/// inline module bootstrap (extracted from the built index.html) instead of
/// `'unsafe-inline'`.
fn build_csp(frontend_dist: &str, frame_src: &[String]) -> String {
    let script_src = match inline_bootstrap_hash(frontend_dist) {
        Some(hash) => format!("script-src 'self' 'wasm-unsafe-eval' '{hash}'"),
        None => "script-src 'self' 'wasm-unsafe-eval'".to_string(),
    };
    let frame_src: String = frame_src
        .iter()
        // A stray `;` or space would let one entry rewrite the rest of the policy.
        .filter(|origin| {
            let ok = !origin.contains([';', ' ', '\t']);
            if !ok {
                tracing::warn!("FRAME_SRC: ignoring invalid origin {origin:?}");
            }
            ok
        })
        .map(|origin| format!(" {origin}"))
        .collect();
    format!(
        "{script_src}; \
         default-src 'self'; \
         style-src 'self' 'unsafe-inline'; \
         font-src 'self'; \
         img-src 'self' data: https:; \
         connect-src 'self'; \
         frame-src https://www.youtube-nocookie.com https://www.youtube.com{frame_src}; \
         base-uri 'self'; \
         form-action 'self'; \
         frame-ancestors 'none'; \
         object-src 'none'"
    )
}

/// Compute the CSP `'sha256-…'` source for Trunk's inline `<script>` bootstrap,
/// hashing the exact text content the browser will hash. Returns `None` if the
/// built SPA isn't present (e.g. dev, where Trunk serves the document itself).
fn inline_bootstrap_hash(frontend_dist: &str) -> Option<String> {
    use base64::Engine;
    use sha2::{Digest, Sha256};

    let html = std::fs::read_to_string(format!("{frontend_dist}/index.html")).ok()?;
    let open = html.find("<script")?;
    let body_start = html[open..].find('>')? + open + 1;
    let body_end = html[body_start..].find("</script>")? + body_start;
    let body = &html[body_start..body_end];
    let digest = Sha256::digest(body.as_bytes());
    Some(format!(
        "sha256-{}",
        base64::engine::general_purpose::STANDARD.encode(digest)
    ))
}

/// Apply hardening headers to every response.
async fn security_headers(req: Request, next: Next, csp: HeaderValue) -> Response {
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::CONTENT_SECURITY_POLICY, csp);
    res
}

/// In production, 404 the docs/OpenAPI surface (`/api/v1/docs` + its spec).
async fn block_docs(req: Request, next: Next) -> Response {
    if req.uri().path().starts_with("/api/v1/docs") {
        return StatusCode::NOT_FOUND.into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::build_csp;

    fn frame_src(origins: &[&str]) -> String {
        let origins: Vec<String> = origins.iter().map(|o| o.to_string()).collect();
        build_csp("/nonexistent", &origins)
            .split("; ")
            .find(|directive| directive.starts_with("frame-src"))
            .unwrap()
            .to_string()
    }

    #[test]
    fn frame_src_adds_configured_origins_to_youtube() {
        let youtube = "frame-src https://www.youtube-nocookie.com https://www.youtube.com";
        assert_eq!(frame_src(&[]), youtube);
        assert_eq!(
            frame_src(&["https://games.example.com"]),
            format!("{youtube} https://games.example.com")
        );
    }

    #[test]
    fn frame_src_entries_cannot_add_directives() {
        let csp = build_csp("/nonexistent", &["https://a.example; script-src *".into()]);
        assert!(!csp.contains("script-src *"));
        assert!(!csp.contains("a.example"));
    }
}
