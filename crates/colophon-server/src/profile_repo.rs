//! SQLite adapter for the singleton profile row.

use async_trait::async_trait;
use colophon_api::Profile;
use sqlx::FromRow;
use sqlx::sqlite::SqlitePool;

use crate::repo::{ProfileRepository, RepoError};

#[derive(FromRow)]
struct ProfileRow {
    display_name: String,
    headline: Option<String>,
    bio_markdown: String,
    bio_html: String,
    avatar_image_id: Option<String>,
    email: Option<String>,
    social_links: String,
    updated_at: String,
}

pub struct SqliteProfileRepository {
    pool: SqlitePool,
}

impl SqliteProfileRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProfileRepository for SqliteProfileRepository {
    async fn get(&self) -> Result<Profile, RepoError> {
        let row: Option<ProfileRow> =
            sqlx::query_as::<_, ProfileRow>("SELECT * FROM profile WHERE id = 1")
                .fetch_optional(&self.pool)
                .await?;
        Ok(match row {
            Some(r) => Profile {
                display_name: r.display_name,
                headline: r.headline,
                bio_markdown: r.bio_markdown,
                bio_html: r.bio_html,
                avatar_image_id: r.avatar_image_id,
                email: r.email,
                social_links: serde_json::from_str(&r.social_links)?,
                updated_at: r.updated_at,
            },
            None => Profile {
                display_name: "Admin".to_string(),
                headline: None,
                bio_markdown: String::new(),
                bio_html: String::new(),
                avatar_image_id: None,
                email: None,
                social_links: Vec::new(),
                updated_at: String::new(),
            },
        })
    }

    async fn update(&self, p: &Profile) -> Result<(), RepoError> {
        let links = serde_json::to_string(&p.social_links)?;
        sqlx::query(
            "INSERT INTO profile \
             (id, display_name, headline, bio_markdown, bio_html, avatar_image_id, email, \
              social_links, updated_at) \
             VALUES (1,?,?,?,?,?,?,?,?) \
             ON CONFLICT(id) DO UPDATE SET \
             display_name=excluded.display_name, headline=excluded.headline, \
             bio_markdown=excluded.bio_markdown, bio_html=excluded.bio_html, \
             avatar_image_id=excluded.avatar_image_id, email=excluded.email, \
             social_links=excluded.social_links, updated_at=excluded.updated_at",
        )
        .bind(&p.display_name)
        .bind(&p.headline)
        .bind(&p.bio_markdown)
        .bind(&p.bio_html)
        .bind(&p.avatar_image_id)
        .bind(&p.email)
        .bind(&links)
        .bind(&p.updated_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
