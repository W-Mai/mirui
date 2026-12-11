<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

const props = defineProps({
  nodes: { type: Array, default: () => [] },
  sourceCanvas: { type: Object, default: null },
  canvasWidth: { type: Number, default: 340 },
  canvasHeight: { type: Number, default: 220 },
  selectedEntity: { type: Number, default: null },
  zh: { type: Boolean, default: true },
  dark: { type: Boolean, default: true },
});

const emit = defineEmits(['select-node', 'hover-node']);

const rotX = ref(0);
const rotY = ref(0);
const zoom = ref(1);
const panX = ref(0);
const panY = ref(0);
const spread = ref(0);
const targetSpread = ref(18);
const ortho = ref(false);
const wireframe = ref(false);
const hoveredId = ref(null);
const selectedId = ref(props.selectedEntity);
const basePreviewCanvas = ref(null);

watch(hoveredId, id => {
  const node = id == null ? null : props.nodes.find(n => n.entity === id) || null;
  emit('hover-node', node);
});

watch(() => props.selectedEntity, val => {
  selectedId.value = val;
});

const DEFAULT_ROT_X = -24;
const DEFAULT_ROT_Y = 26;

let draggingMode = null; // 'orbit' | 'pan'
let activePointerId = null;
let pointerCaptured = false;
let downEntityId = null;
let lastX = 0;
let lastY = 0;
let movedDistance = 0;
let animId = null;
let syncTimer = null;

const DEPTH_PALETTE = [
  '#6366f1', // indigo
  '#38bdf8', // sky
  '#10b981', // emerald
  '#f59e0b', // amber
  '#ec4899', // pink
  '#a855f7', // purple
  '#14b8a6', // teal
];

function easeOutCubic(t) {
  return 1 - Math.pow(1 - t, 3);
}

function animateCamera({ toRx, toRy, toZoom, toPanX, toPanY, toSpread, duration = 360 }) {
  if (animId) cancelAnimationFrame(animId);
  const fromRx = rotX.value;
  const fromRy = rotY.value;
  const fromZoom = zoom.value;
  const fromPanX = panX.value;
  const fromPanY = panY.value;
  const fromSpread = spread.value;
  const t0 = performance.now();

  const step = now => {
    const t = easeOutCubic(Math.min(1, (now - t0) / duration));
    rotX.value = fromRx + (toRx - fromRx) * t;
    rotY.value = fromRy + (toRy - fromRy) * t;
    zoom.value = fromZoom + (toZoom - fromZoom) * t;
    panX.value = fromPanX + (toPanX - fromPanX) * t;
    panY.value = fromPanY + (toPanY - fromPanY) * t;
    spread.value = fromSpread + (toSpread - fromSpread) * t;
    if (now - t0 < duration) {
      animId = requestAnimationFrame(step);
    } else {
      animId = null;
    }
  };
  animId = requestAnimationFrame(step);
}

function resetCamera() {
  targetSpread.value = 18;
  animateCamera({
    toRx: DEFAULT_ROT_X,
    toRy: DEFAULT_ROT_Y,
    toZoom: 1,
    toPanX: 0,
    toPanY: 0,
    toSpread: 18,
    duration: 340,
  });
}

function onSpreadInput(e) {
  const v = Number(e.target.value);
  targetSpread.value = v;
  spread.value = v;
}

const maxDepth = computed(() => {
  let max = 1;
  for (const n of props.nodes) {
    if ((n.depth || 0) > max) max = n.depth;
  }
  return max;
});

const sceneTransform = computed(() => {
  const zOffset = -((maxDepth.value * spread.value) / 2);
  return (
    `translate(-50%, -50%) `
    + `scale(${zoom.value.toFixed(3)}) `
    + `translate(${(panX.value / zoom.value).toFixed(1)}px, ${(panY.value / zoom.value).toFixed(1)}px) `
    + `rotateX(${rotX.value.toFixed(2)}deg) `
    + `rotateY(${rotY.value.toFixed(2)}deg) `
    + `translateZ(${zOffset.toFixed(1)}px)`
  );
});

const visibleLayers = computed(() =>
  props.nodes
    .filter(n => n.w > 0 && n.h > 0)
    .map((n, idx) => {
      const depth = Math.max(1, n.depth || 1);
      const color = DEPTH_PALETTE[(depth - 1) % DEPTH_PALETTE.length];
      return {
        ...n,
        _idx: idx,
        _color: color,
        _z: depth * spread.value,
      };
    }),
);

