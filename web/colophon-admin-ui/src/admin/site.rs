//! Admin editor for the site-wide copy (home hero, section titles, nav/footer,
//! page headers). A flat settings form — no markdown body — that writes through
//! `PUT /api/v1/admin/site` and updates the live `app.site` on success so the
//! public pages reflect the change immediately.

use std::rc::Rc;
use std::sync::Arc;

use colophon_api::{SiteSettings, UpdateSiteSettingsRequest};
use dominator::{clone, events, html, with_node, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::{Mutable, SignalExt};
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlTextAreaElement;

use super::{admin_shell, clear_dirty, mark_dirty, text_field, SaveStatus};
use crate::app::App;
use crate::components::{page_container, section_header};
use crate::loadable::{load_into, loadable_view, Loadable};

pub fn admin_site(app: Arc<App>) -> Dom {
    admin_shell(app, |app| {
        let state: Mutable<Loadable<SiteSettings>> = Mutable::new(Loadable::Loading);
        load_into(state.clone(), {
            let app = app.clone();
            move || async move { app.client.get_site().await }
        });
        loadable_view(state, clone!(app => move |s| site_form(app.clone(), s)))
    })
}

fn site_form(app: Arc<App>, s: SiteSettings) -> Dom {
    clear_dirty();

    // One bound text field per setting.
    let nav_brand = Mutable::new(s.nav_brand);
    let footer_text = Mutable::new(s.footer_text);
    let hero_kicker = Mutable::new(s.hero_kicker);
    let hero_title = Mutable::new(s.hero_title);
    let hero_highlight = Mutable::new(s.hero_highlight);
    let hero_subtitle = Mutable::new(s.hero_subtitle);
    let hero_primary_label = Mutable::new(s.hero_primary_label);
    let hero_primary_href = Mutable::new(s.hero_primary_href);
    let hero_secondary_label = Mutable::new(s.hero_secondary_label);
    let hero_secondary_href = Mutable::new(s.hero_secondary_href);
    let home_writing_title = Mutable::new(s.home_writing_title);
    let home_video_title = Mutable::new(s.home_video_title);
    let home_projects_title = Mutable::new(s.home_projects_title);
    let cta_title = Mutable::new(s.cta_title);
    let cta_highlight = Mutable::new(s.cta_highlight);
    let cta_subtitle = Mutable::new(s.cta_subtitle);
    let blog_title = Mutable::new(s.blog_title);
    let blog_subtitle = Mutable::new(s.blog_subtitle);
    let videos_title = Mutable::new(s.videos_title);
    let videos_subtitle = Mutable::new(s.videos_subtitle);
    let projects_title = Mutable::new(s.projects_title);
    let projects_subtitle = Mutable::new(s.projects_subtitle);
    let about_title = Mutable::new(s.about_title);
    let about_subtitle = Mutable::new(s.about_subtitle);
    let status = Mutable::new(SaveStatus::Idle);

    let fields = vec![
        group("Branding"),
        text_field("Nav brand", &nav_brand),
        textarea_field("Footer text", &footer_text),
        group("Home — hero"),
        text_field("Kicker", &hero_kicker),
        text_field("Title", &hero_title),
        text_field("Title highlight (accent)", &hero_highlight),
        textarea_field("Subtitle", &hero_subtitle),
        text_field("Primary button label", &hero_primary_label),
        text_field("Primary button link", &hero_primary_href),
        text_field("Secondary button label", &hero_secondary_label),
        text_field("Secondary button link", &hero_secondary_href),
        group("Home — section titles"),
        text_field("Writing section", &home_writing_title),
        text_field("Video section", &home_video_title),
        text_field("Projects section", &home_projects_title),
        group("Home — call to action"),
        text_field("Title", &cta_title),
        text_field("Title highlight (accent)", &cta_highlight),
        textarea_field("Subtitle", &cta_subtitle),
        group("Page headers"),
        text_field("Blog title", &blog_title),
        text_field("Blog subtitle", &blog_subtitle),
        text_field("Videos title", &videos_title),
        text_field("Videos subtitle", &videos_subtitle),
        text_field("Projects title", &projects_title),
        text_field("Projects subtitle", &projects_subtitle),
        text_field("About title", &about_title),
        text_field("About subtitle", &about_subtitle),
    ];

    let on_save: Rc<dyn Fn()> = Rc::new(clone!(
        app, status,
        nav_brand, footer_text, hero_kicker, hero_title, hero_highlight, hero_subtitle,
        hero_primary_label, hero_primary_href, hero_secondary_label, hero_secondary_href,
        home_writing_title, home_video_title, home_projects_title,
        cta_title, cta_highlight, cta_subtitle,
        blog_title, blog_subtitle, videos_title, videos_subtitle,
        projects_title, projects_subtitle, about_title, about_subtitle => move || {
            status.set(SaveStatus::Saving);
            // Snapshot all values up front, then move just the request into the task.
            let req = UpdateSiteSettingsRequest {
                nav_brand: Some(nav_brand.get_cloned()),
                footer_text: Some(footer_text.get_cloned()),
                hero_kicker: Some(hero_kicker.get_cloned()),
                hero_title: Some(hero_title.get_cloned()),
                hero_highlight: Some(hero_highlight.get_cloned()),
                hero_subtitle: Some(hero_subtitle.get_cloned()),
                hero_primary_label: Some(hero_primary_label.get_cloned()),
                hero_primary_href: Some(hero_primary_href.get_cloned()),
                hero_secondary_label: Some(hero_secondary_label.get_cloned()),
                hero_secondary_href: Some(hero_secondary_href.get_cloned()),
                home_writing_title: Some(home_writing_title.get_cloned()),
                home_video_title: Some(home_video_title.get_cloned()),
                home_projects_title: Some(home_projects_title.get_cloned()),
                cta_title: Some(cta_title.get_cloned()),
                cta_highlight: Some(cta_highlight.get_cloned()),
                cta_subtitle: Some(cta_subtitle.get_cloned()),
                blog_title: Some(blog_title.get_cloned()),
                blog_subtitle: Some(blog_subtitle.get_cloned()),
                videos_title: Some(videos_title.get_cloned()),
                videos_subtitle: Some(videos_subtitle.get_cloned()),
                projects_title: Some(projects_title.get_cloned()),
                projects_subtitle: Some(projects_subtitle.get_cloned()),
                about_title: Some(about_title.get_cloned()),
                about_subtitle: Some(about_subtitle.get_cloned()),
            };
            spawn_local(clone!(app, status => async move {
                match app.authed_client().put_admin_site(req).await {
                    Ok(updated) => {
                        app.site.set(updated); // live pages update immediately
                        clear_dirty();
                        status.set(SaveStatus::Saved);
                    }
                    Err(_) => status.set(SaveStatus::Error("Save failed — check your connection.".into())),
                }
            }));
        }
    ));

    page_container(vec![
        section_header("Site", "Front-page copy, nav & footer, and page headers"),
        html!("div", {
            .dwclass!("flex flex-col gap-4 p-t-8")
            .children(fields)
        }),
        html!("div", {
            .dwclass!("flex flex-row align-items-center gap-4 p-t-6")
            .child(html!("button", {
                .dwclass!("text-sm font-extrabold text-woodsmoke-950 bg-apple-400 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
                .style("cursor", "pointer")
                .style("border", "0")
                .text("Save")
                .event(clone!(on_save => move |_: events::Click| on_save()))
            }))
            .child(html!("a", {
                .attr("href", "#/")
                .dwclass!("text-sm text-apple-400")
                .text("View site →")
            }))
            .child_signal(status.signal_cloned().map(status_view))
        }),
    ])
}

fn group(title: &str) -> Dom {
    html!("h3", {
        .class("font-display")
        .dwclass!("text-l font-bold text-woodsmoke-200 m-t-6 m-b-0")
        .text(title)
    })
}

fn textarea_field(label: &str, value: &Mutable<String>) -> Dom {
    html!("label", {
        .dwclass!("flex flex-col gap-1")
        .child(html!("span", { .dwclass!("text-xs text-woodsmoke-500").text(label) }))
        .child(html!("textarea" => HtmlTextAreaElement, {
            .dwclass!("w-full p-3 rounded-lg bg-woodsmoke-900 text-woodsmoke-100 border border-woodsmoke-800")
            .style("min-height", "4.5rem")
            .style("resize", "vertical")
            .prop("value", value.get_cloned())
            .with_node!(el => {
                .event(clone!(value => move |_: events::Input| { value.set(el.value()); mark_dirty(); }))
            })
        }))
    })
}

fn status_view(s: SaveStatus) -> Option<Dom> {
    match s {
        SaveStatus::Idle => None,
        SaveStatus::Saving => {
            Some(html!("span", { .dwclass!("text-xs text-woodsmoke-400").text("Saving…") }))
        }
        SaveStatus::Saved => {
            Some(html!("span", { .dwclass!("text-xs text-apple-400").text("Saved ✓") }))
        }
        SaveStatus::Error(m) => Some(html!("span", { .dwclass!("text-xs text-red-400").text(&m) })),
    }
}
