//! Persistence ports (domain interfaces). Adapters live in `infra` modules
//! (e.g. `sqlite`). Handlers depend on these traits, never on a concrete DB.
//!
//! The three sluggable content types (posts, videos, projects) share one
//! generic [`ContentRepository<T>`] so the admin CRUD/publish handlers and the
//! SQL list filter live in exactly one place. Profile is a singleton with its
//! own minimal port.

use async_trait::async_trait;
use colophon_api::{Post, Profile, Project, SiteSettings, Video};
use thiserror::Error;

use crate::access::AccessPredicate;
use crate::query::CompiledQuery;

#[derive(Debug, Error)]
pub enum RepoError {
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("duplicate slug: {0}")]
    DuplicateSlug(String),
}

/// Which publication states a list query should include.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFilter {
    All,
    Published,
    Draft,
}

/// Whether a slug lookup may return unpublished (draft) content. Public reads
/// pass `PublishedOnly`; the admin/editor paths pass `IncludeDrafts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    PublishedOnly,
    IncludeDrafts,
}

#[derive(Debug, Clone)]
pub struct ListFilter {
    pub status: StatusFilter,
    pub tag: Option<String>,
    pub page: u32,
    pub per_page: u32,
    /// Per-document read access filter (anonymous ⇒ public-only; admin ⇒ all).
    pub access: AccessPredicate,
}

/// A sluggable, paginated, publishable content type. One trait, three impls —
/// the per-type SQL adapters differ only in their row mapping and column lists.
#[async_trait]
pub trait ContentRepository<T>: Send + Sync {
    /// Returns a page of items plus the total count of matching rows.
    async fn list(&self, filter: &ListFilter) -> Result<(Vec<T>, u64), RepoError>;
    /// Run a compiled typed query, ANDing the access predicate into the `WHERE`.
    /// Returns a page of items plus the total of matching (access-filtered) rows.
    async fn query(
        &self,
        spec: &CompiledQuery,
        access: &AccessPredicate,
    ) -> Result<(Vec<T>, u64), RepoError>;
    async fn get_by_slug(&self, slug: &str, visibility: Visibility)
    -> Result<Option<T>, RepoError>;
    async fn get_by_id(&self, id: &str) -> Result<Option<T>, RepoError>;
    async fn create(&self, item: &T) -> Result<(), RepoError>;
    async fn update(&self, item: &T) -> Result<(), RepoError>;
    /// Returns true if a row was deleted.
    async fn delete(&self, id: &str) -> Result<bool, RepoError>;
}

/// Profile / about is a singleton: no list, no slug.
#[async_trait]
pub trait ProfileRepository: Send + Sync {
    async fn get(&self) -> Result<Profile, RepoError>;
    async fn update(&self, profile: &Profile) -> Result<(), RepoError>;
}

/// Site settings is a singleton holding the editable front-page copy.
#[async_trait]
pub trait SiteSettingsRepository: Send + Sync {
    async fn get(&self) -> Result<SiteSettings, RepoError>;
    async fn update(&self, settings: &SiteSettings) -> Result<(), RepoError>;
}

/// Content with a publish lifecycle, so the admin publish/unpublish handlers
/// can be written once and reused across every content type.
pub trait Publishable {
    /// Apply a publish-state transition: set `published`, stamp `published_at`
    /// on first publish (never cleared on unpublish, so the original date
    /// survives a draft round-trip), and always bump `updated_at`.
    fn apply_published(&mut self, published: bool, now: &str);
}

macro_rules! impl_publishable {
    ($($t:ty),+ $(,)?) => {$(
        impl Publishable for $t {
            fn apply_published(&mut self, published: bool, now: &str) {
                self.published = published;
                if published && self.published_at.is_none() {
                    self.published_at = Some(now.to_string());
                }
                self.updated_at = now.to_string();
            }
        }
    )+};
}

impl_publishable!(Post, Video, Project);

/// Access to a content item's ACL, so the generic publish/delete helpers can
/// authorize a write without knowing the concrete type.
pub trait HasAcl {
    fn acl(&self) -> &colophon_api::Acl;
}

macro_rules! impl_has_acl {
    ($($t:ty),+ $(,)?) => {$(
        impl HasAcl for $t {
            fn acl(&self) -> &colophon_api::Acl { &self.acl }
        }
    )+};
}

impl_has_acl!(Post, Video, Project);
