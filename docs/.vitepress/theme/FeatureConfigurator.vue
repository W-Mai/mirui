<script setup>
import { computed, ref } from 'vue';
import { useData } from 'vitepress';

const { lang, theme } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const crateMinor = computed(() => {
  const v = String(theme.value?.version || '0.58');
  if (v === 'dev') return '0.58';
  const parts = v.split('.');
  return parts.length >= 2 ? `${parts[0]}.${parts[1]}` : '0.58';
});

const TARGETS = [
  {
    id: 'esp32c3',
    en: 'ESP32-C3 (no_std)',
    zh: 'ESP32-C3 (裸机)',
    defaultFeatures: false,
    baseFeatures: [],
    audioFeature: 'audio',
    logDefault: 'none',
    template: 'templates/esp32c3',
    buildCmd: 'cargo build --release --target riscv32imc-unknown-none-elf',
    footprintEn: 'no_std + alloc · ~25 KB .text baseline (no FPU)',
    footprintZh: 'no_std + alloc · 约 25 KB .text 基线（无浮点单元）',
    setup: [
      'let surface = FramebufSurface::new(128, 128, ColorFormat::RGB565Swapped, flush_spi);',
      'let mut app = App::new(surface);',
    ],
  },
  {
    id: 'nuttx',
    en: 'Apache NuttX',
    zh: 'Apache NuttX',
    defaultFeatures: false,
    baseFeatures: ['nuttx'],
    audioFeature: 'audio',
    logDefault: 'log-nuttx-syslog',
    template: null,
    buildCmd: 'cargo build --release --target riscv32imac-unknown-nuttx-elf',
    footprintEn: 'POSIX /dev/fb0 + nuttx-syslog · partial refresh',
    footprintZh: 'POSIX /dev/fb0 + nuttx-syslog · 支持局部脏区刷新',
    setup: [
      'let surface = NuttXFbSurface::open("/dev/fb0")?;',
      'let mut app = App::new(surface);',
    ],
  },
  {
    id: 'linux-fb',
    en: 'Linux fbdev',
    zh: 'Linux fbdev',
    defaultFeatures: false,
    baseFeatures: ['linux-fb'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: null,
    buildCmd: 'cargo build --release',
    footprintEn: 'mmap /dev/fb0 + evdev input · zero X11/Wayland deps',
    footprintZh: 'mmap /dev/fb0 + evdev 输入 · 零 X11/Wayland 依赖',
    setup: [
      'let surface = LinuxFbSurface::open("/dev/fb0")?;',
      'let mut app = App::new(surface);',
    ],
  },
  {
    id: 'linux-drm',
    en: 'Linux DRM/KMS',
    zh: 'Linux DRM/KMS',
    defaultFeatures: false,
    baseFeatures: ['linux-drm'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: null,
    buildCmd: 'cargo build --release',
    footprintEn: 'KMS page-flip + VSync presentation feedback',
    footprintZh: 'KMS 翻页提交 + 硬件 VSync 呈现反馈',
    setup: [
      'let surface = LinuxDrmSurface::open_first()?;',
      'let mut app = App::new(surface);',
    ],
  },
  {
    id: 'sdl',
    en: 'Desktop SDL2',
    zh: '桌面 SDL2',
    defaultFeatures: true,
    baseFeatures: ['sdl'],
    audioFeature: 'sdl-audio',
    logDefault: 'log-stderr',
    template: 'templates/desktop',
    buildCmd: 'cargo run --release',
    footprintEn: 'Bundled static SDL2 (no system SDL2 / LIBRARY_PATH needed)',
    footprintZh: '内置静态 SDL2（无需系统 SDL2 包或 LIBRARY_PATH）',
    setup: [
      'let surface = SdlSurface::new("Mirui", 800, 600)?;',
      'let mut app = App::new(surface);',
    ],
  },
  {
    id: 'wgpu',
    en: 'Desktop WGPU',
    zh: '桌面 WGPU',
    defaultFeatures: true,
    baseFeatures: ['wgpu'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: 'templates/desktop',
    buildCmd: 'cargo run --release',
    footprintEn: 'GPU shaders + 4x MSAA + winit event loop',
    footprintZh: 'GPU 着色器 + 4× MSAA + winit 事件循环',
    setup: [
      'let host = WgpuHost::new(WgpuConfig::default())?;',
      'host.run(|app| { app.with_default_widgets().with_default_systems(); });',
    ],
  },
  {
    id: 'wasm',
    en: 'WebAssembly',
    zh: 'WebAssembly',
    defaultFeatures: false,
    baseFeatures: ['web-canvas'],
    audioFeature: 'web-audio',
    logDefault: 'log-web-console',
    template: 'templates/wasm',
    buildCmd: 'trunk serve --release',
    footprintEn: 'HTML Canvas 2D + Web Audio + localStorage persistence',
    footprintZh: 'HTML Canvas 2D + Web Audio + localStorage 持久化',
    setup: [
      'let surface = WebCanvasSurface::new(canvas);',
      'let mut app = App::with_factory(surface, WebCanvasRendererFactory::new());',
    ],
  },
  {
    id: 'android',
    en: 'Android',
    zh: 'Android',
    defaultFeatures: false,
    baseFeatures: ['wgpu-android'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: 'templates/android',
    buildCmd: 'cargo ndk -t arm64-v8a build --release',
    footprintEn: 'NativeActivity + WGPU / software fallback + safe area',
    footprintZh: 'NativeActivity + WGPU/软件帧缓冲 + 安全区适配',
    setup: [
      'let mut app = MobileHost::new(android_app, MobileConfig::default());',
      'app.spawn_root().id(); // respects safe area automatically',
    ],
  },
  {
    id: 'ios',
    en: 'iOS 14+',
    zh: 'iOS 14+',
    defaultFeatures: false,
    baseFeatures: ['wgpu'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: 'templates/ios',
    buildCmd: 'IPHONEOS_DEPLOYMENT_TARGET=14.0 cargo build --target aarch64-apple-ios --release',
    footprintEn: 'UIApplicationScene + Metal WGPU / software fallback',
    footprintZh: 'UIApplicationScene + Metal WGPU/软件帧缓冲',
    setup: [
      'let mut app = MobileHost::new(ios_scene, MobileConfig::default());',
      'app.spawn_root().id(); // respects notch & home indicator',
    ],
  },
];

const OPTIONAL_FLAGS = [
  { id: 'quad-aa', en: 'quad-aa (3D AA)', zh: 'quad-aa（3D 抗锯齿）', descEn: 'Smooth edges on 3D quads', descZh: '3D 变换四边形边缘抗锯齿' },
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

const resolvedFeatures = computed(() => {
  const t = currentTarget.value;
  const set = new Set(t.baseFeatures);
  for (const flag of selected.value) {
    if (flag === 'audio') set.add(t.audioFeature);
    else set.add(flag);
  }
  if (logMode.value !== 'default') {
    if (t.id === 'esp32c3' && (logMode.value === 'log-bridge' || logMode.value === 'tracing-bridge')) {
      set.add('log-max-level-warn');
    } else {
      set.add(logMode.value);
    }
  }
  if (t.defaultFeatures) {
    set.delete('quad-aa');
    set.delete('log-stderr');
  }
  return [...set];
});

const cargoToml = computed(() => {
  const t = currentTarget.value;
  const feats = resolvedFeatures.value;
  const parts = [`version = "${crateMinor.value}"`];
  if (!t.defaultFeatures || !selected.value.includes('quad-aa')) {
    parts.push('default-features = false');
  }
  const finalFeats = [...feats];
  if (t.defaultFeatures && selected.value.includes('quad-aa') && parts.includes('default-features = false')) {
    finalFeats.unshift('quad-aa');
  }
  if (finalFeats.length) {
    parts.push(`features = [${finalFeats.map(f => `"${f}"`).join(', ')}]`);
  }
  return `[dependencies]\nmirui = { ${parts.join(', ')} }`;
});

const rustSnippet = computed(() => {
  const t = currentTarget.value;
  const lines = [
    ...t.setup,
    'app.with_default_widgets().with_default_systems();',
  ];
  if (selected.value.includes('persistence')) {
    lines.push('app.add_plugin(PersistencePlugin::new(storage).autosave(200));');
  }
  if (selected.value.includes('audio')) {
    const sink = t.id === 'wasm' ? 'WebAudioSink::new()' : t.id === 'sdl' ? 'SdlAudioSink::new()' : 'my_i2s_sink';
    lines.push(`app.add_plugin(AudioPlugin::new(${sink}, &AUDIO_BANK));`);
  }
  if (selected.value.includes('perf')) {
    lines.push('app.add_plugin(FpsSummaryPlugin::new(120));');
  }
  return lines.join('\n');
});

const cliCommand = computed(() => {
  const t = currentTarget.value;
  if (t.template) {
    return `cargo generate --git https://github.com/W-Mai/mirui-templates.git ${t.template} --name my-app\n# ${t.buildCmd}`;
  }
  return t.buildCmd;
});

async function copyAll() {
  const payload = `${cargoToml.value}\n\n${rustSnippet.value}\n`;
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
            :class="{ active: selected.includes(f.id) }"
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
            :class="{ active: logMode === m.id }"
            @click="logMode = m.id"
          >
            {{ zh ? m.zh : m.en }}
          </button>
        </div>
      </div>
    </div>

    <div class="mirui-tool-output">
      <div class="mirui-tool-out-bar">
        <span><code>Cargo.toml</code> · <code>App</code></span>
        <button type="button" class="mirui-copy-btn" @click="copyAll">
          {{ copied ? (zh ? '已复制' : 'Copied') : (zh ? '复制配置' : 'Copy snippet') }}
        </button>
      </div>
      <pre class="mirui-tool-pre"><code>{{ cargoToml }}

// App initialization
{{ rustSnippet }}

# Build / scaffold
{{ cliCommand }}</code></pre>
    </div>
  </section>
</template>
