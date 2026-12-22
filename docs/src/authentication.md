# Authentication

colophon separates **identity** (who are you?) from **permissions** (what may you do?). Both
are built on [rust-api-stack](https://github.com/JedimEmO/rust-api-stack) traits, so the
defaults ship out of the box and other providers drop in without touching the engine.

- **Public reads** need nothing — but they're *optionally* authenticated: present a valid
  bearer token and colophon shows the [access-controlled content](./access-control.md) the
  caller is entitled to (an absent or invalid token is silently anonymous, never a `401`).
  These endpoints are declared `OPTIONAL_AUTH` in the RAS contract, so the optional caller
  arrives as an explicit, typed handler argument.
- **All writes** require the `content:write` permission.

## GitHub OAuth (the default)

Configure a GitHub OAuth app and the server enables `/auth/login`:

```bash
GITHUB_CLIENT_ID=...        GITHUB_CLIENT_SECRET=...
JWT_SECRET=$(openssl rand -base64 48)        # >= 32 bytes, required with GitHub
REDIRECT_URI=https://your.domain/auth/callback
ADMIN_GITHUB_LOGINS=octocat                  # and/or ADMIN_GITHUB_IDS=123456
```

The flow: `/auth/login` → GitHub → `/auth/callback` mints a short-lived JWT and hands it to
the SPA via the URL fragment (`#/admin?token=…`, never the query string). `GitHubAllowlistPermissions`
grants `content:write` only to allowlisted ids/logins; everyone else is read-only. The admin
shell is gated on a verified `/me` check, and every endpoint enforces the permission
independently.

## Dev token (local only)

For local authoring without GitHub, set a static bearer token — **honored only when
`APP_ENV=development`** (it is refused in production, even if left set):

```bash
DEV_API_TOKEN=dev APP_ENV=development
```

Then `Authorization: Bearer dev` grants `content:write`. The admin UI uses this as its login
locally.

## Swapping providers

`GithubIdentityProvider` implements the RAS `IdentityProvider` trait, and
`GitHubAllowlistPermissions` implements `UserPermissions`. To add Google, an LDAP directory,
or a database-backed permission table, implement those traits and register them in the
server's wiring — the service layer only ever checks the `content:write` permission *string*,
never GitHub.
