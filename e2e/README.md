# colophon e2e (Playwright)

Black-box end-to-end tests that drive the **example app** (admin login → list →
editor → create / publish → public view) and capture the screenshots used by the
docs site (written into `../docs/src/images/`).

These complement the backend's **34 hermetic `axum-test` tests** (`cargo test
--workspace`), which are the primary trust suite. The Playwright layer is
supplementary smoke + screenshot coverage. The full suite runs green in ~9s.

## Run

```bash
# 1. build the example frontend (release = small, fast-booting wasm) once
(cd ../web/example && trunk build --release)
cargo build -p colophon-server          # so the webServer starts instantly

# 2. install deps + the bundled chromium
cd e2e && npm install
npx playwright install chromium

# 3. run
npx playwright test
```

`playwright.config.ts`'s `webServer` runs `run-server.sh`, which starts
`colophon-server` seeded (`SEED_DEMO=true`), with a dev bearer token
(`DEV_API_TOKEN=dev`), serving the prebuilt SPA on `:3010`. Login is scripted by
seeding `sessionStorage['colophon_jwt'] = 'dev'`.

## Notes

- Uses Playwright's **bundled chromium**, not the system Chrome (`channel`), for a
  clean, isolated browser profile.
- The test fixture **aborts `*.woff2` requests** (`page.route`). Playwright's
  screenshot waits for fonts to load, and with this app's font preload +
  `@font-face` setup that internal wait hangs in headless even once fonts report
  "loaded". Blocking the fonts makes every capture instant and deterministic; the
  screenshots render text in fallback fonts (layout/colors/behaviour unchanged).
- `reducedMotion: 'reduce'` is set so the app's `prefers-reduced-motion` CSS stops
  its hero animation during capture.
