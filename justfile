set dotenv-load := true

db_url := env_var_or_default("DATABASE_URL", "sqlite://data/colophon.db")

default: check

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

# verify the workspace builds with the committed offline sqlx cache (CI parity)
check-offline:
    SQLX_OFFLINE=true cargo clippy --workspace --all-targets -- -D warnings

# --- database (requires sqlx-cli: cargo install sqlx-cli --no-default-features --features sqlite,rustls) ---
db-setup:
    mkdir -p data uploads
    sqlx database create --database-url {{db_url}}
    sqlx migrate run --database-url {{db_url}}

migrate-add name:
    sqlx migrate add {{name}}

# regenerate committed offline query cache after changing any query!/query_as!
prepare:
    cargo sqlx prepare --workspace --database-url {{db_url}}

# --- wasm / frontend ---
# fast check that the shared api crate compiles for the browser client
wasm-check:
    cargo check -p colophon-api --target wasm32-unknown-unknown --no-default-features --features client

# full frontend crate check for wasm32
web-check:
    cargo check --manifest-path web/Cargo.toml --target wasm32-unknown-unknown

web-serve:
    cd web && trunk serve

web-build:
    cd web && trunk build --release

ci: fmt-check check-offline test wasm-check
