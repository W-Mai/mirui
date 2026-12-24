export const TIER_ORDER = Object.freeze(['compact', 'embedded', 'rich']);

export const TIER_SHORT_PREFIX = Object.freeze({
  compact: 'C',
  embedded: 'E',
  rich: 'R',
});

export const TIER_DESCRIPTIONS = Object.freeze({
  compact: {
    zh: '128×128 · RGB565Swapped · 小屏 / 片上 SRAM 档',
    en: '128×128 · RGB565Swapped · Compact / On-Chip SRAM Tier',
    shortZh: '128×128 小屏 / SRAM',
    shortEn: '128×128 Compact / SRAM',
  },
  embedded: {
    zh: '360×360 · RGB565Swapped · 259 KiB 中屏嵌入式档',
    en: '360×360 · RGB565Swapped · 259 KiB Mid-Size Embedded Tier',
    shortZh: '360×360 中屏嵌入式',
    shortEn: '360×360 Embedded',
  },
  rich: {
    zh: '800×480 · RGBA8888 · 大屏 / 桌面与 Linux 档',
    en: '800×480 · RGBA8888 · Large Display / Desktop & Linux Tier',
    shortZh: '800×480 大屏 / 桌面',
    shortEn: '800×480 Rich / Desktop',
  },
});

