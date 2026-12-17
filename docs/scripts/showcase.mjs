#!/usr/bin/env node
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { extname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../..', import.meta.url));
export const configPath = resolve(root, 'docs/data/showcase.json');
export const outputDir = resolve(root, 'docs/assets/showcase');

export function formatStars(count) {
  const n = Number(count);
  if (!Number.isFinite(n) || n < 0) return '0';
  if (n >= 10000) return `${Math.round(n / 1000)}k`;
  if (n >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, '')}k`;
  return String(Math.round(n));
}

function escapeXml(text) {
  return String(text)
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&apos;');
}

function mimeTypeFor(file) {
  switch (extname(file).toLowerCase()) {
    case '.png':
      return 'image/png';
    case '.svg':
      return 'image/svg+xml';
    case '.webp':
      return 'image/webp';
    case '.jpg':
    case '.jpeg':
      return 'image/jpeg';
    default:
      return 'application/octet-stream';
  }
}

const cardThemeStyle = `    .bg-a { stop-color: #ffffff; }
    .bg-b { stop-color: #f8fafd; }
    .frame { stroke: #d7e0ea; }
    .wash { opacity: 0.07; }
    .title { fill: #141e2e; font: 700 16.5px -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", system-ui, sans-serif; letter-spacing: -0.25px; }
    .sub { fill: #627286; font: 500 11px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
    .copy { fill: #3f4f63; font: 500 12.5px -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", system-ui, sans-serif; }
    .star-bg { fill: #fff6ea; stroke: #f5d2a4; }
    .star-ico { fill: #d97706; }
    .star-t { fill: #9a5204; font: 700 10.5px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
    .line { stroke: #e5ecf4; }
    .chip { fill: #f2f5f9; stroke: #dde5ef; }
    .chip-t { fill: #334256; font: 600 10px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
    .ext { fill: #708298; font: 600 13.5px -apple-system, system-ui, sans-serif; }
    @media (prefers-color-scheme: dark) {
      .bg-a { stop-color: #131822; }
      .bg-b { stop-color: #0e121a; }
      .frame { stroke: #242e3e; }
      .wash { opacity: 0.12; }
      .title { fill: #eef3f9; }
      .sub { fill: #8191a6; }
      .copy { fill: #acb8c8; }
      .star-bg { fill: #251c10; stroke: #553b16; }
      .star-ico { fill: #fbbf24; }
      .star-t { fill: #fcd34d; }
      .line { stroke: #1e2736; }
      .chip { fill: #161e2b; stroke: #263245; }
      .chip-t { fill: #c9d4e3; }
      .ext { fill: #7b8ba0; }
    }`;

function renderCardParts(project, { lang = 'en', logoDataUrl, idPrefix = '' }) {
  const isZh = lang === 'zh';
  const accent = project.accent || '#00a38c';
  const summary = isZh ? project.summaryZh : project.summaryEn;
  const line1 = escapeXml(summary?.[0] ?? '');
  const line2 = escapeXml(summary?.[1] ?? '');
  const title = escapeXml(project.name);
  const zhTag = isZh && project.nameZh
    ? `<tspan class="sub" font-size="12.5" font-weight="500"> · ${escapeXml(project.nameZh)}</tspan>`
    : '';
  const repo = escapeXml(project.repo);
  const starsText = formatStars(project.github?.stars ?? 0);
  const starPillW = Math.max(54, Math.round(starsText.length * 6.4 + 30));
  const starPillX = 398 - starPillW;
  const uid = `${idPrefix}${project.id}-${lang}`;

  let chipX = 20;
  const chips = (project.tags ?? []).map((tag) => {
    const label = String(tag.label);
    const w = Math.max(76, Math.round(label.length * 6.05 + 27));
    const x = chipX;
    chipX += w + 8;
    const color = escapeXml(tag.color || accent);
    return `    <g transform="translate(${x} 134)">
      <rect class="chip" width="${w}" height="22" rx="6" stroke-width="1"/>
      <circle cx="10" cy="11" r="3" fill="${color}"/>
      <text class="chip-t" x="18.5" y="14.5">${escapeXml(label)}</text>
    </g>`;
  }).join('\n');

  const defs = `    <linearGradient id="bg-${uid}" x1="0" y1="0" x2="1" y2="1">
      <stop class="bg-a" offset="0"/>
      <stop class="bg-b" offset="1"/>
    </linearGradient>
    <radialGradient id="corner-stroke-${uid}" cx="8" cy="8" r="88" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="${escapeXml(accent)}" stop-opacity="0.9"/>
      <stop offset="0.45" stop-color="${escapeXml(accent)}" stop-opacity="0.4"/>
      <stop offset="1" stop-color="${escapeXml(accent)}" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="corner-wash-${uid}" cx="24" cy="24" r="96" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="${escapeXml(accent)}" stop-opacity="1"/>
      <stop offset="1" stop-color="${escapeXml(accent)}" stop-opacity="0"/>
    </radialGradient>
    <clipPath id="clip-${uid}">
      <rect x="1" y="1" width="438" height="170" rx="16"/>
    </clipPath>
    <clipPath id="logo-clip-${uid}">
      <rect x="20" y="18" width="40" height="40" rx="10"/>
    </clipPath>`;

  const body = `    <rect class="frame" fill="url(#bg-${uid})" x="1" y="1" width="438" height="170" rx="16" stroke-width="1.2"/>
    <g clip-path="url(#clip-${uid})">
      <circle class="wash" cx="24" cy="24" r="96" fill="url(#corner-wash-${uid})"/>
    </g>
    <path d="M 1 92 L 1 17 A 16 16 0 0 1 17 1 L 106 1" fill="none" stroke="url(#corner-stroke-${uid})" stroke-width="1.6" stroke-linecap="round"/>
    <image href="${logoDataUrl}" x="20" y="18" width="40" height="40" clip-path="url(#logo-clip-${uid})" preserveAspectRatio="xMidYMid slice"/>
    <text class="title" x="72" y="36">${title}${zhTag}</text>
    <text class="sub" x="72" y="53">${repo}</text>
    <g transform="translate(${starPillX} 20)">
      <rect class="star-bg" width="${starPillW}" height="22" rx="11" stroke-width="1"/>
      <path class="star-ico" d="M13.5 6.4l1.35 2.74 3.02.44-2.18 2.13.51 3.01-2.7-1.42-2.7 1.42.51-3.01-2.18-2.13 3.02-.44z"/>
      <text class="star-t" x="23" y="14.7">${escapeXml(starsText)}</text>
    </g>
    <text class="ext" x="419" y="36" text-anchor="end">↗</text>
    <text class="copy" x="20" y="84">${line1}</text>
    <text class="copy" x="20" y="105">${line2}</text>
    <line class="line" x1="20" y1="122" x2="420" y2="122" stroke-width="1"/>
${chips}`;

  return { uid, title, line1, line2, accent, defs, body };
}

export function renderShowcaseCardSvg(project, { lang = 'en', logoDataUrl }) {
  const isZh = lang === 'zh';
  const { uid, title, line1, line2, defs, body } = renderCardParts(project, { lang, logoDataUrl });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 440 172" role="img" aria-labelledby="title-${uid} desc-${uid}">
  <title id="title-${uid}">${title}${isZh && project.nameZh ? ` (${escapeXml(project.nameZh)})` : ''} — Built with mirui</title>
  <desc id="desc-${uid}">${line1} ${line2}</desc>
  <defs>
${defs}
  </defs>
  <style>
${cardThemeStyle}
  </style>
${body}
</svg>
`;
}

function splitMarqueeRows(projects) {
  if (projects.length <= 1) return [projects];
  if (projects.length >= 6) {
    return [
      projects.filter((_, index) => index % 2 === 0),
      projects.filter((_, index) => index % 2 === 1),
    ];
  }
  const shift = Math.ceil(projects.length / 2);
  return [projects, [...projects.slice(shift), ...projects.slice(0, shift)]];
}

function repeatToMinWidth(items, stride, minWidth) {
  if (items.length === 0) return [];
  const out = [...items];
  while (out.length * stride < minWidth) {
    out.push(...items);
  }
  return out;
}

export function renderShowcaseMarqueeSvg(projects, { lang = 'en', logoById }) {
  const isZh = lang === 'zh';
  const viewW = 1120;
  const cardW = 440;
  const cardH = 172;
  const gapX = 16;
  const gapY = 16;
  const padY = 8;
  const stride = cardW + gapX;

  const rawRows = splitMarqueeRows(projects);
  const viewH = padY * 2 + rawRows.length * cardH + Math.max(0, rawRows.length - 1) * gapY;

  const cardDefs = [];
  const cardSymbols = [];
  for (const project of projects) {
    const logoDataUrl = logoById.get(project.id);
    const { defs, body } = renderCardParts(project, { lang, logoDataUrl, idPrefix: 'm-' });
    cardDefs.push(defs);
    cardSymbols.push(`    <g id="card-${escapeXml(project.id)}-${lang}">\n${body}\n    </g>`);
  }

  const rowAnimations = [];
  const rowGroups = rawRows.map((rowItems, rowIndex) => {
    const segment = repeatToMinWidth(rowItems, stride, viewW + stride);
    const loopW = segment.length * stride;
    const reverse = rowIndex % 2 === 1;
    const duration = Math.max(40, Math.round(segment.length * 9.5) + (reverse ? 6 : 0));
    const y = padY + rowIndex * (cardH + gapY);
    const animName = `marquee-row-${rowIndex}`;

    rowAnimations.push(
      reverse
        ? `    @keyframes ${animName} { from { transform: translateX(-${loopW}px); } to { transform: translateX(0px); } }`
        : `    @keyframes ${animName} { from { transform: translateX(0px); } to { transform: translateX(-${loopW}px); } }`,
      `    .track-${rowIndex} { animation: ${animName} ${duration}s linear infinite; will-change: transform; }`,
    );

    const uses = [...segment, ...segment].map((project, idx) =>
      `        <use href="#card-${escapeXml(project.id)}-${lang}" x="${idx * stride}" y="0"/>`,
    ).join('\n');

    return `    <g transform="translate(0 ${y})">
      <g class="track-${rowIndex}">
${uses}
      </g>
    </g>`;
  });

  const names = projects
    .map((p) => (isZh && p.nameZh ? `${p.name}（${p.nameZh}）` : p.name))
    .join(', ');
  const titleText = isZh
    ? `基于 mirui 构建 — ${projects.length} 个开源项目`
    : `Built with mirui — ${projects.length} open-source projects`;

  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${viewW} ${viewH}" role="img" aria-labelledby="marquee-title-${lang} marquee-desc-${lang}">
  <title id="marquee-title-${lang}">${escapeXml(titleText)}</title>
  <desc id="marquee-desc-${lang}">${escapeXml(names)}</desc>
  <defs>
    <linearGradient id="edge-fade-grad-${lang}" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0" stop-color="#ffffff" stop-opacity="0"/>
      <stop offset="0.045" stop-color="#ffffff" stop-opacity="1"/>
      <stop offset="0.955" stop-color="#ffffff" stop-opacity="1"/>
      <stop offset="1" stop-color="#ffffff" stop-opacity="0"/>
    </linearGradient>
    <mask id="edge-fade-${lang}" maskUnits="userSpaceOnUse" x="0" y="0" width="${viewW}" height="${viewH}">
      <rect x="0" y="0" width="${viewW}" height="${viewH}" fill="url(#edge-fade-grad-${lang})"/>
    </mask>
${cardDefs.join('\n')}
${cardSymbols.join('\n')}
  </defs>
  <style>
${cardThemeStyle}
${rowAnimations.join('\n')}
    @media (prefers-reduced-motion: reduce) {
      ${rawRows.map((_, i) => `.track-${i}`).join(', ')} { animation: none; }
    }
  </style>
  <g mask="url(#edge-fade-${lang})">
${rowGroups.join('\n')}
  </g>
</svg>
`;
}

export async function loadShowcaseConfig(path = configPath) {
  return JSON.parse(await readFile(path, 'utf8'));
}

async function fetchRepoMetadata(repo, { timeoutMs = 15_000 } = {}) {
  const headers = {
    Accept: 'application/vnd.github+json',
    'User-Agent': 'mirui-showcase-updater',
  };
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }
  const response = await fetch(`https://api.github.com/repos/${repo}`, {
    headers,
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (!response.ok) {
    throw new Error(`GitHub API ${response.status} for ${repo}`);
  }
  const data = await response.json();
  return {
    stars: Number(data.stargazers_count ?? 0),
    forks: Number(data.forks_count ?? 0),
  };
}

export function diffShowcaseStats(projects, liveByRepo) {
  const suggestions = [];
  for (const project of projects) {
    const latest = liveByRepo.get(project.repo);
    if (!latest) continue;
    const prevStars = project.github?.stars ?? 0;
    const prevDisplay = formatStars(prevStars);
    const nextDisplay = formatStars(latest.stars);
    if (prevDisplay !== nextDisplay) {
      suggestions.push({
        repo: project.repo,
        prevStars,
        nextStars: latest.stars,
        prevDisplay,
        nextDisplay,
      });
    }
  }
  return suggestions;
}

export async function suggestUpdates() {
  const config = await loadShowcaseConfig();
  const liveByRepo = new Map();
  for (const project of config.projects) {
    try {
      const latest = await fetchRepoMetadata(project.repo, { timeoutMs: 5_000 });
      liveByRepo.set(project.repo, latest);
    } catch {
      // Advisory only: ignore offline / rate-limit errors during local CI.
    }
  }
  const suggestions = diffShowcaseStats(config.projects, liveByRepo);
  if (suggestions.length > 0) {
    console.log('\n💡 [showcase] Upstream stats changed since docs/data/showcase.json was updated:');
    for (const item of suggestions) {
      console.log(
        `   - ${item.repo}: ${item.prevStars} → ${item.nextStars} stars (${item.prevDisplay} → ${item.nextDisplay})`,
      );
    }
    console.log('   Run `bun run --cwd docs showcase -- --fetch` to refresh showcase.json and SVG cards.');
  }
  return suggestions;
}

async function readLogoDataUrl(project) {
  const logoPath = resolve(root, project.logo.file);
  const bytes = await readFile(logoPath);
  return `data:${mimeTypeFor(logoPath)};base64,${bytes.toString('base64')}`;
}

export function renderMarkdownShowcaseBlock(
  projects,
  { lang = 'en', assetPrefix = 'docs/assets/showcase', openInNewTab = false, tag = null } = {},
) {
  const isZh = lang === 'zh';
  const filtered = tag
    ? projects.filter((project) => (project.tags ?? []).some((item) => item.label === tag))
    : projects;
  const suffix = isZh ? '-zh.svg' : '.svg';
  const linkAttrs = openInNewTab ? ' target="_blank" rel="noopener"' : '';
  const items = filtered.map((project) => {
    const href = escapeXml(project.url || `https://github.com/${project.repo}`);
    const src = escapeXml(`${assetPrefix}/${project.id}${suffix}`);
    const label = isZh && project.nameZh ? `${project.name}（${project.nameZh}）` : project.name;
    const summary = (isZh ? project.summaryZh : project.summaryEn)?.[0] ?? '';
    const alt = escapeXml(summary ? `${label} — ${summary}` : label);
    return `  <a href="${href}"${linkAttrs}><img src="${src}" width="49%" alt="${alt}" /></a>`;
  });
  return `<p>\n${items.join('\n')}\n</p>`;
}

export function renderMarkdownMarqueeBlock(
  projects,
  { lang = 'en', assetPrefix = 'docs/assets/showcase' } = {},
) {
  const isZh = lang === 'zh';
  const src = escapeXml(`${assetPrefix}/marquee-${isZh ? 'zh' : 'en'}.svg`);
  const names = projects
    .map((project) => (isZh && project.nameZh ? `${project.name}（${project.nameZh}）` : project.name))
    .join(', ');
  const alt = escapeXml(isZh ? `基于 mirui 构建 — ${names}` : `Built with mirui — ${names}`);
  const indexLinks = projects.map((project) => {
    const href = escapeXml(project.url || `https://github.com/${project.repo}`);
    const label = escapeXml(isZh && project.nameZh ? `${project.name}（${project.nameZh}）` : project.name);
    return `<a href="${href}">${label}</a>`;
  }).join(' · ');
  return `<p align="center">\n  <a href="https://mirui.rs/#showcase"><img src="${src}" width="100%" alt="${alt}" /></a>\n</p>\n<p align="center">\n  <sub>${indexLinks}</sub>\n</p>`;
}

export function renderEmbeddedShowcaseScript(config, { indent = '        ' } = {}) {
  const json = JSON.stringify(config, null, 2).replaceAll('</', '<\\/');
  const indented = json
    .split('\n')
    .map((line) => `${indent}  ${line}`)
    .join('\n');
  return `${indent}<script type="application/json" id="showcase-data">\n${indented}\n${indent}</script>`;
}

export function replaceMarkedBlock(content, startMarker, endMarker, replacement) {
  const startIndex = content.indexOf(startMarker);
  const endIndex = content.indexOf(endMarker);
  if (startIndex === -1 || endIndex === -1 || endIndex < startIndex) {
    throw new Error(`Missing showcase markers ${startMarker} .. ${endMarker}`);
  }
  const before = content.slice(0, startIndex + startMarker.length);
  const after = content.slice(endIndex);
  return `${before}\n${replacement}\n${after}`;
}

const syncTargets = [
  {
    file: resolve(root, 'README.md'),
    startMarker: '<!-- showcase:start -->',
    endMarker: '<!-- showcase:end -->',
    render: (config) =>
      renderMarkdownMarqueeBlock(config.projects, {
        lang: 'en',
        assetPrefix: 'docs/assets/showcase',
      }),
  },
  {
    file: resolve(root, 'README.zh-CN.md'),
    startMarker: '<!-- showcase:start -->',
    endMarker: '<!-- showcase:end -->',
    render: (config) =>
      renderMarkdownMarqueeBlock(config.projects, {
        lang: 'zh',
        assetPrefix: 'docs/assets/showcase',
      }),
  },
  {
    file: resolve(root, 'docs/en/sprite-stack.md'),
    startMarker: '<!-- showcase:start -->',
    endMarker: '<!-- showcase:end -->',
    render: (config) =>
      renderMarkdownShowcaseBlock(config.projects, {
        lang: 'en',
        assetPrefix: '../assets/showcase',
        openInNewTab: true,
        tag: 'mirui-sprite-stack',
      }),
  },
  {
    file: resolve(root, 'docs/zh/sprite-stack.md'),
    startMarker: '<!-- showcase:start -->',
    endMarker: '<!-- showcase:end -->',
    render: (config) =>
      renderMarkdownShowcaseBlock(config.projects, {
        lang: 'zh',
        assetPrefix: '../assets/showcase',
        openInNewTab: true,
        tag: 'mirui-sprite-stack',
      }),
  },
  {
    file: resolve(root, 'gallery/web/index.html'),
    startMarker: '          <!-- showcase:data:start -->',
    endMarker: '          <!-- showcase:data:end -->',
    render: (config) => renderEmbeddedShowcaseScript(config, { indent: '          ' }),
  },
];

export async function generateAll({
  fetchLive = false,
  soft = false,
  onlyIfDisplayChanged = false,
  check = false,
} = {}) {
  const config = await loadShowcaseConfig();
  let configChanged = false;

  if (fetchLive) {
    const now = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z');
    for (const project of config.projects) {
      try {
        const latest = await fetchRepoMetadata(project.repo);
        const prevStars = project.github?.stars ?? 0;
        const prevForks = project.github?.forks ?? 0;
        const displayChanged = formatStars(prevStars) !== formatStars(latest.stars);
        const rawChanged = prevStars !== latest.stars || prevForks !== latest.forks;
        if (onlyIfDisplayChanged ? displayChanged : rawChanged) {
          project.github = {
            stars: latest.stars,
            forks: latest.forks,
            updatedAt: now,
          };
          configChanged = true;
        }
      } catch (error) {
        if (!soft) throw error;
        console.warn(`[showcase] skipping live fetch for ${project.repo}: ${error.message}`);
      }
    }
    if (configChanged && !check) {
      await writeFile(configPath, `${JSON.stringify(config, null, 2)}\n`, 'utf8');
    }
  }

  await mkdir(outputDir, { recursive: true });
  const stale = [];
  const logoById = new Map();

  for (const project of config.projects) {
    const logoDataUrl = await readLogoDataUrl(project);
    logoById.set(project.id, logoDataUrl);
    const targets = [
      { lang: 'en', file: resolve(outputDir, `${project.id}.svg`) },
      { lang: 'zh', file: resolve(outputDir, `${project.id}-zh.svg`) },
    ];
    for (const { lang, file } of targets) {
      const rendered = renderShowcaseCardSvg(project, { lang, logoDataUrl });
      if (check) {
        const current = await readFile(file, 'utf8').catch(() => null);
        if (current !== rendered) stale.push(file);
      } else {
        await writeFile(file, rendered, 'utf8');
      }
    }
  }

  for (const lang of ['en', 'zh']) {
    const file = resolve(outputDir, `marquee-${lang}.svg`);
    const rendered = renderShowcaseMarqueeSvg(config.projects, { lang, logoById });
    if (check) {
      const current = await readFile(file, 'utf8').catch(() => null);
      if (current !== rendered) stale.push(file);
    } else {
      await writeFile(file, rendered, 'utf8');
    }
  }

  for (const target of syncTargets) {
    const current = await readFile(target.file, 'utf8');
    const updated = replaceMarkedBlock(
      current,
      target.startMarker,
      target.endMarker,
      target.render(config),
    );
    if (check) {
      if (current !== updated) stale.push(target.file);
    } else if (current !== updated) {
      await writeFile(target.file, updated, 'utf8');
    }
  }

  if (check && stale.length > 0) {
    throw new Error(
      `Showcase outputs are out of sync with docs/data/showcase.json:\n${stale.join('\n')}\nRun: node docs/scripts/showcase.mjs`,
    );
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = new Set(process.argv.slice(2));
  if (args.has('--suggest')) {
    await suggestUpdates();
  } else {
    await generateAll({
      fetchLive: args.has('--fetch'),
      soft: args.has('--soft'),
      onlyIfDisplayChanged: args.has('--only-if-display-changed'),
      check: args.has('--check'),
    });
  }
}
