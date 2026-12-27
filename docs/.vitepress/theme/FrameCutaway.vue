<script setup>
import { computed, onBeforeUnmount, ref } from 'vue';
import { useData, withBase } from 'vitepress';
import { loadTutorial } from './tutorial-runtime';
import { pageMotion } from './reading-motion';

const { lang } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const completed = ref(1);
const checked = ref(false);
const pending = ref(false);
const active = ref(-1);
const failed = ref(false);
const levels = [
  {
    name: 'Input',
    en: 'Hit testing',
    zh: '命中与手势',
    detail: 'Tap · Gesture',
    href: '/events.html#recognized-gesture-batches',
  },
  {
    name: 'Model',
    en: 'Subscriptions',
    zh: '状态订阅',
    detail: 'Task::toggle',
    href: '/state-management.html#registered-model-instances',
  },
  {
    name: 'Layout',
    en: 'Dirty regions',
    zh: '布局与脏区',
    detail: 'View · PrevRect',
    href: '/backend-fallback.html',
  },
  {
    name: 'Surface',
    en: 'Output',
    zh: '绘制与输出',
    detail: 'Canvas · Surface',
    href: '/backend-targets.html#renderer-scopes',
  },
];
const localeHref = (href) => withBase((zh.value ? '/zh' : '/en') + href);
let example;
let frame = 0;
let destroyed = false;

function highlight(index) {
  if (!pending.value) active.value = index;
}

function animate(nextChecked, nextCount) {
  const start = performance.now();
  function draw(now) {
    const step = pageMotion.value ? Math.floor((now - start) / 215) : 4;
    if (step >= 1) checked.value = nextChecked;
    if (step >= 3) completed.value = nextCount;
    if (step >= 4) {
      active.value = -1;
      pending.value = false;
    } else {
      active.value = step;
      frame = requestAnimationFrame(draw);
    }
  }
  draw(start);
}

async function toggle() {
  if (pending.value) return;
  pending.value = true;
  failed.value = false;
  try {
    const module = await loadTutorial();
    if (destroyed) return;
    example ??= module.FrameExample.create();
    animate(example.toggle(), example.completed());
  } catch {
    if (!destroyed) {
      failed.value = true;
      pending.value = false;
    }
  }
}

onBeforeUnmount(() => {
  destroyed = true;
  cancelAnimationFrame(frame);
  example?.free();
});
</script>

