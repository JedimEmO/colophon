# Configuration

Everything is configured by environment variables, parsed in one place
(`colophon-server/src/config.rs`). Nothing about behaviour is hardcoded.

| Variable | Controls | Default |
|---|---|---|
| `DATABASE_URL` | sqlx connection — a file path or `sqlite::memory:` | `sqlite://data/colophon.db` |
| `BIND_HOST` / `BIND_PORT` | listen address | `127.0.0.1` / `3000` |
| `APP_ENV` | `development` ⇒ permissive CORS, docs exposed, dev token honored | `production` |
| `FRONTEND_DIST` | built SPA directory to serve | `./web/dist` |
| `FRAME_SRC` | origins the SPA may embed in a frame, besides YouTube (comma-separated) | — |
| `UPLOADS_DIR` | media blob directory | `./uploads` |
| `SEED_DEMO` | seed demo content if tables are empty | `false` |
| `DEV_API_TOKEN` | static dev bearer (dev only) | — |
| `GITHUB_CLIENT_ID` / `GITHUB_CLIENT_SECRET` | GitHub OAuth app | — |
| `JWT_SECRET` | HS256 session signing (required with GitHub) | — |
| `REDIRECT_URI` | OAuth callback URL | `http://localhost:8811/auth/callback` |
| `ADMIN_GITHUB_IDS` / `ADMIN_GITHUB_LOGINS` | CSV admin allowlist | empty |
| `JWT_TTL_HOURS` | session + OAuth code lifetime | `8` |
| `MCP_ENABLED` | mount `/mcp` | `true` |
| `MCP_ALLOWED_HOSTS` | CSV Host allowlist (DNS-rebind guard) | loopback |
| `MCP_OAUTH_ENABLED` | expose the MCP OAuth2 authorization server | `true` |
| `PUBLIC_BASE_URL` | OAuth issuer / discovery base | from `X-Forwarded-*` |
| `RUST_LOG` | tracing filter | `colophon_server=info,tower_http=info` |

A starting point lives in `.env.example`; copy it to `.env` (loaded via `dotenvy`).

## Notes

- **Single instance only** — SQLite is a single writer, and session/OAuth/MCP state is
  in-process. Don't run more than one replica.
- `DEV_API_TOKEN` and `SEED_DEMO` should stay unset in production.
