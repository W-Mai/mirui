<script setup>
import { computed, ref } from 'vue';
import { useData } from 'vitepress';
import { useGallery } from './use-gallery';
import player from './terminal.html?raw';

const { lang, isDark } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const demos = [
  ['tui_workbench', 'Telemetry', '遥测'],
  ['tui_ops', 'Ops', '运维工作台'],
  ['tui_editor', 'Editor', '代码编辑器'],
  ['tui_agent', 'Agent CLI', 'Agent CLI'],
];
const gallery = useGallery();
const slug = ref(demos[0][0]);
const state = ref('loading');
const size = ref('');
const title = computed(() => demos.find(([key]) => key === slug.value)[zh.value ? 2 : 1]);
const fullExample = computed(() => 'https://mirui.rs/?demo=' + slug.value);

function select(key) {
  if (key === slug.value && (state.value === 'running' || state.value === 'loading')) return;
  slug.value = key;
  state.value = 'loading';
}

function update({ detail }) {
  if (detail.demo !== slug.value) return;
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
        v-if="state === 'running'"
        class="live"
        :aria-label="zh ? '停止运行' : 'Stop demo'"
        :title="zh ? '停止运行' : 'Stop demo'"
        @click="state = 'closed'"
      >
        LIVE
      </button>
    </div>
    <div class="stage">
      <a v-if="gallery === null" :href="fullExample">{{ title }} ↗</a>
      <button v-else-if="state === 'closed' || state === 'failed'" @click="select(slug)">
        {{ zh ? '重新启动' : 'Restart' }}
      </button>
      <iframe
        v-else-if="gallery"
        :key="slug"
        :class="{ loading: state === 'loading' }"
        :data-module="gallery.module"
        :data-wasm="gallery.wasm"
        :data-demo="slug"
        :data-theme="isDark ? 'dark' : 'light'"
        :data-lang="zh ? 'zh' : 'en'"
        :title="title"
        :srcdoc="player"
        @session="update"
      ></iframe>
      <span v-if="state === 'loading' && gallery !== null">{{
        zh ? '连接终端…' : 'Starting terminal…'
      }}</span>
    </div>
    <div class="caption">
      <a :href="fullExample" target="_blank" rel="noopener">{{ zh ? '完整示例' : 'Open Gallery' }} ↗</a>
      <span role="status">
        <template v-if="gallery === null">{{ zh ? '在主站运行' : 'Available in Gallery' }}</template>
        <template v-else-if="state === 'loading'">{{ zh ? '正在载入…' : 'Loading…' }}</template>
        <template v-else-if="state === 'failed'">{{
          zh ? '终端暂不可用' : 'Terminal unavailable'
        }}</template>
        <template v-else-if="state === 'closed'">{{ zh ? '已停止' : 'Stopped' }}</template>
        <template v-else>{{ size }}</template>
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
.selector {
  background: var(--paper);
}
.selector button {
  color: var(--ink);
  height: 46px;
  font-weight: 540;
  white-space: nowrap;
  border-bottom: 2px solid transparent;
  transition:
    color var(--feedback),
    border-color var(--feedback);
}
.selector button[aria-pressed='true'] {
  color: var(--manual-accent);
  border-color: currentColor;
}
.selector button:hover {
  color: var(--manual-accent);
}
.selector .live {
  display: flex;
  align-items: center;
  justify-content: center;
  min-width: 24px;
  gap: 7px;
  font: 580 11px/1 var(--mono);
  letter-spacing: 0.1em;
  margin-left: auto;
  color: var(--mut);
}
.live::before {
  content: '';
  width: 7px;
  height: 7px;
  background: var(--manual-red);
  border-radius: 50%;
  transition:
    border-radius var(--feedback),
    box-shadow var(--feedback);
  box-shadow:
    0 0 0 3px #ef412719,
    0 0 8px #ff66355a;
}
.live:is(:hover, :focus-visible)::before {
  border-radius: 1px;
  box-shadow: none;
}
.stage {
  /* Reserve the fitted viewport before Wasm loads and during reader layout changes. */
  height: min(65cqw, clamp(420px, 60cqw, 585px));
  grid-template-rows: minmax(0, 1fr);
  grid-template-columns: minmax(0, 1fr);
  display: grid;
  place-items: center;
  overflow: hidden;
  color: var(--mut);
  font: 500 13px/1.3 var(--mono);
}
.stage > :is(iframe, a, button) {
  width: 100%;
  height: 100%;
  border: 0;
}
.stage > :is(a, button) {
  display: grid;
  place-items: center;
  color: var(--manual-accent);
}
.stage .loading {
  opacity: 0;
}
.stage span,
.stage iframe {
  grid-area: 1 / 1;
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
@container (max-width: 510px) {
  .selector,
  .caption {
    padding-inline: 10px;
    gap: clamp(6px, 3.2cqw, 14px);
    font-size: clamp(11px, 3.4cqw, 13.5px);
  }
  .selector button {
    height: 41px;
  }
  .selector .live {
    font-size: 0;
    gap: 0;
  }
}
@container (max-width: 310px) {
  .selector {
    gap: 4px;
    justify-content: space-between;
  }
  .selector .live {
    margin-left: 0;
  }
}
</style>
