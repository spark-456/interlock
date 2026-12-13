import { expect, test, type Page } from '@playwright/test';

// Keep these edge cases independent of the recorded hero run. Vite imports fixtures as modules.
async function fixture(page: Page, path: string, data: unknown) {
  await page.route(`**/fixtures/${path}.json*`, (route) => route.fulfill({
    contentType: 'text/javascript', body: `export default ${JSON.stringify(data)}`
  }));
}

test.beforeEach(async ({ page }) => {
  await page.route('**/api/files/file_clip*', (route) => route.fulfill({ path: 'static/media/prd_tote.mp4' }));
});

test('Q42 editor and mobile run history show the actual post and copy only its text', async ({ page }) => {
  const caption = 'New today!\n#linen';
  const media = { id: 'file_clip', name: 'tote.mp4', mime: 'video/mp4', bytes: 12, previewUrl: 'https://invalid.example/tracker' };
  const preview = { text: caption, media, options: { coverAtSec: 0 } };
  const dryRun = { status: 'dryRun', platform: 'instagram', preview };
  const items = [
    { json: { text: 'Earlier script', dryRun }, files: { video: { ...media, previewUrl: null } } },
    { json: { text: 'Earlier script', dryRun: { ...dryRun, preview: { ...preview, text: 'Second post' } } }, files: {} }
  ];
  const step = { runId: 'run_fa', nodeId: 'n_instagram', ts: '2026-10-26T09:00:00Z' };
  await fixture(page, 'streams/runs/run_fa', [
    { ...step, seq: 1, type: 'node.items', data: { port: 'out', items, total: 4 } },
    { ...step, seq: 2, type: 'node.succeeded', data: { count: 4, ms: 1, costUsd: 0 } }
  ]);
  await page.addInitScript(() => Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: async (text: string) => { document.body.dataset.copied = text; } }
  }));
  await page.goto('/flows/flw_promos?run=run_fa');
  await page.getByRole('button', { name: 'List view' }).click();
  await page.getByRole('button', { name: /^Instagram Reels/ }).click();
  await page.getByRole('tab', { name: 'Output' }).click();
  const post = page.getByRole('article', { name: 'Instagram preview 1' });
  await expect(post).toContainText('Preview only');
  await expect(post).toContainText('Cover at 0s');
  await expect(post).not.toContainText('Earlier script');
  await expect(post.locator('video')).toHaveAttribute('src', '/api/files/file_clip');
  await post.getByRole('button', { name: 'Copy post' }).click();
  await expect(page.locator('body')).toHaveAttribute('data-copied', caption);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/flows/flw_promos/runs/run_fa');
  await expect(post).toBeVisible();
  await expect(page.getByText('4 items, first 2 shown')).toBeVisible();
  await expect(page.getByRole('article', { name: 'Instagram preview 2' })).toContainText('Second post');
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test('Q47 mobile editor exposes test, save and publish actions without horizontal scroll', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/flows/flw_promos?speed=60');
  await expect(page.getByRole('button', { name: 'Test run' })).toBeEnabled();
  const menu = page.getByRole('button', { name: 'Flow actions' });
  await menu.click();
  await expect(menu).toHaveAttribute('aria-expanded', 'true');
  await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Activate', exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.keyboard.press('Escape');
  await expect(menu).toHaveAttribute('aria-expanded', 'false');
  await page.getByRole('button', { name: 'Test run' }).click();
  await expect(page.getByText('Test run passed', { exact: true }).last()).toBeVisible({ timeout: 30_000 });
});

test('Q42 run keeps sibling approvals separate and excludes requests from other runs', async ({ page }) => {
  const clip = { id: 'file_clip', mime: 'video/mp4', previewUrl: 'https://invalid.example/tracker' };
  const files = { clip_9x16: clip, clip_1x1: { ...clip, id: 'file_clip_square' } };
  const approvals = ['apr_fa', 'apr_second', 'apr_foreign'].map((id, i) => ({
    id, nodeId: 'n_approve', flowId: 'flw_promos', runId: i === 2 ? 'other' : 'run_fa',
    title: `Product ${i}`, payload: { text: 'Script', post: `Post ${i}`, files }, status: 'pending'
  }));
  await fixture(page, 'api/approvals', approvals);
  await fixture(page, 'streams/runs/run_fa', approvals.map(({ id }, i) => ({
    seq: i + 1, ts: '2026-10-26T09:00:00Z', runId: 'run_fa', nodeId: 'n_approve',
    type: 'node.waiting', data: { approvalId: id }
  })));
  await page.goto('/flows/flw_promos');
  await page.getByRole('button', { name: 'Test run' }).click();
  await expect(page.getByRole('link', { name: 'Review approvals' })).toBeVisible();
  await page.getByTestId('node-n_script').click();
  await expect(page.getByRole('button', { name: 'Run this step' })).toBeDisabled();
  await page.getByRole('link', { name: 'Review approvals' }).click();
  await expect(page).toHaveURL(/\/flows\/flw_promos\/runs\/run_fa$/);
  const first = page.getByRole('article', { name: 'Product 0' });
  const other = page.getByRole('article', { name: 'Product 1' }).getByRole('textbox').first();
  await expect(other).toHaveValue('Post 1');
  await expect(first.locator('video')).toHaveAttribute('src', '/api/files/file_clip');
  await first.getByRole('button', { name: '1:1' }).click();
  await expect(first.locator('video')).toHaveAttribute('src', '/api/files/file_clip_square');
  await first.getByRole('textbox').first().fill('   ');
  await expect(first.getByRole('button', { name: 'Approve' })).toBeDisabled();
  await other.fill('Still editing');
  await first.getByRole('button', { name: 'Reject' }).click();
  await expect(first).toContainText('Rejected by you');
  await expect(other).toHaveValue('Still editing');
  await expect(page.getByRole('article', { name: 'Product 2' })).toHaveCount(0);
});

test('Q42 recent decisions show exactly the post that was approved', async ({ page }) => {
  await fixture(page, 'api/approvals', [{
    id: 'apr_fa', flowId: 'flw_promos', runId: 'run_fa', status: 'pending',
    title: 'Tote', message: 'First draft', payload: { post: 'First draft', text: 'Script' }
  }]);
  await page.goto('/approvals');
  const card = page.getByRole('article', { name: 'Tote' });
  await card.getByRole('textbox').first().fill('Edited tote announcement');
  await card.getByRole('button', { name: 'Approve' }).click();
  const recent = page.getByRole('region', { name: 'Recent decisions' });
  await expect(recent).toContainText('Edited tote announcement');
  await expect(recent).not.toContainText('First draft');
});

test('Q47 mobile shows the review before the steps and allows cancellation', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const event = { ts: '2026-10-26T09:00:00Z', runId: 'run_fa' };
  await fixture(page, 'api/approvals', [{
    id: 'apr_fa', flowId: 'flw_promos', runId: 'run_fa', nodeId: 'n_approve',
    title: 'Review this post', payload: { post: 'Launch day' }, status: 'pending'
  }]);
  await fixture(page, 'streams/runs/run_fa', [
    { ...event, seq: 1, nodeId: null, type: 'run.started', data: { trigger: 'test', flowId: 'flw_promos' } },
    { ...event, seq: 2, nodeId: 'n_approve', type: 'node.waiting', data: { approvalId: 'apr_fa' } }
  ]);
  await page.goto('/flows/flw_promos/runs/run_fa');
  await expect(page.getByRole('heading', { name: 'Review this post' })).toBeInViewport();
  await expect(page.getByRole('button', { name: 'Cancel run' })).toBeEnabled();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
