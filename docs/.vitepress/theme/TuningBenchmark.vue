<script setup>
import { computed, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { BENCHMARK_REGISTRY } from './benchmark-registry.mjs';
import {
  CATEGORY_TABS,
  PHASE_KEYS,
  PILLAR_COLORS,
  buildLadderSparkline,
  buildMirvmSections,
  buildOnChipMemoryMap,
  buildRadarGeometry,
  buildSectionedRows,
  buildTierLeaderboard,
  describeFrameBudget,
  formatAllocRate,
  formatBytes,
  formatFps,
  formatNs,
  formatOpsPerSec,
  formatSpeedup,
  formatThroughput,
  formatTierScore,
  formatUs,
  getBaselineLayer,
  getBenchmarkIcon,
  getBenchmarkTags,
  getDefaultLayer,
  getHwKeyLabel,
  getProfile,
  getSubmetricLabel,
  getTierMeta,
  groupLayersByTier,
  summarizeLayerResources,
} from './tuning-benchmark.mjs';

const props = defineProps({
  overview: { type: Boolean, default: false },
  family: { type: String, default: '' },
  compare: { type: String, default: '' },
  profile: { type: String, default: '' },
  defaultLayer: { type: String, default: '' },
  defaultTab: { type: String, default: 'all' },
});

const { lang } = useData();
const isZh = computed(() => !String(lang.value || '').toLowerCase().startsWith('en'));
const t = (zh, en) => (isZh.value ? zh : en);

const catalog = BENCHMARK_REGISTRY.catalog;
const isOverviewMode = computed(() => props.overview || Boolean(props.compare && props.compare.trim()));
const activeProfile = computed(() => (props.profile ? getProfile(BENCHMARK_REGISTRY, props.profile) : null));
const isMirvmMode = computed(() => activeProfile.value?.kind === 'mirvm-host');

// Fixed clockwise 4-axis order for capability radar charts.
const RADAR_AXIS_ORDER = ['real_world_ui', 'graphics', 'text_layout', 'core_ecs'];
const radarAxes = computed(() => {
  const byId = new Map((catalog.pillars || []).map((p) => [p.id, p]));
  return RADAR_AXIS_ORDER.map((id) => {
    const p = byId.get(id);
    if (!p) return null;
    const shortMap = {
      real_world_ui: isZh.value ? '综合 UI' : 'UI Apps',
      graphics: isZh.value ? '图形光栅' : 'Graphics',
      text_layout: isZh.value ? '排版布局' : 'Layout',
      core_ecs: isZh.value ? '核心 ECS' : 'Core ECS',
    };
    return {
      id: p.id,
      label: isZh.value ? p.labelZh : p.labelEn,
      shortLabel: shortMap[p.id] || (isZh.value ? p.labelZh : p.labelEn),
      weight: p.weight,
      color: PILLAR_COLORS[p.id] || '#3452ff',
    };
  }).filter(Boolean);
});

const DEVICE_COLORS = ['#3452ff', '#10b981', '#f59e0b', '#8b5cf6', '#ec4899', '#06b6d4', '#f97316', '#84cc16'];
const deviceColor = (idx) => DEVICE_COLORS[idx % DEVICE_COLORS.length];

const isFrameBudgetItem = (category) =>
  category !== 'core_ecs' && category !== 'diagnostics';

const getMemoryTokens = (mem, intLabel = 'SRAM', extLabel = 'PSRAM') => {
  if (!mem) return [];
  const toks = [];
  if (mem.peakInternalBytes > 0) toks.push({ k: intLabel, v: formatBytesShort(mem.peakInternalBytes) });
  if (mem.peakExternalBytes > 0) toks.push({ k: extLabel, v: formatBytesShort(mem.peakExternalBytes) });
  if (!toks.length && mem.peakTotalBytes > 0) toks.push({ k: 'RAM', v: formatBytesShort(mem.peakTotalBytes) });
  return toks;
};

const formatBytesShort = (bytes) => {
  const n = Number(bytes);
  if (!Number.isFinite(n) || n < 0) return '—';
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)}M`;
  if (n >= 100 * 1024) return `${(n / 1024).toFixed(0)}K`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)}K`;
  return `${Math.round(n)}B`;
};

const shortTierTitle = (label, fallback) => {
  const raw = String(label || fallback || '');
  return raw.replace(/\s*\([^)]*\)\s*/g, '').trim() || raw;
};

const entryMemoryMap = (entry) => buildOnChipMemoryMap(entry?.resources, isZh.value);

const formatSubmetricVal = (sm) => {
  const v = Number(sm.value);
  if (!Number.isFinite(v)) return '—';
  if (sm.unit === 'µs') return formatUs(v);
  if (sm.unit === 'B' || sm.unit === 'px') return `${Math.round(v).toLocaleString()} ${sm.unit}`;
  if (sm.unit === 'x') return `${v.toFixed(2)}×`;
  if (v >= 100) return `${v.toFixed(1)} ${sm.unit}`;
  return `${v.toFixed(2)} ${sm.unit}`;
};

const formatMpix = (val) => {
  if (val === null || val === undefined || !Number.isFinite(Number(val))) return '—';
  const n = Number(val);
  return n >= 100 ? `${n.toFixed(1)}` : `${n.toFixed(2)}`;
};

const memoryWallMax = (mw) => {
  if (!mw?.rows?.length) return 1;
  let mx = 1;
  for (const r of mw.rows) {
    mx = Math.max(mx, Number(r.sram || 0), Number(r.sramSimd || 0), Number(r.ext || 0), Number(r.extSimd || 0));
  }
  return mx;
};

// ---------------------------------------------------------------------------
// Single-Device Profile State
// ---------------------------------------------------------------------------
const tierGroups = computed(() => groupLayersByTier(BENCHMARK_REGISTRY, activeProfile.value));
const selectedTierId = ref('');
const selectedLayerId = ref('');
const showBuildFlags = ref(false);

watch(
  () => [props.profile, props.defaultLayer],
  () => {
    const def = getDefaultLayer(activeProfile.value, props.defaultLayer);
    selectedTierId.value = def?.tier || tierGroups.value[0]?.tier || '';
    selectedLayerId.value = def?.id || '';
    showBuildFlags.value = false;
  },
  { immediate: true },
);

const activeTierGroup = computed(
  () => tierGroups.value.find((g) => g.tier === selectedTierId.value) || tierGroups.value[0] || null,
);

const selectTier = (tierId) => {
  selectedTierId.value = tierId;
  const grp = tierGroups.value.find((g) => g.tier === tierId);
  if (grp?.defaultLayer) {
    selectedLayerId.value = grp.defaultLayer.id;
  }
};

const activeLayer = computed(() => {
  if (!activeProfile.value || activeProfile.value.kind !== 'device-profile') return null;
  const grp = activeTierGroup.value;
  if (!grp) return getDefaultLayer(activeProfile.value, selectedLayerId.value);
  return grp.layers.find((l) => l.id === selectedLayerId.value) || grp.defaultLayer || grp.layers[0];
});

const baselineLayer = computed(() => getBaselineLayer(activeProfile.value, activeLayer.value));
const activeTierMeta = computed(() =>
  activeLayer.value ? getTierMeta(BENCHMARK_REGISTRY, activeLayer.value.tier) : null,
);
const activeResources = computed(() =>
  summarizeLayerResources(activeLayer.value, baselineLayer.value),
);
const activeCpuBudget = computed(() =>
  describeFrameBudget(activeResources.value?.avgCompositeUs, isZh.value),
);
const activeMemoryMap = computed(() =>
  buildOnChipMemoryMap(activeResources.value, isZh.value),
);

const activeScoreDeltaPct = computed(() => {
  const base = Number(baselineLayer.value?.scorecard?.totalScore || 0);
  const cur = Number(activeLayer.value?.scorecard?.totalScore || 0);
  if (!base || !cur || baselineLayer.value?.id === activeLayer.value?.id) return null;
  return ((cur - base) / base) * 100;
});

const ladderSparkline = computed(() =>
  buildLadderSparkline(activeTierGroup.value?.layers || [], { width: 320, height: 50, padX: 16, padY: 10 }),
);

const deviceRadar = computed(() => {
  if (!activeLayer.value) return null;
  const toValues = (layer) => {
    const out = {};
    for (const p of layer?.scorecard?.pillars || []) out[p.id] = p.score;
    return out;
  };
  const series = [];
  if (baselineLayer.value) {
    series.push({
      id: 'baseline',
      label: isZh.value ? '同档基线' : 'Baseline',
      color: '#94a3b8',
      dashed: true,
      values: toValues(baselineLayer.value),
    });
  }
  const isCrisp = activeLayer.value.qualityMode === 'crisp';
  series.push({
    id: activeLayer.value.id,
    label: isZh.value ? activeLayer.value.labelZh : activeLayer.value.labelEn,
    color: isCrisp ? '#f59e0b' : '#3452ff',
    dashed: false,
    values: toValues(activeLayer.value),
  });
  return buildRadarGeometry(series, radarAxes.value, { cx: 92, cy: 74, radius: 46, rings: 3 });
});

const activeTab = ref(props.defaultTab || 'all');
const displayMode = ref('fps'); // 'fps' | 'latency' | 'resource'
const percentileMode = ref('avg'); // 'avg' | 'p95' | 'p99'
const expandedIds = ref(new Set());
const showDirtyOverlay = ref(true);
const copiedId = ref('');
const copiedFlags = ref(false);

const sectioned = computed(() =>
  buildSectionedRows(BENCHMARK_REGISTRY, activeProfile.value, activeLayer.value, activeTab.value),
);

const baselinePillarById = computed(() => {
  const map = new Map();
  for (const p of baselineLayer.value?.scorecard?.pillars || []) {
    map.set(p.id, p);
  }
  return map;
});

const pillarDeltaPct = (pillar) => {
  const base = baselinePillarById.value.get(pillar.id);
  if (!base || !base.score) return null;
  return ((pillar.score - base.score) / base.score) * 100;
};

