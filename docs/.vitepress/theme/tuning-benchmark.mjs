import scenesCatalog from '../../data/benchmarks/scenes.json' with { type: 'json' };
import esp32S3Profile from '../../data/benchmarks/esp32-s3.json' with { type: 'json' };
import esp32C3Profile from '../../data/benchmarks/esp32-c3.json' with { type: 'json' };
import hostSwProfile from '../../data/benchmarks/host-sw.json' with { type: 'json' };
import mirvmHostProfile from '../../data/benchmarks/mirvm-host.json' with { type: 'json' };

export const SCENES_CATALOG = scenesCatalog;

export const PROFILES = Object.freeze({
  'esp32-s3': esp32S3Profile,
  'esp32-c3': esp32C3Profile,
  'host-sw': hostSwProfile,
  'mirvm-host': mirvmHostProfile,
});

export const CATEGORY_TABS = Object.freeze([
  {
    id: 'composite',
    labelZh: '综合场景',
    labelEn: 'Composite UI',
    categories: ['composite'],
  },
  {
    id: 'graphics_text',
    labelZh: '图形与排版',
    labelEn: 'Graphics & Layout',
    categories: ['graphics', 'text_layout', 'extended'],
  },
  {
    id: 'core_ecs',
    labelZh: '核心引擎',
    labelEn: 'Core & ECS',
    categories: ['core_ecs'],
  },
  {
    id: 'memory_vm',
    labelZh: '存储墙与 VM',
    labelEn: 'Memory Wall & VM',
    categories: ['diagnostics', 'vm_parity'],
  },
]);

export const PHASE_KEYS = Object.freeze([
  { key: 'input', labelZh: '输入', labelEn: 'Input', color: '#8b5cf6' },
  { key: 'systems', labelZh: '系统', labelEn: 'Systems', color: '#06b6d4' },
  { key: 'layout', labelZh: '布局', labelEn: 'Layout', color: '#f59e0b' },
  { key: 'render', labelZh: '渲染', labelEn: 'Render', color: '#3b82f6' },
  { key: 'flush', labelZh: '刷屏', labelEn: 'Flush', color: '#10b981' },
  { key: 'seedPrev', labelZh: '脏区采样', labelEn: 'Seed', color: '#ec4899' },
]);

export const PILLAR_COLORS = Object.freeze({
  core_ecs: '#06b6d4',
  graphics: '#3b82f6',
  text_layout: '#f59e0b',
  real_world_ui: '#10b981',
});

const SPEC_BY_ID = new Map(
  (scenesCatalog.benchmarks || []).map((bench) => [bench.id, bench]),
);

export function getProfile(profileId) {
  return PROFILES[profileId] || null;
}

export function getSpec(benchId) {
  return SPEC_BY_ID.get(benchId) || null;
}

export function getTierMeta(tierId) {
  return scenesCatalog.tiers?.[tierId] || null;
}

export function getDefaultLayer(profile, preferredLayerId = '') {
  if (!profile || !Array.isArray(profile.layers) || profile.layers.length === 0) {
    return null;
  }
  if (preferredLayerId) {
    const exact = profile.layers.find((l) => l.id === preferredLayerId);
    if (exact) return exact;
  }
  const primary = profile.layers.find((l) => l.isPrimary);
  return primary || profile.layers[profile.layers.length - 1];
}

/**
 * Returns the first layer in the profile that shares the exact same viewport tier
 * as `activeLayer`. Never returns a layer from a different viewport tier.
 */
export function getBaselineLayer(profile, activeLayer) {
  if (!profile || !activeLayer || !Array.isArray(profile.layers)) return null;
  const firstSameTier = profile.layers.find((l) => l.tier === activeLayer.tier);
  if (!firstSameTier || firstSameTier.id === activeLayer.id) return null;
  return firstSameTier;
}

export function expectedGoldenHash(spec, tierId, quadAaMode = 'std-sdf') {
  const tierInfo = spec?.tiers?.[tierId];
  if (!tierInfo) return null;
  if (quadAaMode === 'nostd-2x2' && tierInfo.goldenFbHashNoStd) {
    return tierInfo.goldenFbHashNoStd;
  }
  return tierInfo.goldenFbHash || null;
}

