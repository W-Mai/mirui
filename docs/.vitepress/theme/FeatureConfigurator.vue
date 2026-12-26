<script setup>
import { computed, ref } from 'vue';
import { useData } from 'vitepress';
import { TARGETS, supported, generate } from './feature-config.mjs';

const { lang, theme } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const OPTIONAL_FLAGS = [
  { id: 'quad-aa', en: 'quad-aa (3D AA)', zh: 'quad-aa（3D 抗锯齿）', descEn: 'Smooth edges on 3D quads', descZh: '3D 变换四边形边缘抗锯齿' },
  { id: 'complex-scripts', en: 'Complex scripts', zh: '复杂文字整形', descEn: 'Arabic, Devanagari, and Thai shaping (default-on)', descZh: '阿拉伯语、天城文与泰语整形（默认开启）' },
  { id: 'audio', en: 'Audio PCM', zh: '音频合成', descEn: 'Zero-alloc AudioMixer + platform sink', descZh: '零分配整数 PCM 混音与平台输出' },
  { id: 'persistence', en: 'Persistence', zh: '状态持久化', descEn: '#[persist] + postcard snapshots', descZh: '#[persist] 与 postcard 快照落盘' },
  { id: 'perf', en: 'Perf tracing', zh: '性能追踪', descEn: 'Perfetto spans + backend probes', descZh: 'Perfetto 跨度与后端证据探针' },
  { id: 'sync', en: 'Shared textures', zh: '跨线程纹理', descEn: 'Cross-thread Arc texture handoff', descZh: '跨线程只读纹理安全移交' },
];

const LOG_MODES = [
  { id: 'default', en: 'Runtime default', zh: '运行期默认' },
  { id: 'log-max-level-warn', en: 'Cap: WARN (DCE)', zh: '编译期上限 WARN' },
  { id: 'log-max-level-off', en: 'Cap: OFF (0 B)', zh: '编译期全关 (0 B)' },
  { id: 'log-bridge', en: 'Bridge: log', zh: '桥接 log crate' },
  { id: 'tracing-bridge', en: 'Bridge: tracing', zh: '桥接 tracing' },
];

const targetId = ref('esp32c3');
const selected = ref(['persistence']);
const logMode = ref('log-max-level-warn');
const preset = ref('auto');
const affine = ref(false);
const copied = ref(false);
let copyTimer;

const currentTarget = computed(() => TARGETS.find(t => t.id === targetId.value) || TARGETS[0]);

function toggleFlag(id) {
  if (selected.value.includes(id)) {
    selected.value = selected.value.filter(f => f !== id);
  } else {
    selected.value = [...selected.value, id];
  }
}

const setup = computed(() => generate(currentTarget.value, {
  version: theme.value?.version,
  selected: selected.value,
  log: logMode.value,
  preset: preset.value,
  affine: affine.value,
}));

async function copyAll() {
  const payload = `${setup.value.toml}\n\n${setup.value.rust}\n`;
  try {
    await navigator.clipboard.writeText(payload);
    copied.value = true;
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => { copied.value = false; }, 1600);
  } catch {}
}
</script>

<template>
  <section class="mirui-tool-card" :aria-label="zh ? '目标平台与特性配置器' : 'Target and Feature Configurator'">
    <header class="mirui-tool-head">
      <div class="mirui-tool-title-row">
        <span class="mirui-tool-dot" aria-hidden="true"></span>
        <strong class="mirui-tool-title">{{ zh ? '目标平台与 Cargo 特性配置器' : 'Target & Feature Configurator' }}</strong>
      </div>
      <span class="mirui-tool-meta">{{ zh ? currentTarget.footprintZh : currentTarget.footprintEn }}</span>
    </header>

    <div class="mirui-tool-section">
      <span class="mirui-tool-label">{{ zh ? '01 · 目标平台' : '01 · TARGET' }}</span>
      <div class="mirui-pill-row">
        <button
          v-for="t in TARGETS"
          :key="t.id"
          type="button"
          class="mirui-pill"
          :class="{ active: targetId === t.id }"
          :aria-pressed="targetId === t.id"
          @click="targetId = t.id"
        >
          {{ zh ? t.zh : t.en }}
        </button>
      </div>
    </div>

    <div class="mirui-tool-grid">
      <div class="mirui-tool-section">
        <span class="mirui-tool-label">{{ zh ? '02 · 可选能力' : '02 · CAPABILITIES' }}</span>
        <div class="mirui-pill-row">
          <button
            v-for="f in OPTIONAL_FLAGS"
            :key="f.id"
            type="button"
            class="mirui-pill"
            :disabled="!supported(currentTarget, f.id)"
            :aria-pressed="supported(currentTarget, f.id) && selected.includes(f.id)"
            :class="{ active: supported(currentTarget, f.id) && selected.includes(f.id) }"
            :title="zh ? f.descZh : f.descEn"
            @click="toggleFlag(f.id)"
          >
            {{ zh ? f.zh : f.en }}
          </button>
        </div>
      </div>

      <div class="mirui-tool-section">
        <span class="mirui-tool-label">{{ zh ? '03 · 日志策略' : '03 · LOGGING' }}</span>
        <div class="mirui-pill-row">
          <button
            v-for="m in LOG_MODES"
            :key="m.id"
            type="button"
            class="mirui-pill"
            :disabled="!supported(currentTarget, m.id)"
            :aria-pressed="setup.log === m.id"
            :class="{ active: setup.log === m.id }"
            @click="logMode = m.id"
          >
            {{ zh ? m.zh : m.en }}
          </button>
        </div>
      </div>
    </div>

    <div class="mirui-tool-section">
      <span class="mirui-tool-label">{{ zh ? '04 · 启动预算' : '04 · STARTUP BUDGETS' }}</span>
      <div class="mirui-pill-row">
        <button
          v-for="item in ['auto', 'mcu_standard', 'desktop']"
          :key="item"
          type="button"
          class="mirui-pill"
          :class="{ active: preset === item }"
          :aria-pressed="preset === item"
          @click="preset = item"
        >
          {{ item === 'auto' ? (zh ? '跟随目标' : 'Follow target') : item }}
        </button>
        <label v-if="!currentTarget.factory" class="mirui-affine-option">
          <input v-model="affine" type="checkbox" />
          {{ zh ? '仅仿射绘制（不支持透视）' : 'Affine drawing only (no perspective)' }}
        </label>
      </div>
      <span class="mirui-tool-meta">{{ setup.preset === 'mcu_standard'
        ? (zh ? '32 条路径 · 32 KiB 文本布局上限' : '32 paths · 32 KiB text layout limit')
        : (zh ? '4,096 条路径 · 128 MiB 文本布局上限' : '4,096 paths · 128 MiB text layout limit') }}</span>
      <span v-if="setup.inputs.length" class="mirui-tool-meta">
        {{ zh ? '需由应用提供' : 'Supply in your app' }} · {{ setup.inputs.join(', ') }}
      </span>
    </div>

    <div class="mirui-tool-output">
      <div class="mirui-tool-out-bar">
        <span><code>Cargo.toml</code> · <code>App</code></span>
        <button type="button" class="mirui-copy-btn" @click="copyAll">
          {{ copied ? (zh ? '已复制' : 'Copied') : (zh ? '复制配置' : 'Copy snippet') }}
        </button>
      </div>
      <pre class="mirui-tool-pre"><code>{{ setup.toml }}

// App initialization
{{ setup.rust }}

# Build / scaffold
{{ setup.command }}</code></pre>
    </div>
  </section>
</template>
