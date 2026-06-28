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

use axum::Router;
use colophon_api::CmsServiceBuilder;
use ras_auth_core::AuthProvider;
use sqlx::sqlite::SqlitePool;

use crate::markdown::MarkdownRenderer;
use crate::media_refs::SqliteMediaReferenceRepository;
use crate::profile_repo::SqliteProfileRepository;
use crate::projects_repo::SqliteProjectRepository;
use crate::service::CmsServiceImpl;
use crate::site_repo::SqliteSiteSettingsRepository;
use crate::sqlite::SqlitePostRepository;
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
/// Layers the optional-principal middleware: it authenticates the bearer *if
/// present* (never rejecting) and scopes the resolved principal as a task-local,
/// so the `UNAUTHORIZED` read/query handlers can apply per-document access
/// control. The principal resolver matches the service's (overridable) one.
pub fn build_router<A: AuthProvider + Clone + 'static>(service: CmsServiceImpl, auth: A) -> Router {
    let resolver = service.principal_resolver();
    let auth_arc: Arc<dyn AuthProvider> = Arc::new(auth.clone());
    let router = CmsServiceBuilder::new(service).auth_provider(auth).build();
    router.layer(axum::middleware::from_fn_with_state(
        crate::access::PrincipalState {
            auth: auth_arc,
            resolver,
        },
        crate::access::optional_principal_mw,
    ))
}