const toggleExpand = (id) => {
  const next = new Set(expandedIds.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  expandedIds.value = next;
};

const copyText = async (text, onDone) => {
  if (!text || typeof navigator === 'undefined' || !navigator.clipboard) return;
  try {
    await navigator.clipboard.writeText(text);
    onDone();
  } catch {
    // Ignore clipboard rejection in restricted contexts.
  }
};

const copySnippet = (row) => {
  copyText(row.snippet, () => {
    copiedId.value = row.id;
    setTimeout(() => {
      if (copiedId.value === row.id) copiedId.value = '';
    }, 1500);
  });
};

const copyBuildFlags = () => {
  copyText(activeLayer.value?.buildFlags, () => {
    copiedFlags.value = true;
    setTimeout(() => {
      copiedFlags.value = false;
    }, 1500);
  });
};

const rowBudget = (row) => describeFrameBudget(row.result?.timing?.avgUs, isZh.value);

const rowLatencyText = (row) => {
  const tm = row.result?.timing;
  if (!tm) return '—';
  if (percentileMode.value === 'p95') return formatUs(tm.p95Us);
  if (percentileMode.value === 'p99') return formatUs(tm.p99Us);
  return formatUs(tm.avgUs);
};

const rowPrimaryMetric = (row) => {
  if (displayMode.value === 'latency') return rowLatencyText(row);
  if (displayMode.value === 'resource') {
    if (isFrameBudgetItem(row.category)) {
      return rowBudget(row).compact;
    }
    if (row.memory) return formatBytes(row.memory.peakTotalBytes);
    return formatUs(row.result?.timing?.avgUs);
  }
  if (row.category === 'vm_parity' || row.category === 'diagnostics' || row.category === 'core_ecs') {
    return formatThroughput(row.result?.throughput);
  }
  return formatFps(row.result?.timing?.fps);
};

const rowPrimaryTone = (row) => {
  if (displayMode.value !== 'resource' || !isFrameBudgetItem(row.category)) return '';
  return `tone-${rowBudget(row).tone}`;
};

const rowSecondaryMetric = (row) => {
  const tm = row.result?.timing;
  if (!tm) return '';
  if (displayMode.value === 'latency') {
    if (row.category === 'vm_parity' || row.category === 'diagnostics' || row.category === 'core_ecs') {
      return formatThroughput(row.result?.throughput);
    }
    return formatFps(tm.fps);
  }
  return formatUs(tm.avgUs);
};

// ---------------------------------------------------------------------------
// Dynamic N-Device Overview Leaderboard State
// ---------------------------------------------------------------------------
const explicitIds = computed(() => {
  const list = String(props.compare || '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
  return list.length ? list : null;
});

const overviewTier = ref('');
const overviewTab = ref('all');
const overviewDisplay = ref('fps'); // 'fps' | 'latency' | 'resource'
const overviewQuality = ref('standard'); // 'standard' | 'crisp'
const previewCompareMode = ref(''); // '' (follow active) | 'standard' | 'crisp'
const includeHostRef = ref(false);
const overviewExpandedIds = ref(new Set());

const toggleOverviewExpand = (id) => {
  const next = new Set(overviewExpandedIds.value);
  if (next.has(id)) next.delete(id);
  else next.add(id);
  overviewExpandedIds.value = next;
};

const board = computed(() =>
  buildTierLeaderboard(BENCHMARK_REGISTRY, {
    family: props.family,
    includeHost: includeHostRef.value,
    explicitIds: explicitIds.value,
    selectedTier: overviewTier.value,
    qualityMode: overviewQuality.value,
  }),
);

const overviewRadar = computed(() => {
  const series = (board.value.activeEntries || []).map((entry, idx) => {
    const values = {};
    for (const p of entry.layer?.scorecard?.pillars || []) {
      values[p.id] = p.score;
    }
    return {
      id: entry.profileId,
      label: entry.chip.toUpperCase(),
      color: deviceColor(idx),
      dashed: false,
      values,
    };
  });
  return buildRadarGeometry(series, radarAxes.value, { cx: 132, cy: 92, radius: 58, rings: 4 });
});

const entryBudget = (entry) => describeFrameBudget(entry.resources?.avgCompositeUs, isZh.value);
const cellBudget = (cell) => describeFrameBudget(cell.result?.timing?.avgUs, isZh.value);

const effectivePreviewPng = (row, defaultMode = 'standard') => {
  const mode = previewCompareMode.value || defaultMode;
  if (mode === 'crisp' && row.pngCrisp) return row.pngCrisp;
  if (mode === 'standard' && row.pngStandard) return row.pngStandard;
  return row.png;
};

const togglePreviewCompare = (defaultMode) => {
  const cur = previewCompareMode.value || defaultMode;
  previewCompareMode.value = cur === 'crisp' ? 'standard' : 'crisp';
};

watch(
  () => [props.family, props.compare],
  () => {
    overviewTier.value = '';
  },
  { immediate: true },
);

const overviewSectioned = computed(() => {
  const allRows = board.value.rows || [];
  const sections = CATEGORY_TABS.map((tab) => {
    const allowed = new Set(tab.categories);
    const items = allRows.filter((r) => allowed.has(r.category));
    return { ...tab, count: items.length, items };
  }).filter((sec) => sec.count > 0);
  const visible =
    overviewTab.value === 'all' ? sections : sections.filter((s) => s.id === overviewTab.value);
  return { totalCount: allRows.length, sections, visible };
});

// Relative bar percent for a cell vs the fastest device in the same row (higher = faster).
const cellSpeedBarPct = (cell) => {
  if (!cell?.vsFastest || cell.vsFastest <= 0) return 0;
  return Math.min(100, Math.max(8, (1 / cell.vsFastest) * 100));
};

// ---------------------------------------------------------------------------
// mirvm-host 9-Dimension Suite State
// ---------------------------------------------------------------------------
const mirvmSections = computed(() => buildMirvmSections(activeProfile.value));
const activeMirvmSection = ref('all');
const visibleMirvmSections = computed(() => {
  if (activeMirvmSection.value === 'all') return mirvmSections.value;
  return mirvmSections.value.filter((s) => s.id === activeMirvmSection.value);
});
</script>

<template>
  <!-- =================================================================== -->
  <!-- MODE 1: Dynamic N-Device Optimal-State Hardware Cockpit             -->
  <!-- =================================================================== -->
  <div v-if="isOverviewMode" class="mb-shell">
    <!-- Instrument Header Bar -->
    <div class="mb-head">
      <div class="mb-head-id">
        <span class="mb-iris-dot" aria-hidden="true" />
        <div class="mb-head-titles">
          <div class="mb-title-row">
            <h3 class="mb-title">
              {{
                family
                  ? t(`${family.toUpperCase()} 性能总览`, `${family.toUpperCase()} Performance Overview`)
                  : t('跨设备性能总览', 'Cross-Device Performance Overview')
              }}
            </h3>
            <span class="mb-meta-pill">v{{ catalog.miruiVersion }}</span>
            <span class="mb-meta-pill">
              {{ t(`${board.totalDiscoveredDevices} 台设备`, `${board.totalDiscoveredDevices} devices`) }}
            </span>
            <span class="mb-meta-pill ok" :title="t('所有可视化场景通过 64-bit 帧缓冲哈希逐像素校验', 'Every visual scene verified bit-exact by 64-bit framebuffer hash')">
              <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
                <path d="M8 1.8L13.2 4V7.8C13.2 11.1 10.9 13.5 8 14.4C5.1 13.5 2.8 11.1 2.8 7.8V4L8 1.8Z" stroke-linejoin="round" />
                <path d="M5.7 8.1L7.3 9.7L10.5 6.4" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              FNV-64
            </span>
          </div>
        </div>
      </div>

      <div class="mb-head-controls">
        <div v-if="board.hasCrispMode" class="mb-seg mb-quality-seg">
          <button
            type="button"
            :class="{ active: board.activeQualityMode === 'standard' }"
            @click="overviewQuality = 'standard'; previewCompareMode = ''"
          >
            {{ t('标准画质', 'Standard') }}
          </button>
          <button
            type="button"
            class="is-crisp"
            :class="{ active: board.activeQualityMode === 'crisp' }"
            @click="overviewQuality = 'crisp'; previewCompareMode = ''"
          >
            <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
              <path d="M9.2 1.8L3.6 9H8L6.8 14.2L12.4 7H8L9.2 1.8Z" stroke-linejoin="round" />
            </svg>
            {{ t('精锐实战', 'Crisp') }}
          </button>
        </div>

        <button
          v-if="board.hasHostProfile"
          type="button"
          class="mb-chip-btn"
          :class="{ active: includeHostRef }"
          @click="includeHostRef = !includeHostRef"
        >
          {{ includeHostRef ? t('隐藏宿主机', 'Hide Host') : t('+ 宿主机参考', '+ Host SW') }}
        </button>

        <span class="mb-ruler-pill" :title="t('1,000 分 = 全场景稳跑 60 FPS 参考线', '1,000 pts = steady 60 FPS reference')">
          1,000 = 60 FPS
        </span>
      </div>
    </div>

    <!-- Flush Viewport Tier Tabs -->
    <div class="mb-tier-bar">
      <button
        v-for="ts in board.tierStats"
        :key="ts.tier"
        type="button"
        class="mb-tier-btn"
        :class="{ active: board.activeTier === ts.tier }"
        @click="overviewTier = ts.tier"
      >
        <span class="mb-tier-name">{{ shortTierTitle(ts.meta?.label, ts.tier) }}</span>
        <span class="mb-tier-res">{{ ts.meta?.width }}×{{ ts.meta?.height }}</span>
        <span class="mb-tier-count" :class="ts.isCommon ? 'ok' : 'info'">
          {{ ts.supportedCount }}/{{ ts.totalDevices }}
        </span>
      </button>
      <span v-if="board.activeTierDesc" class="mb-tier-desc">
        {{ isZh ? board.activeTierDesc.shortZh : board.activeTierDesc.shortEn }}
      </span>
    </div>

    <!-- Compact Missing-Tier Notice -->
    <div v-if="board.missingEntries.length" class="mb-notice-strip">
      <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
        <circle cx="8" cy="8" r="6" />
        <path d="M8 7.2V11M8 5.1V5.2" stroke-linecap="round" />
      </svg>
      <span>
        {{
          t(
            `${board.missingEntries.map(e => e.chip.toUpperCase()).join('、')} 未收录 ${board.activeTierMeta?.label} 档位，切换上方其他分辨率档可查看完整对比。`,
            `${board.missingEntries.map(e => e.chip.toUpperCase()).join(', ')} has no ${board.activeTierMeta?.label} profile; switch tiers above for full comparison.`
          )
        }}
      </span>
    </div>

    <!-- 2-Column Cockpit Deck: Balanced Left (Scores + Composite FPS) & Right (Radar + SRAM Maps) -->
    <div class="mb-cockpit">
      <!-- Left Column: Dual-Layer Score Leaderboard + Composite UI Real-World FPS -->
      <div class="mb-pane mb-pane-split">
        <div class="mb-subpane">
          <div class="mb-pane-head">
            <span class="mb-pane-label">
              <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.65" aria-hidden="true">
                <path d="M2.5 11.5A6 6 0 1 1 13.5 11.5" stroke-linecap="round" />
                <path d="M8 8.5L11.2 5.3" stroke-linecap="round" />
                <circle cx="8" cy="8.5" r="1.2" fill="currentColor" stroke="none" />
              </svg>
              {{
                board.activeQualityMode === 'crisp'
                  ? t('精锐实战排行', 'Embedded Crisp')
                  : t('最优总分排行', 'Top Score')
              }}
              <span class="mb-badge info">{{ shortTierTitle(board.activeTierMeta?.label, board.activeTier) }}</span>
            </span>
            <span class="mb-swatch-legend">
              <template v-if="board.activeQualityMode === 'crisp'">
                <span class="mb-badge crisp">1:1 A4</span>
                <span class="mb-badge">{{ t('圆弧 AA', 'AA Arcs') }}</span>
              </template>
              <template v-else>
                <span><i class="mb-swatch solid" />{{ t('标准最优', 'Std Best') }}</span>
                <span><i class="mb-swatch hatch" />{{ t('精锐余量', 'Crisp') }}</span>
              </template>
            </span>
          </div>

          <div class="mb-lb-list">
            <div
              v-for="(entry, idx) in board.activeEntries"
              :key="entry.profileId"
              class="mb-lb-item"
            >
              <div class="mb-lb-top">
                <div class="mb-lb-ident">
                  <span class="mb-rank">#{{ entry.rank }}</span>
                  <i class="mb-dot" :style="{ background: deviceColor(idx) }" />
                  <strong class="mb-device-name">{{ isZh ? entry.titleZh : entry.titleEn }}</strong>
                </div>

                <div class="mb-lb-scores">
                  <strong class="mb-score-val">{{ formatTierScore(entry.score, board.activeTier) }}</strong>
                  <button
                    v-if="board.activeQualityMode === 'standard' && entry.crispScore"
                    type="button"
                    class="mb-crisp-pill"
                    :title="t('点击切换到精锐实战档查看完整数据', 'Switch to Embedded Crisp mode')"
                    @click="overviewQuality = 'crisp'; previewCompareMode = ''"
                  >
                    <svg class="mb-ico-xs" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.9" aria-hidden="true">
                      <path d="M9.2 1.8L3.6 9H8L6.8 14.2L12.4 7H8L9.2 1.8Z" stroke-linejoin="round" />
                    </svg>
                    {{ formatTierScore(entry.crispScore, board.activeTier) }}
                    <span v-if="entry.crispDeltaPct !== null">+{{ entry.crispDeltaPct.toFixed(0) }}%</span>
                  </button>
                  <span
                    v-else-if="board.activeQualityMode === 'crisp' && entry.standardScore && entry.crispDeltaPct !== null"
                    class="mb-crisp-pill static"
                  >
                    +{{ entry.crispDeltaPct.toFixed(0) }}% vs {{ formatTierScore(entry.standardScore, board.activeTier) }}
                  </span>

                  <!-- Mini Stability Ring -->
                  <span
                    class="mb-stab-ring"
                    :title="t(`帧率稳定度 ${entry.stability}/100`, `Frame Stability ${entry.stability}/100`)"
                  >
                    <svg viewBox="0 0 24 24" class="mb-ring-svg" aria-hidden="true">
                      <circle cx="12" cy="12" r="9.5" class="mb-ring-bg" />
                      <circle
                        cx="12"
                        cy="12"
                        r="9.5"
                        class="mb-ring-fg"
                        pathLength="100"
                        :stroke-dasharray="`${entry.stability} 100`"
                      />
                    </svg>
                    <span>{{ entry.stability }}</span>
                  </span>
                </div>
              </div>

              <!-- Dual-Layer Score Track (Standard Solid + Crisp Hatched Extension) -->
              <div class="mb-dual-track">
                <span class="mb-track-mid" :title="t('500 = 30 FPS 参考线', '500 = 30 FPS ref')" />
                <div
                  v-if="board.activeQualityMode === 'standard' && entry.crispBarPct"
                  class="mb-dual-crisp"
                  :style="{ width: `${entry.crispBarPct}%` }"
                  :title="t(`精锐实战可达 ${formatTierScore(entry.crispScore, board.activeTier)}`, `Crisp reaches ${formatTierScore(entry.crispScore, board.activeTier)}`)"
                />
                <div
                  class="mb-dual-fill"
                  :style="{ width: `${entry.scoreBarPct}%`, background: deviceColor(idx) }"
                />
              </div>

              <!-- Compact Structured CPU Budget & Zero-Alloc Telemetry -->
              <div class="mb-tel-strip">
                <template v-if="entryBudget(entry).status !== 'none'">
                  <span class="mb-budget-pill" :title="entryBudget(entry).secondary">
                    <svg class="mb-ico-xs" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                      <rect x="4" y="4" width="8" height="8" rx="1.4" />
                      <path d="M6.5 1.8V4M9.5 1.8V4M6.5 12V14.2M9.5 12V14.2M1.8 6.5H4M1.8 9.5H4M12 6.5H14.2M12 9.5H14.2" stroke-linecap="round" />
                    </svg>
                    <span class="mb-fps-tag" :class="entryBudget(entry).tone">{{ entryBudget(entry).targetLabel }}</span>
                    <strong :class="`tone-${entryBudget(entry).tone}`">{{ entryBudget(entry).primaryValue }}</strong>
                  </span>
                  <span
                    v-if="entryBudget(entry).metrics[1]"
                    class="mb-tok"
                  >
                    <small>{{ entryBudget(entry).metrics[1].label }}</small>
                    <b :class="entryBudget(entry).metrics[1].tone === 'ok' ? 'tone-ok' : ''">{{ entryBudget(entry).metrics[1].value }}</b>
                  </span>
                </template>
                <span v-if="entry.resources?.measuredMemCount > 0" class="mb-badge ok">
                  {{ entry.resources.zeroAllocCount }}/{{ entry.resources.measuredMemCount }} 0-alloc
                </span>
              </div>
            </div>
          </div>
        </div>

        <!-- Bottom Left Sub-Pane: Composite UI Real-World FPS Bars -->
        <div class="mb-subpane">
          <div class="mb-pane-head">
            <span class="mb-pane-label">
              <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                <rect x="2" y="2.8" width="12" height="10.4" rx="1.6" />
                <path d="M5 9.5L7.2 7L9.4 8.8L11.5 6" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              {{ t('综合应用实测帧率', 'Composite UI FPS') }}
            </span>
            <span class="mb-pane-sub">{{ t('虚线 30 / 60 FPS', '30 / 60 FPS marks') }}</span>
          </div>

          <div class="mb-comp-list">
            <div v-for="cb in board.compositeBars" :key="cb.id" class="mb-comp-item">
              <img
                v-if="cb.png"
                :src="withBase(cb.png)"
                :alt="isZh ? cb.spec?.titleZh : cb.spec?.titleEn"
                class="mb-comp-thumb"
                loading="lazy"
              />
              <div class="mb-comp-body">
                <div class="mb-comp-title">{{ isZh ? cb.spec?.titleZh : cb.spec?.titleEn }}</div>
                <div class="mb-comp-bars">
                  <div v-for="(bar, idx) in cb.bars" :key="bar.profileId" class="mb-comp-row">
                    <span class="mb-comp-chip">{{ bar.chip.toUpperCase() }}</span>
                    <div class="mb-comp-track">
                      <span class="mb-guide" :style="{ left: `${cb.line30Pct}%` }" title="30 FPS" />
                      <span class="mb-guide" :style="{ left: `${cb.line60Pct}%` }" title="60 FPS" />
                      <div class="mb-comp-fill" :style="{ width: `${bar.pct}%`, background: deviceColor(idx) }" />
                    </div>
                    <strong class="mb-comp-val">
                      {{ bar.fps >= 1000 ? `${(bar.fps / 1000).toFixed(1)}k` : bar.fps.toFixed(1) }}
                    </strong>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>

      <!-- Right Column: 4-Axis SVG Capability Radar + On-Chip Hardware Memory Maps -->
      <div class="mb-pane mb-pane-split">
        <div class="mb-subpane">
          <div class="mb-pane-head">
            <span class="mb-pane-label">
              <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                <polygon points="8,1.8 14.2,8 8,14.2 1.8,8" stroke-linejoin="round" />
                <polygon points="8,4.9 11.1,8 8,11.1 4.9,8" stroke-linejoin="round" opacity="0.5" />
              </svg>
              {{ t('四维能力雷达', '4-Axis Capability Radar') }}
            </span>
            <span class="mb-pane-sub">
              {{ overviewRadar.scaleMode === 'sqrt' ? '√ ' : '' }}0–{{ overviewRadar.niceMax.toLocaleString() }}
            </span>
          </div>

          <div class="mb-radar-wrap">
            <svg viewBox="0 0 264 184" class="mb-radar-svg" role="img" :aria-label="t('四大核心维度得分雷达图', '4-axis pillar score radar chart')">
              <polygon
                v-for="ring in overviewRadar.gridPolygons"
                :key="ring.level"
                :points="ring.points"
                class="mb-radar-grid"
                :class="{ outer: ring.level === overviewRadar.gridPolygons.length }"
              />
              <line
                v-for="ax in overviewRadar.axisLines"
                :key="ax.id"
                :x1="overviewRadar.cx"
                :y1="overviewRadar.cy"
                :x2="ax.x2"
                :y2="ax.y2"
                class="mb-radar-axis"
              />
              <g v-for="poly in overviewRadar.polygons" :key="poly.id">
                <polygon
                  :points="poly.points"
                  :fill="poly.color"
                  fill-opacity="0.16"
                  :stroke="poly.color"
                  stroke-width="1.9"
                  stroke-linejoin="round"
                />
                <circle
                  v-for="v in poly.vertices"
                  :key="`${poly.id}-${v.id}`"
                  :cx="v.x"
                  :cy="v.y"
                  r="2.7"
                  :fill="poly.color"
                >
                  <title>{{ poly.label }} · {{ v.value }}</title>
                </circle>
              </g>
              <text
                v-for="ax in overviewRadar.axisLines"
                :key="`lbl-${ax.id}`"
                :x="ax.labelX"
                :y="ax.labelY"
                :text-anchor="ax.anchor"
                :dominant-baseline="ax.baseline"
                class="mb-radar-label"
              >
                {{ ax.shortLabel }}
              </text>
            </svg>

            <div class="mb-radar-legend">
              <div v-for="p in board.pillars" :key="p.id" class="mb-radar-row">
                <div class="mb-radar-row-head">
                  <span><i class="mb-sq" :style="{ background: p.color }" />{{ isZh ? p.labelZh : p.labelEn }}</span>
                  <small>{{ Math.round(p.weight * 100) }}%</small>
                </div>
                <div class="mb-radar-vals">
                  <span v-for="(bar, idx) in p.bars" :key="bar.profileId" class="mb-radar-chip">
                    <i class="mb-dot-sm" :style="{ background: deviceColor(idx) }" />
                    {{ bar.score }}
                  </span>
                </div>
              </div>
            </div>
          </div>
        </div>

        <!-- Bottom Right Sub-Pane: Cross-Device Hardware Memory Map Comparison -->
        <div class="mb-subpane">
          <div class="mb-pane-head">
            <span class="mb-pane-label">
              <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                <rect x="2" y="4" width="12" height="7" rx="1.2" />
                <path d="M4.8 11V13.2M8 11V13.2M11.2 11V13.2M5 7.5H7.2M9 7.5H11" stroke-linecap="round" />
              </svg>
              {{ t('硬件内存与资源开销对比', 'Hardware Memory Footprint') }}
            </span>
            <span class="mb-pane-sub">
              <i class="mb-sq" style="background: #8b5cf6" /> IRAM
              <i class="mb-sq" style="background: #3452ff; margin-left: 4px" /> {{ t('堆峰', 'Heap') }}
              <i class="mb-sq" style="background: #10b981; margin-left: 4px" /> {{ t('栈余', 'Stack') }}
            </span>
          </div>

          <div class="mb-ov-mem-list">
            <div v-for="(entry, idx) in board.activeEntries" :key="`mem-${entry.profileId}`" class="mb-ov-mem-item">
              <div class="mb-ov-mem-top">
                <span>
                  <i class="mb-dot-sm" :style="{ background: deviceColor(idx) }" />
                  <strong>{{ entry.chip.toUpperCase() }}</strong>
                </span>
                <span class="mb-mem-toks">
                  <span v-if="entry.resources?.fastCodeRamBytes" class="mb-tok">
                    <small>{{ entry.resources.fastCodeRamLabel }}</small>
                    <b>{{ formatBytesShort(entry.resources.fastCodeRamBytes) }}</b>
                  </span>
                  <span v-if="entry.resources?.peakInternalHeapBytes" class="mb-tok">
                    <small>{{ entry.resources.staticDataRamLabel }}</small>
                    <b>{{ formatBytesShort(entry.resources.peakInternalHeapBytes) }}</b>
                  </span>
                  <span v-if="entry.resources?.peakExternalHeapBytes" class="mb-tok">
                    <small>{{ entry.resources.externalRamLabel }}</small>
                    <b>{{ formatBytesShort(entry.resources.peakExternalHeapBytes) }}</b>
                  </span>
                  <span v-if="entry.resources?.flashBytes" class="mb-tok">
                    <small>Flash</small>
                    <b>{{ formatBytesShort(entry.resources.flashBytes) }}</b>
                  </span>
                </span>
              </div>
              <div v-if="entryMemoryMap(entry)?.sramMap" class="mb-sram-bar sm">
                <div
                  v-for="seg in entryMemoryMap(entry).sramMap.segments"
                  :key="seg.id"
                  class="mb-sram-seg"
                  :class="{ striped: seg.striped }"
                  :style="{ width: `${seg.pct}%`, background: seg.striped ? undefined : seg.color }"
                  :title="`${entry.chip.toUpperCase()} · ${seg.label}: ${formatBytes(seg.bytes)} (${seg.pct.toFixed(0)}%)`"
                />
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Flush Matrix Toolbar & Aligned N-Device Table -->
    <div v-if="overviewSectioned.totalCount" class="mb-matrix-block">
      <div class="mb-toolbar">
        <div class="mb-tabs">
          <button
            type="button"
            class="mb-tab"
            :class="{ active: overviewTab === 'all' }"
            @click="overviewTab = 'all'"
          >
            {{ t('全部', 'All') }} <span class="mb-count">{{ overviewSectioned.totalCount }}</span>
          </button>
          <button
            v-for="sec in overviewSectioned.sections"
            :key="sec.id"
            type="button"
            class="mb-tab"
            :class="{ active: overviewTab === sec.id }"
            @click="overviewTab = sec.id"
          >
            {{ isZh ? sec.labelZh : sec.labelEn }}
            <span class="mb-count">{{ sec.count }}</span>
          </button>
        </div>

        <div class="mb-seg">
          <button type="button" :class="{ active: overviewDisplay === 'fps' }" @click="overviewDisplay = 'fps'">
            {{ t('帧率 / 吞吐', 'FPS / Rate') }}
          </button>
          <button type="button" :class="{ active: overviewDisplay === 'latency' }" @click="overviewDisplay = 'latency'">
            {{ t('耗时分布', 'Latency') }}
          </button>
          <button type="button" :class="{ active: overviewDisplay === 'resource' }" @click="overviewDisplay = 'resource'">
            {{ t('资源占用', 'Resources') }}
          </button>
        </div>
      </div>

      <div class="mb-table-wrap">
        <table class="mb-table">
          <thead>
            <tr>
              <th>
                {{ t('标准基准项', 'Standard Benchmark') }}
                <span class="mb-th-hint">{{ t('点击行展开', 'Click row to inspect') }}</span>
              </th>
              <th v-for="(entry, idx) in board.activeEntries" :key="entry.profileId" class="num">
                <i class="mb-dot-sm" :style="{ background: deviceColor(idx) }" />
                {{ entry.chip.toUpperCase() }}
                <small class="mb-th-sub">{{ formatTierScore(entry.score, board.activeTier) }}</small>
              </th>
            </tr>
          </thead>
          <tbody>
            <template v-for="sec in overviewSectioned.visible" :key="sec.id">
              <tr class="mb-sec-row">
                <td :colspan="board.activeEntries.length + 1">
                  <strong>{{ isZh ? sec.labelZh : sec.labelEn }}</strong>
                  <span class="mb-sec-count">{{ sec.count }}</span>
                </td>
              </tr>
              <template v-for="row in sec.items" :key="row.id">
                <tr
                  class="mb-data-row"
                  :class="{ open: overviewExpandedIds.has(row.id) }"
                  @click="toggleOverviewExpand(row.id)"
                >
                  <td>
                    <div class="mb-item-lead">
                      <div class="mb-thumb" :class="{ wide: board.activeTier === 'rich', glyph: !row.png }">
                        <img
                          v-if="row.png"
                          :src="withBase(row.png)"
                          :alt="isZh ? row.spec?.titleZh : row.spec?.titleEn"
                          loading="lazy"
                        />
                        <svg v-else-if="getBenchmarkIcon(row.id) === 'grid'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                          <rect x="3" y="3" width="5.5" height="5.5" rx="1.2" />
                          <rect x="11.5" y="3" width="5.5" height="5.5" rx="1.2" />
                          <rect x="3" y="11.5" width="5.5" height="5.5" rx="1.2" />
                          <rect x="11.5" y="11.5" width="5.5" height="5.5" rx="1.2" />
                        </svg>
                        <svg v-else-if="getBenchmarkIcon(row.id) === 'nodes'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                          <circle cx="10" cy="4.5" r="2.2" />
                          <circle cx="5" cy="14.5" r="2.2" />
                          <circle cx="15" cy="14.5" r="2.2" />
                          <path d="M8.9 6.5L6.1 12.5M11.1 6.5L13.9 12.5" stroke-linecap="round" />
                        </svg>
                        <svg v-else-if="getBenchmarkIcon(row.id) === 'dag'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                          <path d="M10 3L16.5 10L10 17L3.5 10Z" stroke-linejoin="round" />
                          <circle cx="10" cy="10" r="1.8" fill="currentColor" stroke="none" />
                        </svg>
                        <svg v-else-if="getBenchmarkIcon(row.id) === 'pulse'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                          <path d="M2.5 10.5H5.5L7.5 5.5L10.5 15L13 8.5L14.8 10.5H17.5" stroke-linecap="round" stroke-linejoin="round" />
                        </svg>
                        <svg v-else viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                          <rect x="3.5" y="5" width="13" height="10" rx="1.5" />
                          <path d="M7 2.8V5M10 2.8V5M13 2.8V5M7 15V17.2M10 15V17.2M13 15V17.2M7 8.5H13M7 11.5H11" stroke-linecap="round" />
                        </svg>
                      </div>
                      <div class="mb-item-text">
                        <div class="mb-cell-title">{{ isZh ? row.spec?.titleZh : row.spec?.titleEn }}</div>
                        <div class="mb-tag-row">
                          <span v-for="(tag, tIdx) in getBenchmarkTags(row.id, isZh)" :key="tIdx" class="mb-micro-tag">{{ tag }}</span>
                        </div>
                      </div>
                    </div>
                  </td>

                  <td
                    v-for="(cell, cIdx) in row.cells"
                    :key="cell.profileId"
                    class="num"
                    :class="{ 'is-fastest': cell.isFastest }"
                  >
                    <template v-if="cell.result">
                      <template v-if="overviewDisplay === 'fps'">
                        <div class="mb-cell-val">
                          {{
                            row.category === 'vm_parity' || row.category === 'diagnostics' || row.category === 'core_ecs'
                              ? formatThroughput(cell.result.throughput)
                              : formatFps(cell.result.timing?.fps)
                          }}
                        </div>
                        <div class="mb-cell-sub">{{ formatUs(cell.result.timing?.avgUs) }}</div>
                        <div v-if="board.activeEntries.length > 1" class="mb-cell-meter">
                          <span :style="{ width: `${cellSpeedBarPct(cell)}%`, background: deviceColor(cIdx) }" />
                        </div>
                      </template>

                      <template v-else-if="overviewDisplay === 'latency'">
                        <div class="mb-cell-val">{{ formatUs(cell.result.timing?.avgUs) }}</div>
                        <div class="mb-cell-sub">P99 {{ formatUs(cell.result.timing?.p99Us) }}</div>
                        <div v-if="cell.whisker" class="mb-mini-whisker" :title="`P50 ${formatUs(cell.result.timing?.p50Us)} · P99 ${formatUs(cell.result.timing?.p99Us)}`">
                          <span
                            class="mb-mw-range"
                            :style="{ left: `${cell.whisker.p50Pct}%`, width: `${Math.max(4, cell.whisker.p99Pct - cell.whisker.p50Pct)}%` }"
                          />
                          <span class="mb-mw-dot" :style="{ left: `${cell.whisker.avgPct}%` }" />
                        </div>
                      </template>

                      <template v-else>
                        <div class="mb-cell-val mb-budget-inline right">
                          <template v-if="isFrameBudgetItem(row.category)">
                            <span class="mb-fps-tag" :class="cellBudget(cell).tone">{{ cellBudget(cell).targetLabel }}</span>
                            <strong :class="`tone-${cellBudget(cell).tone}`">{{ cellBudget(cell).primaryValue }}</strong>
                          </template>
                          <template v-else-if="cell.memory">
                            {{ formatBytes(cell.memory.peakTotalBytes) }}
                          </template>
                          <template v-else>{{ formatUs(cell.result.timing?.avgUs) }}</template>
                        </div>
                        <div class="mb-cell-sub mb-mem-toks right">
                          <template v-if="cell.memory">
                            <span
                              v-for="tk in getMemoryTokens(cell.memory, cell.intLabel, cell.extLabel)"
                              :key="tk.k"
                              class="mb-tok"
                            >
                              <small>{{ tk.k }}</small><b>{{ tk.v }}</b>
                            </span>
                            <span class="mb-tok" :class="{ 'tone-ok': cell.memory.steadyAllocsPerFrame < 0.005 }">
                              <b>{{ formatAllocRate(cell.memory.steadyAllocsPerFrame) }}</b>
                            </span>
                          </template>
                          <template v-else>{{ formatUs(cell.result.timing?.avgUs) }}</template>
                        </div>
                      </template>
                    </template>
                    <template v-else>—</template>
                  </td>
                </tr>

                <!-- Expandable Overview Drawer -->
                <tr v-if="overviewExpandedIds.has(row.id)" class="mb-drawer-tr">
                  <td :colspan="board.activeEntries.length + 1">
                    <div class="mb-ov-drawer" :class="{ 'no-visual': !row.png }">
                      <div v-if="row.png && board.activeTierMeta" class="mb-preview-col">
                        <div class="mb-preview-head">
                          <span class="mb-preview-cap">
                            {{ board.activeTierMeta.width }}×{{ board.activeTierMeta.height }}
                          </span>
                          <div class="mb-preview-actions">
                            <button
                              v-if="row.pngCrisp && row.pngStandard"
                              type="button"
                              class="mb-micro-btn"
                              :class="{ active: (previewCompareMode || board.activeQualityMode) === 'crisp' }"
                              @click.stop="togglePreviewCompare(board.activeQualityMode)"
                            >
                              {{ (previewCompareMode || board.activeQualityMode) === 'crisp' ? t('精锐图', 'Crisp') : t('标准图', 'Std') }}
                            </button>
                            <button
                              v-if="row.dirtyRects.length"
                              type="button"
                              class="mb-micro-btn dirty"
                              :class="{ active: showDirtyOverlay }"
                              @click.stop="showDirtyOverlay = !showDirtyOverlay"
                            >
                              {{ showDirtyOverlay ? t('隐藏脏区', 'Hide Dirty') : t('脏区框', 'Dirty') }}
                            </button>
                          </div>
                        </div>
                        <div class="mb-preview-stage">
                          <img
                            :src="withBase(effectivePreviewPng(row, board.activeQualityMode))"
                            :alt="isZh ? row.spec?.titleZh : row.spec?.titleEn"
                            class="mb-preview-img"
                          />
                          <svg
                            v-if="showDirtyOverlay && row.dirtyRects.length"
                            class="mb-dirty-svg"
                            :viewBox="`0 0 ${board.activeTierMeta.width} ${board.activeTierMeta.height}`"
                            preserveAspectRatio="none"
                          >
                            <rect
                              v-for="(r, idx) in row.dirtyRects"
                              :key="idx"
                              :x="r[0]"
                              :y="r[1]"
                              :width="r[2]"
                              :height="r[3]"
                              fill="rgba(255, 107, 107, 0.14)"
                              stroke="#ff6b6b"
                              stroke-width="1.5"
                              stroke-dasharray="3 2"
                              vector-effect="non-scaling-stroke"
                            />
                          </svg>
                        </div>
                      </div>

                      <div class="mb-ov-drawer-body">
                        <div class="mb-drawer-desc">
                          {{ isZh ? row.spec?.summaryZh : row.spec?.summaryEn }}
                        </div>
                        <div class="mb-ov-chips">
                          <div v-for="(cell, cIdx) in row.cells" :key="cell.profileId" class="mb-ov-chip">
                            <div class="mb-ov-chip-head">
                              <span><i class="mb-dot-sm" :style="{ background: deviceColor(cIdx) }" />{{ cell.chip.toUpperCase() }}</span>
                              <span v-if="cell.result && isFrameBudgetItem(row.category)" class="mb-budget-inline">
                                <span class="mb-fps-tag" :class="cellBudget(cell).tone">{{ cellBudget(cell).targetLabel }}</span>
                                <strong :class="`tone-${cellBudget(cell).tone}`">{{ cellBudget(cell).primaryValue }}</strong>
                              </span>
                            </div>
                            <div v-if="cell.result" class="mb-mem-toks">
                              <span class="mb-tok"><small>Avg</small><b>{{ formatUs(cell.result.timing?.avgUs) }}</b></span>
                              <span class="mb-tok"><small>P99</small><b>{{ formatUs(cell.result.timing?.p99Us) }}</b></span>
                              <template v-if="cell.memory">
                                <span
                                  v-for="tk in getMemoryTokens(cell.memory, cell.intLabel, cell.extLabel)"
                                  :key="tk.k"
                                  class="mb-tok"
                                >
                                  <small>{{ tk.k }}</small><b>{{ tk.v }}</b>
                                </span>
                                <span class="mb-tok" :class="{ 'tone-ok': cell.memory.steadyAllocsPerFrame < 0.005 }">
                                  <b>{{ formatAllocRate(cell.memory.steadyAllocsPerFrame) }}</b>
                                </span>
                              </template>
                            </div>
                            <div v-else class="mb-ov-chip-nums">—</div>
                          </div>
                        </div>
                      </div>
                    </div>
                  </td>
                </tr>
              </template>
            </template>
          </tbody>
        </table>
      </div>
    </div>
  </div>

  <!-- =================================================================== -->
  <!-- MODE 2: mirvm Host 9-Dimension Suite                                -->
  <!-- =================================================================== -->
  <div v-else-if="isMirvmMode && activeProfile" class="mb-shell">
    <div class="mb-head">
      <div class="mb-head-id">
        <span class="mb-iris-dot" aria-hidden="true" />
        <div class="mb-head-titles">
          <div class="mb-title-row">
            <h3 class="mb-title">
              {{ t('mirvm 9 维性能与压力基准', 'mirvm 9-Dimension Performance & Stress Suite') }}
            </h3>
            <span class="mb-meta-pill">{{ activeProfile.hostArch }}</span>
            <span class="mb-meta-pill">{{ activeProfile.hostOs }}</span>
            <span class="mb-meta-pill">v{{ activeProfile.miruiVersion }}</span>
          </div>
        </div>
      </div>
      <div class="mb-head-controls">
        <span class="mb-meta-pill ok">
          <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
            <path d="M8 1.8L13.2 4V7.8C13.2 11.1 10.9 13.5 8 14.4C5.1 13.5 2.8 11.1 2.8 7.8V4L8 1.8Z" stroke-linejoin="round" />
            <path d="M5.7 8.1L7.3 9.7L10.5 6.4" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
          {{ t('精确堆分配计数', 'Exact Alloc Tracking') }}
        </span>
      </div>
    </div>

    <div class="mb-toolbar">
      <div class="mb-tabs">
        <button
          type="button"
          class="mb-tab"
          :class="{ active: activeMirvmSection === 'all' }"
          @click="activeMirvmSection = 'all'"
        >
          {{ t('全部 9 维', 'All 9') }}
        </button>
        <button
          v-for="sec in mirvmSections"
          :key="sec.id"
          type="button"
          class="mb-tab"
          :class="{ active: activeMirvmSection === sec.id }"
          @click="activeMirvmSection = sec.id"
        >
          {{ sec.title.split(' ')[0] }}
        </button>
      </div>
    </div>

    <div class="mb-table-wrap">
      <table class="mb-table">
        <thead>
          <tr>
            <th>{{ t('测试项', 'Case') }}</th>
            <th class="num">Avg</th>
            <th class="num">P50</th>
            <th class="num">P95</th>
            <th class="num">P99</th>
            <th class="num">{{ t('吞吐', 'Ops/s') }}</th>
            <th>{{ t('备注与不变量', 'Notes & Invariants') }}</th>
          </tr>
        </thead>
        <tbody>
          <template v-for="sec in visibleMirvmSections" :key="sec.id">
            <tr class="mb-sec-row">
              <td colspan="7"><strong>{{ sec.title }}</strong></td>
            </tr>
            <tr v-for="(r, idx) in sec.rows" :key="`${sec.id}-${idx}`">
              <td><code class="mb-vm-name">{{ r.name }}</code></td>
              <td class="num"><strong>{{ formatNs(r.avgNs) }}</strong></td>
              <td class="num">{{ formatNs(r.p50Ns) }}</td>
              <td class="num">{{ formatNs(r.p95Ns) }}</td>
              <td class="num">{{ formatNs(r.p99Ns) }}</td>
              <td class="num">{{ formatOpsPerSec(r.opsPerSec) }}</td>
              <td>
                <div class="mb-vm-notes">
                  <span v-if="r.zeroAlloc" class="mb-badge ok">0 alloc</span>
                  <span v-if="r.trapSafe" class="mb-badge info">trap-safe</span>
                  <span>{{ r.notes }}</span>
                </div>
              </td>
            </tr>
          </template>
        </tbody>
      </table>
    </div>
  </div>

  <!-- =================================================================== -->
  <!-- MODE 3: Single-Chip Precision Hardware Telemetry Instrument         -->
  <!-- =================================================================== -->
  <div v-else-if="activeProfile && activeLayer && activeTierGroup" class="mb-shell">
    <!-- Compact Instrument Hero -->
    <div class="mb-hero">
      <div class="mb-hero-left">
        <div class="mb-title-row">
          <span class="mb-iris-dot" aria-hidden="true" />
          <h3 class="mb-title">{{ isZh ? activeProfile.titleZh : activeProfile.titleEn }}</h3>
          <span class="mb-meta-pill">Score v{{ catalog.scoreVersion }}</span>
          <span class="mb-meta-pill">v{{ activeProfile.miruiVersion }}</span>
        </div>

        <!-- Clean Single-Line Iconified Hardware Spec Strip -->
        <div class="mb-hw-line">
          <span v-for="(val, key) in activeProfile.hardware || {}" :key="key" class="mb-hw-token">
            <span class="mb-hw-k">{{ getHwKeyLabel(key, isZh) }}</span>
            <strong class="mb-hw-v">{{ val }}</strong>
          </span>
        </div>
      </div>

      <!-- Score Dial Cockpit -->
      <div class="mb-hero-dial">
        <div class="mb-dial-ring" :title="t(`帧率稳定度 ${activeLayer.scorecard?.stability ?? '—'}/100`, `Frame Stability ${activeLayer.scorecard?.stability ?? '—'}/100`)">
          <svg viewBox="0 0 48 48" class="mb-dial-svg" aria-hidden="true">
            <circle cx="24" cy="24" r="19" class="mb-dial-bg" />
            <circle
              cx="24"
              cy="24"
              r="19"
              class="mb-dial-fg"
              :class="{ crisp: activeLayer.qualityMode === 'crisp' }"
              pathLength="100"
              :stroke-dasharray="`${activeLayer.scorecard?.stability ?? 0} 100`"
            />
          </svg>
          <div class="mb-dial-center">
            <strong>{{ activeLayer.scorecard?.stability ?? '—' }}</strong>
            <span>{{ t('稳定', 'Stab') }}</span>
          </div>
        </div>

        <div class="mb-dial-readout">
          <div class="mb-dial-tags">
            <span class="mb-badge info">{{ activeTierMeta?.label || activeLayer.tier }}</span>
            <span v-if="activeLayer.qualityMode === 'crisp'" class="mb-badge crisp">
              ⚡ {{ t('精锐实战', 'Crisp') }}
            </span>
            <span v-if="activeScoreDeltaPct !== null && activeScoreDeltaPct > 0.5" class="mb-badge ok">
              +{{ activeScoreDeltaPct.toFixed(0) }}%
            </span>
          </div>
          <div class="mb-score-big">
            {{ formatTierScore(activeLayer.scorecard?.totalScore, activeLayer.tier) }}
          </div>
          <div class="mb-score-ruler">1,000 = 60 FPS</div>
        </div>
      </div>
    </div>

    <!-- Flush Tier Selector Strip (only when device records >1 viewport tier) -->
    <div v-if="tierGroups.length > 1" class="mb-tier-bar">
      <button
        v-for="grp in tierGroups"
        :key="grp.tier"
        type="button"
        class="mb-tier-btn"
        :class="{ active: activeTierGroup.tier === grp.tier }"
        @click="selectTier(grp.tier)"
      >
        <span class="mb-tier-name">{{ shortTierTitle(grp.meta?.label, grp.tier) }}</span>
        <span class="mb-tier-res">{{ grp.meta?.width }}×{{ grp.meta?.height }}</span>
        <span class="mb-tier-count info">
          {{ grp.layers.length > 1 ? t(`${grp.layers.length} 档`, `${grp.layers.length} steps`) : formatTierScore(grp.defaultLayer?.scorecard?.totalScore, grp.tier) }}
        </span>
      </button>
      <span v-if="activeTierGroup.desc" class="mb-tier-desc">
        {{ isZh ? activeTierGroup.desc.shortZh : activeTierGroup.desc.shortEn }}
      </span>
    </div>

    <!-- 2-Column Interactive Tuning & Live Hardware Telemetry Deck -->
    <div class="mb-device-deck" :class="{ 'single-col': activeTierGroup.layers.length <= 1 }">
      <!-- Left Column: Optimization Ladder + Progression Sparkline -->
      <div v-if="activeTierGroup.layers.length > 1" class="mb-pane mb-ladder-pane">
        <div class="mb-pane-head">
          <span class="mb-pane-label">
            <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
              <path d="M2.5 5L8 2.2L13.5 5L8 7.8L2.5 5Z" stroke-linejoin="round" />
              <path d="M2.5 8.2L8 11L13.5 8.2M2.5 11.2L8 14L13.5 11.2" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
            {{ t('调优阶梯', 'Tuning Ladder') }}
          </span>
          <span class="mb-pane-sub">
            {{ t(`基线：${activeTierGroup.baseline?.labelZh}`, `Base: ${activeTierGroup.baseline?.labelEn}`) }}
          </span>
        </div>

        <!-- Mini SVG Progression Curve -->
        <div v-if="ladderSparkline" class="mb-spark-wrap">
          <svg :viewBox="`0 0 ${ladderSparkline.width} ${ladderSparkline.height}`" class="mb-spark-svg" aria-hidden="true">
            <defs>
              <linearGradient :id="`mb-spark-grad-${activeProfile.profileId}`" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="var(--site-blue)" stop-opacity="0.22" />
                <stop offset="100%" stop-color="var(--site-blue)" stop-opacity="0.01" />
              </linearGradient>
            </defs>
            <polygon
              v-if="ladderSparkline.stdArea"
              :points="ladderSparkline.stdArea"
              :fill="`url(#mb-spark-grad-${activeProfile.profileId})`"
            />
            <polyline
              v-if="ladderSparkline.stdPoints"
              :points="ladderSparkline.stdPoints"
              class="mb-spark-line"
            />
            <line
              v-if="ladderSparkline.crispBridge"
              :x1="ladderSparkline.crispBridge.x1"
              :y1="ladderSparkline.crispBridge.y1"
              :x2="ladderSparkline.crispBridge.x2"
              :y2="ladderSparkline.crispBridge.y2"
              class="mb-spark-crisp"
            />
            <g
              v-for="node in ladderSparkline.nodes"
              :key="node.id"
              class="mb-spark-node"
              :class="{ active: activeLayer.id === node.id, crisp: node.isCrisp }"
              @click="selectedLayerId = node.id; previewCompareMode = ''"
            >
              <circle v-if="activeLayer.id === node.id" :cx="node.x" :cy="node.y" r="7" class="mb-spark-halo" />
              <circle :cx="node.x" :cy="node.y" :r="activeLayer.id === node.id ? 4 : 3" class="mb-spark-dot" />
            </g>
          </svg>
        </div>

        <!-- Interactive Step Rows -->
        <div class="mb-ladder-list">
          <button
            v-for="layer in activeTierGroup.layers"
            :key="layer.id"
            type="button"
            class="mb-step-row"
            :class="{ active: activeLayer.id === layer.id, 'is-crisp': layer.isCrisp }"
            @click="selectedLayerId = layer.id; previewCompareMode = ''"
          >
            <span class="mb-step-idx">{{ layer.isCrisp ? '⚡' : layer.stepIndex }}</span>
            <span class="mb-step-name" :title="isZh ? layer.labelZh : layer.labelEn">{{ isZh ? layer.labelZh : layer.labelEn }}</span>
            <span
              v-if="layer.memoryFootprint?.fastCodeRamBytes"
              class="mb-step-iram"
              :title="`${layer.memoryFootprint.fastCodeRamLabel || 'IRAM'} ${formatBytes(layer.memoryFootprint.fastCodeRamBytes)}`"
            >
              {{ formatBytesShort(layer.memoryFootprint.fastCodeRamBytes) }}
            </span>
            <span v-else class="mb-step-iram empty" />
            <div class="mb-step-track">
              <div class="mb-step-fill" :style="{ width: `${layer.barPct}%` }" />
            </div>
            <span class="mb-step-score">{{ formatTierScore(layer.scorecard?.totalScore, layer.tier) }}</span>
            <span class="mb-step-delta" :class="{ pos: layer.deltaPct !== null && layer.deltaPct > 0.5, crisp: layer.isCrisp }">
              {{ layer.isBaseline ? t('基线', 'Base') : `${layer.deltaPct >= 0 ? '+' : ''}${layer.deltaPct.toFixed(0)}%` }}
            </span>
          </button>
        </div>

        <!-- Concise Active Layer Note + Collapsible Build Flags -->
        <div class="mb-layer-foot">
          <div v-if="activeLayer.notesZh || activeLayer.notesEn" class="mb-layer-note">
            {{ isZh ? activeLayer.notesZh : activeLayer.notesEn }}
          </div>
          <div v-if="activeLayer.buildFlags" class="mb-flags-bar">
            <button type="button" class="mb-flags-toggle" @click="showBuildFlags = !showBuildFlags">
              <svg class="mb-ico-xs" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                <path d="M4.5 5.2L7.5 8L4.5 10.8M8.8 10.8H12" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              {{ showBuildFlags ? t('收起构建参数', 'Hide Build Flags') : t('构建参数与编译选项', 'Build Flags') }}
            </button>
            <button
              v-if="showBuildFlags"
              type="button"
              class="mb-micro-btn"
              @click="copyBuildFlags"
            >
              {{ copiedFlags ? t('已复制', 'Copied') : t('复制', 'Copy') }}
            </button>
          </div>
          <code v-if="showBuildFlags && activeLayer.buildFlags" class="mb-flags-code">
            {{ activeLayer.buildFlags }}
          </code>
        </div>
      </div>

      <!-- Right Column: Hardware Telemetry Cockpit (CPU Gauge + SRAM Map + 4-Axis Radar) -->
      <div class="mb-pane mb-tel-pane">
        <!-- Sub-Module 1: Honest Composite UI CPU Budget Semi-Gauge -->
        <div v-if="activeCpuBudget.status !== 'none'" class="mb-tel-mod mb-cpu-mod">
          <div class="mb-gauge-box">
            <svg viewBox="0 0 88 52" class="mb-gauge-svg" aria-hidden="true">
              <path
                d="M 10 46 A 34 34 0 0 1 78 46"
                class="mb-gauge-track"
                pathLength="100"
              />
              <path
                d="M 10 46 A 34 34 0 0 1 78 46"
                class="mb-gauge-fill"
                :class="`tone-${activeCpuBudget.tone}`"
                pathLength="100"
                :stroke-dasharray="`${activeCpuBudget.gaugePct} 100`"
              />
            </svg>
            <div class="mb-gauge-center">
              <strong :class="`tone-${activeCpuBudget.tone}`">{{ activeCpuBudget.gaugeValue }}</strong>
              <span>{{ activeCpuBudget.gaugeUnit }}</span>
            </div>
          </div>

          <div class="mb-cpu-info">
            <div class="mb-cpu-top">
              <span class="mb-pane-label">
                <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                  <rect x="4" y="4" width="8" height="8" rx="1.4" />
                  <path d="M6.5 1.8V4M9.5 1.8V4M6.5 12V14.2M9.5 12V14.2M1.8 6.5H4M1.8 9.5H4M12 6.5H14.2M12 9.5H14.2" stroke-linecap="round" />
                </svg>
                {{ t('综合应用 CPU 预算', 'Composite UI Frame Budget') }}
              </span>
              <span class="mb-badge" :class="activeCpuBudget.tone">{{ activeCpuBudget.badge }}</span>
            </div>
            <div class="mb-cpu-kpis">
              <div
                v-for="(m, mIdx) in activeCpuBudget.metrics"
                :key="mIdx"
                class="mb-cpu-kpi"
              >
                <strong :class="m.tone && m.tone !== 'neutral' ? `tone-${m.tone}` : ''">{{ m.value }}</strong>
                <span>{{ m.label }}</span>
              </div>
            </div>
          </div>
        </div>

        <!-- Sub-Module 2: Hardware Memory Map (Segmented On-Chip SRAM + Flash + PSRAM/FB) -->
        <div v-if="activeResources.hasMemoryData" class="mb-tel-mod">
          <template v-if="activeMemoryMap?.sramMap">
            <div class="mb-mem-head">
              <span class="mb-pane-label">
                <svg class="mb-ico" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                  <rect x="2" y="4" width="12" height="7" rx="1.2" />
                  <path d="M4.8 11V13.2M8 11V13.2M11.2 11V13.2M5 7.5H7.2M9 7.5H11" stroke-linecap="round" />
                </svg>
                {{ t(`片上 ${activeResources.staticDataRamLabel} 分布`, `On-Chip ${activeResources.staticDataRamLabel} Map`) }}
              </span>
              <span class="mb-mem-cap">
                <span
                  v-if="activeResources.deltaFastCodeRamBytes"
                  class="mb-badge info"
                  :title="t('相对同档基线的快速代码区变化', 'Fast-code RAM delta vs tier baseline')"
                >
                  {{ activeResources.fastCodeRamLabel }} {{ activeResources.deltaFastCodeRamBytes > 0 ? '+' : '-' }}{{ formatBytesShort(Math.abs(activeResources.deltaFastCodeRamBytes)) }}
                </span>
                <strong>{{ formatBytes(activeMemoryMap.sramMap.limitBytes) }}</strong>
              </span>
            </div>

            <!-- Proportional Hardware SRAM Map Bar -->
            <div class="mb-sram-bar">
              <div
                v-for="seg in activeMemoryMap.sramMap.segments"
                :key="seg.id"
                class="mb-sram-seg"
                :class="{ striped: seg.striped }"
                :style="{ width: `${seg.pct}%`, background: seg.striped ? undefined : seg.color }"
                :title="`${seg.label}: ${formatBytes(seg.bytes)} (${seg.pct.toFixed(1)}%)`"
              />
            </div>

            <div class="mb-sram-legend">
              <span
                v-for="seg in activeMemoryMap.sramMap.segments"
                :key="`leg-${seg.id}`"
                class="mb-sram-leg-item"
              >
                <i class="mb-sq" :class="{ striped: seg.striped }" :style="{ background: seg.striped ? undefined : seg.color }" />
                <span>{{ seg.label }}</span>
                <strong>{{ formatBytesShort(seg.bytes) }}</strong>
              </span>
            </div>
          </template>

          <!-- Secondary Memory Meters: Flash + External RAM / FB + Zero-Alloc -->
          <div class="mb-submem-grid">
            <div v-if="activeResources.flashBytes" class="mb-submem-box">
              <div class="mb-submem-top">
                <span>
                  <svg class="mb-ico-xs" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true">
                    <rect x="2.5" y="3" width="11" height="10" rx="1.8" />
                    <path d="M5 10.5H11" stroke-linecap="round" />
                    <circle cx="5.5" cy="6.2" r="0.9" fill="currentColor" stroke="none" />
                  </svg>
                  Flash
                </span>
                <strong>
                  {{ formatBytes(activeResources.flashBytes) }}
                  <small v-if="activeResources.flashLimitBytes">/ {{ formatBytes(activeResources.flashLimitBytes) }}</small>
                </strong>
              </div>
              <div v-if="activeMemoryMap?.flashPct !== null" class="mb-mini-bar">
                <span :style="{ width: `${activeMemoryMap.flashPct}%` }" />
              </div>
            </div>

            <div class="mb-submem-box">
              <div class="mb-submem-top">
                <span>
                  <template v-if="activeResources.peakExternalHeapBytes">
                    {{ activeResources.externalRamLabel }}
                  </template>
                  <template v-else-if="activeResources.framebufferBytes">
                    {{ t('帧缓冲', 'Framebuffer') }}
                  </template>
                  <template v-else>
                    {{ activeResources.staticDataRamLabel }}
                  </template>
                </span>
                <strong>
                  <template v-if="activeResources.peakExternalHeapBytes">
                    {{ formatBytes(activeResources.peakExternalHeapBytes) }}
                    <small v-if="activeResources.externalRamLimitBytes">/ {{ formatBytes(activeResources.externalRamLimitBytes) }}</small>
                  </template>
                  <template v-else-if="activeResources.framebufferBytes">
                    {{ formatBytes(activeResources.framebufferBytes) }}
                    <small v-if="activeResources.framebufferLocation">@ {{ activeResources.framebufferLocation }}</small>
                  </template>
                  <template v-else-if="activeResources.peakInternalHeapBytes">
                    {{ formatBytes(activeResources.peakInternalHeapBytes) }}
                  </template>
                  <template v-else>—</template>
                </strong>
              </div>
              <div class="mb-submem-foot">
                <span v-if="activeResources.peakExternalHeapBytes && activeResources.framebufferBytes">
                  FB {{ formatBytesShort(activeResources.framebufferBytes) }} @ {{ activeResources.framebufferLocation }}
                </span>
                <span v-else-if="!activeMemoryMap?.sramMap && activeResources.peakInternalHeapBytes">
                  {{ t('堆峰值', 'Heap') }} {{ formatBytes(activeResources.peakInternalHeapBytes) }}
                </span>
                <span v-if="activeResources.measuredMemCount > 0" class="mb-badge ok">
                  {{ activeResources.zeroAllocCount }}/{{ activeResources.measuredMemCount }} 0-alloc
                </span>
              </div>
            </div>
          </div>
        </div>

        <!-- Sub-Module 3: 4-Axis Pillar Radar (Active vs Tier Baseline) + Compact Bars -->
        <div v-if="deviceRadar" class="mb-tel-mod mb-pillar-mod">
          <div class="mb-pillar-radar">
            <svg viewBox="0 0 184 148" class="mb-radar-svg sm" role="img" :aria-label="t('四维能力对比雷达图', '4-axis pillar radar')">
              <polygon
                v-for="ring in deviceRadar.gridPolygons"
                :key="ring.level"
                :points="ring.points"
                class="mb-radar-grid"
                :class="{ outer: ring.level === deviceRadar.gridPolygons.length }"
              />
              <line
                v-for="ax in deviceRadar.axisLines"
                :key="ax.id"
                :x1="deviceRadar.cx"
                :y1="deviceRadar.cy"
                :x2="ax.x2"
                :y2="ax.y2"
                class="mb-radar-axis"
              />
              <g v-for="poly in deviceRadar.polygons" :key="poly.id">
                <polygon
                  :points="poly.points"
                  :fill="poly.dashed ? 'none' : poly.color"
                  fill-opacity="0.18"
                  :stroke="poly.color"
                  :stroke-width="poly.dashed ? 1.4 : 2"
                  :stroke-dasharray="poly.dashed ? '3 2.5' : undefined"
                  stroke-linejoin="round"
                />
                <template v-if="!poly.dashed">
                  <circle
                    v-for="v in poly.vertices"
                    :key="`${poly.id}-${v.id}`"
                    :cx="v.x"
                    :cy="v.y"
                    r="2.4"
                    :fill="poly.color"
                  />
                </template>
              </g>
              <text
                v-for="ax in deviceRadar.axisLines"
                :key="`dlbl-${ax.id}`"
                :x="ax.labelX"
                :y="ax.labelY"
                :text-anchor="ax.anchor"
                :dominant-baseline="ax.baseline"
                class="mb-radar-label sm"
              >
                {{ ax.shortLabel }}
              </text>
            </svg>
            <div v-if="baselineLayer || deviceRadar.scaleMode === 'sqrt'" class="mb-radar-hint">
              <span v-if="baselineLayer"><i class="mb-dash-line" />{{ t('基线', 'Base') }}</span>
              <span v-if="deviceRadar.scaleMode === 'sqrt'" class="mb-badge">{{ t('√ 刻度', '√ scale') }}</span>
            </div>
          </div>

          <div class="mb-pillar-list">
            <div
              v-for="p in activeLayer.scorecard?.pillars || []"
              :key="p.id"
              class="mb-pillar-row"
            >
              <div class="mb-pillar-top">
                <span class="mb-pillar-name">
                  <i class="mb-sq" :style="{ background: PILLAR_COLORS[p.id] || '#3452ff' }" />
                  {{ isZh ? p.labelZh : p.labelEn }}
                  <small>{{ Math.round(p.weight * 100) }}%</small>
                </span>
                <span class="mb-pillar-nums">
                  <strong>{{ p.score }}</strong>
                  <em v-if="pillarDeltaPct(p) !== null && Math.abs(pillarDeltaPct(p)) >= 0.5" class="tone-ok">
                    {{ pillarDeltaPct(p) >= 0 ? '+' : '' }}{{ pillarDeltaPct(p).toFixed(0) }}%
                  </em>
                </span>
              </div>
              <div class="mb-pillar-track">
                <div
                  class="mb-pillar-fill"
                  :style="{
                    width: `${Math.min(100, Math.max(4, (p.score / Math.max(deviceRadar.niceMax, 1)) * 100))}%`,
                    background: PILLAR_COLORS[p.id] || '#3452ff',
                  }"
                />
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Single-Layer Config Strip (fallback when a tier has only 1 layer) -->
    <div v-if="activeTierGroup.layers.length <= 1 && (activeLayer.notesZh || activeLayer.buildFlags)" class="mb-notice-strip">
      <span>{{ isZh ? activeLayer.notesZh : activeLayer.notesEn }}</span>
      <code v-if="activeLayer.buildFlags" class="mb-inline-code">{{ activeLayer.buildFlags }}</code>
    </div>

    <!-- Flush Controls Toolbar -->
    <div class="mb-toolbar">
      <div class="mb-tabs">
        <button
          type="button"
          class="mb-tab"
          :class="{ active: activeTab === 'all' }"
          @click="activeTab = 'all'"
        >
          {{ t('全部', 'All') }} <span class="mb-count">{{ sectioned.totalCount }}</span>
        </button>
        <button
          v-for="sec in sectioned.sections"
          :key="sec.id"
          type="button"
          class="mb-tab"
          :class="{ active: activeTab === sec.id }"
          @click="activeTab = sec.id"
        >
          {{ isZh ? sec.labelZh : sec.labelEn }}
          <span class="mb-count">{{ sec.count }}</span>
        </button>
      </div>

      <div class="mb-toggles">
        <div class="mb-seg">
          <button type="button" :class="{ active: displayMode === 'fps' }" @click="displayMode = 'fps'">
            {{ t('帧率 / 吞吐', 'FPS / Rate') }}
          </button>
          <button type="button" :class="{ active: displayMode === 'latency' }" @click="displayMode = 'latency'">
            {{ t('耗时分布', 'Latency') }}
          </button>
          <button type="button" :class="{ active: displayMode === 'resource' }" @click="displayMode = 'resource'">
            {{ t('资源占用', 'Resources') }}
          </button>
        </div>

        <div v-if="displayMode === 'latency'" class="mb-seg">
          <button type="button" :class="{ active: percentileMode === 'avg' }" @click="percentileMode = 'avg'">Avg</button>
          <button type="button" :class="{ active: percentileMode === 'p95' }" @click="percentileMode = 'p95'">P95</button>
          <button type="button" :class="{ active: percentileMode === 'p99' }" @click="percentileMode = 'p99'">P99</button>
        </div>
      </div>
    </div>

    <!-- Compact 6-Phase Color Legend Bar -->
    <div class="mb-phase-legend">
      <span class="mb-legend-title">{{ t('帧耗时阶段', 'Frame Phases') }}</span>
      <span v-for="ph in PHASE_KEYS" :key="ph.key" class="mb-legend-item">
        <i class="mb-sq" :style="{ background: ph.color }" />
        {{ isZh ? ph.labelZh : ph.labelEn }}
      </span>
      <span class="mb-legend-tip">{{ t('点击任意行展开截图、延迟分布与源码', 'Click any row for snapshot, tail whisker & Rust source') }}</span>
    </div>

    <!-- Hairline Sectioned Benchmark List -->
    <div class="mb-list-root">
      <div v-for="sec in sectioned.visibleSections" :key="sec.id" class="mb-list-sec">
        <div class="mb-list-sec-head">
          <strong>{{ isZh ? sec.labelZh : sec.labelEn }}</strong>
          <span class="mb-sec-count">{{ sec.count }}</span>
          <span class="mb-sec-desc">{{ isZh ? sec.descZh : sec.descEn }}</span>
        </div>

        <div
          v-for="row in sec.items"
          :key="row.id"
          class="mb-row"
          :class="{ open: expandedIds.has(row.id) }"
        >
          <button type="button" class="mb-row-head" @click="toggleExpand(row.id)">
            <div class="mb-item-lead">
              <div class="mb-thumb" :class="{ wide: activeLayer.tier === 'rich', glyph: !row.png }">
                <img
                  v-if="row.png"
                  :src="withBase(row.png)"
                  :alt="isZh ? row.spec?.titleZh : row.spec?.titleEn"
                  loading="lazy"
                />
                <svg v-else-if="getBenchmarkIcon(row.id) === 'grid'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                  <rect x="3" y="3" width="5.5" height="5.5" rx="1.2" />
                  <rect x="11.5" y="3" width="5.5" height="5.5" rx="1.2" />
                  <rect x="3" y="11.5" width="5.5" height="5.5" rx="1.2" />
                  <rect x="11.5" y="11.5" width="5.5" height="5.5" rx="1.2" />
                </svg>
                <svg v-else-if="getBenchmarkIcon(row.id) === 'nodes'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                  <circle cx="10" cy="4.5" r="2.2" />
                  <circle cx="5" cy="14.5" r="2.2" />
                  <circle cx="15" cy="14.5" r="2.2" />
                  <path d="M8.9 6.5L6.1 12.5M11.1 6.5L13.9 12.5" stroke-linecap="round" />
                </svg>
                <svg v-else-if="getBenchmarkIcon(row.id) === 'dag'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                  <path d="M10 3L16.5 10L10 17L3.5 10Z" stroke-linejoin="round" />
                  <circle cx="10" cy="10" r="1.8" fill="currentColor" stroke="none" />
                </svg>
                <svg v-else-if="getBenchmarkIcon(row.id) === 'pulse'" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                  <path d="M2.5 10.5H5.5L7.5 5.5L10.5 15L13 8.5L14.8 10.5H17.5" stroke-linecap="round" stroke-linejoin="round" />
                </svg>
                <svg v-else viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                  <rect x="3.5" y="5" width="13" height="10" rx="1.5" />
                  <path d="M7 2.8V5M10 2.8V5M13 2.8V5M7 15V17.2M10 15V17.2M13 15V17.2M7 8.5H13M7 11.5H11" stroke-linecap="round" />
                </svg>
              </div>
              <div class="mb-item-text">
                <div class="mb-row-title">{{ isZh ? row.spec?.titleZh : row.spec?.titleEn }}</div>
                <div class="mb-tag-row">
                  <span v-for="(tag, tIdx) in getBenchmarkTags(row.id, isZh)" :key="tIdx" class="mb-micro-tag">{{ tag }}</span>
                </div>
              </div>
            </div>

            <!-- Adaptive Center Telemetry Visual (Phase Bar / Whisker / CPU Budget Bar) -->
            <div class="mb-row-viz">
              <template v-if="displayMode === 'latency' && row.whisker">
                <div
                  class="mb-whisker-track"
                  :title="`Min ${formatUs(row.result.timing.minUs)} · P50 ${formatUs(row.result.timing.p50Us)} · P99 ${formatUs(row.result.timing.p99Us)}`"
                >
                  <span
                    class="mb-whisker-stem"
                    :style="{ left: `${row.whisker.minPct}%`, width: `${Math.max(2, row.whisker.maxPct - row.whisker.minPct)}%` }"
                  />
                  <span
                    class="mb-whisker-box"
                    :style="{ left: `${row.whisker.p50Pct}%`, width: `${Math.max(4, row.whisker.p99Pct - row.whisker.p50Pct)}%` }"
                  />
                  <span class="mb-whisker-avg" :style="{ left: `${row.whisker.avgPct}%` }" />
                  <span v-if="row.whisker.budget30Pct" class="mb-guide" :style="{ left: `${row.whisker.budget30Pct}%` }" title="33.3 ms (30 FPS)" />
                </div>
                <div class="mb-viz-caption">
                  <span>P50 {{ formatUs(row.result.timing.p50Us) }}</span>
                  <span>P99 {{ formatUs(row.result.timing.p99Us) }}</span>
                </div>
              </template>

              <template v-else-if="displayMode === 'resource' && isFrameBudgetItem(row.category)">
                <div class="mb-budget-track">
                  <div
                    class="mb-budget-fill"
                    :class="`tone-${rowBudget(row).tone}`"
                    :style="{ width: `${rowBudget(row).gaugePct}%` }"
                  />
                </div>
                <div class="mb-viz-caption">
                  <span>{{ rowBudget(row).badge }}</span>
                  <span v-if="row.cyclesPerPx">{{ Math.round(row.cyclesPerPx) }} cyc/px</span>
                </div>
              </template>

              <template v-else>
                <div
                  v-if="row.phaseSegments.length"
                  class="mb-phase-bar"
                  :title="row.phaseSegments.map(s => `${isZh ? s.labelZh : s.labelEn}: ${formatUs(s.us)} (${s.pct.toFixed(0)}%)`).join(' · ')"
                >
                  <div
                    v-for="seg in row.phaseSegments"
                    :key="seg.key"
                    class="mb-phase-seg"
                    :style="{ width: `${seg.pct}%`, background: seg.color }"
                  />
                </div>
                <div class="mb-viz-caption">
                  <span v-if="row.speedup" class="tone-ok">
                    {{ formatUs(row.baselineAvgUs) }} → {{ formatSpeedup(row.speedup) }}
                  </span>
                  <span v-else-if="row.result.dirty?.avgPx > 0">
                    {{ t('脏区', 'Dirty') }} {{ (row.result.dirty.ratio * 100).toFixed(0) }}%
                  </span>
                  <span v-else>
                    {{ row.scoreItem ? `${t('单项', 'Pts')} ${row.scoreItem.score}` : t('诊断/对照', 'Diag') }}
                  </span>
                </div>
              </template>
            </div>

            <!-- Right Metric Readout -->
            <div class="mb-row-metrics">
              <template v-if="displayMode === 'resource'">
                <div class="mb-row-primary mb-budget-inline right">
                  <template v-if="isFrameBudgetItem(row.category)">
                    <span class="mb-fps-tag" :class="rowBudget(row).tone">{{ rowBudget(row).targetLabel }}</span>
                    <strong :class="`tone-${rowBudget(row).tone}`">{{ rowBudget(row).primaryValue }}</strong>
                  </template>
                  <template v-else-if="row.memory">
                    {{ formatBytes(row.memory.peakTotalBytes) }}
                  </template>
                  <template v-else>{{ formatUs(row.result?.timing?.avgUs) }}</template>
                </div>
                <div class="mb-row-secondary mb-mem-toks right">
                  <template v-if="row.memory">
                    <span
                      v-for="tk in getMemoryTokens(row.memory, activeResources.staticDataRamLabel, activeResources.externalRamLabel)"
                      :key="tk.k"
                      class="mb-tok"
                    >
                      <small>{{ tk.k }}</small><b>{{ tk.v }}</b>
                    </span>
                    <span class="mb-tok" :class="{ 'tone-ok': row.memory.steadyAllocsPerFrame < 0.005 }">
                      <b>{{ formatAllocRate(row.memory.steadyAllocsPerFrame) }}</b>
                    </span>
                  </template>
                  <template v-else>{{ formatUs(row.result?.timing?.avgUs) }}</template>
                </div>
              </template>
              <template v-else>
                <div class="mb-row-primary" :class="rowPrimaryTone(row)">{{ rowPrimaryMetric(row) }}</div>
                <div class="mb-row-secondary">{{ rowSecondaryMetric(row) }}</div>
              </template>
            </div>

            <svg class="mb-chevron" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true">
              <path d="M4.2 6.2L8 10L11.8 6.2" stroke-linecap="round" stroke-linejoin="round" />
            </svg>
          </button>

          <!-- Complete Expandable Inspector Drawer -->
          <div v-if="expandedIds.has(row.id)" class="mb-drawer">
            <div class="mb-drawer-grid" :class="{ 'no-visual': !row.png }">
              <div v-if="row.png && activeTierMeta" class="mb-preview-col">
                <div class="mb-preview-head">
                  <span class="mb-preview-cap">
                    {{ activeTierMeta.width }}×{{ activeTierMeta.height }}
                  </span>
                  <div class="mb-preview-actions">
                    <button
                      v-if="row.pngCrisp && row.pngStandard"
                      type="button"
                      class="mb-micro-btn"
                      :class="{ active: (previewCompareMode || row.qualityMode) === 'crisp' }"
                      @click="togglePreviewCompare(row.qualityMode)"
                    >
                      {{ (previewCompareMode || row.qualityMode) === 'crisp' ? t('精锐图', 'Crisp') : t('标准图', 'Std') }}
                    </button>
                    <button
                      v-if="row.dirtyRects.length"
                      type="button"
                      class="mb-micro-btn dirty"
                      :class="{ active: showDirtyOverlay }"
                      @click="showDirtyOverlay = !showDirtyOverlay"
                    >
                      {{ showDirtyOverlay ? t('隐藏脏区', 'Hide Dirty') : t('脏区框', 'Dirty') }}
                    </button>
                  </div>
                </div>
                <div class="mb-preview-stage">
                  <img
                    :src="withBase(effectivePreviewPng(row, row.qualityMode))"
                    :alt="isZh ? row.spec?.titleZh : row.spec?.titleEn"
                    class="mb-preview-img"
                    loading="lazy"
                  />
                  <svg
                    v-if="showDirtyOverlay && row.dirtyRects.length"
                    class="mb-dirty-svg"
                    :viewBox="`0 0 ${activeTierMeta.width} ${activeTierMeta.height}`"
                    preserveAspectRatio="none"
                  >
                    <rect
                      v-for="(r, idx) in row.dirtyRects"
                      :key="idx"
                      :x="r[0]"
                      :y="r[1]"
                      :width="r[2]"
                      :height="r[3]"
                      fill="rgba(255, 107, 107, 0.14)"
                      stroke="#ff6b6b"
                      stroke-width="1.5"
                      stroke-dasharray="3 2"
                      vector-effect="non-scaling-stroke"
                    />
                  </svg>
                </div>
                <div class="mb-hash-strip">
                  <code>FNV-64 {{ row.result.fbHash }}</code>
                  <span v-if="activeLayer.quadAaMode" class="mb-badge info">{{ activeLayer.quadAaMode }}</span>
                </div>
              </div>

              <div class="mb-stats-col">
                <div class="mb-drawer-desc">
                  {{ isZh ? row.spec?.summaryZh : row.spec?.summaryEn }}
                </div>

                <!-- Visual Latency Distribution Whisker Diagram -->
                <div v-if="row.whisker" class="mb-whisker-panel">
                  <div class="mb-whisker-head">
                    <span>{{ t('帧耗时分布', 'Latency Distribution') }}</span>
                    <span class="mb-mem-toks">
                      <span class="mb-tok"><small>Min</small><b>{{ formatUs(row.result.timing.minUs) }}</b></span>
                      <span class="mb-tok"><small>P50</small><b>{{ formatUs(row.result.timing.p50Us) }}</b></span>
                      <span class="mb-tok"><small>Avg</small><b>{{ formatUs(row.result.timing.avgUs) }}</b></span>
                      <span class="mb-tok"><small>P99</small><b>{{ formatUs(row.result.timing.p99Us) }}</b></span>
                    </span>
                  </div>
                  <div class="mb-whisker-track lg">
                    <span
                      class="mb-whisker-stem"
                      :style="{ left: `${row.whisker.minPct}%`, width: `${Math.max(2, row.whisker.maxPct - row.whisker.minPct)}%` }"
                    />
                    <span
                      class="mb-whisker-box"
                      :style="{ left: `${row.whisker.p50Pct}%`, width: `${Math.max(3, row.whisker.p99Pct - row.whisker.p50Pct)}%` }"
                    />
                    <span class="mb-whisker-avg" :style="{ left: `${row.whisker.avgPct}%` }" :title="`Avg ${formatUs(row.result.timing.avgUs)}`" />
                    <span v-if="row.whisker.budget60Pct" class="mb-guide ok" :style="{ left: `${row.whisker.budget60Pct}%` }" title="16.7 ms (60 FPS)" />
                    <span v-if="row.whisker.budget30Pct" class="mb-guide warn" :style="{ left: `${row.whisker.budget30Pct}%` }" title="33.3 ms (30 FPS)" />
                  </div>
                </div>

                <!-- Hairline Telemetry KPI Grid -->
                <div class="mb-kv-grid">
                  <div class="mb-kv">
                    <span>{{ t('平均 / 中位 (Avg / P50)', 'Avg / P50') }}</span>
                    <strong>{{ formatUs(row.result.timing.avgUs) }} / {{ formatUs(row.result.timing.p50Us) }}</strong>
                  </div>
                  <div class="mb-kv">
                    <span>{{ t('尾延迟 (P95 / P99)', 'Tail (P95 / P99)') }}</span>
                    <strong>{{ formatUs(row.result.timing.p95Us) }} / {{ formatUs(row.result.timing.p99Us) }}</strong>
                  </div>
                  <div class="mb-kv">
                    <span>{{ t('抖动 (MAD) / 尖峰率', 'Jitter / Spike') }}</span>
                    <strong>{{ formatUs(row.result.timing.jitterUs) }} / {{ (row.result.timing.spikeRatio * 100).toFixed(1) }}%</strong>
                  </div>
                  <div class="mb-kv">
                    <span>{{ t('流畅达标 (≤30 / ≤60 FPS)', 'Budget Hit (30 / 60 FPS)') }}</span>
                    <strong>{{ row.result.timing.within30FpsPct.toFixed(0) }}% / {{ row.result.timing.within60FpsPct.toFixed(0) }}%</strong>
                  </div>
                  <div v-if="isFrameBudgetItem(row.category)" class="mb-kv">
                    <span>{{ t('单核帧预算', 'Single-Core Budget') }}</span>
                    <div class="mb-kv-val-row">
                      <span class="mb-budget-inline">
                        <span class="mb-fps-tag" :class="rowBudget(row).tone">{{ rowBudget(row).targetLabel }}</span>
                        <strong :class="`tone-${rowBudget(row).tone}`">{{ rowBudget(row).primaryValue }}</strong>
                      </span>
                      <span v-if="row.cyclesPerPx" class="mb-badge">{{ Math.round(row.cyclesPerPx) }} cyc/px</span>
                    </div>
                  </div>
                  <div v-if="row.memory" class="mb-kv">
                    <span>{{ t('运行期堆峰值 / 稳态分配', 'Peak Heap / Steady Alloc') }}</span>
                    <div class="mb-kv-val-row">
                      <span class="mb-mem-toks">
                        <span
                          v-for="tk in getMemoryTokens(row.memory, activeResources.staticDataRamLabel, activeResources.externalRamLabel)"
                          :key="tk.k"
                          class="mb-tok"
                        >
                          <small>{{ tk.k }}</small><b>{{ tk.v }}</b>
                        </span>
                      </span>
                      <span class="mb-badge" :class="row.memory.steadyAllocsPerFrame < 0.005 ? 'ok' : ''">
                        {{ formatAllocRate(row.memory.steadyAllocsPerFrame) }}
                      </span>
                    </div>
                  </div>
                </div>

                <!-- 6-Phase Breakdown Chips -->
                <div v-if="row.phaseSegments.length" class="mb-phase-chips">
                  <div v-for="seg in row.phaseSegments" :key="seg.key" class="mb-phase-chip">
                    <i class="mb-sq" :style="{ background: seg.color }" />
                    <span>{{ isZh ? seg.labelZh : seg.labelEn }}</span>
                    <strong>{{ formatUs(seg.us) }}</strong>
                    <small>{{ seg.pct.toFixed(0) }}%</small>
                  </div>
                </div>

                <!-- Visual Memory Wall Throughput Matrix -->
                <div v-if="row.memoryWall" class="mb-submetrics">
                  <div class="mb-submetrics-title">
                    {{ t('存储墙算子吞吐（MPix/s，片上 SRAM vs 外置内存 / SIMD）', 'Memory-Wall Throughput (MPix/s, SRAM vs External RAM / SIMD)') }}
                  </div>
                  <div class="mb-mw-list">
                    <div v-for="m in row.memoryWall.rows" :key="m.id" class="mb-mw-row">
                      <div class="mb-mw-op">
                        <strong>{{ isZh ? m.labelZh : m.labelEn }}</strong>
                        <span v-if="m.wallRatio && m.wallRatio >= 1.5" class="mb-badge warn">
                          {{ m.wallRatio.toFixed(1) }}× {{ t('存储墙', 'wall') }}
                        </span>
                      </div>
                      <div class="mb-mw-bars">
                        <div v-if="m.sram !== null" class="mb-mw-bar-row">
                          <span>SRAM</span>
                          <div class="mb-mw-track">
                            <div class="mb-mw-fill sram" :style="{ width: `${Math.max(4, (m.sram / memoryWallMax(row.memoryWall)) * 100)}%` }" />
                          </div>
                          <strong>{{ formatMpix(m.sram) }}</strong>
                        </div>
                        <div v-if="m.sramSimd !== null" class="mb-mw-bar-row">
                          <span>SRAM SIMD</span>
                          <div class="mb-mw-track">
                            <div class="mb-mw-fill simd" :style="{ width: `${Math.max(4, (m.sramSimd / memoryWallMax(row.memoryWall)) * 100)}%` }" />
                          </div>
                          <strong>
                            {{ formatMpix(m.sramSimd) }}
                            <em v-if="m.sramSimdGain" class="tone-ok">{{ m.sramSimdGain.toFixed(1) }}×</em>
                          </strong>
                        </div>
                        <div v-if="m.ext !== null" class="mb-mw-bar-row">
                          <span>{{ activeResources.externalRamLabel }}</span>
                          <div class="mb-mw-track">
                            <div class="mb-mw-fill ext" :style="{ width: `${Math.max(4, (m.ext / memoryWallMax(row.memoryWall)) * 100)}%` }" />
                          </div>
                          <strong>{{ formatMpix(m.ext) }}</strong>
                        </div>
                        <div v-if="m.extSimd !== null" class="mb-mw-bar-row">
                          <span>{{ activeResources.externalRamLabel }} SIMD</span>
                          <div class="mb-mw-track">
                            <div class="mb-mw-fill ext-simd" :style="{ width: `${Math.max(4, (m.extSimd / memoryWallMax(row.memoryWall)) * 100)}%` }" />
                          </div>
                          <strong>
                            {{ formatMpix(m.extSimd) }}
                            <em v-if="m.extSimdGain" class="mb-kv-sub">{{ m.extSimdGain.toFixed(2) }}×</em>
                          </strong>
                        </div>
                      </div>
                    </div>
                  </div>
                </div>

                <!-- Detailed Submetrics -->
                <div v-else-if="row.result.submetrics?.length" class="mb-submetrics">
                  <div class="mb-submetrics-title">{{ t('细项实测指标', 'Detailed Submetrics') }}</div>
                  <div class="mb-submetric-grid">
                    <div v-for="(sm, idx) in row.result.submetrics" :key="idx" class="mb-submetric-item">
                      <span>{{ getSubmetricLabel(sm.label, isZh) }}</span>
                      <strong>{{ formatSubmetricVal(sm) }}</strong>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <!-- Copyable Rust Benchmark Snippet -->
            <div v-if="row.snippet" class="mb-code-box">
              <div class="mb-code-head">
                <span class="mb-code-meta">
                  <code>{{ row.sourceFile }}</code>
                  <span class="mb-badge">{{ row.id }}</span>
                </span>
                <button type="button" class="mb-micro-btn" @click="copySnippet(row)">
                  {{ copiedId === row.id ? t('已复制', 'Copied') : t('复制代码', 'Copy') }}
                </button>
              </div>
              <pre class="mb-code"><code>{{ row.snippet }}</code></pre>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
