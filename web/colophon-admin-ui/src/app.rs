//! App-wide context: the typed API client plus the (optional) auth token,
//! threaded into every page as `Arc<App>`.

use std::sync::Arc;

use colophon_api::{CmsServiceClient, CmsServiceClientBuilder, SiteSettings};
use futures_signals::signal::{Mutable, Signal};
use wasm_bindgen_futures::spawn_local;

const TOKEN_KEY: &str = "colophon_jwt";

/// Whether the current visitor may use the admin UI. Tracks the result of the
/// `/me` check so the shell is shown only to allowlisted admins (not to any
/// authenticated GitHub user) — server endpoints enforce this independently.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdminState {
    /// No token present.
    Anon,
    /// Token present, `/me` in flight.
    Checking,
    /// Token belongs to an allowlisted admin.
    Admin,
    /// Authenticated, but not an admin.
    Denied,
}

#[derive(Clone)]
pub struct App {
    pub client: CmsServiceClient,
    pub auth_token: Mutable<Option<String>>,
    /// Editable front-page copy. Seeded with `SiteSettings::default()` so the UI
    /// renders instantly, then overwritten by the `/site` fetch (and by admin
    /// saves) — every consumer reads it reactively, so it updates in place.
    pub site: Mutable<SiteSettings>,
    admin: Mutable<AdminState>,
}

impl App {
    pub fn new() -> Arc<Self> {
        let win = web_sys::window().expect("no window");
        let loc = win.location();
        // server_url = origin; the client appends the contract's base_path (/api/v1).
        let origin = format!(
            "{}//{}",
            loc.protocol().unwrap_or_default(),
            loc.host().unwrap_or_default()
        );
        let client = CmsServiceClientBuilder::new(origin)
            .build()
            .expect("failed to build API client");

        let stored = win
            .session_storage()
            .ok()
            .flatten()
            .and_then(|s| s.get_item(TOKEN_KEY).ok().flatten());

        // `Arc` (not `Rc`) because every page takes `Arc<App>`; the wasm client
        // isn't `Send`/`Sync`, but the browser is single-threaded so this is safe.
        #[allow(clippy::arc_with_non_send_sync)]
        let app = Arc::new(Self {
            client,
            auth_token: Mutable::new(stored),
            site: Mutable::new(SiteSettings::default()),
            admin: Mutable::new(AdminState::Anon),
        });

        // A fresh token arriving via the OAuth callback (`#/admin?token=..`)
        // wins; persist it and scrub it from the URL.
        if let Some(token) = take_fragment_token(&win) {
            app.store_token(token);
        }

        // If we have a token (fresh or restored), verify admin status via /me.
        if app.auth_token.get_cloned().is_some() {
            app.admin.set(AdminState::Checking);
            check_admin(app.clone());
        }

        // Load the customized site copy (public endpoint); defaults stay if it fails.
        load_site(app.clone());
        app
    }

    /// The admin-access state, for gating the admin shell.
    pub fn admin_state(&self) -> impl Signal<Item = AdminState> {
        self.admin.signal()
    }

    /// A clone of the client with the current bearer token applied (for writes).
    pub fn authed_client(&self) -> CmsServiceClient {
        let mut client = self.client.clone();
        client.set_bearer_token(self.auth_token.get_cloned());
        client
    }

    /// Persist a token without triggering an admin re-check (the caller decides).
    fn store_token(&self, jwt: String) {
        if let Some(storage) = web_sys::window().and_then(|w| w.session_storage().ok().flatten()) {
            let _ = storage.set_item(TOKEN_KEY, &jwt);
        }
        self.auth_token.set(Some(jwt));
    }

    pub fn clear_token(&self) {
        if let Some(storage) = web_sys::window().and_then(|w| w.session_storage().ok().flatten()) {
            let _ = storage.remove_item(TOKEN_KEY);
        }
        self.auth_token.set(None);
        self.admin.set(AdminState::Anon);
        dominator::routing::go_to_url("#/admin");
    }

    /// Explicit logout: drop the local token *and* navigate to `/auth/logout` so
    /// the server clears the httpOnly session cookie (which media `<img>` loads
    /// use). JS can't clear an httpOnly cookie itself.
    pub fn logout(&self) {
        if let Some(storage) = web_sys::window().and_then(|w| w.session_storage().ok().flatten()) {
            let _ = storage.remove_item(TOKEN_KEY);
        }
        self.auth_token.set(None);
        self.admin.set(AdminState::Anon);
        if let Some(loc) = web_sys::window().map(|w| w.location()) {
            let _ = loc.set_href("/auth/logout");
        }
    }
}

/// Fetch the customized site settings; on failure the built-in defaults remain.
fn load_site(app: Arc<App>) {
    spawn_local(async move {
        if let Ok(settings) = app.client.get_site().await {
            app.site.set(settings);
        }
    });
}

/// Verify the stored token against `/me`: an admin token enables the shell, a
/// non-admin is denied, and an invalid/expired token is cleared (→ login).
fn check_admin(app: Arc<App>) {
    spawn_local(async move {
        match app.authed_client().get_me().await {
            Ok(me) if me.is_admin => app.admin.set(AdminState::Admin),
            Ok(_) => app.admin.set(AdminState::Denied),
            Err(_) => app.clear_token(),
        }
    });
}

/// Read `token=` from the URL fragment's query (OAuth callback lands on
/// `#/admin?token=..`), then strip it while preserving the path + hash route so
/// the token isn't bookmarked, logged, or leaked via `Referer`.
fn take_fragment_token(win: &web_sys::Window) -> Option<String> {
    let loc = win.location();
    let hash = loc.hash().ok()?; // e.g. "#/admin?token=JWT"
    let (route, query) = hash.split_once('?')?;
    let params = web_sys::UrlSearchParams::new_with_str(query).ok()?;
    let token = params.get("token")?;
    if let Ok(history) = win.history() {
        let pathname = loc.pathname().unwrap_or_else(|_| "/".to_string());
        let clean = format!("{pathname}{route}");
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&clean));
    }
    Some(token)
}
