import { describe, expect, test } from 'bun:test';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import {
  CATEGORY_TABS,
  PROFILES,
  SCENES_CATALOG,
  buildMirvmSections,
  buildRowsForLayer,
  buildSameTierCompare,
  expectedGoldenHash,
  getBaselineLayer,
  getDefaultLayer,
  getProfile,
} from '../.vitepress/theme/tuning-benchmark.mjs';

const DOCS_DIR = resolve(import.meta.dir, '..');
const PUBLIC_DIR = resolve(DOCS_DIR, 'public');

describe('benchmark data integrity', () => {
  test('scenes.json catalog has 24 benchmarks, non-empty snippets, and all 57 golden PNGs on disk', () => {
    expect(SCENES_CATALOG.schemaVersion).toBe(1);
    expect(SCENES_CATALOG.scoreVersion).toBe(1);
    expect(SCENES_CATALOG.benchmarks.length).toBe(24);
    expect(SCENES_CATALOG.pillars.length).toBe(4);
    const weightSum = SCENES_CATALOG.pillars.reduce((acc, p) => acc + p.weight, 0);
    expect(Math.abs(weightSum - 1.0)).toBeLessThan(1e-6);

    let pngCount = 0;
    for (const bench of SCENES_CATALOG.benchmarks) {
      expect(typeof bench.id).toBe('string');
      expect(bench.titleEn.length).toBeGreaterThan(0);
      expect(bench.titleZh.length).toBeGreaterThan(0);
      expect(bench.snippet.trim().length).toBeGreaterThan(10);
      expect(bench.sourceFile.startsWith('benchmarks/mirui-bench/src/')).toBe(true);
      if (bench.visual) {
        for (const tier of ['compact', 'embedded', 'rich']) {
          const info = bench.tiers[tier];
          expect(info).toBeDefined();
          expect(info.goldenFbHash).toMatch(/^[0-9a-f]{16}$/);
          expect(info.png).toBe(`/benchmarks/${tier}/${bench.id}.png`);
          const absPng = resolve(PUBLIC_DIR, info.png.replace(/^\//, ''));
          expect(existsSync(absPng)).toBe(true);
          pngCount += 1;
        }
      }
    }
    expect(pngCount).toBe(57);
  });

  test('every device profile passes 100% golden fbHash verification and valid ScoreCard bounds', () => {
    const specById = new Map(SCENES_CATALOG.benchmarks.map((b) => [b.id, b]));
    for (const profileId of ['host-sw', 'esp32-c3', 'esp32-s3']) {
      const profile = getProfile(profileId);
      expect(profile).not.toBeNull();
      expect(profile.kind).toBe('device-profile');
      expect(profile.layers.length).toBeGreaterThan(0);

      for (const layer of profile.layers) {
        expect(layer.scorecard.version).toBe(1);
        expect(layer.scorecard.tier).toBe(layer.tier);
        expect(layer.scorecard.totalScore).toBeGreaterThan(0);
        expect(layer.scorecard.stability).toBeGreaterThanOrEqual(0);
        expect(layer.scorecard.stability).toBeLessThanOrEqual(100);
        expect(layer.scorecard.pillars.length).toBe(4);
        expect(layer.results.length).toBeGreaterThanOrEqual(21);

        for (const res of layer.results) {
          const spec = specById.get(res.id);
          expect(spec).toBeDefined();
          expect(res.tier).toBe(layer.tier);
          expect(Number.isFinite(res.timing.avgUs)).toBe(true);
          expect(res.timing.avgUs).toBeGreaterThan(0);
          if (spec.visual) {
            const expected = expectedGoldenHash(spec, layer.tier, layer.quadAaMode);
            expect(res.fbHash).toBe(expected);
          }
        }
      }
    }
  });

  test('mirvm-host profile exposes all 9 benchmark dimensions', () => {
    const vmProfile = getProfile('mirvm-host');
    expect(vmProfile).not.toBeNull();
    const sections = buildMirvmSections(vmProfile);
    expect(sections.length).toBe(9);
    for (const sec of sections) {
      expect(sec.rows.length).toBeGreaterThan(0);
      for (const row of sec.rows) {
        expect(Number.isFinite(row.avgNs)).toBe(true);
        expect(row.avgNs).toBeGreaterThan(0);
      }
    }
  });
});

describe('tier-honest comparison & view helpers', () => {
  test('getBaselineLayer never compares across different viewport tiers', () => {
    const s3 = getProfile('esp32-s3');
    for (const layer of s3.layers) {
      const base = getBaselineLayer(s3, layer);
      if (base) {
        expect(base.tier).toBe(layer.tier);
        expect(base.id).not.toBe(layer.id);
      }
    }
  });

  test('buildSameTierCompare keeps native scorecards separate and compares only matching tiers', () => {
    const cmp = buildSameTierCompare(['esp32-s3', 'esp32-c3']);
    expect(cmp.nativeCards.length).toBe(2);
    expect(cmp.nativeCards[0].layer.tier).toBe('embedded');
    expect(cmp.nativeCards[1].layer.tier).toBe('compact');
    expect(cmp.commonTier).toBe('compact');
    expect(cmp.commonLayers.length).toBe(2);
    for (const cl of cmp.commonLayers) {
      expect(cl.layer.tier).toBe('compact');
    }
    expect(cmp.compareRows.length).toBe(21);
    expect(getProfile('esp32-s3').layers.length).toBe(6);
    expect(getProfile('esp32-c3').layers.length).toBe(2);
  });

  test('buildRowsForLayer covers every result across CATEGORY_TABS without duplicates', () => {
    const c3 = getProfile('esp32-c3');
    const layer = getDefaultLayer(c3);
    const seen = new Set();
    for (const tab of CATEGORY_TABS) {
      for (const row of buildRowsForLayer(c3, layer, tab.id)) {
        expect(seen.has(row.id)).toBe(false);
        seen.add(row.id);
        expect(row.hashVerified).toBe(true);
      }
    }
    expect(seen.size).toBe(layer.results.length);
  });
});

describe('bilingual TuningBenchmark embedding symmetry', () => {
  const pairedPages = [
    'tuning/index.md',
    'tuning/esp32/index.md',
    'tuning/esp32/esp32-s3.md',
    'tuning/esp32/esp32-c3.md',
    'dynamic-modules.md',
  ];

  test('EN and ZH pages embed matching <TuningBenchmark /> tags', () => {
    const tagRe = /<TuningBenchmark\b[^>]*\/>/g;
    for (const rel of pairedPages) {
      const zhText = readFileSync(resolve(DOCS_DIR, 'zh', rel), 'utf8');
      const enText = readFileSync(resolve(DOCS_DIR, 'en', rel), 'utf8');
      const zhTags = zhText.match(tagRe) || [];
      const enTags = enText.match(tagRe) || [];
      expect(zhTags.length).toBeGreaterThan(0);
      expect(enTags).toEqual(zhTags);
    }
  });

  test('every referenced profile in PROFILES is valid', () => {
    expect(Object.keys(PROFILES).sort()).toEqual(['esp32-c3', 'esp32-s3', 'host-sw', 'mirvm-host']);
  });
});
