<script setup>
import { computed, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import {
  CATEGORY_TABS,
  PHASE_KEYS,
  PILLAR_COLORS,
  SCENES_CATALOG,
  buildMirvmSections,
  buildRowsForLayer,
  buildSameTierCompare,
  formatFps,
  formatNs,
  formatOpsPerSec,
  formatSpeedup,
  formatThroughput,
  formatUs,
  getBaselineLayer,
  getDefaultLayer,
  getProfile,
  getTierMeta,
} from './tuning-benchmark.mjs';

const props = defineProps({
  profile: { type: String, default: '' },
  compare: { type: String, default: '' },
  defaultLayer: { type: String, default: '' },
  defaultTab: { type: String, default: 'composite' },
});

const { lang } = useData();
const isZh = computed(() => !String(lang.value || '').toLowerCase().startsWith('en'));

const isCompareMode = computed(() => Boolean(props.compare && props.compare.trim()));
const activeProfile = computed(() => (props.profile ? getProfile(props.profile) : null));
const isMirvmMode = computed(() => activeProfile.value?.kind === 'mirvm-host');

// Device profile state
const selectedLayerId = ref(props.defaultLayer || '');
watch(
  () => [props.profile, props.defaultLayer],
  () => {
    const def = getDefaultLayer(activeProfile.value, props.defaultLayer);
    selectedLayerId.value = def ? def.id : '';
  },
  { immediate: true },
);

const activeLayer = computed(() => {
  if (!activeProfile.value || activeProfile.value.kind !== 'device-profile') return null;
  return getDefaultLayer(activeProfile.value, selectedLayerId.value);
});

const baselineLayer = computed(() => getBaselineLayer(activeProfile.value, activeLayer.value));
const activeTierMeta = computed(() => (activeLayer.value ? getTierMeta(activeLayer.value.tier) : null));

const activeTab = ref(props.defaultTab || 'composite');
const metricMode = ref('latency'); // 'latency' | 'fps' | 'throughput'
const percentileMode = ref('avg'); // 'avg' | 'p95' | 'p99'
const detailMode = ref('phases'); // 'phases' | 'baseline'
const expandedIds = ref(new Set());
const showDirtyOverlay = ref(true);
const copiedId = ref('');

const rows = computed(() => {
  if (!activeProfile.value || !activeLayer.value) return [];
  return buildRowsForLayer(activeProfile.value, activeLayer.value, activeTab.value);
});

const layerScoreDeltaPct = (layer) => {
  const base = getBaselineLayer(activeProfile.value, layer);
  if (!base) return null;
  const a = Number(base.scorecard?.totalScore || 0);
  const b = Number(layer.scorecard?.totalScore || 0);
  if (a <= 0 || b <= 0) return null;
  return ((b - a) / a) * 100;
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

const rowTimingValue = (row) => {
  const t = row.result?.timing;
  if (!t) return '—';
  if (percentileMode.value === 'p95') return formatUs(t.p95Us);
  if (percentileMode.value === 'p99') return formatUs(t.p99Us);
  return formatUs(t.avgUs);
};

const rowPrimaryMetric = (row) => {
  if (metricMode.value === 'fps') return formatFps(row.result?.timing?.fps);
  if (metricMode.value === 'throughput') return formatThroughput(row.result?.throughput);
  return rowTimingValue(row);
};

const rowSecondaryMetric = (row) => {
  if (metricMode.value === 'latency') {
    if (row.category === 'vm_parity' || row.category === 'diagnostics') {
      return formatThroughput(row.result?.throughput);
    }
    return formatFps(row.result?.timing?.fps);
  }
  return rowTimingValue(row);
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

// Compare mode state
const compareIds = computed(() =>
  String(props.compare || '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean),
);
const compareData = computed(() => buildSameTierCompare(compareIds.value));
const compareTab = ref('composite');
const filteredCompareRows = computed(() => {
  const tab = CATEGORY_TABS.find((t) => t.id === compareTab.value);
  const allowed = tab ? new Set(tab.categories) : null;
  return (compareData.value.compareRows || []).filter(
    (r) => !allowed || allowed.has(r.category),
  );
});

// mirvm-host mode state
const mirvmSections = computed(() => buildMirvmSections(activeProfile.value));
const activeMirvmSection = ref('all');
const visibleMirvmSections = computed(() => {
  if (activeMirvmSection.value === 'all') return mirvmSections.value;
  return mirvmSections.value.filter((s) => s.id === activeMirvmSection.value);
});

const tierBadgeText = (tierId) => {
  const meta = getTierMeta(tierId);
  if (!meta) return tierId;
  return `${meta.label}`;
};

const labelText = (zh, en) => (isZh.value ? zh : en);
</script>

<template>
  <!-- =================================================================== -->
  <!-- MODE 1: Tier-Honest Multi-Chip Compare                              -->
  <!-- =================================================================== -->
  <div v-if="isCompareMode" class="mirui-tool-card mirui-bench-root">
    <div class="mirui-bench-head">
      <div>
        <div class="mirui-bench-eyebrow">
          mirui Bench · Score v{{ SCENES_CATALOG.scoreVersion }} · v{{ SCENES_CATALOG.miruiVersion }}
        </div>
        <h3 class="mirui-bench-title">
          {{ labelText('跨芯片实机基准总览（分档评分 + 同口径对比）', 'Cross-Chip Silicon Benchmark Overview (Tier-Scoped & Same-Tier Compare)') }}
        </h3>
      </div>
      <span class="mirui-bench-pill mirui-bench-pill-verified">
        ✓ {{ labelText('全项 FNV-64 帧缓冲比特一致', '100% FNV-64 Bit-Exact Verified') }}
      </span>
    </div>

    <!-- Native-Tier Scorecards (never mixed on a single bar) -->
    <div class="mirui-bench-native-grid">
      <div
        v-for="card in compareData.nativeCards"
        :key="card.profileId"
        class="mirui-bench-native-card"
      >
        <div class="mirui-bench-native-top">
          <div>
            <div class="mirui-bench-native-chip">{{ isZh ? card.titleZh : card.titleEn }}</div>
            <div class="mirui-bench-native-layer">
              {{ isZh ? card.layer?.labelZh : card.layer?.labelEn }}
            </div>
          </div>
          <span class="mirui-bench-tier-badge">
            {{ tierBadgeText(card.layer?.tier) }}
          </span>
        </div>

        <div class="mirui-bench-score-row">
          <div class="mirui-bench-score-big">
            <span class="mirui-bench-score-num">{{ card.layer?.scorecard?.totalScore ?? '—' }}</span>
            <span class="mirui-bench-score-unit">{{ labelText('档位总分', 'Tier Score') }}</span>
          </div>
          <div class="mirui-bench-stab-box">
            <span class="mirui-bench-stab-label">{{ labelText('稳定性', 'Stability') }}</span>
            <span class="mirui-bench-stab-val">{{ card.layer?.scorecard?.stability ?? '—' }}<small>/100</small></span>
          </div>
        </div>

        <div class="mirui-bench-pillars-mini">
          <div
            v-for="p in card.layer?.scorecard?.pillars || []"
            :key="p.id"
            class="mirui-bench-pillar-mini"
          >
            <div class="mirui-bench-pillar-mini-head">
              <span>{{ isZh ? p.labelZh : p.labelEn }}</span>
              <strong>{{ p.score }}</strong>
            </div>
            <div class="mirui-bench-bar-track">
              <div
                class="mirui-bench-bar-fill"
                :style="{
                  width: `${Math.min(100, Math.max(4, (p.score / 1000) * 100))}%`,
                  background: PILLAR_COLORS[p.id] || '#3b82f6',
                }"
              />
            </div>
          </div>
        </div>
      </div>
    </div>

    <div class="mirui-bench-honesty-note">
      {{
        labelText(
          '注：不同档位分辨率像素量相差 7.9×（360×360 vs 128×128），各芯片主档位总分独立计分；下方横向对比表严格锁定同一分辨率与同一套输入脚本。',
          'Note: Embedded (360×360) renders 7.9× more pixels than Compact (128×128), so native tier scores are scoped independently. The table below compares identical workloads on the same viewport tier.'
        )
      }}
    </div>

    <!-- Same-Tier Apples-to-Apples Table -->
    <div v-if="compareData.commonTier && compareData.compareRows.length" class="mirui-bench-same-tier">
      <div class="mirui-bench-toolbar">
        <div class="mirui-bench-same-label">
          <strong>{{ labelText('同口径横向实测：', 'Apples-to-Apples Same-Tier:') }}</strong>
          <span class="mirui-bench-tier-badge">{{ tierBadgeText(compareData.commonTier) }}</span>
        </div>
        <div class="mirui-bench-tabs">
          <button
            v-for="tab in CATEGORY_TABS"
            :key="tab.id"
            type="button"
            class="mirui-bench-tab"
            :class="{ active: compareTab === tab.id }"
            @click="compareTab = tab.id"
          >
            {{ isZh ? tab.labelZh : tab.labelEn }}
          </button>
        </div>
      </div>

      <div class="mirui-bench-table-wrap">
        <table class="mirui-bench-table">
          <thead>
            <tr>
              <th>{{ labelText('基准项', 'Benchmark') }}</th>
              <th v-for="cl in compareData.commonLayers" :key="cl.profileId" class="num">
                {{ cl.chip.toUpperCase() }}
                <small class="mirui-bench-th-sub">{{ isZh ? cl.layer?.labelZh : cl.layer?.labelEn }}</small>
              </th>
              <th class="num">{{ labelText('相对倍率', 'Ratio') }}</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="row in filteredCompareRows" :key="row.id">
              <td>
                <div class="mirui-bench-cell-title">{{ isZh ? row.spec?.titleZh : row.spec?.titleEn }}</div>
                <code class="mirui-bench-cell-id">{{ row.id }}</code>
              </td>
              <td v-for="entry in row.entries" :key="entry.profileId" class="num">
                <div class="mirui-bench-cell-val">{{ formatUs(entry.result?.timing?.avgUs) }}</div>
                <div class="mirui-bench-cell-sub">
                  {{
                    row.category === 'vm_parity' || row.category === 'diagnostics'
                      ? formatThroughput(entry.result?.throughput)
                      : formatFps(entry.result?.timing?.fps)
                  }}
                </div>
              </td>
              <td class="num">
                <span v-if="row.ratio" class="mirui-bench-ratio-badge" :class="{ fast: row.ratio >= 1.05 }">
                  {{ row.ratio.toFixed(2) }}×
                </span>
                <span v-else>—</span>
              </td>
            </tr>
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
          {{ labelText('mirvm 9 维性能与压力基准（宿主机实测）', 'mirvm 9-Dimension Performance & Stress Benchmarks (Host)') }}
        </h3>
      </div>
      <span class="mirui-bench-pill mirui-bench-pill-verified">
        ✓ {{ labelText('mirui-test-support 堆分配精确计数', 'Exact Alloc Tracking') }}
      </span>
    </div>

    <div class="mirui-bench-layer-pills">
      <button
        type="button"
        class="mirui-bench-layer-pill"
        :class="{ active: activeMirvmSection === 'all' }"
        @click="activeMirvmSection = 'all'"
      >
        {{ labelText('全部 9 维', 'All 9 Dimensions') }}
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
              <th>{{ labelText('测试项', 'Case') }}</th>
              <th class="num">Avg</th>
              <th class="num">P50</th>
              <th class="num">P95</th>
              <th class="num">P99</th>
              <th class="num">{{ labelText('吞吐', 'Ops/s') }}</th>
              <th>{{ labelText('备注与不变量', 'Notes & Invariants') }}</th>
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
  <!-- MODE 3: Single Device Profile (Interactive Optimization Layers)     -->
  <!-- =================================================================== -->
  <div v-else-if="activeProfile && activeLayer" class="mirui-tool-card mirui-bench-root">
    <!-- Hero Scorecard -->
    <div class="mirui-bench-hero">
      <div class="mirui-bench-hero-left">
        <div class="mirui-bench-eyebrow">
          mirui Bench · Score v{{ SCENES_CATALOG.scoreVersion }} · v{{ activeProfile.miruiVersion }}
        </div>
        <h3 class="mirui-bench-title">
          {{ isZh ? activeProfile.titleZh : activeProfile.titleEn }}
        </h3>
        <div class="mirui-bench-hw-chips">
          <span v-for="(val, key) in activeProfile.hardware || {}" :key="key" class="mirui-bench-hw-chip">
            <strong>{{ key }}:</strong> {{ val }}
          </span>
        </div>
      </div>

      <div class="mirui-bench-hero-score">
        <span class="mirui-bench-tier-badge">{{ tierBadgeText(activeLayer.tier) }}</span>
        <div class="mirui-bench-score-num">{{ activeLayer.scorecard?.totalScore ?? '—' }}</div>
        <div class="mirui-bench-hero-sub">
          <span>mirui Score v1</span>
          <span class="mirui-bench-stab-pill">
            {{ labelText('稳定性', 'Stability') }} {{ activeLayer.scorecard?.stability ?? '—' }}/100
          </span>
        </div>
      </div>
    </div>

    <!-- Optimization Layer Selector Pills -->
    <div class="mirui-bench-layer-pills">
      <button
        v-for="layer in activeProfile.layers"
        :key="layer.id"
        type="button"
        class="mirui-bench-layer-pill"
        :class="{ active: activeLayer.id === layer.id }"
        @click="selectedLayerId = layer.id"
      >
        <span class="mirui-bench-layer-label">{{ isZh ? layer.labelZh : layer.labelEn }}</span>
        <span class="mirui-bench-layer-score">{{ layer.scorecard?.totalScore }}</span>
        <span
          v-if="layerScoreDeltaPct(layer) !== null"
          class="mirui-bench-layer-delta"
          :class="{ pos: layerScoreDeltaPct(layer) > 0.5 }"
        >
          {{ layerScoreDeltaPct(layer) >= 0 ? '+' : '' }}{{ layerScoreDeltaPct(layer).toFixed(0) }}%
        </span>
      </button>
    </div>

    <!-- Active Layer Build Context & Notes -->
    <div v-if="activeLayer.notesZh || activeLayer.buildFlags" class="mirui-bench-layer-meta">
      <div v-if="activeLayer.notesZh || activeLayer.notesEn" class="mirui-bench-layer-note">
        {{ isZh ? activeLayer.notesZh : activeLayer.notesEn }}
      </div>
      <div v-if="activeLayer.buildFlags" class="mirui-bench-flags">
        <code>{{ activeLayer.buildFlags }}</code>
      </div>
    </div>

    <!-- 4 Pillar Score Bars -->
    <div class="mirui-bench-pillars">
      <div
        v-for="p in activeLayer.scorecard?.pillars || []"
        :key="p.id"
        class="mirui-bench-pillar-card"
      >
        <div class="mirui-bench-pillar-top">
          <span class="mirui-bench-pillar-name">{{ isZh ? p.labelZh : p.labelEn }}</span>
          <span class="mirui-bench-pillar-wt">{{ Math.round(p.weight * 100) }}%</span>
        </div>
        <div class="mirui-bench-pillar-nums">
          <strong>{{ p.score }}</strong>
          <span>S:{{ p.stability }}</span>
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

    <!-- Controls Toolbar -->
    <div class="mirui-bench-toolbar">
      <div class="mirui-bench-tabs">
        <button
          v-for="tab in CATEGORY_TABS"
          :key="tab.id"
          type="button"
          class="mirui-bench-tab"
          :class="{ active: activeTab === tab.id }"
          @click="activeTab = tab.id"
        >
          {{ isZh ? tab.labelZh : tab.labelEn }}
        </button>
      </div>

      <div class="mirui-bench-toggles">
        <div class="mirui-bench-seg">
          <button type="button" :class="{ active: metricMode === 'latency' }" @click="metricMode = 'latency'">
            {{ labelText('耗时', 'Time') }}
          </button>
          <button type="button" :class="{ active: metricMode === 'fps' }" @click="metricMode = 'fps'">
            FPS
          </button>
          <button type="button" :class="{ active: metricMode === 'throughput' }" @click="metricMode = 'throughput'">
            {{ labelText('吞吐', 'Rate') }}
          </button>
        </div>

        <div v-if="metricMode === 'latency'" class="mirui-bench-seg">
          <button type="button" :class="{ active: percentileMode === 'avg' }" @click="percentileMode = 'avg'">Avg</button>
          <button type="button" :class="{ active: percentileMode === 'p95' }" @click="percentileMode = 'p95'">P95</button>
          <button type="button" :class="{ active: percentileMode === 'p99' }" @click="percentileMode = 'p99'">P99</button>
        </div>

        <div class="mirui-bench-seg">
          <button type="button" :class="{ active: detailMode === 'phases' }" @click="detailMode = 'phases'">
            {{ labelText('6阶段栈', '6-Phase') }}
          </button>
          <button
            v-if="baselineLayer"
            type="button"
            :class="{ active: detailMode === 'baseline' }"
            @click="detailMode = 'baseline'"
          >
            {{ labelText('基线对比', 'vs Base') }}
          </button>
        </div>
      </div>
    </div>

    <!-- Phase Color Legend (shown when 6-phase mode active on visual tabs) -->
    <div v-if="detailMode === 'phases' && activeTab !== 'core_ecs'" class="mirui-bench-phase-legend">
      <span v-for="ph in PHASE_KEYS" :key="ph.key" class="mirui-bench-legend-item">
        <i :style="{ background: ph.color }" />
        {{ isZh ? ph.labelZh : ph.labelEn }}
      </span>
    </div>

    <!-- Benchmark Rows -->
    <div class="mirui-bench-rows">
      <div
        v-for="row in rows"
        :key="row.id"
        class="mirui-bench-row"
        :class="{ open: expandedIds.has(row.id) }"
      >
        <button type="button" class="mirui-bench-row-head" @click="toggleExpand(row.id)">
          <div class="mirui-bench-row-info">
            <div class="mirui-bench-row-title-line">
              <span class="mirui-bench-row-title">{{ isZh ? row.spec?.titleZh : row.spec?.titleEn }}</span>
              <code class="mirui-bench-row-id">{{ row.id }}</code>
              <span v-if="row.spec?.visual && row.hashVerified" class="mirui-bench-hash-ok" :title="`FNV-64: ${row.result.fbHash}`">
                ✓ FNV-64
              </span>
            </div>
            <div class="mirui-bench-row-summary">{{ isZh ? row.spec?.summaryZh : row.spec?.summaryEn }}</div>
          </div>

          <div class="mirui-bench-row-viz">
            <!-- 6-phase stacked bar -->
            <template v-if="detailMode === 'phases' && row.phaseSegments.length">
              <div class="mirui-bench-phase-bar" :title="row.phaseSegments.map(s => `${isZh ? s.labelZh : s.labelEn}: ${formatUs(s.us)}`).join(' · ')">
                <div
                  v-for="seg in row.phaseSegments"
                  :key="seg.key"
                  class="mirui-bench-phase-seg"
                  :style="{ width: `${seg.pct}%`, background: seg.color }"
                />
              </div>
              <div class="mirui-bench-viz-caption">
                <span v-if="row.result.dirty?.avgPx > 0">
                  {{ labelText('脏区', 'Dirty') }} {{ (row.result.dirty.ratio * 100).toFixed(0) }}%
                </span>
                <span v-if="row.speedup" class="mirui-bench-speedup-inline">
                  {{ formatSpeedup(row.speedup) }}
                </span>
              </div>
            </template>

            <!-- Baseline comparison badge -->
            <template v-else-if="row.speedup">
              <div class="mirui-bench-baseline-cmp">
                <span class="mirui-bench-base-old">{{ formatUs(row.baselineAvgUs) }}</span>
                <span class="mirui-bench-base-arrow">→</span>
                <span class="mirui-bench-ratio-badge" :class="{ fast: row.speedup >= 1.03 }">
                  {{ formatSpeedup(row.speedup) }}
                </span>
              </div>
            </template>

            <!-- Non-visual or baseline layer caption -->
            <template v-else>
              <div class="mirui-bench-viz-caption">
                <span>P99 {{ formatUs(row.result?.timing?.p99Us) }}</span>
                <span v-if="row.scoreItem">{{ labelText('单项分', 'Pts') }} {{ row.scoreItem.score }}</span>
              </div>
            </template>
          </div>

          <div class="mirui-bench-row-metrics">
            <div class="mirui-bench-row-primary">{{ rowPrimaryMetric(row) }}</div>
            <div class="mirui-bench-row-secondary">{{ rowSecondaryMetric(row) }}</div>
          </div>

          <span class="mirui-bench-chevron" aria-hidden="true">▾</span>
        </button>

        <!-- Expandable Inspector Drawer -->
        <div v-if="expandedIds.has(row.id)" class="mirui-bench-drawer">
          <div class="mirui-bench-drawer-grid" :class="{ 'no-visual': !row.png }">
            <!-- Visual Framebuffer Snapshot + SVG Dirty Rect Overlay -->
            <div v-if="row.png && activeTierMeta" class="mirui-bench-preview-col">
              <div class="mirui-bench-preview-head">
                <span class="mirui-bench-preview-cap">
                  {{ activeTierMeta.width }}×{{ activeTierMeta.height }} {{ activeTierMeta.format }}
                </span>
                <button
                  v-if="row.dirtyRects.length"
                  type="button"
                  class="mirui-bench-overlay-toggle"
                  :class="{ active: showDirtyOverlay }"
                  @click="showDirtyOverlay = !showDirtyOverlay"
                >
                  {{ showDirtyOverlay ? labelText('隐藏脏区框', 'Hide Dirty') : labelText('显示脏区框', 'Show Dirty') }}
                </button>
              </div>
              <div class="mirui-bench-preview-stage">
                <img
                  :src="withBase(row.png)"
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
                <code>FNV-64 {{ row.result.fbHash }}</code>
                <span v-if="activeLayer.quadAaMode" class="mirui-bench-mini-tag info">{{ activeLayer.quadAaMode }}</span>
              </div>
            </div>

            <!-- Detailed Telemetry & Submetrics -->
            <div class="mirui-bench-stats-col">
              <div class="mirui-bench-kv-grid">
                <div class="mirui-bench-kv">
                  <span>Avg / P50</span>
                  <strong>{{ formatUs(row.result.timing.avgUs) }} / {{ formatUs(row.result.timing.p50Us) }}</strong>
                </div>
                <div class="mirui-bench-kv">
                  <span>P95 / P99</span>
                  <strong>{{ formatUs(row.result.timing.p95Us) }} / {{ formatUs(row.result.timing.p99Us) }}</strong>
                </div>
                <div class="mirui-bench-kv">
                  <span>{{ labelText('帧间抖动 (MAD)', 'Jitter (MAD)') }}</span>
                  <strong>{{ formatUs(row.result.timing.jitterUs) }}</strong>
                </div>
                <div class="mirui-bench-kv">
                  <span>{{ labelText('尖峰率 / 达标率', 'Spike / ≤30fps') }}</span>
                  <strong>{{ (row.result.timing.spikeRatio * 100).toFixed(1) }}% / {{ row.result.timing.within30FpsPct.toFixed(0) }}%</strong>
                </div>
              </div>

              <!-- 6-phase numeric breakdown -->
              <div v-if="row.phaseSegments.length" class="mirui-bench-phase-nums">
                <div v-for="seg in row.phaseSegments" :key="seg.key" class="mirui-bench-phase-chip">
                  <i :style="{ background: seg.color }" />
                  <span>{{ isZh ? seg.labelZh : seg.labelEn }}</span>
                  <strong>{{ formatUs(seg.us) }}</strong>
                </div>
              </div>

              <!-- Submetrics (Memory Wall SRAM vs PSRAM vs PIE SIMD, VM vs Native, Idle/HitTest) -->
              <div v-if="row.result.submetrics?.length" class="mirui-bench-submetrics">
                <div class="mirui-bench-submetrics-title">{{ labelText('细项实测指标', 'Detailed Submetrics') }}</div>
                <div class="mirui-bench-submetric-grid">
                  <div v-for="(sm, idx) in row.result.submetrics" :key="idx" class="mirui-bench-submetric-item">
                    <code>{{ sm.label }}</code>
                    <strong>{{ formatSubmetricVal(sm) }}</strong>
                  </div>
                </div>
              </div>
            </div>
          </div>

          <!-- Source Snippet -->
          <div v-if="row.snippet" class="mirui-bench-code-box">
            <div class="mirui-bench-code-head">
              <code>{{ row.sourceFile }}</code>
              <button type="button" class="mirui-bench-copy-btn" @click="copySnippet(row)">
                {{ copiedId === row.id ? labelText('已复制', 'Copied') : labelText('复制片段', 'Copy Snippet') }}
              </button>
            </div>
            <pre class="mirui-bench-code"><code>{{ row.snippet }}</code></pre>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