const activeNode = computed(() => {
  const id = hoveredId.value ?? selectedId.value;
  if (id == null) return null;
  return props.nodes.find(n => n.entity === id) || null;
});

function syncBaseCanvas() {
  const src = props.sourceCanvas;
  const dst = basePreviewCanvas.value;
  if (!src || !dst || src.width === 0 || src.height === 0) return;
  if (dst.width !== src.width || dst.height !== src.height) {
    dst.width = src.width;
    dst.height = src.height;
  }
  const ctx = dst.getContext('2d');
  if (ctx) {
    ctx.clearRect(0, 0, dst.width, dst.height);
    ctx.drawImage(src, 0, 0);
  }
}

function onPointerDown(e) {
  if (e.target?.closest?.('.mv3d-hud')) return;
  if (animId) {
    cancelAnimationFrame(animId);
    animId = null;
  }
  const layerEl = e.target?.closest?.('.mv3d-layer');
  downEntityId = layerEl ? Number(layerEl.dataset.entity) : null;
  draggingMode = (e.button === 2 || e.shiftKey) ? 'pan' : 'orbit';
  activePointerId = e.pointerId;
  pointerCaptured = false;
  lastX = e.clientX;
  lastY = e.clientY;
  movedDistance = 0;
}

function onPointerMove(e) {
  if (!draggingMode || e.pointerId !== activePointerId) return;
  const dx = e.clientX - lastX;
  const dy = e.clientY - lastY;
  lastX = e.clientX;
  lastY = e.clientY;
  movedDistance += Math.hypot(dx, dy);
  if (!pointerCaptured && movedDistance > 4) {
    pointerCaptured = true;
    e.currentTarget.setPointerCapture?.(e.pointerId);
  }
  if (draggingMode === 'orbit') {
    rotY.value += dx * 0.45;
    rotX.value = Math.max(-85, Math.min(85, rotX.value - dy * 0.45));
  } else {
    panX.value += dx;
    panY.value += dy;
  }
}

function onPointerUp(e) {
  if (!draggingMode || e.pointerId !== activePointerId) return;
  const wasClick = movedDistance <= 5;
  const clickedEntity = downEntityId;
  draggingMode = null;
  activePointerId = null;
  downEntityId = null;
  if (pointerCaptured && e.currentTarget.hasPointerCapture?.(e.pointerId)) {
    e.currentTarget.releasePointerCapture(e.pointerId);
  }
  pointerCaptured = false;
  if (wasClick && clickedEntity != null) {
    const node = props.nodes.find(n => n.entity === clickedEntity);
    if (node) {
      selectedId.value = node.entity;
      emit('select-node', node);
    }
  }
}

function onWheel(e) {
  e.preventDefault();
  const factor = Math.exp(-e.deltaY * 0.0018);
  zoom.value = Math.max(0.35, Math.min(3.2, zoom.value * factor));
}

onMounted(() => {
  syncBaseCanvas();
  syncTimer = setInterval(syncBaseCanvas, 120);
  animateCamera({
    toRx: DEFAULT_ROT_X,
    toRy: DEFAULT_ROT_Y,
    toZoom: 1,
    toPanX: 0,
    toPanY: 0,
    toSpread: targetSpread.value,
    duration: 380,
  });
});

onBeforeUnmount(() => {
  if (animId) cancelAnimationFrame(animId);
  clearInterval(syncTimer);
});

watch(() => [props.canvasWidth, props.canvasHeight], () => {
  syncBaseCanvas();
});
</script>

