<script setup>
import { computed, ref } from 'vue';

const props = defineProps({
  nodes: { type: Array, default: () => [] },
  selectedEntity: { type: Number, default: null },
  zh: { type: Boolean, default: true },
});

const emit = defineEmits(['select-entity', 'jump-source']);

const showInternal = ref(false);
const highlightedKey = ref(null);

const nodeMap = computed(() => {
  const m = new Map();
  for (const n of props.nodes) m.set(n.entity, n);
  return m;
});

const selectedNode = computed(() => {
  if (!props.nodes.length) return null;
  if (props.selectedEntity != null) {
    const found = nodeMap.value.get(props.selectedEntity);
    if (found) return found;
  }
  return props.nodes[0];
});

const breadcrumb = computed(() => {
  const chain = [];
  let curr = selectedNode.value;
  let guard = 0;
  while (curr && guard < 32) {
    chain.unshift(curr);
    curr = curr.parent ? nodeMap.value.get(curr.parent) : null;
    guard++;
  }
  return chain;
});

const visibleComponents = computed(() => {
  const node = selectedNode.value;
  if (!node?.components?.length) return [];
  const list = showInternal.value
    ? node.components
    : node.components.filter(c => !c.internal);
  return [...list].sort((a, b) => {
    const aRank = a.origin === 'vm' ? 0 : (a.internal ? 2 : 1);
    const bRank = b.origin === 'vm' ? 0 : (b.internal ? 2 : 1);
    if (aRank !== bRank) return aRank - bRank;
    return (a.name || '').localeCompare(b.name || '');
  });
});

const internalCount = computed(() => {
  const node = selectedNode.value;
  if (!node?.components?.length) return 0;
  return node.components.filter(c => c.internal).length;
});

function nonInternalCount(node) {
  if (!node?.components?.length) return 0;
  return node.components.filter(c => !c.internal).length;
}

function hasVmComponent(node) {
  return Boolean(node?.components?.some(c => c.origin === 'vm'));
}

function formatPadding(pad) {
  if (!Array.isArray(pad) || pad.length !== 4) return '';
  if (pad.every(v => v === 0)) return '';
  if (pad[0] === pad[1] && pad[1] === pad[2] && pad[2] === pad[3]) return `${pad[0]}`;
  return pad.join('/');
}
</script>

