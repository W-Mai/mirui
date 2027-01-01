import { describe, expect, test } from 'bun:test';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import {
  CATEGORY_TABS,
  buildLadderSparkline,
  buildLatencyWhisker,
  buildMemoryWallMatrix,
  buildMirvmSections,
  buildOnChipMemoryMap,
  buildRadarGeometry,
  buildRowsForLayer,
  buildSectionedRows,
  buildTierLeaderboard,
  computeCpuLoad,
  createBenchmarkRegistry,
  describeFrameBudget,
  expectedGoldenHash,
  formatAllocRate,
  formatBytes,
  formatCpuPct,
  formatTierScore,
  getBaselineLayer,
  getBestLayerForTier,
  getDefaultLayer,
  getLayerQualityMode,
  getProfile,
  getSubmetricLabel,
  groupLayersByTier,
  resolveOverviewProfiles,
  summarizeLayerResources,
} from '../.vitepress/theme/tuning-benchmark.mjs';

const DOCS_DIR = resolve(import.meta.dir, '..');
const DATA_DIR = resolve(DOCS_DIR, 'data/benchmarks');
const PUBLIC_DIR = resolve(DOCS_DIR, 'public');

// Dynamically discover every JSON file in `docs/data/benchmarks/` just like Vite `import.meta.glob`.
const rawDocs = readdirSync(DATA_DIR)
  .filter((name) => name.endsWith('.json'))
  .sort()
  .map((name) => JSON.parse(readFileSync(resolve(DATA_DIR, name), 'utf8')));

const REGISTRY = createBenchmarkRegistry(rawDocs);

