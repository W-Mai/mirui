<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { mountPreviewFrame } from '../../examples/first-app/preview-frame.js';
import TELEMETRY_HUD from '../../examples/mirvm-playground/src/presets/telemetry_hud.rs?raw';
import TRACK_HUD from '../../examples/mirvm-playground/src/presets/track_hud.rs?raw';
import MOTION_LAB from '../../examples/mirvm-playground/src/presets/motion_lab.rs?raw';
import ECS_LAB from '../../examples/mirvm-playground/src/presets/ecs_lab.rs?raw';
import NEARBY from '../../examples/mirvm-playground/src/presets/nearby.rs?raw';
import ORBIT_CONSOLE from '../../examples/mirvm-playground/src/presets/orbit_console.rs?raw';
import TABBAR_WIDGETS from '../../examples/mirvm-playground/src/presets/tabbar_widgets.rs?raw';
import GLASS_THEME from '../../examples/mirvm-playground/src/presets/glass_theme.rs?raw';
import THREE_BODY from '../../examples/mirvm-playground/src/presets/three_body.rs?raw';
import { highlightMirvmCode } from './mirvm-editor';
import {
  computeLineDiff,
  createMirvmEditor,
  decodeShareHash,
  encodeShareHash,
  findSourceLineForWidget,
} from './mirvm-cm';

const { lang, isDark } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const sourceByName = Object.fromEntries(
  Object.entries({
    TELEMETRY_HUD,
    TRACK_HUD,
    MOTION_LAB,
    ECS_LAB,
    NEARBY,
    ORBIT_CONSOLE,
    TABBAR_WIDGETS,
    GLASS_THEME,
    THREE_BODY,
  }).map(([name, code]) => [name, code.trimEnd()]),
);

const COUNTER_PREVIEW_CODE = `#[model(export)]
pub struct Counter {
    #[observe]
    pub count: i32,
}

#[model]
impl Counter {
    pub fn new() -> Self {
        Self { count: 7 }
    }

    pub fn add(&mut self, delta: i32) {
        self.count = (self.count + delta).clamp(-99, 99);
    }

    pub fn zero(&mut self) {
        self.count = 0;
    }
}

#[compose(export)]
pub fn panel(state: model!(Counter)) -> Entity {
    ui! {
        Column (
            id: "counter_card",
            width: Dimension::FULL,
            grow: 1,
            padding: 18,
            gap: 14,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Text (font_size: 12, text_color: ColorToken::OnSurfaceVariant, "LIVE MIRVM COUNTER")
            Text (
                id: "counter_value",
                capacity: 12,
                font_size: @(id(counter_card).width) {
                    if counter_card.width < Fixed::from_int(260) { 30_u16 }
                    else if counter_card.width > Fixed::from_int(420) { 54_u16 }
                    else { 42_u16 }
                },
                text_color: \${ if state.count() < 0 { ColorToken::Error } else { ColorToken::Primary } },
                \${ format_args!("{:+}", state.count()) }
            )
            Row (width: Dimension::FULL, gap: 8) {
                Button (
                    id: "btn_minus",
                    grow: 1,
                    height: 34,
                    border_radius: 8,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface,
                    "-1"
                ) on Tap {
                    state.add(-1);
                }
                Button (
                    id: "btn_plus",
                    grow: 1.3,
                    height: 34,
                    border_radius: 8,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary,
                    "+5"
                ) on Tap {
                    state.add(5);
                }
                Button (
                    id: "btn_zero",
                    grow: 1,
                    height: 34,
                    border_radius: 8,
                    normal_color: ColorToken::Surface,
                    pressed_color: ColorToken::SurfaceVariant,
                    text_color: ColorToken::OnSurfaceVariant,
                    border: (ColorToken::Outline, 1),
                    "Zero"
                ) on Tap {
                    state.zero();
                }
            }
        }
    }
}

#[preview(name = "Counter · Dark", size = (340, 220), theme = "dark")]
#[preview(name = "Counter · Watch", size = (240, 240), theme = "dark")]
#[preview(name = "Counter · Light", size = (340, 220), theme = "light")]
pub fn counter_preview(state: model!(Counter)) -> Entity {
    ui! { panel(state) }
}`;

const PRESET_CATEGORIES = [
  { id: 'hot-swap', en: 'Hot-Swap & #[preview]', zh: '热替换与 #[preview]' },
  { id: 'motion-ecs', en: 'Motion & ECS', zh: '动效与 ECS' },
  { id: 'canvas-3d', en: 'Canvas & 3D', zh: 'Canvas 绘图与 3D' },
  { id: 'widgets-safety', en: 'Widgets & Sandbox', zh: '控件与安全沙箱' },
];

const PRESETS = [
  {
    id: 'telemetry',
    category: 'hot-swap',
    theme: 'telemetry',
    en: 'Telemetry HUD',
    zh: '遥测仪表盘',
    descEn: '3 stacked #[preview] variants + live hot-swap to Track HUD',
    descZh: '3 个叠加 #[preview] 变体 + 与赛道模式热替换保状态',
    tipEn: 'Switch between the 3 stacked #[preview] tabs or open the State drawer below the canvas. Tap +400 RPM then switch to Track HUD: RPM survives.',
    tipZh: '点上方 3 个 #[preview] 变体或展开画布下方 State 抽屉；先点几次 +400 RPM 再切到「赛道模式」，RPM 状态毫发无损。',
    challengeEn: 'Raise RPM ≥ 6000 (tap or edit State drawer), then switch to Track HUD.',
    challengeZh: '把 RPM 提到 6000 以上（点按钮或在下方 State 抽屉直改），再切到「赛道模式」。',
    code: sourceByName.TELEMETRY_HUD,
  },
  {
    id: 'track',
    category: 'hot-swap',
    theme: 'track',
    en: 'Track HUD (Hot-Swap)',
    zh: '赛道模式（热替换保状态）',
    descEn: 'Preserves Telemetry::rpm across module swap + Alt+Drag tuning',
    descZh: '热切换并保留当前 Telemetry::rpm · 支持 Alt+拖拽调数值',
    tipEn: 'Hot-swapped with live Telemetry::rpm preserved — hold Alt and drag any number, or click a ColorToken swatch to tune live.',
    tipZh: '已热切换并保留 Telemetry::rpm — 按住 Alt 拖动任意数字，或点击代码中的色块实时调色。',
    challengeEn: 'Alt+Drag any number (like border_radius or padding) with Live mode on.',
    challengeZh: '开启 ⚡ Live 后，按住 Alt 拖动任意数字（如 border_radius 或 padding）观察即时重绘。',
    code: sourceByName.TRACK_HUD,
  },
  {
    id: 'counter',
    category: 'hot-swap',
    theme: 'minimal',
    en: 'Counter (#[preview])',
    zh: '计数器（#[preview]）',
    descEn: 'Minimal multi-variant #[preview] starter sharing 1 blueprint',
    descZh: '最简多变体 #[preview] 模板 · 3 变体共用 1 份蓝图',
    tipEn: '3 stacked #[preview] variants sharing one blueprint. Try typing `Button` + Tab for snippet expansion, or add a 4th #[preview].',
    tipZh: '3 个叠加 #[preview] 共用同一份蓝图。试试在代码里输入 `Button` 按 Tab 展开代码片段，或新增第 4 个 #[preview]。',
    challengeEn: 'Change `state.add(5)` to `state.add(10)` or add a 4th `#[preview(...)]`.',
    challengeZh: '把 `state.add(5)` 改成 `state.add(10)`，或再叠加一个 `#[preview(...)]`。',
    code: COUNTER_PREVIEW_CODE,
  },
  {
    id: 'motion',
    category: 'motion-ecs',
    theme: 'motion',
    en: 'Motion Lab',
    zh: '动效实验室',
    descEn: 'Reversible spring presence + FRAMES sprite + 0.25× slow-mo',
    descZh: '可逆弹簧进退场 + FRAMES 精灵帧 + 0.25× 慢放',
    tipEn: 'Try 0.25× slow-motion or +16ms stepping in the floating stage dock while toggling the alert card.',
    tipZh: '在画布底部浮岛切换 0.25× 慢放或 +16ms 单帧步进，细看弹簧进退场与可逆中断。',
    challengeEn: 'Switch motion speed to 0.25× and toggle the alert mid-animation.',
    challengeZh: '切到 0.25× 慢放并点击切换按钮，观察弹性动画过程。',
    code: sourceByName.MOTION_LAB,
  },
  {
    id: 'ecs',
    category: 'motion-ecs',
    theme: 'ecs',
    en: 'ECS Lab',
    zh: 'ECS 实验室',
    descEn: 'Custom #[component], #[system], #[timer], #[animate] + X-Ray',
    descZh: '自定义 #[component] / #[system] / #[timer] / #[animate]',
    tipEn: 'Tap the beacon or Send pulse to fire the spring. Turn on X-Ray in the bottom dock and click any widget to jump to its code line.',
    tipZh: '点击信号灯或「发送脉冲」触发弹簧动效；开启底部 X-Ray 点击画布组件直跳对应源码行。',
    challengeEn: 'Turn on X-Ray and click a widget on the canvas to jump to its code line.',
    challengeZh: '开启 X-Ray 并点击画布上的组件，双向跳转到对应源码行。',
    code: sourceByName.ECS_LAB,
  },
  {
    id: 'nearby',
    category: 'motion-ecs',
    theme: 'nearby',
    en: 'Nearby Handheld',
    zh: 'Nearby 掌机',
    descEn: 'Nested owned models, Canvas sprites, TabBar & keyboard nav',
    descZh: '嵌套 owned Model、Canvas 像素精灵、TabBar 与键盘控制',
    tipEn: 'Click canvas then press ←/→ (A/D) to switch games, Space for radar, T for themes.',
    tipZh: '点击画布后按 ←/→（A/D）切卡带、Space 暂停雷达、T 切三套主题配色。',
    challengeEn: 'Pick Handheld frame in the dock and press T on the canvas to cycle themes.',
    challengeZh: '在底部浮岛切到「掌机」画框，点击画布后按 T 切换主题。',
    code: sourceByName.NEARBY,
  },
  {
    id: 'orbit',
    category: 'canvas-3d',
    theme: 'minimal',
    en: 'Orbit Console',
    zh: '轨道控制台',
    descEn: 'Retained Canvas 2D orbital mechanics with Q24.8 Fixed trig',
    descZh: '保留式 Canvas 2D 双轨天体 + Q24.8 定点三角函数',
    tipEn: 'Real-time orbital scene via Canvas 2D and Fixed trig. Try the Watch circular preview or 0.25× slow-mo.',
    tipZh: '保留式 Canvas 2D + Fixed 三角函数双轨天体 — 试试切换 Watch 圆屏变体或 0.25× 慢放。',
    challengeEn: 'Preview in Watch 240×240 circular frame.',
    challengeZh: '切换到「表盘」圆形画框观察构图。',
    code: sourceByName.ORBIT_CONSOLE,
  },
  {
    id: 'glass',
    category: 'canvas-3d',
    theme: 'minimal',
    en: 'Glass & 3D Theme',
    zh: '毛玻璃与 3D 主题',
    descEn: 'BackgroundBlur + WidgetTransform3D + runtime theme switching',
    descZh: '毛玻璃模糊 + 3D 透视变换 + 运行时明暗主题切换',
    tipEn: 'Drag the 3D and Blur sliders to mutate WidgetTransform3D and BackgroundBlur via ECS queries.',
    tipZh: '拖动 3D 与 Blur 滑块实时修改 WidgetTransform3D 和 BackgroundBlur。',
    challengeEn: 'Open the .mirx X-Ray drawer below the canvas to inspect MRVM disassembly.',
    challengeZh: '展开画布下方的「.mirx 透视」抽屉，查看生成的 MRVM 字节码反汇编。',
    code: sourceByName.GLASS_THEME,
  },
  {
    id: 'wave',
    category: 'canvas-3d',
    theme: 'minimal',
    en: 'Signal Scope',
    zh: '信号示波器',
    descEn: '30fps dual-harmonic Canvas wave field with frame stepping',
    descZh: '30fps 双谐波示波器 · 支持暂停与 +16ms 逐帧检视',
    tipEn: 'Animated dual-harmonic wave field at 30fps. Pause & step +16ms in the stage dock to inspect frames.',
    tipZh: '30fps 双谐波示波器，可在底部浮岛暂停并点击 +16ms 逐帧观察波形。',
    challengeEn: 'Pause motion and advance 3 frames with +16ms.',
    challengeZh: '暂停动画并用 +16ms 按钮单帧推进 3 次。',
    code: sourceByName.THREE_BODY,
  },
  {
    id: 'widgets',
    category: 'widgets-safety',
    theme: 'minimal',
    en: 'TabBar & Widgets',
    zh: 'TabBar 与控件',
    descEn: 'TabBar, vector Icons, Slider, ProgressBar, Switch & Checkbox',
    descZh: 'TabBar、内置矢量图标、Slider、ProgressBar、Switch 与 Checkbox',
    tipEn: 'Open the State drawer below the canvas and watch reactive Model fields flash live as you toggle widgets.',
    tipZh: '展开画布下方 State 抽屉，交互控件时同步观察 Model 字段实时高亮刷新。',
    challengeEn: 'Open the State drawer while interacting with the widgets.',
    challengeZh: '展开画布下方 State 抽屉并操作控件观察实时状态同步。',
    code: sourceByName.TABBAR_WIDGETS,
  },
  {
    id: 'unsafe',
    category: 'widgets-safety',
    theme: 'telemetry',
    en: 'Denylist (unsafe)',
    zh: '沙箱拦截（unsafe）',
    descEn: 'mircc blocks unsafe with inline diagnostics while canvas stays alive',
    descZh: 'mircc 标红拦截 unsafe · 运行中画布与 Model 状态不受影响',
    tipEn: 'mircc rejects unsafe blocks with inline red squiggles while keeping the live canvas and Model state untouched.',
    tipZh: 'mircc 在编辑器内直接标红拦截 unsafe，同时右侧运行中的画布与 Model 状态毫发无损。',
    challengeEn: 'Remove the `unsafe { ... }` wrapper to turn the module green again.',
    challengeZh: '删掉 `unsafe { ... }` 包裹，让模块重新编译变绿。',
    code: `#[model(export)]
pub struct Probe {
    #[observe]
    pub ok: bool,
}

#[model]
impl Probe {
    pub fn new() -> Self {
        Self { ok: true }
    }

    pub fn attempt_escape(&mut self) {
        // Rejected by mircc sandbox denylist!
        unsafe {
            self.ok = false;
        }
    }
}

#[preview(name = "Sandbox Probe", size = (320, 180), theme = "dark")]
pub fn panel(state: model!(Probe)) -> Entity {
    ui! {
        Column (padding: 16) {
            Button ("Attempt") on Tap {
                state.attempt_escape();
            }
        }
    }
}`,
  },
];

