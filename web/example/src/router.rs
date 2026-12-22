//! The host owns the public pages, which live at real paths; `#/admin/*` is
//! delegated to `colophon_admin_ui::admin`.

use colophon_admin_ui::{admin, routing};
use futures_signals::signal::{Signal, SignalExt};

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    Home,
    Blog,
    BlogPost(String),
    Videos,
    Projects,
    ProjectDetail(String),
    About,
    /// Any `#/admin/*` route, handled by the admin-ui crate.
    Admin(admin::Route),
    NotFound,
}

pub fn route() -> impl Signal<Item = Route> {
    routing::address().map(|address| resolve(&address))
}

fn resolve(address: &str) -> Route {
    if let Some(route) = admin::match_route(address) {
        return Route::Admin(route);
    }
    let segments: Vec<&str> = address.split('/').skip(1).collect();
    match segments[..] {
        [""] => Route::Home,
        ["blog"] => Route::Blog,
        ["blog", slug] => Route::BlogPost(slug.to_string()),
        ["videos"] => Route::Videos,
        ["projects"] => Route::Projects,
        ["projects", slug] => Route::ProjectDetail(slug.to_string()),
        ["about"] => Route::About,
        _ => Route::NotFound,
    }
}
