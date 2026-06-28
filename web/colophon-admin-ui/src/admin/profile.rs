use std::rc::Rc;
use std::sync::Arc;

use colophon_api::{Profile, SocialLink, UpdateProfileRequest};
use dominator::{clone, events, html, with_node, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::Mutable;
use wasm_bindgen_futures::spawn_local;
use web_sys::HtmlTextAreaElement;

use super::{
    admin_shell, clear_dirty, editor_view, mark_dirty, text_field, EditorView, SaveStatus,
};
use crate::app::App;
use crate::loadable::{load_into, loadable_view, Loadable};

pub fn admin_profile(app: Arc<App>) -> Dom {
    admin_shell(app, |app| {
        let state: Mutable<Loadable<Profile>> = Mutable::new(Loadable::Loading);
        load_into(state.clone(), {
            let app = app.clone();
            move || async move { app.client.get_profile().await }
        });
        loadable_view(state, clone!(app => move |p| profile_form(app.clone(), p)))
    })
}

fn profile_form(app: Arc<App>, p: Profile) -> Dom {
    let name = Mutable::new(p.display_name.clone());
    let headline = Mutable::new(p.headline.clone().unwrap_or_default());
    let email = Mutable::new(p.email.clone().unwrap_or_default());
    let body = Mutable::new(p.bio_markdown.clone());
    let links = Mutable::new(
        p.social_links
            .iter()
            .map(|l| format!("{} | {}", l.label, l.url))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let status = Mutable::new(SaveStatus::Idle);

    let fields = vec![
        text_field("Display name", &name),
        text_field("Headline (optional)", &headline),
        text_field("Email (optional)", &email),
        links_field("Social links (one per line: Label | URL)", &links),
    ];

    let on_save: Rc<dyn Fn()> = Rc::new(
        clone!(app, name, headline, email, body, links, status => move || {
            if name.get_cloned().trim().is_empty() {
                status.set(SaveStatus::Error("Display name is required.".into()));
                return;
            }
            status.set(SaveStatus::Saving);
            spawn_local(clone!(app, name, headline, email, body, links, status => async move {
                let ok = app.authed_client().put_admin_profile(UpdateProfileRequest {
                    display_name: Some(name.get_cloned()),
                    headline: Some(headline.get_cloned()),
                    bio_markdown: Some(body.get_cloned()),
                    avatar_image_id: None,
                    email: Some(email.get_cloned()),
                    social_links: Some(parse_links(&links.get_cloned())),
                }).await.is_ok();
                if ok {
                    clear_dirty();
                    status.set(SaveStatus::Saved);
                    dominator::routing::go_to_url("#/admin");
                } else {
                    status.set(SaveStatus::Error("Save failed — check your connection.".into()));
                }
            }));
        }),
    );

    editor_view(EditorView {
        title: "Profile".into(),
        fields,
        body,
        status,
        on_save,
        list_href: "#/admin".into(),
        view_href: Some("#/about".into()),
        app,
    })
}

fn links_field(label: &str, value: &Mutable<String>) -> Dom {
    html!("label", {
        .dwclass!("flex flex-col gap-1")
        .child(html!("span", { .dwclass!("text-xs text-woodsmoke-500").text(label) }))
        .child(html!("textarea" => HtmlTextAreaElement, {
            .class("font-code")
            .dwclass!("w-full p-3 rounded-lg bg-woodsmoke-900 text-woodsmoke-100 border border-woodsmoke-800")
            .style("min-height", "6rem")
            .style("resize", "vertical")
            .prop("value", value.get_cloned())
            .with_node!(el => {
                .event(clone!(value => move |_: events::Input| { value.set(el.value()); mark_dirty(); }))
            })
        }))
    })
}

fn parse_links(raw: &str) -> Vec<SocialLink> {
    raw.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            let (label, url) = match line.split_once('|') {
                Some((l, u)) => (l.trim().to_string(), u.trim().to_string()),
                None => (line.to_string(), line.to_string()),
            };
            (!url.is_empty()).then_some(SocialLink {
                label,
                url,
                icon: None,
            })
        })
        .collect()
}
