use std::rc::Rc;
use std::sync::Arc;

use colophon_api::{CreateVideoRequest, UpdateVideoRequest, Video, VideoSummary};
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

pub fn admin_videos(app: Arc<App>) -> Dom {
    admin_shell(app, video_list)
}

pub fn admin_video_new(app: Arc<App>) -> Dom {
    admin_shell(app, |app| editor(app, None))
}

pub fn admin_video_edit(app: Arc<App>, id: String) -> Dom {
    admin_shell(app, move |app| editor(app, Some(id.clone())))
}

fn video_list(app: Arc<App>) -> Dom {
    let list: MutableVec<VideoSummary> = MutableVec::new();
    spawn_local(clone!(app, list => async move {
        if let Ok(resp) = app.authed_client().get_admin_videos(None, None, None).await {
            list.lock_mut().replace_cloned(resp.items);
        }
    }));

    page_container(vec![
        section_header("Videos", "Including drafts"),
        list_header("New video", "#/admin/videos/new"),
        html!("div", {
            .dwclass!("flex flex-col gap-3 p-t-6")
            .children_signal_vec(list.signal_vec_cloned().map(clone!(app, list =>
                move |v| {
                    let status = if v.published { "published" } else { "draft" };
                    let href = format!("#/admin/videos/edit/{}", v.id);
                    let id = v.id.clone();
                    admin_row(&v.title, status, &href, clone!(app, list, id => move || {
                        spawn_local(clone!(app, list, id => async move {
                            if app.authed_client().delete_admin_videos_by_id(id.clone()).await.is_ok() {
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
            let state: Mutable<Loadable<Video>> = Mutable::new(Loadable::Loading);
            load_into(state.clone(), {
                let app = app.clone();
                move || async move { app.authed_client().get_admin_videos_by_id(id).await }
            });
            loadable_view(
                state,
                clone!(app => move |v| editor_form(app.clone(), Some(v))),
            )
        }
    }
}

fn editor_form(app: Arc<App>, existing: Option<Video>) -> Dom {
    let edit_id = existing.as_ref().map(|v| v.id.clone());
    let was_published = existing.as_ref().map(|v| v.published).unwrap_or(false);
    let view_href = existing
        .as_ref()
        .filter(|v| v.published)
        .map(|_| "#/videos".to_string());

    let title = Mutable::new(
        existing
            .as_ref()
            .map(|v| v.title.clone())
            .unwrap_or_default(),
    );
    let slug = Mutable::new(
        existing
            .as_ref()
            .map(|v| v.slug.clone())
            .unwrap_or_default(),
    );
    let youtube = Mutable::new(
        existing
            .as_ref()
            .map(|v| v.youtube_id.clone())
            .unwrap_or_default(),
    );
    let thumb = Mutable::new(
        existing
            .as_ref()
            .and_then(|v| v.thumbnail_url.clone())
            .unwrap_or_default(),
    );
    let duration = Mutable::new(
        existing
            .as_ref()
            .and_then(|v| v.duration_seconds)
            .map(|d| d.to_string())
            .unwrap_or_default(),
    );
    let tags = Mutable::new(
        existing
            .as_ref()
            .map(|v| v.tags.clone())
            .unwrap_or_default(),
    );
    let body = Mutable::new(
        existing
            .as_ref()
            .map(|v| v.description_markdown.clone())
            .unwrap_or_default(),
    );
    let published = Mutable::new(was_published);
    let read_acl = Mutable::new(acl_read_tokens(existing.as_ref().map(|v| &v.acl)));
    let write_acl = Mutable::new(acl_write_tokens(existing.as_ref().map(|v| &v.acl)));
    let status = Mutable::new(SaveStatus::Idle);

    let mut fields = title_and_slug("Title", &title, &slug);
    fields.push(text_field("YouTube ID (e.g. dQw4w9WgXcQ)", &youtube));
    fields.push(text_field("Thumbnail URL (optional)", &thumb));
    fields.push(text_field("Duration seconds (optional)", &duration));
    fields.push(tags_field("Tags", &tags));
    fields.push(bool_toggle("Published", &published));
    fields.push(tags_field(
        "Read access (public · aud:x · role:x · user:x)",
        &read_acl,
    ));
    fields.push(tags_field("Write access (role:x · user:x)", &write_acl));

    let on_save: Rc<dyn Fn()> = Rc::new(
        clone!(app, title, slug, youtube, thumb, duration, tags, body, published, read_acl, write_acl, status, edit_id => move || {
            let title_v = title.get_cloned();
            if title_v.trim().is_empty() {
                status.set(SaveStatus::Error("Title is required.".into()));
                return;
            }
            if youtube.get_cloned().trim().is_empty() {
                status.set(SaveStatus::Error("YouTube ID is required.".into()));
                return;
            }
            status.set(SaveStatus::Saving);
            spawn_local(clone!(app, slug, youtube, thumb, duration, tags, body, published, read_acl, write_acl, status, edit_id => async move {
                let client = app.authed_client();
                let slug_v = slug.get_cloned();
                let slug_opt = (!slug_v.trim().is_empty()).then_some(slug_v);
                let thumb_v = thumb.get_cloned();
                let thumb_opt = (!thumb_v.trim().is_empty()).then_some(thumb_v);
                let dur_opt = duration.get_cloned().trim().parse().ok();
                let acl = acl_from_tokens(&read_acl.get_cloned(), &write_acl.get_cloned());
                let ok = match edit_id {
                    None => client.post_admin_videos(CreateVideoRequest {
                        title: title_v,
                        slug: slug_opt,
                        youtube_id: youtube.get_cloned(),
                        description_markdown: body.get_cloned(),
                        thumbnail_url: thumb_opt,
                        duration_seconds: dur_opt,
                        tags: tags.get_cloned(),
                        acl: Some(acl),
                        publish: published.get(),
                    }).await.is_ok(),
                    Some(id) => {
                        let mut ok = client.put_admin_videos_by_id(id.clone(), UpdateVideoRequest {
                            title: Some(title_v),
                            slug: slug_opt,
                            youtube_id: Some(youtube.get_cloned()),
                            description_markdown: Some(body.get_cloned()),
                            thumbnail_url: thumb_opt,
                            duration_seconds: dur_opt,
                            tags: Some(tags.get_cloned()),
                            acl: Some(acl),
                        }).await.is_ok();
                        if ok && published.get() != was_published {
                            ok = if published.get() {
                                client.post_admin_videos_by_id_publish(id).await.is_ok()
                            } else {
                                client.post_admin_videos_by_id_unpublish(id).await.is_ok()
                            };
                        }
                        ok
                    }
                };
                if ok {
                    clear_dirty();
                    status.set(SaveStatus::Saved);
                    dominator::routing::go_to_url("#/admin/videos");
                } else {
                    status.set(SaveStatus::Error("Save failed — check connection or slug uniqueness.".into()));
                }
            }));
        }),
    );

    editor_view(EditorView {
        title: if edit_id.is_some() {
            "Edit video".into()
        } else {
            "New video".into()
        },
        fields,
        body,
        status,
        on_save,
        list_href: "#/admin/videos".into(),
        view_href,
        app,
    })
}
