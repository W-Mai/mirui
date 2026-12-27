import { cp, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { expect, test } from 'bun:test';
import { terminalAssets } from '../.vitepress/lib/gallery-assets.mjs';
import { assembleSite, packageSnapshot, releaseNames, unpackSnapshot } from '../scripts/snapshots.mjs';

const source = 'a'.repeat(40);
const legacyPages = Object.fromEntries(
  ['', 'zh', 'learn', 'zh/learn', 'learn/motion.html', 'zh/learn/motion.html', 'quickstart.html', 'zh/quickstart.html']
    .map(key => [key, ['run']]),
);
const symmetricPages = Object.fromEntries(
  [
    '',
    'en',
    'zh',
    'playground',
    'en/learn',
    'zh/learn',
    'en/learn/motion.html',
    'zh/learn/motion.html',
    'en/quickstart.html',
    'zh/quickstart.html',
    'en/porting.html',
    'zh/porting.html',
  ].map(key => [key, ['run']]),
);

async function fixture(root, version, { symmetric = true, withPlayground = true } = {}) {
  const path = join(root, version);
  const pages = symmetric ? { ...symmetricPages } : { ...legacyPages };
  if (withPlayground) pages.playground = [];
  else delete pages.playground;
  await mkdir(join(path, 'play'), { recursive: true });
  await writeFile(join(path, 'page-index.json'), JSON.stringify({ version, source, crateVersion: version, pages }));
  await writeFile(join(path, 'index.html'), `<script src="/docs/${version}/assets/app.js"></script>`);
  await writeFile(join(path, 'play/mirui-first-app_bg.wasm'), Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0));
  await writeFile(join(path, 'llms.txt'), `# mirui ${version}\n`);
  await writeFile(join(path, 'sitemap.xml'),
    `<urlset><url><loc>https://mirui.rs/docs/${version}/${symmetric ? 'en/' : ''}</loc></url></urlset>`);
  return path;
}

async function gallery(root, name) {
  const path = join(root, name);
  await mkdir(join(path, 'chord-prompter'), { recursive: true });
  await writeFile(join(path, 'index.html'), '<a href="/docs/">Docs</a>');
  await writeFile(join(path, 'chord-prompter/index.html'), 'Chord prompter');
  await writeFile(join(path, 'sitemap.xml'), '<urlset><url><loc>https://mirui.rs/</loc></url></urlset>');
  return path;
}

