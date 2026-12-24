<script setup>
import { computed, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { BENCHMARK_REGISTRY } from './benchmark-registry.mjs';
import {
  CATEGORY_TABS,
  PHASE_KEYS,
  PILLAR_COLORS,
  buildMirvmSections,
  buildSectionedRows,
  buildTierLeaderboard,
  formatAllocRate,
  formatBytes,
  formatCpuPct,
  formatFps,
  formatNs,
  formatOpsPerSec,
  formatSpeedup,
  formatThroughput,
  formatTierScore,
  formatUs,
  getBaselineLayer,
  getBenchmarkIcon,
  getBenchmarkTag,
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

// ---------------------------------------------------------------------------
// Single-Device Profile State (Tier & Optimization Steps cleanly separated)
// ---------------------------------------------------------------------------
const tierGroups = computed(() => groupLayersByTier(BENCHMARK_REGISTRY, activeProfile.value));
const selectedTierId = ref('');
const selectedLayerId = ref('');

watch(
  () => [props.profile, props.defaultLayer],
  () => {
    const def = getDefaultLayer(activeProfile.value, props.defaultLayer);
    selectedTierId.value = def?.tier || tierGroups.value[0]?.tier || '';
    selectedLayerId.value = def?.id || '';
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

const activeTab = ref(props.defaultTab || 'all');
const displayMode = ref('fps'); // 'fps' | 'latency' | 'resource'
const percentileMode = ref('avg'); // 'avg' | 'p95' | 'p99'
const expandedIds = ref(new Set());
const showDirtyOverlay = ref(true);
const copiedId = ref('');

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

const copySnippet = async (row) => {
  if (!row.snippet || typeof navigator === 'undefined' || !navigator.clipboard) return;
  try {
    await navigator.clipboard.writeText(row.snippet);
    copiedId.value = row.id;
    setTimeout(() => {
      if (copiedId.value === row.id) copiedId.value = '';
    }, 1500);
  } catch {
    // Ignore clipboard rejection in restricted contexts.
  }
};

const rowLatencyText = (row) => {
  const tm = row.result?.timing;
  if (!tm) return '—';
  if (percentileMode.value === 'p95') return formatUs(tm.p95Us);
  if (percentileMode.value === 'p99') return formatUs(tm.p99Us);
  return formatUs(tm.avgUs);
};

const isFrameBudgetItem = (category) =>
  category !== 'core_ecs' && category !== 'diagnostics';

const formatRowMemoryCompact = (mem, intLabel = 'SRAM', extLabel = 'PSRAM') => {
  if (!mem) return '—';
  const parts = [];
  if (mem.peakInternalBytes > 0) parts.push(`${intLabel} ${formatBytes(mem.peakInternalBytes)}`);
  if (mem.peakExternalBytes > 0) parts.push(`${extLabel} ${formatBytes(mem.peakExternalBytes)}`);
  if (!parts.length) parts.push(formatBytes(mem.peakTotalBytes));
  return parts.join(' · ');
};

const rowPrimaryMetric = (row) => {
  if (displayMode.value === 'latency') return rowLatencyText(row);
  if (displayMode.value === 'resource') {
    if (isFrameBudgetItem(row.category) && row.cpuLoad?.pct30 !== null) {
      return `30Hz ${formatCpuPct(row.cpuLoad.pct30)}`;
    }
    if (row.memory) return formatBytes(row.memory.peakTotalBytes);
    return formatUs(row.result?.timing?.avgUs);
  }
  if (row.category === 'vm_parity' || row.category === 'diagnostics' || row.category === 'core_ecs') {
    return formatThroughput(row.result?.throughput);
  }
  return formatFps(row.result?.timing?.fps);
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
  if (displayMode.value === 'resource') {
    if (row.memory) {
      const memTxt = formatRowMemoryCompact(
        row.memory,
        activeResources.value.staticDataRamLabel,
        activeResources.value.externalRamLabel,
      );
      return `${memTxt} · ${formatAllocRate(row.memory.steadyAllocsPerFrame)}`;
    }
    return isFrameBudgetItem(row.category) && row.cpuLoad?.pct60 !== null
      ? `60Hz ${formatCpuPct(row.cpuLoad.pct60)}`
      : formatUs(tm.avgUs);
  }
  return formatUs(tm.avgUs);
};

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
  return n >= 100 ? `${n.toFixed(1)} MPix/s` : `${n.toFixed(2)} MPix/s`;
};

// ---------------------------------------------------------------------------
// Dynamic N-Device Overview Leaderboard State (Optimal-Only)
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
const overviewDisplay = ref('fps'); // 'fps' | 'latency'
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

const DEVICE_COLORS = ['#3b82f6', '#10b981', '#f59e0b', '#8b5cf6', '#ec4899', '#06b6d4', '#f97316', '#84cc16'];
const deviceColor = (idx) => DEVICE_COLORS[idx % DEVICE_COLORS.length];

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
  <!-- MODE 1: Dynamic N-Device Optimal-State Leaderboard                  -->
  <!-- =================================================================== -->
  <div v-if="isOverviewMode" class="mirui-tool-card mirui-bench-root">
    <div class="mirui-bench-head">
      <div>
        <div class="mirui-bench-eyebrow">
          mirui Bench · v{{ catalog.miruiVersion }} ·
          {{ t(`${board.totalDiscoveredDevices} 台设备`, `${board.totalDiscoveredDevices} devices`) }} ·
          {{ t('像素一致校验', 'Bit-exact verified') }}
        </div>
        <h3 class="mirui-bench-title">
          {{
            family
              ? t(`${family.toUpperCase()} 性能总览`, `${family.toUpperCase()} Performance Overview`)
              : t('跨设备性能总览', 'Cross-Device Performance Overview')
          }}
        </h3>
      </div>
      <div class="mirui-bench-head-badges">
        <div v-if="board.hasCrispMode" class="mirui-bench-seg mirui-bench-quality-seg">
          <button
            type="button"
            :class="{ active: board.activeQualityMode === 'standard' }"
            @click="overviewQuality = 'standard'; previewCompareMode = ''"
          >
            {{ t('标准画质', 'Standard') }}
          </button>
          <button
            type="button"
            class="is-crisp-btn"
            :class="{ active: board.activeQualityMode === 'crisp' }"
            @click="overviewQuality = 'crisp'; previewCompareMode = ''"
          >
            {{ t('精锐实战', 'Embedded Crisp') }}
          </button>
        </div>
        <button
          v-if="board.hasHostProfile"
          type="button"
          class="mirui-bench-host-toggle"
          :class="{ active: includeHostRef }"
          @click="includeHostRef = !includeHostRef"
        >
          {{ includeHostRef ? t('隐藏宿主机参考', 'Hide Host SW') : t('+ 宿主机参考', '+ Host SW') }}
        </button>
        <span class="mirui-bench-scale-pill">
          1,000 = 60 FPS
        </span>
      </div>
    </div>

    <!-- Step 1: Viewport Tier Switcher (Dynamically discovered from loaded JSON profiles) -->
    <div class="mirui-bench-tier-switcher">
      <button
        v-for="ts in board.tierStats"
        :key="ts.tier"
        type="button"
        class="mirui-bench-tier-tab"
        :class="{ active: board.activeTier === ts.tier }"
        @click="overviewTier = ts.tier"
      >
        <div class="mirui-bench-tier-tab-top">
          <strong>{{ ts.meta?.label || ts.tier }}</strong>
          <span class="mirui-bench-mini-tag" :class="ts.isCommon ? 'ok' : 'info'">
            {{ t(`${ts.supportedCount} / ${ts.totalDevices} 设备`, `${ts.supportedCount}/${ts.totalDevices} devices`) }}
          </span>
        </div>
        <span class="mirui-bench-tier-tab-sub">
          {{ isZh ? ts.desc?.shortZh : ts.desc?.shortEn }}
        </span>
      </button>
    </div>

    <!-- Generic data-driven notice if some devices do not publish this tier -->
    <div v-if="board.missingEntries.length" class="mirui-bench-honesty-note">
      {{
        t(
          `${board.missingEntries.map(e => e.chip.toUpperCase()).join('、')} 未收录 ${board.activeTierMeta?.label} 档位数据，切换上方其他档位可查看对应设备成绩。`,
          `${board.missingEntries.map(e => e.chip.toUpperCase()).join(', ')} has no ${board.activeTierMeta?.label} profile; switch tiers above to view its results.`
        )
      }}
    </div>

    <!-- Optimal-State Total Score Leaderboard (Ranked Descending, Scales 1..N Devices) -->
    <div class="mirui-bench-card-panel">
      <div class="mirui-bench-panel-head">
        <span>
          {{
            board.activeQualityMode === 'crisp'
              ? t(`精锐实战总分排行 · ${board.activeTierMeta?.label}`, `Embedded Crisp Score · ${board.activeTierMeta?.label}`)
              : t(`最优总分排行 · ${board.activeTierMeta?.label}`, `Top Score · ${board.activeTierMeta?.label}`)
          }}
        </span>
        <span class="mirui-bench-panel-hint">
          {{
            board.activeQualityMode === 'crisp'
              ? t('1:1 A4 点阵 · 整数对齐 · 保留圆弧 AA', '1:1 A4 Bitmaps · Pixel Snap · Smooth Arcs')
              : t('全抗锯齿标准画质 · 各设备最优调优', 'Full-AA Standard · Best tuned per device')
          }}
        </span>
      </div>
      <div class="mirui-bench-score-bars">
        <div
          v-for="(entry, idx) in board.activeEntries"
          :key="entry.profileId"
          class="mirui-bench-score-bar-row"
        >
          <div class="mirui-bench-score-bar-meta">
            <div class="mirui-bench-score-bar-name">
              <span class="mirui-bench-rank-num">#{{ entry.rank }}</span>
              <i class="mirui-bench-chip-dot" :style="{ background: deviceColor(idx) }" />
              <strong>{{ isZh ? entry.titleZh : entry.titleEn }}</strong>
            </div>
            <div class="mirui-bench-score-bar-vals">
              <strong class="mirui-bench-score-code">{{ formatTierScore(entry.score, board.activeTier) }}</strong>
              <button
                v-if="board.activeQualityMode === 'standard' && entry.crispScore"
                type="button"
                class="mirui-bench-crisp-chip"
                :title="t('点击切换到精锐实战档查看完整实测', 'Switch to Embedded Crisp preset')"
                @click="overviewQuality = 'crisp'; previewCompareMode = ''"
              >
                {{ t('精锐', 'Crisp') }} {{ formatTierScore(entry.crispScore, board.activeTier) }}
                <template v-if="entry.crispDeltaPct !== null">
                  (+{{ entry.crispDeltaPct.toFixed(0) }}%)
                </template>
              </button>
              <span
                v-else-if="board.activeQualityMode === 'crisp' && entry.standardScore && entry.crispDeltaPct !== null"
                class="mirui-bench-mini-tag crisp"
              >
                +{{ entry.crispDeltaPct.toFixed(0) }}% vs {{ formatTierScore(entry.standardScore, board.activeTier) }}
              </span>
              <span class="mirui-bench-mini-tag ok">
                {{ t('稳定度', 'Stability') }} {{ entry.stability }}/100
              </span>
            </div>
          </div>
          <div class="mirui-bench-hbar-track">
            <div
              class="mirui-bench-hbar-fill"
              :style="{ width: `${entry.scoreBarPct}%`, background: deviceColor(idx) }"
            />
          </div>
          <div
            v-if="entry.resources?.hasMemoryData || entry.resources?.cpu30Pct !== null"
            class="mirui-bench-entry-res-strip"
          >
            <span
              v-if="entry.resources.cpu30Pct !== null"
              class="mirui-bench-res-pill"
              :class="`tone-${entry.resources.cpu30Tone}`"
            >
              {{ t('综合 CPU @30Hz', 'UI CPU @30Hz') }} {{ formatCpuPct(entry.resources.cpu30Pct) }}
            </span>
            <span v-if="entry.resources.fastCodeRamBytes" class="mirui-bench-res-pill">
              {{ entry.resources.fastCodeRamLabel }} {{ formatBytes(entry.resources.fastCodeRamBytes) }}
            </span>
            <span v-if="entry.resources.peakInternalHeapBytes" class="mirui-bench-res-pill">
              {{ entry.resources.staticDataRamLabel }} {{ t('峰值', 'peak') }} {{ formatBytes(entry.resources.peakInternalHeapBytes) }}
            </span>
            <span v-if="entry.resources.peakExternalHeapBytes" class="mirui-bench-res-pill">
              {{ entry.resources.externalRamLabel }} {{ formatBytes(entry.resources.peakExternalHeapBytes) }}
            </span>
            <span v-if="entry.resources.flashBytes" class="mirui-bench-res-pill">
              Flash {{ formatBytes(entry.resources.flashBytes) }}
            </span>
          </div>
        </div>
      </div>
    </div>

    <!-- Dual Visual Charts: 4 Pillars + Real-World Composite UI FPS -->
    <div class="mirui-bench-charts-grid">
      <div class="mirui-bench-card-panel">
        <div class="mirui-bench-panel-head">
          <span>{{ t('四大能力维度得分', '4 Core Pillar Scores') }}</span>
          <span class="mirui-bench-panel-hint">1,000 = 60 FPS</span>
        </div>
        <div class="mirui-bench-grouped-bars">
          <div v-for="p in board.pillars" :key="p.id" class="mirui-bench-group-item">
            <div class="mirui-bench-group-label">
              <span>{{ isZh ? p.labelZh : p.labelEn }}</span>
              <small>{{ Math.round(p.weight * 100) }}%</small>
            </div>
            <div class="mirui-bench-group-tracks">
              <div
                v-for="(bar, idx) in p.bars"
                :key="bar.profileId"
                class="mirui-bench-subbar-row"
              >
                <span class="mirui-bench-subbar-chip">{{ bar.chip.toUpperCase() }}</span>
                <div class="mirui-bench-subbar-track">
                  <div
                    class="mirui-bench-subbar-fill"
                    :style="{ width: `${bar.pct}%`, background: deviceColor(idx) }"
                  />
                </div>
                <strong class="mirui-bench-subbar-val">{{ bar.score }}</strong>
              </div>
            </div>
          </div>
        </div>
      </div>

      <div class="mirui-bench-card-panel">
        <div class="mirui-bench-panel-head">
          <span>{{ t('综合应用帧率（FPS）', 'Composite UI (FPS)') }}</span>
          <span class="mirui-bench-panel-hint">{{ t('虚线 30 / 60 FPS', '30 / 60 FPS') }}</span>
        </div>
        <div class="mirui-bench-grouped-bars">
          <div v-for="cb in board.compositeBars" :key="cb.id" class="mirui-bench-group-item">
            <div class="mirui-bench-group-label with-thumb">
              <img
                v-if="cb.png"
                :src="withBase(cb.png)"
                :alt="isZh ? cb.spec?.titleZh : cb.spec?.titleEn"
                class="mirui-bench-mini-thumb"
                loading="lazy"
              />
              <span>{{ isZh ? cb.spec?.titleZh : cb.spec?.titleEn }}</span>
            </div>
            <div class="mirui-bench-group-tracks">
              <div
                v-for="(bar, idx) in cb.bars"
                :key="bar.profileId"
                class="mirui-bench-subbar-row"
              >
                <span class="mirui-bench-subbar-chip">{{ bar.chip.toUpperCase() }}</span>
                <div class="mirui-bench-subbar-track with-guides">
                  <span class="mirui-bench-guide-line" :style="{ left: `${cb.line30Pct}%` }" title="30 FPS" />
                  <span class="mirui-bench-guide-line" :style="{ left: `${cb.line60Pct}%` }" title="60 FPS" />
                  <div
                    class="mirui-bench-subbar-fill"
                    :style="{ width: `${bar.pct}%`, background: deviceColor(idx) }"
                  />
                </div>
                <strong class="mirui-bench-subbar-val">{{ bar.fps >= 1000 ? `${(bar.fps / 1000).toFixed(1)}k` : bar.fps.toFixed(1) }}</strong>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Complete N-Device Aligned Benchmark Matrix -->
    <div v-if="overviewSectioned.totalCount" class="mirui-bench-same-tier">
      <div class="mirui-bench-toolbar">
        <div class="mirui-bench-tabs">
          <button
            type="button"
            class="mirui-bench-tab"
            :class="{ active: overviewTab === 'all' }"
            @click="overviewTab = 'all'"
          >
            {{ t('全部', 'All') }} <span class="mirui-bench-count">{{ overviewSectioned.totalCount }}</span>
          </button>
          <button
            v-for="sec in overviewSectioned.sections"
            :key="sec.id"
            type="button"
            class="mirui-bench-tab"
            :class="{ active: overviewTab === sec.id }"
            @click="overviewTab = sec.id"
          >
            {{ isZh ? sec.labelZh : sec.labelEn }}
            <span class="mirui-bench-count">{{ sec.count }}</span>
          </button>
        </div>

        <div class="mirui-bench-seg">
          <button type="button" :class="{ active: overviewDisplay === 'fps' }" @click="overviewDisplay = 'fps'">
            {{ t('帧率 / 吞吐', 'FPS / Rate') }}
          </button>
          <button type="button" :class="{ active: overviewDisplay === 'latency' }" @click="overviewDisplay = 'latency'">
            {{ t('耗时 (Avg / P99)', 'Latency') }}
          </button>
          <button type="button" :class="{ active: overviewDisplay === 'resource' }" @click="overviewDisplay = 'resource'">
            {{ t('CPU / 内存', 'CPU / Mem') }}
          </button>
        </div>
      </div>

      <div class="mirui-bench-table-wrap">
        <table class="mirui-bench-table">
          <thead>
            <tr>
              <th>{{ t('标准基准项', 'Standard Benchmark') }}</th>
              <th v-for="(entry, idx) in board.activeEntries" :key="entry.profileId" class="num">
                <i class="mirui-bench-chip-dot" :style="{ background: deviceColor(idx) }" />
                {{ entry.chip.toUpperCase() }}
                <small class="mirui-bench-th-sub">{{ formatTierScore(entry.score, board.activeTier) }}</small>
              </th>
            </tr>
          </thead>
          <tbody>
            <template v-for="sec in overviewSectioned.visible" :key="sec.id">
              <tr class="mirui-bench-sec-row">
                <td :colspan="board.activeEntries.length + 1">
                  <strong>{{ isZh ? sec.labelZh : sec.labelEn }}</strong>
                  <span class="mirui-bench-sec-count">{{ sec.count }}</span>
                </td>
              </tr>
              <template v-for="row in sec.items" :key="row.id">
                <tr
                  class="mirui-bench-overview-row"
                  :class="{ open: overviewExpandedIds.has(row.id) }"
                  @click="toggleOverviewExpand(row.id)"
                >
                  <td>
                    <div class="mirui-bench-item-lead">
                      <div class="mirui-bench-thumb" :class="{ wide: board.activeTier === 'rich', glyph: !row.png }">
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
                      <div class="mirui-bench-item-text">
                        <div class="mirui-bench-cell-title">{{ isZh ? row.spec?.titleZh : row.spec?.titleEn }}</div>
                        <div class="mirui-bench-cell-tag">{{ getBenchmarkTag(row.id, isZh) }}</div>
                      </div>
                    </div>
                  </td>
                  <td
                    v-for="cell in row.cells"
                    :key="cell.profileId"
                    class="num"
                    :class="{ 'is-fastest': cell.isFastest }"
                  >
                    <template v-if="cell.result">
                      <template v-if="overviewDisplay === 'fps'">
                        <div class="mirui-bench-cell-val">
                          {{
                            row.category === 'vm_parity' || row.category === 'diagnostics' || row.category === 'core_ecs'
                              ? formatThroughput(cell.result.throughput)
                              : formatFps(cell.result.timing?.fps)
                          }}
                        </div>
                        <div class="mirui-bench-cell-sub">
                          {{ formatUs(cell.result.timing?.avgUs) }}
                        </div>
                      </template>
                      <template v-else-if="overviewDisplay === 'latency'">
                        <div class="mirui-bench-cell-val">{{ formatUs(cell.result.timing?.avgUs) }}</div>
                        <div class="mirui-bench-cell-sub">
                          P99 {{ formatUs(cell.result.timing?.p99Us) }}
                        </div>
                      </template>
                      <template v-else>
                        <div
                          class="mirui-bench-cell-val"
                          :class="isFrameBudgetItem(row.category) && cell.cpuLoad ? `tone-${cell.cpuLoad.tone30}` : ''"
                        >
                          <template v-if="isFrameBudgetItem(row.category) && cell.cpuLoad?.pct30 !== null">
                            30Hz {{ formatCpuPct(cell.cpuLoad.pct30) }}
                            <span class="mirui-bench-cpu-sep">/</span>
                            60Hz {{ formatCpuPct(cell.cpuLoad.pct60) }}
                          </template>
                          <template v-else-if="cell.memory">
                            {{ formatBytes(cell.memory.peakTotalBytes) }}
                          </template>
                          <template v-else>{{ formatUs(cell.result.timing?.avgUs) }}</template>
                        </div>
                        <div class="mirui-bench-cell-sub">
                          <template v-if="cell.memory">
                            {{ formatRowMemoryCompact(cell.memory, cell.intLabel, cell.extLabel) }} · {{ formatAllocRate(cell.memory.steadyAllocsPerFrame) }}
                          </template>
                          <template v-else>{{ formatUs(cell.result.timing?.avgUs) }}</template>
                        </div>
                      </template>
                    </template>
                    <template v-else>—</template>
                  </td>
                </tr>
                <tr v-if="overviewExpandedIds.has(row.id)" class="mirui-bench-overview-drawer-row">
                  <td :colspan="board.activeEntries.length + 1">
                    <div class="mirui-bench-overview-drawer" :class="{ 'no-visual': !row.png }">
                      <div v-if="row.png && board.activeTierMeta" class="mirui-bench-preview-col compact-preview">
                        <div class="mirui-bench-preview-head">
                          <span class="mirui-bench-preview-cap">
                            {{ board.activeTierMeta.width }}×{{ board.activeTierMeta.height }} {{ board.activeTierMeta.format }}
                          </span>
                          <div class="mirui-bench-preview-actions">
                            <button
                              v-if="row.pngCrisp && row.pngStandard"
                              type="button"
                              class="mirui-bench-overlay-toggle"
                              :class="{ active: (previewCompareMode || board.activeQualityMode) === 'crisp' }"
                              @click.stop="togglePreviewCompare(board.activeQualityMode)"
                            >
                              {{
                                (previewCompareMode || board.activeQualityMode) === 'crisp'
                                  ? t('精锐图', 'Crisp')
                                  : t('标准图', 'Std')
                              }}
                            </button>
                            <button
                              v-if="row.dirtyRects.length"
                              type="button"
                              class="mirui-bench-overlay-toggle"
                              :class="{ active: showDirtyOverlay }"
                              @click.stop="showDirtyOverlay = !showDirtyOverlay"
                            >
                              {{ showDirtyOverlay ? t('隐藏脏区', 'Hide Dirty') : t('脏区框', 'Dirty') }}
                            </button>
                          </div>
                        </div>
                        <div class="mirui-bench-preview-stage">
                          <img
                            :src="withBase(effectivePreviewPng(row, board.activeQualityMode))"
                            :alt="isZh ? row.spec?.titleZh : row.spec?.titleEn"
                            class="mirui-bench-preview-img"
                          />
                          <svg
                            v-if="showDirtyOverlay && row.dirtyRects.length"
                            class="mirui-bench-dirty-svg"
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
                      <div class="mirui-bench-overview-drawer-body">
                        <div class="mirui-bench-drawer-desc">
                          {{ isZh ? row.spec?.summaryZh : row.spec?.summaryEn }}
                        </div>
                        <div class="mirui-bench-overview-chips">
                          <div v-for="cell in row.cells" :key="cell.profileId" class="mirui-bench-kv">
                            <span>{{ cell.chip.toUpperCase() }}</span>
                            <strong v-if="cell.result">
                              Avg {{ formatUs(cell.result.timing?.avgUs) }} · P99 {{ formatUs(cell.result.timing?.p99Us) }}
                              <template v-if="isFrameBudgetItem(row.category) && cell.cpuLoad?.pct30 !== null">
                                · CPU@30Hz {{ formatCpuPct(cell.cpuLoad.pct30) }}
                              </template>
                              <template v-if="cell.memory">
                                · {{ formatRowMemoryCompact(cell.memory, cell.intLabel, cell.extLabel) }} ({{ formatAllocRate(cell.memory.steadyAllocsPerFrame) }})
                              </template>
                            </strong>
                            <strong v-else>—</strong>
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
  <div v-else-if="isMirvmMode && activeProfile" class="mirui-tool-card mirui-bench-root">
    <div class="mirui-bench-head">
      <div>
        <div class="mirui-bench-eyebrow">
          mirvm · {{ activeProfile.hostArch }} {{ activeProfile.hostOs }} · {{ activeProfile.buildProfile }} · v{{ activeProfile.miruiVersion }}
        </div>
        <h3 class="mirui-bench-title">
          {{ t('mirvm 9 维性能与压力基准（宿主机实测）', 'mirvm 9-Dimension Performance & Stress Benchmarks (Host)') }}
        </h3>
      </div>
      <span class="mirui-bench-pill-verified">
        ✓ {{ t('mirui-test-support 堆分配精确计数', 'Exact Alloc Tracking') }}
      </span>
    </div>

    <div class="mirui-bench-layer-pills">
      <button
        type="button"
        class="mirui-bench-layer-pill"
        :class="{ active: activeMirvmSection === 'all' }"
        @click="activeMirvmSection = 'all'"
      >
        {{ t('全部 9 维', 'All 9 Dimensions') }}
      </button>
      <button
        v-for="sec in mirvmSections"
        :key="sec.id"
        type="button"
        class="mirui-bench-layer-pill"
        :class="{ active: activeMirvmSection === sec.id }"
        @click="activeMirvmSection = sec.id"
      >
        {{ sec.title.split(' ')[0] }}
      </button>
    </div>

    <div v-for="sec in visibleMirvmSections" :key="sec.id" class="mirui-bench-vm-section">
      <div class="mirui-bench-vm-sec-title">{{ sec.title }}</div>
      <div class="mirui-bench-table-wrap">
        <table class="mirui-bench-table">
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
            <tr v-for="(r, idx) in sec.rows" :key="`${sec.id}-${idx}`">
              <td><code class="mirui-bench-vm-name">{{ r.name }}</code></td>
              <td class="num"><strong>{{ formatNs(r.avgNs) }}</strong></td>
              <td class="num">{{ formatNs(r.p50Ns) }}</td>
              <td class="num">{{ formatNs(r.p95Ns) }}</td>
              <td class="num">{{ formatNs(r.p99Ns) }}</td>
              <td class="num">{{ formatOpsPerSec(r.opsPerSec) }}</td>
              <td>
                <div class="mirui-bench-vm-notes">
                  <span v-if="r.zeroAlloc" class="mirui-bench-mini-tag ok">0 alloc</span>
                  <span v-if="r.trapSafe" class="mirui-bench-mini-tag info">trap-safe</span>
                  <span>{{ r.notes }}</span>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>

  <!-- =================================================================== -->
  <!-- MODE 3: Single Device Profile (Self-Contained, Tier + Tuning Ladder)-->
  <!-- =================================================================== -->
  <div v-else-if="activeProfile && activeLayer && activeTierGroup" class="mirui-tool-card mirui-bench-root">
    <div class="mirui-bench-hero">
      <div class="mirui-bench-hero-left">
        <div class="mirui-bench-eyebrow">
          mirui Bench · Score v{{ catalog.scoreVersion }} · v{{ activeProfile.miruiVersion }}
        </div>
        <h3 class="mirui-bench-title">
          {{ isZh ? activeProfile.titleZh : activeProfile.titleEn }}
        </h3>
        <div class="mirui-bench-hw-chips">
          <span v-for="(val, key) in activeProfile.hardware || {}" :key="key" class="mirui-bench-hw-chip">
            <strong>{{ getHwKeyLabel(key, isZh) }}:</strong> {{ val }}
          </span>
        </div>
      </div>

      <div class="mirui-bench-hero-score">
        <div class="mirui-bench-hero-badges">
          <span class="mirui-bench-tier-badge">{{ activeTierMeta?.label || activeLayer.tier }}</span>
          <span v-if="activeLayer.qualityMode === 'crisp'" class="mirui-bench-mini-tag crisp">
            {{ t('精锐实战', 'Crisp') }}
          </span>
        </div>
        <div class="mirui-bench-score-num">
          {{ formatTierScore(activeLayer.scorecard?.totalScore, activeLayer.tier) }}
        </div>
        <div class="mirui-bench-hero-ruler">
          {{ t('1,000 = 稳跑 60 FPS 参考线', '1,000 = 60 FPS reference') }}
        </div>
        <span class="mirui-bench-stab-pill">
          {{ t('帧率稳定度', 'Frame Stability') }} {{ activeLayer.scorecard?.stability ?? '—' }}/100
        </span>
      </div>
    </div>

    <!-- Step 1: Separated Screen Resolution Tier Selector (only when this device records >1 tier) -->
    <div v-if="tierGroups.length > 1" class="mirui-bench-tier-switcher">
      <button
        v-for="grp in tierGroups"
        :key="grp.tier"
        type="button"
        class="mirui-bench-tier-tab"
        :class="{ active: activeTierGroup.tier === grp.tier }"
        @click="selectTier(grp.tier)"
      >
        <div class="mirui-bench-tier-tab-top">
          <strong>{{ grp.meta?.label || grp.tier }}</strong>
          <span class="mirui-bench-mini-tag info">
            {{
              grp.layers.length > 1
                ? t(`${grp.layers.length} 级调优阶梯`, `${grp.layers.length} tuning steps`)
                : formatTierScore(grp.defaultLayer?.scorecard?.totalScore, grp.tier)
            }}
          </span>
        </div>
        <span class="mirui-bench-tier-tab-sub">
          {{ isZh ? grp.desc?.shortZh : grp.desc?.shortEn }}
        </span>
      </button>
    </div>

    <!-- Step 2: Interactive Optimization Step Ladder Chart (within active tier ONLY) -->
    <div v-if="activeTierGroup.layers.length > 1" class="mirui-bench-card-panel">
      <div class="mirui-bench-panel-head">
        <span>
          {{ t(`调优进阶阶梯 · 点击任意一层查看明细（${activeTierMeta?.label}）`, `Optimization Ladder · Click Any Layer (${activeTierMeta?.label})`) }}
        </span>
        <span class="mirui-bench-panel-hint">
          {{ t(`对比基线：${activeTierGroup.baseline?.labelZh}`, `Baseline: ${activeTierGroup.baseline?.labelEn}`) }}
        </span>
      </div>

      <div class="mirui-bench-ladder">
        <button
          v-for="layer in activeTierGroup.layers"
          :key="layer.id"
          type="button"
          class="mirui-bench-ladder-row"
          :class="{ active: activeLayer.id === layer.id, 'is-crisp': layer.isCrisp }"
          @click="selectedLayerId = layer.id; previewCompareMode = ''"
        >
          <span class="mirui-bench-step-num">{{ layer.isCrisp ? '⚡' : layer.stepIndex }}</span>
          <span class="mirui-bench-ladder-name">
            {{ isZh ? layer.labelZh : layer.labelEn }}
          </span>
          <div class="mirui-bench-ladder-track">
            <div class="mirui-bench-ladder-fill" :style="{ width: `${layer.barPct}%` }" />
          </div>
          <span class="mirui-bench-ladder-score">
            {{ formatTierScore(layer.scorecard?.totalScore, layer.tier) }}
          </span>
          <span class="mirui-bench-ladder-delta" :class="{ pos: layer.deltaPct !== null && layer.deltaPct > 0.5 }">
            {{
              layer.isBaseline
                ? t('基线', 'Base')
                : `${layer.deltaPct >= 0 ? '+' : ''}${layer.deltaPct.toFixed(0)}%`
            }}
          </span>
        </button>
      </div>
    </div>

    <!-- Active Layer Context & Explicit Baseline Callout -->
    <div class="mirui-bench-layer-meta">
      <div class="mirui-bench-layer-meta-top">
        <strong>{{ isZh ? activeLayer.labelZh : activeLayer.labelEn }}</strong>
        <span v-if="baselineLayer" class="mirui-bench-mini-tag ok">
          {{
            t(
              `下表加速比均相对：${baselineLayer.labelZh}`,
              `Speedups vs baseline: ${baselineLayer.labelEn}`
            )
          }}
        </span>
        <span v-else class="mirui-bench-mini-tag info">
          {{ t('当前档位基线配置', 'Baseline configuration for this tier') }}
        </span>
      </div>
      <div v-if="activeLayer.notesZh || activeLayer.notesEn" class="mirui-bench-layer-note">
        {{ isZh ? activeLayer.notesZh : activeLayer.notesEn }}
      </div>
      <div v-if="activeLayer.buildFlags" class="mirui-bench-flags">
        <code>{{ activeLayer.buildFlags }}</code>
      </div>
    </div>

    <!-- Resource & Memory Footprint Strip (Chip-Agnostic: Flash / IRAM·ITCM / SRAM·DTCM / PSRAM / Target-FPS CPU) -->
    <div
      v-if="activeResources.hasMemoryData || activeResources.cpu30Pct !== null"
      class="mirui-bench-resource-grid"
    >
      <div v-if="activeResources.cpu30Pct !== null" class="mirui-bench-res-card">
        <div class="mirui-bench-res-head">
          <span>{{ t('综合应用 CPU 占用', 'Composite UI CPU Load') }}</span>
          <small>{{ t('目标帧率预算', 'Frame budget') }}</small>
        </div>
        <div class="mirui-bench-res-main">
          <strong :class="`tone-${activeResources.cpu30Tone}`">
            @30Hz {{ formatCpuPct(activeResources.cpu30Pct) }}
          </strong>
          <span class="mirui-bench-res-sub" :class="`tone-${activeResources.cpu60Tone}`">
            @60Hz {{ formatCpuPct(activeResources.cpu60Pct) }}
          </span>
        </div>
        <div class="mirui-bench-res-foot">
          {{
            activeResources.cpu30Pct <= 100
              ? t(`30 FPS 余量 ${formatCpuPct(Math.max(0, 100 - activeResources.cpu30Pct))}`, `${formatCpuPct(Math.max(0, 100 - activeResources.cpu30Pct))} headroom @30Hz`)
              : t('超过单核 30 FPS 预算', 'Exceeds 30 FPS single-core budget')
          }}
        </div>
      </div>

      <div v-if="activeResources.fastCodeRamBytes || activeResources.flashBytes" class="mirui-bench-res-card">
        <div class="mirui-bench-res-head">
          <span>{{ activeResources.fastCodeRamLabel }} · Flash</span>
          <small v-if="activeResources.deltaFastCodeRamBytes !== null && activeResources.deltaFastCodeRamBytes !== 0">
            {{ activeResources.deltaFastCodeRamBytes > 0 ? '+' : '' }}{{ formatBytes(Math.abs(activeResources.deltaFastCodeRamBytes)) }}
          </small>
        </div>
        <div class="mirui-bench-res-main">
          <strong v-if="activeResources.fastCodeRamBytes">
            {{ activeResources.fastCodeRamLabel }} {{ formatBytes(activeResources.fastCodeRamBytes) }}
          </strong>
          <span v-if="activeResources.flashBytes" class="mirui-bench-res-sub">
            Flash {{ formatBytes(activeResources.flashBytes) }}
          </span>
        </div>
        <div class="mirui-bench-res-foot">
          <template v-if="activeResources.flashBytes && activeResources.flashLimitBytes">
            {{ t('整包基准镜像占 Flash', 'Full bench suite') }} {{ ((activeResources.flashBytes / activeResources.flashLimitBytes) * 100).toFixed(0) }}%
          </template>
          <template v-else>{{ t('静态 ELF 段实测', 'Exact ELF section sum') }}</template>
        </div>
      </div>

      <div v-if="activeResources.peakInternalHeapBytes || activeResources.staticDataRamBytes !== null" class="mirui-bench-res-card">
        <div class="mirui-bench-res-head">
          <span>{{ activeResources.staticDataRamLabel }} {{ t('片上占用', 'On-Chip RAM') }}</span>
          <small v-if="activeResources.internalRamLimitBytes">
            / {{ formatBytes(activeResources.internalRamLimitBytes) }}
          </small>
        </div>
        <div class="mirui-bench-res-main">
          <strong v-if="activeResources.peakInternalHeapBytes">
            {{ t('堆峰值', 'Heap') }} {{ formatBytes(activeResources.peakInternalHeapBytes) }}
          </strong>
          <strong v-else>
            {{ t('静态', 'Static') }} {{ formatBytes(activeResources.staticDataRamBytes) }}
          </strong>
        </div>
        <div class="mirui-bench-res-foot">
          <template v-if="activeResources.staticDataRamBytes !== null && activeResources.peakInternalHeapBytes">
            {{ t('静态', 'Static') }} {{ formatBytes(activeResources.staticDataRamBytes) }}
            <template v-if="activeResources.stackHeadroomBytes">
              · {{ t('栈余量', 'Stack') }} {{ formatBytes(activeResources.stackHeadroomBytes) }}
            </template>
          </template>
          <template v-else-if="activeResources.framebufferBytes && activeResources.framebufferLocation">
            FB {{ formatBytes(activeResources.framebufferBytes) }} @ {{ activeResources.framebufferLocation }}
          </template>
        </div>
      </div>

      <div v-if="activeResources.peakExternalHeapBytes || activeResources.measuredMemCount > 0" class="mirui-bench-res-card">
        <div class="mirui-bench-res-head">
          <span>
            {{
              activeResources.peakExternalHeapBytes
                ? `${activeResources.externalRamLabel} · ${t('稳态分配', 'Steady Alloc')}`
                : t('帧缓冲 · 稳态分配', 'FB · Steady Alloc')
            }}
          </span>
          <small v-if="activeResources.measuredMemCount > 0">
            {{ activeResources.zeroAllocCount }}/{{ activeResources.measuredMemCount }} 0-alloc
          </small>
        </div>
        <div class="mirui-bench-res-main">
          <strong v-if="activeResources.peakExternalHeapBytes">
            {{ activeResources.externalRamLabel }} {{ formatBytes(activeResources.peakExternalHeapBytes) }}
          </strong>
          <strong v-else-if="activeResources.framebufferBytes">
            FB {{ formatBytes(activeResources.framebufferBytes) }}
          </strong>
          <span v-else class="mirui-bench-res-sub">—</span>
        </div>
        <div class="mirui-bench-res-foot">
          <template v-if="activeResources.framebufferBytes && activeResources.framebufferLocation">
            FB {{ formatBytes(activeResources.framebufferBytes) }} @ {{ activeResources.framebufferLocation }}
          </template>
          <template v-else>{{ t('Pass 1 稳态每帧分配计数', 'Pass 1 steady alloc probe') }}</template>
        </div>
      </div>
    </div>

    <!-- 4 Core Pillar Cards -->
    <div class="mirui-bench-pillars">
      <div
        v-for="p in activeLayer.scorecard?.pillars || []"
        :key="p.id"
        class="mirui-bench-pillar-card"
      >
        <div class="mirui-bench-pillar-top">
          <span class="mirui-bench-pillar-name">{{ isZh ? p.labelZh : p.labelEn }}</span>
          <span class="mirui-bench-pillar-wt">{{ t('权重', 'Wt') }} {{ Math.round(p.weight * 100) }}%</span>
        </div>
        <div class="mirui-bench-pillar-nums">
          <strong>{{ p.score }}</strong>
          <span v-if="pillarDeltaPct(p) !== null && Math.abs(pillarDeltaPct(p)) >= 0.5" class="mirui-bench-pillar-delta">
            {{ pillarDeltaPct(p) >= 0 ? '+' : '' }}{{ pillarDeltaPct(p).toFixed(0) }}%
          </span>
          <span v-else>{{ t('稳定度', 'Stab') }} {{ p.stability }}</span>
        </div>
        <div class="mirui-bench-bar-track">
          <div
            class="mirui-bench-bar-fill"
            :style="{
              width: `${Math.min(100, Math.max(4, (p.score / Math.max(1000, activeLayer.scorecard?.totalScore || 1000)) * 100))}%`,
              background: PILLAR_COLORS[p.id] || '#3b82f6',
            }"
          />
        </div>
      </div>
    </div>

    <!-- Streamlined Controls Bar -->
    <div class="mirui-bench-toolbar">
      <div class="mirui-bench-tabs">
        <button
          type="button"
          class="mirui-bench-tab"
          :class="{ active: activeTab === 'all' }"
          @click="activeTab = 'all'"
        >
          {{ t('全部', 'All') }} <span class="mirui-bench-count">{{ sectioned.totalCount }}</span>
        </button>
        <button
          v-for="sec in sectioned.sections"
          :key="sec.id"
          type="button"
          class="mirui-bench-tab"
          :class="{ active: activeTab === sec.id }"
          @click="activeTab = sec.id"
        >
          {{ isZh ? sec.labelZh : sec.labelEn }}
          <span class="mirui-bench-count">{{ sec.count }}</span>
        </button>
      </div>

      <div class="mirui-bench-toggles">
        <div class="mirui-bench-seg">
          <button type="button" :class="{ active: displayMode === 'fps' }" @click="displayMode = 'fps'">
            {{ t('帧率 / 吞吐', 'FPS / Rate') }}
          </button>
          <button type="button" :class="{ active: displayMode === 'latency' }" @click="displayMode = 'latency'">
            {{ t('单帧耗时', 'Frame Time') }}
          </button>
          <button type="button" :class="{ active: displayMode === 'resource' }" @click="displayMode = 'resource'">
            {{ t('CPU / 内存', 'CPU / Mem') }}
          </button>
        </div>

        <div v-if="displayMode === 'latency'" class="mirui-bench-seg">
          <button type="button" :class="{ active: percentileMode === 'avg' }" @click="percentileMode = 'avg'">Avg</button>
          <button type="button" :class="{ active: percentileMode === 'p95' }" @click="percentileMode = 'p95'">P95</button>
          <button type="button" :class="{ active: percentileMode === 'p99' }" @click="percentileMode = 'p99'">P99</button>
        </div>
      </div>
    </div>

    <!-- 6-Phase Color Legend -->
    <div class="mirui-bench-phase-legend">
      <span class="mirui-bench-legend-title">{{ t('耗时占比', 'Phases') }}</span>
      <span v-for="ph in PHASE_KEYS" :key="ph.key" class="mirui-bench-legend-item">
        <i :style="{ background: ph.color }" />
        {{ isZh ? ph.labelZh : ph.labelEn }}
      </span>
      <span class="mirui-bench-legend-tip">{{ t('点击行展开大图与源码', 'Click row for details') }}</span>
    </div>

    <!-- Sectioned Benchmark Rows -->
    <div class="mirui-bench-sections">
      <div v-for="sec in sectioned.visibleSections" :key="sec.id" class="mirui-bench-section-block">
        <div class="mirui-bench-section-head">
          <strong>{{ isZh ? sec.labelZh : sec.labelEn }}</strong>
          <span class="mirui-bench-sec-count">{{ sec.count }}</span>
        </div>

        <div class="mirui-bench-rows">
          <div
            v-for="row in sec.items"
            :key="row.id"
            class="mirui-bench-row"
            :class="{ open: expandedIds.has(row.id) }"
          >
            <button type="button" class="mirui-bench-row-head" @click="toggleExpand(row.id)">
              <div class="mirui-bench-item-lead">
                <div class="mirui-bench-thumb" :class="{ wide: activeLayer.tier === 'rich', glyph: !row.png }">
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
                <div class="mirui-bench-row-info">
                  <div class="mirui-bench-row-title">{{ isZh ? row.spec?.titleZh : row.spec?.titleEn }}</div>
                  <div class="mirui-bench-cell-tag">{{ getBenchmarkTag(row.id, isZh) }}</div>
                </div>
              </div>

              <div class="mirui-bench-row-viz">
                <div
                  v-if="row.phaseSegments.length"
                  class="mirui-bench-phase-bar"
                  :title="row.phaseSegments.map(s => `${isZh ? s.labelZh : s.labelEn}: ${formatUs(s.us)} (${s.pct.toFixed(0)}%)`).join(' · ')"
                >
                  <div
                    v-for="seg in row.phaseSegments"
                    :key="seg.key"
                    class="mirui-bench-phase-seg"
                    :style="{ width: `${seg.pct}%`, background: seg.color }"
                  />
                </div>
                <div class="mirui-bench-viz-caption">
                  <span v-if="row.speedup" class="mirui-bench-speedup-inline">
                    {{ formatUs(row.baselineAvgUs) }} → {{ formatSpeedup(row.speedup) }}
                  </span>
                  <span v-else-if="row.result.dirty?.avgPx > 0">
                    {{ t('脏区占比', 'Dirty') }} {{ (row.result.dirty.ratio * 100).toFixed(0) }}%
                  </span>
                  <span v-else>
                    {{ row.scoreItem ? `${t('单项分', 'Pts')} ${row.scoreItem.score}` : t('诊断/对照项', 'Diagnostic') }}
                  </span>
                </div>
              </div>

              <div class="mirui-bench-row-metrics">
                <div class="mirui-bench-row-primary">{{ rowPrimaryMetric(row) }}</div>
                <div class="mirui-bench-row-secondary">{{ rowSecondaryMetric(row) }}</div>
              </div>

              <span class="mirui-bench-chevron" aria-hidden="true">▾</span>
            </button>

            <!-- Complete Expandable Inspector Drawer -->
            <div v-if="expandedIds.has(row.id)" class="mirui-bench-drawer">
              <div class="mirui-bench-drawer-grid" :class="{ 'no-visual': !row.png }">
                <div v-if="row.png && activeTierMeta" class="mirui-bench-preview-col">
                  <div class="mirui-bench-preview-head">
                    <span class="mirui-bench-preview-cap">
                      {{ activeTierMeta.width }}×{{ activeTierMeta.height }} {{ activeTierMeta.format }}
                    </span>
                    <div class="mirui-bench-preview-actions">
                      <button
                        v-if="row.pngCrisp && row.pngStandard"
                        type="button"
                        class="mirui-bench-overlay-toggle"
                        :class="{ active: (previewCompareMode || row.qualityMode) === 'crisp' }"
                        @click="togglePreviewCompare(row.qualityMode)"
                      >
                        {{
                          (previewCompareMode || row.qualityMode) === 'crisp'
                            ? t('精锐图', 'Crisp')
                            : t('标准图', 'Std')
                        }}
                      </button>
                      <button
                        v-if="row.dirtyRects.length"
                        type="button"
                        class="mirui-bench-overlay-toggle"
                        :class="{ active: showDirtyOverlay }"
                        @click="showDirtyOverlay = !showDirtyOverlay"
                      >
                        {{ showDirtyOverlay ? t('隐藏脏区', 'Hide Dirty') : t('脏区框', 'Dirty') }}
                      </button>
                    </div>
                  </div>
                  <div class="mirui-bench-preview-stage">
                    <img
                      :src="withBase(effectivePreviewPng(row, row.qualityMode))"
                      :alt="isZh ? row.spec?.titleZh : row.spec?.titleEn"
                      class="mirui-bench-preview-img"
                      loading="lazy"
                    />
                    <svg
                      v-if="showDirtyOverlay && row.dirtyRects.length"
                      class="mirui-bench-dirty-svg"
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
                  <div class="mirui-bench-hash-strip">
                    <code>{{ row.id }} · FNV-64 {{ row.result.fbHash }}</code>
                    <span v-if="activeLayer.quadAaMode" class="mirui-bench-mini-tag info">{{ activeLayer.quadAaMode }}</span>
                  </div>
                </div>

                <div class="mirui-bench-stats-col">
                  <div class="mirui-bench-drawer-desc">
                    {{ isZh ? row.spec?.summaryZh : row.spec?.summaryEn }}
                  </div>
                  <div class="mirui-bench-kv-grid">
                    <div class="mirui-bench-kv">
                      <span>{{ t('平均 / 中位耗时 (Avg / P50)', 'Avg / P50 Frame Time') }}</span>
                      <strong>{{ formatUs(row.result.timing.avgUs) }} / {{ formatUs(row.result.timing.p50Us) }}</strong>
                    </div>
                    <div class="mirui-bench-kv">
                      <span>{{ t('尾延迟 (P95 / P99)', 'Tail Latency (P95 / P99)') }}</span>
                      <strong>{{ formatUs(row.result.timing.p95Us) }} / {{ formatUs(row.result.timing.p99Us) }}</strong>
                    </div>
                    <div class="mirui-bench-kv">
                      <span>{{ t('帧间抖动 (MAD) / 尖峰率', 'Jitter (MAD) / Spike') }}</span>
                      <strong>{{ formatUs(row.result.timing.jitterUs) }} / {{ (row.result.timing.spikeRatio * 100).toFixed(1) }}%</strong>
                    </div>
                    <div class="mirui-bench-kv">
                      <span>{{ t('流畅帧达标率 (≤30 / ≤60 FPS)', 'Budget Hit (≤30 / ≤60 FPS)') }}</span>
                      <strong>{{ row.result.timing.within30FpsPct.toFixed(0) }}% / {{ row.result.timing.within60FpsPct.toFixed(0) }}%</strong>
                    </div>
                    <div v-if="isFrameBudgetItem(row.category) && row.cpuLoad?.pct30 !== null" class="mirui-bench-kv">
                      <span>{{ t('目标帧率 CPU 占用 (@30 / @60 FPS)', 'Target-FPS CPU Load (@30 / @60Hz)') }}</span>
                      <strong>
                        <span :class="`tone-${row.cpuLoad.tone30}`">{{ formatCpuPct(row.cpuLoad.pct30) }}</span>
                        /
                        <span :class="`tone-${row.cpuLoad.tone60}`">{{ formatCpuPct(row.cpuLoad.pct60) }}</span>
                        <small v-if="row.cyclesPerPx" class="mirui-bench-kv-sub"> · {{ Math.round(row.cyclesPerPx) }} cyc/px</small>
                      </strong>
                    </div>
                    <div v-if="row.memory" class="mirui-bench-kv">
                      <span>{{ t('运行期堆峰值 · 稳态分配', 'Peak Heap · Steady Alloc') }}</span>
                      <strong>
                        {{ formatRowMemoryCompact(row.memory, activeResources.staticDataRamLabel, activeResources.externalRamLabel) }}
                        <small class="mirui-bench-kv-sub"> · {{ formatAllocRate(row.memory.steadyAllocsPerFrame) }}</small>
                      </strong>
                    </div>
                  </div>

                  <div v-if="row.phaseSegments.length" class="mirui-bench-phase-nums">
                    <div v-for="seg in row.phaseSegments" :key="seg.key" class="mirui-bench-phase-chip">
                      <i :style="{ background: seg.color }" />
                      <span>{{ isZh ? seg.labelZh : seg.labelEn }}</span>
                      <strong>{{ formatUs(seg.us) }}</strong>
                      <small>{{ seg.pct.toFixed(0) }}%</small>
                    </div>
                  </div>

                  <!-- Structured Memory Wall Matrix for `diag_memory_wall` -->
                  <div v-if="row.memoryWall" class="mirui-bench-submetrics">
                    <div class="mirui-bench-submetrics-title">
                      {{ t('存储墙像素算子吞吐矩阵（片上 vs 外置内存 / SIMD）', 'Memory-Wall Pixel Operator Matrix (On-Chip vs External RAM / SIMD)') }}
                    </div>
                    <div v-if="!row.memoryWall.hasExt" class="mirui-bench-mem-note">
                      {{ t('当前配置仅测量片上 SRAM 缓冲（无外置内存对比项）。', 'This configuration measures on-chip SRAM buffers only.') }}
                    </div>
                    <div class="mirui-bench-table-wrap">
                      <table class="mirui-bench-table">
                        <thead>
                          <tr>
                            <th>{{ t('像素算子', 'Operator') }}</th>
                            <th class="num">{{ t('片上 SRAM', 'SRAM') }}</th>
                            <th v-if="row.memoryWall.hasSimd" class="num">{{ t('SRAM · SIMD', 'SRAM · SIMD') }}</th>
                            <th v-if="row.memoryWall.hasExt" class="num">{{ t('外置内存', 'External RAM') }}</th>
                            <th v-if="row.memoryWall.hasExt && row.memoryWall.hasSimd" class="num">{{ t('外置 · SIMD', 'Ext · SIMD') }}</th>
                          </tr>
                        </thead>
                        <tbody>
                          <tr v-for="m in row.memoryWall.rows" :key="m.id">
                            <td><strong>{{ isZh ? m.labelZh : m.labelEn }}</strong></td>
                            <td class="num">{{ formatMpix(m.sram) }}</td>
                            <td v-if="row.memoryWall.hasSimd" class="num">
                              <template v-if="m.sramSimd !== null">
                                <strong>{{ formatMpix(m.sramSimd) }}</strong>
                                <span v-if="m.sramSimdGain" class="mirui-bench-mini-tag ok">
                                  {{ m.sramSimdGain.toFixed(1) }}×
                                </span>
                              </template>
                              <template v-else>—</template>
                            </td>
                            <td v-if="row.memoryWall.hasExt" class="num">
                              {{ formatMpix(m.ext) }}
                              <span v-if="m.wallRatio && m.wallRatio >= 1.5" class="mirui-bench-cell-sub">
                                ({{ m.wallRatio.toFixed(1) }}× {{ t('墙', 'wall') }})
                              </span>
                            </td>
                            <td v-if="row.memoryWall.hasExt && row.memoryWall.hasSimd" class="num">
                              <template v-if="m.extSimd !== null">
                                {{ formatMpix(m.extSimd) }}
                                <span v-if="m.extSimdGain" class="mirui-bench-mini-tag info">
                                  {{ m.extSimdGain.toFixed(2) }}×
                                </span>
                              </template>
                              <template v-else>—</template>
                            </td>
                          </tr>
                        </tbody>
                      </table>
                    </div>
                  </div>

                  <div v-else-if="row.result.submetrics?.length" class="mirui-bench-submetrics">
                    <div class="mirui-bench-submetrics-title">{{ t('细项实测指标', 'Detailed Submetrics') }}</div>
                    <div class="mirui-bench-submetric-grid">
                      <div v-for="(sm, idx) in row.result.submetrics" :key="idx" class="mirui-bench-submetric-item">
                        <span>{{ getSubmetricLabel(sm.label, isZh) }}</span>
                        <strong>{{ formatSubmetricVal(sm) }}</strong>
                      </div>
                    </div>
                  </div>
                </div>
              </div>

              <div v-if="row.snippet" class="mirui-bench-code-box">
                <div class="mirui-bench-code-head">
                  <code>{{ row.sourceFile }} · {{ row.id }}</code>
                  <button type="button" class="mirui-bench-copy-btn" @click="copySnippet(row)">
                    {{ copiedId === row.id ? t('已复制', 'Copied') : t('复制片段', 'Copy Snippet') }}
                  </button>
                </div>
                <pre class="mirui-bench-code"><code>{{ row.snippet }}</code></pre>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