<template>
  <div
    class="mv3d-viewport"
    :style="{ perspective: ortho ? 'none' : '1150px' }"
    @pointerdown="onPointerDown"
    @pointermove="onPointerMove"
    @pointerup="onPointerUp"
    @pointercancel="onPointerUp"
    @contextmenu.prevent
    @wheel.prevent="onWheel"
  >
    <!-- Top compact 3D HUD controls (uinspy style) -->
    <div class="mv3d-hud mv3d-hud-top">
      <span class="mv3d-badge">
        3D · {{ visibleLayers.length }} {{ zh ? '层' : 'layers' }}
      </span>
      <label class="mv3d-spread" :title="zh ? '调节 Z 轴层间距' : 'Adjust Z-layer spread'">
        <span>Z</span>
        <input
          type="range"
          min="0"
          max="36"
          step="1"
          :value="Math.round(spread)"
          @input="onSpreadInput"
        />
        <small>{{ Math.round(spread) }}</small>
      </label>
      <button
        type="button"
        class="mv3d-btn"
        :class="{ active: ortho }"
        :title="zh ? '切换正交 / 透视投影' : 'Toggle Ortho / Perspective'"
        @click="ortho = !ortho"
      >
        {{ ortho ? (zh ? '正交' : 'Ortho') : (zh ? '透视' : 'Persp') }}
      </button>
      <button
        type="button"
        class="mv3d-btn"
        :class="{ active: wireframe }"
        :title="zh ? '线框模式' : 'Wireframe mode'"
        @click="wireframe = !wireframe"
      >
        <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
          <rect x="2" y="2" width="12" height="12" rx="2" stroke="currentColor" stroke-width="1.4" />
          <path d="M2 8h12M8 2v12" stroke="currentColor" stroke-width="1.2" opacity="0.7" />
        </svg>
      </button>
      <button
        type="button"
        class="mv3d-btn"
        :title="zh ? '重置视角 (左键旋转 · Shift拖动平移 · 滚轮缩放)' : 'Reset view (Drag orbit · Shift+Drag pan · Wheel zoom)'"
        @click="resetCamera"
      >
        <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
          <path d="M3.5 8a4.5 4.5 0 1 1 1.2 3.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
          <path d="M3.5 4.5v3.5h3.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      </button>
    </div>

    <!-- Hover / Selected Layer Inspector Readout -->
    <Transition name="mv3d-tip">
      <div v-if="activeNode" class="mv3d-hud mv3d-node-tip">
        <strong class="mv3d-tip-kind">{{ activeNode.kind }}</strong>
        <code v-if="activeNode.id" class="mv3d-tip-id">#{{ activeNode.id }}</code>
        <span class="mv3d-tip-dim">{{ Math.round(activeNode.w) }}×{{ Math.round(activeNode.h) }}</span>
        <span v-if="activeNode.components?.length" class="mv3d-tip-dim">
          · {{ activeNode.components.filter(c => !c.internal).length }} {{ zh ? '组件' : 'comps' }}
        </span>
        <span class="mv3d-tip-meta">L{{ activeNode.depth }}</span>
        <span v-if="activeNode.pad?.some(v => v > 0)" class="mv3d-tip-meta">pad {{ activeNode.pad.join('/') }}</span>
        <span v-if="activeNode.gap" class="mv3d-tip-meta">gap {{ activeNode.gap }}</span>
        <span v-if="activeNode.text" class="mv3d-tip-text">“{{ activeNode.text }}”</span>
      </div>
    </Transition>

    <!-- 3D Transform Scene -->
    <div
      class="mv3d-scene"
      :style="{
        width: canvasWidth + 'px',
        height: canvasHeight + 'px',
        transform: sceneTransform,
      }"
    >
      <!-- Base live-rendered canvas plane (Z = 0) -->
      <div class="mv3d-base-plane">
        <canvas ref="basePreviewCanvas" class="mv3d-base-canvas"></canvas>
      </div>

      <!-- Exploded widget layers (Z = depth * spread) -->
      <div
        v-for="layer in visibleLayers"
        :key="layer.entity"
        :data-entity="layer.entity"
        class="mv3d-layer"
        :class="{
          wireframe,
          hovered: hoveredId === layer.entity,
          selected: selectedId === layer.entity,
        }"
        :style="{
          left: layer.x + 'px',
          top: layer.y + 'px',
          width: Math.max(2, layer.w) + 'px',
          height: Math.max(2, layer.h) + 'px',
          borderRadius: (layer.radius || 3) + 'px',
          transform: `translateZ(${layer._z.toFixed(1)}px)`,
          '--layer-color': layer._color,
          '--layer-bg': !wireframe && layer.bg ? layer.bg : 'transparent',
        }"
        @pointerenter.stop="hoveredId = layer.entity"
        @pointerleave.stop="hoveredId === layer.entity && (hoveredId = null)"
      >
        <span
          v-if="hoveredId === layer.entity || selectedId === layer.entity"
          class="mv3d-layer-label"
        >
          {{ layer.kind }}{{ layer.id ? '#' + layer.id : '' }}
        </span>
      </div>
    </div>

    <div class="mv3d-hint">
      {{ zh ? '拖动旋转 · Shift+拖动平移 · 滚轮缩放 · 点击任意层跳转源码' : 'Drag orbit · Shift+Drag pan · Scroll zoom · Click any layer to jump' }}
    </div>
  </div>
</template>

<style scoped>
.mv3d-viewport {
  position: relative;
  flex: 1 1 0;
  min-height: 0;
  width: 100%;
  overflow: hidden;
  cursor: grab;
  user-select: none;
  touch-action: none;
}
.mv3d-viewport:active { cursor: grabbing; }

