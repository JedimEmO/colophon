# Quickstart

## Run the backend (seeded, in memory)

The fastest way to see colophon is a fully-seeded instance in memory, with a dev bearer
token for local authoring:

```bash
DATABASE_URL=sqlite::memory: SEED_DEMO=true DEV_API_TOKEN=dev APP_ENV=development \
  cargo run -p colophon-server
```

- API at `http://127.0.0.1:3000/api/v1`
- OpenAPI docs at `http://127.0.0.1:3000/api/v1/docs`

```bash
curl http://127.0.0.1:3000/api/v1/posts          # public reads (published only)
curl http://127.0.0.1:3000/api/v1/posts/hello-world
```

## Run the full app (API + admin UI + public site)

Build the example frontend and point the server at it:

```bash
# build the WebAssembly SPA (stable Rust)
(cd web/example && trunk build)

# serve it from the one binary
DATABASE_URL=sqlite::memory: SEED_DEMO=true DEV_API_TOKEN=dev APP_ENV=development \
  FRONTEND_DIST=web/example/dist cargo run -p colophon-server
```

Open `http://127.0.0.1:3000`. To author content locally, the dev token *is* the login —
the admin UI verifies it against `/me`, which grants admin to any `content:write` token.

> You need the `wasm32-unknown-unknown` target and [Trunk](https://trunkrs.dev):
> `rustup target add wasm32-unknown-unknown && cargo install trunk`.

## Run the tests

The backend test suite is hermetic — no database, network, or setup required:

```bash
cargo test --workspace        # 34 axum-test integration tests, in-memory SQLite
```

See [Testing](./testing.md) for the end-to-end Playwright suite too.
