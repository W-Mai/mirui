import { expect, test } from 'bun:test';
import { readdir } from 'node:fs/promises';
import { handbook, manualNavigation, sidebarEntries } from '../.vitepress/lib/handbook.mjs';
import { handheldPose, shell } from '../.vitepress/theme/manual/handheld-geometry.js';
import { orthographic } from '../.vitepress/theme/manual/projection.js';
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
    expect([...links, `/${locale}/guides/`].sort()).toEqual(expected.sort());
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

  test(`the ${locale} header opens pages and selects exactly one section for every article`, () => {
    const zh = locale === 'zh';
    const api = 'https://docs.rs/mirui';
    const nav = manualNavigation(zh, api);
    const root = '/' + locale + '/';
    const pages = [root, root + 'learn/', root + 'guides/', root + 'learn/recipes', '/playground/'];
    expect(nav.map((item) => item.link)).toEqual([...pages, api, 'https://mirui.rs/']);
    const active = (path) =>
      nav.filter((item) => item.activeMatch && new RegExp(item.activeMatch).test(path));
    for (const path of pages) expect(active(path).map((item) => item.link)).toEqual([path]);
    for (const chapter of handbook(zh)) {
      for (const page of chapter.pages) {
        expect(active(root + page.path)).toHaveLength(1);
      }
    }
  });

  test(`the ${locale} guide index searches both languages without changing chapter numbers`, () => {
    const zh = locale === 'zh';
    const results = handbook(zh, '  终端  Backends CROSSterm ');
    expect(results).toHaveLength(1);
    expect(results[0].number).toBe(5);
    expect(results[0].pages.map((page) => page.href)).toEqual([`/${locale}/tui-backend.html`]);
    expect(handbook(zh, 'no-such-topic')).toEqual([]);
    expect(handbook(zh, '  ')).toEqual(handbook(zh));
  });
}

for (const zh of [false, true]) {
  test(`the ${zh ? 'zh' : 'en'} sidebar keeps each directory's page first under its disclosure`, () => {
    const panels = new Set();
    for (const { pages } of handbook(zh)) {
      const links = [];
      const directories = pages.filter((page) => page.path.endsWith('/'));
      function visit(entries, parents) {
        for (const entry of entries) {
          expect(entry.depth).toBe(parents.length);
          expect(parents).toEqual(
            directories
              .map((page) => page.path)
              .filter(
                (path) => entry.path.startsWith(path) && (!entry.children || path !== entry.path),
              ),
          );
          if (entry.children) {
            expect(entry.href).toBeUndefined();
            expect(entry.panelId).toMatch(/^[a-z][a-z0-9-]+$/);
            expect(panels.has(entry.panelId)).toBe(false);
            panels.add(entry.panelId);
            expect(entry.children[0].path).toBe(entry.path);
            expect(entry.children[0].short).toBe(zh ? '概览' : 'Overview');
            expect(entry.children.length).toBeGreaterThan(1);
            visit(entry.children, [...parents, entry.path]);
          } else {
            links.push(entry.href);
          }
        }
      }
      visit(sidebarEntries(pages, zh), []);
      expect(links).toEqual(pages.map((page) => page.href));
    }
  });
}

test('each chapter has a printed reverse and an illustration for its article outline', async () => {
  const art = await readdir(new URL('../.vitepress/theme/manual/art/', import.meta.url));
  for (const { number } of handbook(false)) {
    expect(art).toContain(`plate-${number}.svg`);
    expect(art).toContain(`figure-${number}.svg`);
  }
});

test('frame edges descend vertically while the pointer stays upright on the tilted checkbox', () => {
  const plane = orthographic(1, 0.45, 0.6);
  const [xx, xy, yx, yy] = plane.inverse.slice(7, -1).split(',').map(Number);
  for (const [x, y] of [
    [1, 0],
    [0, 1],
    [28, 3],
  ]) {
    const [px, py] = plane.project(xx * x + yx * y, xy * x + yy * y);
    expect(px).toBeCloseTo(x, 10);
    expect(py).toBeCloseTo(y, 10);
  }
  const [x, y] = plane.project(...plane.lift(-0.84));
  expect(x).toBeCloseTo(0, 10);
  expect(y).toBeCloseTo(0.84, 10);
});

const transformValues = (value) =>
  value
    .slice(value.indexOf('(') + 1, -1)
    .split(/[ ,]+/)
    .map(Number);

test('the handheld controls and front panel follow the deck at each viewing angle', () => {
  const { width, height, rx } = shell.outline;
  for (const h of [-1, 0, 1])
    for (const v of [-1, 0, 1]) {
      const pose = handheldPose(h, v);
      const [a, b, c, d] = transformValues(pose.deck);
      expect(a * b + c * d).toBeCloseTo(0, 10);
      for (const [offset, rise] of [
        [pose.chipBase, -2.6],
        [pose.optionKey, 1.6],
        [pose.keys.rise, 4],
      ]) {
        const [x, y] = transformValues(offset);
        expect(a * x + c * y).toBeCloseTo(0, 10);
        expect(b * x + d * y).toBeCloseTo(-rise, 10);
      }
      const [xx, xy, yx, yy, x0, y0] = transformValues(pose.front);
      for (const along of [rx, width / 2, width - rx]) {
        for (const depth of [0, 14]) {
          expect(xx * along + yx * depth + x0).toBeCloseTo(a * along + c * height, 10);
          expect(xy * along + yy * depth + y0).toBeCloseTo(b * along + d * height + depth, 10);
        }
      }
    }
});

test('the handheld rotates about a fixed center with parallax between the shells', () => {
  const { width, height } = shell.outline;
  const middle = parseFloat(shell.offsets['--back']) / 2;
  const scale = Math.hypot(0.94, 0.5);
  const depth = Math.sqrt(1 - 0.6 ** 2);
  for (const h of [-1, 0, 1])
    for (const v of [-1, 0, 1]) {
      const pose = handheldPose(h, v);
      const [a, b, c, d] = transformValues(pose.deck);
      const [ux, uy, zx, zy, x0, y0] = transformValues(pose.orbit);
      const mx = (a * width + c * height) / 2;
      const my = (b * width + d * height) / 2 + middle;
      expect(ux * mx + zx * my + x0).toBeCloseTo(244.62, 8);
      expect(uy * mx + zy * my + y0).toBeCloseTo(190.412, 8);
      if (h) expect(zx * h).toBeLessThan(-0.08);
      else expect(zx).toBeCloseTo(0, 10);
      if (v && !h) expect((1 - zy) * v).toBeGreaterThan(0.06);
      // The two screen axes of a rigid 3D rotation stay orthonormal.
      const axis = (u, z) => [(u * a + z * b) / scale, (u * c + z * d) / scale, z * depth];
      const x = axis(ux, zx),
        y = axis(uy, zy);
      expect(Math.hypot(...x)).toBeCloseTo(1, 10);
      expect(Math.hypot(...y)).toBeCloseTo(1, 10);
      expect(x.reduce((sum, n, i) => sum + n * y[i], 0)).toBeCloseTo(0, 10);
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
