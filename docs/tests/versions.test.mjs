import { expect, test } from 'bun:test';
import { chapterTarget, compareReleases, pageKey, versionBase } from '../.vitepress/lib/versions.mjs';

const legacyIndex = {
  version: '0.57.0',
  pages: {
    '': [],
    zh: [],
    learn: [],
    'learn/window.html': ['run-it'],
    'zh/learn/window.html': ['run-it'],
    'learn/styles.html': ['classes'],
  },
};

const symmetricIndex = {
  version: '0.62.0',
  pages: {
    '': [],
    en: [],
    zh: [],
    playground: [],
    'en/learn': [],
    'zh/learn': [],
    'en/learn/window.html': ['run-it'],
    'zh/learn/window.html': ['run-it'],
    'en/learn/styles.html': ['classes'],
  },
};

test('published releases sort numerically', () => {
  expect(['0.57.9', '0.57.10', '1.0.0'].sort(compareReleases)).toEqual(['0.57.9', '0.57.10', '1.0.0']);
  expect(() => versionBase('0.57-preview')).toThrow();
  expect(pageKey('/zh/index.html')).toBe('zh');
  expect(pageKey('/en/index.html')).toBe('en');
});

test('matching pages and anchors remain selected for both legacy and symmetric snapshots', () => {
  expect(chapterTarget(legacyIndex, 'learn/window.html', 'en', '#run-it')).toBe('/docs/0.57.0/learn/window.html#run-it');
  expect(chapterTarget(legacyIndex, 'en/learn/window.html', 'en', '#run-it')).toBe('/docs/0.57.0/learn/window.html#run-it');
  expect(chapterTarget(legacyIndex, 'learn/window.html', 'zh', '#run-it')).toBe('/docs/0.57.0/zh/learn/window.html#run-it');

  expect(chapterTarget(symmetricIndex, 'learn/window.html', 'en', '#run-it')).toBe('/docs/0.62.0/en/learn/window.html#run-it');
  expect(chapterTarget(symmetricIndex, 'en/learn/window.html', 'en', '#run-it')).toBe('/docs/0.62.0/en/learn/window.html#run-it');
  expect(chapterTarget(symmetricIndex, 'en/learn/window.html', 'zh', '#run-it')).toBe('/docs/0.62.0/zh/learn/window.html#run-it');
  expect(chapterTarget(symmetricIndex, 'zh/learn/window.html', 'en', '#run-it')).toBe('/docs/0.62.0/en/learn/window.html#run-it');
  expect(chapterTarget(symmetricIndex, 'playground/', 'zh')).toBe('/docs/0.62.0/playground/');
  expect(chapterTarget(symmetricIndex, 'playground/', 'en')).toBe('/docs/0.62.0/playground/');
});

test('language changes retain page options and replace obsolete fallback notices', () => {
  const search = '?tab=examples&lang=en&reading=page';
  expect(chapterTarget(symmetricIndex, 'en/learn/window.html', 'zh', '#run-it', search))
    .toBe('/docs/0.62.0/zh/learn/window.html?tab=examples#run-it');
  expect(chapterTarget(symmetricIndex, 'en/learn/window.html', 'zh', '#old-anchor', search))
    .toBe('/docs/0.62.0/zh/learn/window.html?tab=examples&reading=anchor');
  expect(chapterTarget(symmetricIndex, 'en/learn/missing.html', 'zh', '#run-it', search))
    .toBe('/docs/0.62.0/zh/learn/?tab=examples&reading=page');
});

test('version changes keep the Playground preset and encoded project fragment intact', () => {
  const target = chapterTarget(symmetricIndex, 'playground/', 'zh', '#project.a%2Bb%2Fc%3D', '?preset=counter');
  expect(target).toBe('/docs/0.62.0/playground/?preset=counter#project.a%2Bb%2Fc%3D');
});

test('tutorial links keep the task list section across heading and locale changes', () => {
  const snapshot = {
    version: 'dev',
    pages: {
      en: [],
      'en/learn/window.html': ['app'],
      'zh/learn/window.html': ['app', 'task-list'],
      'zh/learn/recipes.html': ['app'],
    },
  };
  expect(chapterTarget(snapshot, 'en/learn/window.html', 'zh', '#app'))
    .toBe('/docs/dev/zh/learn/window.html#task-list');
  expect(chapterTarget(snapshot, 'zh/learn/window.html', 'en', '#task-list'))
    .toBe('/docs/dev/en/learn/window.html#app');
  expect(chapterTarget(snapshot, 'en/learn/recipes.html', 'zh', '#task-list'))
    .toBe('/docs/dev/zh/learn/recipes.html?reading=anchor');
});