const DEVICE_FRAMES = [
  { id: 'free', en: 'Free', zh: '自由', w: null, h: null, round: false },
  { id: 'watch', en: 'Watch', zh: '表盘', w: 240, h: 240, round: true },
  { id: 'handheld', en: '320×240', zh: '掌机', w: 320, h: 240, round: false },
  { id: 'bar', en: '480×160', zh: '条屏', w: 480, h: 160, round: false },
];

let vmModuleRequest;
function loadMirvmModule() {
  if (!vmModuleRequest) {
    const entry = new URL(withBase('/play-vm/mirui-mirvm-playground.js'), window.location.origin).href;
    vmModuleRequest = import(/* @vite-ignore */ entry)
      .then(async mod => {
        await mod.default();
        return mod;
      })
      .catch(err => {
        vmModuleRequest = undefined;
        throw err;
      });
  }
  return vmModuleRequest;
}

const workspace = ref(null);
const panes = ref(null);
const previewFrame = ref(null);
const canvas = ref(null);
const cmHost = ref(null);
const matrixCanvases = ref([]);
const presetMenuBtn = ref(null);
const presetSearchInput = ref(null);

const expanded = ref(false);
const placeholderHeight = ref(0);
const split = ref(52);
const activePreset = ref('telemetry');
const activeTab = ref('code'); // 'code' | 'bind' | 'diff'
const source = ref(PRESETS[0].code);
const bundleTheme = ref('telemetry');
const localeZh = ref(false);
const status = ref('loading');
const faultMode = ref(false);
const reloadCount = ref(0);
const activeLine = ref(1);

// Preset command picker state
const presetPickerOpen = ref(false);
const presetQuery = ref('');

// Runtime drawer (lives beneath the live canvas so Code + Canvas + State work together!)
const drawerOpen = ref(false);
const drawerTab = ref('state'); // 'state' | 'inspect'

// Stage controls
const autoReload = ref(true);
const deviceFrame = ref('free');
const userResized = ref(false);
const shareToast = ref('');
const activePreviewIdx = ref(0);
const apiCatalog = ref(null);

// V2 stage features
const xrayEnabled = ref(false);
const xrayNodes = ref([]);
const xrayHovered = ref(null);
const matrixMode = ref(false);
const paused = ref(false);
const timeScale = ref(1.0);
const modelSlots = ref([]);
const prevFieldVals = ref(new Map());
const flashedFields = ref(new Set());
const colorPicker = ref(null);
const frameStats = ref({
  mirx_bytes: 0,
  mrvm_bytes: 0,
  last_frame_us: 0,
  entity_count: 0,
});
const challengeDone = ref(new Set());
const stepCount = ref(0);

const report = ref({
  ok: true,
  error: null,
  diagnostics: [],
  mirx_bytes: 0,
  mrvm_bytes: 0,
  fn_count: 0,
  blueprint_count: 0,
  systems: 0,
  timers: 0,
  installs: 0,
  capabilities: [],
  models: [],
  composes: [],
  previews: [],
  active_preview: null,
  active_target: '',
  mirx_assets: [],
  bind_rs: '',
  disasm: '',
  is_reload: false,
  elapsed_ms: 0,
});

let playground;
let cmEditor;
let rafId;
let generation = 0;
let detachFrame;
let dividerPointer;
let expandAnim;
let autoCompileTimer;
let pollTimer;
let toastTimer;

const currentPresetObj = computed(() => PRESETS.find(p => p.id === activePreset.value) || PRESETS[0]);
const diffHunks = computed(() => computeLineDiff(currentPresetObj.value.code, source.value));
const isDirty = computed(() => diffHunks.value.length > 0);
const hasMultiPreviews = computed(() => (report.value.previews?.length || 0) >= 2);
const activeModelCount = computed(() => modelSlots.value.reduce((acc, s) => acc + (s.fields?.length || 0), 0));

const groupedPresets = computed(() => {
  const q = presetQuery.value.trim().toLowerCase();
  return PRESET_CATEGORIES.map(cat => {
    const items = PRESETS.filter(p => {
      if (p.category !== cat.id) return false;
      if (!q) return true;
      return (
        p.en.toLowerCase().includes(q)
        || p.zh.toLowerCase().includes(q)
        || p.descEn.toLowerCase().includes(q)
        || p.descZh.toLowerCase().includes(q)
        || p.id.includes(q)
      );
    });
    return { ...cat, items };
  }).filter(g => g.items.length > 0);
});

const activeColorTokens = computed(() => apiCatalog.value?.color_tokens || [
  { name: 'Primary', dark: '#6f82ff', light: '#3452ff' },
  { name: 'Secondary', dark: '#2b2d33', light: '#1e2024' },
  { name: 'Surface', dark: '#141518', light: '#ffffff' },
  { name: 'SurfaceVariant', dark: '#202227', light: '#f2f3f6' },
  { name: 'OnSurface', dark: '#ececee', light: '#1e2024' },
  { name: 'OnSurfaceVariant', dark: '#9fa2ac', light: '#5f6571' },
  { name: 'Success', dark: '#40c068', light: '#22984a' },
  { name: 'Error', dark: '#f05860', light: '#d83844' },
  { name: 'Outline', dark: '#434650', light: '#d4d7dd' },
]);

const bindLines = computed(() => {
  const text = report.value.bind_rs
    || (zh.value
      ? '// 编译成功后将在此展示 mircc 生成的强类型宿主绑定 .bind.rs'
      : '// Typed host bindings generated by mircc appear here after compile');
  return text.split('\n');
});
const highlightedBind = computed(() => highlightMirvmCode(bindLines.value.join('\n')));

const isRoundViewport = computed(() => {
  if (deviceFrame.value === 'watch') return true;
  if (deviceFrame.value !== 'free' || userResized.value) return false;
  const activePrev = report.value.previews?.[activePreviewIdx.value];
  return Boolean(activePrev && activePrev.width === 240 && activePrev.height === 240);
});

