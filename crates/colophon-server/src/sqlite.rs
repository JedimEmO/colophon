//! SQLite adapter for the post repository, plus pool/migration setup.

use std::str::FromStr;
use std::time::Duration;

use async_trait::async_trait;
use colophon_api::{Acl, Post};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};
use sqlx::{FromRow, QueryBuilder, Sqlite};

use crate::access::AccessPredicate;
use crate::query::{CompiledQuery, push_order, push_where};
use crate::repo::{ContentRepository, ListFilter, RepoError, StatusFilter, Visibility};

/// Run the embedded migrations against a pool.
pub async fn run_migrations(pool: &SqlitePool) -> anyhow::Result<()> {
    sqlx::migrate!("../../migrations").run(pool).await?;
    Ok(())
}

/// True for in-memory SQLite URLs (e.g. `sqlite::memory:`, `...mode=memory...`).
fn is_in_memory(database_url: &str) -> bool {
    database_url.contains(":memory:") || database_url.contains("mode=memory")
}

/// Open the pool (creating + migrating the database if needed). Supports both
/// file-backed databases and in-memory ones (`DATABASE_URL=sqlite::memory:`).
///
/// In-memory requires `max_connections(1)` plus a pinned, non-expiring
/// connection: otherwise each pooled connection would get its own empty
/// database, and an idle/expired connection closing would drop all data. WAL and
/// create-if-missing only apply to file databases.
pub async fn init_pool(database_url: &str) -> anyhow::Result<SqlitePool> {
    let in_memory = is_in_memory(database_url);

    let mut options = SqliteConnectOptions::from_str(database_url)?
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    if !in_memory {
        options = options
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal);
    }

    let pool = if in_memory {
        SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?
    } else {
        SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?
    };

    run_migrations(&pool).await?;
    Ok(pool)
}

/// A migrated, shared in-memory pool (used by tests and any caller that wants a
/// throwaway database). Delegates to `init_pool` for one code path.
pub async fn memory_pool() -> anyhow::Result<SqlitePool> {
    init_pool("sqlite::memory:").await
}

#[derive(FromRow)]
struct PostRow {
    id: String,
    slug: String,
    title: String,
    excerpt: Option<String>,
    body_markdown: String,
    body_html: String,
    tags: String,
    cover_image_id: Option<String>,
    published: bool,
    published_at: Option<String>,
    created_at: String,
    updated_at: String,
    acl: String,
}

impl PostRow {
    fn into_post(self) -> Result<Post, RepoError> {
        Ok(Post {
            id: self.id,
            slug: self.slug,
            title: self.title,
            excerpt: self.excerpt,
            body_markdown: self.body_markdown,
            body_html: self.body_html,
            tags: serde_json::from_str(&self.tags)?,
            cover_image_id: self.cover_image_id,
            published: self.published,
            published_at: self.published_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            acl: parse_acl(&self.acl),
        })
    }
}

/// Parse a stored ACL JSON blob; empty/invalid text defaults to public-read.
pub(crate) fn parse_acl(s: &str) -> Acl {
    serde_json::from_str(s).unwrap_or_default()
}

pub(crate) fn status_clause(status: StatusFilter) -> &'static str {
    match status {
        StatusFilter::All => "",
        StatusFilter::Published => " AND published = 1",
        StatusFilter::Draft => " AND published = 0",
    }
}

/// Append the shared `WHERE` filters (status + optional tag membership) onto a
/// list/count query whose base already ends in `WHERE 1=1`. `tag_column` is a
/// trusted, hard-coded `table.column` (e.g. `"posts.tags"`); the tag *value* is
/// always bound, never interpolated. This is the single source of truth for the
/// tag filter across all content repositories.
pub(crate) fn push_list_filters(
    qb: &mut QueryBuilder<'_, Sqlite>,
    status: StatusFilter,
    tag_column: &str,
    tag: &Option<String>,
    acl_column: &str,
    access: &AccessPredicate,
) {
    qb.push(status_clause(status));
    if let Some(tag) = tag {
        qb.push(" AND EXISTS (SELECT 1 FROM json_each(");
        qb.push(tag_column); // trusted constant, not user input
        qb.push(") WHERE json_each.value = ");
        qb.push_bind(tag.clone());
        qb.push(")");
    }
    qb.push(" AND ");
    access.push_sql(qb, acl_column);
}

/// Clamp + offset for a list query, shared by every content repository.
pub(crate) fn page_bounds(filter: &ListFilter) -> (i64, i64) {
    let per_page = filter.per_page.clamp(1, 100) as i64;
    let offset = (filter.page.max(1) as i64 - 1) * per_page;
    (per_page, offset)
}

pub(crate) fn is_unique_violation(err: &sqlx::Error) -> bool {
    err.as_database_error()
        .map(|db| db.is_unique_violation())
        .unwrap_or(false)
}

pub struct SqlitePostRepository {
    pool: SqlitePool,
}