<template>
  <div class="mvi-root">
    <div v-if="!nodes.length" class="mvi-empty">
      {{ zh ? '当前预览尚无已挂载的实体节点。' : 'No mounted layout entities in the active preview.' }}
    </div>

    <div v-else class="mvi-split">
      <!-- Left: Compact Live Entity Tree -->
      <div class="mvi-tree" role="tree" :aria-label="zh ? '实体层级树' : 'Entity hierarchy tree'">
        <button
          v-for="node in nodes"
          :key="node.entity"
          type="button"
          class="mvi-tree-row"
          :class="{ active: selectedNode?.entity === node.entity }"
          :style="{ paddingLeft: (8 + Math.max(0, (node.depth || 1) - 1) * 11) + 'px' }"
          @click="emit('select-entity', node.entity)"
        >
          <span class="mvi-tree-dot" :class="{ vm: hasVmComponent(node) }"></span>
          <span class="mvi-tree-kind">{{ node.kind }}</span>
          <code v-if="node.id" class="mvi-tree-id">#{{ node.id }}</code>
          <span v-else-if="node.text" class="mvi-tree-txt">"{{ node.text }}"</span>
          <span class="mvi-tree-count">{{ nonInternalCount(node) }}</span>
        </button>
      </div>

      <!-- Right: 1-to-1 Views & Components Inspector -->
      <div v-if="selectedNode" class="mvi-detail">
        <!-- Ancestor Breadcrumb -->
        <nav v-if="breadcrumb.length > 1" class="mvi-crumb" aria-label="Ancestors">
          <template v-for="(item, idx) in breadcrumb" :key="item.entity">
            <span v-if="idx > 0" class="mvi-crumb-sep">›</span>
            <button
              type="button"
              class="mvi-crumb-btn"
              :class="{ current: item.entity === selectedNode.entity }"
              @click="emit('select-entity', item.entity)"
            >
              {{ item.kind }}<span v-if="item.id" class="mvi-crumb-id">#{{ item.id }}</span>
            </button>
          </template>
        </nav>

        <!-- Entity Header + Actions -->
        <div class="mvi-head">
          <div class="mvi-title-wrap">
            <strong class="mvi-title">{{ selectedNode.kind }}</strong>
            <code v-if="selectedNode.id" class="mvi-id-pill">#{{ selectedNode.id }}</code>
            <span class="mvi-meta-pill">Entity #{{ selectedNode.entity }} · L{{ selectedNode.depth }}</span>
          </div>
          <div class="mvi-actions">
            <button
              type="button"
              class="mvi-toggle"
              :class="{ active: showInternal }"
              :title="zh ? '显示/隐藏框架内部 ECS 组件（Parent / Children / ComputedRect 等）' : 'Toggle internal ECS components (Parent / Children / ComputedRect)'"
              @click="showInternal = !showInternal"
            >
              {{ zh ? `内部 ECS (${internalCount})` : `Internal (${internalCount})` }}
            </button>
            <button
              type="button"
              class="mvi-jump"
              :title="zh ? '在编辑器中跳转到该节点源码' : 'Jump to source line in editor'"
              @click="emit('jump-source', selectedNode)"
            >
              {{ zh ? '跳到源码' : 'Source' }} ↗
            </button>
          </div>
        </div>

        <!-- Box Model Strip -->
        <div class="mvi-box-strip">
          <span class="mvi-box-chip">{{ Math.round(selectedNode.w) }}×{{ Math.round(selectedNode.h) }}</span>
          <span class="mvi-box-chip">@ ({{ Math.round(selectedNode.x) }}, {{ Math.round(selectedNode.y) }})</span>
          <span v-if="formatPadding(selectedNode.pad)" class="mvi-box-chip">pad {{ formatPadding(selectedNode.pad) }}</span>
          <span v-if="selectedNode.gap" class="mvi-box-chip">gap {{ selectedNode.gap }}</span>
          <span v-if="selectedNode.radius" class="mvi-box-chip">r{{ selectedNode.radius }}</span>
          <span v-if="selectedNode.bg" class="mvi-box-chip mvi-bg-chip">
            <i class="mvi-bg-dot" :style="{ backgroundColor: selectedNode.bg }"></i>
            {{ selectedNode.bg }}
          </span>
        </div>

        <!-- Matched Views (from ViewRegistry, 1-to-1 linked to ComponentKey) -->
        <div v-if="selectedNode.views?.length" class="mvi-section">
          <div class="mvi-sec-label">
            {{ zh ? '匹配 Views' : 'Matched Views' }}
            <span class="mvi-sec-count">{{ selectedNode.views.length }}</span>
          </div>
          <div class="mvi-view-row">
            <button
              v-for="v in selectedNode.views"
              :key="v.name + '-' + (v.key || '')"
              type="button"
              class="mvi-view-chip"
              :class="{ linked: highlightedKey && v.key === highlightedKey }"
              :title="v.priority != null
                ? (zh
                  ? `${v.name} · 绘制优先级 #${v.priority}（数值越小越先绘制）${v.key ? `\nComponentKey: ${v.key}` : ''}`
                  : `${v.name} · Paint priority #${v.priority} (lower draws first)${v.key ? `\nComponentKey: ${v.key}` : ''}`)
                : (v.key ? `${v.name}\nComponentKey: ${v.key}` : v.name)"
              @mouseenter="highlightedKey = v.key"
              @mouseleave="highlightedKey = null"
              @click="highlightedKey = highlightedKey === v.key ? null : v.key"
            >
              <span>{{ v.name }}</span>
              <span v-if="v.priority != null" class="mvi-view-prio">#{{ v.priority }}</span>
            </button>
          </div>
        </div>

        <!-- Full Components List (1-to-1 by ComponentKey) -->
        <div class="mvi-section">
          <div class="mvi-sec-label">
            {{ zh ? '挂载 Components' : 'Components' }}
            <span class="mvi-sec-count">{{ visibleComponents.length }}/{{ selectedNode.components?.length || 0 }}</span>
          </div>
          <div class="mvi-comp-list">
            <div
              v-for="comp in visibleComponents"
              :key="comp.key"
              class="mvi-comp-card"
              :class="{
                vm: comp.origin === 'vm',
                internal: comp.internal,
                linked: highlightedKey && comp.key === highlightedKey,
              }"
              :title="`${comp.type_path}\nKey: ${comp.key}`"
              @mouseenter="highlightedKey = comp.key"
              @mouseleave="highlightedKey = null"
            >
              <div class="mvi-comp-row">
                <span class="mvi-comp-badge" :class="comp.origin === 'vm' ? 'vm' : (comp.internal ? 'ecs' : 'native')">
                  {{ comp.origin === 'vm' ? 'VM' : (comp.internal ? 'ECS' : 'COMP') }}
                </span>
                <code class="mvi-comp-name">{{ comp.name }}</code>
                <span v-if="comp.view" class="mvi-comp-view">View: {{ comp.view }}</span>
                <span v-if="comp.summary" class="mvi-comp-summary">{{ comp.summary }}</span>
              </div>

              <!-- Live VM #[component] field values -->
              <div v-if="comp.fields?.length" class="mvi-vm-fields">
                <div v-for="f in comp.fields" :key="f.name" class="mvi-vm-field">
                  <code class="mvi-vm-fname">{{ f.name }}</code>
                  <span class="mvi-vm-fkind">{{ f.kind }}</span>
                  <code class="mvi-vm-fval">{{ f.value }}</code>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mvi-root {
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  container-type: inline-size;
  font-size: 12px;
  color: var(--site-ink, inherit);
  --mv-fg: var(--site-ink, inherit);
  --mv-muted: var(--site-muted, #8e92a0);
  --mv-border: var(--site-rule-strong, rgba(128, 128, 128, 0.18));
  --mv-accent: var(--site-accent, #6f82ff);
  --mv-accent-soft: color-mix(in srgb, var(--site-accent, #6f82ff) 14%, transparent);
  --mv-card-bg: var(--site-panel-2, rgba(128, 128, 128, 0.06));
  --mv-chip-bg: color-mix(in srgb, var(--site-ink, #888) 8%, transparent);
  --mv-hover: color-mix(in srgb, var(--site-ink, #888) 7%, transparent);
}

.mvi-empty {
  padding: 18px 12px;
  text-align: center;
  color: var(--mv-muted, #8e92a0);
  font-size: 12px;
}

.mvi-split {
  flex: 1 1 auto;
  min-height: 0;
  display: grid;
  grid-template-columns: minmax(132px, 38%) 1fr;
  gap: 0;
  height: 100%;
}

.mvi-tree {
  overflow-y: auto;
  border-right: 1px solid var(--mv-border, rgba(128, 128, 128, 0.16));
  padding: 5px 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.mvi-tree-row {
  display: flex;
  align-items: center;
  gap: 5px;
  width: 100%;
  text-align: left;
  padding: 4px 7px;
  line-height: 1.35;
  border: none;
  background: transparent;
  color: var(--mv-fg, inherit);
  font-size: 11px;
  cursor: pointer;
  white-space: nowrap;
  overflow: hidden;
  transition: background-color 110ms ease;
}

.mvi-tree-row:hover {
  background: var(--mv-hover, rgba(128, 128, 128, 0.1));
}

.mvi-tree-row.active {
  background: var(--mv-accent-soft, rgba(99, 102, 241, 0.16));
  color: var(--mv-accent, #6f82ff);
  font-weight: 600;
}

.mvi-tree-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.45;
  flex: 0 0 auto;
}

.mvi-tree-dot.vm {
  background: #a855f7;
  opacity: 1;
}

.mvi-tree-kind {
  flex: 0 0 auto;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-tree-id {
  font-size: 10.5px;
  color: var(--mv-accent, #6f82ff);
  overflow: hidden;
  text-overflow: ellipsis;
}

.mvi-tree-txt {
  font-size: 10.5px;
  color: var(--mv-muted, #8e92a0);
  overflow: hidden;
  text-overflow: ellipsis;
}

.mvi-tree-count {
  margin-left: auto;
  font-size: 10px;
  padding: 0 5px;
  border-radius: 99px;
  background: var(--mv-chip-bg, rgba(128, 128, 128, 0.14));
  color: var(--mv-muted, #8e92a0);
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-detail {
  overflow-y: auto;
  padding: 8px 12px 12px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.mvi-crumb {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 2px;
  font-size: 11px;
  color: var(--mv-muted, #8e92a0);
}

.mvi-crumb-sep {
  opacity: 0.55;
  margin: 0 2px;
}

.mvi-crumb-btn {
  border: none;
  background: transparent;
  padding: 1px 4px;
  border-radius: 4px;
  color: inherit;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-size: 11px;
  cursor: pointer;
}

.mvi-crumb-btn:hover {
  background: var(--mv-hover, rgba(128, 128, 128, 0.12));
  color: var(--mv-fg, inherit);
}

.mvi-crumb-btn.current {
  color: var(--mv-accent, #6f82ff);
  font-weight: 600;
}

.mvi-crumb-id {
  opacity: 0.8;
}

.mvi-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.mvi-title-wrap {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.mvi-title {
  font-size: 13px;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-id-pill {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 5px;
  background: var(--mv-accent-soft, rgba(99, 102, 241, 0.16));
  color: var(--mv-accent, #6f82ff);
}

.mvi-meta-pill {
  font-size: 10.5px;
  color: var(--mv-muted, #8e92a0);
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.mvi-toggle,
.mvi-jump {
  height: 22px;
  padding: 0 8px;
  border-radius: 6px;
  border: 1px solid var(--mv-border, rgba(128, 128, 128, 0.22));
  background: transparent;
  color: var(--mv-muted, #8e92a0);
  font-size: 11px;
  cursor: pointer;
  transition: all 120ms ease;
}

.mvi-toggle:hover,
.mvi-jump:hover {
  color: var(--mv-fg, inherit);
  border-color: var(--mv-accent, #6f82ff);
}

.mvi-toggle.active {
  background: var(--mv-accent-soft, rgba(99, 102, 241, 0.16));
  border-color: var(--mv-accent, #6f82ff);
  color: var(--mv-accent, #6f82ff);
}

.mvi-jump {
  color: var(--mv-accent, #6f82ff);
  border-color: rgba(111, 130, 255, 0.35);
}

.mvi-box-strip {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.mvi-box-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 6px;
  border-radius: 5px;
  background: var(--mv-chip-bg, rgba(128, 128, 128, 0.12));
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-size: 10.5px;
  color: var(--mv-fg, inherit);
}

.mvi-bg-dot {
  width: 9px;
  height: 9px;
  border-radius: 2px;
  border: 1px solid rgba(128, 128, 128, 0.35);
}

.mvi-section {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.mvi-sec-label {
  display: flex;
  align-items: center;
  gap: 5px;
  font-size: 10.5px;
  font-weight: 600;
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--mv-muted, #8e92a0);
}

.mvi-sec-count {
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-weight: 500;
  opacity: 0.8;
}

.mvi-view-row {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.mvi-view-chip {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 7px;
  border-radius: 6px;
  border: 1px solid rgba(56, 189, 248, 0.32);
  background: rgba(56, 189, 248, 0.1);
  color: inherit;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  font-size: 11px;
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease;
}

.mvi-view-chip.linked,
.mvi-view-chip:hover {
  border-color: #38bdf8;
  background: rgba(56, 189, 248, 0.22);
}

.mvi-view-prio {
  font-size: 9.5px;
  opacity: 0.72;
}

.mvi-comp-list {
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.mvi-comp-card {
  padding: 5px 8px;
  border-radius: 7px;
  border: 1px solid var(--mv-border, rgba(128, 128, 128, 0.18));
  background: var(--mv-card-bg, rgba(128, 128, 128, 0.05));
  transition: border-color 120ms ease, background-color 120ms ease;
}

.mvi-comp-card.vm {
  border-color: rgba(168, 85, 247, 0.38);
  background: rgba(168, 85, 247, 0.08);
}

.mvi-comp-card.internal {
  opacity: 0.72;
}

.mvi-comp-card.linked {
  border-color: #38bdf8;
  background: rgba(56, 189, 248, 0.12);
}

.mvi-comp-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.mvi-comp-badge {
  font-size: 9px;
  font-weight: 700;
  letter-spacing: 0.04em;
  padding: 1px 5px;
  border-radius: 4px;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-comp-badge.vm {
  background: rgba(168, 85, 247, 0.24);
  color: #c084fc;
}

.mvi-comp-badge.native {
  background: rgba(99, 102, 241, 0.2);
  color: var(--mv-accent, #6f82ff);
}

.mvi-comp-badge.ecs {
  background: rgba(148, 163, 184, 0.18);
  color: var(--mv-muted, #94a3b8);
}

.mvi-comp-name {
  font-size: 11.5px;
  font-weight: 600;
}

.mvi-comp-view {
  font-size: 10px;
  padding: 1px 5px;
  border-radius: 4px;
  background: rgba(56, 189, 248, 0.14);
  color: #38bdf8;
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-comp-summary {
  margin-left: auto;
  font-size: 10.5px;
  color: var(--mv-muted, #8e92a0);
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 240px;
  white-space: nowrap;
}

.mvi-vm-fields {
  margin-top: 5px;
  padding-top: 5px;
  border-top: 1px dashed rgba(168, 85, 247, 0.26);
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.mvi-vm-field {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 11px;
}

.mvi-vm-fname {
  color: var(--mv-fg, inherit);
}

.mvi-vm-fkind {
  font-size: 10px;
  color: var(--mv-muted, #8e92a0);
  font-family: var(--vp-font-family-mono, ui-monospace, monospace);
}

.mvi-vm-fval {
  margin-left: auto;
  color: #c084fc;
  font-weight: 600;
}

@container (max-width: 440px) {
  .mvi-split {
    grid-template-columns: 1fr;
    grid-template-rows: minmax(110px, 36%) 1fr;
  }
  .mvi-tree {
    border-right: none;
    border-bottom: 1px solid var(--mv-border, rgba(128, 128, 128, 0.16));
  }
}

@media (max-width: 640px) {
  .mvi-split {
    grid-template-columns: 1fr;
  }
  .mvi-tree {
    max-height: 96px;
    border-right: none;
    border-bottom: 1px solid var(--mv-border, rgba(128, 128, 128, 0.16));
  }
}
</style>
