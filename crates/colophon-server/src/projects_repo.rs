//! SQLite adapter for projects.

use async_trait::async_trait;
use colophon_api::Project;
use sqlx::sqlite::SqlitePool;
use sqlx::{FromRow, QueryBuilder, Sqlite};

use crate::access::AccessPredicate;
use crate::query::{CompiledQuery, push_order, push_where};
use crate::repo::{ContentRepository, ListFilter, RepoError, Visibility};
use crate::sqlite::{is_unique_violation, page_bounds, parse_acl, push_list_filters};

#[derive(FromRow)]
struct ProjectRow {
    id: String,
    slug: String,
    name: String,
    tagline: Option<String>,
    body_markdown: String,
    body_html: String,
    repo_url: Option<String>,
    live_url: Option<String>,
    cover_image_id: Option<String>,
    screenshot_ids: String,
    tech_stack: String,
    featured: bool,
    published: bool,
    published_at: Option<String>,
    created_at: String,
    updated_at: String,
    acl: String,
}

impl ProjectRow {
    fn into_project(self) -> Result<Project, RepoError> {
        Ok(Project {
            id: self.id,
            slug: self.slug,
            name: self.name,
            tagline: self.tagline,
            body_markdown: self.body_markdown,
            body_html: self.body_html,
            repo_url: self.repo_url,
            live_url: self.live_url,
            cover_image_id: self.cover_image_id,
            screenshot_ids: serde_json::from_str(&self.screenshot_ids)?,
            tech_stack: serde_json::from_str(&self.tech_stack)?,
            featured: self.featured,
            published: self.published,
            published_at: self.published_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            acl: parse_acl(&self.acl),
        })
    }
}

pub struct SqliteProjectRepository {
    pool: SqlitePool,
}

impl SqliteProjectRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ContentRepository<Project> for SqliteProjectRepository {
    async fn list(&self, filter: &ListFilter) -> Result<(Vec<Project>, u64), RepoError> {
        let (per_page, offset) = page_bounds(filter);

        // Projects filter on `tech_stack` (their tag-equivalent column).
        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM projects WHERE 1=1");
        push_list_filters(
            &mut count,
            filter.status,
            "projects.tech_stack",
            &filter.tag,
            "projects.acl",
            &filter.access,
        );
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;

        let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM projects WHERE 1=1");
        push_list_filters(
            &mut query,
            filter.status,
            "projects.tech_stack",
            &filter.tag,
            "projects.acl",
            &filter.access,
        );
        query.push(" ORDER BY featured DESC, COALESCE(published_at, created_at) DESC LIMIT ");
        query.push_bind(per_page);
        query.push(" OFFSET ");
        query.push_bind(offset);

        let rows: Vec<ProjectRow> = query
            .build_query_as::<ProjectRow>()
            .fetch_all(&self.pool)
            .await?;
        let projects = rows
            .into_iter()
            .map(ProjectRow::into_project)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((projects, total as u64))
    }

    async fn get_by_slug(
        &self,
        slug: &str,
        visibility: Visibility,
    ) -> Result<Option<Project>, RepoError> {
        let sql = match visibility {
            Visibility::IncludeDrafts => "SELECT * FROM projects WHERE slug = ?",
            Visibility::PublishedOnly => "SELECT * FROM projects WHERE slug = ? AND published = 1",
        };
        let row: Option<ProjectRow> = sqlx::query_as::<_, ProjectRow>(sql)
            .bind(slug)
            .fetch_optional(&self.pool)
            .await?;
        row.map(ProjectRow::into_project).transpose()
    }

    async fn get_by_id(&self, id: &str) -> Result<Option<Project>, RepoError> {
        let row: Option<ProjectRow> =
            sqlx::query_as::<_, ProjectRow>("SELECT * FROM projects WHERE id = ?")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        row.map(ProjectRow::into_project).transpose()
    }

