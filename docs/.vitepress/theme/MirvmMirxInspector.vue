<script setup>
import { computed, ref } from 'vue';

const props = defineProps({
  report: { type: Object, required: true },
  zh: { type: Boolean, default: true },
});

const emit = defineEmits(['select-preview']);

const subTab = ref('overview'); // 'overview' | 'assets' | 'disasm'
const disasmQuery = ref('');
const activeFnFilter = ref('');
const copied = ref(false);
const hoveredSegment = ref(null);

function formatBytes(n) {
  const v = Number(n) || 0;
  if (v >= 1024) return `${(v / 1024).toFixed(1)} KB`;
  return `${v} B`;
}

const ASSET_COLORS = {
  MRVM: '#6366f1',
  FONT: '#10b981',
  IMAGE: '#f59e0b',
  VECTOR: '#ec4899',
  I18N: '#0ea5e9',
  OVERHEAD: '#64748b',
};

const sizeBreakdown = computed(() => {
  const total = Math.max(1, Number(props.report.mirx_bytes) || 0);
  const mrvm = Math.max(0, Number(props.report.mrvm_bytes) || 0);
  const byKind = new Map();
  let assetSum = 0;
  for (const a of props.report.mirx_assets || []) {
    const kind = String(a.kind || 'ASSET').toUpperCase();
    const bytes = Number(a.bytes) || 0;
    byKind.set(kind, (byKind.get(kind) || 0) + bytes);
    assetSum += bytes;
  }
  const segs = [
    { id: 'MRVM', label: 'MRVM', bytes: mrvm, color: ASSET_COLORS.MRVM },
  ];
  for (const [kind, bytes] of byKind.entries()) {
    if (bytes <= 0) continue;
    segs.push({
      id: kind,
      label: kind,
      bytes,
      color: ASSET_COLORS[kind] || '#8b5cf6',
    });
  }
  const overhead = Math.max(0, total - mrvm - assetSum);
  if (overhead > 0) {
    segs.push({
      id: 'OVERHEAD',
      label: props.zh ? '容器头' : 'Header',
      bytes: overhead,
      color: ASSET_COLORS.OVERHEAD,
    });
  }
  const sum = segs.reduce((acc, s) => acc + s.bytes, 0) || 1;
  return segs.map(s => ({
    ...s,
    pct: Math.max(2, Math.round((s.bytes / sum) * 100)),
  }));
});

const assetRows = computed(() => {
  const list = [
    {
      kind: 'MRVM',
      name: 'playground.mrvm',
      bytes: Number(props.report.mrvm_bytes) || 0,
      color: ASSET_COLORS.MRVM,
    },
    ...(props.report.mirx_assets || []).map(a => {
      const kind = String(a.kind || 'ASSET').toUpperCase();
      return {
        kind,
        name: a.name || '(unnamed)',
        bytes: Number(a.bytes) || 0,
        color: ASSET_COLORS[kind] || '#8b5cf6',
      };
    }),
  ];
  const maxBytes = Math.max(1, ...list.map(x => x.bytes));
  return list.map(x => ({
    ...x,
    ratio: Math.max(4, Math.round((x.bytes / maxBytes) * 100)),
  }));
});

