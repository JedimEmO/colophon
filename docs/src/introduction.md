# colophon

> *A colophon is the imprint at the end of a book — the note that says how it was made.*

**colophon** is a small, fast, **full-Rust CMS**. One [Axum](https://github.com/tokio-rs/axum)
binary serves a JSON API, a WebAssembly admin UI, and an authenticated
[MCP](https://modelcontextprotocol.io) server; [SQLite](https://www.sqlite.org) for storage.

The backend and the frontend share **one typed API contract**, so a change to an
endpoint is a compile error on both sides.

![The colophon public site](./images/home.png)

## Why

- **One language, end to end.** The API, the admin UI, and the shared contract are all
  Rust. No second language for the frontend, no JavaScript build step in the core.
- **A typed contract.** The `rest_service!` / `file_service!` blocks in `colophon-api`
  generate the Axum router *and* the WASM client from a single declaration.
- **Hermetic tests.** Every backend test spins up the real Axum app over an in-memory
  SQLite database with [`axum-test`](https://docs.rs/axum-test) — no `DATABASE_URL`, no
  network, no fixtures to provision. `cargo test` just works.
- **Markdown authoring.** Posts, videos, and projects are written in markdown, rendered
  with `pulldown-cmark`, highlighted with `syntect`, and sanitized with `ammonia` — at
  write time, so reads are static HTML.
- **AI-assisted authoring.** An authenticated MCP server exposes the whole CMS as tools.

## What's in the box

| Crate / part | Role |
|---|---|
| `colophon-api` | the shared `rest_service!`/`file_service!` contract + DTOs (native + wasm32) |
| `colophon-server` | the Axum engine: sqlx/SQLite, auth, markdown, media, MCP, backup/restore |
| `colophon-admin-ui` | a reusable dominator/WASM admin UI + UI kit |
| `example` | a minimal host app: the admin UI + a small public site |

colophon is licensed under **MIT OR Apache-2.0**.
