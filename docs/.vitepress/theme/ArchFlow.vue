<script setup>
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { useData } from 'vitepress';
import { SPECS as CORE_SPECS } from './arch-diagrams.js';
import { EXTRA_SPECS } from './arch-diagrams-extra.js';

const ALL_SPECS = { ...CORE_SPECS, ...EXTRA_SPECS };

const props = defineProps({
  kind: { type: String, required: true },
});

const { lang } = useData();
const zh = computed(() => lang.value === 'zh-CN');
const activeScenario = ref(0);
const activeStep = ref(0);
const playing = ref(false);
let playTimer = null;

function stopPlay() {
  if (playTimer !== null) {
    clearInterval(playTimer);
    playTimer = null;
  }
  playing.value = false;
}

watch(activeScenario, () => {
  activeStep.value = 0;
  stopPlay();
});

watch(() => props.kind, () => {
  activeScenario.value = 0;
  activeStep.value = 0;
  stopPlay();
});

onBeforeUnmount(stopPlay);

const spec = computed(() => ALL_SPECS[props.kind] || ALL_SPECS['reactive-dataflow']);
const currentScenario = computed(() => spec.value.scenarios[activeScenario.value] || spec.value.scenarios[0]);
const currentStep = computed(() => currentScenario.value.steps[activeStep.value] || currentScenario.value.steps[0]);

