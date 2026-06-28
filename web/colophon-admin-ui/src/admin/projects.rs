use std::rc::Rc;
use std::sync::Arc;

use colophon_api::{CreateProjectRequest, Project, ProjectSummary, UpdateProjectRequest};
use dominator::{clone, html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::Mutable;
use futures_signals::signal_vec::{MutableVec, SignalVecExt};
use wasm_bindgen_futures::spawn_local;

use super::{
    acl_from_tokens, acl_read_tokens, acl_write_tokens, admin_row, admin_shell, bool_toggle,
    clear_dirty, editor_view, list_header, tags_field, text_field, title_and_slug, EditorView,
    SaveStatus,
};
use crate::app::App;
use crate::components::{page_container, section_header};
use crate::loadable::{load_into, loadable_view, Loadable};

pub fn admin_projects(app: Arc<App>) -> Dom {
    admin_shell(app, project_list)
}

pub fn admin_project_new(app: Arc<App>) -> Dom {
    admin_shell(app, |app| editor(app, None))
}

pub fn admin_project_edit(app: Arc<App>, id: String) -> Dom {
    admin_shell(app, move |app| editor(app, Some(id.clone())))
}

fn project_list(app: Arc<App>) -> Dom {
    let list: MutableVec<ProjectSummary> = MutableVec::new();
    spawn_local(clone!(app, list => async move {
        if let Ok(resp) = app.authed_client().get_admin_projects(None, None, None).await {
            list.lock_mut().replace_cloned(resp.items);
        }
    }));

    page_container(vec![
        section_header("Projects", "Including drafts"),
        list_header("New project", "#/admin/projects/new"),
        html!("div", {
            .dwclass!("flex flex-col gap-3 p-t-6")
            .children_signal_vec(list.signal_vec_cloned().map(clone!(app, list =>
                move |p| {
                    let status = if p.published { "published" } else { "draft" };
                    let href = format!("#/admin/projects/edit/{}", p.id);
                    let id = p.id.clone();
                    admin_row(&p.name, status, &href, clone!(app, list, id => move || {
                        spawn_local(clone!(app, list, id => async move {
                            if app.authed_client().delete_admin_projects_by_id(id.clone()).await.is_ok() {
                                list.lock_mut().retain(|x| x.id != id);
                            }
                        }));
                    }))
                })))
        }),
    ])
}

fn editor(app: Arc<App>, edit_id: Option<String>) -> Dom {
    match edit_id {
        None => editor_form(app, None),
        Some(id) => {
            let state: Mutable<Loadable<Project>> = Mutable::new(Loadable::Loading);
            load_into(state.clone(), {
                let app = app.clone();
                move || async move { app.authed_client().get_admin_projects_by_id(id).await }
            });
            loadable_view(
                state,
                clone!(app => move |p| editor_form(app.clone(), Some(p))),
            )
        }
    }
}

fn editor_form(app: Arc<App>, existing: Option<Project>) -> Dom {
    let edit_id = existing.as_ref().map(|p| p.id.clone());
    let was_published = existing.as_ref().map(|p| p.published).unwrap_or(false);
    let view_href = existing
        .as_ref()
        .filter(|p| p.published)
        .map(|_| "#/projects".to_string());

    let name = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_default(),
    );
    let slug = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.slug.clone())
            .unwrap_or_default(),
    );
    let tagline = Mutable::new(
        existing
            .as_ref()
            .and_then(|p| p.tagline.clone())
            .unwrap_or_default(),
    );
    let repo = Mutable::new(
        existing
            .as_ref()
            .and_then(|p| p.repo_url.clone())
            .unwrap_or_default(),
    );
    let live = Mutable::new(
        existing
            .as_ref()
            .and_then(|p| p.live_url.clone())
            .unwrap_or_default(),
    );
    let tech = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.tech_stack.clone())
            .unwrap_or_default(),
    );
    let body = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.body_markdown.clone())
            .unwrap_or_default(),
    );
    let featured = Mutable::new(existing.as_ref().map(|p| p.featured).unwrap_or(false));
    let published = Mutable::new(was_published);
    let read_acl = Mutable::new(acl_read_tokens(existing.as_ref().map(|p| &p.acl)));
    let write_acl = Mutable::new(acl_write_tokens(existing.as_ref().map(|p| &p.acl)));
    let status = Mutable::new(SaveStatus::Idle);

    let mut fields = title_and_slug("Name", &name, &slug);
    fields.push(text_field("Tagline (optional)", &tagline));
    fields.push(text_field("Repo URL (optional)", &repo));
    fields.push(text_field("Live URL (optional)", &live));
    fields.push(tags_field("Tech stack", &tech));
    fields.push(bool_toggle("Featured", &featured));
    fields.push(bool_toggle("Published", &published));
    fields.push(tags_field(
        "Read access (public · aud:x · role:x · user:x)",
        &read_acl,
    ));
    fields.push(tags_field("Write access (role:x · user:x)", &write_acl));

    let on_save: Rc<dyn Fn()> = Rc::new(
        clone!(app, name, slug, tagline, repo, live, tech, body, featured, published, read_acl, write_acl, status, edit_id => move || {
            let name_v = name.get_cloned();
            if name_v.trim().is_empty() {
                status.set(SaveStatus::Error("Name is required.".into()));
                return;
            }
            status.set(SaveStatus::Saving);
            spawn_local(clone!(app, slug, tagline, repo, live, tech, body, featured, published, read_acl, write_acl, status, edit_id => async move {
                let client = app.authed_client();
                let opt = |m: &Mutable<String>| { let v = m.get_cloned(); (!v.trim().is_empty()).then_some(v) };
                let slug_opt = opt(&slug);
                let acl = acl_from_tokens(&read_acl.get_cloned(), &write_acl.get_cloned());
                let ok = match edit_id {
                    None => client.post_admin_projects(CreateProjectRequest {
                        name: name_v,
                        slug: slug_opt,
                        tagline: opt(&tagline),
                        body_markdown: body.get_cloned(),
                        repo_url: opt(&repo),
                        live_url: opt(&live),
                        cover_image_id: None,
                        screenshot_ids: Vec::new(),
                        tech_stack: tech.get_cloned(),
                        featured: featured.get(),
                        acl: Some(acl),
                        publish: published.get(),
                    }).await.is_ok(),
                    Some(id) => {
                        let mut ok = client.put_admin_projects_by_id(id.clone(), UpdateProjectRequest {
                            name: Some(name_v),
                            slug: slug_opt,
                            tagline: opt(&tagline),
                            body_markdown: Some(body.get_cloned()),
                            repo_url: opt(&repo),
                            live_url: opt(&live),
                            cover_image_id: None,
                            screenshot_ids: None,
                            tech_stack: Some(tech.get_cloned()),
                            featured: Some(featured.get()),
                            acl: Some(acl),
                        }).await.is_ok();
                        if ok && published.get() != was_published {
                            ok = if published.get() {
                                client.post_admin_projects_by_id_publish(id).await.is_ok()
                            } else {
                                client.post_admin_projects_by_id_unpublish(id).await.is_ok()
                            };
                        }
                        ok
                    }
                };
                if ok {
                    clear_dirty();
                    status.set(SaveStatus::Saved);
                    dominator::routing::go_to_url("#/admin/projects");
                } else {
                    status.set(SaveStatus::Error("Save failed — check connection or slug uniqueness.".into()));
                }
            }));
        }),
    );

    editor_view(EditorView {
        title: if edit_id.is_some() {
            "Edit project".into()
        } else {
            "New project".into()
        },
        fields,
        body,
        status,
        on_save,
        list_href: "#/admin/projects".into(),
        view_href,
        app,
    })
}
