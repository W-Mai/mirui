import { describe, expect, test } from 'bun:test';
import {
  diffShowcaseStats,
  formatStars,
  generateAll,
  loadShowcaseConfig,
  renderShowcaseCardSvg,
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

  test('committed SVG cards match docs/data/showcase.json', async () => {
    const config = await loadShowcaseConfig();
    expect(config.projects.length).toBeGreaterThanOrEqual(2);
    await expect(generateAll({ check: true })).resolves.toBeUndefined();
  });
});