<template>
  <div class="frame-cutaway">
    <div class="explosion" :class="{ checked }">
      <div id="mirui-section-shadow" class="cloud"></div>
      <div class="pillar p1"></div>
      <div class="pillar p2"></div>
      <div class="pillar p3"></div>
      <div class="pillar p4"></div>
      <div id="mirui-section-plate" class="slab base" :class="{ on: active === 3 }" aria-hidden="true">
        <div class="pads"></div>
        <div class="lcd">
          <div id="mirui-section-pixels" class="pix"></div>
          <div class="bitmap"></div>
        </div>
        <div class="port"></div>
        <b class="serial">MIRUI&nbsp; / &nbsp;RGB565</b>
      </div>
      <div class="slab wire" :class="{ on: active === 2 }" aria-hidden="true">
        <div id="mirui-section-grid" class="wGrid"><em></em><em></em><em></em><em></em></div>
      </div>
      <div class="slab logic" :class="{ on: active === 1 }" aria-hidden="true">
        <svg viewBox="0 0 300 152" width="100%" height="100%" fill="none">
          <g stroke="currentColor" stroke-width="1.4">
            <path
              d="M30 39H56L96 78H120 M42 77H120 M30 115H63L100 78 M178 78H216L251 40H279 M180 78H273 M175 78H203L244 115H273 M180 65H206L246 25H271 M70 124H105L125 105"
            />
            <circle cx="30" cy="39" r="5" />
            <circle cx="42" cy="77" r="5" />
            <circle cx="30" cy="115" r="5" />
            <circle cx="272" cy="77" r="5" />
            <circle cx="273" cy="115" r="5" />
            <circle cx="276" cy="39" r="5" />
          </g>
          <path class="charge" d="M30 115H63L100 78H203L244 115H273" stroke-width="3" />
        </svg>
        <div class="core">
          <svg viewBox="-150 -155 300 310"><use href="#manual-eye" /></svg>
        </div>
      </div>

      <div class="slab screen" :class="{ on: active === 0 }">
        <div class="inner">
          <strong>Task list</strong>
          <span class="readout" role="status">{{ completed }} / 3</span>
          <div class="loadbar"><b :style="{ width: (completed / 3) * 100 + '%' }"></b></div>
          <div
            v-for="(task, i) in ['Connect the display', 'Open a window', 'Try the browser']"
            :key="task"
            class="task"
            :class="{ first: i === 0, done: i === 1 }"
          >
            <i aria-hidden="true"
              ><svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2">
                <path d="m3 8 3 3 7-7" /></svg></i
            >{{ task }}
          </div>
        </div>
      </div>
      <button
        class="hit-area"
        :aria-label="zh ? '切换第一项任务' : 'Toggle the first task'"
        :aria-pressed="checked"
        :disabled="pending"
        @click="toggle"
      ></button>
      <div class="clicker" aria-hidden="true">
        <svg viewBox="0 0 32 36">
          <path
            d="M4 3 28 19 17 20 12 31Z"
            stroke="white"
            stroke-width="2"
            stroke-linejoin="round"
            fill="var(--hot)"
          />
        </svg>
      </div>
      <nav class="callouts" :aria-label="zh ? '单帧四层章节' : 'Frame layers'">
        <a
          v-for="(level, index) in levels"
          :key="level.href"
          :href="localeHref(level.href)"
          :class="{ on: active === index }"
          :title="level.detail"
          @mouseenter="highlight(index)"
          @mouseleave="highlight(-1)"
          @focus="highlight(index)"
          @blur="highlight(-1)"
        >
          <b>{{ level.name }}</b
          >{{ zh ? level.zh : level.en }}
        </a>
      </nav>
    </div>
    <button
      class="fire frame-trigger"
      type="button"
      :disabled="pending"
      :aria-pressed="checked"
      @click="toggle"
    >
      <i aria-hidden="true"></i>
      <span v-if="failed" role="status">{{
        zh ? '加载失败，点击重试' : 'Could not load the example. Retry'
      }}</span>
      <span v-else>{{
        zh
          ? checked
            ? '撤回勾选，重放这一帧'
            : '点一下，看一帧如何更新'
          : checked
            ? 'Undo and replay'
            : 'Tap to trace one frame'
      }}</span>
    </button>
  </div>
</template>

