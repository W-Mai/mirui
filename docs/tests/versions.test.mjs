import { expect, test } from 'bun:test';
import { chapterTarget, compareReleases, pageKey, versionBase } from '../.vitepress/lib/versions.mjs';

const version = '0.57.0';
const index = {
  version,
  pages: {
    '': [],
    zh: [],
    learn: [],
    'learn/window.html': ['run-it'],
    'zh/learn/window.html': ['run-it'],
    'learn/styles.html': ['classes'],
  },
};

test('published releases sort numerically', () => {
  expect(['0.57.9', '0.57.10', '1.0.0'].sort(compareReleases)).toEqual(['0.57.9', '0.57.10', '1.0.0']);
  expect(() => versionBase('0.57-preview')).toThrow();
  expect(pageKey('/zh/index.html')).toBe('zh');
});

test('matching pages and anchors remain selected', () => {
  expect(chapterTarget(index, 'learn/window.html', 'en', '#run-it')).toBe('/docs/0.57.0/learn/window.html#run-it');
  expect(chapterTarget(index, 'learn/window.html', 'zh', '#run-it')).toBe('/docs/0.57.0/zh/learn/window.html#run-it');
});

test('version and language fallbacks stay within the requested version', () => {
  expect(chapterTarget(index, 'zh/learn/styles.html', 'zh', '#classes')).toBe('/docs/0.57.0/learn/styles.html?reading=language#classes');
  expect(chapterTarget(index, 'learn/styles', 'zh', '#classes')).toBe('/docs/0.57.0/learn/styles.html?reading=language#classes');
  expect(chapterTarget(index, 'learn/window.html', 'en', '#old-anchor')).toBe('/docs/0.57.0/learn/window.html?reading=anchor');
  expect(chapterTarget(index, 'learn/missing.html', 'en')).toBe('/docs/0.57.0/learn/?reading=page');
  expect(chapterTarget(index, 'zh/', 'en')).toBe('/docs/0.57.0/');
});

test('every top-level reference guide has a Chinese counterpart with matching code blocks', async () => {
  const { readdirSync, readFileSync } = await import('node:fs');
  const { resolve } = await import('node:path');
  const docsRoot = resolve(import.meta.dir, '..');
  const listGuides = (dir) =>
    readdirSync(dir)
      .filter((name) => name.endsWith('.md') && name !== 'index.md')
      .map((name) => name.slice(0, -3))
      .sort();

  const enGuides = listGuides(docsRoot);
  const zhGuides = listGuides(resolve(docsRoot, 'zh'));
  expect(zhGuides).toEqual(enGuides);

  const countFences = (file) => (readFileSync(file, 'utf8').match(/^```/gm) ?? []).length;
  for (const guide of enGuides) {
    const enFences = countFences(resolve(docsRoot, `${guide}.md`));
    const zhFences = countFences(resolve(docsRoot, 'zh', `${guide}.md`));
    expect(enFences % 2).toBe(0);
    expect(zhFences % 2).toBe(0);
    expect({ guide, blocks: zhFences / 2 }).toEqual({ guide, blocks: enFences / 2 });
  }
});

test('all reference guides have 1:1 EN/ZH anchor parity and llms.txt entries when built', async () => {
  const { existsSync, readdirSync, readFileSync } = await import('node:fs');
  const { resolve } = await import('node:path');
  const docsRoot = resolve(import.meta.dir, '..');
  const distDir = resolve(docsRoot, '.vitepress/dist');
  const distIndex = resolve(distDir, 'page-index.json');
  if (!existsSync(distIndex)) return;
  const built = JSON.parse(readFileSync(distIndex, 'utf8'));
  const llmsTxt = readFileSync(resolve(distDir, 'llms.txt'), 'utf8');
  const guides = readdirSync(docsRoot)
    .filter((name) => name.endsWith('.md') && name !== 'index.md')
    .map((name) => name.slice(0, -3))
    .sort();
  for (const guide of guides) {
    const enIds = built.pages[`${guide}.html`];
    const zhIds = built.pages[`zh/${guide}.html`];
    expect(Array.isArray(enIds)).toBe(true);
    expect(Array.isArray(zhIds)).toBe(true);
    expect(llmsTxt).toContain(`/${guide}.html`);
    expect(llmsTxt).toContain(`/zh/${guide}.html`);
    for (const id of enIds) {
      expect(zhIds).toContain(id);
      expect(chapterTarget(built, `${guide}.html`, 'zh', `#${id}`)).toBe(`/docs/${built.version}/zh/${guide}.html#${id}`);
      expect(chapterTarget(built, `zh/${guide}.html`, 'en', `#${id}`)).toBe(`/docs/${built.version}/${guide}.html#${id}`);
    }
  }
});
