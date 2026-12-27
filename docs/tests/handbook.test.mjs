import { expect, test } from 'bun:test';
import { readdir } from 'node:fs/promises';
import { handbook, sidebarEntries } from '../.vitepress/lib/handbook.mjs';
import { wireProjection } from '../.vitepress/theme/manual/turn-geometry.js';

for (const locale of ['en', 'zh']) {
  test(`the ${locale} handbook lists each localized guide once and links its features`, async () => {
    const chapters = handbook(locale === 'zh');
    const pages = chapters.flatMap((chapter) => chapter.pages);
    const links = pages.map((page) => page.href);
    const files = await readdir(new URL(`../${locale}/`, import.meta.url), { recursive: true });
    const expected = files
      .filter((file) => file.endsWith('.md') && file !== 'index.md')
      .map((file) => `/${locale}/` + file.replace(/\/index\.md$/, '/').replace(/\.md$/, '.html'));
    expect(links.sort()).toEqual(expected.sort());
    for (const chapter of chapters) {
      expect(links).toContain(chapter.feature.href);
      expect(chapter.pages.length).toBeGreaterThan(0);
      for (const page of chapter.pages) {
        expect(page.title).toBeTruthy();
        expect(page.short).toBeTruthy();
        expect(page.chapter).toBe(chapter.number);
      }
    }
  });
}

test('the sidebar preserves reading order and gives each directory a unique fragment-safe ID', () => {
  const panels = new Set();
  for (const { pages } of handbook(false)) {
    const paths = [];
    const directories = pages.filter((page) => page.path.endsWith('/'));
    function visit(entries, parents) {
      for (const entry of entries) {
        paths.push(entry.path);
        expect(entry.depth).toBe(parents.length);
        expect(parents).toEqual(
          directories
            .map((page) => page.path)
            .filter((path) => entry.path !== path && entry.path.startsWith(path)),
        );
        if (entry.path.endsWith('/')) {
          expect(entry.panelId).toMatch(/^[a-z][a-z0-9-]+$/);
          expect(panels.has(entry.panelId)).toBe(false);
          panels.add(entry.panelId);
          expect(entry.children.length).toBeGreaterThan(0);
          visit(entry.children, [...parents, entry.path]);
        }
      }
    }
    visit(sidebarEntries(pages), []);
    expect(paths).toEqual(pages.map((page) => page.path));
  }
});

test('each chapter has a printed reverse and an illustration for its article outline', async () => {
  const art = await readdir(new URL('../.vitepress/theme/manual/art/', import.meta.url));
  for (const { number } of handbook(false)) {
    expect(art).toContain(`plate-${number}.svg`);
    expect(art).toContain(`figure-${number}.svg`);
  }
});

for (const [layout, mobile, start, end] of [
  ['spread', false, 'right', 'left'],
  ['stacked', true, 'bottom', 'top'],
]) {
  test(`the ${layout} binding only shows through the moving edge of the sheet`, () => {
    const edge = wireProjection(0, 1, mobile);
    expect([edge.from, edge.to]).toEqual([50, 50]);
    const hole = mobile ? 37.95 / 70 : 23 / 40;
    let previous = 100;
    for (let degrees = 0; degrees < 90; degrees += 5) {
      const angle = (degrees * Math.PI) / 180;
      const cos = Math.cos(angle),
        sin = Math.sin(angle);
      const front = wireProjection(cos, sin, mobile);
      const back = wireProjection(-cos, sin, mobile);
      expect(front.axis).toBe(start);
      expect(back).toEqual({ ...front, axis: end });
      expect(front.from).toBeGreaterThan(50);
      expect(front.from).toBeLessThan(front.to);
      // The fade must cover the punch while the visible arc shrinks to the spine.
      expect(front.to).toBeGreaterThan(50 + 50 * hole * cos);
      expect(front.to).toBeLessThan(previous);
      previous = front.to;
    }
  });
}