describe('dynamic benchmark registry & data integrity', () => {
  test('scenes.json catalog has 24 benchmarks, non-empty snippets, and all 114 Standard + Crisp golden PNGs on disk', () => {
    const catalog = REGISTRY.catalog;
    expect(catalog.schemaVersion).toBe(1);
    expect(catalog.scoreVersion).toBe(1);
    expect(catalog.benchmarks.length).toBe(24);
    expect(catalog.pillars.length).toBe(4);
    const weightSum = catalog.pillars.reduce((acc, p) => acc + p.weight, 0);
    expect(Math.abs(weightSum - 1.0)).toBeLessThan(1e-6);

    let pngCount = 0;
    for (const bench of catalog.benchmarks) {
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
          expect(info.goldenFbHashCrisp).toMatch(/^[0-9a-f]{16}$/);
          expect(info.png).toBe(`/benchmarks/${tier}/${bench.id}.png`);
          expect(info.pngCrisp).toBe(`/benchmarks/crisp/${tier}/${bench.id}.png`);
          for (const rel of [info.png, info.pngCrisp]) {
            const absPng = resolve(PUBLIC_DIR, rel.replace(/^\//, ''));
            expect(existsSync(absPng)).toBe(true);
            pngCount += 1;
          }
        }
      }
    }
    expect(pngCount).toBe(114);
  });

  test('every discovered device profile passes 100% golden fbHash verification and valid ScoreCard bounds', () => {
    expect(REGISTRY.deviceProfiles.length).toBeGreaterThanOrEqual(4);
    for (const profile of REGISTRY.deviceProfiles) {
      expect(profile.kind).toBe('device-profile');
      expect(typeof profile.family).toBe('string');
      expect(profile.family.length).toBeGreaterThan(0);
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
          const spec = REGISTRY.specById.get(res.id);
          expect(spec).toBeDefined();
          expect(res.tier).toBe(layer.tier);
          expect(Number.isFinite(res.timing.avgUs)).toBe(true);
          expect(res.timing.avgUs).toBeGreaterThan(0);
          if (spec.visual) {
            const expected = expectedGoldenHash(
              spec,
              layer.tier,
              layer.quadAaMode,
              getLayerQualityMode(layer),
              Number(layer.bandHeight || 0) > 0,
              profile.miruiVersion,
            );
            expect(res.fbHash).toBe(expected);
          }
        }
      }
    }
  });

  test('individual chip profiles stay self-contained without cross-chip coupling text', () => {
    const s3Raw = readFileSync(resolve(DATA_DIR, 'esp32-s3.json'), 'utf8');
    expect(s3Raw).not.toMatch(/esp32-?c3/i);
    const s31Raw = readFileSync(resolve(DATA_DIR, 'esp32-s31.json'), 'utf8');
    expect(s31Raw).not.toMatch(/esp32-?s3(?!1)/i);
    expect(s31Raw).not.toMatch(/esp32-?c3/i);
  });

  test('mirvm-host profile exposes all 9 benchmark dimensions', () => {
    const vmProfile = getProfile(REGISTRY, 'mirvm-host');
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

describe('dynamic N-device overview & optimal-only selection', () => {
  test('overview picks ONLY each device optimal layer, auto-discovers families, and scales to N devices', () => {
    const espBoard = buildTierLeaderboard(REGISTRY, { family: 'esp32' });
    expect(espBoard.activeTier).toBe('compact');
    expect(espBoard.activeEntries.length).toBe(3);
    expect(espBoard.activeEntries[0].chip).toBe('esp32-s31');
    expect(espBoard.activeEntries[1].chip).toBe('esp32-s3');
    expect(espBoard.activeEntries[2].chip).toBe('esp32-c3');
    expect(espBoard.activeEntries[0].score).toBeGreaterThan(espBoard.activeEntries[1].score);
    expect(espBoard.activeEntries[1].score).toBeGreaterThan(espBoard.activeEntries[2].score);
    // Verify optimal STANDARD layer picked (never Crisp, never baseline!) for ESP32-S31, ESP32-S3 & ESP32-C3.
    expect(espBoard.activeQualityMode).toBe('standard');
    expect(espBoard.hasCrispMode).toBe(true);
    expect(espBoard.activeEntries[0].layer.id).toBe('compact_iram');
    expect(espBoard.activeEntries[1].layer.id).toBe('compact_full_pie');
    expect(espBoard.activeEntries[2].layer.id).toBe('iram_hot');
    expect(espBoard.activeEntries[0].crispScore).toBeGreaterThan(espBoard.activeEntries[0].score);
    expect(espBoard.activeEntries[1].crispScore).toBeGreaterThan(espBoard.activeEntries[1].score);
    expect(espBoard.activeEntries[2].crispScore).toBeGreaterThan(espBoard.activeEntries[2].score);

    // Switching qualityMode to 'crisp' selects each device's Embedded Crisp preset cleanly.
    const crispBoard = buildTierLeaderboard(REGISTRY, { family: 'esp32', qualityMode: 'crisp' });
    expect(crispBoard.activeQualityMode).toBe('crisp');
    expect(crispBoard.activeEntries.length).toBe(3);
    expect(crispBoard.activeEntries[0].layer.id).toBe('crisp_compact');
    expect(crispBoard.activeEntries[1].layer.id).toBe('crisp_compact');
    expect(crispBoard.activeEntries[2].layer.id).toBe('crisp_compact');
    expect(crispBoard.activeEntries[0].score).toBeGreaterThan(espBoard.activeEntries[0].score);
    expect(crispBoard.activeEntries[1].score).toBeGreaterThan(espBoard.activeEntries[1].score);
    expect(crispBoard.activeEntries[2].score).toBeGreaterThan(espBoard.activeEntries[2].score);
    expect(crispBoard.rows.find((r) => r.id === 'scene_orbit_cockpit')?.png).toContain(
      '/benchmarks/crisp/compact/',
    );

    // Dropping synthetic 4th & 5th devices into the registry automatically populates leaderboards with zero code edits!
    const s31Clone = structuredClone(getProfile(REGISTRY, 'esp32-s31'));
    const syntheticP4 = {
      ...s31Clone,
      profileId: 'esp32-p4',
      chip: 'esp32-p4',
      family: 'esp32',
      titleEn: 'ESP32-P4',
      titleZh: 'ESP32-P4',
      layers: s31Clone.layers.map((l) => ({
        ...l,
        scorecard: { ...l.scorecard, totalScore: l.scorecard.totalScore + 400 },
      })),
    };
    const syntheticH7 = {
      ...s31Clone,
      profileId: 'stm32h743',
      chip: 'stm32h743',
      family: 'cortex-m',
      titleEn: 'STM32H743',
      titleZh: 'STM32H743',
      layers: s31Clone.layers.map((l) => ({
        ...l,
        scorecard: { ...l.scorecard, totalScore: l.scorecard.totalScore + 150 },
      })),
    };
    const extendedReg = createBenchmarkRegistry([...rawDocs, syntheticP4, syntheticH7]);
    const allMcuBoard = buildTierLeaderboard(extendedReg, {});
    expect(allMcuBoard.totalDiscoveredDevices).toBe(5);
    expect(allMcuBoard.activeEntries.map((e) => e.profileId)).toEqual([
      'esp32-p4',
      'stm32h743',
      'esp32-s31',
      'esp32-s3',
      'esp32-c3',
    ]);
    // Family filter isolates ESP32 cleanly (4 chips: P4, S31, S3, C3) without STM32H7.
    const espOnly = resolveOverviewProfiles(extendedReg, { family: 'esp32' });
    expect(espOnly.map((p) => p.profileId).sort()).toEqual([
      'esp32-c3',
      'esp32-p4',
      'esp32-s3',
      'esp32-s31',
    ]);
    // Enabling host reference includes host-sw cleanly.
    const withHost = resolveOverviewProfiles(extendedReg, { includeHost: true });
    expect(withHost.some((p) => p.profileId === 'host-sw')).toBe(true);
  });

  test('groupLayersByTier separates viewport tiers from optimization steps cleanly', () => {
    const s3 = getProfile(REGISTRY, 'esp32-s3');
    const s3Groups = groupLayersByTier(REGISTRY, s3);
    expect(s3Groups.length).toBe(2);
    expect(s3Groups[0].tier).toBe('embedded');
    expect(s3Groups[0].layers.length).toBe(8);
    expect(s3Groups[0].layers[0].isBaseline).toBe(true);
    expect(s3Groups[0].layers[7].isCrisp).toBe(true);
    expect(getBestLayerForTier(s3, 'embedded', 'standard').id).toBe('full_iram_pie_band');
    expect(getBestLayerForTier(s3, 'embedded', 'crisp').id).toBe('crisp_embedded');
    expect(s3Groups[1].tier).toBe('compact');
    expect(s3Groups[1].layers.length).toBe(5);
    expect(s3Groups[1].layers[0].isBaseline).toBe(true);
    expect(s3Groups[1].layers[4].isCrisp).toBe(true);
    expect(getBestLayerForTier(s3, 'compact', 'standard').id).toBe('compact_full_pie');
    expect(getBestLayerForTier(s3, 'compact', 'crisp').id).toBe('crisp_compact');

    // ESP32-C3 exposes both Compact (128x128) and zero-PSRAM Embedded (360x360 Band-16).
    const c3 = getProfile(REGISTRY, 'esp32-c3');
    const c3Groups = groupLayersByTier(REGISTRY, c3);
    expect(c3Groups.length).toBe(2);
    expect(c3Groups[0].tier).toBe('compact');
    expect(c3Groups[0].layers.length).toBe(3);
    expect(c3Groups[1].tier).toBe('embedded');
    expect(c3Groups[1].layers.length).toBe(2);
    expect(getBestLayerForTier(c3, 'embedded', 'standard').id).toBe('embedded_band');
    expect(getBestLayerForTier(c3, 'embedded', 'crisp').id).toBe('crisp_embedded_band');

    // ESP32-S31 exposes both Embedded (360x360 Octal PSRAM + Band-40) and Compact (128x128 HP SRAM).
    const s31 = getProfile(REGISTRY, 'esp32-s31');
    const s31Groups = groupLayersByTier(REGISTRY, s31);
    expect(s31Groups.length).toBe(2);
    expect(s31Groups[0].tier).toBe('embedded');
    expect(s31Groups[0].layers.length).toBe(5);
    expect(getBestLayerForTier(s31, 'embedded', 'standard').id).toBe('iram_psram');
    expect(getBestLayerForTier(s31, 'embedded', 'crisp').id).toBe('crisp_embedded');
    expect(s31Groups[1].tier).toBe('compact');
    expect(s31Groups[1].layers.length).toBe(3);
    expect(getBestLayerForTier(s31, 'compact', 'standard').id).toBe('compact_iram');
    expect(getBestLayerForTier(s31, 'compact', 'crisp').id).toBe('crisp_compact');

    // Embedded leaderboard dynamically includes ESP32-S31, ESP32-S3, and zero-PSRAM ESP32-C3.
    const embBoard = buildTierLeaderboard(REGISTRY, {
      family: 'esp32',
      selectedTier: 'embedded',
    });
    expect(embBoard.activeEntries.map((e) => e.chip)).toEqual(['esp32-s31', 'esp32-s3', 'esp32-c3']);
    expect(embBoard.activeEntries[0].score).toBeGreaterThan(embBoard.activeEntries[1].score);
    expect(embBoard.activeEntries[1].score).toBeGreaterThan(embBoard.activeEntries[2].score);
  });

  test('getBaselineLayer never compares across different viewport tiers', () => {
    const s3 = getProfile(REGISTRY, 'esp32-s3');
    for (const layer of s3.layers) {
      const base = getBaselineLayer(s3, layer);
      if (base) {
        expect(base.tier).toBe(layer.tier);
        expect(base.id).not.toBe(layer.id);
      }
    }
  });

  test('buildSectionedRows and buildMemoryWallMatrix expose all 21 items and translated labels', () => {
    const s3 = getProfile(REGISTRY, 'esp32-s3');
    const s3Primary = getDefaultLayer(s3);
    const sectioned = buildSectionedRows(REGISTRY, s3, s3Primary, 'all');
    expect(sectioned.totalCount).toBe(21);
    expect(sectioned.sections.length).toBe(4);

    const memRow = buildRowsForLayer(REGISTRY, s3, s3Primary, 'all').find(
      (r) => r.id === 'diag_memory_wall',
    );
    expect(memRow?.memoryWall?.hasExt).toBe(true);
    expect(memRow?.memoryWall?.hasSimd).toBe(true);
    expect(memRow?.memoryWall?.rows.length).toBe(4);

    const c3 = getProfile(REGISTRY, 'esp32-c3');
    const c3Primary = getDefaultLayer(c3);
    const c3Mem = buildMemoryWallMatrix(
      c3Primary.results.find((r) => r.id === 'diag_memory_wall').submetrics,
    );
    expect(c3Mem.hasExt).toBe(false);
    expect(c3Mem.hasSimd).toBe(false);
    expect(formatTierScore(535, 'compact')).toBe('C-535');
    expect(formatTierScore(176, 'embedded')).toBe('E-176');
    expect(getSubmetricLabel('sram_fill_solid', true)).toBe('SRAM 纯色填充');
  });

  test('buildRowsForLayer covers every result across CATEGORY_TABS without duplicates', () => {
    const c3 = getProfile(REGISTRY, 'esp32-c3');
    const layer = getDefaultLayer(c3);
    const seen = new Set();
    for (const tab of CATEGORY_TABS) {
      for (const row of buildRowsForLayer(REGISTRY, c3, layer, tab.id)) {
        expect(seen.has(row.id)).toBe(false);
        seen.add(row.id);
        expect(row.hashVerified).toBe(true);
      }
    }
    expect(seen.size).toBe(layer.results.length);
  });

  test('memory footprint & target-FPS CPU load helpers report real silicon & host stats', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(32768)).toBe('32.0 KiB');
    expect(formatBytes(1536 * 1024)).toBe('1.50 MiB');
    expect(formatAllocRate(0)).toBe('0/f');
    expect(formatAllocRate(3.25)).toBe('3.25/f');

    const load = computeCpuLoad(16666.67);
    expect(Math.round(load.pct30)).toBe(50);
    expect(Math.round(load.pct60)).toBe(100);
    expect(load.tone30).toBe('ok');
    expect(load.tone60).toBe('warn');
    expect(formatCpuPct(load.pct30)).toBe('50%');

    for (const profileId of ['esp32-s31', 'esp32-s3', 'esp32-c3', 'host-sw']) {
      const p = getProfile(REGISTRY, profileId);
      const best = getDefaultLayer(p);
      const res = summarizeLayerResources(best);
      expect(res.hasMemoryData).toBe(true);
      expect(res.peakInternalHeapBytes).toBeGreaterThan(0);
      expect(res.measuredMemCount).toBeGreaterThanOrEqual(20);
      expect(res.zeroAllocCount).toBeGreaterThan(10);
      expect(res.cpu30Pct).toBeGreaterThan(0);
    }

    const s3 = getProfile(REGISTRY, 'esp32-s3');
    const s3Emb = getBestLayerForTier(s3, 'embedded', 'standard');
    const s3Res = summarizeLayerResources(s3Emb);
    expect(s3Res.fastCodeRamLabel).toBe('IRAM');
    expect(s3Res.fastCodeRamBytes).toBeGreaterThan(100 * 1024);
    expect(s3Res.framebufferBytes).toBe(360 * 40 * 2);
    expect(s3Res.peakExternalHeapBytes).toBeGreaterThan(50 * 1024);
    expect(s3Res.peakExternalHeapBytes).toBeLessThan(120 * 1024);
    expect(s3Res.flashBytes).toBeGreaterThan(1024 * 1024);

    // Full-frame PSRAM layer still reports > 200 KiB external PSRAM peak.
    const s3Psram = s3.layers.find((l) => l.id === 'full_iram_pie');
    const s3PsramRes = summarizeLayerResources(s3Psram);
    expect(s3PsramRes.peakExternalHeapBytes).toBeGreaterThan(200 * 1024);

    // ESP32-C3 zero-PSRAM Embedded Band-16 uses 11.25 KiB on-chip strip and 0 B external RAM.
    const c3 = getProfile(REGISTRY, 'esp32-c3');
    const c3Emb = getBestLayerForTier(c3, 'embedded', 'crisp');
    const c3EmbRes = summarizeLayerResources(c3Emb);
    expect(c3EmbRes.framebufferBytes).toBe(360 * 16 * 2);
    expect(c3EmbRes.peakExternalHeapBytes).toBeNull();
  });

  test('describeFrameBudget avoids >100% single-core CPU strings and builds accurate SVG chart geometry', () => {
    // 60 FPS regime (8.33 ms = 50% of 60 FPS budget)
    const fast = describeFrameBudget(8333.33, true);
    expect(fast.status).toBe('ok60');
    expect(fast.tone).toBe('ok');
    expect(fast.headline).toContain('60 FPS');
    expect(fast.headline).not.toContain('@30Hz');

    // 30 FPS regime (20 ms = 60% of 30 FPS budget, exceeds 60 FPS)
    const mid = describeFrameBudget(20000, true);
    expect(mid.status).toBe('ok30');
    expect(mid.tone).toBe('ok');
    expect(mid.headline).toContain('30 FPS');
    expect(mid.headline).toContain('60%');

    // Saturated regime (93 ms = ~10.8 FPS) — must NEVER show "279%" or "558%" or middot glue
    const sat = describeFrameBudget(93000, true);
    expect(sat.status).toBe('saturated');
    expect(sat.tone).toBe('over');
    expect(sat.gaugePct).toBe(100);
    expect(sat.targetLabel).toBe('满载');
    expect(sat.primaryValue).toBe('10.8 FPS');
    expect(sat.metrics.length).toBe(3);
    expect(sat.headline).not.toContain('·');
    expect(sat.compact).not.toContain('·');
    expect(sat.headline).not.toMatch(/\d{3}%/);
    expect(sat.compact).not.toMatch(/\d{3}%/);

    // On-chip SRAM segmented memory map sums cleanly to ~100%
    const s3 = getProfile(REGISTRY, 'esp32-s3');
    const s3Emb = getBestLayerForTier(s3, 'embedded', 'standard');
    const s3Res = summarizeLayerResources(s3Emb);
    const map = buildOnChipMemoryMap(s3Res, true);
    expect(map.sramMap).not.toBeNull();
    const totalPct = map.sramMap.segments.reduce((acc, seg) => acc + seg.pct, 0);
    expect(totalPct).toBeGreaterThan(99.5);
    expect(totalPct).toBeLessThanOrEqual(100.1);
    expect(map.flashPct).toBeGreaterThan(30);
    expect(map.flashPct).toBeLessThan(80);

    // 4-axis capability radar geometry
    const radar = buildRadarGeometry(
      [{ id: 's3', label: 'S3', color: '#3452ff', values: { a: 180, b: 220, c: 160, d: 210 } }],
      [
        { id: 'a', label: 'A', shortLabel: 'A' },
        { id: 'b', label: 'B', shortLabel: 'B' },
        { id: 'c', label: 'C', shortLabel: 'C' },
        { id: 'd', label: 'D', shortLabel: 'D' },
      ],
    );
    expect(radar.niceMax).toBe(250);
    expect(radar.gridPolygons.length).toBe(4);
    expect(radar.polygons[0].vertices.length).toBe(4);

    // Latency whisker geometry
    const whisker = buildLatencyWhisker({
      minUs: 12000,
      p50Us: 15000,
      avgUs: 16200,
      p95Us: 21000,
      p99Us: 24000,
      maxUs: 28000,
    });
    expect(whisker.minPct).toBeLessThan(whisker.p50Pct);
    expect(whisker.p50Pct).toBeLessThan(whisker.p99Pct);
    expect(whisker.budget60Pct).toBeGreaterThan(50);

    // Optimization ladder sparkline
    const s3Groups = groupLayersByTier(REGISTRY, s3);
    const spark = buildLadderSparkline(s3Groups[0].layers);
    expect(spark.nodes.length).toBe(8);
    expect(spark.crispBridge).not.toBeNull();
  });
});

describe('bilingual TuningBenchmark embedding symmetry', () => {
  const pairedPages = [
    'tuning/index.md',
    'tuning/esp32/index.md',
    'tuning/esp32/esp32-s31.md',
    'tuning/esp32/esp32-s3.md',
    'tuning/esp32/esp32-c3.md',
    'dynamic-modules.md',
  ];

  test('EN and ZH pages embed matching <TuningBenchmark /> tags without hardcoded 2-device pairs', () => {
    const tagRe = /<TuningBenchmark\b[^>]*\/>/g;
    for (const rel of pairedPages) {
      const zhText = readFileSync(resolve(DOCS_DIR, 'zh', rel), 'utf8');
      const enText = readFileSync(resolve(DOCS_DIR, 'en', rel), 'utf8');
      const zhTags = zhText.match(tagRe) || [];
      const enTags = enText.match(tagRe) || [];
      expect(zhTags.length).toBeGreaterThan(0);
      expect(enTags).toEqual(zhTags);
      for (const tag of zhTags) {
        expect(tag).not.toContain('compare=');
      }
    }
  });
});
