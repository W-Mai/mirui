import { expect, test } from 'bun:test';
import { observeAppearance, paintTheme, preferredLanguage } from '../.vitepress/lib/preferences.mjs';

function browser() {
  const media = Object.assign(new EventTarget(), { matches: false });
  const values = new Map();
  const classes = new Set();
  const root = {
    classList: {
      toggle(name, enabled) {
        if (enabled) classes.add(name);
        else classes.delete(name);
      },
    },
    dataset: {},
  };
  const win = Object.assign(new EventTarget(), {
    localStorage: {
      getItem: (key) => values.get(key) ?? null,
      setItem: (key, value) => values.set(key, value),
    },
    matchMedia: () => media,
    navigator: { language: 'zh-CN' },
    document: { documentElement: root },
  });
  const system = (dark) => {
    media.matches = dark;
    media.dispatchEvent(new Event('change'));
  };
  return { win, values, root, classes, system };
}

test('locale redirects and the shared Playground URL respect valid language choices', () => {
  const { win, values } = browser();
  expect(preferredLanguage(win)).toBe('zh');
  values.set('mirui-language', 'en');
  expect(preferredLanguage(win)).toBe('en');
  win.navigator.language = 'en-US';
  values.set('mirui-language', 'zh');
  expect(preferredLanguage(win)).toBe('zh');
  values.set('mirui-language', 'invalid');
  expect(preferredLanguage(win)).toBe('en');
});

test('first paint, automatic appearance and manual selection use the same theme', () => {
  const { win, values, root, classes, system } = browser();
  values.set('vitepress-theme-appearance', 'dark');
  expect(paintTheme(win)).toBe(false);
  const changes = [];
  const appearance = observeAppearance(win, (dark) => changes.push(dark));
  system(true);
  expect(changes.at(-1)).toBe(true);
  expect(root.dataset.theme).toBe('dark');
  expect(classes.has('dark')).toBe(true);
  appearance.select(false);
  system(false);
  system(true);
  expect(changes.at(-1)).toBe(false);
  expect(classes.has('dark')).toBe(false);
  expect(root.dataset.theme).toBe('light');
  expect(values.get('mirui-theme')).toBe('light');
  expect(values.get('vitepress-theme-appearance')).toBe('light');
  appearance.select(true);
  system(false);
  expect(changes.at(-1)).toBe(true);
  expect(paintTheme(win)).toBe(true);
  appearance.dispose();
});

test('other tabs and page cache restores refresh the saved appearance until disposed', () => {
  const { win, values, root, system } = browser();
  const appearance = observeAppearance(win, () => {});
  appearance.select(false);
  values.set('mirui-theme', 'dark');
  win.dispatchEvent(Object.assign(new Event('storage'), { key: 'mirui-language' }));
  expect(root.dataset.theme).toBe('light');
  win.dispatchEvent(Object.assign(new Event('storage'), { key: 'mirui-theme' }));
  expect(root.dataset.theme).toBe('dark');
  values.clear();
  win.dispatchEvent(Object.assign(new Event('storage'), { key: null }));
  expect(root.dataset.theme).toBe('light');
  values.set('mirui-theme', 'dark');
  win.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true }));
  expect(root.dataset.theme).toBe('dark');
  appearance.dispose();
  values.clear();
  system(false);
  win.dispatchEvent(Object.assign(new Event('storage'), { key: null }));
  expect(root.dataset.theme).toBe('dark');
});

test('blocked storage still allows a system default and a manual theme', () => {
  const { win, root, system } = browser();
  Object.defineProperty(win, 'localStorage', {
    get() {
      throw new Error('blocked');
    },
  });
  expect(preferredLanguage(win)).toBe('zh');
  system(true);
  expect(paintTheme(win)).toBe(true);
  const appearance = observeAppearance(win, () => {});
  appearance.select(false);
  system(false);
  system(true);
  win.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true }));
  expect(root.dataset.theme).toBe('light');
  appearance.dispose();
});