const footerTip = computed(() => {
  if (faultMode.value) {
    return zh.value
      ? '正在展示 mirvm::mount("playground::missing_panel") 的非 panic 故障画框 — 点击「热重载」或切换任意示例恢复。'
      : 'Showing non-panicking mirvm::mount("playground::missing_panel") fault box — click Reload or pick any preset to recover.';
  }
  return zh.value ? currentPresetObj.value.tipZh : currentPresetObj.value.tipEn;
});

const challengeText = computed(() => (
  zh.value ? currentPresetObj.value.challengeZh : currentPresetObj.value.challengeEn
));
const isCurrentChallengeDone = computed(() => challengeDone.value.has(activePreset.value));

function applyStageViewportSize(w, h) {
  const el = workspace.value;
  if (!el) return;
  if (w && h) {
    el.style.setProperty('--preview-width', `${Math.round(w)}px`);
    el.style.setProperty('--preview-height', `${Math.round(h)}px`);
  } else {
    el.style.removeProperty('--preview-width');
    el.style.removeProperty('--preview-height');
  }
}

function onPreviewFramePointerDown(event) {
  if (event.target?.closest?.('.device-grip') || event.target?.closest?.('.frame-dimensions')) {
    userResized.value = true;
    deviceFrame.value = 'free';
  }
}

function openPresetPicker() {
  presetPickerOpen.value = !presetPickerOpen.value;
  if (presetPickerOpen.value) {
    presetQuery.value = '';
    nextTick(() => presetSearchInput.value?.focus());
  }
}

function toggleDrawer(tab) {
  if (drawerOpen.value && drawerTab.value === tab) {
    drawerOpen.value = false;
    return;
  }
  drawerTab.value = tab;
  drawerOpen.value = true;
  if (tab === 'state') {
    if (activePreset.value === 'widgets') challengeDone.value.add('widgets');
    pollRuntimeTelemetry();
  } else if (tab === 'inspect') {
    if (activePreset.value === 'glass') challengeDone.value.add('glass');
  }
}

function parseJsonSafe(str, fallback) {
  try {
    return JSON.parse(str);
  } catch {
    return fallback;
  }
}

function scheduleAutoCompile(delayMs = 260) {
  if (!autoReload.value || status.value !== 'ready') return;
  clearTimeout(autoCompileTimer);
  autoCompileTimer = setTimeout(() => {
    compileNow();
  }, delayMs);
}

function draw() {
  rafId = undefined;
  if (!playground || document.hidden) return;
  try {
    if (!playground.tick()) {
      rafId = requestAnimationFrame(draw);
    }
  } catch (err) {
    console.error('[mirvm-playground] tick error:', err);
    release();
    status.value = 'error';
  }
}

function release() {
  generation++;
  clearTimeout(autoCompileTimer);
  clearInterval(pollTimer);
  if (rafId !== undefined) {
    cancelAnimationFrame(rafId);
    rafId = undefined;
  }
  if (playground) {
    playground.free();
    playground = undefined;
  }
}

function onVisibilityChange() {
  if (!document.hidden && playground && rafId === undefined) {
    draw();
  }
}

function pollRuntimeTelemetry() {
  if (!playground || status.value !== 'ready') return;
  frameStats.value = parseJsonSafe(playground.frame_stats_json(), frameStats.value);
  if (xrayEnabled.value) {
    xrayNodes.value = parseJsonSafe(playground.layout_tree_json(), []);
  }
  const nextSlots = parseJsonSafe(playground.model_state_json(), []);
  const nextMap = new Map();
  const newlyFlashed = new Set();
  for (const slot of nextSlots) {
    for (const field of slot.fields || []) {
      const key = `${slot.slot}:${field.index}`;
      nextMap.set(key, field.value);
      if (prevFieldVals.value.has(key) && prevFieldVals.value.get(key) !== field.value) {
        newlyFlashed.add(key);
      }
      if (activePreset.value === 'telemetry' && field.name === 'rpm' && Number(field.value) >= 6000) {
        challengeDone.value.add('telemetry');
      }
    }
  }
  prevFieldVals.value = nextMap;
  modelSlots.value = nextSlots;
  if (newlyFlashed.size) {
    flashedFields.value = newlyFlashed;
    setTimeout(() => {
      flashedFields.value = new Set();
    }, 420);
  }
}

async function renderMatrixTiles() {
  if (!matrixMode.value || !playground || !report.value.previews?.length) return;
  await nextTick();
  const previews = report.value.previews;
  for (let i = 0; i < previews.length; i++) {
    const el = matrixCanvases.value[i];
    if (!el) continue;
    try {
      const packed = playground.render_variant_tile(i);
      const w = packed[0] | (packed[1] << 8);
      const h = packed[2] | (packed[3] << 8);
      const rgba = new Uint8ClampedArray(packed.buffer, packed.byteOffset + 4, w * h * 4);
      el.width = w;
      el.height = h;
      const ctx = el.getContext('2d');
      ctx.putImageData(new ImageData(rgba, w, h), 0, 0);
    } catch (err) {
      console.warn('[mirvm-playground] matrix tile render error:', i, err);
    }
  }
}

async function boot() {
  release();
  const current = generation;
  status.value = 'loading';
  try {
    const mod = await loadMirvmModule();
    if (generation !== current || !canvas.value) return;
    if (typeof mod.MirvmPlayground.api_catalog_json === 'function') {
      apiCatalog.value = parseJsonSafe(mod.MirvmPlayground.api_catalog_json(), null);
    }
    playground = new mod.MirvmPlayground(canvas.value, isDark.value);
    localeZh.value = zh.value;
    playground.set_locale(localeZh.value);
    const initial = parseJsonSafe(playground.initial_report_json(), report.value);
    report.value = initial;
    activePreviewIdx.value = initial.active_preview ?? 0;
    const firstPrev = initial.previews?.[activePreviewIdx.value];
    if (firstPrev?.width && firstPrev?.height) {
      applyStageViewportSize(firstPrev.width, firstPrev.height);
    }
    cmEditor?.setDiagnostics(initial.diagnostics || []);
    status.value = 'ready';

    pollTimer = setInterval(pollRuntimeTelemetry, 220);

    if (activePreset.value !== PRESETS[0].id || source.value !== PRESETS[0].code) {
      compileNow();
      if (report.value.previews?.length) {
        selectPreviewVariant(0);
      }
    } else {
      if (initial.previews?.length) {
        selectPreviewVariant(activePreviewIdx.value);
      } else {
        draw();
        pollRuntimeTelemetry();
      }
    }
  } catch (err) {
    if (generation !== current) return;
    console.warn('[mirvm-playground] wasm bundle unavailable:', err);
    status.value = 'unavailable';
  }
}

function compileNow() {
  colorPicker.value = null;
  if (!playground) return;
  const next = parseJsonSafe(
    playground.compile_and_reload(source.value, bundleTheme.value),
    { ...report.value, ok: false, error: 'Invalid compile report JSON' },
  );
  report.value = next;
  cmEditor?.setDiagnostics(next.ok ? [] : (next.diagnostics || []));
  if (next.ok) {
    faultMode.value = false;
    if (next.active_preview != null) {
      activePreviewIdx.value = next.active_preview;
    }
    if (next.is_reload) {
      reloadCount.value += 1;
    }
    if (activePreset.value === 'counter' && (source.value.includes('add(10)') || (next.previews?.length || 0) >= 4)) {
      challengeDone.value.add('counter');
    }
    if (activePreset.value === 'unsafe') {
      challengeDone.value.add('unsafe');
    }
    if (matrixMode.value) {
      if ((next.previews?.length || 0) < 2) {
        matrixMode.value = false;
      } else {
        renderMatrixTiles();
      }
    }
  }
  pollRuntimeTelemetry();
  if (rafId === undefined) draw();
}

function selectPreviewVariant(idx) {
  activePreviewIdx.value = idx;
  deviceFrame.value = 'free';
  userResized.value = false;
  if (playground && playground.select_preview(idx)) {
    const p = report.value.previews?.[idx];
    if (p?.width && p?.height) {
      applyStageViewportSize(p.width, p.height);
    }
    if (p?.locale) {
      localeZh.value = p.locale.toLowerCase().startsWith('zh');
    }
    pollRuntimeTelemetry();
    if (rafId === undefined) draw();
  }
}

function selectPreset(preset) {
  presetPickerOpen.value = false;
  colorPicker.value = null;
  activePreset.value = preset.id;
  bundleTheme.value = preset.theme;
  source.value = preset.code;
  cmEditor?.setValue(preset.code);
  activeLine.value = 1;
  activePreviewIdx.value = 0;
  deviceFrame.value = 'free';
  userResized.value = false;
  matrixMode.value = false;
  if (playground) {
    playground.set_dark(isDark.value);
    compileNow();
    if (report.value.previews?.length) {
      selectPreviewVariant(0);
    } else {
      applyStageViewportSize(null, null);
    }
  } else {
    faultMode.value = false;
  }
}

function resetPresetSource() {
  source.value = currentPresetObj.value.code;
  cmEditor?.setValue(source.value);
  activeTab.value = 'code';
  compileNow();
}

function setDeviceFrame(id) {
  deviceFrame.value = id;
  userResized.value = false;
  const f = DEVICE_FRAMES.find(d => d.id === id);
  applyStageViewportSize(f?.w ?? null, f?.h ?? null);
  if (id === 'watch' && activePreset.value === 'orbit') {
    challengeDone.value.add('orbit');
  }
  if (id === 'handheld' && activePreset.value === 'nearby') {
    challengeDone.value.add('nearby');
  }
  nextTick(() => {
    if (playground && rafId === undefined) draw();
  });
}

function toggleXray() {
  xrayEnabled.value = !xrayEnabled.value;
  xrayHovered.value = null;
  if (xrayEnabled.value) {
    pollRuntimeTelemetry();
  }
}

function onXrayMove(event) {
  if (!xrayEnabled.value || !canvas.value || !xrayNodes.value.length) return;
  const rect = canvas.value.getBoundingClientRect();
  const x = event.clientX - rect.left;
  const y = event.clientY - rect.top;
  let best = null;
  let bestArea = Infinity;
  for (const node of xrayNodes.value) {
    if (x >= node.x && x <= node.x + node.w && y >= node.y && y <= node.y + node.h) {
      const area = Math.max(1, node.w * node.h);
      if (area <= bestArea) {
        bestArea = area;
        best = node;
      }
    }
  }
  xrayHovered.value = best;
}

