//! Hash router: the host owns the public routes; `#/admin/*` is delegated to
//! `colophon_admin_ui::admin`.

use colophon_admin_ui::admin;
use dominator::routing::url;
use futures_signals::signal::{Signal, SignalExt};
use matchit::{Params, Router};
use wasm_bindgen::UnwrapThrowExt;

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

type RouteResolver = Box<dyn Fn(Params) -> Result<Route, ()>>;

pub struct AppRouter {
    router: Router<RouteResolver>,
}

impl AppRouter {
    fn resolve(&self, hash: &str) -> Route {
        // Ignore any `?…` after the hash route (the OAuth callback lands on
        // `#/admin?token=…`; the token is consumed in `App::new`).
        let hash = hash.split('?').next().unwrap_or(hash);
        // Admin routes win and are handled by the reusable crate.
        if let Some(route) = admin::match_route(hash) {
            return Route::Admin(route);
        }
        match self.router.at(hash) {
            Ok(m) => (m.value)(m.params).unwrap_or(Route::NotFound),
            Err(_) => Route::NotFound,
        }
    }

    pub fn signal(self) -> impl Signal<Item = Route> {
        url()
            .signal_ref(|current| web_sys::Url::new(current).expect_throw("invalid url"))
            .map(move |parsed| {
                let hash = parsed.hash();
                let hash = if hash.is_empty() {
                    "#/".to_string()
                } else {
                    hash
                };
                self.resolve(&hash)
            })
    }
}

pub fn make_app_router() -> AppRouter {
    let mut router = Router::<RouteResolver>::new();
    router
        .insert("#/", Box::new(|_| Ok(Route::Home)))
        .unwrap_throw();
    router
        .insert("#/blog", Box::new(|_| Ok(Route::Blog)))
        .unwrap_throw();
    router
        .insert(
            "#/blog/{slug}",
            Box::new(|p: Params| Ok(Route::BlogPost(p.get("slug").ok_or(())?.to_string()))),
        )
        .unwrap_throw();
    router
        .insert("#/videos", Box::new(|_| Ok(Route::Videos)))
        .unwrap_throw();
    router
        .insert("#/projects", Box::new(|_| Ok(Route::Projects)))
        .unwrap_throw();
    router
        .insert(
            "#/projects/{slug}",
            Box::new(|p: Params| Ok(Route::ProjectDetail(p.get("slug").ok_or(())?.to_string()))),
        )
        .unwrap_throw();
    router
        .insert("#/about", Box::new(|_| Ok(Route::About)))
        .unwrap_throw();
    AppRouter { router }
}
