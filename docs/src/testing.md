# Testing

colophon aims to be a *high-trust* codebase: the tests are easy to run, fast, and exercise
the real app — not mocks.

## Backend: hermetic `axum-test` integration tests

The primary suite is 34 integration tests that spin up the **real** Axum app over an
**in-memory SQLite** database with [`axum-test`](https://docs.rs/axum-test). No `DATABASE_URL`,
no network, no fixtures, no codegen:

```bash
cargo test --workspace
```

Each test builds the app the same way a few lines do everywhere:

```rust
let pool = memory_pool().await?;                       // fresh, fully-migrated DB
let service = service_from_pool(pool, renderer);
let auth = StaticTokenAuthProvider::new(TOKEN, "tester", ["content:write".into()]);
let server = TestServer::new(build_router(service, auth))?;

let created = server.post("/api/v1/admin/posts")
    .authorization_bearer(TOKEN).json(&body).await;
created.assert_status(StatusCode::CREATED);
```

Because the queries are checked at runtime and the DB is in-memory, `cargo test` is fully
hermetic — the property you want for a CMS engine.

## End-to-end: Playwright

A black-box Playwright suite (`e2e/`) drives the **example app** through real browser flows —
admin login → list → editor → create/publish → public view → site editor — and captures the
screenshots used in this documentation. It runs green and deterministic in ~9 seconds:

```bash
(cd web/example && trunk build --release)
cargo build -p colophon-server
cd e2e && npm install && npx playwright install chromium
npx playwright test
```

The suite seeds the dev token into `sessionStorage` to authenticate, and serves a seeded
in-memory instance via Playwright's `webServer`. See `e2e/README.md` for the details (and one
headless-specific note: the fixture blocks web-font requests so screenshots capture
deterministically).
