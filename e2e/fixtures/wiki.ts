import { expect, type Locator, type Page } from '@playwright/test';
import { p } from './accounts';

/** Fixed IDs from deploy/dev/seed/003-wiki.sql. */
export const DOC = {
  reliability: '40000000-0000-4000-8000-000000000001',
  selfServe: '40000000-0000-4000-8000-000000000002',
  runbooks: '40000000-0000-4000-8000-000000000003',
  plan4: '40000000-0000-4000-8000-000000000004',
  cycle14: '40000000-0000-4000-8000-000000000005',
  cycle15: '40000000-0000-4000-8000-000000000010',
  notes: '40000000-0000-4000-8000-000000000020',
  meeting1: '40000000-0000-4000-8000-000000000021',
  brandGuide: '40000000-0000-4000-8000-000000000030',
  c14brief: '40000000-0000-4000-8000-000000000141',
  c14scope: '40000000-0000-4000-8000-000000000142',
};

export async function openWiki(page: Page, key = 'alpha') {
  await page.goto(p(`/${key}/wiki`));
  await expect(page.getByRole('tree', { name: 'Chain' })).toBeVisible();
}

export function tree(page: Page, root: 'Chain' | 'Free area'): Locator {
  return page.getByRole('tree', { name: root, exact: true });
}

/** The draggable row of a doc in a tree. */
export function docRow(t: Locator, title: string): Locator {
  return t.locator(`[data-doc="${title.replace(/"/g, '\\"')}"]`).first();
}

/** Waits for the open doc's title; an editable title is an input inside the h1, which names the heading. */
export async function expectDocTitle(page: Page, title: string, exact = false) {
  await expect(page.getByRole('heading', { level: 1, name: title, exact })).toBeVisible();
}