export function computePhaseSegments(phasesUs) {
  if (!phasesUs) return [];
  const total = PHASE_KEYS.reduce((acc, p) => acc + Math.max(0, Number(phasesUs[p.key] || 0)), 0);
  if (total <= 0) return [];
  return PHASE_KEYS.map((p) => {
    const us = Math.max(0, Number(phasesUs[p.key] || 0));
    return {
      ...p,
      us,
      pct: (us / total) * 100,
    };
  }).filter((seg) => seg.us > 0);
}

export function buildRowsForLayer(profile, layer, tabId = 'all') {
  if (!profile || !layer || !Array.isArray(layer.results)) return [];
  const baseline = getBaselineLayer(profile, layer);
  const baselineById = new Map((baseline?.results || []).map((r) => [r.id, r]));
  const scoreItemById = new Map((layer.scorecard?.items || []).map((it) => [it.id, it]));
  const tab = CATEGORY_TABS.find((t) => t.id === tabId);
  const allowedCategories = tab ? new Set(tab.categories) : null;

  return layer.results
    .filter((res) => !allowedCategories || allowedCategories.has(res.category))
    .map((res) => {
      const spec = getSpec(res.id);
      const tierInfo = spec?.tiers?.[layer.tier] || {};
      const baseRes = baselineById.get(res.id) || null;
      const baseAvgUs = baseRes?.timing?.avgUs ?? null;
      const avgUs = Number(res.timing?.avgUs || 0);
      const speedup =
        baseAvgUs !== null && baseAvgUs > 0 && avgUs > 0 ? baseAvgUs / avgUs : null;
      const expectedHash = spec?.visual
        ? expectedGoldenHash(spec, layer.tier, layer.quadAaMode)
        : null;
      const hashVerified = !spec?.visual || (expectedHash !== null && res.fbHash === expectedHash);
      const scoreItem = scoreItemById.get(res.id) || null;

      return {
        id: res.id,
        category: res.category,
        tier: layer.tier,
        spec,
        result: res,
        scoreItem,
        baselineAvgUs: baseAvgUs,
        speedup,
        png: tierInfo.png || null,
        dirtyRects: res.dirty?.rects?.length ? res.dirty.rects : tierInfo.dirtyRects || [],
        expectedHash,
        hashVerified,
        phaseSegments: computePhaseSegments(res.phasesUs),
        snippet: spec?.snippet || '',
        sourceFile: spec?.sourceFile || '',
      };
    });
}

/**
 * Tier-honest multi-profile comparison builder.
 * - `nativeCards`: each profile's primary layer scorecard (with its own tier badge).
 * - `commonTier`: highest-priority viewport tier present in EVERY compared profile,
 *   guaranteeing apples-to-apples identical resolution & workload comparison.
 */
export function buildSameTierCompare(profileIds) {
  const profiles = profileIds.map((id) => getProfile(id)).filter((p) => p && p.kind === 'device-profile');
  const nativeCards = profiles.map((profile) => {
    const primary = getDefaultLayer(profile);
    return {
      profileId: profile.profileId,
      titleEn: profile.titleEn,
      titleZh: profile.titleZh,
      chip: profile.chip,
      hardware: profile.hardware || {},
      layer: primary,
      tierMeta: primary ? getTierMeta(primary.tier) : null,
    };
  });

  if (profiles.length < 2) {
    return { nativeCards, commonTier: null, commonLayers: [], compareRows: [] };
  }

  // Pick the richest viewport tier shared by all compared profiles (`embedded` > `compact` > `rich`).
  const preference = ['embedded', 'compact', 'rich'];
  let commonTier = null;
  for (const tier of preference) {
    if (profiles.every((p) => (p.layers || []).some((l) => l.tier === tier))) {
      commonTier = tier;
      break;
    }
  }

  if (!commonTier) {
    return { nativeCards, commonTier: null, commonLayers: [], compareRows: [] };
  }

  // Pick each profile's best (primary if matching tier, else last) layer on `commonTier`.
  const commonLayers = profiles.map((profile) => {
    const matching = (profile.layers || []).filter((l) => l.tier === commonTier);
    const chosen = matching.find((l) => l.isPrimary) || matching[matching.length - 1];
    return {
      profileId: profile.profileId,
      titleEn: profile.titleEn,
      titleZh: profile.titleZh,
      chip: profile.chip,
      layer: chosen,
      byId: new Map((chosen?.results || []).map((r) => [r.id, r])),
    };
  });

  const firstIds = (commonLayers[0]?.layer?.results || []).map((r) => r.id);
  const compareRows = firstIds
    .filter((id) => commonLayers.every((cl) => cl.byId.has(id)))
    .map((id) => {
      const spec = getSpec(id);
      const entries = commonLayers.map((cl) => ({
        profileId: cl.profileId,
        result: cl.byId.get(id),
      }));
      const aUs = entries[0]?.result?.timing?.avgUs || 0;
      const bUs = entries[1]?.result?.timing?.avgUs || 0;
      const ratio = aUs > 0 && bUs > 0 ? bUs / aUs : null;
      return {
        id,
        category: spec?.category || entries[0]?.result?.category || '',
        spec,
        entries,
        ratio,
      };
    });

  return {
    nativeCards,
    commonTier,
    commonTierMeta: getTierMeta(commonTier),
    commonLayers,
    compareRows,
  };
}

