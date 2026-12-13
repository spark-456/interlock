// Q48 · Run after the production build. Serve the compiled files directly to
// Chromium so this includes async imports and excludes unused editor chunks.
import { chromium } from '@playwright/test';
import { gzipSync } from 'node:zlib';
import { readFile } from 'node:fs/promises';
import { resolve, sep } from 'node:path';

const root = resolve('build');
const browser = await chromium.launch();
try {
  for (const width of [1440, 375]) {
    const page = await browser.newPage({ viewport: { width, height: 925 }, reducedMotion: 'reduce' });
    const sizes = new Map();
    await page.route('**/*', async (route) => {
      const { origin, pathname } = new URL(route.request().url());
      if (origin !== 'http://interlock.test') return route.abort();
      if (pathname === '/api/me') return route.fulfill({ json: { workspaceId: 'ws_local', user: null } });
      const file = resolve(root, pathname === '/' ? 'index.html' : '.' + pathname);
      if (!file.startsWith(root + sep)) return route.abort();
      if (/\.(js|css)$/.test(file)) sizes.set(file, gzipSync(await readFile(file)).length);
      return route.fulfill({ path: file });
    });
    await page.goto('http://interlock.test/');
    await page.getByTestId('node-n_support').waitFor({ state: 'attached' });
    await page.waitForLoadState('networkidle');
    const total = [...sizes.values()].reduce((a, b) => a + b, 0);
    console.log(width + 'px landing JS + CSS, gzip: ' + total + ' bytes');
    if (!total || total >= 150_000) throw new Error('Landing page must load under 150 KB of gzipped JS and CSS.');
    await page.close();
  }
} finally {
  await browser.close();
}
