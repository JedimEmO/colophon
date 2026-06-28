# Contributing

Contributions are welcome. colophon is **MIT OR Apache-2.0**; by contributing you agree your
work is dual-licensed the same way.

## Toolchain

- **Stable Rust** builds everything — backend and frontend. The frontend additionally needs
  the wasm target and [Trunk](https://trunkrs.dev):
  ```bash
  rustup target add wasm32-unknown-unknown
  cargo install trunk
  ```
- **Node** (for the Playwright e2e only).
- *(Optional)* a pinned nightly + `rust-src` is used only for an opt-in **minimum-size** wasm
  build (`-Z build-std` + `panic=immediate-abort`, ~12% smaller). It is **not required** —
  the default example builds on stable.

## Build, lint, test

```bash
# backend
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                       # 34 hermetic tests

# frontend
cd web && cargo clippy --target wasm32-unknown-unknown -- -D warnings
cd web/example && trunk build

# end to end (see e2e/README.md)
cd e2e && npm install && npx playwright install chromium && npx playwright test
```

CI runs all of this on every push.

## Layout

| Path | What |
|---|---|
| `crates/colophon-api` | the shared contract + DTOs |
| `crates/colophon-server` | the Axum engine + integration tests |
| `migrations/` | embedded sqlx migrations |
| `web/colophon-admin-ui` | the reusable admin UI library |
| `web/example` | the reference host app |
| `e2e/` | Playwright e2e + screenshot capture |
| `docs/` | this mdBook |

## Conventions

- Public reads at `/<resource>`; all writes under `/admin/...`, gated by `content:write`.
- Markdown is rendered + sanitized at **write** time.
- Single instance only (SQLite single-writer; in-process session/OAuth/MCP state).
- Keep the contract (`colophon-api`) the single source of truth — change it first, let both
  sides recompile against it.