test('the manual resolves a complete terminal bundle from the deployed gallery', async () => {
  const root = await mkdtemp(join(tmpdir(), 'docs-terminal-test-'));
  try {
    const site = await gallery(root, 'site');
    const dev = await fixture(root, 'dev');
    const module = '/gallery-web-34acef.js';
    const wasm = '/gallery-web-012def_bg.wasm';
    expect(terminalAssets(site)).toBeNull();
    const html = [
      '<link rel="modulepreload" href="/other.js">',
      `<link rel="modulepreload" href="${module}" crossorigin>`,
      `<link rel="preload" href="${wasm}" as="fetch">`,
    ].join('\n');
    await writeFile(join(site, 'index.html'), html);
    await mkdir(join(site, 'tui-terminal'));
    for (const file of [module, wasm, '/tui-terminal/tui-terminal.js']) {
      await writeFile(join(site, file), 'fixture');
    }
    expect(terminalAssets(site)).toBeNull();
    await writeFile(join(site, 'tui-terminal/tui-terminal.css'), 'fixture');
    await assembleSite(site, dev, []);
    expect(JSON.parse(await readFile(join(site, 'docs/gallery.json'), 'utf8'))).toEqual({ module, wasm });
    expect(await readFile(join(site, 'index.html'), 'utf8')).toBe(html);
    await rm(join(site, wasm));
    expect(terminalAssets(site)).toBeNull();
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('release identity, archive hash and valid Wasm are required', async () => {
  const root = await mkdtemp(join(tmpdir(), 'docs-snapshot-test-'));
  try {
    const version = '0.57.0';
    const input = await fixture(root, version, { symmetric: false, withPlayground: false });
    const output = join(root, 'archive');
    const target = join(root, 'unpacked');
    const marker = await packageSnapshot(input, output, version);
    expect(marker.source).toBe(source);
    expect(await unpackSnapshot(output, target, version, source)).toEqual(marker);
    await expect(unpackSnapshot(output, target, version, 'b'.repeat(40))).rejects.toThrow('Invalid release marker');
    await writeFile(join(output, releaseNames(version).archive), 'incomplete');
    await expect(unpackSnapshot(output, target, version, source)).rejects.toThrow('Invalid archive digest');
    await writeFile(join(input, 'play/mirui-first-app_bg.wasm'), 'incomplete');
    await expect(packageSnapshot(input, output, version)).rejects.toThrow();
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('assembly preserves prior releases, ignores unpromoted candidates, and generates versionless aliases + 404', async () => {
  const root = await mkdtemp(join(tmpdir(), 'docs-assembly-test-'));
  try {
    const dev = await fixture(root, 'dev', { symmetric: true, withPlayground: true });
    const site = await gallery(root, 'site');
    const old = '0.9.0';
    const next = '0.10.0';
    const oldArchive = join(root, 'old-archive');
    const nextArchive = join(root, 'next-archive');
    // Simulate a legacy release without en/ or playground, and a new symmetric release with playground
    await packageSnapshot(await fixture(root, old, { symmetric: false, withPlayground: false }), oldArchive, old);
    await packageSnapshot(await fixture(root, next, { symmetric: true, withPlayground: true }), nextArchive, next);

    // No releases yet → falls back to dev
    expect((await assembleSite(site, dev, [])).latest).toBeNull();
    const devLanding = await readFile(join(site, 'docs/index.html'), 'utf8');
    expect(devLanding).toContain('href="/docs/dev/en/"');
    expect(devLanding).toContain('url=/docs/dev/en/');
    expect(devLanding).toContain('(location.search || \'\') + (location.hash || \'\')');
    expect(await readFile(join(site, 'playground/index.html'), 'utf8')).toContain('url=/docs/dev/playground/');
    expect(await readFile(join(site, 'llms.txt'), 'utf8')).toBe('# mirui dev\n');

    // Legacy release without playground → docs point to old, playground falls back to dev, en/ alias works
    const oldSite = await gallery(root, 'old-site');
    expect((await assembleSite(oldSite, dev, [{ version: old, directory: oldArchive }])).latest).toBe(old);
    expect(await readFile(join(oldSite, 'docs/index.html'), 'utf8')).toContain('url=/docs/0.9.0/');
    expect(await readFile(join(oldSite, 'playground/index.html'), 'utf8')).toContain('url=/docs/dev/playground/');
    expect(await readFile(join(oldSite, 'docs/en/quickstart.html'), 'utf8')).toContain('url=/docs/0.9.0/quickstart.html');
    expect(await readFile(join(oldSite, 'docs/quickstart.html'), 'utf8')).toContain('url=/docs/0.9.0/quickstart.html');
    // Brand-new page only in dev still gets a versionless fallback stub
    expect(await readFile(join(oldSite, 'docs/porting.html'), 'utf8')).toContain('url=/docs/dev/en/porting.html');

    // Incomplete archive fails cleanly before mutating site
    const pendingSite = await gallery(root, 'pending-site');
    const pending = join(root, 'incomplete-archive');
    await cp(nextArchive, pending, { recursive: true });
    await rm(join(pending, releaseNames(next).marker));
    await expect(assembleSite(pendingSite, dev, [{ version: next, directory: pending }])).rejects.toThrow();
    await expect(readFile(join(pendingSite, 'docs/versions.json'))).rejects.toThrow();

    // Symmetric latest release → all root & /docs/ aliases map to latest stable
    const newSite = await gallery(root, 'new-site');
    const releases = [{ version: old, directory: oldArchive }, { version: next, directory: nextArchive }];
    expect((await assembleSite(newSite, dev, releases)).releases).toEqual([next, old]);
    expect(await readFile(join(newSite, 'docs/index.html'), 'utf8')).toContain('url=/docs/0.10.0/en/');
    expect(await readFile(join(newSite, 'docs/en/index.html'), 'utf8')).toContain('url=/docs/0.10.0/en/');
    expect(await readFile(join(newSite, 'docs/zh/index.html'), 'utf8')).toContain('url=/docs/0.10.0/zh/');
    expect(await readFile(join(newSite, 'docs/latest/index.html'), 'utf8')).toContain('url=/docs/0.10.0/en/');
    expect(await readFile(join(newSite, 'docs/playground/index.html'), 'utf8')).toContain('url=/docs/0.10.0/playground/');
    expect(await readFile(join(newSite, 'docs/zh/playground/index.html'), 'utf8')).toContain('url=/docs/0.10.0/playground/');
    expect(await readFile(join(newSite, 'playground/index.html'), 'utf8')).toContain('url=/docs/0.10.0/playground/');
    expect(await readFile(join(newSite, 'zh/index.html'), 'utf8')).toContain("localStorage.setItem('mirui-language', \"zh\")");
    expect(await readFile(join(newSite, 'zh/index.html'), 'utf8')).toContain('url=/');
    expect(await readFile(join(newSite, 'zh/playground/index.html'), 'utf8')).toContain('url=/docs/0.10.0/playground/');
    expect(await readFile(join(newSite, 'docs/quickstart.html'), 'utf8')).toContain('url=/docs/0.10.0/en/quickstart.html');
    expect(await readFile(join(newSite, 'docs/en/quickstart.html'), 'utf8')).toContain('url=/docs/0.10.0/en/quickstart.html');
    expect(await readFile(join(newSite, 'docs/zh/quickstart.html'), 'utf8')).toContain('url=/docs/0.10.0/zh/quickstart.html');
    expect(await readFile(join(newSite, 'docs/porting.html'), 'utf8')).toContain('url=/docs/0.10.0/en/porting.html');
    expect(await readFile(join(newSite, 'docs/llms.txt'), 'utf8')).toBe('# mirui 0.10.0\n');
    expect(await readFile(join(newSite, 'llms.txt'), 'utf8')).toBe('# mirui 0.10.0\n');
    const notFound = await readFile(join(newSite, '404.html'), 'utf8');
    expect(notFound).toContain('"stable":"0.10.0"');
    expect(notFound).toContain('"playgroundTarget":"/docs/0.10.0/playground/"');
    expect(await readFile(join(newSite, 'docs', old, 'index.html'), 'utf8'))
      .toBe(await readFile(join(root, old, 'index.html'), 'utf8'));
    expect(await readFile(join(newSite, 'chord-prompter/index.html'), 'utf8')).toBe('Chord prompter');
    expect(await readFile(join(newSite, 'sitemap.xml'), 'utf8')).toContain('https://mirui.rs/docs/0.10.0/en/');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
