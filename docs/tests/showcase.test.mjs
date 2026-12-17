import { describe, expect, test } from 'bun:test';
import {
  diffShowcaseStats,
  formatStars,
  generateAll,
  loadShowcaseConfig,
  renderEmbeddedShowcaseScript,
  renderMarkdownMarqueeBlock,
  renderMarkdownShowcaseBlock,
  renderShowcaseCardSvg,
  renderShowcaseMarqueeSvg,
  replaceMarkedBlock,
} from '../scripts/showcase.mjs';

describe('showcase cards', () => {
  test('formats GitHub star counts compactly', () => {
    expect(formatStars(0)).toBe('0');
    expect(formatStars(999)).toBe('999');
    expect(formatStars(1000)).toBe('1k');
    expect(formatStars(1115)).toBe('1.1k');
    expect(formatStars(12450)).toBe('12k');
  });

  test('only suggests updates when formatted star display changes', () => {
    const projects = [
      { repo: 'org/a', github: { stars: 1115 } },
      { repo: 'org/b', github: { stars: 1 } },
    ];
    const live = new Map([
      ['org/a', { stars: 1140, forks: 141 }],
      ['org/b', { stars: 2, forks: 0 }],
    ]);
    expect(diffShowcaseStats(projects, live)).toEqual([
      {
        repo: 'org/b',
        prevStars: 1,
        nextStars: 2,
        prevDisplay: '1',
        nextDisplay: '2',
      },
    ]);
  });

  test('renders self-contained SVG with corner accent gradient, logo clip, and escaped text', () => {
    const svg = renderShowcaseCardSvg(
      {
        id: 'demo',
        repo: 'org/demo',
        name: 'Demo & Co',
        nameZh: '演示',
        accent: '#ff6700',
        summaryEn: ['Line 1 <fast>', 'Line 2'],
        summaryZh: ['第一行', '第二行'],
        tags: [{ label: 'no_std', color: '#00a38c' }],
        github: { stars: 1115 },
      },
      { lang: 'en', logoDataUrl: 'data:image/png;base64,AAAA' },
    );

    expect(svg).toContain('viewBox="0 0 440 172"');
    expect(svg).toContain('Demo &amp; Co');
    expect(svg).toContain('Line 1 &lt;fast&gt;');
    expect(svg).toContain('1.1k');
    expect(svg).toContain('radialGradient id="corner-stroke-demo-en"');
    expect(svg).toContain('clipPath id="logo-clip-demo-en"');
    expect(svg).toContain('prefers-color-scheme: dark');
  });

  test('renders dual-row marquee SVG with reusable card defs and reduced-motion guard', () => {
    const projects = [
      { id: 'a', repo: 'org/a', name: 'Alpha', nameZh: '阿尔法', summaryEn: ['A1', 'A2'], summaryZh: ['甲1', '甲2'], tags: [], github: { stars: 1 } },
      { id: 'b', repo: 'org/b', name: 'Beta', nameZh: '贝塔', summaryEn: ['B1', 'B2'], summaryZh: ['乙1', '乙2'], tags: [], github: { stars: 2 } },
    ];
    const logoById = new Map([
      ['a', 'data:image/png;base64,AAAA'],
      ['b', 'data:image/png;base64,BBBB'],
    ]);
    const svg = renderShowcaseMarqueeSvg(projects, { lang: 'zh', logoById });
    expect(svg).toContain('id="card-a-zh"');
    expect(svg).toContain('id="card-b-zh"');
    expect(svg).toContain('use href="#card-a-zh"');
    expect(svg).toContain('@keyframes marquee-row-0');
    expect(svg).toContain('@keyframes marquee-row-1');
    expect(svg).toContain('prefers-reduced-motion: reduce');
    // Each logo base64 appears only once via <use>
    expect(svg.match(/base64,AAAA/g)?.length).toBe(1);
    expect(svg.match(/base64,BBBB/g)?.length).toBe(1);
  });

  test('renders markdown showcase blocks and marquee block with repo index', () => {
    const projects = [
      {
        id: 'a',
        repo: 'org/a',
        url: 'https://github.com/org/a',
        name: 'Alpha',
        nameZh: '阿尔法',
        summaryEn: ['Alpha summary'],
        summaryZh: ['阿尔法简介'],
        tags: [{ label: 'mirui-sprite-stack', color: '#00a38c' }],
      },
      {
        id: 'b',
        repo: 'org/b',
        url: 'https://github.com/org/b',
        name: 'Beta',
        nameZh: '',
        summaryEn: ['Beta summary'],
        summaryZh: ['贝塔简介'],
        tags: [{ label: 'no_std', color: '#ff6700' }],
      },
    ];
    const allEn = renderMarkdownShowcaseBlock(projects);
    expect(allEn).toContain('docs/assets/showcase/a.svg');
    expect(allEn).toContain('docs/assets/showcase/b.svg');

    const filteredZh = renderMarkdownShowcaseBlock(projects, {
      lang: 'zh',
      assetPrefix: '../assets/showcase',
      openInNewTab: true,
      tag: 'mirui-sprite-stack',
    });
    expect(filteredZh).toContain('../assets/showcase/a-zh.svg');
    expect(filteredZh).toContain('target="_blank" rel="noopener"');
    expect(filteredZh).toContain('Alpha（阿尔法） — 阿尔法简介');
    expect(filteredZh).not.toContain('b-zh.svg');

    const marqueeZh = renderMarkdownMarqueeBlock(projects, { lang: 'zh' });
    expect(marqueeZh).toContain('https://mirui.rs/#showcase');
    expect(marqueeZh).toContain('docs/assets/showcase/marquee-zh.svg');
    expect(marqueeZh).toContain('<a href="https://github.com/org/a">Alpha（阿尔法）</a>');
    expect(marqueeZh).toContain('<a href="https://github.com/org/b">Beta</a>');
  });

  test('embeds showcase JSON safely and replaces marked blocks', () => {
    const script = renderEmbeddedShowcaseScript({ projects: [{ name: '</script>' }] }, { indent: '  ' });
    expect(script).toContain('<script type="application/json" id="showcase-data">');
    expect(script).toContain('<\\/script>');

    const replaced = replaceMarkedBlock('before\n<!-- s -->\nold\n<!-- e -->\nafter', '<!-- s -->', '<!-- e -->', 'new');
    expect(replaced).toBe('before\n<!-- s -->\nnew\n<!-- e -->\nafter');
    expect(() => replaceMarkedBlock('no markers', '<!-- s -->', '<!-- e -->', 'new')).toThrow();
  });

  test('committed SVG cards, marquee SVGs, and synced docs/website match docs/data/showcase.json', async () => {
    const config = await loadShowcaseConfig();
    expect(config.projects.length).toBeGreaterThanOrEqual(10);
    await expect(generateAll({ check: true })).resolves.toBeUndefined();
  });
});