function onXrayClick() {
  const node = xrayHovered.value;
  if (!node) return;
  const line = findSourceLineForWidget(source.value, node);
  if (line) {
    activeTab.value = 'code';
    nextTick(() => cmEditor?.jumpToLine(line, 1));
    if (activePreset.value === 'ecs') {
      challengeDone.value.add('ecs');
    }
  }
}

function togglePaused() {
  paused.value = !paused.value;
  playground?.set_paused(paused.value);
}

function setSpeed(scale) {
  timeScale.value = scale;
  paused.value = false;
  playground?.set_paused(false);
  playground?.set_time_scale(scale);
  if (scale < 1 && activePreset.value === 'motion') {
    challengeDone.value.add('motion');
  }
}

function stepSingleFrame() {
  if (!playground) return;
  paused.value = true;
  playground.set_paused(true);
  playground.step_frame_ms(16);
  stepCount.value += 1;
  if (activePreset.value === 'wave' && stepCount.value >= 3) {
    challengeDone.value.add('wave');
  }
  pollRuntimeTelemetry();
}

function onEditModelField(slot, field, event) {
  if (!playground) return;
  const raw = event.target.value;
  if (playground.set_model_field(slot.slot, field.index, raw)) {
    pollRuntimeTelemetry();
    if (rafId === undefined) draw();
  }
}

function toggleMatrixMode() {
  matrixMode.value = !matrixMode.value;
  if (matrixMode.value) {
    renderMatrixTiles();
  }
}

function downloadMirxBundle() {
  if (!playground) return;
  const bytes = playground.download_mirx();
  if (!bytes?.length) return;
  const blob = new Blob([bytes], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `${activePreset.value}.mirx`;
  a.click();
  URL.revokeObjectURL(url);
}

async function copyShareLink() {
  const hash = encodeShareHash({ preset: activePreset.value, code: source.value });
  const url = `${window.location.origin}${window.location.pathname}#${hash}`;
  try {
    window.history.replaceState(null, '', `#${hash}`);
    await navigator.clipboard?.writeText(url);
    shareToast.value = zh.value ? '已复制' : 'Copied';
  } catch {
    shareToast.value = zh.value ? '已更新 Hash' : 'Updated';
  }
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => {
    shareToast.value = '';
  }, 2000);
}

function applyPickedColorToken(tokenName) {
  if (!colorPicker.value || !cmEditor) return;
  cmEditor.replaceRange(colorPicker.value.from, colorPicker.value.to, `ColorToken::${tokenName}`);
  colorPicker.value = null;
  scheduleAutoCompile(40);
}

function applyPickedHexColor(event) {
  if (!colorPicker.value || !cmEditor) return;
  const hex = event.target.value;
  const r = parseInt(hex.slice(1, 3), 16);
  const g = parseInt(hex.slice(3, 5), 16);
  const b = parseInt(hex.slice(5, 7), 16);
  const next = `Color::rgb(${r}, ${g}, ${b})`;
  cmEditor.replaceRange(colorPicker.value.from, colorPicker.value.to, next);
  colorPicker.value = {
    ...colorPicker.value,
    to: colorPicker.value.from + next.length,
    color: hex,
    isToken: false,
  };
  scheduleAutoCompile(80);
}

function onCanvasKeydown(e) {
  if (['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Space', ' '].includes(e.key) || e.code === 'Space') {
    e.preventDefault();
  }
}

function triggerMountFault() {
  if (!playground) return;
  faultMode.value = true;
  playground.show_fault_demo('playground::missing_panel');
  if (rafId === undefined) draw();
}

function toggleLocale() {
  localeZh.value = !localeZh.value;
  if (playground) {
    playground.set_locale(localeZh.value);
    if (rafId === undefined) draw();
  }
}

function jumpToDiagnostic(d) {
  activeTab.value = 'code';
  nextTick(() => cmEditor?.jumpToLine(d.line, d.col));
}

async function setExpanded(next, animate = true) {
  if (expanded.value === next) return;
  const el = workspace.value;
  const reduced = typeof window !== 'undefined'
    && window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches;
  const shouldAnimate = animate && !reduced && el && typeof el.animate === 'function';

  expandAnim?.cancel();
  expandAnim = undefined;

  const first = el ? el.getBoundingClientRect() : null;
  if (next && first) {
    placeholderHeight.value = Math.round(first.height);
  }

  expanded.value = next;
  if (typeof document !== 'undefined') {
    document.documentElement.classList.toggle('mv-lock-scroll', next);
  }
  await nextTick();
  if (playground && rafId === undefined) draw();

  if (shouldAnimate && first && el) {
    const last = el.getBoundingClientRect();
    const dx = first.left - last.left;
    const dy = first.top - last.top;
    const sx = first.width / Math.max(1, last.width);
    const sy = first.height / Math.max(1, last.height);
    el.style.transformOrigin = 'top left';
    el.style.willChange = 'transform, border-radius';
    expandAnim = el.animate(
      [
        { transform: `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`, borderRadius: next ? '16px' : '0px', opacity: 0.94 },
        { transform: 'translate(0px, 0px) scale(1, 1)', borderRadius: next ? '0px' : '16px', opacity: 1 },
      ],
      { duration: next ? 280 : 220, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
    );
    expandAnim.onfinish = expandAnim.oncancel = () => {
      el.style.transformOrigin = '';
      el.style.willChange = '';
      expandAnim = undefined;
      if (!expanded.value) placeholderHeight.value = 0;
    };
  } else if (!next) {
    placeholderHeight.value = 0;
  }
}

function toggleExpanded() {
  setExpanded(!expanded.value, true);
}

function setSplit(percent) {
  split.value = Math.max(30, Math.min(72, Math.round(percent)));
}

function grabDivider(event) {
  if (event.button !== 0 || dividerPointer !== undefined) return;
  dividerPointer = event.pointerId;
  event.currentTarget.setPointerCapture(dividerPointer);
  panes.value?.classList.add('dragging');
}

function moveDivider(event) {
  if (dividerPointer !== event.pointerId || !panes.value) return;
  const rect = panes.value.getBoundingClientRect();
  setSplit((100 * (event.clientX - rect.left)) / rect.width);
}

function endDivider(event) {
  if (dividerPointer !== event.pointerId) return;
  dividerPointer = undefined;
  panes.value?.classList.remove('dragging');
}

function onGlobalPointerDown(e) {
  if (presetPickerOpen.value) {
    const insideMenu = e.target?.closest?.('.mv-preset-popover') || e.target?.closest?.('.mv-preset-trigger');
    if (!insideMenu) presetPickerOpen.value = false;
  }
  if (colorPicker.value) {
    const insideColor = e.target?.closest?.('.mv-color-popover');
    if (!insideColor) colorPicker.value = null;
  }
}

function onGlobalKeydown(e) {
  if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
    e.preventDefault();
    compileNow();
    return;
  }
  if (e.key === 'Escape') {
    if (presetPickerOpen.value) {
      presetPickerOpen.value = false;
      return;
    }
    if (colorPicker.value) {
      colorPicker.value = null;
      return;
    }
    if (expanded.value) {
      e.preventDefault();
      setExpanded(false);
    }
  }
}

watch(isDark, dark => {
  cmEditor?.setDark(dark);
  if (playground) {
    playground.set_dark(dark);
    if (rafId === undefined) draw();
  }
});

watch(zh, isZh => {
  localeZh.value = isZh;
  detachFrame?.setLocale?.(isZh);
  if (playground) {
    playground.set_locale(isZh);
    if (rafId === undefined) draw();
  }
});

onMounted(() => {
  const shared = decodeShareHash(window.location.hash);
  if (shared) {
    const matched = PRESETS.find(p => p.id === shared.preset);
    if (matched) {
      activePreset.value = matched.id;
      bundleTheme.value = matched.theme;
    }
    source.value = shared.code;
  }

  if (cmHost.value) {
    cmEditor = createMirvmEditor({
      parent: cmHost.value,
      doc: source.value,
      dark: isDark.value,
      getCatalog: () => apiCatalog.value,
      onChange: val => {
        source.value = val;
        scheduleAutoCompile(260);
      },
      onCompile: () => compileNow(),
      onScrub: () => {
        if (activePreset.value === 'track') {
          challengeDone.value.add('track');
        }
        scheduleAutoCompile(75);
      },
      onCursorLine: line => {
        activeLine.value = line;
      },
      onColorPick: info => {
        colorPicker.value = {
          ...info,
          top: Math.min(window.innerHeight - 210, Math.max(12, info.rect.bottom + 6)),
          left: Math.min(window.innerWidth - 240, Math.max(12, info.rect.left)),
        };
      },
    });
  }

  if (previewFrame.value) {
    detachFrame = mountPreviewFrame(previewFrame.value, zh.value);
  }
  document.addEventListener('visibilitychange', onVisibilityChange);
  window.addEventListener('keydown', onGlobalKeydown);
  window.addEventListener('pointerdown', onGlobalPointerDown);
  boot();
});

onBeforeUnmount(() => {
  expandAnim?.cancel();
  setExpanded(false, false);
  clearTimeout(toastTimer);
  document.removeEventListener('visibilitychange', onVisibilityChange);
  window.removeEventListener('keydown', onGlobalKeydown);
  window.removeEventListener('pointerdown', onGlobalPointerDown);
  cmEditor?.destroy();
  detachFrame?.();
  release();
});
</script>

