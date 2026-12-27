<script setup>
import { computed, onBeforeUnmount, ref } from 'vue';
import { useData, withBase } from 'vitepress';
import { loadTutorial } from './tutorial-runtime';
import { pageMotion } from './reading-motion';
import { orthographic } from './manual/projection';

// All four layers share the same top face, edge tangencies and vertical shadow axis.
const plane = orthographic(1, 0.45, 0.6);
const width = 54,
  height = 27.5,
  radius = 2.8;
const cx = 41,
  cy = 16.7;
const unit = (n) => n + 'cqw';
const drop = (depth) => plane.lift(-depth).map(unit).join(' ');
const origin = (x, y) => ({ left: unit(cx + x), top: unit(cy + y) });
const [right, side] = plane.project(width / 2 - radius, height / 2 - radius);
const [near, bottom] = plane.project(radius - width / 2, height / 2 - radius);
const rx = radius * plane.scale;
const ry = rx * plane.tilt;
const pillars = [
  origin(-right - rx, -side),
  origin(right + rx, side),
  origin(near, bottom + ry),
  origin(-near, -bottom - ry),
];
const [pinX, pinY] = plane.project(width / 2, 0);
const drawing = {
  '--plane': plane.matrix,
  '--upright': plane.inverse,
  '--front': `matrix(1,0,${plane.lift(-1)},0,0)`,
  '--width': unit(width),
  '--height': unit(height),
  '--radius': unit(radius),
  '--left': unit(cx - width / 2),
  '--top': unit(cy - height / 2),
  '--pin-x': unit(cx + pinX),
  '--pin-y': unit(cy + pinY),
  '--rim': drop(0.28),
  '--edge-depth': drop(0.84),
  '--base-depth': drop(1.22),
  '--shadow': drop(2.3),
};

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
    <div class="explosion" :class="{ checked }" :style="drawing">
      <div id="mirui-section-shadow" class="cloud"></div>
      <div v-for="(point, i) in pillars" :key="i" class="pillar" :style="point"></div>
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
            <i aria-hidden="true">
              <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2">
                <path d="m3 8 3 3 7-7" />
              </svg>
              <span v-if="i === 0" class="clicker">
                <svg viewBox="0 0 32 36">
                  <path
                    d="M28 3 4 19 15 20 20 31Z"
                    stroke="white"
                    stroke-width="2"
                    stroke-linejoin="round"
                    fill="var(--hot)"
                  />
                </svg>
              </span>
            </i>
            {{ task }}
          </div>
        </div>
        <button
          class="hit-area"
          :aria-label="zh ? '切换第一项任务' : 'Toggle the first task'"
          :aria-pressed="checked"
          :disabled="pending"
          @click="toggle"
        ></button>
      </div>
      <nav class="callouts" :aria-label="zh ? '单帧四层章节' : 'Frame layers'">
        <a
          v-for="(level, index) in levels"
          :key="level.href"
          :href="localeHref(level.href)"
          :style="{ '--level': index }"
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
  height: 68cqw;
  isolation: isolate;
  --step: 11.6cqw;
  --rise: -1.25cqw;
  --lift: 0.38s cubic-bezier(0.23, 0.9, 0.26, 1);
  --labels: 82cqw;
  --surface: linear-gradient(115deg, #fff, #f6f8ff 52%, #e5edff);
  --circuit: linear-gradient(115deg, #fffffff5, #e1e9ffeb 50%, #b5caffd9);
  --grid: linear-gradient(122deg, #edf4ffef, #c9daffe0 48%, #dbe6ffd9);
  --rim-color: #edf3ff;
  --side-color: #93a9e2;
  --check: white;
  --chip: #3455f5;
  --tracks: #5470d0;
}
.dark .explosion {
  --surface: linear-gradient(120deg, #293759, #1d2947 60%, #152243);
  --circuit: linear-gradient(120deg, #23335be8, #1e2a4fed 50%, #172245ea);
  --grid: linear-gradient(120deg, #192b51ec, #213869ce 48%, #172448e3);
  --rim-color: #526caf;
  --side-color: #0d1838;
  --check: #15203d;
  --chip: #4262ff;
  --tracks: #88a3ff;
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
.slab {
  position: absolute;
  left: var(--left);
  top: calc(var(--top) + var(--level) * var(--step));
  width: var(--width);
  height: var(--height);
  transform: var(--plane);
  border-radius: var(--radius);
  transition:
    translate var(--lift),
    filter 0.35s;
  box-shadow:
    inset 0 0 0 1px #ffffff58,
    var(--rim) var(--rim-color),
    var(--edge-depth) var(--side-color),
    var(--shadow) 3.5cqw #12295b3a;
}
.base {
  --level: 3;
  background: linear-gradient(137deg, #334c8c, #223c85 45%, #122970);
  border: 1px solid #516ec2;
  box-shadow:
    inset 0 0 1px 1px #caddff80,
    var(--rim) #4568c0,
    var(--base-depth) #10214b,
    var(--shadow) 4cqw #1a32a63d;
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
  background: #0d1d4c;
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
  height: 0.78cqw;
  width: 21%;
  left: 59%;
  top: 100%;
  transform-origin: 0 0;
  transform: var(--front);
  border-radius: 0.26cqw;
  background: #080e25;
  box-shadow: inset 0 0 0 0.14cqw #8ba8ff;
}
.serial {
  position: absolute;
  bottom: 4%;
  right: 13%;
  color: #fbfdff;
  background: #203577;
  font: 500 1.18cqw var(--mono);
  letter-spacing: 0.09em;
  padding: 0 0.62cqw;
}
.wire {
  --level: 2;
  background: var(--grid);
  border: 1px solid #799aff;
  backdrop-filter: blur(3px);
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
  --level: 1;
  background: var(--circuit);
  border: 1px solid #96adeb;
  backdrop-filter: blur(4px);
  color: var(--tracks);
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
    var(--edge-depth) #2547c0,
    var(--shadow) 1.8cqw #11387f55;
  display: grid;
  place-items: center;
}
.core svg {
  width: 67%;
  fill: white;
}
.charge {
  stroke: var(--tracks);
}
.screen {
  --level: 0;
  background: var(--surface);
  outline: 1px solid var(--side-color);
  color: var(--ink);
}
.inner {
  position: absolute;
  inset: 6% 4%;
  border: 1px solid var(--cover-rule);
  border-radius: 1.9cqw;
  background: var(--surface);
  padding: 1.55cqw 3.3cqw;
}
.inner strong {
  display: block;
  font: 690 3.25cqw/1.28 var(--font);
  letter-spacing: -0.06em;
}
.readout {
  position: absolute;
  right: 7%;
  top: 9%;
  font: 600 2.05cqw var(--mono);
  color: var(--manual-accent);
}
.loadbar {
  height: 0.8cqw;
  margin: 1.25cqw 0;
  background: var(--cover-rule);
  border-radius: 3cqw;
  overflow: hidden;
}
.loadbar b {
  display: block;
  width: 33.33%;
  height: 100%;
  background: var(--chip);
  transition: width 0.36s;
}
.task {
  display: flex;
  align-items: center;
  gap: 1.6cqw;
  font: 540 2.12cqw/1.98 var(--font);
}
.task i {
  position: relative;
  width: 2.65cqw;
  height: 2.65cqw;
  border: 1px solid #9aaac8;
  background: var(--check);
  color: transparent;
  border-radius: 0.64cqw;
}
.task.done,
.checked .first {
  color: var(--mut);
  text-decoration: line-through;
}
.done i,
.checked .first i {
  color: white;
  background: var(--chip);
  border-color: var(--chip);
}
.first i {
  box-shadow: 0 0 0 0.85cqw #ff603319;
  border-color: #f35031;
}
.hit-area {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  border-radius: inherit;
  z-index: 3;
}
.clicker {
  position: absolute;
  left: 25%;
  top: 70%;
  width: 5.4cqw;
  transform-origin: 0 0;
  transform: var(--upright);
  pointer-events: none;
  z-index: 4;
}
.clicker svg {
  display: block;
  width: 100%;
  filter: drop-shadow(0 0.4cqw 0.5cqw #13215452);
  translate: -87.5% -8.333%;
  transform-origin: 87.5% 8.333%;
  transition: scale 0.2s;
}
.screen:has(.hit-area:hover) .clicker svg {
  scale: 0.91;
}
.screen.on .clicker svg {
  scale: 0.76;
}
.pillar {
  position: absolute;
  width: 1px;
  height: calc(3 * var(--step));
  border-left: 1px dashed #889aec9c;
  transition:
    translate var(--lift),
    height var(--lift);
  pointer-events: none;
}
.explosion:has(.base.on) .pillar {
  height: calc(3 * var(--step) + var(--rise));
}
.explosion:has(.screen.on) .pillar {
  translate: 0 var(--rise);
  height: calc(3 * var(--step) - var(--rise));
}
.callouts a {
  position: absolute;
  left: var(--labels);
  top: calc(var(--pin-y) + var(--level) * var(--step) - 0.8em);
  font-size: clamp(10px, 2.07cqw, 14px);
  white-space: nowrap;
  color: var(--mut);
  line-height: 1.6;
}
.callouts b {
  display: block;
  color: var(--ink);
  font: 550 clamp(11px, 2.24cqw, 15px)/1.55 var(--mono);
}
.callouts a:before,
.callouts a:after {
  position: absolute;
  content: '';
  pointer-events: none;
  left: calc(var(--pin-x) - var(--labels));
  top: 0.8em;
  transition:
    translate var(--lift),
    background-color 0.2s;
}
.callouts a:before {
  width: calc(var(--labels) - var(--pin-x) - 1.6cqw);
  height: 1px;
  background: linear-gradient(90deg, #6288ff, #869ee86e);
}
.callouts a:after {
  width: 1.05cqw;
  height: 1.05cqw;
  transform: translate(-50%, -50%);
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
.callouts a.on:before,
.callouts a.on:after,
.slab.on {
  translate: 0 var(--rise);
}
.slab.on {
  filter: saturate(1.1) brightness(1.04);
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
.site-motion-off .frame-cutaway *,
.site-motion-off .callouts a::before,
.site-motion-off .callouts a::after {
  transition: none !important;
}
@media (prefers-reduced-motion: reduce) {
  .frame-cutaway *,
  .callouts a::before,
  .callouts a::after {
    transition: none !important;
  }
}
@container (max-width: 410px) {
  .explosion {
    --labels: 77cqw;
  }
}
</style>
