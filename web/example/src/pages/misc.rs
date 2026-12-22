//! Videos, projects, and about pages — fetched from the public read endpoints.

use std::sync::Arc;

use colophon_api::{Profile, Project, ProjectSummary, SocialLink, VideoSummary};
use dominator::{html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::Mutable;

use colophon_admin_ui::app::App;
use colophon_admin_ui::components::{
    empty_view, page_container, project_card, project_detail, section_header,
    section_header_signal, site_text, video_facade,
};
use colophon_admin_ui::loadable::{load_into, loadable_view, Loadable};

pub fn videos_page(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Vec<VideoSummary>>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move {
            app.client
                .get_videos(None, None, None)
                .await
                .map(|r| r.items)
        }
    });
    page_container(vec![
        section_header_signal(
            site_text(&app, |s| s.videos_title.clone()),
            site_text(&app, |s| s.videos_subtitle.clone()),
        ),
        loadable_view(state, |items| {
            if items.is_empty() {
                return empty_view("No videos yet.");
            }
            html!("div", {
                .dwclass!("flex flex-col gap-8 p-t-8")
                .apply(colophon_admin_ui::reveal::reveal_on_scroll)
                .children(items.into_iter().map(video_block))
            })
        }),
    ])
}

fn video_block(v: VideoSummary) -> Dom {
    html!("div", {
        .dwclass!("flex flex-col gap-2")
        .child(video_facade(&v.youtube_id, &v.title, v.thumbnail_url.as_deref()))
        .child(html!("span", {
            .dwclass!("text-l font-extrabold text-woodsmoke-50")
            .text(&v.title)
        }))
    })
}

pub fn projects_page(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Vec<ProjectSummary>>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move {
            app.client
                .get_projects(None, None, None)
                .await
                .map(|r| r.items)
        }
    });
    page_container(vec![
        section_header_signal(
            site_text(&app, |s| s.projects_title.clone()),
            site_text(&app, |s| s.projects_subtitle.clone()),
        ),
        loadable_view(state, |items| {
            if items.is_empty() {
                return empty_view("No projects yet.");
            }
            html!("div", {
                .dwclass!("grid @md:grid-cols-3 @<md:grid-cols-1 gap-4 p-t-8")
                .apply(colophon_admin_ui::reveal::reveal_on_scroll)
                .children(items.into_iter().map(project_card))
            })
        }),
    ])
}

pub fn project_page(app: Arc<App>, slug: String) -> Dom {
    let state: Mutable<Loadable<Project>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move { app.client.get_projects_by_slug(slug).await }
    });

    // Reserve a viewport-height region while loading so the footer stays below the
    // fold — otherwise the short "Loading…" → tall-article swap shoves the footer
    // down and racks up layout shift (CLS).
    page_container(vec![html!("div", {
        .style("min-height", "100vh")
        .child(loadable_view(state, |project| {
            colophon_admin_ui::routing::set_title(Some(&project.name));
            project_detail(project)
        }))
    })])
}

pub fn about_page(app: Arc<App>) -> Dom {
    let state: Mutable<Loadable<Profile>> = Mutable::new(Loadable::Loading);
    load_into(state.clone(), {
        let app = app.clone();
        move || async move { app.client.get_profile().await }
    });
    page_container(vec![
        section_header_signal(
            site_text(&app, |s| s.about_title.clone()),
            site_text(&app, |s| s.about_subtitle.clone()),
        ),
        loadable_view(state, about_view),
    ])
}

fn about_view(p: Profile) -> Dom {
    let headline = p.headline.clone().unwrap_or_default();
    let has_headline = !headline.is_empty();
    html!("div", {
        .dwclass!("flex flex-col gap-4 p-t-8")
        .apply_if(has_headline, move |b| {
            b.child(html!("p", { .dwclass!("text-l text-woodsmoke-300").text(&headline) }))
        })
        .child(html!("div", { .class("prose").prop("innerHTML", p.bio_html) }))
        .child(html!("div", {
            .dwclass!("flex flex-row gap-4 p-t-2")
            .children(p.social_links.into_iter().map(social_link))
        }))
    })
}

fn social_link(link: SocialLink) -> Dom {
    html!("a", {
        .attr("href", &link.url)
        .attr("target", "_blank")
        .attr("rel", "noopener")
        .dwclass!("text-sm text-apple-400")
        .text(&link.label)
    })
}

pub fn not_found() -> Dom {
    page_container(vec![section_header("Not found", "That page doesn't exist")])
}
