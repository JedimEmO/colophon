import { defineConfig } from '@playwright/test';

const PORT = 3010;

export default defineConfig({
  testDir: './tests',
  fullyParallel: false,
  workers: 1,
  reporter: 'list',
  timeout: 60_000,
  expect: { timeout: 20_000 },
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    viewport: { width: 1280, height: 860 },
    colorScheme: 'dark',
    // The app honors prefers-reduced-motion (see index.html) — request it so its
    // infinite hero animation stops. Otherwise Playwright's screenshots and
    // actions hang forever waiting for elements/animations to become "stable".
    reducedMotion: 'reduce',
  },
  // Builds the example frontend (if needed) and runs colophon-server seeded.
  webServer: {
    command: 'bash run-server.sh',
    url: `http://127.0.0.1:${PORT}/api/v1/health`,
    timeout: 360_000,
    reuseExistingServer: !process.env.CI,
    stdout: 'pipe',
    stderr: 'pipe',
  },
});
