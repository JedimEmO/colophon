# Contributing to colophon

Thanks for your interest! colophon is dual-licensed **MIT OR Apache-2.0**; by contributing
you agree your work is licensed the same way.

Everything builds on **stable Rust**. Quick loop:

```bash
# backend — hermetic, no DB or network needed
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# frontend (needs: rustup target add wasm32-unknown-unknown; cargo install trunk)
cd web && cargo clippy --target wasm32-unknown-unknown -- -D warnings
cd web/example && trunk build

# end to end (needs Node)
cd e2e && npm install && npx playwright install chromium && npx playwright test
```

CI runs all of the above on every push.

Full guide — toolchain, repo layout, conventions, and how to add a content type — is in the
docs: [`docs/src/contributing.md`](docs/src/contributing.md) and
[`docs/src/extending.md`](docs/src/extending.md).
