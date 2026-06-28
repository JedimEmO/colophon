set dotenv-load := true

default: check

# One command: build the SPA, then run a seeded in-memory server that serves it.
# Open http://localhost:3000 — sign in to the admin with the dev token.
dev:
    cd web/example && trunk build
    DATABASE_URL=sqlite::memory: SEED_DEMO=true DEV_API_TOKEN=dev APP_ENV=development \
      FRONTEND_DIST=web/example/dist cargo run -p colophon-server

# --- backend ---
run:
    cargo run -p colophon-server

check:
    cargo clippy --workspace --all-targets -- -D warnings

test:
    cargo test --workspace

fmt:
    cargo fmt --all

fmt-check:
    cargo fmt --all -- --check

# --- frontend (wasm) ---
# the shared contract compiles for the browser client
wasm-check:
    cargo check -p colophon-api --target wasm32-unknown-unknown --no-default-features --features client

# the whole web workspace (admin-ui lib + example)
web-check:
    cargo check --manifest-path web/Cargo.toml --target wasm32-unknown-unknown

web-serve:
    cd web/example && trunk serve

web-build:
    cd web/example && trunk build --release

# --- end-to-end + docs ---
e2e:
    cd web/example && trunk build --release
    cargo build -p colophon-server
    cd e2e && npm install && npx playwright install chromium && npx playwright test

docs:
    mdbook serve docs --open

docs-build:
    mdbook build docs

# everything CI runs
ci: fmt-check check test wasm-check web-check
