# Extending colophon

## Use colophon in your own app

`colophon-admin-ui` is a published-style library crate. A host app:

1. depends on `colophon-api` (client feature) and `colophon-admin-ui`,
2. constructs an `App`, applies a theme, and renders its own public pages with the UI kit,
3. delegates `#/admin/*` to the admin crate:

```rust
use colophon_admin_ui::{admin, App};

fn render(app: Arc<App>, hash: &str) -> Dom {
    if let Some(route) = admin::match_route(hash) {
        return admin::view(app, &route);   // the whole admin UI
    }
    // ...your public routes...
}
```

The `example` crate in this repo is exactly this, kept minimal. The MathiasCodes site is a
second host with a custom public design.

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