const parsedDesc = computed(() => {
  const raw = zh.value ? currentStep.value.zh : currentStep.value.en;
  if (!raw) return [];
  return raw.split(/(`[^`]+`)/g).filter(Boolean).map((part) => (
    part.startsWith('`') && part.endsWith('`')
      ? { code: true, text: part.slice(1, -1) }
      : { code: false, text: part }
  ));
});

const metricPills = computed(() => {
  const m = currentStep.value.metric;
  if (!m) return [];
  return String(m).split('·').map((s) => s.trim()).filter(Boolean);
});

function prevStep() {
  const len = currentScenario.value.steps.length;
  activeStep.value = (activeStep.value - 1 + len) % len;
}

function nextStep() {
  const len = currentScenario.value.steps.length;
  activeStep.value = (activeStep.value + 1) % len;
}

function selectStep(idx) {
  activeStep.value = Math.min(idx, currentScenario.value.steps.length - 1);
}

function togglePlay() {
  if (playing.value) {
    stopPlay();
    return;
  }
  const prefersReduced = typeof window !== 'undefined'
    && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  const intervalMs = prefersReduced ? 3400 : 2400;
  playing.value = true;
  playTimer = setInterval(nextStep, intervalMs);
}

function onKeydown(e) {
  if (e.key === 'ArrowRight') {
    e.preventDefault();
    nextStep();
  } else if (e.key === 'ArrowLeft') {
    e.preventDefault();
    prevStep();
  } else if (e.key === ' ') {
    e.preventDefault();
    togglePlay();
  }
}

function laneCenterPct(laneIndex) {
  return `${(laneIndex + 0.5) * (100 / 3)}%`;
}

function arrowSegmentStyle(st) {
  const leftLane = Math.min(st.from, st.to);
  const rightLane = Math.max(st.from, st.to);
  const leftPct = (leftLane + 0.5) * (100 / 3);
  const widthPct = (rightLane - leftLane) * (100 / 3);
  return {
    left: `${leftPct}%`,
    width: `${widthPct}%`,
  };
}

function layerY(idx) {
  return 24 + idx * 32;
}
</script>

<template>
  <section
    class="arch-flow"
    tabindex="0"
    :aria-label="zh ? spec.titleZh : spec.titleEn"
    @keydown="onKeydown"
  >
    <header class="arch-flow-head">
      <div class="arch-flow-title-group">
        <span class="arch-flow-eyebrow">
          <span class="arch-flow-eyebrow-dot" aria-hidden="true"></span>
          {{ spec.badge }}
        </span>
        <span class="arch-flow-divider" aria-hidden="true"></span>
        <strong class="arch-flow-title">{{ zh ? spec.titleZh : spec.titleEn }}</strong>
      </div>
      <div v-if="spec.scenarios.length > 1" class="arch-flow-scenarios" role="tablist">
        <button
          v-for="(sc, idx) in spec.scenarios"
          :key="idx"
          type="button"
          role="tab"
          class="arch-flow-tab"
          :class="{ active: activeScenario === idx }"
          :aria-selected="activeScenario === idx"
          @click="activeScenario = idx"
        >{{ zh ? sc.zh : sc.en }}</button>
      </div>
    </header>

    <!-- Mode A: Connected Signal Pipeline -->
    <div v-if="spec.mode === 'pipeline'" class="arch-pipeline-track" role="list">
      <div
        v-for="(node, idx) in spec.nodes"
        :key="node.id"
        class="arch-node-wrap"
        role="listitem"
      >
        <button
          type="button"
          class="arch-stage-card"
          :class="{ active: currentStep.node === idx, visited: currentStep.node > idx }"
          @click="selectStep(idx)"
        >
          <div class="arch-stage-top">
            <span class="arch-stage-tag">{{ node.tag }}</span>
            <span class="arch-stage-dot" aria-hidden="true"></span>
          </div>
          <strong class="arch-stage-name">{{ zh ? node.zh : node.en }}</strong>
          <code class="arch-stage-sub">{{ node.sub }}</code>
        </button>
        <div
          v-if="idx < spec.nodes.length - 1"
          class="arch-link"
          :class="{
            lit: currentStep.node > idx,
            flowing: currentStep.node === idx || currentStep.node === idx + 1,
          }"
          aria-hidden="true"
        >
          <svg viewBox="0 0 28 24">
            <line x1="2" y1="12" x2="23" y2="12" class="arch-link-track" />
            <path d="M19 8.2 L23.5 12 L19 15.8" class="arch-link-chevron" />
            <circle cx="4" cy="12" r="2.2" class="arch-link-pulse" />
          </svg>
        </div>
      </div>
    </div>

    <!-- Mode D: Architectural Layered Stack Cutaway -->
    <div v-else-if="spec.mode === 'layers'" class="arch-layers-board">
      <div class="arch-layers-col" role="list">
        <button
          v-for="(node, idx) in spec.nodes"
          :key="node.id"
          type="button"
          role="listitem"
          class="arch-layer-slab"
          :class="{ active: currentStep.node === idx, visited: currentStep.node > idx }"
          @click="selectStep(idx)"
        >
          <span class="arch-slab-num">{{ node.tag }}</span>
          <div class="arch-slab-copy">
            <strong class="arch-slab-name">{{ zh ? node.zh : node.en }}</strong>
            <code class="arch-slab-sub">{{ node.sub }}</code>
          </div>
          <span class="arch-slab-chip">
            <span class="arch-slab-chip-dot" aria-hidden="true"></span>
            {{ node.chip }}
          </span>
        </button>
      </div>
      <div class="arch-cutaway-viz" aria-hidden="true">
        <svg viewBox="0 0 268 184">
          <line x1="134" y1="14" x2="134" y2="170" class="arch-cutaway-axis" />
          <g
            v-for="(node, idx) in spec.nodes"
            :key="node.id"
            class="arch-iso-layer"
            :class="{ active: currentStep.node === idx }"
            @click="selectStep(idx)"
          >
            <polygon
              :points="`134,${layerY(idx)} 236,${layerY(idx) + 22} 134,${layerY(idx) + 44} 32,${layerY(idx) + 22}`"
              class="arch-iso-plate"
            />
            <circle cx="58" :cy="layerY(idx) + 22" r="2.8" class="arch-iso-dot" />
            <text x="134" :y="layerY(idx) + 25.5" text-anchor="middle" class="arch-iso-label">
              L0{{ idx + 1 }} · {{ node.chip }}
            </text>
          </g>
        </svg>
        <span class="arch-cutaway-cap">
          L0{{ (currentStep.node ?? 0) + 1 }} · {{ spec.nodes[currentStep.node ?? 0]?.chip }}
        </span>
      </div>
    </div>

    <!-- Mode C: Interactive UML Class & Dependency Graph -->
    <div v-else-if="spec.mode === 'uml'" class="arch-uml-grid" role="list">
      <template v-for="(box, bIdx) in spec.boxes" :key="bIdx">
        <button
          type="button"
          role="listitem"
          class="arch-uml-card"
          :class="{ active: currentStep.box === bIdx }"
          @click="selectStep(bIdx)"
        >
          <div class="arch-uml-head">
            <span class="arch-uml-stereo">{{ box.stereo }}</span>
            <strong class="arch-uml-name">{{ box.title }}</strong>
          </div>
          <ul class="arch-uml-section">
            <li v-for="(f, fIdx) in box.fields" :key="fIdx"><code>{{ f }}</code></li>
          </ul>
          <ul class="arch-uml-section methods">
            <li v-for="(m, mIdx) in box.methods" :key="mIdx"><code>{{ m }}</code></li>
          </ul>
        </button>
        <div
          v-if="bIdx < spec.boxes.length - 1"
          class="arch-uml-rel"
          :class="{ lit: currentStep.box === bIdx || currentStep.box === bIdx + 1 }"
          aria-hidden="true"
        >
          <span>{{ spec.relations[bIdx] }}</span>
        </div>
      </template>
    </div>

    <!-- Mode B: Precision 3-Lane Swimlane Sequence Diagram -->
    <div v-else class="arch-swimlane-board">
      <div class="arch-swimlane-headers">
        <div
          v-for="(lane, lIdx) in spec.lanes"
          :key="lIdx"
          class="arch-lane-header"
          :class="{ lit: currentStep.from === lIdx || currentStep.to === lIdx }"
        >
          <span class="arch-lane-index">0{{ lIdx + 1 }}</span>
          <strong>{{ zh ? lane.zh : lane.en }}</strong>
        </div>
      </div>
      <div class="arch-swimlane-body">
        <div
          v-for="lIdx in 3"
          :key="lIdx"
          class="arch-lane-lifeline"
          :style="{ left: laneCenterPct(lIdx - 1) }"
          aria-hidden="true"
        ></div>
        <button
          v-for="(st, sIdx) in currentScenario.steps"
          :key="sIdx"
          type="button"
          class="arch-seq-step"
          :class="{ active: activeStep === sIdx }"
          @click="activeStep = sIdx"
        >
          <template v-if="st.from !== st.to">
            <div
              class="arch-seq-connector"
              :class="{ reverse: st.to < st.from }"
              :style="arrowSegmentStyle(st)"
            >
              <span class="arch-seq-origin" aria-hidden="true"></span>
              <span class="arch-seq-line" aria-hidden="true"></span>
              <span class="arch-seq-head" aria-hidden="true"></span>
              <span class="arch-seq-pill">
                <b>0{{ sIdx + 1 }}</b>
                <code>{{ st.label }}</code>
              </span>
            </div>
          </template>
          <template v-else>
            <div
              class="arch-seq-self"
              :style="{ left: laneCenterPct(st.from) }"
            >
              <span class="arch-seq-pill self">
                <b>0{{ sIdx + 1 }}</b>
                <code>{{ st.label }}</code>
              </span>
            </div>
          </template>
        </button>
      </div>
    </div>

    <!-- Refined Inspector Dock -->
    <footer class="arch-flow-inspector">
      <div class="arch-flow-stepper">
        <button
          type="button"
          class="arch-step-nav"
          :class="{ playing }"
          :aria-label="playing ? (zh ? '暂停播放' : 'Pause') : (zh ? '自动播放' : 'Auto-step')"
          @click="togglePlay"
        >{{ playing ? '⏸' : '▶' }}</button>
        <button
          type="button"
          class="arch-step-nav"
          :aria-label="zh ? '上一步' : 'Previous step'"
          @click="prevStep"
        >←</button>
        <button
          v-for="(st, idx) in currentScenario.steps"
          :key="idx"
          type="button"
          class="arch-step-pill"
          :class="{ active: activeStep === idx }"
          @click="activeStep = idx"
        >0{{ idx + 1 }}</button>
        <button
          type="button"
          class="arch-step-nav"
          :aria-label="zh ? '下一步' : 'Next step'"
          @click="nextStep"
        >→</button>
      </div>
      <div class="arch-flow-detail">
        <p class="arch-flow-desc">
          <template v-for="(seg, idx) in parsedDesc" :key="idx">
            <code v-if="seg.code">{{ seg.text }}</code>
            <template v-else>{{ seg.text }}</template>
          </template>
        </p>
        <div class="arch-flow-code-row">
          <code>{{ currentStep.code }}</code>
          <div v-if="metricPills.length" class="arch-flow-metrics">
            <span v-for="(m, idx) in metricPills" :key="idx" class="arch-flow-metric">{{ m }}</span>
          </div>
        </div>
      </div>
    </footer>
  </section>
</template>
