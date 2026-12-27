<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData } from 'vitepress';
import { pageMotion } from '../reading-motion';
import { useGallery } from './use-gallery';
import player from './terminal.html?raw';

const { lang, isDark } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const gallery = useGallery();
const root = ref();
const stage = ref();
const screen = ref();
const state = ref('idle');
const split = ref(50);
const comparing = computed(() => split.value > 0 && split.value < 100);
const running = computed(() => state.value === 'running');
let observer;
let resize;
let motion;
let animation;

// Scale the whole viewport. Xterm maps unscaled mouse coordinates to cells.
let grid;
function fit() {
  if (!grid || !screen.value) return;
  const { width, height } = stage.value.getBoundingClientRect();
  const style = screen.value.style;
  style.width = grid.width + 'px';
  style.height = grid.height + 'px';
  style.transform = `scale(${width / grid.width}, ${height / grid.height})`;
}

function update({ detail }) {
  state.value = detail.state;
  if (detail.width && detail.height) {
    grid = detail;
    fit();
  }
}

onMounted(() => {
  motion = matchMedia('(prefers-reduced-motion: reduce)');
  // The manual and its editor can be used without downloading Gallery Wasm.
  observer = new IntersectionObserver(
    ([entry]) => {
      if (!entry.isIntersecting) return;
      state.value = 'loading';
      observer.disconnect();
    },
    { rootMargin: '320px 0px' },
  );
  observer.observe(root.value);
  resize = new ResizeObserver(fit);
  resize.observe(stage.value);
});

function stopSliding() {
  cancelAnimationFrame(animation);
}

function show(value) {
  stopSliding();
  const initial = split.value;
  const start = performance.now();
  function slide(now) {
    const t = pageMotion.value && !motion.matches ? Math.min(1, Math.max(0, now - start) / 260) : 1;
    split.value = Math.round(value + (initial - value) * (1 - t) ** 3);
    if (t < 1) animation = requestAnimationFrame(slide);
  }
  slide(start);
}

watch(state, stopSliding);
onBeforeUnmount(() => {
  observer?.disconnect();
  resize?.disconnect();
  stopSliding();
});
</script>

<template>
  <div ref="root" class="comparison">
    <div class="controls">
      <span class="label" :class="{ running }">Ops Workbench</span>
      <div role="group" :aria-label="zh ? '工作台视图' : 'Workbench view'">
        <button :disabled="!running" :aria-pressed="split === 100" @click="show(100)">GUI</button>
        <button :disabled="!running" :aria-pressed="comparing" @click="show(50)">
          <svg
            width="16"
            height="16"
            viewBox="0 0 20 20"
            fill="none"
            stroke="currentColor"
            stroke-width="1.6"
            aria-hidden="true"
          >
            <path d="M10 1v18M7 4H3v12h4m6-12h4v12h-4" />
          </svg>
          {{ zh ? '对比' : 'Split' }}
        </button>
        <button :disabled="!running" :aria-pressed="split === 0" @click="show(0)">TUI</button>
      </div>
    </div>
    <div
      ref="stage"
      class="compare"
      :class="{ single: !comparing }"
      :style="{ '--split': split + '%' }"
    >
      <div v-if="gallery === null" class="notice">
        <span>{{ zh ? '在主站打开实时工作台' : 'Open the live workbench in the Gallery' }}</span>
        <a href="https://mirui.rs/?demo=workbench" target="_blank" rel="noopener">GUI ↗</a>
        <a href="https://mirui.rs/?demo=tui_ops" target="_blank" rel="noopener">TUI ↗</a>
      </div>
      <div v-else-if="state === 'failed' || state === 'closed'" class="notice">
        <span>{{ zh ? '工作台已断开' : 'Workbench disconnected' }}</span>
        <button @click="state = 'loading'">{{ zh ? '重新连接' : 'Reconnect' }}</button>
      </div>
      <template v-else>
        <iframe
          v-if="gallery && state !== 'idle'"
          ref="screen"
          :class="{ running }"
          :data-module="gallery.module"
          :data-wasm="gallery.wasm"
          data-demo="tui_ops"
          :data-split="split"
          :data-theme="isDark ? 'dark' : 'light'"
          :data-lang="zh ? 'zh' : 'en'"
          :title="zh ? '实时工作台，图形界面与终端对比' : 'Live GUI and terminal workbench'"
          :srcdoc="player"
          @session="update"
        ></iframe>
        <span v-if="!running" class="notice" role="status">{{
          zh ? '正在载入工作台…' : 'Loading workbench…'
        }}</span>
        <template v-else>
          <input
            v-model.number="split"
            type="range"
            min="0"
            max="100"
            :tabindex="comparing ? 0 : -1"
            :aria-label="zh ? '图形界面显示比例' : 'GUI percentage'"
            :aria-valuetext="split + '% GUI'"
            @pointerdown="stopSliding"
            @keydown="stopSliding"
          />
          <div class="handle" aria-hidden="true">
            <span>
              <svg
                width="22"
                height="22"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="1.7"
              >
                <path d="m8 7-5 5 5 5m8-10 5 5-5 5M3 12h18" />
              </svg>
            </span>
          </div>
        </template>
      </template>
    </div>
  </div>
