//! Admin authoring UI: auth-gated shell + a shared editor scaffold (toolbar,
//! keyboard shortcuts, live preview, save feedback, word count), with one
//! submodule per content type (posts/videos/projects/profile).

pub mod posts;
pub mod profile;
pub mod projects;
pub mod site;
pub mod videos;

pub use posts::{admin_edit, admin_list, admin_new};
pub use profile::admin_profile;
pub use projects::{admin_project_edit, admin_project_new, admin_projects};
pub use site::admin_site;
pub use videos::{admin_video_edit, admin_video_new, admin_videos};

// ---------------------------------------------------------------------------
// Routing — a host delegates `#/admin/*` to these.
// ---------------------------------------------------------------------------

/// Every route under `#/admin`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Posts,
    PostNew,
    PostEdit(String),
    Videos,
    VideoNew,
    VideoEdit(String),
    Projects,
    ProjectNew,
    ProjectEdit(String),
    Profile,
    Site,
}

/// Match a hash route (e.g. `#/admin/edit/abc`) to an admin [`Route`]. Returns
/// `None` when the hash is not an admin route, so the host can handle it as a
/// public route. The OAuth callback's `?token=…` query is ignored here (it's
/// consumed in [`App::new`]).
pub fn match_route(hash: &str) -> Option<Route> {
    let hash = hash.split('?').next().unwrap_or(hash);
    let rest = hash.strip_prefix("#/admin")?;
    Some(match rest {
        "" | "/" => Route::Posts,
        "/new" => Route::PostNew,
        "/videos" => Route::Videos,
        "/videos/new" => Route::VideoNew,
        "/projects" => Route::Projects,
        "/projects/new" => Route::ProjectNew,
        "/profile" => Route::Profile,
        "/site" => Route::Site,
        other => {
            if let Some(id) = other.strip_prefix("/edit/") {
                Route::PostEdit(id.to_string())
            } else if let Some(id) = other.strip_prefix("/videos/edit/") {
                Route::VideoEdit(id.to_string())
            } else if let Some(id) = other.strip_prefix("/projects/edit/") {
                Route::ProjectEdit(id.to_string())
            } else {
                return None;
            }
        }
    })
}