.mv3d-hud {
  position: absolute;
  z-index: 12;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 8px;
  border-radius: 9px;
  border: 1px solid var(--site-rule-strong);
  background: color-mix(in srgb, var(--site-panel) 88%, transparent);
  backdrop-filter: blur(10px);
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.14);
  font: 550 11px/1 var(--font-mono);
  color: var(--site-ink);
}
.mv3d-hud-top { top: 10px; left: 10px; }
.mv3d-badge { color: var(--vp-c-brand-1); font-weight: 600; padding-right: 4px; border-right: 1px solid var(--site-rule-strong); }
.mv3d-spread { display: inline-flex; align-items: center; gap: 5px; color: var(--site-muted); cursor: pointer; }
.mv3d-spread input[type="range"] { width: 64px; height: 4px; accent-color: var(--vp-c-brand-1); cursor: pointer; }
.mv3d-spread small { min-width: 16px; text-align: right; font-size: 10px; }
.mv3d-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 22px;
  min-width: 24px;
  padding: 0 6px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--site-muted);
  font: 550 10.5px/1 var(--font-mono);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease, border-color 120ms ease;
}
.mv3d-btn:hover { background: var(--site-hover); color: var(--site-ink); }
.mv3d-btn.active { border-color: color-mix(in srgb, var(--vp-c-brand-1) 50%, transparent); background: var(--site-blue-wash); color: var(--site-blue-ink); }

.mv3d-node-tip {
  top: 10px;
  right: 10px;
  max-width: 320px;
  flex-wrap: wrap;
  gap: 5px;
  pointer-events: none;
}
.mv3d-tip-kind { color: var(--vp-c-brand-1); }
.mv3d-tip-id { padding: 1px 4px; border-radius: 4px; background: var(--site-blue-wash); color: var(--site-blue-ink); font-size: 10px; }
.mv3d-tip-dim { color: var(--site-ink); }
.mv3d-tip-meta { color: var(--site-muted); font-size: 10px; }
.mv3d-tip-text { color: var(--site-muted); max-width: 120px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv3d-tip-enter-active, .mv3d-tip-leave-active { transition: opacity 130ms ease, transform 130ms ease; }
.mv3d-tip-enter-from, .mv3d-tip-leave-to { opacity: 0; transform: translateY(-3px); }

.mv3d-scene {
  position: absolute;
  top: 47%;
  left: 50%;
  transform-style: preserve-3d;
  will-change: transform;
}

.mv3d-base-plane {
  position: absolute;
  inset: 0;
  border-radius: 10px;
  overflow: hidden;
  border: 1px solid var(--site-rule-strong);
  box-shadow: 0 22px 54px rgba(0, 0, 0, 0.28);
  opacity: 0.72;
  transform: translateZ(0px);
  pointer-events: none;
}
.mv3d-base-canvas { display: block; width: 100%; height: 100%; }

.mv3d-layer {
  position: absolute;
  box-sizing: border-box;
  border: 1.25px solid color-mix(in srgb, var(--layer-color) 72%, transparent);
  background: color-mix(in srgb, var(--layer-bg) 22%, color-mix(in srgb, var(--layer-color) 8%, transparent));
  cursor: pointer;
  transform-style: preserve-3d;
  transition: border-color 120ms ease, background-color 120ms ease, box-shadow 120ms ease;
}
.mv3d-layer.wireframe {
  background: transparent;
  border-style: dashed;
}
.mv3d-layer.hovered {
  border-color: var(--layer-color);
  border-width: 2px;
  background: color-mix(in srgb, var(--layer-color) 24%, transparent);
  box-shadow: 0 0 18px color-mix(in srgb, var(--layer-color) 42%, transparent);
}
.mv3d-layer.selected {
  border-color: #38bdf8;
  border-width: 2px;
  box-shadow: 0 0 0 2px rgba(56, 189, 248, 0.35), 0 0 22px rgba(56, 189, 248, 0.4);
}
.mv3d-layer-label {
  position: absolute;
  left: 0;
  top: -17px;
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--layer-color);
  color: #fff;
  font: 600 9.5px/1.3 var(--font-mono);
  white-space: nowrap;
  pointer-events: none;
  box-shadow: 0 2px 6px rgba(0, 0, 0, 0.24);
}

.mv3d-hint {
  position: absolute;
  left: 50%;
  bottom: 54px;
  transform: translateX(-50%);
  pointer-events: none;
  font: 500 10.5px/1.2 var(--font-ui, sans-serif);
  color: var(--site-faint);
  white-space: nowrap;
}
</style>