</template>

<style scoped>
.comparison {
  overflow: hidden;
  border: 1px solid var(--edge);
  border-radius: 9px;
  background: var(--paper);
  box-shadow: 0 20px 40px -22px #060e3566;
  container-type: inline-size;
}
.controls,
.controls > *,
.controls button {
  display: flex;
  align-items: center;
}
.controls {
  min-height: 48px;
  padding: 0 12px 0 17px;
  justify-content: space-between;
  border-bottom: 1px solid var(--edge);
}
.label {
  gap: 10px;
  font: 550 13px/1.3 var(--mono);
}
.label::before {
  content: '';
  width: 7px;
  height: 7px;
  background: var(--faint);
  border-radius: 50%;
}
.label.running::before {
  background: var(--manual-red);
  box-shadow: 0 0 0 3px #ef41271c;
}
.controls button {
  justify-content: center;
  gap: 5px;
  min-height: 30px;
  padding-inline: 11px;
  border-radius: 5px;
  color: var(--mut);
  font: 560 13px/1 var(--font);
  transition:
    color var(--feedback),
    background var(--feedback);
}
.controls button:disabled {
  opacity: 0.5;
}
.controls button:hover:enabled {
  color: var(--manual-accent);
}
.controls button[aria-pressed='true'] {
  color: var(--manual-accent);
  background: var(--cover-ground);
}
.compare {
  position: relative;
  aspect-ratio: 17/11;
}
.compare iframe,
.compare input,
.notice {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  border: 0;
}
.compare iframe {
  transform-origin: 0 0;
}
.compare iframe:not(.running) {
  opacity: 0;
}
.notice {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding-inline: 12px;
  color: var(--mut);
  font-size: 13px;
}
.notice a,
.notice button {
  color: var(--manual-accent);
  font-weight: 600;
  white-space: nowrap;
}
/* Only the divider captures a drag. The rest of the surface belongs to the apps. */
.compare input {
  margin: 0;
  opacity: 0;
  clip-path: inset(0 calc(100% - var(--split) - 15px) 0 calc(var(--split) - 15px));
  cursor: ew-resize;
  touch-action: none;
}
.handle {
  position: absolute;
  inset-block: 0;
  left: var(--split);
  width: 2px;
  translate: -50% 0;
  pointer-events: none;
  background: var(--cover-edge);
  box-shadow: 0 0 13px #12255b8a;
}
.handle span {
  display: grid;
  place-items: center;
  position: absolute;
  top: 50%;
  left: 50%;
  translate: -50% -50%;
  background: var(--paper);
  color: var(--ink);
  border: 2px solid var(--manual-accent);
  border-radius: 50%;
  width: 34px;
  height: 34px;
  box-shadow: 0 2px 10px #070c4444;
  transition: scale var(--feedback);
}
input:hover + .handle span {
  scale: 1.08;
}
input:focus-visible + .handle span {
  outline: 3px solid var(--manual-blue);
  outline-offset: 3px;
}
.single input {
  pointer-events: none;
}
.single .handle {
  display: none;
}
.single:has(input:focus-visible) {
  outline: 2px solid var(--manual-accent);
  outline-offset: -2px;
}
@container (max-width: 410px) {
  .controls {
    padding: 0 7px 0 11px;
    min-height: 43px;
  }
  .label {
    gap: 6px;
    font-size: 11px;
  }
  .controls button {
    font-size: 12px;
    padding-inline: 8px;
  }
  .handle span {
    width: 30px;
    height: 30px;
  }
}
@container (max-width: 310px) {
  .controls button svg {
    display: none;
  }
  .controls button {
    padding-inline: 5px;
  }
}
</style>