<style scoped>
.frame-cutaway {
  width: 100%;
  position: relative;
  container-type: inline-size;
}
.explosion {
  position: relative;
  width: 100%;
  height: 66cqw;
  isolation: isolate;
  --steel: #b4c3eb;
}
.cloud {
  position: absolute;
  width: 72%;
  height: 32%;
  top: 65%;
  left: 7%;
  background: radial-gradient(closest-side, #304aff45, transparent);
  transform: rotate(-9deg);
  filter: blur(9px);
}
.slab,
.hit-area {
  position: absolute;
  left: 15%;
  width: 54%;
  height: 42%;
  transform: matrix(0.92, -0.24, 0.74, 0.62, 0, 0);
  border-radius: 2.8cqw;
  transition:
    translate 0.42s cubic-bezier(0.23, 0.9, 0.26, 1),
    filter 0.35s;
}
.slab {
  filter: saturate(0.16) sepia(0.25);
  box-shadow:
    inset 0 0 0 1px #fff9,
    0 0.2cqw 0 #b3c0e0,
    0 0.65cqw 0 #dfe7ff,
    0 0.9cqw 0 #9fadcd,
    0 1.8cqw 3cqw #12295b28;
}
.base {
  filter: grayscale(1);
  top: 57%;
  background: linear-gradient(137deg, #456bff, #284af2 45%, #1833ba);
  border: 1px solid #4767fe;
  box-shadow:
    inset 0 0 1px 1px #caddff80,
    0 0.5cqw 0 #133acb,
    0 1cqw 0 #163098,
    0 1.22cqw 0 #263d7d,
    0 3.6cqw 4.6cqw #1a32a63d;
}
.pads {
  position: absolute;
  inset: 3% 10%;
  border-top: 0.9cqw solid;
  border-bottom: 0.9cqw solid;
  border-image: repeating-linear-gradient(90deg, #d9e6ff 0 0.58cqw, transparent 0.58cqw 1.15cqw) 10;
}
.lcd {
  position: absolute;
  inset: 11% 7% 14%;
  border-radius: 1.4cqw;
  border: 1px solid #fff6;
  background: #162fa4;
  box-shadow: inset 0 0.5cqw 1.5cqw #10299a;
}
.pix {
  position: absolute;
  inset: 4%;
  background: radial-gradient(#8fa6ff 36%, transparent 41%) center/1.23cqw 1.23cqw;
  opacity: 0.73;
}
.bitmap {
  position: absolute;
  left: 11%;
  top: 57%;
  height: 11%;
  width: 48%;
  background: repeating-linear-gradient(90deg, #e5fcff 0 0.82cqw, transparent 0.82cqw 1.23cqw);
  filter: drop-shadow(0 0 4px #87ebff);
  transition: width 0.4s;
}
.port {
  position: absolute;
  height: 5%;
  width: 21%;
  left: 59%;
  bottom: -8%;
  border-radius: 0.6cqw;
  background: linear-gradient(#131e59, #3446a0);
  box-shadow: 0 1px #a6cfff90;
}
.serial {
  position: absolute;
  bottom: 4%;
  right: 13%;
  color: #fbfdff;
  background: #2a44dc;
  font: 500 1.18cqw var(--mono);
  letter-spacing: 0.09em;
  padding: 0 0.62cqw;
}
.wire {
  top: 39%;
  background: linear-gradient(122deg, #e6f3ffd6, #a0c4ffb8 48%, #b1c9ffab);
  border: 1px solid #799aff;
  backdrop-filter: blur(3px);
  box-shadow:
    inset 0 0 0 1px #fffd,
    0 0.2cqw 0 #bcccf5,
    0 0.5cqw 0 #6f97e6,
    0 2cqw 3.5cqw #12379532;
}
.wGrid {
  position: absolute;
  inset: 8% 6%;
  background:
    linear-gradient(90deg, #457de468 1px, transparent 1px),
    linear-gradient(#457de468 1px, transparent 1px);
  background-size: 2cqw 2cqw;
  border: 1px solid #6388ec;
  border-radius: 1cqw;
}
.wGrid em {
  position: absolute;
  left: 6%;
  width: 86%;
  height: 18%;
  top: 6%;
  border: 1px solid #4371e2;
  border-radius: 0.4cqw;
}
.wGrid em:nth-child(2) {
  top: 29%;
}
.wGrid em:nth-child(3) {
  top: 52%;
  width: 70%;
  border: 1.5px dashed #214ff4;
  background: #718aff63;
}
.wGrid em:nth-child(4) {
  top: 75%;
  width: 80%;
}
.logic {
  filter: sepia(0.35) saturate(0.25);
  top: 21%;
  background: linear-gradient(115deg, #fffffff5, #e1e9ffcf 50%, #acbff4ce);
  border: 1px solid #96adeb;
  backdrop-filter: blur(4px);
  color: #5874e6;
}
.core {
  width: 22%;
  aspect-ratio: 1;
  position: absolute;
  left: 38%;
  top: 30%;
  border-radius: 1.3cqw;
  background: linear-gradient(140deg, #6388ff, #2b51ee);
  box-shadow:
    0 0.7cqw #2547c0,
    0 1cqw 1.8cqw #11387f66;
  display: grid;
  place-items: center;
}
.core svg {
  width: 67%;
  fill: white;
}
.charge {
  stroke: #3853fa;
}
.screen {
  top: 2.8%;
  background: linear-gradient(115deg, #fff, #f6f8ff 52%, #e5edff);
  box-shadow:
    inset 0 0 0 0.3cqw #fffffff5,
    0 0.15cqw 0 #a8b4d4,
    0 0.3cqw #e4ebfc,
    0 0.62cqw #c7d1ec,
    0 1cqw #aab9dc,
    0 1.12cqw #8594bf,
    0 2.8cqw 4.5cqw #243b8655;
  outline: 1px solid #a5b6d8;
  color: #162036;
}
.inner {
  position: absolute;
  inset: 6% 4%;
  border: 1px solid #d5ddf2;
  border-radius: 1.9cqw;
  background: linear-gradient(160deg, #fff, #edf2ff);
  padding: 1.55cqw 3.3cqw;
}
.inner strong {
  font: 690 3.25cqw var(--font);
  letter-spacing: -0.06em;
}
.readout {
  position: absolute;
  right: 7%;
  top: 9%;
  font: 600 2.05cqw var(--mono);
  color: #2a4ae9;
}
.loadbar {
  height: 0.8cqw;
  margin: 1.25cqw 0;
  background: #dce3fb;
  border-radius: 3cqw;
  overflow: hidden;
}
.loadbar b {
  display: block;
  width: 33.33%;
  height: 100%;
  background: #355afa;
  transition: width 0.36s;
}
.task {
  display: flex;
  align-items: center;
  gap: 1.6cqw;
  font: 540 2.12cqw/1.98 var(--font);
}
.task i {
  width: 2.65cqw;
  height: 2.65cqw;
  border: 1px solid #9aaac8;
  background: white;
  color: transparent;
  border-radius: 0.64cqw;
}
.task.done,
.checked .first {
  color: #7986a3;
  text-decoration: line-through;
}
.done i,
.checked .first i {
  color: white;
  background: #3359f6;
  border-color: #3359f6;
}
.first i {
  box-shadow: 0 0 0 0.85cqw #ff603319;
  border-color: #f35031;
}
.hit-area {
  top: 2.8%;
  z-index: 3;
}
.clicker {
  position: absolute;
  width: 6.6%;
  left: 26%;
  top: 31%;
  filter: drop-shadow(0 3px 3px #60210045);
  pointer-events: none;
  transition: translate 0.3s;
  z-index: 4;
}
.hit-area:hover ~ .clicker {
  translate: -3px -4px;
}
.pillar {
  height: 55%;
  width: 1px;
  position: absolute;
  border-left: 1px dashed #889aec9c;
}
.p1 {
  left: 8%;
  top: 20%;
}
.p2 {
  left: 56%;
  top: 3%;
}
.p3 {
  left: 27%;
  top: 44%;
}
.p4 {
  left: 76%;
  top: 26%;
}
.callouts a {
  position: absolute;
  left: 83%;
  top: 12%;
  font-size: clamp(11px, 2.07cqw, 14px);
  white-space: nowrap;
  color: var(--mut);
  line-height: 1.65;
}
.callouts a:nth-child(2) {
  top: 30%;
}
.callouts a:nth-child(3) {
  top: 48%;
}
.callouts a:nth-child(4) {
  top: 66%;
}
.callouts b {
  display: block;
  color: var(--ink);
  font: 550 clamp(11px, 2.24cqw, 15px) var(--mono);
}
.callouts a:before {
  filter: grayscale(0.83);
  position: absolute;
  content: '';
  right: calc(100% + 1.8cqw);
  top: 1.55cqw;
  width: 13cqw;
  height: 1px;
  background: linear-gradient(90deg, #6288ff, #869ee86e);
}
.callouts a:after {
  position: absolute;
  content: '';
  right: calc(100% + 14.4cqw);
  top: 1.08cqw;
  width: 1cqw;
  height: 1cqw;
  border-radius: 50%;
  background: #4367f9;
  box-shadow: 0 0 0 0.5cqw #ffffffb3;
}
.callouts a.on:after,
.callouts a:hover:after {
  background: var(--hot);
  box-shadow: 0 0 0 0.65cqw #ff947077;
}
.callouts a.on b,
.callouts a:hover b {
  color: var(--manual-accent);
}
.slab.on {
  translate: 0 -1.45cqw;
  filter: saturate(0.6) sepia(0.15) brightness(1.04);
}
.checked .bitmap {
  width: 72%;
}
.checked .wGrid em:nth-child(3) {
  background: #ff8a5566;
  border-color: #f74719;
}
.checked .charge {
  stroke: #f04a22;
}
.fire {
  display: flex;
  align-items: center;
  margin: 1cqw auto 0;
  gap: 8px;
  color: var(--mut);
  font-size: 13px;
  font-weight: 500;
  padding: 6px 8px;
}
.fire i {
  display: grid;
  place-items: center;
  border-radius: 50%;
  background: var(--manual-accent);
  color: var(--bg);
  width: 20px;
  height: 20px;
  font-size: 10px;
  padding-left: 1px;
}
.fire:hover {
  color: var(--manual-accent);
}
.fire i::before {
  content: '';
  display: block;
  border-left: 6px solid currentColor;
  border-top: 4px solid transparent;
  border-bottom: 4px solid transparent;
}
.site-motion-off .frame-cutaway * {
  transition: none;
}
@media (prefers-reduced-motion: reduce) {
  .frame-cutaway * {
    transition: none;
  }
}
@media (max-width: 840px) {
  .callouts a {
    font-size: 10px;
    left: 82%;
  }
  .callouts b {
    font-size: 11px;
  }
}
</style>
