# colophon

> *A colophon is the imprint at the end of a book — the note that says how it was made.*

**colophon** is a small, fast, **full-Rust CMS**. One Axum binary serves a JSON API, a
WebAssembly admin UI, and an authenticated [MCP](https://modelcontextprotocol.io) server;
SQLite for storage. The backend and the frontend share **one typed API contract**, so a
change to an endpoint is a compile error on both sides.

Licensed under **MIT OR Apache-2.0**.

> **Status:** early. The backend engine + test suite are extracted and green; the reusable
> admin UI, example app, Playwright e2e, and docs site are in progress (see the roadmap).

## Why

- **One language, end to end.** API, admin UI, and the shared contract are all Rust. No
  second language for the frontend, no JavaScript build step in the core.
- **Typed contract.** The `rest_service!` / `file_service!` blocks in `colophon-api` generate
  the Axum router *and* the WASM client from one declaration.
- **Hermetic tests.** Every backend test spins up the real Axum app over an in-memory SQLite
  database with [`axum-test`](https://docs.rs/axum-test) — no `DATABASE_URL`, no network, no
  fixtures to provision. `cargo test` just works.
- **Markdown authoring.** Posts/Videos/Projects are written in markdown, rendered with
  `pulldown-cmark`, highlighted with `syntect`, and sanitized with `ammonia` — at write time.
- **AI-assisted authoring.** An authenticated MCP server exposes the whole CMS as tools.

## Content model

Posts (blog) · Videos (embeds) · Projects (portfolio) · a singleton Profile (about) · and
editable Site copy (hero / nav / footer / page titles). Public reads are unauthenticated;
all writes live under `/admin/...` behind a `content:write` permission.

## Architecture

```
crates/
  colophon-api      # shared rest_service!/file_service! contract + DTOs (native + wasm32)
  colophon-server   # Axum engine: sqlx/SQLite, auth, markdown, media, MCP, backup
migrations/         # embedded sqlx migrations (no DATABASE_URL needed at build)
```

Auth is GitHub OAuth2 → JWT by default, but it's wired on the
[rust-api-stack](https://github.com/JedimEmO/rust-api-stack) `IdentityProvider` /
`UserPermissions` traits, so other providers drop in without touching the engine.

## Quickstart (backend)

Run a fully-seeded instance in memory, with a dev bearer token for local authoring:

```bash
DATABASE_URL=sqlite::memory: SEED_DEMO=true DEV_API_TOKEN=dev APP_ENV=development \
  cargo run -p colophon-server
# API at http://127.0.0.1:3000/api/v1 ; OpenAPI at /api/v1/docs
curl http://127.0.0.1:3000/api/v1/posts        # public reads
```

Run the tests (hermetic — no setup):

```bash
cargo test --workspace
```

## Roadmap

- [x] Extract + de-brand the backend engine; full `axum-test` suite green
- [ ] `colophon-admin-ui` — reusable dominator/WASM admin UI library + example app
- [ ] Playwright e2e on the example app → screenshots
- [ ] mdBook documentation site (GitHub Pages) with embedded screenshots
- [ ] One-command dev (`just dev`) + `docker compose` quickstart

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.
