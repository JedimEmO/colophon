//! Media reference tracking: which content references which media blob. The
//! download guard derives a blob's access from the **live** ACL of its referrers
//! (see [`crate::service::CmsServiceImpl::media_allows_read`]), so this table
//! only stores the linkage — never a cached ACL.

use async_trait::async_trait;
use sqlx::sqlite::SqlitePool;

use crate::repo::RepoError;

/// A `(content_type, content_id)` that references a media blob.
pub type Referrer = (String, String);

#[async_trait]
pub trait MediaReferenceRepository: Send + Sync {
    /// Replace every reference recorded for one content item.
    async fn set_references(
        &self,
        content_type: &str,
        content_id: &str,
        media_ids: &[String],
    ) -> Result<(), RepoError>;
    /// Drop all references for a (deleted) content item.
    async fn clear_references(&self, content_id: &str) -> Result<(), RepoError>;
    /// The content items referencing a media blob.
    async fn referrers(&self, media_id: &str) -> Result<Vec<Referrer>, RepoError>;
    /// Remove every reference (for a full reconcile/backfill).
    async fn clear_all(&self) -> Result<(), RepoError>;
}

pub struct SqliteMediaReferenceRepository {
    pool: SqlitePool,
}

impl SqliteMediaReferenceRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MediaReferenceRepository for SqliteMediaReferenceRepository {
    async fn set_references(
        &self,
        content_type: &str,
        content_id: &str,
        media_ids: &[String],
    ) -> Result<(), RepoError> {
        // Clear-then-insert in one transaction: a partial failure leaves the item
        // with *no* references, which the guard treats as admin-only (fail closed).
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM media_references WHERE content_id = ?")
            .bind(content_id)
            .execute(&mut *tx)
            .await?;
        for media_id in media_ids {
            sqlx::query(
                "INSERT OR IGNORE INTO media_references (media_id, content_id, content_type) \
                 VALUES (?,?,?)",
            )
            .bind(media_id)
            .bind(content_id)
            .bind(content_type)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn clear_references(&self, content_id: &str) -> Result<(), RepoError> {
        sqlx::query("DELETE FROM media_references WHERE content_id = ?")
            .bind(content_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn referrers(&self, media_id: &str) -> Result<Vec<Referrer>, RepoError> {
        let rows: Vec<Referrer> = sqlx::query_as(
            "SELECT content_type, content_id FROM media_references WHERE media_id = ?",
        )
        .bind(media_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    async fn clear_all(&self) -> Result<(), RepoError> {
        sqlx::query("DELETE FROM media_references")
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