<template>
  <div class="mv-host" :style="{ minHeight: placeholderHeight ? placeholderHeight + 'px' : undefined }">
    <Transition name="mv-scrim">
      <div v-if="expanded" class="mv-scrim" aria-hidden="true"></div>
    </Transition>
    <section
      ref="workspace"
      class="lesson-workspace mv-studio"
      :class="{ 'mv-expanded': expanded }"
      :aria-label="zh ? 'mircc + mirvm 交互式沙箱' : 'Interactive mircc + mirvm Playground'"
    >
      <!-- Single clean top chrome bar -->
      <header class="mv-topbar">
        <div class="mv-topbar-left">
          <!-- Scalable Preset Command Picker (handles 10 -> 100+ demos cleanly) -->
          <div class="mv-preset-anchor">
            <button
              ref="presetMenuBtn"
              type="button"
              class="mv-preset-trigger"
              :class="{ open: presetPickerOpen }"
              :aria-expanded="presetPickerOpen"
              @click="openPresetPicker"
            >
              <span class="mv-preset-dot"></span>
              <span class="mv-preset-current">{{ zh ? currentPresetObj.zh : currentPresetObj.en }}</span>
              <span class="mv-preset-count">{{ PRESETS.length }}</span>
              <svg class="mv-caret" width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
                <path d="M3 4.5L6 7.5L9 4.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
            </button>

            <Transition name="mv-pop">
              <div v-if="presetPickerOpen" class="mv-preset-popover" role="menu">
                <div class="mv-preset-search-wrap">
                  <input
                    ref="presetSearchInput"
                    v-model="presetQuery"
                    type="text"
                    class="mv-preset-search"
                    :placeholder="zh ? '搜索示例（名称 / 特性）…' : 'Search presets…'"
                  />
                </div>
                <div class="mv-preset-groups">
                  <div v-for="group in groupedPresets" :key="group.id" class="mv-preset-group">
                    <div class="mv-preset-group-title">{{ zh ? group.zh : group.en }}</div>
                    <button
                      v-for="preset in group.items"
                      :key="preset.id"
                      type="button"
                      role="menuitem"
                      class="mv-preset-option"
                      :class="{ active: !faultMode && activePreset === preset.id }"
                      @click="selectPreset(preset)"
                    >
                      <div class="mv-preset-opt-row">
                        <span class="mv-preset-opt-name">{{ zh ? preset.zh : preset.en }}</span>
                        <span v-if="challengeDone.has(preset.id)" class="mv-preset-done">✓</span>
                      </div>
                      <span class="mv-preset-opt-desc">{{ zh ? preset.descZh : preset.descEn }}</span>
                    </button>
                  </div>
                </div>
              </div>
            </Transition>
          </div>

          <span class="mv-top-sep" aria-hidden="true"></span>

          <!-- Code-only tabs on the left -->
          <div class="mv-code-tabs" role="tablist">
            <button type="button" role="tab" class="mv-code-tab" :class="{ active: activeTab === 'code' }" @click="activeTab = 'code'">
              module.rs
            </button>
            <button type="button" role="tab" class="mv-code-tab" :class="{ active: activeTab === 'bind' }" @click="activeTab = 'bind'">
              .bind.rs
            </button>
            <button v-if="isDirty" type="button" role="tab" class="mv-code-tab dirty" :class="{ active: activeTab === 'diff' }" @click="activeTab = 'diff'">
              Diff <small>{{ diffHunks.length }}</small>
            </button>
          </div>
        </div>

        <div class="mv-topbar-right">
          <button
            type="button"
            class="mv-btn subtle"
            :class="{ active: autoReload }"
            :title="zh ? '输入后 260ms 自动热重载（报错保活旧画布）' : 'Auto-reload 260ms after edits (keeps canvas alive on error)'"
            @click="autoReload = !autoReload"
          >
            ⚡ Live
          </button>
          <button type="button" class="mv-btn subtle" :disabled="status !== 'ready'" @click="toggleLocale">
            {{ localeZh ? '中文' : 'EN' }}
          </button>
          <button type="button" class="mv-btn subtle" @click="copyShareLink">
            {{ shareToast || (zh ? '分享' : 'Share') }}
          </button>
          <button type="button" class="mv-btn subtle" :disabled="status !== 'ready'" @click="downloadMirxBundle">
            .mirx ↓
          </button>
          <button type="button" class="mv-btn primary" :disabled="status !== 'ready'" @click="compileNow">
            <span>{{ zh ? '热重载' : 'Reload' }}</span>
            <kbd>⌘↵</kbd>
          </button>
          <button
            type="button"
            class="mv-btn subtle"
            :class="{ active: expanded }"
            :aria-pressed="expanded"
            @click="toggleExpanded"
          >
            {{ expanded ? (zh ? '还原' : 'Exit') : (zh ? '全屏' : 'Expand') }}
          </button>
        </div>
      </header>

      <div ref="panes" class="mv-panes" :style="{ '--mv-split': split + '%' }">
        <!-- LEFT PANE: Pure Code Editor -->
        <div class="mv-left-pane">
          <div v-show="activeTab === 'code'" ref="cmHost" class="mv-cm-host"></div>

          <div v-show="activeTab === 'bind'" class="mv-editor-scroll">
            <div class="mv-editor-inner" :style="{ '--ln-w': Math.max(2, String(bindLines.length).length) + 'ch' }">
              <div class="mv-gutter" aria-hidden="true">
                <div v-for="(_, idx) in bindLines" :key="idx" class="mv-ln">{{ idx + 1 }}</div>
              </div>
              <pre class="mv-highlight mv-bind-pre"><code v-html="highlightedBind"></code></pre>
            </div>
          </div>

          <div v-show="activeTab === 'diff'" class="mv-diff-wrap">
            <div class="mv-diff-head">
              <span class="mv-stat-k">{{ zh ? '相对预设原码的变更' : 'Changes vs Preset Base' }}</span>
              <button type="button" class="mv-btn warn" @click="resetPresetSource">
                {{ zh ? '还原预设' : 'Reset' }}
              </button>
            </div>
            <div class="mv-diff-list">
              <div v-for="(h, idx) in diffHunks" :key="idx" class="mv-diff-row" :class="h.kind">
                <span class="mv-diff-ln">L{{ h.line }}</span>
                <span class="mv-diff-sign">{{ h.kind === 'add' ? '+' : '-' }}</span>
                <code>{{ h.text }}</code>
              </div>
            </div>
          </div>

          <!-- Diagnostics & MCU Budget Bar -->
          <div class="mv-status-bar" :class="{ err: !report.ok }">
            <template v-if="faultMode">
              <span class="mv-dot warn"></span>
              <span>{{ zh ? 'Mount Fault 演练中 · 运行时无 panic 安全隔离' : 'Mount Fault active · isolated & panic-free' }}</span>
            </template>
            <template v-else-if="!report.ok">
              <span class="mv-dot err"></span>
              <div class="mv-diag-list">
                <button
                  v-for="(d, idx) in (report.diagnostics?.length ? report.diagnostics : [{ line: 1, col: 1, code: 'ERR', message: report.error }])"
                  :key="idx"
                  type="button"
                  class="mv-diag-item"
                  @click="jumpToDiagnostic(d)"
                >
                  <strong>L{{ d.line }}:{{ d.col }}</strong>
                  <span v-if="d.code">[{{ d.code }}]</span>
                  <span>{{ d.message }}</span>
                </button>
              </div>
            </template>
            <template v-else>
              <span class="mv-dot ok"></span>
              <span class="mv-budget-line">
                {{ report.mirx_bytes >= 1024 ? (report.mirx_bytes / 1024).toFixed(1) + ' KB' : report.mirx_bytes + ' B' }} .mirx · {{ frameStats.last_frame_us }} µs/f · {{ frameStats.entity_count }} nodes · 0 B/f
              </span>
              <span class="mv-editor-hint">
                {{ zh ? 'Tab 补全 · Alt+拖调值' : 'Tab snippets · Alt+Drag' }}
              </span>
            </template>
          </div>
        </div>

        <!-- Split Divider -->
        <div
          role="separator"
          tabindex="0"
          aria-orientation="vertical"
          class="lesson-divider mv-divider"
          @pointerdown.prevent="grabDivider"
          @pointermove="moveDivider"
          @lostpointercapture="endDivider"
          @pointercancel="endDivider"
          @pointerup="endDivider"
          @keydown.left.prevent="setSplit(split - 2)"
          @keydown.right.prevent="setSplit(split + 2)"
          @keydown.home.prevent="setSplit(52)"
          @dblclick="setSplit(52)"
        ></div>

        <!-- RIGHT PANE: Full-width #[preview] Strip + Dot-Grid Stage + Floating Dock + Runtime Drawer -->
        <div class="mv-stage-pane" :data-status="status">
          <!-- Full-width #[preview] Tab Strip (never floats!) -->
          <div class="mv-preview-strip">
            <div class="mv-preview-tabs" role="tablist">
              <button
                v-for="(p, idx) in report.previews"
                :key="p.name + '-' + idx"
                type="button"
                role="tab"
                class="mv-preview-tab"
                :class="{ active: !matrixMode && activePreviewIdx === idx }"
                @click="matrixMode = false; selectPreviewVariant(idx)"
              >
                <span>{{ p.name }}</span>
                <span class="mv-preview-tab-dim">{{ p.width }}×{{ p.height }}</span>
              </button>
            </div>
            <button
              v-if="hasMultiPreviews"
              type="button"
              class="mv-matrix-toggle"
              :class="{ active: matrixMode }"
              @click="toggleMatrixMode"
            >
              ⊞ {{ zh ? '矩阵' : 'Matrix' }}
            </button>
          </div>

          <!-- Center Stage Area -->
          <div class="mv-stage-body">
            <!-- Multi-Variant Matrix Grid -->
            <div v-if="matrixMode && hasMultiPreviews" class="mv-matrix-grid">
              <div
                v-for="(p, idx) in report.previews"
                :key="p.name + '-tile-' + idx"
                class="mv-matrix-card"
                @click="matrixMode = false; selectPreviewVariant(idx)"
              >
                <div class="mv-matrix-head">
                  <strong>{{ p.name }}</strong>
                  <span>{{ p.width }}×{{ p.height }} · {{ p.theme || 'dark' }}</span>
                </div>
                <canvas
                  :ref="el => { if (el) matrixCanvases[idx] = el; }"
                  class="mv-matrix-canvas"
                  :class="{ round: p.width === 240 && p.height === 240 }"
                ></canvas>
              </div>
            </div>

            <!-- Interactive Resizable Canvas with Smooth Resolution Transition -->
            <div v-show="!matrixMode" class="mv-device-wrap">
              <div
                ref="previewFrame"
                class="preview-frame mv-canvas-shell"
                @pointerdown="onPreviewFramePointerDown"
              >
                <div class="mv-canvas-clip" :class="{ round: isRoundViewport }">
                  <canvas
                    ref="canvas"
                    tabindex="0"
                    :aria-label="zh ? 'mirvm 实时渲染画布' : 'mirvm live render canvas'"
                    @pointerdown="canvas?.focus()"
                    @keydown="onCanvasKeydown"
                  ></canvas>
                  <div
                    v-if="xrayEnabled && status === 'ready'"
                    class="mv-xray-layer"
                    @mousemove="onXrayMove"
                    @mouseleave="xrayHovered = null"
                    @click="onXrayClick"
                  >
                    <div
                      v-if="xrayHovered"
                      class="mv-xray-box"
                      :style="{
                        left: xrayHovered.x + 'px',
                        top: xrayHovered.y + 'px',
                        width: xrayHovered.w + 'px',
                        height: xrayHovered.h + 'px',
                      }"
                    >
                      <span class="mv-xray-tag">
                        {{ xrayHovered.id ? `#${xrayHovered.id}` : xrayHovered.kind }} · {{ Math.round(xrayHovered.w) }}×{{ Math.round(xrayHovered.h) }}
                      </span>
                    </div>
                  </div>
                </div>
              </div>
            </div>

            <!-- Floating Frosted Stage Dock (Viewport Presets + X-Ray + Motion) -->
            <div v-if="!matrixMode" class="mv-stage-dock">
              <div class="mv-seg-group" role="group">
                <button
                  v-for="df in DEVICE_FRAMES"
                  :key="df.id"
                  type="button"
                  class="mv-seg-btn"
                  :class="{ active: deviceFrame === df.id }"
                  @click="setDeviceFrame(df.id)"
                >
                  {{ zh ? df.zh : df.en }}
                </button>
              </div>
              <span class="mv-dock-sep" aria-hidden="true"></span>
              <button
                type="button"
                class="mv-dock-btn"
                :class="{ active: xrayEnabled }"
                :title="zh ? '盒模型透视：悬停看尺寸，点击跳源码' : 'Box-model X-Ray: hover bounds, click to jump to source'"
                @click="toggleXray"
              >
                X-Ray
              </button>
              <span class="mv-dock-sep" aria-hidden="true"></span>
              <div class="mv-seg-group" role="group">
                <button type="button" class="mv-seg-btn" :class="{ active: paused }" @click="togglePaused">
                  {{ paused ? '▶' : '⏸' }}
                </button>
                <button
                  type="button"
                  class="mv-seg-btn"
                  :class="{ active: !paused && timeScale === 0.25 }"
                  @click="setSpeed(timeScale === 0.25 ? 1.0 : 0.25)"
                >
                  {{ timeScale === 0.25 ? '0.25×' : '1×' }}
                </button>
                <button type="button" class="mv-seg-btn" @click="stepSingleFrame">
                  +16ms
                </button>
              </div>
            </div>

            <Transition name="lesson-status">
              <div v-if="status !== 'ready'" class="lesson-status" role="status">
                <template v-if="status === 'loading'">
                  <span>{{ zh ? '正在按需加载 mircc + mirvm WebAssembly 模块…' : 'Lazy-loading mircc + mirvm WebAssembly bundle…' }}</span>
                </template>
                <template v-else-if="status === 'unavailable'">
                  <strong>{{ zh ? '本地尚未构建 /play-vm/ Wasm 产物' : 'Local /play-vm/ Wasm bundle not built yet' }}</strong>
                  <span class="mv-unavail-sub">
                    {{ zh ? '运行 `bun run --cwd docs playground` 即可启用实时画布。' : 'Run `bun run --cwd docs playground` to enable the live canvas.' }}
                  </span>
                </template>
                <template v-else>
                  <span>{{ zh ? '沙箱运行时异常' : 'Playground runtime halted' }}</span>
                  <button type="button" class="site-cta" @click="boot">{{ zh ? '重新打开' : 'Reopen preview' }}</button>
                </template>
              </div>
            </Transition>
          </div>

          <!-- Runtime Inspector Drawer beneath Live Canvas (Code + Canvas + State simultaneously!) -->
          <div class="mv-drawer" :class="{ open: drawerOpen }">
            <div class="mv-drawer-bar">
              <div class="mv-drawer-tabs">
                <button
                  type="button"
                  class="mv-drawer-tab"
                  :class="{ active: drawerOpen && drawerTab === 'state' }"
                  @click="toggleDrawer('state')"
                >
                  <span>{{ zh ? 'State 状态' : 'State' }}</span>
                  <span v-if="activeModelCount" class="mv-drawer-badge">{{ activeModelCount }}</span>
                </button>
                <button
                  type="button"
                  class="mv-drawer-tab"
                  :class="{ active: drawerOpen && drawerTab === 'inspect' }"
                  @click="toggleDrawer('inspect')"
                >
                  {{ zh ? '.mirx 透视' : '.mirx X-Ray' }}
                </button>
              </div>
              <div class="mv-drawer-right">
                <button
                  type="button"
                  class="mv-drawer-fault"
                  :class="{ active: faultMode }"
                  :disabled="status !== 'ready'"
                  @click="triggerMountFault"
                >
                  {{ zh ? 'Fault 演练' : 'Mount Fault' }}
                </button>
                <button
                  type="button"
                  class="mv-drawer-chev"
                  :aria-label="drawerOpen ? 'Collapse inspector' : 'Expand inspector'"
                  @click="drawerOpen = !drawerOpen"
                >
                  {{ drawerOpen ? '▾' : '▴' }}
                </button>
              </div>
            </div>

            <div v-if="drawerOpen" class="mv-drawer-content">
              <!-- Live Editable Model State -->
              <div v-if="drawerTab === 'state'" class="mv-state-grid">
                <div v-if="!modelSlots.length" class="mv-empty">
                  {{ zh ? '当前模块无活跃的 #[model] 实例。' : 'No active #[model] slots in this module.' }}
                </div>
                <div v-for="slot in modelSlots" :key="slot.slot" class="mv-model-card">
                  <div class="mv-model-title">
                    <strong>{{ slot.name }}</strong>
                    <span class="mv-chip">slot #{{ slot.slot }}</span>
                  </div>
                  <div class="mv-field-list">
                    <div
                      v-for="field in slot.fields"
                      :key="field.index"
                      class="mv-field-row"
                      :class="{ flashed: flashedFields.has(`${slot.slot}:${field.index}`) }"
                    >
                      <code class="mv-field-name">{{ field.name }}</code>
                      <span class="mv-field-type">{{ field.kind }}</span>
                      <input
                        v-if="field.editable"
                        class="mv-field-input"
                        :value="field.value"
                        @change="e => onEditModelField(slot, field, e)"
                      />
                      <code v-else class="mv-field-val">{{ field.value }}</code>
                    </div>
                  </div>
                </div>
              </div>

              <!-- .mirx Assets, Capabilities & MRVM Disassembly -->
              <div v-else class="mv-xray-panel">
                <div class="mv-chip-row">
                  <code class="mv-chip">{{ report.mirx_bytes }} B .mirx</code>
                  <code class="mv-chip">{{ report.mrvm_bytes }} B MRVM</code>
                  <code class="mv-chip">{{ report.fn_count }} fns · {{ report.blueprint_count }} BPs</code>
                  <code v-for="cap in report.capabilities" :key="cap" class="mv-chip">{{ cap }}</code>
                </div>
                <div v-if="report.mirx_assets?.length" class="mv-asset-strip">
                  <span v-for="(a, idx) in report.mirx_assets" :key="idx" class="mv-asset-pill">
                    <b>{{ a.kind }}</b> {{ a.name }} <small>{{ a.bytes }}B</small>
                  </span>
                </div>
                <pre v-if="report.disasm" class="mv-disasm">{{ report.disasm }}</pre>
              </div>
            </div>
          </div>
        </div>
      </div>

      <footer class="lesson-footer mv-footer">
        <div class="lesson-exercise">
          <span class="lesson-try-dot" aria-hidden="true"></span>
          <p>{{ footerTip }}</p>
        </div>
        <div class="mv-challenge-pill" :class="{ done: isCurrentChallengeDone }">
          <span>{{ isCurrentChallengeDone ? '✓' : '★' }}</span>
          <span>{{ challengeText }}</span>
        </div>
      </footer>
    </section>

    <!-- Inline Color Swatch Picker Popover -->
    <div
      v-if="colorPicker"
      class="mv-color-popover"
      :style="{ top: colorPicker.top + 'px', left: colorPicker.left + 'px' }"
    >
      <div class="mv-color-pop-head">
        <span>ColorToken</span>
        <input type="color" :value="colorPicker.color" @input="applyPickedHexColor" />
        <button type="button" class="mv-pop-close" @click="colorPicker = null">×</button>
      </div>
      <div class="mv-color-grid">
        <button
          v-for="tok in activeColorTokens"
          :key="tok.name"
          type="button"
          class="mv-color-opt"
          @click="applyPickedColorToken(tok.name)"
        >
          <span class="mv-color-dot" :style="{ background: isDark ? tok.dark : tok.light }"></span>
          <span>{{ tok.name }}</span>
        </button>
      </div>
    </div>
  </div>