test('version and language fallbacks stay within the requested version', () => {
  expect(chapterTarget(legacyIndex, 'zh/learn/styles.html', 'zh', '#classes')).toBe('/docs/0.57.0/learn/styles.html?reading=language#classes');
  expect(chapterTarget(legacyIndex, 'learn/styles', 'zh', '#classes')).toBe('/docs/0.57.0/learn/styles.html?reading=language#classes');
  expect(chapterTarget(legacyIndex, 'learn/window.html', 'en', '#old-anchor')).toBe('/docs/0.57.0/learn/window.html?reading=anchor');
  expect(chapterTarget(legacyIndex, 'learn/missing.html', 'en')).toBe('/docs/0.57.0/learn/?reading=page');
  expect(chapterTarget(legacyIndex, 'zh/', 'en')).toBe('/docs/0.57.0/');

  expect(chapterTarget(symmetricIndex, 'zh/learn/styles.html', 'zh', '#classes')).toBe('/docs/0.62.0/en/learn/styles.html?reading=language#classes');
  expect(chapterTarget(symmetricIndex, 'en/learn/window.html', 'en', '#old-anchor')).toBe('/docs/0.62.0/en/learn/window.html?reading=anchor');
  expect(chapterTarget(symmetricIndex, 'en/learn/missing.html', 'en')).toBe('/docs/0.62.0/en/learn/?reading=page');
  expect(chapterTarget(symmetricIndex, 'zh/', 'en')).toBe('/docs/0.62.0/en/');
  expect(chapterTarget(symmetricIndex, 'en/', 'zh')).toBe('/docs/0.62.0/zh/');
});

test('every top-level reference guide has symmetric docs/en and docs/zh counterparts with matching code blocks', async () => {
  const { readdirSync, readFileSync } = await import('node:fs');
  const { resolve } = await import('node:path');
  const docsRoot = resolve(import.meta.dir, '..');
  const listGuides = (dir) =>
    readdirSync(dir)
      .filter((name) => name.endsWith('.md') && name !== 'index.md')
      .map((name) => name.slice(0, -3))
      .sort();

  const enGuides = listGuides(resolve(docsRoot, 'en'));
  const zhGuides = listGuides(resolve(docsRoot, 'zh'));
  expect(zhGuides).toEqual(enGuides);

  const enLearn = listGuides(resolve(docsRoot, 'en', 'learn'));
  const zhLearn = listGuides(resolve(docsRoot, 'zh', 'learn'));
  expect(zhLearn).toEqual(enLearn);

  const listRecursive = (dir, prefix = '') => {
    const out = [];
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
      if (entry.isDirectory()) out.push(...listRecursive(resolve(dir, entry.name), rel));
      else if (entry.name.endsWith('.md')) out.push(rel);
    }
    return out.sort();
  };
  const enTuning = listRecursive(resolve(docsRoot, 'en', 'tuning'));
  const zhTuning = listRecursive(resolve(docsRoot, 'zh', 'tuning'));
  expect(zhTuning).toEqual(enTuning);

  const countFences = (file) => (readFileSync(file, 'utf8').match(/^```/gm) ?? []).length;
  for (const guide of enGuides) {
    const enFences = countFences(resolve(docsRoot, 'en', `${guide}.md`));
    const zhFences = countFences(resolve(docsRoot, 'zh', `${guide}.md`));
    expect(enFences % 2).toBe(0);
    expect(zhFences % 2).toBe(0);
    expect({ guide, blocks: zhFences / 2 }).toEqual({ guide, blocks: enFences / 2 });
  }
  for (const rel of enTuning) {
    const enFences = countFences(resolve(docsRoot, 'en', 'tuning', rel));
    const zhFences = countFences(resolve(docsRoot, 'zh', 'tuning', rel));
    expect(enFences % 2).toBe(0);
    expect(zhFences % 2).toBe(0);
    expect({ tuning: rel, blocks: zhFences / 2 }).toEqual({ tuning: rel, blocks: enFences / 2 });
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
  const guides = readdirSync(resolve(docsRoot, 'en'))
    .filter((name) => name.endsWith('.md') && name !== 'index.md')
    .map((name) => name.slice(0, -3))
    .sort();
  expect(Object.hasOwn(built.pages, 'en')).toBe(true);
  expect(Object.hasOwn(built.pages, 'zh')).toBe(true);
  for (const key of Object.keys(built.pages)) {
    expect(key.startsWith('examples/')).toBe(false);
    expect(key.startsWith('public/')).toBe(false);
  }
  for (const guide of guides) {
    const enIds = built.pages[`en/${guide}.html`];
    const zhIds = built.pages[`zh/${guide}.html`];
    expect(Array.isArray(enIds)).toBe(true);
    expect(Array.isArray(zhIds)).toBe(true);
    expect(llmsTxt).toContain(`/en/${guide}.html`);
    expect(llmsTxt).toContain(`/zh/${guide}.html`);
    for (const id of enIds) {
      expect(zhIds).toContain(id);
      expect(chapterTarget(built, `en/${guide}.html`, 'zh', `#${id}`)).toBe(`/docs/${built.version}/zh/${guide}.html#${id}`);
      expect(chapterTarget(built, `zh/${guide}.html`, 'en', `#${id}`)).toBe(`/docs/${built.version}/en/${guide}.html#${id}`);
    }
  }
  const tuningKeys = Object.keys(built.pages)
    .filter((key) => key === 'en/tuning' || key.startsWith('en/tuning/'))
    .sort();
  expect(tuningKeys.length).toBeGreaterThanOrEqual(8);
  for (const enKey of tuningKeys) {
    const zhKey = `zh/${enKey.slice(3)}`;
    const enIds = built.pages[enKey];
    const zhIds = built.pages[zhKey];
    expect(Array.isArray(enIds)).toBe(true);
    expect(Array.isArray(zhIds)).toBe(true);
    expect(zhIds).toEqual(enIds);
  }
});
