//! Serves the SPA document at the public pages' own addresses (`/blog/my-post`),
//! with the title, description and picture that link previews and search
//! engines read. They don't run the SPA, so the server has to write them.
//!
//! The block replaces the `<title>` of the built `index.html`, and that title is
//! taken as the name of the site. A build with a `card.jpg` at its root uses it
//! as the picture of pages that have none of their own.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::response::{Html, IntoResponse, Response};
use colophon_api::CmsServiceTrait;
use ras_auth_core::Caller;
use tower_http::services::{ServeDir, ServeFile};

use crate::oauth::resolve_base_url;
use crate::service::CmsServiceImpl;

/// What a link preview shows for one page.
#[derive(Debug, Clone, Default)]
pub struct PageMeta {
    /// Empty for the front page, which goes by the name of the site.
    pub title: String,
    pub description: String,
    /// An absolute URL, or a path on this site.
    pub image: Option<String>,
    /// Set for articles, as RFC 3339.
    pub published_at: Option<String>,
}

/// Describes the pages that a host adds to colophon's own. Gets the path
/// without a trailing slash, and returns `None` for a path that isn't its page.
pub type HostPages = Arc<dyn Fn(&str) -> Option<PageMeta> + Send + Sync>;

struct Pages {
    service: Arc<CmsServiceImpl>,
    host: HostPages,
    public_base_url: Option<String>,
    document: Option<Document>,
    files: ServeDir<tower_http::set_status::SetStatus<ServeFile>>,
}

/// The built `index.html`, split around its `<title>` element.
struct Document {
    before: String,
    site_name: String,
    after: String,
    default_image: Option<String>,
}

impl Document {
    fn load(dist: &Path) -> Option<Self> {
        let html = std::fs::read_to_string(dist.join("index.html")).ok()?;
        let (before, rest) = html.split_once("<title>")?;
        let (site_name, after) = rest.split_once("</title>")?;
        Some(Self {
            before: before.to_string(),
            site_name: site_name.trim().to_string(),
            after: after.to_string(),
            default_image: dist
                .join("card.jpg")
                .is_file()
                .then(|| "/card.jpg".to_string()),
        })
    }

    /// The document with `page`'s head. `site_name` comes from HTML and is
    /// escaped already; everything else is text.
    fn render(&self, page: &PageMeta, base: &str, path: &str) -> String {
        let site = &self.site_name;
        let title = escape(&page.title);
        let (full_title, title) = if title.is_empty() {
            (site.clone(), site.clone())
        } else {
            (format!("{title} | {site}"), title)
        };
        let description = escape(&page.description);
        let url = escape(&format!("{base}{path}"));
        let kind = if page.published_at.is_some() {
            "article"
        } else {
            "website"
        };
        let mut head = format!(
            r#"<title>{full_title}</title>
<meta name="description" content="{description}">
<link rel="canonical" href="{url}">
<meta property="og:type" content="{kind}">
<meta property="og:site_name" content="{site}">
<meta property="og:title" content="{title}">
<meta property="og:description" content="{description}">
<meta property="og:url" content="{url}">
"#
        );
        if let Some(at) = &page.published_at {
            let at = escape(at);
            head.push_str(&format!(
                "<meta property=\"article:published_time\" content=\"{at}\">\n"
            ));
        }
        match page.image.as_ref().or(self.default_image.as_ref()) {
            Some(image) => {
                let image = match image.starts_with('/') {
                    true => escape(&format!("{base}{image}")),
                    false => escape(image),
                };
                head.push_str(&format!(
                    "<meta property=\"og:image\" content=\"{image}\">\n\
                     <meta name=\"twitter:card\" content=\"summary_large_image\">\n"
                ));
            }
            None => head.push_str("<meta name=\"twitter:card\" content=\"summary\">\n"),
        }
        format!("{}{head}{}", self.before, self.after)
    }
}

/// The fallback for every path that no other route claims: a page's address
/// gets the document, a file's gets the file, and the rest is a 404 that still
/// carries the document, so the SPA can say so.
pub fn router(
    service: Arc<CmsServiceImpl>,
    host: HostPages,
    public_base_url: Option<String>,
    frontend_dist: &str,
) -> Router {
    let dist = Path::new(frontend_dist);
    Router::new().fallback(serve).with_state(Arc::new(Pages {
        service,
        host,
        public_base_url,
        document: Document::load(dist),
        files: ServeDir::new(dist).not_found_service(ServeFile::new(dist.join("index.html"))),
    }))
}

async fn serve(State(pages): State<Arc<Pages>>, request: Request) -> Response {
    if let Some(document) = &pages.document
        && matches!(*request.method(), Method::GET | Method::HEAD)
    {
        let path = match request.uri().path().trim_end_matches('/') {
            "" => "/",
            path => path,
        };
        if let Some(page) = pages.describe(path).await {
            let base = resolve_base_url(pages.public_base_url.as_deref(), request.headers());
            return Html(document.render(&page, &base, path)).into_response();
        }
    }
    match pages.files.clone().try_call(request).await {
        Ok(response) => response.into_response(),
        Err(error) => {
            tracing::error!(%error, "could not serve a file");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

impl Pages {
    /// `None` when `path` isn't a page that everyone may see. Previews are
    /// public, so a restricted post is described no more than a missing one.
    async fn describe(&self, path: &str) -> Option<PageMeta> {
        if let Some(page) = (self.host)(path) {
            return Some(page);
        }
        let anyone = Caller::Anonymous;
        let segments: Vec<&str> = path.split('/').skip(1).collect();
        match segments[..] {
            ["blog", slug] => {
                let post = self
                    .service
                    .get_posts_by_slug(anyone, slug.to_string())
                    .await
                    .ok()?
                    .body;
                Some(PageMeta {
                    title: post.title,
                    description: post.excerpt.unwrap_or_default(),
                    image: post.cover_image_id.as_deref().and_then(media_url),
                    published_at: post.published_at.or(Some(post.created_at)),
                })
            }
            ["projects", slug] => {
                let project = self
                    .service
                    .get_projects_by_slug(anyone, slug.to_string())
                    .await
                    .ok()?
                    .body;
                Some(PageMeta {
                    title: project.name,
                    description: project.tagline.unwrap_or_default(),
                    image: project.cover_image_id.as_deref().and_then(media_url),
                    published_at: None,
                })
            }
            _ => {
                let site = self.service.get_site().await.ok()?.body;
                let (title, description) = match segments[..] {
                    [""] => (String::new(), site.hero_subtitle),
                    ["blog"] | ["tag", _] => (site.blog_title, site.blog_subtitle),
                    ["videos"] => (site.videos_title, site.videos_subtitle),
                    ["projects"] => (site.projects_title, site.projects_subtitle),
                    ["about"] => (site.about_title, site.about_subtitle),
                    _ => return None,
                };
                Some(PageMeta {
                    title,
                    description,
                    ..PageMeta::default()
                })
            }
        }
    }
}

fn media_url(id: &str) -> Option<String> {
    let id = id.trim();
    (!id.is_empty()).then(|| format!("/api/media/download/{id}"))
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
