# Extending colophon

## Use colophon in your own app

`colophon-admin-ui` is a published-style library crate. A host app:

1. depends on `colophon-api` (client feature) and `colophon-admin-ui`,
2. constructs an `App`, applies a theme, and renders its own public pages with the UI kit,
3. builds its router on `routing::address()`, and puts `routing::handle_links` on its root element,
4. delegates `#/admin/*` to the admin crate:

```rust
use colophon_admin_ui::{admin, App};

fn render(app: Arc<App>, address: &str) -> Dom {
    if let Some(route) = admin::match_route(address) {
        return admin::view(app, &route);   // the whole admin UI
    }
    // ...your public routes...
}
```

The `example` crate in this repo is exactly this, kept minimal. The MathiasCodes site is a
second host with a custom public design.

## Public pages and link previews

Public pages live at real paths. The server answers these with the built `index.html`,
and replaces its `<title>` with the title, description and picture of that page.
Link previews and search engines read those, since they don't run the SPA.

| Path | Described by |
|---|---|
| `/` | The site name (the `<title>` of `index.html`) and the hero subtitle |
| `/blog`, `/tag/<tag>`, `/videos`, `/projects`, `/about` | The page titles and subtitles in the site settings |
| `/blog/<slug>` | The post's title, excerpt and cover image |
| `/projects/<slug>` | The project's name, tagline and cover image |

Only published content that everyone may read is described.
A draft or a restricted post answers exactly like a missing one.

Put a `card.jpg` (1200x630) at the root of the build to give the other pages a picture.
Leave the description, canonical and `og:` tags out of `index.html`, because the server writes them.
Set `PUBLIC_BASE_URL` in production; the previews need absolute addresses.

A host with public pages of its own describes them by starting the server with `run_with`:

```rust
colophon_server::run_with(cfg, Host {
    pages: Arc::new(|path| {
        (path == "/games").then(|| PageMeta { title: "Games".into(), ..Default::default() })
    }),
    ..Default::default()
}).await
```

`Host::routes` takes an axum `Router` with API routes of the host's own.
They run without authentication.

An address in the form `/#/blog/<slug>` opens the same page, and is rewritten to the real path.

## Theming

The default theme is a curation of [dwind](https://github.com/JedimEmO/dwind)'s stock
palettes (`apple` accent on a near-black `woodsmoke` background), applied once at startup:

```rust
dwui::theme::apply_style_sheet(Some(ColorsCssVariables::new(
    &DWIND_COLORS["apple"], &DWIND_COLORS["woodsmoke"],
    &DWIND_COLORS["woodsmoke"], &DWIND_COLORS["red"],
)));
```

Swap those palettes (and the `<style>` block in `index.html`) to re-skin the app.

## Add a content type

The three sluggable types follow one pattern, so adding a fourth is mechanical:

1. **Contract** — add the DTOs (`Thing`, `ThingSummary`, `Create/UpdateThingRequest`) and the
   routes to the `rest_service!` block in `colophon-api`.
2. **Persistence** — add a `SqliteThingRepository` (mirror `projects_repo.rs`) and a migration
   for its table.
3. **Service** — wire it into `CmsServiceImpl`; the generic `ContentRepository<T>` helpers,
   `slugify`, write-time render, and draft visibility are reused.
4. **Admin UI** — add a `thing.rs` submodule using the shared `editor_view` scaffold (mirror
   `posts.rs`, ~150 lines), and a route in `admin::Route` / `match_route` / `view`.

Because the contract is shared, the server trait and the WASM client both update from step 1
and won't compile until the rest follows.