export function buildMirvmSections(profile) {
  if (!profile || profile.kind !== 'mirvm-host' || !Array.isArray(profile.sections)) {
    return [];
  }
  return profile.sections.map((section) => ({
    id: section.id,
    title: section.title,
    rows: (section.rows || []).map((row) => ({
      ...row,
      zeroAlloc: typeof row.notes === 'string' && row.notes.includes('0 allocs'),
      trapSafe:
        typeof row.notes === 'string' &&
        (row.notes.toLowerCase().includes('trap') || row.notes.toLowerCase().includes('recover')),
    })),
  }));
}

export function formatUs(us) {
  const n = Number(us);
  if (!Number.isFinite(n)) return '—';
  if (n >= 100000) return `${(n / 1000).toFixed(1)} ms`;
  if (n >= 10000) return `${(n / 1000).toFixed(2)} ms`;
  if (n >= 1000) return `${(n / 1000).toFixed(2)} ms`;
  if (n >= 100) return `${n.toFixed(0)} µs`;
  if (n >= 10) return `${n.toFixed(1)} µs`;
  return `${n.toFixed(2)} µs`;
}

export function formatNs(ns) {
  const n = Number(ns);
  if (!Number.isFinite(n)) return '—';
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)} ms`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)} µs`;
  return `${n.toFixed(0)} ns`;
}

export function formatFps(fps) {
  const n = Number(fps);
  if (!Number.isFinite(n) || n <= 0) return '—';
  if (n >= 1000) return `${(n / 1000).toFixed(1)}k FPS`;
  if (n >= 100) return `${n.toFixed(0)} FPS`;
  return `${n.toFixed(1)} FPS`;
}

export function formatThroughput(tp) {
  if (!tp || !Number.isFinite(Number(tp.value))) return '—';
  const val = Number(tp.value);
  const unit = tp.unit || '';
  if (unit === 'ratio') return `${val.toFixed(2)}×`;
  if (unit === 'FPS') return formatFps(val);
  if (val >= 1000) return `${val.toFixed(0)} ${unit}`;
  if (val >= 10) return `${val.toFixed(1)} ${unit}`;
  return `${val.toFixed(2)} ${unit}`;
}

export function formatSpeedup(speedup) {
  if (!Number.isFinite(Number(speedup)) || Number(speedup) <= 0) return null;
  const s = Number(speedup);
  const pct = (s - 1) * 100;
  if (Math.abs(pct) < 0.4) return '≈ 1.00×';
  return `${s.toFixed(2)}× (${pct >= 0 ? '+' : ''}${pct.toFixed(0)}%)`;
}

export function formatOpsPerSec(ops) {
  const n = Number(ops);
  if (!Number.isFinite(n) || n <= 0) return '—';
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(2)}M/s`;
  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k/s`;
  return `${n.toFixed(0)}/s`;
}