    async fn create(&self, p: &Project) -> Result<(), RepoError> {
        let screenshots = serde_json::to_string(&p.screenshot_ids)?;
        let tech = serde_json::to_string(&p.tech_stack)?;
        let acl = serde_json::to_string(&p.acl)?;
        let result = sqlx::query(
            "INSERT INTO projects \
             (id, slug, name, tagline, body_markdown, body_html, repo_url, live_url, \
              cover_image_id, screenshot_ids, tech_stack, featured, published, published_at, \
              created_at, updated_at, acl) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(&p.id)
        .bind(&p.slug)
        .bind(&p.name)
        .bind(&p.tagline)
        .bind(&p.body_markdown)
        .bind(&p.body_html)
        .bind(&p.repo_url)
        .bind(&p.live_url)
        .bind(&p.cover_image_id)
        .bind(&screenshots)
        .bind(&tech)
        .bind(p.featured)
        .bind(p.published)
        .bind(&p.published_at)
        .bind(&p.created_at)
        .bind(&p.updated_at)
        .bind(&acl)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if is_unique_violation(&e) => Err(RepoError::DuplicateSlug(p.slug.clone())),
            Err(e) => Err(RepoError::Db(e)),
        }
    }

    async fn update(&self, p: &Project) -> Result<(), RepoError> {
        let screenshots = serde_json::to_string(&p.screenshot_ids)?;
        let tech = serde_json::to_string(&p.tech_stack)?;
        let acl = serde_json::to_string(&p.acl)?;
        let result = sqlx::query(
            "UPDATE projects SET \
             slug = ?, name = ?, tagline = ?, body_markdown = ?, body_html = ?, repo_url = ?, \
             live_url = ?, cover_image_id = ?, screenshot_ids = ?, tech_stack = ?, featured = ?, \
             published = ?, published_at = ?, updated_at = ?, acl = ? WHERE id = ?",
        )
        .bind(&p.slug)
        .bind(&p.name)
        .bind(&p.tagline)
        .bind(&p.body_markdown)
        .bind(&p.body_html)
        .bind(&p.repo_url)
        .bind(&p.live_url)
        .bind(&p.cover_image_id)
        .bind(&screenshots)
        .bind(&tech)
        .bind(p.featured)
        .bind(p.published)
        .bind(&p.published_at)
        .bind(&p.updated_at)
        .bind(&acl)
        .bind(&p.id)
        .execute(&self.pool)
        .await;
        match result {
            Ok(_) => Ok(()),
            Err(e) if is_unique_violation(&e) => Err(RepoError::DuplicateSlug(p.slug.clone())),
            Err(e) => Err(RepoError::Db(e)),
        }
    }

    async fn delete(&self, id: &str) -> Result<bool, RepoError> {
        let result = sqlx::query("DELETE FROM projects WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    async fn query(
        &self,
        spec: &CompiledQuery,
        access: &AccessPredicate,
    ) -> Result<(Vec<Project>, u64), RepoError> {
        let mut count = QueryBuilder::<Sqlite>::new("SELECT COUNT(*) FROM projects WHERE ");
        push_where(&mut count, spec, access, "projects.acl");
        let total: i64 = count.build_query_scalar().fetch_one(&self.pool).await?;

        let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM projects WHERE ");
        push_where(&mut query, spec, access, "projects.acl");
        push_order(
            &mut query,
            spec,
            "featured DESC, COALESCE(published_at, created_at) DESC",
        );
        query.push(" LIMIT ");
        query.push_bind(spec.limit);
        query.push(" OFFSET ");
        query.push_bind(spec.offset);

        let rows: Vec<ProjectRow> = query
            .build_query_as::<ProjectRow>()
            .fetch_all(&self.pool)
            .await?;
        let projects = rows
            .into_iter()
            .map(ProjectRow::into_project)
            .collect::<Result<Vec<_>, _>>()?;
        Ok((projects, total as u64))
    }
}
