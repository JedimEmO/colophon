#!/usr/bin/env bash
# Run colophon-server seeded, with a dev bearer token, serving the prebuilt SPA.
# Used by Playwright's `webServer`. Build the example dist + the server binary
# BEFORE invoking Playwright (see e2e/README) so this starts fast and doesn't race
# the tests.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
exec env \
  DATABASE_URL=sqlite::memory: \
  SEED_DEMO=true \
  DEV_API_TOKEN=dev \
  APP_ENV=development \
  FRONTEND_DIST=web/example/dist \
  BIND_HOST=127.0.0.1 \
  BIND_PORT=3010 \
  cargo run -p colophon-server
