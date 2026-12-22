use std::rc::Rc;
use std::sync::Arc;

use colophon_api::{CreatePostRequest, Post, PostSummary, UpdatePostRequest};
use dominator::{clone, html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::Mutable;
use futures_signals::signal_vec::{MutableVec, SignalVecExt};
use wasm_bindgen_futures::spawn_local;

use super::{
    acl_from_tokens, acl_read_tokens, acl_write_tokens, admin_row, admin_shell, bool_toggle,
    clear_dirty, editor_view, list_header, tags_field, title_and_slug, EditorView, SaveStatus,
};
use crate::app::App;
use crate::components::{page_container, section_header};
use crate::loadable::{load_into, loadable_view, Loadable};

pub fn admin_list(app: Arc<App>) -> Dom {
    admin_shell(app, post_list)
}

pub fn admin_new(app: Arc<App>) -> Dom {
    admin_shell(app, |app| editor(app, None))
}

pub fn admin_edit(app: Arc<App>, id: String) -> Dom {
    admin_shell(app, move |app| editor(app, Some(id.clone())))
}

fn post_list(app: Arc<App>) -> Dom {
    let list: MutableVec<PostSummary> = MutableVec::new();
    spawn_local(clone!(app, list => async move {
        if let Ok(resp) = app.authed_client().get_admin_posts(None, None, None).await {
            list.lock_mut().replace_cloned(resp.items);
        }
    }));

    page_container(vec![
        section_header("Posts", "Everything, including drafts"),
        list_header("New post", "#/admin/new"),
        html!("div", {
            .dwclass!("flex flex-col gap-3 p-t-6")
            .children_signal_vec(list.signal_vec_cloned().map(clone!(app, list =>
                move |post| {
                    let status = if post.published { "published" } else { "draft" };
                    let href = format!("#/admin/edit/{}", post.id);
                    let id = post.id.clone();
                    admin_row(&post.title, status, &href, clone!(app, list, id => move || {
                        spawn_local(clone!(app, list, id => async move {
                            if app.authed_client().delete_admin_posts_by_id(id.clone()).await.is_ok() {
                                list.lock_mut().retain(|p| p.id != id);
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
            let state: Mutable<Loadable<Post>> = Mutable::new(Loadable::Loading);
            load_into(state.clone(), {
                let app = app.clone();
                move || async move { app.authed_client().get_admin_posts_by_id(id).await }
            });
            loadable_view(
                state,
                clone!(app => move |post| editor_form(app.clone(), Some(post))),
            )
        }
    }
}

fn editor_form(app: Arc<App>, existing: Option<Post>) -> Dom {
    let edit_id = existing.as_ref().map(|p| p.id.clone());
    let was_published = existing.as_ref().map(|p| p.published).unwrap_or(false);
    let view_href = existing
        .as_ref()
        .filter(|p| p.published)
        .map(|p| format!("#/blog/{}", p.slug));

    let title = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.title.clone())
            .unwrap_or_default(),
    );
    let slug = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.slug.clone())
            .unwrap_or_default(),
    );
    let tags = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.tags.clone())
            .unwrap_or_default(),
    );
    let body = Mutable::new(
        existing
            .as_ref()
            .map(|p| p.body_markdown.clone())
            .unwrap_or_default(),
    );
    let published = Mutable::new(was_published);
    let read_acl = Mutable::new(acl_read_tokens(existing.as_ref().map(|p| &p.acl)));
    let write_acl = Mutable::new(acl_write_tokens(existing.as_ref().map(|p| &p.acl)));
    let status = Mutable::new(SaveStatus::Idle);

    let mut fields = title_and_slug("Title", &title, &slug);
    fields.push(tags_field("Tags", &tags));
    fields.push(bool_toggle("Published", &published));
    fields.push(tags_field(
        "Read access (public · aud:x · role:x · user:x)",
        &read_acl,
    ));
    fields.push(tags_field("Write access (role:x · user:x)", &write_acl));

    let on_save: Rc<dyn Fn()> = Rc::new(
        clone!(app, title, slug, tags, body, published, read_acl, write_acl, status, edit_id => move || {
            let title_v = title.get_cloned();
            if title_v.trim().is_empty() {
                status.set(SaveStatus::Error("Title is required.".into()));
                return;
            }
            status.set(SaveStatus::Saving);
            spawn_local(clone!(app, slug, tags, body, published, read_acl, write_acl, status, edit_id => async move {
                let client = app.authed_client();
                let slug_v = slug.get_cloned();
                let slug_opt = (!slug_v.trim().is_empty()).then_some(slug_v);
                let acl = acl_from_tokens(&read_acl.get_cloned(), &write_acl.get_cloned());
                let ok = match edit_id {
                    None => client.post_admin_posts(CreatePostRequest {
                        title: title_v,
                        slug: slug_opt,
                        excerpt: None,
                        body_markdown: body.get_cloned(),
                        tags: tags.get_cloned(),
                        cover_image_id: None,
                        acl: Some(acl),
                        publish: published.get(),
                    }).await.is_ok(),
                    Some(id) => {
                        let mut ok = client.put_admin_posts_by_id(id.clone(), UpdatePostRequest {
                            title: Some(title_v),
                            slug: slug_opt,
                            excerpt: None,
                            body_markdown: Some(body.get_cloned()),
                            tags: Some(tags.get_cloned()),
                            cover_image_id: None,
                            acl: Some(acl),
                        }).await.is_ok();
                        if ok && published.get() != was_published {
                            ok = if published.get() {
                                client.post_admin_posts_by_id_publish(id).await.is_ok()
                            } else {
                                client.post_admin_posts_by_id_unpublish(id).await.is_ok()
                            };
                        }
                        ok
                    }
                };
                if ok {
                    clear_dirty();
                    status.set(SaveStatus::Saved);
                    dominator::routing::go_to_url("#/admin");
                } else {
                    status.set(SaveStatus::Error("Save failed — check connection or slug uniqueness.".into()));
                }
            }));
        }),
    );

    editor_view(EditorView {
        title: if edit_id.is_some() {
            "Edit post".into()
        } else {
            "New post".into()
        },
        fields,
        body,
        status,
        on_save,
        list_href: "#/admin".into(),
        view_href,
        app,
    })
}
