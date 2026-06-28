//! SQLite adapter for the singleton site-settings row. Stored as a JSON blob so
//! adding a field is a code-only change; reads merge the stored JSON over
//! `SiteSettings::default()`, so new fields get defaults and customized fields
//! survive schema evolution.

use async_trait::async_trait;
use colophon_api::SiteSettings;
use sqlx::sqlite::SqlitePool;

use crate::repo::{RepoError, SiteSettingsRepository};

pub struct SqliteSiteSettingsRepository {
    pool: SqlitePool,
}

impl SqliteSiteSettingsRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl SiteSettingsRepository for SqliteSiteSettingsRepository {
    async fn get(&self) -> Result<SiteSettings, RepoError> {
        let row: Option<(String,)> = sqlx::query_as("SELECT data FROM site_settings WHERE id = 1")
            .fetch_optional(&self.pool)
            .await?;
        let Some((json,)) = row else {
            return Ok(SiteSettings::default());
        };
        // Merge stored fields over the defaults so missing/new keys are filled.
        let mut base = serde_json::to_value(SiteSettings::default())?;
        if let (Some(base_obj), Ok(serde_json::Value::Object(stored))) = (
            base.as_object_mut(),
            serde_json::from_str::<serde_json::Value>(&json),
        ) {
            for (k, v) in stored {
                base_obj.insert(k, v);
            }
        }
        Ok(serde_json::from_value(base)?)
    }

    async fn update(&self, settings: &SiteSettings) -> Result<(), RepoError> {
        let data = serde_json::to_string(settings)?;
        sqlx::query(
            "INSERT INTO site_settings (id, data) VALUES (1, ?) \
             ON CONFLICT(id) DO UPDATE SET data = excluded.data",
        )
        .bind(&data)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
