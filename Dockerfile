# Multi-stage build: compile the WASM SPA + the server binary on STABLE Rust, then
# ship a slim runtime image. Build this OFF the target host — compiling Rust + wasm
# wants several GB of RAM; the host only needs to *run* the image.

# ---- build ----
FROM rust:1-bookworm AS builder
ARG TRUNK_VERSION=0.21.14
RUN rustup target add wasm32-unknown-unknown \
 && curl -fsSL "https://github.com/trunk-rs/trunk/releases/download/v${TRUNK_VERSION}/trunk-x86_64-unknown-linux-gnu.tar.gz" \
    | tar -xz -C /usr/local/bin
WORKDIR /src
COPY . .
# Frontend is a separate `web/` workspace; build the example host app first.
RUN cd web/example && trunk build --release
RUN cargo build --release -p colophon-server

# ---- runtime ----
FROM debian:bookworm-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && useradd -r -u 10001 -d /app appuser \
 && mkdir -p /app/web/dist /data \
 && chown -R appuser:appuser /app /data
WORKDIR /app
COPY --from=builder /src/target/release/colophon-server /app/colophon-server
COPY --from=builder /src/web/example/dist /app/web/dist
ENV APP_ENV=production \
    BIND_HOST=0.0.0.0 \
    BIND_PORT=3000 \
    FRONTEND_DIST=/app/web/dist \
    DATABASE_URL=sqlite:///data/colophon.db \
    UPLOADS_DIR=/data/uploads \
    RUST_LOG=colophon_server=info,tower_http=warn
USER appuser
VOLUME ["/data"]
EXPOSE 3000
CMD ["/app/colophon-server"]