export const CATEGORY_TABS = Object.freeze([
  {
    id: 'composite',
    labelZh: '综合应用 UI',
    labelEn: 'Composite UI',
    descZh: '真实仪表盘、表盘与多页弹窗综合场景（决定实际视觉流畅度）',
    descEn: 'Real-world cockpit, vector dial, and multi-tab modal scenes',
    categories: ['composite'],
  },
  {
    id: 'graphics_text',
    labelZh: '图形与排版',
    labelEn: 'Graphics & Layout',
    descZh: '矩形填充、直线、圆弧、矢量路径、贴图旋转、文本折行、字形、Flexbox 与滚动',
    descEn: 'Rects, AA lines, arcs, AET paths, image blit/rotate, text reflow, glyphs, Flexbox, scroll',
    categories: ['graphics', 'text_layout', 'extended'],
  },
  {
    id: 'core_ecs',
    labelZh: '核心与 ECS',
    labelEn: 'Core & ECS',
    descZh: '脱离渲染纯测 ECS 查询、生命周期、响应式图与动画事件管线（全档固定规模）',
    descEn: 'Render-free ECS queries, entity churn, reactive diamond DAG, springs & events (fixed scale)',
    categories: ['core_ecs'],
  },
  {
    id: 'memory_vm',
    labelZh: '存储墙与 VM',
    labelEn: 'Memory Wall & VM',
    descZh: '片上/片外内存带宽诊断与 Native vs mirvm 字节码同源对比',
    descEn: 'On-chip vs external RAM bandwidth wall and same-source Native vs mirvm parity',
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

export const SUBMETRIC_META = Object.freeze({
  ns_per_entity: { zh: '单实体处理耗时', en: 'Per-Entity Time' },
  ns_per_node: { zh: '单节点传播耗时', en: 'Per-Node Propagation' },
  us_per_step: { zh: '单步执行耗时', en: 'Step Time' },
  dirty_px: { zh: '平均脏区像素', en: 'Avg Dirty Pixels' },
  us_per_glyph: { zh: '单字形渲染耗时', en: 'Per-Glyph Render' },
  us_per_node: { zh: '单节点布局耗时', en: 'Per-Node Layout' },
  idle_us: { zh: '0px 空转帧底噪', en: '0px Idle Frame Floor' },
  hittest_us: { zh: '全树指针命中耗时', en: 'Full-Tree Hit-Test' },
  p99_us: { zh: 'P99 尾延迟（弹窗峰值）', en: 'P99 Tail Latency (Modal)' },
  native_avg_us: { zh: '原生 Rust 平均帧耗时', en: 'Native Rust Avg Frame' },
  vm_avg_us: { zh: 'mirvm 字节码平均帧耗时', en: 'mirvm Bytecode Avg Frame' },
  vm_vs_native: { zh: 'VM / 原生耗时比', en: 'VM / Native Ratio' },
  bytecode_bytes: { zh: '预校验字节码体积', en: 'Verified Bytecode Size' },
  sram_fill_solid: { zh: 'SRAM 纯色填充', en: 'SRAM Solid Fill' },
  sram_copy_blit: { zh: 'SRAM 位块拷贝', en: 'SRAM Copy Blit' },
  sram_blend_alpha: { zh: 'SRAM 恒定 Alpha 混合', en: 'SRAM Const-Alpha Blend' },
  sram_blend_cov4: { zh: 'SRAM 4-bit 字形覆盖混合', en: 'SRAM 4-bit Glyph Blend' },
  ext_fill_solid: { zh: '外置内存纯色填充', en: 'External RAM Solid Fill' },
  ext_copy_blit: { zh: '外置内存位块拷贝', en: 'External RAM Copy Blit' },
  ext_blend_alpha: { zh: '外置内存恒定 Alpha 混合', en: 'External RAM Alpha Blend' },
  ext_blend_cov4: { zh: '外置内存 4-bit 字形混合', en: 'External RAM 4-bit Glyph' },
  simd_sram_fill: { zh: 'SIMD · SRAM 纯色填充', en: 'SIMD · SRAM Solid Fill' },
  simd_sram_blend: { zh: 'SIMD · SRAM Alpha 混合', en: 'SIMD · SRAM Alpha Blend' },
  simd_ext_fill: { zh: 'SIMD · 外置内存填充', en: 'SIMD · External RAM Fill' },
  simd_ext_blend: { zh: 'SIMD · 外置内存混合', en: 'SIMD · External RAM Blend' },
});

export const BENCH_SHORT_META = Object.freeze({
  scene_orbit_cockpit: { zh: '仪表卡片 · 波形脏区', en: 'Cards · Waveform Dirty' },
  scene_chrono_dial: { zh: '60 刻度 · SDF 指针', en: '60 Ticks · SDF Dial' },
  scene_media_console: { zh: '列表 · 弹窗尾延迟', en: 'List · Modal P99' },
  scene_glass_3d_stage: { zh: '毛玻璃 · 3D 展台', en: 'Glass · 3D Stage' },
  cap_rect_fill_blend: { zh: '纯色 · 混合 · 圆角', en: 'Fill · Alpha · Border' },
  cap_lines_polylines: { zh: '抗锯齿直线 · 折线', en: 'AA Lines · Polyline' },
  cap_arcs_circles: { zh: '解析圆弧 · 刻度环', en: 'Analytic Arcs · Rings' },
  cap_vector_paths: { zh: '贝塞尔 · AET 扫线', en: 'Bezier · AET Raster' },
  cap_image_blit: { zh: '1:1 · 九宫格 · I4', en: '1:1 · 9-Slice · I4' },
  cap_image_rotate_scale: { zh: '2D 旋转 · 缩放采样', en: '2D Rotate · Scale' },
  cap_transform_3d: { zh: '3D 透视投影', en: '3D Projective' },
  cap_text_layout: { zh: '动态折行 · 缓存', en: 'Reflow · Cache' },
  cap_glyph_render: { zh: '4-bit 位图 · SDF', en: '4-bit · SDF Glyphs' },
  cap_flex_relayout: { zh: '5 层 Flexbox 重排', en: '5-Level Flexbox' },
  cap_dirty_and_hit_floor: { zh: '局部脏区 · 命中', en: 'Dirty Prune · Hit' },
  cap_scroll_lazylist: { zh: '列表滚动 · 复用', en: 'Scroll · Pool Reuse' },
  cap_offscreen_effects: { zh: '离屏模糊 · 投影', en: 'Blur · Drop Shadow' },
  core_ecs_iter_mutate: { zh: '多组件迭代变更', en: 'Query Iterate', icon: 'grid' },
  core_ecs_spawn_despawn: { zh: '实体创建销毁周转', en: 'Spawn / Despawn', icon: 'nodes' },
  core_reactive_graph: { zh: '响应式依赖图传播', en: 'Diamond DAG', icon: 'dag' },
  core_event_and_anim: { zh: '64 路弹簧 · 事件', en: 'Springs · Events', icon: 'pulse' },
  diag_memory_wall: { zh: '片上 / 外置 / SIMD', en: 'SRAM · Ext · SIMD', icon: 'memory' },
  vm_parity_vector_paths: { zh: '矢量路径字节码对照', en: 'Vector VM Parity' },
  vm_parity_orbit_cockpit: { zh: '座舱中控字节码对照', en: 'Cockpit VM Parity' },
});

export function getBenchmarkTag(id, isZh) {
  const meta = BENCH_SHORT_META[id];
  if (!meta) return '';
  return isZh ? meta.zh : meta.en;
}

export function getBenchmarkIcon(id) {
  return BENCH_SHORT_META[id]?.icon || 'grid';
}

export const HW_KEY_LABELS = Object.freeze({
  cpu: { zh: '处理器', en: 'CPU' },
  ram: { zh: '内存', en: 'RAM' },
  flash: { zh: '闪存', en: 'Flash' },
  format: { zh: '像素格式', en: 'Format' },
  framebuffer: { zh: '帧缓冲', en: 'Framebuffer' },
  arch: { zh: '架构', en: 'Arch' },
  os: { zh: '系统', en: 'OS' },
  renderer: { zh: '渲染器', en: 'Renderer' },
  buildProfile: { zh: '构建档', en: 'Profile' },
});

export function inferFamily(profile) {
  if (typeof profile?.family === 'string' && profile.family.trim()) {
    return profile.family.trim().toLowerCase();
  }
  const id = String(profile?.profileId || profile?.chip || '').toLowerCase();
  if (id.startsWith('esp32') || id.startsWith('esp')) return 'esp32';
  if (id.startsWith('host')) return 'host';
  if (id.startsWith('stm32') || id.startsWith('rp2') || id.startsWith('nrf') || id.startsWith('imxrt')) {
    return 'cortex-m';
  }
  if (id.startsWith('linux') || id.startsWith('nuttx')) return 'linux-rtos';
  return id.split('-')[0] || 'other';
}

/**
 * Dynamically builds an immutable benchmark registry from any list of JSON documents
 * discovered in `docs/data/benchmarks/*.json`. Adding a new device JSON file requires
 * zero code changes here or in any overview markdown page.
 */
export function createBenchmarkRegistry(rawDocs) {
  let catalog = null;
  const profilesById = new Map();
  const deviceProfiles = [];

  for (const doc of rawDocs || []) {
    if (!doc || typeof doc !== 'object') continue;
    if (Array.isArray(doc.benchmarks) && doc.tiers && doc.pillars) {
      catalog = doc;
      continue;
    }
    if (doc.kind === 'device-profile' && doc.profileId) {
      const normalized = {
        ...doc,
        family: inferFamily(doc),
      };
      profilesById.set(normalized.profileId, normalized);
      deviceProfiles.push(normalized);
      continue;
    }
    if (doc.kind === 'mirvm-host' && doc.profileId) {
      profilesById.set(doc.profileId, doc);
    }
  }

  deviceProfiles.sort((a, b) => a.profileId.localeCompare(b.profileId));
  const specById = new Map((catalog?.benchmarks || []).map((bench) => [bench.id, bench]));

  return Object.freeze({
    catalog: catalog || { schemaVersion: 1, scoreVersion: 1, miruiVersion: '', tiers: {}, pillars: [], benchmarks: [] },
    profilesById,
    deviceProfiles: Object.freeze(deviceProfiles),
    specById,
  });
}

export function getProfile(registry, profileId) {
  return registry?.profilesById?.get(profileId) || null;
}

export function getSpec(registry, benchId) {
  return registry?.specById?.get(benchId) || null;
}

export function getTierMeta(registry, tierId) {
  return registry?.catalog?.tiers?.[tierId] || null;
}

export function getSubmetricLabel(key, isZh = true) {
  const meta = SUBMETRIC_META[key];
  if (!meta) return key;
  return isZh ? meta.zh : meta.en;
}

export function getHwKeyLabel(key, isZh = true) {
  const meta = HW_KEY_LABELS[key];
  if (!meta) return key;
  return isZh ? meta.zh : meta.en;
}

export function formatTierScore(score, tierId) {
  if (!Number.isFinite(Number(score))) return '—';
  const prefix = TIER_SHORT_PREFIX[tierId];
  return prefix ? `${prefix}-${Math.round(Number(score))}` : `${Math.round(Number(score))}`;
}

export function formatBytes(bytes) {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n < 0) return '—';
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)} MiB`;
  if (n >= 100 * 1024) return `${(n / 1024).toFixed(0)} KiB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${Math.round(n)} B`;
}

export function computeCpuLoad(avgUs) {
  const us = Number(avgUs);
  if (!Number.isFinite(us) || us <= 0) {
    return { pct30: null, pct60: null, tone30: 'neutral', tone60: 'neutral' };
  }
  const pct30 = (us / 33333.3333) * 100;
  const pct60 = (us / 16666.6667) * 100;
  const tone = (p) => (p <= 70 ? 'ok' : p <= 100.5 ? 'warn' : 'over');
  return { pct30, pct60, tone30: tone(pct30), tone60: tone(pct60) };
}

export function formatCpuPct(pct) {
  const n = Number(pct);
  if (!Number.isFinite(n) || n < 0) return '—';
  if (n < 0.5) return '<1%';
  if (n >= 100) return `${Math.round(n)}%`;
  return `${n.toFixed(0)}%`;
}

export function formatAllocRate(allocs) {
  const n = Number(allocs);
  if (!Number.isFinite(n) || n < 0) return '—';
  if (n < 0.005) return '0/f';
  if (n < 10) return `${n.toFixed(2)}/f`;
  return `${n.toFixed(1)}/f`;
}

/**
 * Summarizes a layer's static ELF memory footprint, runtime heap peaks, zero-alloc compliance,
 * and composite UI target-FPS CPU budget load (`@30 FPS` / `@60 FPS`).
 */
export function summarizeLayerResources(layer, baselineLayer = null) {
  const fp = layer?.memoryFootprint || null;
  const baseFp = baselineLayer?.memoryFootprint || null;
  const results = Array.isArray(layer?.results) ? layer.results : [];

  const composite = results.filter(
    (r) =>
      r.id === 'scene_orbit_cockpit' ||
      r.id === 'scene_chrono_dial' ||
      r.id === 'scene_media_console',
  );
  const avgCompositeUs =
    composite.length > 0
      ? composite.reduce((acc, r) => acc + Number(r.timing?.avgUs || 0), 0) / composite.length
      : null;
  const compositeCpu = computeCpuLoad(avgCompositeUs);

  let measuredMemCount = 0;
  let zeroAllocCount = 0;
  let maxPeakInternal = Number(fp?.peakInternalHeapBytes || 0);
  let maxPeakExternal = Number(fp?.peakExternalHeapBytes || 0);
  for (const r of results) {
    if (r.memory) {
      measuredMemCount += 1;
      if (Number(r.memory.steadyAllocsPerFrame || 0) < 0.005) {
        zeroAllocCount += 1;
      }
      maxPeakInternal = Math.max(maxPeakInternal, Number(r.memory.peakInternalBytes || 0));
      maxPeakExternal = Math.max(maxPeakExternal, Number(r.memory.peakExternalBytes || 0));
    }
  }

  const fastCodeRamBytes = fp?.fastCodeRamBytes ?? null;
  const baseFastCode = baseFp?.fastCodeRamBytes ?? null;
  const deltaFastCodeRamBytes =
    fastCodeRamBytes !== null && baseFastCode !== null ? fastCodeRamBytes - baseFastCode : null;

  const flashBytes = fp?.flashBytes ?? null;
  const baseFlash = baseFp?.flashBytes ?? null;
  const deltaFlashBytes =
    flashBytes !== null && baseFlash !== null ? flashBytes - baseFlash : null;

  const staticDataRamBytes = fp?.staticDataRamBytes ?? null;
  const onChipUsedBytes =
    fastCodeRamBytes !== null || staticDataRamBytes !== null || maxPeakInternal > 0
      ? Number(fastCodeRamBytes || 0) + Number(staticDataRamBytes || 0) + maxPeakInternal
      : null;

  return {
    hasMemoryData: Boolean(fp || measuredMemCount > 0),
    flashBytes,
    flashLimitBytes: fp?.flashLimitBytes ?? null,
    deltaFlashBytes,
    fastCodeRamBytes,
    fastCodeRamLabel: fp?.fastCodeRamLabel || 'IRAM',
    deltaFastCodeRamBytes,
    staticDataRamBytes,
    staticDataRamLabel: fp?.staticDataRamLabel || 'SRAM',
    stackHeadroomBytes: fp?.stackHeadroomBytes ?? null,
    internalRamLimitBytes: fp?.internalRamLimitBytes ?? null,
    externalRamLimitBytes: fp?.externalRamLimitBytes ?? null,
    externalRamLabel: fp?.externalRamLabel || 'PSRAM',
    framebufferBytes: fp?.framebufferBytes ?? null,
    framebufferLocation: fp?.framebufferLocation || null,
    peakInternalHeapBytes: maxPeakInternal > 0 ? maxPeakInternal : null,
    peakExternalHeapBytes: maxPeakExternal > 0 ? maxPeakExternal : null,
    compositePeakInternalHeapBytes: fp?.compositePeakInternalHeapBytes ?? null,
    compositePeakExternalHeapBytes: fp?.compositePeakExternalHeapBytes ?? null,
    onChipUsedBytes,
    measuredMemCount,
    zeroAllocCount,
    cpu30Pct: compositeCpu.pct30,
    cpu60Pct: compositeCpu.pct60,
    cpu30Tone: compositeCpu.tone30,
    cpu60Tone: compositeCpu.tone60,
    cpuMhz: layer?.deviceMeta?.cpuMhz ?? null,
  };
}

export function getLayerQualityMode(layer) {
  return layer?.qualityMode === 'crisp' ? 'crisp' : 'standard';
}

/**
 * Picks a device profile's single OPTIMAL (highest-score) layer for a given viewport tier
 * and rendering quality mode (`standard` | `crisp`).
 * Standard mode strictly excludes Crisp layers so `mirui Score v1` comparisons remain apples-to-apples.
 */
export function getBestLayerForTier(profile, tierId, qualityMode = 'standard') {
  if (!profile || !Array.isArray(profile.layers)) return null;
  const targetMode = qualityMode === 'crisp' ? 'crisp' : 'standard';
  const matching = profile.layers.filter(
    (l) => l.tier === tierId && getLayerQualityMode(l) === targetMode,
  );
  if (matching.length === 0) return null;
  return matching.reduce((best, cur) => {
    const bestScore = Number(best.scorecard?.totalScore || 0);
    const curScore = Number(cur.scorecard?.totalScore || 0);
    return curScore >= bestScore ? cur : best;
  }, matching[0]);
}

/**
 * Dynamically resolves which device profiles belong in an overview table.
 * - `family`: optional filter (e.g. "esp32", "cortex-m"); empty includes all families.
 * - `includeHost`: whether to include reference host profiles (`family === "host"`).
 * - `explicitIds`: optional comma-separated or array subset if a page wants a custom pick.
 */
export function resolveOverviewProfiles(
  registry,
  { family = '', includeHost = false, explicitIds = null } = {},
) {
  const all = registry?.deviceProfiles || [];
  if (Array.isArray(explicitIds) && explicitIds.length > 0) {
    return explicitIds
      .map((id) => getProfile(registry, id))
      .filter((p) => p && p.kind === 'device-profile');
  }
  const fam = String(family || '').trim().toLowerCase();
  return all.filter((p) => {
    if (fam) return p.family === fam;
    if (!includeHost && p.family === 'host') return false;
    return true;
  });
}

/**
 * Group a single device profile's layers cleanly by viewport tier so screen resolution
 * selection is never mixed with optimization steps in one flat button bar.
 */
export function groupLayersByTier(registry, profile) {
  if (!profile || !Array.isArray(profile.layers)) return [];
  const byTier = new Map();
  for (const layer of profile.layers) {
    if (!byTier.has(layer.tier)) byTier.set(layer.tier, []);
    byTier.get(layer.tier).push(layer);
  }
  const primaryTier = profile.primaryTier || profile.layers.find((l) => l.isPrimary)?.tier;
  const orderedTiers = [...byTier.keys()].sort((a, b) => {
    if (a === primaryTier) return -1;
    if (b === primaryTier) return 1;
    return TIER_ORDER.indexOf(a) - TIER_ORDER.indexOf(b);
  });

  return orderedTiers.map((tier) => {
    const rawLayers = byTier.get(tier);
    // Keep Standard tuning steps first in recorded order, then Crisp preset(s).
    const layers = [
      ...rawLayers.filter((l) => getLayerQualityMode(l) !== 'crisp'),
      ...rawLayers.filter((l) => getLayerQualityMode(l) === 'crisp'),
    ];
    const baseline = layers.find((l) => getLayerQualityMode(l) === 'standard') || layers[0] || null;
    const defaultLayer =
      getBestLayerForTier(profile, tier, 'standard') ||
      getBestLayerForTier(profile, tier, 'crisp') ||
      layers[layers.length - 1];
    const maxScore = Math.max(1, ...layers.map((l) => Number(l.scorecard?.totalScore || 0)));
    return {
      tier,
      meta: getTierMeta(registry, tier),
      desc: TIER_DESCRIPTIONS[tier] || null,
      isPrimaryTier: tier === primaryTier,
      baseline,
      defaultLayer,
      maxScore,
      layers: layers.map((layer, index) => {
        const baseScore = Number(baseline?.scorecard?.totalScore || 0);
        const curScore = Number(layer.scorecard?.totalScore || 0);
        const isBaseline = baseline ? layer.id === baseline.id : index === 0;
        const deltaPct =
          !isBaseline && baseScore > 0 && curScore > 0
            ? ((curScore - baseScore) / baseScore) * 100
            : null;
        return {
          ...layer,
          stepIndex: index + 1,
          isBaseline,
          isCrisp: getLayerQualityMode(layer) === 'crisp',
          deltaPct,
          barPct: Math.min(100, Math.max(12, (curScore / maxScore) * 100)),
        };
      }),
    };
  });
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

export function getBaselineLayer(profile, activeLayer) {
  if (!profile || !activeLayer || !Array.isArray(profile.layers)) return null;
  const firstSameTier =
    profile.layers.find(
      (l) => l.tier === activeLayer.tier && getLayerQualityMode(l) === 'standard',
    ) || profile.layers.find((l) => l.tier === activeLayer.tier);
  if (!firstSameTier || firstSameTier.id === activeLayer.id) return null;
  return firstSameTier;
}

export function expectedGoldenHash(
  spec,
  tierId,
  quadAaMode = 'std-sdf',
  qualityMode = 'standard',
) {
  const tierInfo = spec?.tiers?.[tierId];
  if (!tierInfo) return null;
  if (qualityMode === 'crisp') {
    if (quadAaMode === 'none' && tierInfo.goldenFbHashCrispNoQuadAa) {
      return tierInfo.goldenFbHashCrispNoQuadAa;
    }
    return tierInfo.goldenFbHashCrisp || tierInfo.goldenFbHash || null;
  }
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

export function buildMemoryWallMatrix(submetrics) {
  if (!Array.isArray(submetrics) || submetrics.length === 0) return null;
  const byKey = new Map(submetrics.map((m) => [m.label, Number(m.value)]));
  if (!byKey.has('sram_fill_solid')) return null;

  const hasExt = byKey.has('ext_fill_solid');
  const hasSimd = byKey.has('simd_sram_fill') || byKey.has('simd_ext_fill');

  const ops = [
    {
      id: 'fill_solid',
      labelZh: '纯色填充 (fill_solid)',
      labelEn: 'Solid Fill (fill_solid)',
      sram: byKey.get('sram_fill_solid') ?? null,
      sramSimd: byKey.get('simd_sram_fill') ?? null,
      ext: byKey.get('ext_fill_solid') ?? null,
      extSimd: byKey.get('simd_ext_fill') ?? null,
    },
    {
      id: 'copy_blit',
      labelZh: '位块拷贝 (copy_blit)',
      labelEn: 'Copy Blit (copy_blit)',
      sram: byKey.get('sram_copy_blit') ?? null,
      sramSimd: null,
      ext: byKey.get('ext_copy_blit') ?? null,
      extSimd: null,
    },
    {
      id: 'blend_alpha',
      labelZh: '恒定 Alpha 混合',
      labelEn: 'Const-Alpha Blend',
      sram: byKey.get('sram_blend_alpha') ?? null,
      sramSimd: byKey.get('simd_sram_blend') ?? null,
      ext: byKey.get('ext_blend_alpha') ?? null,
      extSimd: byKey.get('simd_ext_blend') ?? null,
    },
    {
      id: 'blend_cov4',
      labelZh: '4-bit 字形覆盖混合',
      labelEn: '4-bit Glyph Coverage',
      sram: byKey.get('sram_blend_cov4') ?? null,
      sramSimd: null,
      ext: byKey.get('ext_blend_cov4') ?? null,
      extSimd: null,
    },
  ].map((row) => ({
    ...row,
    sramSimdGain: row.sram && row.sramSimd ? row.sramSimd / row.sram : null,
    extSimdGain: row.ext && row.extSimd ? row.extSimd / row.ext : null,
    wallRatio: row.sram && row.ext ? row.sram / row.ext : null,
  }));

  return { hasExt, hasSimd, rows: ops };
}

export function buildRowsForLayer(registry, profile, layer, tabId = 'all') {
  if (!profile || !layer || !Array.isArray(layer.results)) return [];
  const baseline = getBaselineLayer(profile, layer);
  const baselineById = new Map((baseline?.results || []).map((r) => [r.id, r]));
  const scoreItemById = new Map((layer.scorecard?.items || []).map((it) => [it.id, it]));
  const tab = tabId === 'all' ? null : CATEGORY_TABS.find((t) => t.id === tabId);
  const allowedCategories = tab ? new Set(tab.categories) : null;

  return layer.results
    .filter((res) => !allowedCategories || allowedCategories.has(res.category))
    .map((res) => {
      const spec = getSpec(registry, res.id);
      const tierInfo = spec?.tiers?.[layer.tier] || {};
      const baseRes = baselineById.get(res.id) || null;
      const baseAvgUs = baseRes?.timing?.avgUs ?? null;
      const avgUs = Number(res.timing?.avgUs || 0);
      const speedup =
        baseAvgUs !== null && baseAvgUs > 0 && avgUs > 0 ? baseAvgUs / avgUs : null;
      const qualityMode = getLayerQualityMode(layer);
      const expectedHash = spec?.visual
        ? expectedGoldenHash(spec, layer.tier, layer.quadAaMode, qualityMode)
        : null;
      const hashVerified = !spec?.visual || (expectedHash !== null && res.fbHash === expectedHash);
      const scoreItem = scoreItemById.get(res.id) || null;
      const memoryWall = res.id === 'diag_memory_wall' ? buildMemoryWallMatrix(res.submetrics) : null;
      const pngStandard = tierInfo.png || null;
      const pngCrisp = tierInfo.pngCrisp || null;

      const cpuLoad = computeCpuLoad(avgUs);
      const cpuMhz = Number(layer?.deviceMeta?.cpuMhz || 0);
      const dirtyPx = Number(res.dirty?.avgPx || 0);
      const renderUs = Number(res.phasesUs?.render || 0);
      const cyclesPerPx =
        cpuMhz > 0 && dirtyPx > 0 && renderUs > 0 ? (renderUs * cpuMhz) / dirtyPx : null;

      return {
        id: res.id,
        category: res.category,
        tier: layer.tier,
        qualityMode,
        spec,
        result: res,
        scoreItem,
        baselineAvgUs: baseAvgUs,
        baselineFps: baseRes?.timing?.fps ?? null,
        speedup,
        cpuLoad,
        cyclesPerPx,
        memory: res.memory || null,
        png: qualityMode === 'crisp' && pngCrisp ? pngCrisp : pngStandard,
        pngStandard,
        pngCrisp,
        dirtyRects: res.dirty?.rects?.length ? res.dirty.rects : tierInfo.dirtyRects || [],
        expectedHash,
        hashVerified,
        phaseSegments: computePhaseSegments(res.phasesUs),
        memoryWall,
        snippet: spec?.snippet || '',
        sourceFile: spec?.sourceFile || '',
      };
    });
}

export function buildSectionedRows(registry, profile, layer, tabId = 'all') {
  const allRows = buildRowsForLayer(registry, profile, layer, 'all');
  const sections = CATEGORY_TABS.map((tab) => {
    const allowed = new Set(tab.categories);
    const items = allRows.filter((r) => allowed.has(r.category));
    return { ...tab, count: items.length, items };
  }).filter((sec) => sec.count > 0);

  const visibleSections =
    tabId === 'all' ? sections : sections.filter((sec) => sec.id === tabId);

  return { totalCount: allRows.length, sections, visibleSections };
}

/**
 * Dynamic, N-device, optimal-only tier leaderboard.
 * - Auto-discovers any number of devices (1..N) from the registry.
 * - Always selects each device's BEST (optimal) tuned layer on `activeTier`.
 * - Ranks devices descending by `totalScore` on `activeTier`.
 * - Works identically whether there are 1, 2, 5, or 20 devices—zero 2-device assumptions.
 */
export function buildTierLeaderboard(
  registry,
  {
    family = '',
    includeHost = false,
    explicitIds = null,
    selectedTier = '',
    qualityMode = 'standard',
  } = {},
) {
  const profiles = resolveOverviewProfiles(registry, { family, includeHost, explicitIds });
  const hasHostProfile =
    !family &&
    !(Array.isArray(explicitIds) && explicitIds.length > 0) &&
    (registry?.deviceProfiles || []).some((p) => p.family === 'host');
  const hasCrispMode = profiles.some((p) =>
    (p.layers || []).some((l) => getLayerQualityMode(l) === 'crisp'),
  );
  const activeQualityMode = qualityMode === 'crisp' && hasCrispMode ? 'crisp' : 'standard';

  const tierStats = TIER_ORDER.map((tier) => {
    const supported = profiles.filter((p) =>
      Boolean(getBestLayerForTier(p, tier, activeQualityMode)),
    );
    return {
      tier,
      meta: getTierMeta(registry, tier),
      desc: TIER_DESCRIPTIONS[tier] || null,
      supportedCount: supported.length,
      totalDevices: profiles.length,
      isCommon: supported.length === profiles.length && profiles.length > 0,
    };
  }).filter((t) => t.supportedCount > 0);

  // Pick the tier supported by the most devices (breaking ties by TIER_ORDER).
  const mostCovered = [...tierStats].sort((a, b) => b.supportedCount - a.supportedCount)[0];
  const defaultTier = mostCovered?.tier || tierStats[0]?.tier || 'compact';
  const activeTier = tierStats.some((t) => t.tier === selectedTier)
    ? selectedTier
    : defaultTier;

  const entries = profiles.map((profile) => {
    const standardLayer = getBestLayerForTier(profile, activeTier, 'standard');
    const crispLayer = getBestLayerForTier(profile, activeTier, 'crisp');
    const bestLayer = activeQualityMode === 'crisp' ? crispLayer : standardLayer;
    const standardScore = Number(standardLayer?.scorecard?.totalScore || 0);
    const crispScore = Number(crispLayer?.scorecard?.totalScore || 0);
    const crispDeltaPct =
      standardScore > 0 && crispScore > 0
        ? ((crispScore - standardScore) / standardScore) * 100
        : null;
    return {
      profileId: profile.profileId,
      family: profile.family,
      chip: profile.chip,
      titleEn: profile.titleEn,
      titleZh: profile.titleZh,
      hardware: profile.hardware || {},
      supported: Boolean(bestLayer),
      layer: bestLayer,
      score: Number(bestLayer?.scorecard?.totalScore || 0),
      stability: Number(bestLayer?.scorecard?.stability || 0),
      standardScore: standardScore || null,
      crispScore: crispScore || null,
      crispDeltaPct,
      resources: summarizeLayerResources(bestLayer),
      byId: new Map((bestLayer?.results || []).map((r) => [r.id, r])),
    };
  });

  // Sort active devices descending by optimal score on `activeTier`.
  const activeEntries = entries
    .filter((e) => e.supported)
    .sort((a, b) => b.score - a.score || a.profileId.localeCompare(b.profileId));

  const missingEntries = entries.filter((e) => !e.supported);
  const maxScore = Math.max(1000, ...activeEntries.map((e) => e.score));
  const leaderScore = Math.max(1, activeEntries[0]?.score || 1);

  const pillars = (registry?.catalog?.pillars || []).map((p) => {
    const bars = activeEntries.map((e) => {
      const found = (e.layer?.scorecard?.pillars || []).find((item) => item.id === p.id);
      return {
        profileId: e.profileId,
        chip: e.chip,
        score: found?.score ?? 0,
        stability: found?.stability ?? 0,
      };
    });
    const maxPillar = Math.max(1000, ...bars.map((b) => b.score));
    return {
      ...p,
      color: PILLAR_COLORS[p.id] || '#3b82f6',
      bars: bars.map((b) => ({
        ...b,
        pct: Math.min(100, Math.max(3, (b.score / maxPillar) * 100)),
      })),
    };
  });

  const compositeIds = ['scene_orbit_cockpit', 'scene_chrono_dial', 'scene_media_console'];
  const compositeBars = compositeIds
    .filter((id) => activeEntries.some((e) => e.byId.has(id)))
    .map((id) => {
      const spec = getSpec(registry, id);
      const bars = activeEntries.map((e) => {
        const res = e.byId.get(id);
        return {
          profileId: e.profileId,
          chip: e.chip,
          fps: Number(res?.timing?.fps || 0),
          avgUs: Number(res?.timing?.avgUs || 0),
          p99Us: Number(res?.timing?.p99Us || 0),
        };
      });
      const maxFps = Math.max(60, ...bars.map((b) => b.fps));
      const tierInfo = spec?.tiers?.[activeTier] || {};
      const pngStandard = tierInfo.png || null;
      const pngCrisp = tierInfo.pngCrisp || null;
      return {
        id,
        spec,
        png: activeQualityMode === 'crisp' && pngCrisp ? pngCrisp : pngStandard,
        maxFps,
        line30Pct: (30 / maxFps) * 100,
        line60Pct: (60 / maxFps) * 100,
        bars: bars.map((b) => ({
          ...b,
          pct: Math.min(100, Math.max(3, (b.fps / maxFps) * 100)),
        })),
      };
    });

  // Collect union of all benchmark IDs in catalog order across all active devices in this tier.
  const catalogOrder = (registry?.catalog?.benchmarks || []).map((b) => b.id);
  const presentIds = new Set();
  for (const e of activeEntries) {
    for (const id of e.byId.keys()) presentIds.add(id);
  }
  const orderedIds = catalogOrder.filter((id) => presentIds.has(id));

  const rows = orderedIds.map((id) => {
    const spec = getSpec(registry, id);
    const rawCells = activeEntries.map((e) => {
      const res = e.byId.get(id) || null;
      return {
        profileId: e.profileId,
        chip: e.chip,
        result: res,
        avgUs: res ? Number(res.timing?.avgUs || 0) : null,
        cpuLoad: res ? computeCpuLoad(res.timing?.avgUs) : null,
        memory: res?.memory || null,
        extLabel: e.resources?.externalRamLabel || 'PSRAM',
        intLabel: e.resources?.staticDataRamLabel || 'SRAM',
      };
    });
    const validTimes = rawCells.map((c) => c.avgUs).filter((v) => v !== null && v > 0);
    const fastestUs = validTimes.length > 0 ? Math.min(...validTimes) : null;
    const cells = rawCells.map((c) => ({
      ...c,
      isFastest:
        activeEntries.length > 1 &&
        fastestUs !== null &&
        c.avgUs !== null &&
        Math.abs(c.avgUs - fastestUs) / fastestUs < 0.005,
      vsFastest:
        fastestUs !== null && c.avgUs !== null && c.avgUs > 0 ? c.avgUs / fastestUs : null,
    }));
    const tierInfo = spec?.tiers?.[activeTier] || {};
    const pngStandard = tierInfo.png || null;
    const pngCrisp = tierInfo.pngCrisp || null;
    return {
      id,
      category: spec?.category || cells.find((c) => c.result)?.result?.category || '',
      spec,
      png: activeQualityMode === 'crisp' && pngCrisp ? pngCrisp : pngStandard,
      pngStandard,
      pngCrisp,
      dirtyRects: tierInfo.dirtyRects || [],
      snippet: spec?.snippet || '',
      sourceFile: spec?.sourceFile || '',
      cells,
    };
  });

  return {
    totalDiscoveredDevices: profiles.length,
    hasHostProfile,
    hasCrispMode,
    activeQualityMode,
    tierStats,
    activeTier,
    activeTierMeta: getTierMeta(registry, activeTier),
    activeTierDesc: TIER_DESCRIPTIONS[activeTier] || null,
    activeEntries: activeEntries.map((e, rank) => ({
      ...e,
      rank: rank + 1,
      scoreBarPct: Math.min(100, Math.max(5, (e.score / maxScore) * 100)),
      pctOfLeader: leaderScore > 0 ? (e.score / leaderScore) * 100 : 100,
    })),
    missingEntries,
    pillars,
    compositeBars,
    rows,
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
