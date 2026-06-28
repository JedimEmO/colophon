# Architecture

## Two workspaces, one binary

```
crates/
  colophon-api      # shared rest_service!/file_service! contract + DTOs (native + wasm32)
  colophon-server   # Axum engine: sqlx/SQLite, auth, markdown, media, MCP, backup
migrations/         # embedded sqlx migrations
web/                # SEPARATE workspace (resolver-2 / dwind isolation)
  colophon-admin-ui # reusable dominator/WASM admin UI + UI kit
  example           # a host app: admin UI + a small public site
```

The backend and frontend are **separate Cargo workspaces** so a `cargo --workspace` over the
engine never builds the wasm cdylib natively, and the dwind/dwui world stays isolated. They
meet only at `colophon-api`, which each side compiles for its own target (`--features server`
vs `--features client`).

## The typed contract

`colophon-api` declares the API once with [rust-api-stack](https://github.com/JedimEmO/rust-api-stack)
macros — `rest_service!` for JSON endpoints, `file_service!` for media and backup. From that
one declaration the macros generate the Axum router + the trait the server implements **and**
the typed WASM client the admin UI calls. Change an endpoint and both sides fail to compile
until they agree.

## Request flow

```
browser ──HTTP──▶ Axum router (generated)
                    │  permission gate (content:write)
                    ▼
                  CmsServiceImpl  ── markdown render (write time) ──▶
                    │
                    ▼
                  repositories ──▶ SQLite (sqlx, runtime queries)
```

Writes render + sanitize markdown and store the HTML, so reads are static. The service layer
is provider-agnostic — it checks the `content:write` permission string, never the identity
backend.

## Persistence

SQLite via [`sqlx`](https://github.com/launchbadge/sqlx), using **runtime** queries
(`query_as` + `FromRow` + `QueryBuilder`), not the compile-time `query!` macros. So there's
no `DATABASE_URL` needed at build, no `.sqlx` offline cache, and no codegen step — at the cost
of compile-time SQL checking, which the integration tests cover instead. Migrations are
embedded at compile time via `sqlx::migrate!`.

## The admin UI as a library

`colophon-admin-ui` is a normal Rust crate (not a cdylib) holding the `App` context, a UI kit,
and the admin module. A host app constructs an `App`, renders its own public pages, and
delegates `#/admin/*` to `colophon_admin_ui::admin`. The `example` crate is the reference host;
see [Extending colophon](./extending.md).
