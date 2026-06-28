# Deployment

colophon is a **single binary, single instance**, behind an HTTPS reverse proxy. Build the
release binary and the SPA, then run the binary with the SPA directory and a persistent data
volume.

## Build

```bash
(cd web/example && trunk build --release)     # or your own host app
cargo build --release -p colophon-server
```

The binary serves the JSON API under `/api`, the auth routes under `/auth`, the MCP server at
`/mcp`, and falls back to serving `FRONTEND_DIST` for everything else.

## Run

```bash
APP_ENV=production \
DATABASE_URL=sqlite:///data/colophon.db \
UPLOADS_DIR=/data/uploads \
FRONTEND_DIST=/srv/colophon/dist \
GITHUB_CLIENT_ID=... GITHUB_CLIENT_SECRET=... JWT_SECRET=... \
ADMIN_GITHUB_LOGINS=you \
PUBLIC_BASE_URL=https://your.domain \
MCP_ALLOWED_HOSTS=your.domain \
  ./target/release/colophon-server
```

Put it behind a reverse proxy that terminates TLS (Caddy, nginx, …) and forwards to
`:3000`. Caddy's automatic HTTPS makes this a two-line site block. The server handles
`SIGTERM` gracefully (checkpoints SQLite on shutdown), so container stops are safe.

## State & backups

All state — the SQLite database and uploaded media — lives under one directory
(`/data` above). Keep it on a persistent volume.

colophon exposes a full backup/restore over the API (`content:write`):

```bash
# pull a gzipped snapshot of all content + media
curl -fSL -H "Authorization: Bearer $TOKEN" \
  https://your.domain/api/v1/admin/backup -o colophon-$(date +%F).tar.gz

# restore (destructive replace)
curl -fS -H "Authorization: Bearer $TOKEN" \
  -F "file=@colophon-DATE.tar.gz;type=application/gzip" \
  https://your.domain/api/v1/admin/restore
```

Cron the backup off-box; the volume is a single point of failure.

> **Build off the target host.** Compiling Rust + the WASM frontend wants several GB of RAM;
> a tiny server can OOM. It only needs to *run* the binary.