const parsedFunctions = computed(() => {
  const text = props.report.disasm || '';
  const fns = [];
  for (const line of text.split('\n')) {
    const named = line.match(/^fn\s+(#\d+)\s+'([^']+)'/);
    if (named) {
      fns.push({ id: named[1], label: named[2] });
      continue;
    }
    const plain = line.match(/^(?:fn|func)\s+([^\s(]+)/);
    if (plain) fns.push({ id: plain[1], label: plain[1] });
  }
  return fns;
});

const disasmLines = computed(() => {
  const raw = props.report.disasm || '';
  if (!raw) return [];
  const all = raw.split('\n');
  let lines = all;

  if (activeFnFilter.value) {
    const out = [];
    let capturing = false;
    for (const line of all) {
      const named = line.match(/^fn\s+(#\d+)\s+'([^']+)'/);
      const plain = line.match(/^(?:fn|func)\s+([^\s(]+)/);
      const key = named ? named[1] : plain?.[1];
      if (key) {
        capturing = key === activeFnFilter.value;
      }
      if (capturing) out.push(line);
    }
    lines = out;
  }

  const q = disasmQuery.value.trim().toLowerCase();
  if (q) {
    lines = lines.filter(l => l.toLowerCase().includes(q));
  }

  return lines.map((line, i) => {
    const isHeader = /^(?:fn|func|section|module|export|blueprint)/i.test(line.trim());
    const instMatch = line.match(/^(\s*)(\d+:|\b[0-9a-f]{4}:)?(\s*)([A-Za-z_][A-Za-z0-9_.]*)(.*)$/);
    if (!isHeader && instMatch) {
      return {
        idx: i + 1,
        isHeader: false,
        addr: instMatch[2] || '',
        op: instMatch[4] || '',
        args: instMatch[5] || '',
        raw: line,
      };
    }
    return { idx: i + 1, isHeader, raw: line };
  });
});

async function copyDisasm() {
  if (!props.report.disasm) return;
  try {
    await navigator.clipboard?.writeText(props.report.disasm);
    copied.value = true;
    setTimeout(() => { copied.value = false; }, 1600);
  } catch {
    copied.value = false;
  }
}
</script>

<template>
  <div class="mx-root">
    <!-- Top Proportional Size Bar + Sub-Navigation -->
    <div class="mx-top">
      <div class="mx-tabs" role="tablist">
        <button
          type="button"
          class="mx-tab"
          :class="{ active: subTab === 'overview' }"
          @click="subTab = 'overview'"
        >
          {{ zh ? '概览' : 'Overview' }}
        </button>
        <button
          type="button"
          class="mx-tab"
          :class="{ active: subTab === 'assets' }"
          @click="subTab = 'assets'"
        >
          {{ zh ? '资产包' : 'Assets' }}
          <small>{{ assetRows.length }}</small>
        </button>
        <button
          type="button"
          class="mx-tab"
          :class="{ active: subTab === 'disasm' }"
          @click="subTab = 'disasm'"
        >
          {{ zh ? 'MRVM 字节码' : 'Disasm' }}
          <small v-if="parsedFunctions.length">{{ parsedFunctions.length }}</small>
        </button>
      </div>
      <div class="mx-total-pill">
        <span>.mirx</span>
        <strong>{{ formatBytes(report.mirx_bytes) }}</strong>
      </div>
    </div>

    <!-- Proportional Stacked Size Visualization -->
    <div class="mx-bar-wrap">
      <div class="mx-stacked-bar">
        <div
          v-for="seg in sizeBreakdown"
          :key="seg.id"
          class="mx-seg"
          :class="{ dimmed: hoveredSegment && hoveredSegment !== seg.id }"
          :style="{ width: seg.pct + '%', backgroundColor: seg.color }"
          :title="`${seg.label}: ${formatBytes(seg.bytes)} (${seg.pct}%)`"
          @mouseenter="hoveredSegment = seg.id"
          @mouseleave="hoveredSegment = null"
        ></div>
      </div>
      <div class="mx-legend">
        <span
          v-for="seg in sizeBreakdown"
          :key="seg.id + '-leg'"
          class="mx-leg-item"
          :class="{ active: hoveredSegment === seg.id }"
          @mouseenter="hoveredSegment = seg.id"
          @mouseleave="hoveredSegment = null"
        >
          <i :style="{ backgroundColor: seg.color }"></i>
          <span>{{ seg.label }}</span>
          <small>{{ formatBytes(seg.bytes) }}</small>
        </span>
      </div>
    </div>

    <!-- TAB 1: Overview -->
    <div v-if="subTab === 'overview'" class="mx-body mx-overview">
      <div class="mx-kpis">
        <div class="mx-kpi">
          <span class="mx-kpi-k">MRVM</span>
          <strong>{{ formatBytes(report.mrvm_bytes) }}</strong>
        </div>
        <div class="mx-kpi">
          <span class="mx-kpi-k">{{ zh ? '函数 / 蓝图' : 'Fns / BPs' }}</span>
          <strong>{{ report.fn_count }} / {{ report.blueprint_count }}</strong>
        </div>
        <div class="mx-kpi">
          <span class="mx-kpi-k">{{ zh ? '模型 / 预览' : 'Models / Previews' }}</span>
          <strong>{{ report.models?.length || 0 }} / {{ report.previews?.length || 0 }}</strong>
        </div>
        <div class="mx-kpi">
          <span class="mx-kpi-k">{{ zh ? '调度 (S/T/I)' : 'Sched (S/T/I)' }}</span>
          <strong>{{ report.systems || 0 }}/{{ report.timers || 0 }}/{{ report.installs || 0 }}</strong>
        </div>
      </div>

      <div class="mx-sec-grid">
        <div class="mx-sec">
          <div class="mx-sec-title">{{ zh ? '沙箱能力声明' : 'Sandbox Capabilities' }}</div>
          <div class="mx-pill-wrap">
            <span v-if="!report.capabilities?.length" class="mx-empty">
              {{ zh ? '纯 UI（无额外特权）' : 'Pure UI (zero host privileges)' }}
            </span>
            <span v-for="cap in report.capabilities" :key="cap" class="mx-cap-pill">
              <svg width="10" height="10" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M8 1.5L13.5 4v4c0 3.4-2.3 5.7-5.5 6.8C4.8 13.7 2.5 11.4 2.5 8V4L8 1.5z" stroke="currentColor" stroke-width="1.5" />
              </svg>
              {{ cap }}
            </span>
          </div>
        </div>

        <div class="mx-sec">
          <div class="mx-sec-title">{{ zh ? '导出符号' : 'Exports' }}</div>
          <div class="mx-pill-wrap">
            <span v-for="m in report.models" :key="'m-' + m" class="mx-sym-pill model">#[model] {{ m }}</span>
            <span v-for="c in report.composes" :key="'c-' + c" class="mx-sym-pill compose">#[compose] {{ c }}</span>
            <button
              v-for="(p, idx) in report.previews"
              :key="'p-' + p.name + '-' + idx"
              type="button"
              class="mx-sym-pill preview"
              @click="emit('select-preview', idx)"
            >
              #[preview] {{ p.name }}
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- TAB 2: Assets -->
    <div v-else-if="subTab === 'assets'" class="mx-body mx-assets">
      <div v-for="(row, i) in assetRows" :key="i" class="mx-asset-row">
        <span class="mx-asset-kind" :style="{ '--ac': row.color }">{{ row.kind }}</span>
        <span class="mx-asset-name">{{ row.name }}</span>
        <div class="mx-asset-bar">
          <div :style="{ width: row.ratio + '%', backgroundColor: row.color }"></div>
        </div>
        <code class="mx-asset-bytes">{{ formatBytes(row.bytes) }}</code>
      </div>
    </div>

    <!-- TAB 3: MRVM Disassembly -->
    <div v-else class="mx-body mx-disasm-pane">
      <div class="mx-disasm-bar">
        <div class="mx-fn-chips">
          <button
            type="button"
            class="mx-fn-chip"
            :class="{ active: !activeFnFilter }"
            @click="activeFnFilter = ''"
          >
            {{ zh ? '全部' : 'All' }}
          </button>
          <button
            v-for="fn in parsedFunctions.slice(0, 8)"
            :key="fn.id"
            type="button"
            class="mx-fn-chip"
            :class="{ active: activeFnFilter === fn.id }"
            @click="activeFnFilter = activeFnFilter === fn.id ? '' : fn.id"
          >
            {{ fn.label }}
          </button>
        </div>
        <div class="mx-disasm-tools">
          <input
            v-model="disasmQuery"
            type="text"
            class="mx-disasm-search"
            :placeholder="zh ? '筛选指令…' : 'Filter ops…'"
          />
          <button type="button" class="mx-copy-btn" @click="copyDisasm">
            {{ copied ? (zh ? '已复制' : 'Copied') : (zh ? '复制' : 'Copy') }}
          </button>
        </div>
      </div>
      <div class="mx-disasm-code">
        <div v-for="l in disasmLines" :key="l.idx" class="mx-dl" :class="{ head: l.isHeader }">
          <span class="mx-dl-n">{{ l.idx }}</span>
          <template v-if="!l.isHeader && l.op">
            <span v-if="l.addr" class="mx-dl-addr">{{ l.addr }}</span>
            <span class="mx-dl-op">{{ l.op }}</span>
            <span class="mx-dl-args">{{ l.args }}</span>
          </template>
          <span v-else class="mx-dl-raw">{{ l.raw }}</span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mx-root { display: flex; flex-direction: column; gap: 8px; height: 100%; min-height: 0; }
.mx-top { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex: 0 0 auto; }
.mx-tabs { display: inline-flex; align-items: center; gap: 2px; padding: 2px; border-radius: 7px; background: var(--site-panel-2); border: 1px solid var(--site-rule); }
.mx-tab {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 8px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--site-muted);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mx-tab:hover { color: var(--site-ink); }
.mx-tab.active { background: var(--site-panel); color: var(--site-ink); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.1); }
.mx-tab small { font: 600 9.5px/1 var(--font-mono); color: var(--site-faint); }
.mx-total-pill { display: inline-flex; align-items: center; gap: 5px; font: 550 11px/1 var(--font-mono); color: var(--site-muted); }
.mx-total-pill strong { color: var(--site-ink); }

.mx-bar-wrap { display: flex; flex-direction: column; gap: 5px; flex: 0 0 auto; }
.mx-stacked-bar { display: flex; height: 7px; border-radius: 999px; overflow: hidden; gap: 1.5px; background: var(--site-panel-2); }
.mx-seg { height: 100%; transition: opacity 150ms ease, filter 150ms ease; cursor: default; }
.mx-seg.dimmed { opacity: 0.35; }
.mx-legend { display: flex; flex-wrap: wrap; gap: 8px; font: 500 10.5px/1.2 var(--font-mono); color: var(--site-muted); }
.mx-leg-item { display: inline-flex; align-items: center; gap: 4px; transition: color 120ms ease; cursor: default; }
.mx-leg-item.active { color: var(--site-ink); font-weight: 600; }
.mx-leg-item i { width: 7px; height: 7px; border-radius: 2px; display: inline-block; }
.mx-leg-item small { color: var(--site-faint); }

.mx-body { flex: 1 1 0; min-height: 0; overflow: auto; }
.mx-overview { display: flex; flex-direction: column; gap: 8px; }
.mx-kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(110px, 1fr)); gap: 6px; }
.mx-kpi { display: flex; flex-direction: column; gap: 3px; padding: 7px 9px; border-radius: 8px; border: 1px solid var(--site-rule); background: var(--site-panel-2); }
.mx-kpi-k { font: 550 10px/1.2 var(--font-mono); color: var(--site-faint); }
.mx-kpi strong { font: 650 13px/1.2 var(--font-mono); color: var(--site-ink); }

.mx-sec-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr)); gap: 8px; }
.mx-sec { display: flex; flex-direction: column; gap: 5px; padding: 8px 9px; border-radius: 8px; border: 1px solid var(--site-rule); background: var(--site-panel-2); }
.mx-sec-title { font: 600 10px/1.2 var(--font-mono); color: var(--site-faint); }
.mx-pill-wrap { display: flex; flex-wrap: wrap; gap: 4px; }
.mx-empty { font: 500 11px/1.3 var(--font-ui, sans-serif); color: var(--site-muted); }
.mx-cap-pill { display: inline-flex; align-items: center; gap: 4px; padding: 2px 6px; border-radius: 5px; background: rgba(16, 185, 129, 0.12); color: #10b981; font: 600 10px/1.3 var(--font-mono); }
.mx-sym-pill { padding: 2px 6px; border-radius: 5px; border: 1px solid var(--site-rule-strong); background: var(--site-panel); font: 550 10px/1.3 var(--font-mono); color: var(--site-ink); }
.mx-sym-pill.model { border-color: rgba(168, 85, 247, 0.35); color: #a855f7; }
.mx-sym-pill.compose { border-color: rgba(14, 165, 233, 0.35); color: #0284c7; }
.mx-sym-pill.preview { border-color: color-mix(in srgb, var(--vp-c-brand-1) 45%, transparent); color: var(--vp-c-brand-1); cursor: pointer; }
.mx-sym-pill.preview:hover { background: var(--site-blue-wash); }

.mx-assets { display: flex; flex-direction: column; gap: 5px; }
.mx-asset-row { display: grid; grid-template-columns: 62px minmax(90px, 1fr) minmax(60px, 120px) 60px; align-items: center; gap: 8px; padding: 5px 8px; border-radius: 7px; background: var(--site-panel-2); border: 1px solid var(--site-rule); font: 500 11px/1.2 var(--font-mono); }
.mx-asset-kind { padding: 2px 5px; border-radius: 4px; background: color-mix(in srgb, var(--ac) 16%, transparent); color: var(--ac); font-weight: 650; font-size: 9.5px; text-align: center; }
.mx-asset-name { color: var(--site-ink); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mx-asset-bar { height: 5px; border-radius: 999px; background: color-mix(in srgb, var(--site-rule-strong) 55%, transparent); overflow: hidden; }
.mx-asset-bar > div { height: 100%; border-radius: 999px; }
.mx-asset-bytes { text-align: right; color: var(--site-muted); font-size: 10.5px; }

.mx-disasm-pane { display: flex; flex-direction: column; gap: 6px; }
.mx-disasm-bar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 6px; flex: 0 0 auto; }
.mx-fn-chips { display: flex; flex-wrap: wrap; gap: 4px; }
.mx-fn-chip { height: 21px; padding: 0 7px; border-radius: 5px; border: 1px solid var(--site-rule-strong); background: var(--site-panel-2); color: var(--site-muted); font: 550 10px/1 var(--font-mono); cursor: pointer; }
.mx-fn-chip.active { border-color: var(--vp-c-brand-1); background: var(--site-blue-wash); color: var(--site-blue-ink); }
.mx-disasm-tools { display: inline-flex; align-items: center; gap: 5px; }
.mx-disasm-search { height: 22px; width: 112px; padding: 0 7px; border-radius: 5px; border: 1px solid var(--site-rule-strong); background: var(--site-panel-2); color: var(--site-ink); font: 500 10.5px/1 var(--font-mono); outline: none; }
.mx-disasm-search:focus { border-color: var(--vp-c-brand-1); }
.mx-copy-btn { height: 22px; padding: 0 7px; border-radius: 5px; border: 1px solid var(--site-rule-strong); background: var(--site-panel); color: var(--site-ink); font: 550 10px/1 var(--font-ui, sans-serif); cursor: pointer; }
.mx-copy-btn:hover { background: var(--site-hover); }

.mx-disasm-code { flex: 1 1 0; min-height: 70px; overflow: auto; padding: 6px 8px; border-radius: 7px; border: 1px solid var(--site-rule-strong); background: var(--code-bg); font: 450 10.5px/1.5 var(--font-mono); }
.mx-dl { display: flex; gap: 8px; white-space: pre; }
.mx-dl.head { margin-top: 4px; color: var(--vp-c-brand-1); font-weight: 600; }
.mx-dl-n { min-width: 24px; text-align: right; color: var(--site-faint); user-select: none; }
.mx-dl-addr { color: var(--site-faint); }
.mx-dl-op { color: #10b981; font-weight: 600; }
.mx-dl-args { color: var(--code-ink); }
.mx-dl-raw { color: var(--code-ink); }
</style>
