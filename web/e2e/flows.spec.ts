import { expect, test } from '@playwright/test';

// S7 flows list and the templates gallery, in fixture mode.

test('lists flows with filters and search', async ({ page }) => {
  await page.goto('/flows');
  const card = page.getByRole('article').filter({ hasText: 'Weekly product promos' });
  await expect(card).toContainText('Live');
  await expect(card.getByRole('img', { name: /runs in the last 14 days/ })).toBeVisible();

  const filters = page.getByRole('group', { name: 'Filter flows' });
  await filters.getByRole('button', { name: /Off/ }).click();
  await expect(card).toBeHidden();
  await page.getByLabel('Search flows').fill('shopify');
  await expect(page.getByText('No flows match.')).toBeVisible();
  await page.getByLabel('Search flows').fill('');
  await filters.getByRole('button', { name: /All/ }).click();
  await page.getByLabel('Search flows').fill('shopify');
  await expect(card).toBeVisible();

  await card.getByRole('link', { name: 'Weekly product promos' }).click();
  await expect(page).toHaveURL(/\/flows\/flw_promos$/);
});

test('an Off flow offers a test run that starts in the editor', async ({ page }) => {
  await page.goto('/flows');
  await expect(page.getByText('New flows start off')).toBeVisible();
  const off = page.getByRole('article').filter({ hasText: 'Larkspur Support' });
  await expect(page.getByRole('article').filter({ hasText: 'Weekly product promos' }).getByRole('link', { name: /Test run/ })).toHaveCount(0);
  await off.getByRole('link', { name: 'Test run Larkspur Support' }).click();
  await expect(page).toHaveURL(/\/flows\/flw_larkspur$/);
  await expect(page.getByText(/^Test run/).first()).toBeVisible({ timeout: 30_000 });
});

test('Q43 a recorded example opens read-only with a replay label', async ({ page }) => {
  await page.goto('/flows');
  const promos = page.getByRole('article').filter({ hasText: 'Weekly product promos' });
  await promos.getByRole('link', { name: 'View replay' }).click();
  await expect(page.getByRole('heading', { name: 'Replay', exact: true })).toBeVisible();
  await expect(page.getByRole('note')).toContainText('Recorded run');
  await expect(page.getByRole('button', { name: 'Cancel run' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Approve' })).toHaveCount(0);
});

test('uses a template and opens it in the editor', async ({ page }) => {
  await page.goto('/templates');
  await expect(page.getByRole('article')).toHaveCount(11);
  const promos = page.getByRole('article').filter({ has: page.getByRole('heading', { name: 'Weekly product promos' }) });
  await promos.getByRole('button', { name: 'Use template' }).click();
  await expect(page).toHaveURL(/\/flows\/flw_promos$/);
});

test('Q43 mobile template search combines app and kind filters and recovers from no results', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto('/templates');
  const search = page.getByRole('searchbox', { name: 'Search templates' });
  const filters = page.getByRole('group', { name: 'Filter templates' });
  await filters.getByRole('button', { name: 'Automations' }).click();
  await search.fill('INSTAGRAM');
  await expect(page.getByRole('article', { name: 'Weekly product promos' })).toBeVisible();
  await search.fill('social launch');
  await expect(page.getByRole('article', { name: 'Social launch posts' })).toBeVisible();
  await filters.getByRole('button', { name: 'AI apps' }).click();
  await expect(page.getByRole('heading', { name: 'No templates match' })).toBeVisible();
  await page.getByRole('button', { name: 'Reset filters' }).click();
  await expect(search).toBeFocused();
  await expect(search).toHaveValue('');
  await expect(filters.getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('article')).toHaveCount(11);
  await page.getByRole('article', { name: 'Social launch posts' }).getByRole('button', { name: 'Use template' }).click();
  await expect(page).toHaveURL(/\/flows\/flw_social_launch$/);
  await expect(page.getByText('Review the post', { exact: true }).first()).toBeVisible();
});
