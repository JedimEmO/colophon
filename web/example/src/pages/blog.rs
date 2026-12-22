use std::sync::Arc;

use colophon_api::{Post, PostSummary};
use dominator::{html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::Mutable;

use colophon_admin_ui::app::App;
use colophon_admin_ui::components::{page_container, posts_list, section_header_signal, site_text};
use colophon_admin_ui::loadable::{load_into, loadable_view, Loadable};

pub fn blog_list_page(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Vec<PostSummary>>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move {
            app.client
                .get_posts(None, None, None)
                .await
                .map(|r| r.items)
        }
    });

    page_container(vec![
        section_header_signal(
            site_text(&app, |s| s.blog_title.clone()),
            site_text(&app, |s| s.blog_subtitle.clone()),
        ),
        loadable_view(state, posts_list),
    ])
}

pub fn blog_post_page(app: Arc<App>, slug: String) -> Dom {
    let state: Mutable<Loadable<Post>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move { app.client.get_posts_by_slug(slug).await }
    });

    // Reserve viewport height during load so the footer doesn't jump when the
    // short loading state is replaced by the full article (avoids CLS).
    page_container(vec![html!("div", {
        .style("min-height", "100vh")
        .child(loadable_view(state, article_view))
    })])
}

fn article_view(post: Post) -> Dom {
    colophon_admin_ui::routing::set_title(Some(&post.title));
    let date = post.published_at.clone().unwrap_or_default();
    let date = date.split('T').next().unwrap_or("").to_string();
    html!("article", {
        .dwclass!("m-x-auto max-w-3xl p-t-12 flex flex-col gap-4")
        .child(html!("h1", {
            .class("font-display")
            .dwclass!("text-4xl font-extrabold text-woodsmoke-50")
            .text(&post.title)
        }))
        .child(html!("span", {
            .class("font-code")
            .dwclass!("text-xs text-woodsmoke-600")
            .text(&date)
        }))
        // body_html is rendered + sanitized server-side; safe to inject.
        .child(html!("div", {
            .class("prose")
            .prop("innerHTML", post.body_html)
        }))
    })
}