impl SqlitePostRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ContentRepository<Post> for SqlitePostRepository {
    async fn list(&self, filter: &ListFilter) -> Result<(Vec<Post>, u64), RepoError> {
        let (per_page, offset) = page_bounds(filter);

        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM posts WHERE 1=1");
        push_list_filters(
            &mut count,
            filter.status,
            "posts.tags",
            &filter.tag,
            "posts.acl",
            &filter.access,
        );
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;

        let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM posts WHERE 1=1");
        push_list_filters(
            &mut query,
            filter.status,
            "posts.tags",
            &filter.tag,
            "posts.acl",
            &filter.access,
        );
        query.push(" ORDER BY COALESCE(published_at, created_at) DESC LIMIT ");
        query.push_bind(per_page);
        query.push(" OFFSET ");
        query.push_bind(offset);

        let rows: Vec<PostRow> = query
            .build_query_as::<PostRow>()
            .fetch_all(&self.pool)
            .await?;
        let posts = rows
            .into_iter()
            .map(PostRow::into_post)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((posts, total as u64))
    }

    async fn get_by_slug(
        &self,
        slug: &str,
        visibility: Visibility,
    ) -> Result<Option<Post>, RepoError> {
        let sql = match visibility {
            Visibility::IncludeDrafts => "SELECT * FROM posts WHERE slug = ?",
            Visibility::PublishedOnly => "SELECT * FROM posts WHERE slug = ? AND published = 1",
        };
        let row: Option<PostRow> = sqlx::query_as::<_, PostRow>(sql)
            .bind(slug)
            .fetch_optional(&self.pool)
            .await?;
        row.map(PostRow::into_post).transpose()
    }

    async fn get_by_id(&self, id: &str) -> Result<Option<Post>, RepoError> {
        let row: Option<PostRow> = sqlx::query_as::<_, PostRow>("SELECT * FROM posts WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        row.map(PostRow::into_post).transpose()
    }

    async fn create(&self, post: &Post) -> Result<(), RepoError> {
        let tags = serde_json::to_string(&post.tags)?;
        let acl = serde_json::to_string(&post.acl)?;
        let result = sqlx::query(
            "INSERT INTO posts \
             (id, slug, title, excerpt, body_markdown, body_html, tags, cover_image_id, \
              published, published_at, created_at, updated_at, acl) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(&post.id)
        .bind(&post.slug)
        .bind(&post.title)
        .bind(&post.excerpt)
        .bind(&post.body_markdown)
        .bind(&post.body_html)
        .bind(&tags)
        .bind(&post.cover_image_id)
        .bind(post.published)
        .bind(&post.published_at)
        .bind(&post.created_at)
        .bind(&post.updated_at)
        .bind(&acl)
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(e) if is_unique_violation(&e) => Err(RepoError::DuplicateSlug(post.slug.clone())),
            Err(e) => Err(RepoError::Db(e)),
        }
    }

    async fn update(&self, post: &Post) -> Result<(), RepoError> {
        let tags = serde_json::to_string(&post.tags)?;
        let acl = serde_json::to_string(&post.acl)?;
        let result = sqlx::query(
            "UPDATE posts SET \
             slug = ?, title = ?, excerpt = ?, body_markdown = ?, body_html = ?, tags = ?, \
             cover_image_id = ?, published = ?, published_at = ?, updated_at = ?, acl = ? \
             WHERE id = ?",
        )
        .bind(&post.slug)
        .bind(&post.title)
        .bind(&post.excerpt)
        .bind(&post.body_markdown)
        .bind(&post.body_html)
        .bind(&tags)
        .bind(&post.cover_image_id)
        .bind(post.published)
        .bind(&post.published_at)
        .bind(&post.updated_at)
        .bind(&acl)
        .bind(&post.id)
        .execute(&self.pool)
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(e) if is_unique_violation(&e) => Err(RepoError::DuplicateSlug(post.slug.clone())),
            Err(e) => Err(RepoError::Db(e)),
        }
    }

    async fn delete(&self, id: &str) -> Result<bool, RepoError> {
        let result = sqlx::query("DELETE FROM posts WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    async fn query(
        &self,
        spec: &CompiledQuery,
        access: &AccessPredicate,
    ) -> Result<(Vec<Post>, u64), RepoError> {
        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM posts WHERE ");
        push_where(&mut count, spec, access, "posts.acl");
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;

        let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM posts WHERE ");
        push_where(&mut query, spec, access, "posts.acl");
        push_order(&mut query, spec, "COALESCE(published_at, created_at) DESC");
        query.push(" LIMIT ");
        query.push_bind(spec.limit);
        query.push(" OFFSET ");
        query.push_bind(spec.offset);

        let rows: Vec<PostRow> = query
            .build_query_as::<PostRow>()
            .fetch_all(&self.pool)
            .await?;
        let posts = rows
            .into_iter()
            .map(PostRow::into_post)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((posts, total as u64))
    }
}
