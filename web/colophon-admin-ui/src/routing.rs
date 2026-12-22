//! Addresses. A public page lives at a real path (`/blog/my-post`), which the
//! server answers with the page's own title and link preview. The admin stays
//! behind a hash (`#/admin/...`) on whatever page it was opened from.
//!
//! A host builds its router on [`address`], puts [`handle_links`] on its root
//! element, and names its pages with [`set_title`].

use std::cell::OnceCell;

use dominator::routing::{go_to_url, url};
use dominator::{events, DomBuilder, EventOptions};
use futures_signals::signal::{Signal, SignalExt};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, EventTarget, HtmlAnchorElement, ScrollBehavior, ScrollToOptions};

const ADMIN: &str = "#/admin";
/// Paths that the server answers itself.
const SERVER: [&str; 5] = ["api", "auth", "mcp", "oauth", ".well-known"];

/// Where we are: the path of a public page without a trailing slash, or the
/// hash of an admin page without its query. Changes only when that does.
///
/// An address in the form `/#/blog/my-post` means `/blog/my-post`, and is
/// rewritten in the address bar.
pub fn address() -> impl Signal<Item = String> {
    url()
        .signal_ref(|current| {
            let Ok(url) = web_sys::Url::new(current) else {
                return "/".to_string();
            };
            let (address, rewritten) = resolve(&url.pathname(), &url.hash());
            if rewritten {
                if let Some(history) = web_sys::window().and_then(|w| w.history().ok()) {
                    let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&address));
                }
            }
            address
        })
        .dedupe_cloned()
}

/// The address, and whether it came from the hash of a public page.
fn resolve(path: &str, hash: &str) -> (String, bool) {
    let hash = hash.split('?').next().unwrap_or_default();
    if is_admin(hash) {
        return (hash.to_string(), false);
    }
    match hash.strip_prefix('#').filter(|h| h.starts_with('/')) {
        Some(path) => (trimmed(path), true),
        None => (trimmed(path), false),
    }
}

fn is_admin(hash: &str) -> bool {
    hash.strip_prefix(ADMIN)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?']))
}

fn trimmed(path: &str) -> String {
    match path.trim_end_matches('/') {
        "" => "/".to_string(),
        path => path.to_string(),
    }
}

/// Whether the SPA has the page at `path`, as far as the path can tell.
fn is_page(path: &str) -> bool {
    let first = path.split('/').nth(1).unwrap_or_default();
    let is_file = path
        .rsplit('/')
        .next()
        .is_some_and(|last| last.contains('.'));
    !SERVER.contains(&first) && !is_file
}

/// Follows links to public pages without loading the document again, wherever
/// in `dom` they are, rendered Markdown included. Everything else about a link
/// stays with the browser: other sites, files, new tabs, and modifier keys.
///
/// The new page starts at the top, unless the link has `data-keep-scroll`.
pub fn handle_links<A>(dom: DomBuilder<A>) -> DomBuilder<A>
where
    A: AsRef<EventTarget>,
{
    dom.event_with_options(&EventOptions::preventable(), |event: events::Click| {
        if event.ctrl_key() || event.shift_key() || event.alt_key() {
            return;
        }
        let Some(link) = event
            .dyn_target::<Element>()
            .and_then(|target| target.closest("a[href]").ok().flatten())
            .and_then(|link| link.dyn_into::<HtmlAnchorElement>().ok())
        else {
            return;
        };
        let Some(window) = web_sys::window() else {
            return;
        };
        let here = window.location();
        if !link.target().is_empty()
            || link.has_attribute("download")
            || here.origin().ok().as_deref() != Some(&link.origin())
        {
            return;
        }
        let hash = link.hash();
        let (path, _) = resolve(&link.pathname(), &hash);
        // The admin's links, and anchors within a page.
        if is_admin(&path) || (!hash.is_empty() && !hash.starts_with("#/")) || !is_page(&path) {
            return;
        }
        event.prevent_default();
        let target = format!("{path}{}", link.search());
        let shown = format!(
            "{}{}{}",
            here.pathname().unwrap_or_default(),
            here.search().unwrap_or_default(),
            here.hash().unwrap_or_default()
        );
        if target != shown {
            go_to_url(&target);
        }
        if !link.has_attribute("data-keep-scroll") {
            let top = ScrollToOptions::new();
            top.set_top(0.0);
            top.set_behavior(ScrollBehavior::Instant);
            window.scroll_to_with_scroll_to_options(&top);
        }
    })
}

thread_local! {
    static SITE_NAME: OnceCell<String> = const { OnceCell::new() };
}

/// Names the page in the browser's tab, the way the server does. Without a
/// title it is the front page, which goes by the name of the site.
pub fn set_title(title: Option<&str>) {
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let site = SITE_NAME.with(|name| {
        name.get_or_init(|| {
            document
                .query_selector("meta[property='og:site_name']")
                .ok()
                .flatten()
                .and_then(|meta| meta.get_attribute("content"))
                // A document without a preview, such as a 404, has only the name.
                .unwrap_or_else(|| document.title())
        })
        .clone()
    });
    match title {
        Some(title) => document.set_title(&format!("{title} | {site}")),
        None => document.set_title(&site),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_public_page_has_a_path_and_the_admin_a_hash() {
        let at = |path, hash| resolve(path, hash);
        assert_eq!(at("/blog/x/", ""), ("/blog/x".into(), false));
        assert_eq!(at("/", "#section"), ("/".into(), false));
        assert_eq!(at("/", "#/blog/x"), ("/blog/x".into(), true));
        assert_eq!(at("/blog/x", "#/"), ("/".into(), true));
        assert_eq!(at("/blog", "#/admin?token=t"), ("#/admin".into(), false));
        assert_eq!(at("/", "#/admin/edit/1"), ("#/admin/edit/1".into(), false));
        assert_eq!(at("/", "#/administrivia"), ("/administrivia".into(), true));
    }

    #[test]
    fn the_server_and_files_are_not_pages() {
        assert!(is_page("/") && is_page("/blog/x") && is_page("/apiary"));
        assert!(!is_page("/api/v1/health") && !is_page("/auth/login") && !is_page("/card.jpg"));
    }
}
