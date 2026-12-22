//! colophon example app: a minimal host that renders its own public pages and
//! delegates `#/admin/*` to the reusable `colophon-admin-ui` admin interface.

mod pages;
mod router;

use std::sync::Arc;

use dominator::{body, clone, html, Dom};
use dwind::prelude::*;
use dwind_macros::dwclass;
use dwui::theme::prelude::ColorsCssVariables;
use futures_signals::signal::SignalExt;

use colophon_admin_ui::{admin, components, routing, App, APP_KEYFRAMES};
use router::{route, Route};

#[cfg(not(test))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
async fn main() {
    console_error_panic_hook::set_once();
    wasm_log::init(Default::default());

    let app = App::new();
    // Inside the body, not in its place: Chrome may never draw a page whose body
    // is gone before the first paint.
    dominator::append_dom(&body(), main_view(app));
}

// `DWIND_COLORS` is the palette map consumed by `ColorsCssVariables::new`; dwind
// marks it deprecated but ships no map-shaped replacement, so allow it here.
#[allow(deprecated)]
fn main_view(app: Arc<App>) -> Dom {
    dwind::stylesheet();
    // The default colophon theme is a curation of dwind's stock palettes; swap
    // these to re-skin the app.
    dwui::theme::apply_style_sheet(Some(ColorsCssVariables::new(
        &DWIND_COLORS["apple"],     // primary / accent
        &DWIND_COLORS["woodsmoke"], // text on primary
        &DWIND_COLORS["woodsmoke"], // background (near-black)
        &DWIND_COLORS["red"],       // error
    )));
    dominator::stylesheet_raw(APP_KEYFRAMES);

    html!("div", {
        .dwclass!("text-woodsmoke-100 bg-woodsmoke-950 h-full overflow-y-auto overflow-x-hidden")
        .apply(routing::handle_links)
        .child(components::top_nav(&app))
        .child(html!("main", {
            .child_signal(route().map(clone!(app => move |route| {
                Some(render(app.clone(), route))
            })))
        }))
        .child(components::footer(&app))
    })
}

fn render(app: Arc<App>, route: Route) -> Dom {
    match &route {
        Route::Home => routing::set_title(None),
        Route::Blog => routing::set_title(Some("Blog")),
        Route::Videos => routing::set_title(Some("Videos")),
        Route::Projects => routing::set_title(Some("Projects")),
        Route::About => routing::set_title(Some("About")),
        Route::Admin(_) => routing::set_title(Some("Admin")),
        Route::NotFound => routing::set_title(Some("Not found")),
        // Named by the page, once it has loaded.
        Route::BlogPost(_) | Route::ProjectDetail(_) => {}
    }
    match route {
        Route::Home => pages::home::home_page(app),
        Route::Blog => pages::blog::blog_list_page(app),
        Route::BlogPost(slug) => pages::blog::blog_post_page(app, slug),
        Route::Videos => pages::misc::videos_page(app),
        Route::Projects => pages::misc::projects_page(app),
        Route::ProjectDetail(slug) => pages::misc::project_page(app, slug),
        Route::About => pages::misc::about_page(app),
        // Everything under `#/admin/*` is the reusable admin UI.
        Route::Admin(route) => admin::view(app, &route),
        Route::NotFound => pages::misc::not_found(),
    }
}
