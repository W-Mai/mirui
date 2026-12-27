import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { cp, mkdir, mkdtemp, readFile, readdir, rename, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { terminalAssets } from '../.vitepress/lib/gallery-assets.mjs';
import { compareReleases, hasEnLocale, isRelease, versionBase } from '../.vitepress/lib/versions.mjs';

const origin = 'https://mirui.rs';
const shaPattern = /^[a-f0-9]{40}$/;
const hashPattern = /^[a-f0-9]{64}$/;

export function releaseNames(version) {
  if (!isRelease(version)) throw new Error(`Invalid release version: ${version}`);
  return { archive: `mirui-docs-${version}.tar.gz`, marker: `mirui-docs-${version}.json` };
}

async function fileHash(file) {
  return createHash('sha256').update(await readFile(file)).digest('hex');
}

async function readJson(file) {
  return JSON.parse(await readFile(file, 'utf8'));
}

export async function checkSnapshot(directory, version, source) {
  const index = await readJson(join(directory, 'page-index.json'));
  if (index.version !== version || !shaPattern.test(index.source) || (source && index.source !== source)) {
    throw new Error(`Unexpected identity for documentation snapshot ${directory}`);
  }
  if (isRelease(version) && index.crateVersion !== version) {
    throw new Error(`Documentation and crate versions differ for ${version}`);
  }
  const enPrefix = hasEnLocale(index.pages) ? 'en/' : '';
  const enHome = hasEnLocale(index.pages) ? 'en' : '';
  const required = ['', enHome, 'zh', `${enPrefix}learn`, 'zh/learn', `${enPrefix}learn/motion.html`, 'zh/learn/motion.html'];
  for (const key of required) {
    if (!Object.hasOwn(index.pages, key)) throw new Error(`Snapshot ${version} is missing ${key}`);
  }
  const home = await readFile(join(directory, 'index.html'), 'utf8');
  if (!home.includes(versionBase(version) + 'assets/')) {
    throw new Error(`Snapshot ${version} uses the wrong base URL`);
  }
  await WebAssembly.compile(await readFile(join(directory, 'play/mirui-first-app_bg.wasm')));
  const vmWasm = join(directory, 'play-vm/mirui-mirvm-playground_bg.wasm');
  if (existsSync(vmWasm)) {
    await WebAssembly.compile(await readFile(vmWasm));
  }
  return index;
}

export async function packageSnapshot(directory, output, version) {
  const index = await checkSnapshot(directory, version);
  const names = releaseNames(version);
  await mkdir(output, { recursive: true });
  const archive = resolve(output, names.archive);
  execFileSync('tar', ['-czf', archive, '-C', directory, '.']);
  const marker = { version, source: index.source, sha256: await fileHash(archive) };
  await writeFile(join(output, names.marker), JSON.stringify(marker) + '\n');
  return marker;
}

export async function unpackSnapshot(input, directory, version, source) {
  const names = releaseNames(version);
  const marker = await readJson(join(input, names.marker));
  if (marker.version !== version || !shaPattern.test(marker.source) || (source && marker.source !== source)
      || !hashPattern.test(marker.sha256)) {
    throw new Error(`Invalid release marker for ${version}`);
  }
  const archive = join(input, names.archive);
  if (await fileHash(archive) !== marker.sha256) throw new Error(`Invalid archive digest for ${version}`);
  const entries = execFileSync('tar', ['-tvzf', archive], { encoding: 'utf8' }).trim().split('\n');
  for (const entry of entries) {
    const file = entry.slice(entry.indexOf(' ./') + 1).trim();
    if ((!entry.startsWith('-') && !entry.startsWith('d')) || !file.startsWith('./') || file.split('/').includes('..')) {
      throw new Error(`Unexpected entry in documentation archive: ${entry}`);
    }
  }
  await mkdir(directory, { recursive: true });
  execFileSync('tar', ['-xzf', archive, '-C', directory]);
  await checkSnapshot(directory, version, marker.source);
  return marker;
}

const redirectStyle = `  :root { color-scheme: dark light; }
  body {
    margin: 0; min-height: 100vh; display: grid; place-items: center; padding: 24px;
    background: #0d1016; color: #eceff5;
    font: 14px/1.6 -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  }
  @media (prefers-color-scheme: light) {
    body { background: #f4f6f8; color: #141e2e; }
    main { background: #ffffff; border-color: rgba(20,30,46,0.12); box-shadow: 0 18px 42px rgba(20,30,46,0.08); }
    a { color: #3949b8; }
  }
  main {
    padding: 28px 32px; border: 1px solid rgba(255,255,255,0.12); border-radius: 14px;
    background: #131720; box-shadow: inset 0 1px 0 rgba(255,255,255,0.08), 0 18px 42px rgba(0,0,0,0.42);
    text-align: center; max-width: 420px;
  }
  h1 { margin: 0 0 12px; font-size: 16px; font-weight: 600; letter-spacing: -0.01em; }
  p { margin: 6px 0; }
  a { color: #8c9aff; text-decoration: none; }
  a:hover { text-decoration: underline; }`;

function escapeHtml(text) {
  return String(text)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;');
}

function redirectHtml({ target, title, canonical = target, zhTarget = null, setLang = null, links = null }) {
  const safeTarget = escapeHtml(target);
  const safeCanonical = escapeHtml(origin + canonical);
  const safeTitle = escapeHtml(title);
  const scriptLines = ['(() => {'];
  if (setLang) {
    scriptLines.push(`  try { localStorage.setItem('mirui-language', ${JSON.stringify(setLang)}); } catch {}`);
  }
  if (zhTarget) {
    scriptLines.push(
      `  let lang = '';`,
      `  try { lang = localStorage.getItem('mirui-language') || ''; } catch {}`,
      `  const zh = lang === 'zh' || (lang !== 'en' && typeof navigator !== 'undefined' && /^zh\\b/i.test(navigator.language || ''));`,
      `  const dest = zh ? ${JSON.stringify(zhTarget)} : ${JSON.stringify(target)};`,
    );
  } else {
    scriptLines.push(`  const dest = ${JSON.stringify(target)};`);
  }
  scriptLines.push(
    `  location.replace(dest + (location.search || '') + (location.hash || ''));`,
    '})();',
  );
  const bodyLinks = (links ?? [{ href: target, label: 'Continue' }])
    .map(({ href, label }) => `<p><a href="${escapeHtml(href)}">${escapeHtml(label)}</a></p>`)
    .join('');

  return `<!doctype html>
<html lang="${setLang === 'zh' ? 'zh-CN' : 'en'}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<meta http-equiv="refresh" content="0; url=${safeTarget}">
<title>${safeTitle}</title>
<link rel="canonical" href="${safeCanonical}">
<script>
${scriptLines.join('\n')}
</script>
<style>
${redirectStyle}
</style>
</head>
<body><main><h1>${safeTitle}</h1>${bodyLinks}</main></body></html>\n`;
}

function docsLandingHtml(latest, enTarget, zhTarget) {
  const title = latest ? 'mirui documentation' : 'mirui development documentation';
  const links = [
    { href: enTarget, label: 'Open the manual (English)' },
    { href: zhTarget, label: '简体中文手册' },
    { href: '/playground/', label: 'Playground Studio' },
    ...(latest ? [{ href: '/docs/dev/', label: 'Development documentation' }] : []),
    { href: 'https://docs.rs/mirui', label: 'Published API reference' },
  ];
  return redirectHtml({ target: enTarget, zhTarget, title, canonical: enTarget, links });
}

function root404Html({ stable, stableEnPrefix, playgroundTarget, releases }) {
  const cfg = JSON.stringify({ stable, stableEnPrefix, playgroundTarget, releases });
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex">
<title>Page not found — mirui</title>
<style>
${redirectStyle}
  main[hidden] { display: none; }
  .links { display: flex; flex-wrap: wrap; justify-content: center; gap: 10px 16px; margin-top: 14px; }
  .muted { opacity: 0.72; font-size: 13px; }
</style>
<script>
(async () => {
  const cfg = ${cfg};
  const rawPath = location.pathname || '/';
  const suffix = (location.search || '') + (location.hash || '');
  const clean = rawPath.replace(/\\/{2,}/g, '/').replace(/\\/+$/, '') || '/';
  const go = (dest, lang) => {
    if (lang) {
      try { localStorage.setItem('mirui-language', lang); } catch {}
    }
    location.replace(dest + suffix);
  };
  const showFallback = () => {
    const main = document.getElementById('not-found');
    if (main) main.hidden = false;
  };

  if (clean === '/playground' || clean.startsWith('/playground/')) return go(cfg.playgroundTarget);
  if (clean === '/zh/playground' || clean.startsWith('/zh/playground/')) return go(cfg.playgroundTarget, 'zh');
  if (clean === '/en/playground' || clean.startsWith('/en/playground/')) return go(cfg.playgroundTarget, 'en');
  if (clean === '/zh') return go('/', 'zh');
  if (clean === '/en') return go('/', 'en');

  const keyOf = p => p.replace(/^\\/+/, '').replace(/(?:^|\\/)index\\.html$/, '').replace(/\\/+$/, '');
  const resolveInVersion = async (ver, rest) => {
    const res = await fetch('/docs/' + ver + '/page-index.json', { cache: 'no-cache' });
    if (!res.ok) return null;
    const idx = await res.json();
    const pages = idx.pages || {};
    const hasEn = Object.prototype.hasOwnProperty.call(pages, 'en');
    const k = keyOf(rest);
    const candidates = [k, k + '.html'];
    if (k && !k.startsWith('en/') && !k.startsWith('zh/') && k !== 'en' && k !== 'zh' && k !== 'playground') {
      if (hasEn) candidates.push('en/' + k, 'en/' + k + '.html');
    } else if (k.startsWith('en/') && !hasEn) {
      const stripped = k.slice(3);
      candidates.push(stripped, stripped + '.html');
    } else if (k === 'en' && !hasEn) {
      candidates.push('');
    }
    for (const c of candidates) {
      if (Object.prototype.hasOwnProperty.call(pages, c)) {
        const file = c ? (c.endsWith('.html') ? c : c + '/') : '';
        return '/docs/' + ver + '/' + file;
      }
    }
    return null;
  };

  if (clean === '/docs' || clean === '/docs/latest') return go('/docs/');
  if (clean.startsWith('/docs/')) {
    const rest = clean.slice('/docs/'.length);
    const parts = rest.split('/');
    const first = parts[0];
    if (first === 'latest') {
      const tail = parts.slice(1).join('/');
      if (tail === 'playground' || tail.startsWith('playground/')) return go(cfg.playgroundTarget);
      if (tail === 'zh/playground' || tail.startsWith('zh/playground/')) return go(cfg.playgroundTarget, 'zh');
      if (tail === 'en/playground' || tail.startsWith('en/playground/')) return go(cfg.playgroundTarget, 'en');
      try {
        const dest = await resolveInVersion(cfg.stable, tail)
          || (cfg.stable !== 'dev' ? await resolveInVersion('dev', tail) : null);
        if (dest) return go(dest);
      } catch {}
    } else if (first === 'dev' || cfg.releases.includes(first)) {
      const tail = parts.slice(1).join('/');
      if (tail === 'playground' || tail === 'zh/playground' || tail === 'en/playground') {
        const lang = tail.startsWith('zh/') ? 'zh' : (tail.startsWith('en/') ? 'en' : null);
        try {
          const dest = await resolveInVersion(first, 'playground');
          if (dest) return go(dest, lang);
        } catch {}
        return go(cfg.playgroundTarget, lang);
      }
      try {
        const dest = await resolveInVersion(first, tail);
        if (dest) return go(dest);
      } catch {}
    } else {
      if (rest === 'playground' || rest.startsWith('playground/')) return go(cfg.playgroundTarget);
      if (rest === 'zh/playground' || rest.startsWith('zh/playground/')) return go(cfg.playgroundTarget, 'zh');
      if (rest === 'en/playground' || rest.startsWith('en/playground/')) return go(cfg.playgroundTarget, 'en');
      try {
        const dest = await resolveInVersion(cfg.stable, rest)
          || (cfg.stable !== 'dev' ? await resolveInVersion('dev', rest) : null);
        if (dest) return go(dest);
      } catch {}
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', showFallback, { once: true });
  } else {
    showFallback();
  }
})();
</script>
</head>
<body>
<main id="not-found" hidden>
  <h1>Page not found</h1>
  <p class="muted">The requested route does not exist on mirui.rs.</p>
  <div class="links">
    <a href="/">Live Gallery</a>
    <a href="/playground/">Playground Studio</a>
    <a href="/docs/">Manual</a>
    <a href="/docs/zh/">中文手册</a>
    <a href="https://docs.rs/mirui">docs.rs</a>
  </div>
</main>
</body>
</html>
`;
}

function pageUrlPath(version, key) {
  if (!key) return versionBase(version);
  return versionBase(version) + (key.endsWith('.html') ? key : `${key}/`);
}

function stubFilePath(rootDir, key) {
  if (!key) return join(rootDir, 'index.html');
  return key.endsWith('.html') ? join(rootDir, key) : join(rootDir, key, 'index.html');
}

async function writeStubIfAbsent(filePath, html, written) {
  if (written.has(filePath) || existsSync(filePath)) return;
  await mkdir(dirname(filePath), { recursive: true });
  await writeFile(filePath, html);
  written.add(filePath);
}

async function generateDocsAliasStubs(snapshot, { latest, stable, stableIndex, devIndex, playgroundTarget, versions }) {
  const reservedTop = new Set(['dev', 'versions.json', 'llms.txt', ...versions]);
  const written = new Set();

  const stableHasEn = hasEnLocale(stableIndex.pages);
  const stableEnHome = versionBase(stable) + (stableHasEn ? 'en/' : '');
  const stableZhHome = versionBase(stable) + 'zh/';

  // Primary landing & locale hubs under /docs/
  const landing = docsLandingHtml(latest, stableEnHome, stableZhHome);
  await writeFile(join(snapshot, 'index.html'), landing);
  written.add(join(snapshot, 'index.html'));

  await writeStubIfAbsent(join(snapshot, 'latest', 'index.html'), landing, written);
  await writeStubIfAbsent(
    join(snapshot, 'en', 'index.html'),
    redirectHtml({
      target: stableEnHome,
      title: 'mirui documentation (English)',
      setLang: 'en',
      links: [{ href: stableEnHome, label: 'Open English manual' }],
    }),
    written,
  );
  await writeStubIfAbsent(
    join(snapshot, 'zh', 'index.html'),
    redirectHtml({
      target: stableZhHome,
      title: 'mirui 中文手册',
      setLang: 'zh',
      links: [{ href: stableZhHome, label: '打开中文手册' }],
    }),
    written,
  );
  await writeStubIfAbsent(
    join(snapshot, 'playground', 'index.html'),
    redirectHtml({
      target: playgroundTarget,
      title: 'mirui Playground Studio',
      links: [{ href: playgroundTarget, label: 'Open Playground Studio' }],
    }),
    written,
  );
  await writeStubIfAbsent(
    join(snapshot, 'en', 'playground', 'index.html'),
    redirectHtml({
      target: playgroundTarget,
      title: 'mirui Playground Studio',
      setLang: 'en',
      links: [{ href: playgroundTarget, label: 'Open Playground Studio' }],
    }),
    written,
  );
  await writeStubIfAbsent(
    join(snapshot, 'zh', 'playground', 'index.html'),
    redirectHtml({
      target: playgroundTarget,
      title: 'mirui Playground Studio',
      setLang: 'zh',
      links: [{ href: playgroundTarget, label: '打开 Playground Studio' }],
    }),
    written,
  );

  // Versionless page stubs from stable (and any brand-new dev pages not yet in stable)
  const sources = [{ version: stable, index: stableIndex }];
  if (stable !== 'dev') sources.push({ version: 'dev', index: devIndex });

  for (const { version, index } of sources) {
    const pages = index.pages ?? {};
    const symmetric = hasEnLocale(pages);
    for (const key of Object.keys(pages)) {
      if (!key || key === 'en' || key === 'zh' || key === 'playground') continue;
      const topSegment = key.split('/')[0];
      if (reservedTop.has(topSegment)) continue;

      const dest = pageUrlPath(version, key);
      const isZh = key === 'zh' || key.startsWith('zh/');
      const title = isZh ? 'mirui 中文文档' : 'mirui documentation';
      const html = redirectHtml({
        target: dest,
        title,
        links: [{ href: dest, label: isZh ? '打开文档页面' : 'Open documentation page' }],
      });

      await writeStubIfAbsent(stubFilePath(snapshot, key), html, written);

      // Symmetric & legacy English aliases so both /docs/<guide>.html and /docs/en/<guide>.html work
      if (symmetric && key.startsWith('en/')) {
        const legacyKey = key.slice(3);
        if (legacyKey && !reservedTop.has(legacyKey.split('/')[0])) {
          await writeStubIfAbsent(stubFilePath(snapshot, legacyKey), html, written);
        }
      } else if (!symmetric && !isZh) {
        await writeStubIfAbsent(stubFilePath(snapshot, `en/${key}`), html, written);
      }
    }
  }

  // Copy latest stable llms.txt to /docs/llms.txt
  const llmsSource = existsSync(join(snapshot, stable, 'llms.txt'))
    ? join(snapshot, stable, 'llms.txt')
    : (existsSync(join(snapshot, 'dev', 'llms.txt')) ? join(snapshot, 'dev', 'llms.txt') : null);
  if (llmsSource) {
    await cp(llmsSource, join(snapshot, 'llms.txt'));
  }
  return { llmsSource, stableHasEn };
}

async function generateRootRoutes(site, { stable, stableEnPrefix, playgroundTarget, llmsSource, versions }) {
  const rootStubs = [
    {
      path: join(site, 'playground', 'index.html'),
      html: redirectHtml({
        target: playgroundTarget,
        title: 'mirui Playground Studio',
        links: [{ href: playgroundTarget, label: 'Open Playground Studio' }],
      }),
    },
    {
      path: join(site, 'zh', 'index.html'),
      html: redirectHtml({
        target: '/',
        title: 'mirui — 中文首页',
        canonical: '/',
        setLang: 'zh',
        links: [
          { href: '/', label: '打开 mirui 首页（中文）' },
          { href: '/docs/zh/', label: '中文手册' },
          { href: '/playground/', label: 'Playground Studio' },
        ],
      }),
    },
    {
      path: join(site, 'en', 'index.html'),
      html: redirectHtml({
        target: '/',
        title: 'mirui — Home',
        canonical: '/',
        setLang: 'en',
        links: [
          { href: '/', label: 'Open mirui Home (English)' },
          { href: '/docs/en/', label: 'English Manual' },
          { href: '/playground/', label: 'Playground Studio' },
        ],
      }),
    },
    {
      path: join(site, 'zh', 'playground', 'index.html'),
      html: redirectHtml({
        target: playgroundTarget,
        title: 'mirui Playground Studio',
        setLang: 'zh',
        links: [{ href: playgroundTarget, label: '打开 Playground Studio' }],
      }),
    },
    {
      path: join(site, 'en', 'playground', 'index.html'),
      html: redirectHtml({
        target: playgroundTarget,
        title: 'mirui Playground Studio',
        setLang: 'en',
        links: [{ href: playgroundTarget, label: 'Open Playground Studio' }],
      }),
    },
  ];

  for (const stub of rootStubs) {
    await mkdir(dirname(stub.path), { recursive: true });
    await writeFile(stub.path, stub.html);
  }

  if (llmsSource) {
    await cp(llmsSource, join(site, 'llms.txt'));
  }

  await writeFile(
    join(site, '404.html'),
    root404Html({ stable, stableEnPrefix, playgroundTarget, releases: versions }),
  );
}

async function treeBytes(path) {
  const info = await stat(path);
  if (!info.isDirectory()) return info.size;
  let total = 0;
  for (const file of await readdir(path)) total += await treeBytes(join(path, file));
  return total;
}

export async function assembleSite(site, dev, releases) {
  const devIndex = await checkSnapshot(dev, 'dev');
  const versions = releases.map(({ version }) => version).sort(compareReleases).reverse();
  if (new Set(versions).size !== versions.length) throw new Error('Duplicate documentation versions');
  const snapshot = await mkdtemp(join(tmpdir(), 'mirui-docs-'));
  try {
    const indices = new Map([['dev', devIndex]]);
    for (const item of releases) {
      await unpackSnapshot(item.directory, join(snapshot, item.version), item.version);
      indices.set(item.version, await readJson(join(snapshot, item.version, 'page-index.json')));
    }
    await cp(dev, join(snapshot, 'dev'), { recursive: true });
    const latest = versions[0] ?? null;
    const stable = latest ?? 'dev';
    const stableIndex = indices.get(stable);
    const playgroundVersion = Object.hasOwn(stableIndex.pages ?? {}, 'playground')
      ? stable
      : (Object.hasOwn(devIndex.pages ?? {}, 'playground') ? 'dev' : null);
    const stableEnPrefix = hasEnLocale(stableIndex.pages) ? 'en/' : '';
    const playgroundTarget = playgroundVersion
      ? `${versionBase(playgroundVersion)}playground/`
      : `${versionBase(stable)}${stableEnPrefix}`;

    const manifest = { latest, releases: versions, development: 'dev' };
    await writeFile(join(snapshot, 'gallery.json'), JSON.stringify(terminalAssets(site)) + '\n');
    await writeFile(join(snapshot, 'versions.json'), JSON.stringify(manifest) + '\n');
    const { llmsSource } = await generateDocsAliasStubs(snapshot, {
      latest,
      stable,
      stableIndex,
      devIndex,
      playgroundTarget,
      versions,
    });

    const baseSitemap = join(site, 'sitemap.xml');
    const sitemap = await readFile(baseSitemap, 'utf8');
    const marked = sitemap.indexOf('</urlset>');
    if (marked < 0) throw new Error('Gallery sitemap is not a URL set');
    const docsSitemap = await readFile(join(snapshot, stable, 'sitemap.xml'), 'utf8');
    const urls = docsSitemap.match(/<url>[\s\S]*?<\/url>/g) ?? [];
    const bytes = await treeBytes(site) + await treeBytes(snapshot);
    if (bytes >= 1_000_000_000) throw new Error(`Pages exceeds its 1 GB limit (${bytes} bytes)`);
    await cp(snapshot, join(site, 'docs'), { recursive: true, errorOnExist: true, force: false });
    await generateRootRoutes(site, {
      stable,
      stableEnPrefix,
      playgroundTarget,
      llmsSource: llmsSource ? join(site, 'docs', 'llms.txt') : null,
      versions,
    });
    await writeFile(baseSitemap + '.new', sitemap.slice(0, marked) + urls.join('\n') + '\n</urlset>\n');
    await rename(baseSitemap + '.new', baseSitemap);
    return { ...manifest, bytes };
  } finally {
    await rm(snapshot, { recursive: true, force: true });
  }
}
