import { test, expect, Page } from '@playwright/test';
import path from 'node:path';

// Screenshots are written straight into the docs site's image folder.
const SHOTS = path.resolve(__dirname, '../../docs/src/images');
const DEV_TOKEN = 'dev';

// Playwright's `page.screenshot` (and screenshot-on-failure) waits for fonts to
// load before capturing — and with this app's preload + @font-face setup that
// internal wait hangs indefinitely in headless, even when document.fonts.status
// is already "loaded". Aborting the woff2 requests removes anything pending, so
// captures are instant and deterministic. Text renders in fallback fonts in the
// screenshots; the layout, colors, and behaviour are identical.
test.beforeEach(async ({ page }) => {
  await page.route('**/*.woff2', (route) => route.abort());
});

// Seed the dev bearer token into sessionStorage before the SPA boots. The app
// verifies it against /me, which grants admin to any `content:write` token — the
// dev token (DEV_API_TOKEN=dev, APP_ENV=development) qualifies.
async function loginAsAdmin(page: Page) {
  await page.addInitScript((t) => {
    sessionStorage.setItem('colophon_jwt', t as string);
  }, DEV_TOKEN);
}

// Wait for the WASM app to mount — the nav always renders once it has booted.
async function boot(page: Page) {
  await page.waitForSelector('nav', { state: 'visible', timeout: 45_000 });
  await page.waitForTimeout(600); // content + fonts settle
}

async function shot(page: Page, name: string) {
  await page.screenshot({ path: path.join(SHOTS, `${name}.png`) });
}

test('public home', async ({ page }) => {
  await page.goto('/');
  await boot(page);
  await expect(page.getByRole('heading', { level: 1 })).toContainText(/colophon/i);
  await shot(page, 'home');
});

test('public blog post', async ({ page }) => {
  await page.goto('/blog/hello-world');
  await boot(page);
  await expect(page.locator('.prose').first()).toBeVisible();
  await shot(page, 'blog-post');
});

test('a page has its own address, title and link preview', async ({ page, request }) => {
  // What a link preview reads: the document as served, without running anything.
  const html = await (await request.get('/blog/hello-world')).text();
  expect(html).toContain('<meta property="og:title" content="Hello');
  expect(html).toContain('/blog/hello-world">');

  await page.goto('/blog/hello-world');
  await boot(page);
  await expect(page.locator('.prose').first()).toBeVisible();
  await expect(page).toHaveTitle(/^Hello.* \| colophon$/);

  // Links swap the page without loading the document again, and Back returns.
  await page.evaluate(() => { (window as any).sameDocument = true; });
  await page.getByRole('link', { name: 'Projects', exact: true }).first().click();
  await expect(page).toHaveURL('/projects');
  await expect(page).toHaveTitle('Projects | colophon');
  await page.goBack();
  await expect(page.locator('.prose').first()).toBeVisible();
  expect(await page.evaluate(() => (window as any).sameDocument)).toBe(true);
});

test('an old hash address still works', async ({ page }) => {
  await page.goto('/#/blog/hello-world');
  await boot(page);
  await expect(page).toHaveURL('/blog/hello-world');
  await expect(page.locator('.prose').first()).toBeVisible();
});

test('admin login screen', async ({ page }) => {
  await page.goto('/#/admin');
  await boot(page);
  await expect(page.getByRole('link', { name: 'Sign in' })).toBeVisible();
  await shot(page, 'admin-login');
});

test('admin post list (authed)', async ({ page }) => {
  await loginAsAdmin(page);
  await page.goto('/#/admin');
  await boot(page);
  await expect(page.getByRole('link', { name: 'New post' })).toBeVisible();
  await shot(page, 'admin-posts');
});

test('post editor (authed)', async ({ page }) => {
  await loginAsAdmin(page);
  await page.goto('/#/admin/new');
  await boot(page);
  await page.locator('input').first().fill('My first colophon post');
  await page.locator('textarea').first().fill(
    '# Hello from colophon\n\nThis post was written by **Playwright** and rendered server-side.\n\n```rust\nfn main() { println!("hi"); }\n```',
  );
  await page.waitForTimeout(800); // let the live preview render
  await shot(page, 'admin-editor');
});

test('create → publish → view a post', async ({ page }) => {
  await loginAsAdmin(page);
  await page.goto('/#/admin/new');
  await boot(page);
  await page.locator('input').first().fill('Published by e2e');
  await page.locator('textarea').first().fill('It works **end to end**.');
  await page.getByLabel('Published').check();
  await page.getByRole('button', { name: 'Save' }).click();
  await page.waitForTimeout(1500); // let the save round-trip

  // public read (published-only) now serves it
  await page.goto('/blog/published-by-e2e');
  await boot(page);
  await expect(page.locator('.prose').first()).toContainText('It works');
});

test('site copy editor (authed)', async ({ page }) => {
  await loginAsAdmin(page);
  await page.goto('/#/admin/site');
  await boot(page);
  await shot(page, 'admin-site');
});

// End-to-end access control in the browser: a `aud:premium`-restricted post is
// hidden from the anonymous public blog, while a public one shows.
test('public blog hides ACL-restricted posts', async ({ page }) => {
  const create = async (title: string, acl?: object) => {
    const resp = await page.request.post('/api/v1/admin/posts', {
      headers: { authorization: `Bearer ${DEV_TOKEN}` },
      data: { title, body_markdown: 'x', tags: [], publish: true, ...(acl ? { acl } : {}) },
    });
    expect(resp.status()).toBe(201);
  };
  await create('Public e2e article');
  await create('Members only e2e article', { read: ['aud:premium'], write: ['role:editor'] });

  await page.goto('/blog');
  await boot(page);
  await expect(page.getByText('Public e2e article')).toBeVisible();
  await expect(page.getByText('Members only e2e article')).toHaveCount(0);
});