/// Render the admin UI for a matched [`Route`].
pub fn view(app: Arc<App>, route: &Route) -> Dom {
    match route {
        Route::Posts => admin_list(app),
        Route::PostNew => admin_new(app),
        Route::PostEdit(id) => admin_edit(app, id.clone()),
        Route::Videos => admin_videos(app),
        Route::VideoNew => admin_video_new(app),
        Route::VideoEdit(id) => admin_video_edit(app, id.clone()),
        Route::Projects => admin_projects(app),
        Route::ProjectNew => admin_project_new(app),
        Route::ProjectEdit(id) => admin_project_edit(app, id.clone()),
        Route::Profile => admin_profile(app),
        Route::Site => admin_site(app),
    }
}

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dominator::{clone, events, html, with_node, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use futures_signals::signal::{Mutable, SignalExt};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::spawn_local;
use web_sys::{BeforeUnloadEvent, HtmlInputElement, HtmlTextAreaElement};

use crate::app::{AdminState, App};
use crate::components::{page_container, section_header};
use crate::markdown;

// ---------------------------------------------------------------------------
// Shell + nav
// ---------------------------------------------------------------------------

pub fn admin_shell(app: Arc<App>, content: impl Fn(Arc<App>) -> Dom + 'static) -> Dom {
    let content = Rc::new(content);
    html!("div", {
        .child_signal(app.admin_state().map(clone!(app, content => move |state| Some(match state {
            // Gate on verified admin status, not mere token presence: a
            // non-allowlisted GitHub user gets a valid (read-only) token but
            // must not see the authoring UI. Server endpoints enforce this too.
            AdminState::Admin => html!("div", {
                .child(top_bar(app.clone()))
                .child(content(app.clone()))
            }),
            AdminState::Checking => checking_view(),
            AdminState::Denied => denied_view(app.clone()),
            AdminState::Anon => login_view(),
        }))))
    })
}

fn login_view() -> Dom {
    page_container(vec![
        section_header("Admin", "Sign in to manage content"),
        html!("a", {
            .attr("href", "/auth/login")
            .dwclass!("text-sm font-extrabold text-woodsmoke-950 bg-apple-400 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
            .style("display", "inline-block")
            .style("width", "fit-content")
            .style("margin-top", "2rem")
            .text("Sign in")
        }),
        html!("p", {
            .dwclass!("text-xs text-woodsmoke-600 m-t-4")
            .text("GitHub OAuth in production · DEV_API_TOKEN locally")
        }),
    ])
}

fn checking_view() -> Dom {
    page_container(vec![section_header("Admin", "Checking access…")])
}

fn denied_view(app: Arc<App>) -> Dom {
    page_container(vec![
        section_header("Admin", "Your account isn't on the admin allowlist"),
        html!("button", {
            .dwclass!("text-sm text-woodsmoke-300 border border-woodsmoke-700 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
            .style("cursor", "pointer")
            .style("background", "transparent")
            .style("width", "fit-content")
            .style("margin-top", "2rem")
            .text("Sign out")
            .event(clone!(app => move |_: events::Click| app.clear_token()))
        }),
    ])
}

fn top_bar(app: Arc<App>) -> Dom {
    html!("div", {
        .dwclass!("m-x-auto max-w-6xl p-l-4 p-r-4 p-t-6 flex flex-row align-items-center gap-4")
        .child(nav_link("Posts", "#/admin"))
        .child(nav_link("Videos", "#/admin/videos"))
        .child(nav_link("Projects", "#/admin/projects"))
        .child(nav_link("Profile", "#/admin/profile"))
        .child(nav_link("Site", "#/admin/site"))
        .child(html!("button", {
            .dwclass!("text-sm text-woodsmoke-400 border border-woodsmoke-700 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
            .style("cursor", "pointer")
            .style("background", "transparent")
            .style("margin-left", "auto")
            .text("Log out")
            .event(clone!(app => move |_: events::Click| app.clear_token()))
        }))
    })
}

fn nav_link(label: &str, href: &str) -> Dom {
    html!("a", {
        .attr("href", href)
        .dwclass!("text-sm text-woodsmoke-300")
        .text(label)
    })
}

pub fn list_header(new_label: &str, new_href: &str) -> Dom {
    html!("a", {
        .attr("href", new_href)
        .dwclass!("text-sm font-extrabold text-woodsmoke-950 bg-apple-400 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
        .style("display", "inline-block")
        .style("width", "fit-content")
        .style("margin-top", "1rem")
        .text(new_label)
    })
}

// ---------------------------------------------------------------------------
// Unsaved-changes guard (beforeunload)
// ---------------------------------------------------------------------------

thread_local! {
    static DIRTY: Cell<bool> = const { Cell::new(false) };
    static GUARD_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

pub fn mark_dirty() {
    DIRTY.with(|d| d.set(true));
    GUARD_INSTALLED.with(|g| {
        if g.get() {
            return;
        }
        g.set(true);
        if let Some(win) = web_sys::window() {
            let cb = Closure::<dyn FnMut(BeforeUnloadEvent)>::new(|e: BeforeUnloadEvent| {
                if DIRTY.with(|d| d.get()) {
                    e.prevent_default();
                    e.set_return_value("You have unsaved changes.");
                }
            });
            win.set_onbeforeunload(Some(cb.as_ref().unchecked_ref()));
            cb.forget();
        }
    });
}

pub fn clear_dirty() {
    DIRTY.with(|d| d.set(false));
}

// ---------------------------------------------------------------------------
// Form controls
// ---------------------------------------------------------------------------

pub fn text_field(label: &str, value: &Mutable<String>) -> Dom {
    html!("label", {
        .dwclass!("flex flex-col gap-1")
        .child(html!("span", { .dwclass!("text-xs text-woodsmoke-500").text(label) }))
        .child(html!("input" => HtmlInputElement, {
            .attr("type", "text")
            .class("font-code")
            .dwclass!("w-full p-l-3 p-r-3 p-t-2 p-b-2 rounded-lg bg-woodsmoke-900 text-woodsmoke-100 border border-woodsmoke-800")
            .prop("value", value.get_cloned())
            .with_node!(el => {
                .event(clone!(value => move |_: events::Input| { value.set(el.value()); mark_dirty(); }))
            })
        }))
    })
}

/// Title + slug inputs with auto-slug: the slug mirrors a slugified title until
/// the user edits the slug directly.
pub fn title_and_slug(
    title_label: &str,
    title: &Mutable<String>,
    slug: &Mutable<String>,
) -> Vec<Dom> {
    let slug_locked = Mutable::new(!slug.get_cloned().is_empty());
    // Handle to the (uncontrolled) slug input so auto-slug can update its value
    // without prop_signal, which would otherwise jump the cursor while typing.
    let slug_el: Rc<RefCell<Option<HtmlInputElement>>> = Rc::new(RefCell::new(None));

    let title_input = html!("label", {
        .dwclass!("flex flex-col gap-1")
        .child(html!("span", { .dwclass!("text-xs text-woodsmoke-500").text(title_label) }))
        .child(html!("input" => HtmlInputElement, {
            .attr("type", "text")
            .dwclass!("w-full p-l-3 p-r-3 p-t-2 p-b-2 rounded-lg bg-woodsmoke-900 text-woodsmoke-100 border border-woodsmoke-800")
            .prop("value", title.get_cloned())
            .with_node!(el => {
                .event(clone!(title, slug, slug_locked, slug_el => move |_: events::Input| {
                    let v = el.value();
                    title.set(v.clone());
                    if !slug_locked.get() {
                        let s = slugify(&v);
                        slug.set(s.clone());
                        if let Some(se) = slug_el.borrow().as_ref() { se.set_value(&s); }
                    }
                    mark_dirty();
                }))
            })
        }))
    });
    let slug_input = html!("label", {
        .dwclass!("flex flex-col gap-1")
        .child(html!("span", { .dwclass!("text-xs text-woodsmoke-500").text("Slug") }))
        .child(html!("input" => HtmlInputElement, {
            .attr("type", "text")
            .class("font-code")
            .dwclass!("w-full p-l-3 p-r-3 p-t-2 p-b-2 rounded-lg bg-woodsmoke-900 text-woodsmoke-100 border border-woodsmoke-800")
            .prop("value", slug.get_cloned())
            .after_inserted(clone!(slug_el => move |el| { *slug_el.borrow_mut() = Some(el); }))
            .with_node!(el => {
                .event(clone!(slug, slug_locked => move |_: events::Input| {
                    slug_locked.set(true);
                    slug.set(el.value());
                    mark_dirty();
                }))
            })
        }))
    });
    vec![title_input, slug_input]
}

pub fn bool_toggle(label: &str, value: &Mutable<bool>) -> Dom {
    html!("label", {
        .dwclass!("flex flex-row align-items-center gap-2")
        .child(html!("input" => HtmlInputElement, {
            .attr("type", "checkbox")
            .prop("checked", value.get())
            .with_node!(el => {
                .event(clone!(value => move |_: events::Change| { value.set(el.checked()); mark_dirty(); }))
            })
        }))
        .child(html!("span", { .dwclass!("text-sm text-woodsmoke-300").text(label) }))
    })
}

/// Tag chips: a removable pill per tag plus an input that adds on Enter/comma.
pub fn tags_field(label: &str, tags: &Mutable<Vec<String>>) -> Dom {
    html!("div", {
        .dwclass!("flex flex-col gap-1")
        .child(html!("span", { .dwclass!("text-xs text-woodsmoke-500").text(label) }))
        .child(html!("div", {
            .dwclass!("flex flex-row gap-2 align-items-center w-full p-l-3 p-r-3 p-t-2 p-b-2 rounded-lg bg-woodsmoke-900 border border-woodsmoke-800")
            .style("flex-wrap", "wrap")
            .child_signal(tags.signal_cloned().map(clone!(tags => move |list| Some(html!("div", {
                .dwclass!("flex flex-row gap-2 align-items-center")
                .style("flex-wrap", "wrap")
                .children(list.iter().map(|t| {
                    let owned = t.to_owned();
                    chip(t, clone!(tags => move || {
                        tags.lock_mut().retain(|x| x != &owned);
                        mark_dirty();
                    }))
                }).collect::<Vec<_>>())
            })))))
            .child(html!("input" => HtmlInputElement, {
                .attr("type", "text")
                .attr("placeholder", "add tag…")
                .class("font-code")
                .dwclass!("text-sm text-woodsmoke-100")
                .style("background", "transparent")
                .style("border", "0")
                .style("outline", "none")
                .style("flex", "1")
                .with_node!(el => {
                    .event(clone!(tags => move |e: events::KeyDown| {
                        let key = e.key();
                        if key == "Enter" || key == "," {
                            e.prevent_default();
                            let v = el.value();
                            let tag = v.trim().trim_end_matches(',').trim().to_string();
                            if !tag.is_empty() && !tags.lock_ref().contains(&tag) {
                                tags.lock_mut().push(tag);
                                mark_dirty();
                            }
                            el.set_value("");
                        }
                    }))
                })
            }))
        }))
    })
}

fn chip(label: &str, on_remove: impl Fn() + 'static) -> Dom {
    html!("span", {
        .class("font-code")
        .dwclass!("flex flex-row align-items-center gap-1 text-xs text-apple-300 border border-woodsmoke-700 rounded-full p-l-2 p-r-1 p-t-1 p-b-1")
        .child(html!("span", { .text(label) }))
        .child(html!("button", {
            .dwclass!("text-woodsmoke-500")
            .style("cursor", "pointer").style("background", "transparent").style("border", "0")
            .text("×")
            .event(move |_: events::Click| on_remove())
        }))
    })
}

// ---- ACL editor (two `tags_field`s of grant tokens) ----

/// An item's `read` grant tokens for the editor (defaults to `public` for new
/// items). Tokens are `public` / `aud:x` / `role:x` / `user:x`.
pub fn acl_read_tokens(acl: Option<&colophon_api::Acl>) -> Vec<String> {
    acl.map(|a| a.read.iter().map(|g| g.as_token()).collect())
        .unwrap_or_else(|| vec!["public".to_string()])
}

/// An item's `write` grant tokens (defaults to `role:editor` for new items).
pub fn acl_write_tokens(acl: Option<&colophon_api::Acl>) -> Vec<String> {
    acl.map(|a| a.write.iter().map(|g| g.as_token()).collect())
        .unwrap_or_else(|| vec!["role:editor".to_string()])
}

/// Parse the read/write token lists back into an `Acl` (blank tokens dropped).
pub fn acl_from_tokens(read: &[String], write: &[String]) -> colophon_api::Acl {
    let parse = |list: &[String]| -> Vec<colophon_api::Grant> {
        list.iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .map(colophon_api::Grant::from_token)
            .collect()
    };
    colophon_api::Acl {
        read: parse(read),
        write: parse(write),
    }
}

// ---------------------------------------------------------------------------
// Editor scaffold
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub enum SaveStatus {
    Idle,
    Saving,
    Saved,
    Error(String),
}

pub struct EditorView {
    pub title: String,
    pub fields: Vec<Dom>,
    pub body: Mutable<String>,
    pub status: Mutable<SaveStatus>,
    pub on_save: Rc<dyn Fn()>,
    pub list_href: String,
    pub view_href: Option<String>,
    pub app: Arc<App>,
}

pub fn editor_view(cfg: EditorView) -> Dom {
    clear_dirty();
    let EditorView {
        title,
        fields,
        body,
        status,
        on_save,
        list_href,
        view_href,
        app,
    } = cfg;
    let ta: Rc<RefCell<Option<HtmlTextAreaElement>>> = Rc::new(RefCell::new(None));

    // Debounced server-side render so the preview matches the published HTML
    // (syntax highlighting + sanitization). Instant client render is the seed.
    let preview = Mutable::new(markdown::render(&body.get_cloned()));
    spawn_local(clone!(body, preview, app => async move {
        use futures::StreamExt;
        let mut stream = body.signal_cloned().to_stream();
        let mut last = String::new();
        while stream.next().await.is_some() {
            gloo_timers::future::TimeoutFuture::new(300).await;
            let latest = body.get_cloned();
            if latest == last {
                continue;
            }
            last = latest.clone();
            if let Ok(resp) = app
                .authed_client()
                .post_admin_render(colophon_api::RenderRequest { markdown: latest })
                .await
            {
                preview.set(resp.html);
            }
        }
    }));

    html!("div", {
        .dwclass!("m-x-auto max-w-6xl p-l-4 p-r-4 p-b-20")
        .child(section_header(&title, "Markdown on the left, live preview on the right"))
        .child(html!("div", {
            .dwclass!("flex flex-col gap-4 p-t-8")
            .children(fields)
        }))
        .child(toolbar(ta.clone(), body.clone(), app.clone(), status.clone()))
        .child(html!("div", {
            .dwclass!("grid grid-cols-1 @lg:grid-cols-2 gap-4 m-t-2")
            .child(html!("textarea" => HtmlTextAreaElement, {
                .class("font-code")
                .dwclass!("w-full p-4 rounded-lg bg-woodsmoke-900 text-woodsmoke-100 border border-woodsmoke-800")
                .style("min-height", "60vh")
                .style("resize", "vertical")
                .prop("value", body.get_cloned())
                .after_inserted(clone!(ta => move |el| { *ta.borrow_mut() = Some(el); }))
                .event(clone!(ta, body => move |_: events::Input| {
                    if let Some(el) = ta.borrow().as_ref() { body.set(el.value()); mark_dirty(); }
                }))
                .event(clone!(ta, body, on_save => move |e: events::KeyDown| {
                    // dominator's `ctrl_key()` already includes the ⌘ (meta) key.
                    if !e.ctrl_key() { return; }
                    match e.key().as_str() {
                        "b" | "B" => { e.prevent_default(); wrap(&ta, &body, "**", "**"); }
                        "i" | "I" => { e.prevent_default(); wrap(&ta, &body, "*", "*"); }
                        "k" | "K" => { e.prevent_default(); wrap(&ta, &body, "[", "](https://)"); }
                        "s" | "S" => { e.prevent_default(); on_save(); }
                        _ => {}
                    }
                }))
            }))
            .child(html!("div", {
                .class("prose")
                .dwclass!("w-full p-4 rounded-lg bg-woodsmoke-950 border border-woodsmoke-800")
                .style("min-height", "60vh")
                .style("overflow", "auto")
                .prop_signal("innerHTML", preview.signal_cloned())
            }))
        }))
        .child(footer(on_save, status, body, list_href, view_href))
    })
}

fn footer(
    on_save: Rc<dyn Fn()>,
    status: Mutable<SaveStatus>,
    body: Mutable<String>,
    list_href: String,
    view_href: Option<String>,
) -> Dom {
    html!("div", {
        .dwclass!("flex flex-row align-items-center gap-4 p-t-4")
        .style("flex-wrap", "wrap")
        .child(html!("button", {
            .dwclass!("text-sm font-extrabold text-woodsmoke-950 bg-apple-400 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
            .style("cursor", "pointer")
            .style("border", "0")
            .text("Save")
            .event(move |_: events::Click| on_save())
        }))
        .child(html!("a", {
            .attr("href", &list_href)
            .dwclass!("text-sm text-woodsmoke-300 border border-woodsmoke-700 rounded-lg p-l-4 p-r-4 p-t-2 p-b-2")
            .text("Cancel")
        }))
        .child_signal(status.signal_cloned().map(|s| status_view(&s)))
        .child(html!("span", {
            .dwclass!("text-xs text-woodsmoke-600")
            .style("margin-left", "auto")
            .text_signal(body.signal_ref(|b| reading_label(b)))
        }))
        .apply(move |b| match view_href {
            Some(href) => b.child(html!("a", {
                .attr("href", &href)
                .dwclass!("text-sm text-apple-400")
                .text("View on site →")
            })),
            None => b,
        })
    })
}

fn status_view(s: &SaveStatus) -> Option<Dom> {
    match s {
        SaveStatus::Idle => None,
        SaveStatus::Saving => {
            Some(html!("span", { .dwclass!("text-xs text-woodsmoke-400").text("Saving…") }))
        }
        SaveStatus::Saved => {
            Some(html!("span", { .dwclass!("text-xs text-apple-400").text("Saved ✓") }))
        }
        SaveStatus::Error(m) => Some(html!("span", { .dwclass!("text-xs text-red-400").text(m) })),
    }
}

fn reading_label(md: &str) -> String {
    let words = md.split_whitespace().count();
    if words == 0 {
        return String::new();
    }
    let mins = ((words as f32) / 200.0).ceil().max(1.0) as u32;
    format!("{words} words · {mins} min read")
}

// ---- markdown toolbar ----

fn toolbar(
    ta: Rc<RefCell<Option<HtmlTextAreaElement>>>,
    body: Mutable<String>,
    app: Arc<App>,
    status: Mutable<SaveStatus>,
) -> Dom {
    html!("div", {
        .dwclass!("flex flex-row gap-1 m-t-4")
        .style("flex-wrap", "wrap")
        .child(tb_btn("B", clone!(ta, body => move || wrap(&ta, &body, "**", "**"))))
        .child(tb_btn("i", clone!(ta, body => move || wrap(&ta, &body, "*", "*"))))
        .child(tb_btn("</>", clone!(ta, body => move || wrap(&ta, &body, "`", "`"))))
        .child(tb_btn("link", clone!(ta, body => move || wrap(&ta, &body, "[", "](https://)"))))
        .child(tb_btn("H2", clone!(ta, body => move || prefix(&ta, &body, "## "))))
        .child(tb_btn("list", clone!(ta, body => move || prefix(&ta, &body, "- "))))
        .child(tb_btn("quote", clone!(ta, body => move || prefix(&ta, &body, "> "))))
        .child(image_button(ta, body, app, status))
    })
}

/// File-input styled as a toolbar button that uploads an image and inserts a
/// markdown image at the cursor.
fn image_button(
    ta: Rc<RefCell<Option<HtmlTextAreaElement>>>,
    body: Mutable<String>,
    app: Arc<App>,
    status: Mutable<SaveStatus>,
) -> Dom {
    html!("label", {
        .class("font-code")
        .dwclass!("text-xs text-woodsmoke-300 border border-woodsmoke-800 rounded-md p-l-2 p-r-2 p-t-1 p-b-1")
        .style("cursor", "pointer")
        .text("image")
        .child(html!("input" => HtmlInputElement, {
            .attr("type", "file")
            .attr("accept", "image/*")
            .style("display", "none")
            .with_node!(el => {
                .event(clone!(ta, body, app, status => move |_: events::Change| {
                    let Some(file) = el.files().and_then(|f| f.get(0)) else { return };
                    spawn_local(clone!(ta, body, app, status, el => async move {
                        status.set(SaveStatus::Saving);
                        match upload_image(&ta, &body, &app, file).await {
                            Ok(()) => status.set(SaveStatus::Idle),
                            Err(_) => status.set(SaveStatus::Error("Image upload failed.".into())),
                        }
                        el.set_value("");
                    }));
                }))
            })
        }))
    })
}

async fn upload_image(
    ta: &Rc<RefCell<Option<HtmlTextAreaElement>>>,
    body: &Mutable<String>,
    app: &Arc<App>,
    file: web_sys::File,
) -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::JsValue;
    let win = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let origin = {
        let loc = win.location();
        format!("{}//{}", loc.protocol()?, loc.host()?)
    };

    let form = web_sys::FormData::new()?;
    form.append_with_blob_and_filename("file", &file, &file.name())?;

    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_body(&form);
    let request =
        web_sys::Request::new_with_str_and_init(&format!("{origin}/api/media/upload"), &init)?;
    if let Some(token) = app.auth_token.get_cloned() {
        request
            .headers()
            .set("Authorization", &format!("Bearer {token}"))?;
    }

    let resp = wasm_bindgen_futures::JsFuture::from(win.fetch_with_request(&request)).await?;
    let resp: web_sys::Response = resp.dyn_into()?;
    if !resp.ok() {
        return Err(JsValue::from_str("upload failed"));
    }
    let text = wasm_bindgen_futures::JsFuture::from(resp.text()?)
        .await?
        .as_string()
        .unwrap_or_default();
    let upload: colophon_api::UploadResponse =
        serde_json::from_str(&text).map_err(|e| JsValue::from_str(&e.to_string()))?;

    let markdown = format!(
        "![{}](/api/media/download/{})",
        upload.file_name, upload.file_id
    );
    insert_at_cursor(ta, body, &markdown);
    Ok(())
}

fn insert_at_cursor(
    ta: &Rc<RefCell<Option<HtmlTextAreaElement>>>,
    body: &Mutable<String>,
    text: &str,
) {
    let Some(el) = ta.borrow().clone() else {
        return;
    };
    let _ = el.set_range_text(text);
    body.set(el.value());
    mark_dirty();
    let _ = el.focus();
}

fn tb_btn(label: &str, on_click: impl Fn() + 'static) -> Dom {
    html!("button", {
        .class("font-code")
        .dwclass!("text-xs text-woodsmoke-300 border border-woodsmoke-800 rounded-md p-l-2 p-r-2 p-t-1 p-b-1")
        .style("cursor", "pointer")
        .style("background", "transparent")
        .text(label)
        .event(move |_: events::Click| on_click())
    })
}

fn wrap(
    ta: &Rc<RefCell<Option<HtmlTextAreaElement>>>,
    body: &Mutable<String>,
    before: &str,
    after: &str,
) {
    let Some(el) = ta.borrow().clone() else {
        return;
    };
    let start = el.selection_start().ok().flatten().unwrap_or(0);
    let end = el.selection_end().ok().flatten().unwrap_or(start);
    let units: Vec<u16> = el.value().encode_utf16().collect();
    let s = (start as usize).min(units.len());
    let e = (end as usize).min(units.len());
    let selected = String::from_utf16_lossy(&units[s..e]);
    let replacement = format!("{before}{selected}{after}");
    let _ = el.set_range_text(&replacement);
    body.set(el.value());
    mark_dirty();
    let _ = el.focus();
    let caret =
        start + before.encode_utf16().count() as u32 + selected.encode_utf16().count() as u32;
    let _ = el.set_selection_range(caret, caret);
}

fn prefix(ta: &Rc<RefCell<Option<HtmlTextAreaElement>>>, body: &Mutable<String>, prefix: &str) {
    let Some(el) = ta.borrow().clone() else {
        return;
    };
    let start = el.selection_start().ok().flatten().unwrap_or(0);
    let units: Vec<u16> = el.value().encode_utf16().collect();
    let mut ls = (start as usize).min(units.len());
    while ls > 0 && units[ls - 1] != 0x000A {
        ls -= 1;
    }
    let _ = el.set_selection_range(ls as u32, ls as u32);
    let _ = el.set_range_text(prefix);
    body.set(el.value());
    mark_dirty();
    let _ = el.focus();
}

// ---- misc helpers ----

/// Client-side slug preview for the editor's auto-fill only. The server's
/// `slugify` is authoritative (and falls back to "post" for an empty result);
/// here an empty result stays empty so the server derives the slug from the
/// title on save.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// A list row with a title, status, edit link, and a confirmed delete button.
pub fn admin_row(
    title: &str,
    status: &str,
    edit_href: &str,
    on_delete: impl Fn() + 'static,
) -> Dom {
    html!("div", {
        .dwclass!("flex flex-row align-items-center gap-4 p-l-4 p-r-4 p-t-3 p-b-3 rounded-lg border border-woodsmoke-800 bg-woodsmoke-900")
        .child(html!("span", { .dwclass!("text-woodsmoke-100").style("flex", "1").text(title) }))
        .child(html!("span", { .class("font-code").dwclass!("text-xs text-woodsmoke-500").text(status) }))
        .child(html!("a", { .attr("href", edit_href).dwclass!("text-sm text-apple-400").text("Edit") }))
        .child(html!("button", {
            .dwclass!("text-sm text-red-400")
            .style("cursor", "pointer")
            .style("background", "transparent")
            .style("border", "0")
            .text("Delete")
            .event(move |_: events::Click| {
                let ok = web_sys::window()
                    .and_then(|w| w.confirm_with_message("Delete this item? This can't be undone.").ok())
                    .unwrap_or(false);
                if ok {
                    on_delete();
                }
            })
        }))
    })
}
