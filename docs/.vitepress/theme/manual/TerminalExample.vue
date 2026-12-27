<script setup>
import { computed, ref } from 'vue';
import { useData } from 'vitepress';
import { useGallery } from './use-gallery';
import player from './terminal.html?raw';

const { lang } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const demos = [
  ['tui_workbench', 'Telemetry', '遥测'],
  ['tui_ops', 'Ops', '运维工作台'],
  ['tui_editor', 'Editor', '代码编辑器'],
  ['tui_agent', 'Agent CLI', 'Agent CLI'],
];
const gallery = useGallery();
const slug = ref(demos[0][0]);
const state = ref('closed');
const size = ref('100 × 30');
const unavailable = ref(false);
const open = computed(() => ['running', 'loading'].includes(state.value));
const title = computed(() => demos.find(([key]) => key === slug.value)[zh.value ? 2 : 1]);

function select(key) {
  if (slug.value === key) return;
  unavailable.value = false;
  slug.value = key;
  state.value = open.value ? 'loading' : 'closed';
}

function update({ detail }) {
  state.value = detail.state;
  size.value = `${detail.cols} × ${detail.rows}`;
}
</script>

<template>
  <section class="terminal-example" :aria-label="zh ? '终端示例' : 'Terminal demos'">
    <div class="selector">
      <button
        v-for="[key, en, cn] in demos"
        :key="key"
        :aria-pressed="slug === key"
        @click="select(key)"
      >
        {{ zh ? cn : en }}
      </button>
      <button
        v-if="gallery"
        class="launch"
        :class="{ stop: open }"
        @click="state = open ? 'closed' : 'loading'"
      >
        {{ open ? (zh ? '退出运行' : 'Stop') : zh ? '在本页运行' : 'Run here' }}
      </button>
    </div>
    <div class="stage">
      <div v-if="state !== 'running'" class="preview">
        <img
          v-if="gallery && !unavailable"
          :key="slug"
          :src="`/demo-previews/dark/${slug}.webp`"
          :alt="title"
          @error="unavailable = true"
        />
        <a v-else-if="gallery === null || unavailable" :href="'https://mirui.rs/?demo=' + slug"
          >{{ title }} ↗</a
        >
      </div>
      <iframe
        v-if="open"
        :key="slug"
        :class="{ loading: state === 'loading' }"
        :data-module="gallery.module"
        :data-wasm="gallery.wasm"
        :data-demo="slug"
        :title="title"
        :srcdoc="player"
        @session="update"
      ></iframe>
    </div>
    <div class="caption">
      <a :href="'https://mirui.rs/?demo=' + slug" target="_blank" rel="noopener"
        >{{ zh ? '完整示例' : 'Open Gallery' }} ↗</a
      >
      <span role="status">
        <template v-if="gallery === null">{{ zh ? '在主站运行' : 'Available in Gallery' }}</template>
        <template v-else-if="state === 'loading'">{{ zh ? '正在载入…' : 'Loading…' }}</template>
        <template v-else-if="state === 'failed'">{{
          zh ? '终端未就绪，请打开完整示例' : 'Terminal unavailable. Open Gallery to run.'
        }}</template>
        <template v-else>{{ state === 'running' ? size : '100 × 30' }}</template>
      </span>
    </div>
  </section>
</template>

<style scoped>
.terminal-example {
  margin: 25px 0 36px;
  border: 1px solid var(--edge);
  border-radius: 6px;
  background: var(--soft);
  overflow: hidden;
  container-type: inline-size;
}
.selector,
.caption {
  display: flex;
  align-items: center;
  padding: 0 16px;
  gap: clamp(10px, 2.8cqw, 22px);
  font-size: 13.5px;
  line-height: 1.4;
  min-height: 40px;
}
.selector button {
  color: var(--ink);
  height: 46px;
  font-weight: 540;
  white-space: nowrap;
  border-bottom: 2px solid transparent;
}
.selector button[aria-pressed='true'] {
  color: var(--manual-accent);
  border-color: currentColor;
}
.selector button:hover {
  color: var(--manual-accent);
}
.selector .launch {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  border: 0;
  border-radius: 4px;
  background: var(--stock);
  color: #211c16;
  height: 30px;
  padding-inline: 12px;
  margin-left: auto;
  font-weight: 630;
}
.launch::before {
  content: '';
  width: 9px;
  height: 10px;
  background: currentColor;
  clip-path: polygon(0 0, 100% 50%, 0 100%);
}
.stop::before {
  clip-path: none;
}
.selector .launch:hover {
  color: #17110e;
  background: #ff7b55;
}
.stage {
  position: relative;
  background: #131416;
}
.preview {
  display: grid;
  place-items: center;
  width: min(calc(100% - 24px), 680px);
  aspect-ratio: 5/3;
  margin: auto;
}
.preview:has(a) {
  aspect-ratio: auto;
  min-height: 88px;
}
.preview a {
  color: #ffe2cc;
}
.stage:has(.preview) {
  padding-block: 12px;
}
.preview img {
  width: 100%;
  height: auto;
  image-rendering: pixelated;
}
.stage iframe {
  width: 100%;
  height: 400px;
  display: block;
  border: none;
}
.stage .loading {
  position: absolute;
  inset: 0;
  opacity: 0;
  pointer-events: none;
}
.caption {
  justify-content: space-between;
  font-size: 12.5px;
}
.caption a {
  color: var(--manual-accent);
  font-weight: 600;
  text-decoration: none;
}
.caption span {
  font: 500 12px var(--mono);
}
@container (max-width:510px) {
  .selector {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0 12px;
    padding: 6px 12px 12px;
  }
  .selector button {
    height: 36px;
  }
  .selector .launch {
    grid-column: span 2;
    width: 100%;
    height: 36px;
    margin-top: 8px;
  }
  .caption {
    padding-inline: 12px;
  }
}
</style>