</template>

<style>
html.mv-lock-scroll {
  overflow: hidden !important;
}
</style>

<style scoped>
.mv-host { position: relative; margin: 22px 0 30px; }
.mv-scrim { position: fixed; inset: 0; z-index: 199; background: rgba(10, 12, 18, 0.52); backdrop-filter: blur(6px); }
.mv-studio { --preview-height: clamp(260px, 42vh, 380px); display: flex; flex-direction: column; margin: 0; overflow: visible; }
.mv-studio.mv-expanded { position: fixed; inset: 0; z-index: 200; width: 100vw; height: 100dvh; margin: 0; border: 0; border-radius: 0; --preview-height: clamp(320px, 60vh, 660px); }

/* Single Top Bar */
.mv-topbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 0 12px;
  height: 44px;
  border-bottom: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  border-radius: 16px 16px 0 0;
  flex: 0 0 auto;
}
.mv-studio.mv-expanded .mv-topbar { border-radius: 0; }
.mv-topbar-left { display: flex; align-items: center; gap: 8px; min-width: 0; }
.mv-topbar-right { display: flex; align-items: center; gap: 5px; flex: 0 0 auto; }
.mv-top-sep { width: 1px; height: 18px; background: var(--site-rule-strong); flex: 0 0 auto; }

/* Scalable Preset Command Picker */
.mv-preset-anchor { position: relative; flex: 0 0 auto; }
.mv-preset-trigger {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  height: 29px;
  padding: 0 10px;
  border-radius: 8px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 600 12px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: background-color 140ms ease, border-color 140ms ease;
}
.mv-preset-trigger:hover, .mv-preset-trigger.open {
  border-color: color-mix(in srgb, var(--vp-c-brand-1) 55%, var(--site-rule-strong));
  background: var(--site-hover);
}
.mv-preset-dot { width: 7px; height: 7px; border-radius: 50%; background: var(--vp-c-brand-1); }
.mv-preset-current { max-width: 170px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv-preset-count { padding: 1px 5px; border-radius: 999px; background: color-mix(in srgb, var(--site-rule-strong) 55%, transparent); font: 600 10px/1.3 var(--font-mono); color: var(--site-muted); }
.mv-caret { color: var(--site-muted); transition: transform 160ms ease; }
.mv-preset-trigger.open .mv-caret { transform: rotate(180deg); }

.mv-preset-popover {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  z-index: 60;
  width: 310px;
  max-height: 410px;
  display: flex;
  flex-direction: column;
  border-radius: 12px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  box-shadow: 0 18px 44px rgba(0, 0, 0, 0.28);
  overflow: hidden;
}
.mv-pop-enter-active, .mv-pop-leave-active { transition: opacity 140ms ease, transform 140ms ease; }
.mv-pop-enter-from, .mv-pop-leave-to { opacity: 0; transform: translateY(-4px); }
.mv-preset-search-wrap { padding: 8px; border-bottom: 1px solid var(--site-rule); }
.mv-preset-search {
  width: 100%;
  height: 30px;
  padding: 0 10px;
  border-radius: 7px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 500 12px/1 var(--font-ui, sans-serif);
  outline: none;
}
.mv-preset-search:focus { border-color: var(--vp-c-brand-1); }
.mv-preset-groups { overflow-y: auto; padding: 6px; display: flex; flex-direction: column; gap: 8px; }
.mv-preset-group-title { padding: 2px 8px 3px; font: 600 10.5px/1.3 var(--font-mono); letter-spacing: 0.02em; color: var(--site-faint); }
.mv-preset-option {
  display: flex;
  flex-direction: column;
  gap: 2px;
  width: 100%;
  padding: 7px 9px;
  border: 0;
  border-radius: 8px;
  background: transparent;
  text-align: left;
  cursor: pointer;
  transition: background-color 110ms ease;
}
.mv-preset-option:hover { background: var(--site-hover); }
.mv-preset-option.active { background: var(--site-blue-wash); }
.mv-preset-opt-row { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
.mv-preset-opt-name { font: 600 12px/1.3 var(--font-ui, sans-serif); color: var(--site-ink); }
.mv-preset-option.active .mv-preset-opt-name { color: var(--site-blue-ink); }
.mv-preset-done { font-size: 11px; color: #2f9e44; font-weight: 700; }
.mv-preset-opt-desc { font: 450 11px/1.35 var(--font-ui, sans-serif); color: var(--site-muted); }

/* Left Code Tabs */
.mv-code-tabs { display: flex; align-items: center; gap: 2px; }
.mv-code-tab {
  height: 27px;
  padding: 0 9px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--site-muted);
  font: 550 12px/1 var(--font-mono);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mv-code-tab:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-code-tab.active { background: var(--site-panel-2); color: var(--site-ink); box-shadow: inset 0 0 0 1px var(--site-rule-strong); }
.mv-code-tab.dirty small { margin-left: 3px; color: var(--vp-c-brand-1); }

/* Action Buttons */
.mv-btn { display: inline-flex; align-items: center; gap: 4px; height: 28px; padding: 0 9px; border: 1px solid var(--site-rule-strong); border-radius: 8px; background: var(--site-panel); color: var(--site-ink); font: 550 11.5px/1 var(--font-ui, sans-serif); cursor: pointer; transition: background-color 130ms ease, border-color 130ms ease; }
.mv-btn:disabled { opacity: 0.45; cursor: not-allowed; }
.mv-btn.subtle:hover:not(:disabled) { background: var(--site-hover); }
.mv-btn.subtle.active { border-color: color-mix(in srgb, var(--vp-c-brand-1) 50%, var(--site-rule-strong)); background: var(--site-blue-wash); color: var(--site-blue-ink); }
.mv-btn.warn { color: #d9534f; border-color: rgba(217, 83, 79, 0.36); }
.mv-btn.primary { background: var(--vp-c-brand-1); border-color: var(--vp-c-brand-1); color: #fff; }
.mv-btn kbd { padding: 1px 4px; border-radius: 4px; background: rgba(255, 255, 255, 0.18); font: 600 10px/1.3 var(--font-mono); }

/* Main Split Panes */
.mv-panes {
  position: relative;
  display: grid;
  grid-template-columns: minmax(300px, var(--mv-split, 52%)) minmax(320px, 1fr);
  height: clamp(500px, 64vh, 640px);
  min-height: 440px;
}
.mv-studio.mv-expanded .mv-panes { flex: 1 1 0; height: auto; min-height: 0; }
.mv-panes.dragging { user-select: none; }

/* Left Pane */
.mv-left-pane { display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--code-bg); overflow: hidden; }
.mv-cm-host { flex: 1 1 0; min-height: 0; overflow: hidden; }
.mv-editor-scroll { flex: 1 1 0; min-height: 0; overflow: auto; background: var(--code-bg); }
.mv-editor-inner { display: flex; align-items: stretch; min-height: 100%; min-width: max-content; }
.mv-gutter { position: sticky; left: 0; z-index: 2; padding: 12px 0 28px; background: var(--code-bg); border-right: 1px solid color-mix(in srgb, var(--site-rule) 75%, transparent); user-select: none; }
.mv-ln { box-sizing: content-box; width: var(--ln-w, 3ch); padding: 0 11px 0 14px; color: var(--site-faint); font: 450 12px/1.62 var(--font-mono); text-align: right; }
.mv-highlight { margin: 0; padding: 12px 24px 28px 14px; font: 450 12px/1.62 var(--font-mono); white-space: pre; color: var(--code-ink); }
.mv-bind-pre { flex: 1 0 auto; user-select: text; }

.mv-diff-wrap { flex: 1 1 0; min-height: 0; overflow: auto; padding: 14px; display: flex; flex-direction: column; gap: 10px; background: var(--site-panel); }
.mv-diff-head { display: flex; align-items: center; justify-content: space-between; }
.mv-diff-list { display: flex; flex-direction: column; gap: 2px; font: 450 11.5px/1.5 var(--font-mono); }
.mv-diff-row { display: flex; gap: 8px; padding: 2px 6px; border-radius: 4px; white-space: pre-wrap; word-break: break-all; }
.mv-diff-row.add { background: rgba(47, 158, 68, 0.14); color: #2f9e44; }
.mv-diff-row.del { background: rgba(224, 49, 49, 0.12); color: #e03131; }
.mv-diff-ln { opacity: 0.65; min-width: 34px; }

.mv-status-bar { display: flex; align-items: center; gap: 8px; padding: 6px 12px; border-top: 1px solid var(--site-rule-strong); background: var(--site-panel-2); font: 500 11px/1.4 var(--font-mono); color: var(--site-muted); flex: 0 0 auto; }
.mv-status-bar.err { align-items: flex-start; background: rgba(217, 83, 79, 0.1); color: #e05252; }
.mv-diag-list { display: flex; flex-direction: column; gap: 3px; width: 100%; }
.mv-diag-item { display: flex; flex-wrap: wrap; gap: 5px; border: 0; padding: 2px 4px; border-radius: 4px; background: transparent; color: inherit; font: inherit; text-align: left; cursor: pointer; }
.mv-diag-item:hover { background: rgba(224, 49, 49, 0.14); }
.mv-budget-line { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.mv-editor-hint { margin-left: auto; color: var(--site-faint); white-space: nowrap; }
.mv-dot { flex: 0 0 auto; width: 7px; height: 7px; border-radius: 50%; }
.mv-dot.ok { background: #2f9e44; }
.mv-dot.warn { background: #e67700; }
.mv-dot.err { background: #e03131; }

/* RIGHT PANE: Clean Flex Stack (NO .lesson-preview grid centering!) */
.mv-stage-pane {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  background: radial-gradient(circle, var(--dot) 1px, transparent 1px) 0 0 / 10px 10px var(--site-panel-2);
}

/* Edge-to-edge #[preview] tab strip */
.mv-preview-strip {
  width: 100%;
  display: flex;
  align-items: stretch;
  gap: 6px;
  padding: 0 12px;
  height: 36px;
  border-bottom: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  flex: 0 0 auto;
}
.mv-preview-tabs { display: flex; align-items: stretch; gap: 4px; flex: 1 1 0; min-width: 0; overflow-x: auto; scrollbar-width: none; }
.mv-preview-tabs::-webkit-scrollbar { display: none; }
.mv-preview-tab {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: 0 0 auto;
  padding: 0 8px;
  border: 0;
  background: transparent;
  color: var(--site-muted);
  font: 550 11.5px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  white-space: nowrap;
  transition: color 130ms ease;
}
.mv-preview-tab:hover { color: var(--site-ink); }
.mv-preview-tab.active { color: var(--vp-c-brand-1); font-weight: 600; }
.mv-preview-tab.active::after { content: ''; position: absolute; left: 4px; right: 4px; bottom: 0; height: 2px; border-radius: 2px 2px 0 0; background: var(--vp-c-brand-1); }
.mv-preview-tab-dim { display: none; font: 500 10px/1 var(--font-mono); opacity: 0.65; }
.mv-preview-tab.active .mv-preview-tab-dim { display: inline; }
.mv-matrix-toggle {
  flex: 0 0 auto;
  align-self: center;
  height: 24px;
  padding: 0 9px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-muted);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: all 130ms ease;
}
.mv-matrix-toggle:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-matrix-toggle.active { border-color: var(--vp-c-brand-1); background: var(--site-blue-wash); color: var(--site-blue-ink); }

/* Stage Body + Floating Dock */
.mv-stage-body { position: relative; flex: 1 1 0; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
.mv-device-wrap {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px 20px 62px;
  overflow: auto;
}

/* Smooth spring transition when switching preview size/preset; instant during drag-resize */
.mv-canvas-shell {
  position: relative;
  overflow: visible !important;
  transition: width 300ms cubic-bezier(0.22, 1, 0.36, 1), height 300ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-studio.resizing .mv-canvas-shell {
  transition: none !important;
}
.mv-canvas-clip {
  position: relative;
  width: 100%;
  height: 100%;
  overflow: visible;
  border-radius: 12px;
  transition: border-radius 300ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-canvas-clip.round {
  border-radius: 50%;
  overflow: hidden;
  box-shadow: 0 0 0 1px var(--site-rule-strong), 0 9px 24px -12px #0004;
}
.mv-canvas-clip.round canvas { border-radius: 50%; box-shadow: none; }
.mv-canvas-clip canvas { display: block; width: 100%; height: 100%; }

/* Floating Frosted Stage Dock */
.mv-stage-dock {
  position: absolute;
  left: 50%;
  bottom: 12px;
  transform: translateX(-50%);
  z-index: 8;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  border-radius: 11px;
  border: 1px solid var(--site-rule-strong);
  background: color-mix(in srgb, var(--site-panel) 88%, transparent);
  backdrop-filter: blur(10px);
  box-shadow: 0 6px 20px rgba(0, 0, 0, 0.14);
  max-width: calc(100% - 20px);
  overflow-x: auto;
  scrollbar-width: none;
}
.mv-stage-dock::-webkit-scrollbar { display: none; }
.mv-seg-group { display: inline-flex; align-items: center; padding: 2px; border-radius: 7px; background: color-mix(in srgb, var(--site-rule-strong) 40%, transparent); gap: 1px; flex: 0 0 auto; }
.mv-seg-btn { height: 22px; padding: 0 8px; border: 0; border-radius: 5px; background: transparent; color: var(--site-muted); font: 550 11px/1 var(--font-mono); cursor: pointer; white-space: nowrap; transition: background-color 120ms ease, color 120ms ease; }
.mv-seg-btn:hover { color: var(--site-ink); }
.mv-seg-btn.active { background: var(--site-panel); color: var(--site-ink); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.12); }
.mv-dock-sep { width: 1px; height: 14px; background: var(--site-rule-strong); flex: 0 0 auto; }
.mv-dock-btn { height: 24px; padding: 0 8px; border-radius: 6px; border: 1px solid transparent; background: transparent; color: var(--site-muted); font: 550 11px/1 var(--font-mono); cursor: pointer; white-space: nowrap; transition: all 120ms ease; }
.mv-dock-btn:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-dock-btn.active { border-color: #0284c7; background: rgba(2, 132, 199, 0.12); color: #0284c7; }

/* X-Ray Overlay */
.mv-xray-layer { position: absolute; inset: 0; z-index: 6; cursor: crosshair; }
.mv-xray-box { position: absolute; border: 1.5px solid #38bdf8; background: rgba(56, 189, 248, 0.14); pointer-events: none; box-sizing: border-box; }
.mv-xray-tag { position: absolute; left: 0; top: -18px; padding: 1px 5px; border-radius: 4px; background: #0284c7; color: #fff; font: 600 10px/1.3 var(--font-mono); white-space: nowrap; }

/* Matrix Grid */
.mv-matrix-grid { flex: 1 1 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 12px; padding: 14px; overflow: auto; align-content: start; }
.mv-matrix-card { border: 1px solid var(--site-rule-strong); border-radius: 12px; background: var(--site-panel); padding: 10px; display: flex; flex-direction: column; align-items: center; gap: 8px; cursor: pointer; transition: border-color 140ms ease, transform 140ms ease; }
.mv-matrix-card:hover { border-color: var(--vp-c-brand-1); transform: translateY(-1px); }
.mv-matrix-head { width: 100%; display: flex; align-items: center; justify-content: space-between; gap: 6px; font: 600 11px/1.3 var(--font-mono); color: var(--site-ink); }
.mv-matrix-head strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv-matrix-head span { flex: 0 0 auto; color: var(--site-faint); font-weight: 500; font-size: 10px; }
.mv-matrix-canvas { margin: auto 0; max-width: 100%; height: auto; border-radius: 8px; border: 1px solid var(--site-rule-strong); }
.mv-matrix-canvas.round { border-radius: 50%; }

/* Runtime Inspector Drawer beneath Live Canvas */
.mv-drawer { border-top: 1px solid var(--site-rule-strong); background: var(--site-panel); flex: 0 0 auto; display: flex; flex-direction: column; }
.mv-drawer-bar { display: flex; align-items: center; justify-content: space-between; height: 32px; padding: 0 10px; background: var(--site-panel-2); }
.mv-drawer-tabs { display: flex; align-items: center; gap: 4px; }
.mv-drawer-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 9px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--site-muted);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mv-drawer-tab:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-drawer-tab.active { background: var(--site-panel); color: var(--vp-c-brand-1); box-shadow: inset 0 0 0 1px var(--site-rule-strong); }
.mv-drawer-badge { padding: 0 5px; border-radius: 999px; background: var(--site-blue-wash); color: var(--site-blue-ink); font: 600 9.5px/1.4 var(--font-mono); }
.mv-drawer-right { display: flex; align-items: center; gap: 6px; }
.mv-drawer-fault { height: 22px; padding: 0 7px; border-radius: 5px; border: 1px solid rgba(217, 83, 79, 0.3); background: transparent; color: #d9534f; font: 550 10.5px/1 var(--font-ui, sans-serif); cursor: pointer; }
.mv-drawer-fault:hover, .mv-drawer-fault.active { background: rgba(217, 83, 79, 0.12); }
.mv-drawer-chev { width: 22px; height: 22px; border: 0; border-radius: 5px; background: transparent; color: var(--site-muted); cursor: pointer; font-size: 12px; }
.mv-drawer-chev:hover { background: var(--site-hover); color: var(--site-ink); }

.mv-drawer-content { min-height: 74px; max-height: 188px; overflow: auto; padding: 10px 12px; border-top: 1px solid var(--site-rule); }
.mv-state-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 8px; }
.mv-model-card { border: 1px solid var(--site-rule-strong); border-radius: 9px; background: var(--site-panel-2); padding: 8px 10px; display: flex; flex-direction: column; gap: 6px; }
.mv-model-title { display: flex; align-items: center; justify-content: space-between; font: 600 12px/1.2 var(--font-mono); color: var(--site-ink); }
.mv-field-list { display: flex; flex-direction: column; gap: 4px; }
.mv-field-row { display: flex; align-items: center; gap: 6px; padding: 3px 5px; border-radius: 5px; transition: background-color 320ms ease; }
.mv-field-row.flashed { background: rgba(64, 192, 104, 0.24); }
.mv-field-name { font: 600 11.5px/1.3 var(--font-mono); color: var(--site-ink); }
.mv-field-type { font: 500 10px/1.3 var(--font-mono); color: var(--site-faint); }
.mv-field-input { margin-left: auto; width: 82px; padding: 2px 6px; border: 1px solid var(--site-rule-strong); border-radius: 5px; background: var(--site-panel); color: var(--site-ink); font: 600 11.5px/1.3 var(--font-mono); text-align: right; }
.mv-field-val { margin-left: auto; font: 500 11.5px/1.3 var(--font-mono); color: var(--site-muted); }

.mv-xray-panel { display: flex; flex-direction: column; gap: 8px; }
.mv-chip-row { display: flex; flex-wrap: wrap; gap: 5px; }
.mv-chip { padding: 2px 7px; border-radius: 6px; border: 1px solid var(--site-rule-strong); background: var(--site-panel-2); font: 600 10.5px/1.4 var(--font-mono); color: var(--site-blue-ink); }
.mv-asset-strip { display: flex; flex-wrap: wrap; gap: 5px; }
.mv-asset-pill { padding: 2px 7px; border-radius: 6px; background: var(--site-panel-2); border: 1px solid var(--site-rule); font: 500 10.5px/1.3 var(--font-mono); color: var(--site-muted); }
.mv-asset-pill b { color: var(--site-ink); margin-right: 3px; }
.mv-disasm { margin: 0; padding: 8px 10px; max-height: 112px; overflow: auto; border-radius: 7px; border: 1px solid var(--site-rule-strong); background: var(--code-bg); font: 450 10.5px/1.45 var(--font-mono); color: var(--code-ink); white-space: pre; }
.mv-stat-k { font: 600 10px/1.4 var(--font-mono); text-transform: uppercase; letter-spacing: 0.04em; color: var(--site-muted); }
.mv-empty { font: 500 11.5px/1.4 var(--font-mono); color: var(--site-muted); }

/* Footer */
.mv-footer { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 10px; border-top: 1px solid var(--site-rule-strong); border-radius: 0 0 16px 16px; }
.mv-studio.mv-expanded .mv-footer { border-radius: 0; }
.mv-challenge-pill { display: inline-flex; align-items: center; gap: 6px; padding: 4px 10px; border-radius: 999px; border: 1px solid var(--site-rule-strong); background: var(--site-panel-2); color: var(--site-muted); font: 550 11px/1.35 var(--font-ui, sans-serif); }
.mv-challenge-pill.done { border-color: rgba(47, 158, 68, 0.45); background: rgba(47, 158, 68, 0.14); color: #2f9e44; }

/* Color Picker Popover */
.mv-color-popover { position: fixed; z-index: 300; width: 224px; padding: 8px; border-radius: 10px; border: 1px solid var(--site-rule-strong); background: var(--site-panel); box-shadow: 0 14px 32px rgba(0, 0, 0, 0.34); }
.mv-color-pop-head { display: flex; align-items: center; gap: 8px; margin-bottom: 6px; font: 600 11px/1.2 var(--font-mono); color: var(--site-muted); }
.mv-color-pop-head input[type="color"] { margin-left: auto; width: 24px; height: 20px; border: 0; padding: 0; background: transparent; cursor: pointer; }
.mv-pop-close { border: 0; background: transparent; color: var(--site-muted); font-size: 16px; cursor: pointer; line-height: 1; }
.mv-color-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 4px; }
.mv-color-opt { display: flex; align-items: center; gap: 6px; padding: 4px 6px; border: 1px solid transparent; border-radius: 6px; background: var(--site-panel-2); color: var(--site-ink); font: 500 10.5px/1.2 var(--font-mono); cursor: pointer; text-align: left; }
.mv-color-opt:hover { border-color: var(--vp-c-brand-1); }
.mv-color-dot { width: 10px; height: 10px; border-radius: 3px; flex: 0 0 auto; border: 1px solid rgba(128,128,128,0.35); }
.mv-unavail-sub { max-width: 300px; font-size: 12px; color: var(--site-muted); text-align: center; }

@media (max-width: 900px) {
  .mv-panes { grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(300px, auto) minmax(340px, 1fr); height: auto; }
  .mv-stage-pane { grid-row: 1; border-bottom: 1px solid var(--site-rule-strong); }
  .mv-left-pane { grid-row: 2; min-height: 360px; }
  .mv-divider, .mv-editor-hint { display: none; }
}
</style>
