//! SQLite adapter for videos.

use async_trait::async_trait;
use colophon_api::Video;
use sqlx::sqlite::SqlitePool;
use sqlx::{FromRow, QueryBuilder, Sqlite};

use crate::access::AccessPredicate;
use crate::query::{CompiledQuery, push_order, push_where};
use crate::repo::{ContentRepository, ListFilter, RepoError, Visibility};
use crate::sqlite::{is_unique_violation, page_bounds, parse_acl, push_list_filters};

#[derive(FromRow)]
struct VideoRow {
    id: String,
    slug: String,
    title: String,
    youtube_id: String,
    description_markdown: String,
    description_html: String,
    thumbnail_url: Option<String>,
    duration_seconds: Option<i64>,
    tags: String,
    published: bool,
    published_at: Option<String>,
    created_at: String,
    updated_at: String,
    acl: String,
}

impl VideoRow {
    fn into_video(self) -> Result<Video, RepoError> {
        Ok(Video {
            id: self.id,
            slug: self.slug,
            title: self.title,
            youtube_id: self.youtube_id,
            description_markdown: self.description_markdown,
            description_html: self.description_html,
            thumbnail_url: self.thumbnail_url,
            duration_seconds: self.duration_seconds.map(|d| d as u32),
            tags: serde_json::from_str(&self.tags)?,
            published: self.published,
            published_at: self.published_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            acl: parse_acl(&self.acl),
        })
    }
}

pub struct SqliteVideoRepository {
    pool: SqlitePool,
}

impl SqliteVideoRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ContentRepository<Video> for SqliteVideoRepository {
    async fn list(&self, filter: &ListFilter) -> Result<(Vec<Video>, u64), RepoError> {
        let (per_page, offset) = page_bounds(filter);

        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM videos WHERE 1=1");
        push_list_filters(
            &mut count,
            filter.status,
            "videos.tags",
            &filter.tag,
            "videos.acl",
            &filter.access,
        );
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;

        let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM videos WHERE 1=1");
        push_list_filters(
            &mut query,
            filter.status,
            "videos.tags",
            &filter.tag,
            "videos.acl",
            &filter.access,
        );
        query.push(" ORDER BY COALESCE(published_at, created_at) DESC LIMIT ");
        query.push_bind(per_page);
        query.push(" OFFSET ");
        query.push_bind(offset);

        let rows: Vec<VideoRow> = query
            .build_query_as::<VideoRow>()
            .fetch_all(&self.pool)
            .await?;
        let videos = rows
            .into_iter()
            .map(VideoRow::into_video)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((videos, total as u64))
    }

    async fn get_by_slug(
        &self,
        slug: &str,
        visibility: Visibility,
    ) -> Result<Option<Video>, RepoError> {
        let sql = match visibility {
            Visibility::IncludeDrafts => "SELECT * FROM videos WHERE slug = ?",
            Visibility::PublishedOnly => "SELECT * FROM videos WHERE slug = ? AND published = 1",
        };
        let row: Option<VideoRow> = sqlx::query_as::<_, VideoRow>(sql)
            .bind(slug)
            .fetch_optional(&self.pool)
            .await?;
        row.map(VideoRow::into_video).transpose()
    }

    async fn get_by_id(&self, id: &str) -> Result<Option<Video>, RepoError> {
        let row: Option<VideoRow> =
            sqlx::query_as::<_, VideoRow>("SELECT * FROM videos WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        row.map(VideoRow::into_video).transpose()
    }

    async fn create(&self, v: &Video) -> Result<(), RepoError> {
        let tags = serde_json::to_string(&v.tags)?;
        let acl = serde_json::to_string(&v.acl)?;
        let result = sqlx::query(
            "INSERT INTO videos \
             (id, slug, title, youtube_id, description_markdown, description_html, thumbnail_url, \
              duration_seconds, tags, published, published_at, created_at, updated_at, acl) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(&v.id)
        .bind(&v.slug)
        .bind(&v.title)
        .bind(&v.youtube_id)
        .bind(&v.description_markdown)
        .bind(&v.description_html)
        .bind(&v.thumbnail_url)
        .bind(v.duration_seconds.map(|d| d as i64))
        .bind(&tags)
        .bind(v.published)
        .bind(&v.published_at)
        .bind(&v.created_at)
        .bind(&v.updated_at)
        .bind(&acl)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if is_unique_violation(&e) => Err(RepoError::DuplicateSlug(v.slug.clone())),
            Err(e) => Err(RepoError::Db(e)),
        }
    }

    async fn update(&self, v: &Video) -> Result<(), RepoError> {
        let tags = serde_json::to_string(&v.tags)?;
        let acl = serde_json::to_string(&v.acl)?;
        let result = sqlx::query(
            "UPDATE videos SET \
             slug = ?, title = ?, youtube_id = ?, description_markdown = ?, description_html = ?, \
             thumbnail_url = ?, duration_seconds = ?, tags = ?, published = ?, published_at = ?, \
             updated_at = ?, acl = ? WHERE id = ?",
        )
        .bind(&v.slug)
        .bind(&v.title)
        .bind(&v.youtube_id)
        .bind(&v.description_markdown)
        .bind(&v.description_html)
        .bind(&v.thumbnail_url)
        .bind(v.duration_seconds.map(|d| d as i64))
        .bind(&tags)
        .bind(v.published)
        .bind(&v.published_at)
        .bind(&v.updated_at)
        .bind(&acl)
        .bind(&v.id)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if is_unique_violation(&e) => Err(RepoError::DuplicateSlug(v.slug.clone())),
            Err(e) => Err(RepoError::Db(e)),
        }
    }

    async fn delete(&self, id: &str) -> Result<bool, RepoError> {
        let result = sqlx::query("DELETE FROM videos WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    async fn query(
        &self,
        spec: &CompiledQuery,
        access: &AccessPredicate,
    ) -> Result<(Vec<Video>, u64), RepoError> {
        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM videos WHERE ");
        push_where(&mut count, spec, access, "videos.acl");
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;

        let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM videos WHERE ");
        push_where(&mut query, spec, access, "videos.acl");
        push_order(&mut query, spec, "COALESCE(published_at, created_at) DESC");
        query.push(" LIMIT ");
        query.push_bind(spec.limit);
        query.push(" OFFSET ");
        query.push_bind(spec.offset);

        let rows: Vec<VideoRow> = query
            .build_query_as::<VideoRow>()
            .fetch_all(&self.pool)
            .await?;
        let videos = rows
            .into_iter()
            .map(VideoRow::into_video)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((videos, total as u64))
    }
}
