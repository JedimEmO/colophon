# Deploying colophon (Docker + Caddy)

colophon is one container (SPA + REST API + MCP + backup) behind Caddy, which
terminates HTTPS. State (SQLite db + uploaded media) lives in a Docker volume.

> **Build the image OFF the host.** Compiling Rust + the WASM frontend wants several
> GB of RAM; the host only needs to *run* the image. A 1 GB host is comfortable at
> runtime.

## 1. One-time setup
- A host (Ubuntu) with Docker + the compose plugin.
- DNS: an **A record** for your domain → the host's IP.
- Firewall: allow 22, 80, 443.
- A **GitHub OAuth app**: Authorization callback URL = `https://YOURDOMAIN/auth/callback`.

## 2. Build + publish the image
With a registry (recommended):
```bash
docker build -t ghcr.io/youruser/colophon:latest .
docker push ghcr.io/youruser/colophon:latest
```
Without a registry:
```bash
docker build -t colophon:latest .
docker save colophon:latest | ssh root@HOST 'docker load'
```

## 3. Configure on the host
```bash
scp -r deploy root@HOST:/opt/colophon
cd /opt/colophon
cp .env.example .env            # set DOMAIN + COLOPHON_IMAGE
cp app.env.example app.env      # set secrets (chmod 600 app.env)
```
Fill `app.env`: `GITHUB_CLIENT_ID/SECRET`, `JWT_SECRET` (`openssl rand -base64 48`),
`ADMIN_GITHUB_IDS/LOGINS`, and `REDIRECT_URI` / `PUBLIC_BASE_URL` / `MCP_ALLOWED_HOSTS`
on your domain.

## 4. Run
```bash
docker compose pull        # if using a registry
docker compose up -d
docker compose logs -f colophon
```
Visit `https://YOURDOMAIN`. Caddy fetches a cert automatically. Sign in via GitHub;
MCP is at `https://YOURDOMAIN/mcp`.

## 5. Updating
Rebuild + push a new image, then on the host: `docker compose pull && docker compose
up -d`. `stop_grace_period` lets the server checkpoint SQLite on SIGTERM. The volume
(db + uploads) persists.

## 6. Backups
The API hands you a full snapshot (content + media). Cron a pull and copy it off-box:
```bash
0 4 * * *  curl -fsSL -H "Authorization: Bearer $TOKEN" \
  https://YOURDOMAIN/api/v1/admin/backup -o /opt/backups/colophon-$(date +\%F).tar.gz
```
Restore: `POST https://YOURDOMAIN/api/v1/admin/restore` (multipart `file`, destructive).
