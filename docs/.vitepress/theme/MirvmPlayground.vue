<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { canvasPoint } from './preview-frame.js';
import { DEVICE_FRAMES, RENDER_MODE_OPTIONS, buildLiveDeviceFrame } from './device-frames.js';
import MirvmDeviceFrame from './MirvmDeviceFrame.vue';
import MirvmDevicePicker from './MirvmDevicePicker.vue';
import TELEMETRY_HUD from '../../examples/mirvm-playground/src/presets/telemetry_hud.rs?raw';
import TRACK_HUD from '../../examples/mirvm-playground/src/presets/track_hud.rs?raw';
import MOTION_LAB from '../../examples/mirvm-playground/src/presets/motion_lab.rs?raw';
import ECS_LAB from '../../examples/mirvm-playground/src/presets/ecs_lab.rs?raw';
import NEARBY from '../../examples/mirvm-playground/src/presets/nearby.rs?raw';
import PACE_LIB from '../../examples/mirvm-playground/src/presets/pace/lib.rs?raw';
import PACE_SESSION from '../../examples/mirvm-playground/src/presets/pace/session.rs?raw';
import PACE_CONTROLS from '../../examples/mirvm-playground/src/presets/pace/controls.rs?raw';
import PACE_DASHBOARD from '../../examples/mirvm-playground/src/presets/pace/dashboard.rs?raw';
import PACE_ACTIVITY from '../../examples/mirvm-playground/src/presets/pace/activity.rs?raw';
import PACE_TUNE from '../../examples/mirvm-playground/src/presets/pace/tune.rs?raw';
import PACE_COMPACT from '../../examples/mirvm-playground/src/presets/pace/compact.rs?raw';
import ORBIT_CONSOLE from '../../examples/mirvm-playground/src/presets/orbit_console.rs?raw';
import TABBAR_WIDGETS from '../../examples/mirvm-playground/src/presets/tabbar_widgets.rs?raw';
import CHIMES from '../../examples/mirvm-playground/src/presets/chimes.rs?raw';
import GLASS_THEME from '../../examples/mirvm-playground/src/presets/glass_theme.rs?raw';
import THREE_BODY from '../../examples/mirvm-playground/src/presets/three_body.rs?raw';
import FLIGHT_PID_TOML from '../../examples/mirvm-playground/src/presets/flight_pid/mirvm.toml?raw';
import FLIGHT_PID_LIB from '../../examples/mirvm-playground/src/presets/flight_pid/lib.rs?raw';
import FLIGHT_PID_CONTROL from '../../examples/mirvm-playground/src/presets/flight_pid/control.rs?raw';
import FLIGHT_PID_TERRAIN from '../../examples/mirvm-playground/src/presets/flight_pid/terrain.rs?raw';
import FLIGHT_PID_SCOPE from '../../examples/mirvm-playground/src/presets/flight_pid/scope.rs?raw';
import { highlightMirvmCode } from './mirvm-editor';
import MirvmColorPicker from './MirvmColorPicker.vue';
import MirvmEntityInspector from './MirvmEntityInspector.vue';
import MirvmInspect3D from './MirvmInspect3D.vue';
import MirvmFormatButton from './MirvmFormatButton.vue';
import MirvmDeviceLog from './MirvmDeviceLog.vue';
import MirvmLiveLinkControl from './MirvmLiveLinkControl.vue';
import { deviceDiagnostics } from './live/diagnostics.js';
import MirvmMirxInspector from './MirvmMirxInspector.vue';
import MirvmModelTree from './MirvmModelTree.vue';
import MirvmProjectModal from './MirvmProjectModal.vue';
import { miruiLiveLink } from './mirvm-live-link.js';
import {
  ACCEPTED_ASSET_INPUT_ATTR,
  canonicalAssetRoute,
  classifyImportFile,
  formatAssetConstExpr,
  formatAssetTomlHeader,
  formatManifestAssetStanza,
  importMediaFileToMirx,
  parseManifestAssets,
  removeAssetFromManifestToml,
  sanitizeAssetStem,
} from './live/asset-importer.js';
import {
  computeLineDiff,
  createMirvmEditor,
  decodeShareHash,
  encodeShareHash,
  findSourceLineForWidget,
  findSourceLocationForWidget,
  scanSourceColorTokens,
} from './mirvm-cm';
import {
  STUDIO_STARTERS,
  base64ToBytes,
  bytesToBase64,
  clearPresetDraft,
  createStudioProject,
  deleteStudioProject,
  duplicateStudioProject,
  isMultiFileMap,
  loadLastStudioSession,
  loadPresetDrafts,
  loadStudioPrefs,
  loadStudioProjects,
  normalizeBinaryAssetsMap,
  normalizeExtensionApisMap,
  normalizeProjectFiles,
  orderProjectFiles,
  primarySourceOf,
  saveLastStudioSession,
  savePresetDraft,
  saveStudioPrefs,
  updateStudioProject,
} from './mirvm-studio';

const props = defineProps({
  mode: { type: String, default: 'embedded' }, // 'studio' | 'embedded' | 'compact'
  initialPreset: { type: String, default: '' },
  liveLink: { type: Object, default: () => miruiLiveLink },
  extraCategories: { type: Array, default: () => [] },
  extraPresets: { type: Array, default: () => [] },
});

const liveLink = computed(() => props.liveLink || miruiLiveLink);

const { lang, isDark } = useData();
const isStudio = computed(() => props.mode === 'studio');
const isCompact = computed(() => props.mode === 'compact');
// The shared Studio URL has English static HTML. Hydrate it before applying the saved locale.
const mounted = ref(false);
const zh = computed(() => (!isStudio.value || mounted.value) && lang.value === 'zh-CN');

const sourceByName = Object.fromEntries(
  Object.entries({
    TELEMETRY_HUD,
    TRACK_HUD,
    MOTION_LAB,
    ECS_LAB,
    NEARBY,
    ORBIT_CONSOLE,
    TABBAR_WIDGETS,
    CHIMES,
    GLASS_THEME,
    THREE_BODY,
  }).map(([name, code]) => [name, code.trimEnd()]),
);

const PACE_FILES = {
  'lib.rs': PACE_LIB.trimEnd(),
  'session.rs': PACE_SESSION.trimEnd(),
  'controls.rs': PACE_CONTROLS.trimEnd(),
  'dashboard.rs': PACE_DASHBOARD.trimEnd(),
  'activity.rs': PACE_ACTIVITY.trimEnd(),
  'tune.rs': PACE_TUNE.trimEnd(),
  'compact.rs': PACE_COMPACT.trimEnd(),
};

const FLIGHT_PID_FILES = {
  'lib.rs': FLIGHT_PID_LIB.trimEnd(),
  'control.rs': FLIGHT_PID_CONTROL.trimEnd(),
  'terrain.rs': FLIGHT_PID_TERRAIN.trimEnd(),
  'scope.rs': FLIGHT_PID_SCOPE.trimEnd(),
  'mirvm.toml': FLIGHT_PID_TOML.trimEnd(),
};

const COUNTER_PREVIEW_CODE = `use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model(export)]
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
                    if counter_card.width < 260 {
                        30_u16
                    } else if counter_card.width > 420 {
                        54_u16
                    } else {
                        42_u16
                    }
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
                ) on Tap { state.add(-1); }
                Button (
                    id: "btn_plus",
                    grow: 1.3,
                    height: 34,
                    border_radius: 8,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary,
                    "+5"
                ) on Tap { state.add(5); }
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
                ) on Tap { state.zero(); }
            }
        }
    }
}

#[preview(name = "Counter · Dark", size = (340, 220), theme = "dark")]
#[preview(name = "Counter · Watch", size = (240, 240), theme = "dark")]
#[preview(name = "Counter · Light", size = (340, 220), theme = "light")]
pub fn counter_preview(state: model!(Counter)) -> Entity {
    ui! {
        panel (state)
    }
}`;

const BASE_PRESET_CATEGORIES = [
  { id: 'hot-swap', en: 'Basics & Hot-Swap', zh: '基础与热替换' },
  { id: 'motion-ecs', en: 'Motion & ECS', zh: '动效与 ECS' },
  { id: 'canvas-3d', en: 'Canvas & 3D', zh: 'Canvas 绘图与 3D' },
  { id: 'widgets-safety', en: 'Widgets & Sandbox', zh: '控件与安全沙箱' },
];

const BASE_PRESETS = [
  {
    id: 'telemetry',
    category: 'hot-swap',
    theme: 'telemetry',
    en: 'Telemetry HUD',
    zh: '遥测仪表盘',
    descEn: 'Live OTA module swap (v1 Street ⇄ v2 Track) preserving Telemetry::rpm, plus i18n & responsive layout',
    descZh: 'v1 街道 ⇄ v2 赛道一键热替换保状态 · 含 i18n 与响应式容器布局',
    tipEn: 'Tap +400 RPM a few times, then click v2 Track in the preview bar — the entire UI & code hot-swaps while Telemetry::rpm stays intact.',
    tipZh: '先点几次 +400 RPM 提高转速，再点预览栏的「v2 赛道」一键热替换：整份源码与界面切换，而 Telemetry::rpm 状态纹丝不动。',
    challengeEn: 'Raise RPM ≥ 6000, then hot-swap to v2 Track and watch RPM survive.',
    challengeZh: '把 RPM 提到 6000 以上，再点「v2 赛道」体验热替换保状态。',
    code: sourceByName.TELEMETRY_HUD,
    swapVariants: [
      { id: 'v1', theme: 'telemetry', en: 'v1 Street', zh: 'v1 街道', code: sourceByName.TELEMETRY_HUD },
      { id: 'v2', theme: 'track', en: 'v2 Track', zh: 'v2 赛道', code: sourceByName.TRACK_HUD },
    ],
  },
  {
    id: 'counter',
    category: 'hot-swap',
    theme: 'minimal',
    en: 'Counter',
    zh: '计数器',
    descEn: 'Minimal counter with 3 preview variants sharing 1 blueprint',
    descZh: '最简计数器 · 3 个预览变体共用 1 份蓝图',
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
    id: 'flight',
    category: 'canvas-3d',
    theme: 'flight',
    en: 'Flight PID Deck',
    zh: '飞控 PID 仪表台',
    descEn: 'Multi-file 2.5D SpriteStack jet + cascaded Roll PID + per-file #[preview]s & .mirx assets',
    descZh: '多文件 2.5D 体素战机 + 串级 Roll PID + 按文件隔离的 #[preview] 与自包含 .mirx 资产',
    tipEn: 'Switch between lib.rs, terrain.rs, and scope.rs — the preview canvas follows each file\'s #[preview] without losing FlightDeck state. Pin the preview to edit across files.',
    tipZh: '在左侧文件树切换 lib.rs / terrain.rs / scope.rs，画布会自动跟随当前文件的 #[preview] 并保留状态；点图钉可锁定当前预览跨文件编辑。',
    challengeEn: 'Open terrain.rs to isolate the 2.5D canyon preview, then tweak Kp in control.rs.',
    challengeZh: '点开 terrain.rs 隔离查看 2.5D 峡谷预览，再去 control.rs 调 PID 参数。',
    code: FLIGHT_PID_FILES['lib.rs'],
    files: FLIGHT_PID_FILES,
  },
  {
    id: 'pace',
    category: 'canvas-3d',
    theme: 'minimal',
    en: 'Pace • Running watch',
    zh: 'Pace 运动手表',
    descEn: 'Track a simulated run, browse sessions and set a new goal.',
    descZh: '模拟跑步计时，翻看训练记录，用历史成绩设定新目标。',
    tipEn: 'Switch between Pace and Pace Mini in lib.rs without losing the run. Open activity.rs to explore the history and session views.',
    tipZh: '在 lib.rs 切换 Pace 和 Pace Mini，体验同一场跑步。打开 activity.rs 查看历史列表和单次记录。',
    challengeEn: 'Change the goal limits in session.rs. Check the dial in dashboard.rs and update the tests in tune.rs.',
    challengeZh: '试着在 session.rs 调整目标范围，观察 dashboard.rs 的表盘，再更新 tune.rs 里的单测。',
    code: PACE_FILES['lib.rs'],
    files: PACE_FILES,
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
    id: 'chimes',
    category: 'motion-ecs',
    theme: 'minimal',
    en: 'Chimes',
    zh: '三音琴',
    descEn: 'Play two overlapping tones from a single tap.',
    descZh: '点按琴键，让两个音色错开响起。',
    tipEn: 'Tap C, E or G to start audio. Hardware playback needs an audio output.',
    tipZh: '点按 C、E 或 G 开始试听。实机播放需要音频输出。',
    challengeEn: 'Change the octave interval or the delay of the second tone.',
    challengeZh: '试着调整第二个音的音程或延迟。',
    code: sourceByName.CHIMES,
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
    code: `use mirui::prelude::*;
use mirui::ui::widgets::Button;

#[model(export)]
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

#[compose(export)]
pub fn panel(state: model!(Probe)) -> Entity {
    ui! {
        Column (padding: 16) {
            Button ("Attempt") on Tap { state.attempt_escape(); }
        }
    }
}

#[preview(name = "Sandbox Probe", size = (320, 180), theme = "dark")]
pub fn probe_preview(state: model!(Probe)) -> Entity {
    ui! {
        panel (state)
    }
}`,
  },
];

const extraCategories = Array.isArray(props.extraCategories) ? props.extraCategories : [];
const extraPresets = Array.isArray(props.extraPresets) ? props.extraPresets : [];
const PRESET_CATEGORIES = [
  ...extraCategories,
  ...BASE_PRESET_CATEGORIES.filter(cat => !extraCategories.some(e => e.id === cat.id)),
];
const PRESETS = [
  ...extraPresets,
  ...BASE_PRESETS.filter(preset => !extraPresets.some(e => e.id === preset.id)),
];

let vmModuleRequest;
function loadMirvmModule() {
  if (!vmModuleRequest) {
    const url = new URL(withBase('/play-vm/mirui-mirvm-playground.js'), window.location.origin);
    if (import.meta.env?.DEV) url.searchParams.set('v', String(Date.now()));
    const entry = url.href;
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
const canvas = ref(null);
const cmHost = ref(null);
const formatButton = ref(null);
const formatSource = ref(null);
const matrixCanvases = ref([]);
const presetMenuBtn = ref(null);
const presetSearchInput = ref(null);
const stagePane = ref(null);

function presetFilesOf(preset) {
  if (preset?.files && typeof preset.files === 'object') {
    return { ...preset.files };
  }
  return { 'lib.rs': preset?.code || '' };
}

function filesEqual(a, b) {
  const keysA = Object.keys(a || {});
  const keysB = Object.keys(b || {});
  if (keysA.length !== keysB.length) return false;
  return keysA.every(k => a[k] === b[k]);
}

const expanded = ref(false);
const placeholderHeight = ref(0);
const split = ref(props.mode === 'studio' ? 42 : 52);
const initialPresetObj = PRESETS.find(p => p.id === props.initialPreset) || PRESETS[0];
const activePreset = ref(initialPresetObj.id);
const activeTab = ref('code'); // 'code' | 'assets_rs' | 'bind' | 'asset' | 'mrapi' | 'diff'
const files = ref(presetFilesOf(initialPresetObj));
const activeFile = ref('lib.rs');
const source = computed({
  get: () => files.value[activeFile.value] ?? '',
  set: next => {
    if (files.value[activeFile.value] === next) return;
    files.value = { ...files.value, [activeFile.value]: next };
  },
});
const fileTreeOpen = ref(isMultiFileMap(files.value));
const fileTreeWidth = ref(176);
const treeResizing = ref(false);
let treeResizePointer;
let treeResizeStartX = 0;
let treeResizeStartW = 176;
const codeTabsEl = ref(null);
const addingFile = ref(false);
const newFileName = ref('');
const newFileInput = ref(null);
const assetFileInput = ref(null);
const extensionFileInput = ref(null);
const activeBinaryAsset = ref(null);
const activeExtensionPath = ref(null);
const fetchingDeviceExt = ref('');
const pinMenuOpen = ref(false);
const pinBusy = ref(false);
const pinStatus = ref('');
const pinStatusOk = ref(false);
const studioToast = ref(null); // { tone: 'ok' | 'info' | 'err', text: string } | null
let studioToastTimer;
const uploadedAssets = ref({}); // Record<path, { path, bytes: Uint8Array, inspect, thumbUrl }>
const uploadedExtensions = ref({}); // Record<path, { path, bytes: Uint8Array, info }>
const assetInspectCache = ref({}); // Record<path, { inspect, thumbUrl }>
const pendingBinaryAssetsMap = ref({}); // Base64 map hydrated before WASM boot
const pendingExtensionApisMap = ref({}); // Base64 map hydrated before WASM boot
const pendingDeleteFile = ref(null); // { kind: 'text' | 'asset' | 'extension', path: string } | null
const deletedUndo = ref(null); // { kind: 'text' | 'asset' | 'extension', path: string, content?, assetRecord?, extRecord?, prevManifest?, prevActiveFile? } | null
let deletedUndoTimer;
let dragDepth = 0;
const pinnedPreviewIdx = ref(null);
const activeSwapVariantId = ref('v1');
const hotReloadNotice = ref(null); // { models: number, seq: number } | null
let hotReloadNoticeTimer;
const bundleTheme = ref(initialPresetObj.theme);
const localeZh = ref(false);
const status = ref('loading');
const faultMode = ref(false);
const reloadCount = ref(0);
const activeLine = ref(1);

// Studio multi-project workspace state
const studioProjects = ref([]);
const activeProjectId = ref(null);
const liveModuleToken = computed(() => activeProjectId.value
  ? `project:${activeProjectId.value}` : `preset:${activePreset.value}`);
const presetDrafts = ref({});
const saveIndicator = ref('');
const sharedBanner = ref(false);
const renamingProjectId = ref(null);
const renameDraft = ref('');
const dragOverFile = ref(false);
const studioDock = ref('right'); // 'right' (3-col IDE) | 'bottom' (2-col)
// Hydrate the same controls as the server before applying device preferences.
const viewportWide = ref(true);
const inspectorWidth = ref(340);

// Preset command picker state
const presetPickerOpen = ref(false);
const presetQuery = ref('');

// Resizable Runtime drawer (bottom drawer in 2-col, right sidebar in 3-col Studio!)
const drawerOpen = ref(props.mode === 'studio');
const drawerTab = ref('state'); // 'state' | 'theme' | 'entity' | 'inspect'
const drawerHeight = ref(210);
const drawerResizing = ref(false);
const isDockedRight = computed(() => isStudio.value && studioDock.value === 'right' && viewportWide.value);

const COMPACT_PRESETS = [
  { id: 'counter', zh: '计数器', en: 'Counter' },
  { id: 'telemetry', zh: '遥测面板', en: 'Telemetry' },
  { id: 'glass', zh: '毛玻璃 3D', en: 'Glass & 3D' },
  { id: 'orbit', zh: '轨道 Canvas', en: 'Orbit' },
];
const compactPresets = computed(() =>
  COMPACT_PRESETS.map(item => {
    const preset = PRESETS.find(p => p.id === item.id);
    return preset ? { ...preset, compactZh: item.zh, compactEn: item.en } : null;
  }).filter(Boolean),
);

// Stage controls
const autoReload = ref(true);
const deviceFrame = ref('free');
const displayRotation = ref(0); // 0 = 0°, 1 = 90° CW, 2 = 180°, 3 = 270° CW
const previewPowerLevel = ref(0); // 0 = Active, 1 = Dimmed, 2 = Ambient, 3 = Standby
const manualRenderMode = ref('web');
const renderModeOverride = ref(false);
const liveDeviceFrame = computed(() =>
  buildLiveDeviceFrame(
    liveLink.value.deviceDisplay.value,
    liveLink.value.deviceShell.value,
    liveLink.value.deviceName.value,
  ),
);

const isFollowingLiveRender = computed(() =>
  deviceFrame.value === 'live' && Boolean(liveDeviceFrame.value) && !renderModeOverride.value,
);

const effectiveRenderMode = computed(() =>
  isFollowingLiveRender.value ? liveDeviceFrame.value.renderMode : manualRenderMode.value,
);

const effectiveScaleQ8 = computed(() =>
  deviceFrame.value === 'live' && liveDeviceFrame.value
    ? (liveDeviceFrame.value.scaleQ8 || 256)
    : 0,
);

const selectedDockRenderValue = computed(() =>
  isFollowingLiveRender.value ? 'auto' : manualRenderMode.value,
);

const renderDockTooltip = computed(() => {
  if (isFollowingLiveRender.value && liveDeviceFrame.value) {
    const f = liveDeviceFrame.value;
    return zh.value
      ? `真实 mirui SwRenderer 渲染：物理 ${f.physicalW}×${f.physicalH} @${f.scaleTag} / ${f.colorFormatLabel}（跟随真机，可手动切换对比）`
      : `Real mirui SwRenderer: ${f.physicalW}×${f.physicalH} px @${f.scaleTag} / ${f.colorFormatLabel} (follows connected device; switch anytime to compare)`;
  }
  const opt = RENDER_MODE_OPTIONS.find(o => o.id === effectiveRenderMode.value);
  const name = opt ? (zh.value ? opt.zh : opt.en) : effectiveRenderMode.value;
  return zh.value
    ? `当前渲染器：${name}（点击切换 Canvas 2D 或真实 SwRenderer 色深）`
    : `Active renderer: ${name} (switch between Canvas 2D and real SwRenderer formats)`;
});

function onDockRenderModeChange(event) {
  const val = event?.target?.value;
  if (!val) return;
  if (val === 'auto') {
    renderModeOverride.value = false;
  } else {
    manualRenderMode.value = val;
    renderModeOverride.value = deviceFrame.value === 'live' && Boolean(liveDeviceFrame.value);
  }
}

function syncRenderTargetToPlayground() {
  if (!playground) return;
  if (typeof playground.set_scale_override === 'function') {
    playground.set_scale_override(effectiveScaleQ8.value);
  }
  if (typeof playground.set_render_mode === 'function') {
    playground.set_render_mode(effectiveRenderMode.value);
  }
  if (typeof playground.set_power_level === 'function') {
    playground.set_power_level(previewPowerLevel.value);
  }
}

function syncSafeAreaToPlayground() {
  if (!playground || typeof playground.set_safe_area_insets !== 'function') return;
  const insets = deviceFrame.value === 'live' && liveDeviceFrame.value?.safeInsets
    ? liveDeviceFrame.value.safeInsets
    : [0, 0, 0, 0];
  playground.set_safe_area_insets(
    insets[0] || 0,
    insets[1] || 0,
    insets[2] || 0,
    insets[3] || 0,
  );
}

function rotateStage90() {
  const prev = displayRotation.value;
  const next = (prev + 1) % 4;
  displayRotation.value = next;
  const transposedChanged = (prev % 2) !== (next % 2);
  if (transposedChanged) {
    const curW = stageCanvasSize.value.w;
    const curH = stageCanvasSize.value.h;
    if (curW > 0 && curH > 0 && curW !== curH) {
      applyStageViewportSize(curH, curW);
    }
  }
  if (playground && typeof playground.set_display_rotation === 'function') {
    playground.set_display_rotation(next);
  }
  nextTick(() => {
    if (playground && rafId === undefined) draw();
  });
}

const POWER_LEVEL_OPTIONS = [
  { id: 0, en: 'Active', zh: '活跃' },
  { id: 1, en: 'Dimmed', zh: '变暗' },
  { id: 2, en: 'Ambient (AOD)', zh: '息屏常显' },
  { id: 3, en: 'Standby', zh: '待机' },
];

function onDockPowerLevelChange(event) {
  const next = Math.max(0, Math.min(3, Number(event?.target?.value) || 0));
  previewPowerLevel.value = next;
  if (playground && typeof playground.set_power_level === 'function') {
    playground.set_power_level(next);
  }
  if (isStudio.value) {
    liveLink.value.setPowerLevel(next);
  }
  nextTick(() => {
    if (playground && rafId === undefined) draw();
  });
}
const userResized = ref(false);
const shareToast = ref('');
const activePreviewIdx = ref(0);
const apiCatalog = ref(null);
const previewDark = ref(false);
const savedPreviewTheme = ref(null); // 'dark' | 'light' | null (explicit persisted choice)
const savedThemeId = ref(null); // string | null
const prefsHydrated = ref(false);
let prefsSaveTimer = 0;
const stageCanvasSize = ref({ w: 440, h: 260 });

// V2/V3 stage features
const xrayEnabled = ref(false);
const inspect3d = ref(false);
const xrayNodes = ref([]);
const xrayHovered = ref(null);
const selectedEntityId = ref(null);
const matrixMode = ref(false);
const paused = ref(false);
const timeScale = ref(1.0);
const modelSlots = ref([]);
const modelTree = ref({ color_tokens: [], nodes: [] });
const prevFieldVals = ref(new Map());
const flashedFields = ref(new Set());
const colorPicker = ref(null);
const livePalette = ref({ theme_id: 'dark', is_dark: true, available_themes: ['dark', 'light'], tokens: [] });
const customTokenDraft = ref('');
const themeCodeCopied = ref(false);
let lastPaletteJson = '';
let lastModelTreeJson = '';
let lastModelStateJson = '';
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
  assets_rs: null,
  disasm: '',
  is_reload: false,
  elapsed_ms: 0,
});

let playground;
let wasmModule;
let thumbCanvas;
let cmEditor;
let rafId;
let generation = 0;
let dividerPointer;
let drawerPointer;
let drawerStartY = 0;
let drawerStartH = 210;
let drawerStartX = 0;
let drawerStartW = 340;
let expandAnim;
let autoCompileTimer;
let autoSaveTimer;
let saveBadgeTimer;
let pollTimer;
let matrixTimer;
let toastTimer;
let bootObserver;
let booted = false;

const activeProjectObj = computed(() =>
  activeProjectId.value ? (studioProjects.value.find(p => p.id === activeProjectId.value) || null) : null,
);
const currentPresetObj = computed(() => PRESETS.find(p => p.id === activePreset.value) || PRESETS[0]);
const activeSwapVariants = computed(() => (
  !activeProjectObj.value && !isCompact.value
    ? (currentPresetObj.value?.swapVariants || [])
    : []
));
const currentWorkspaceTitle = computed(() => {
  if (activeProjectObj.value) return activeProjectObj.value.name;
  return zh.value ? currentPresetObj.value.zh : currentPresetObj.value.en;
});
const filteredProjects = computed(() => {
  const q = presetQuery.value.trim().toLowerCase();
  if (!q) return studioProjects.value;
  return studioProjects.value.filter(p => p.name.toLowerCase().includes(q));
});
const orderedFiles = computed(() => orderProjectFiles(files.value));
const isMultiFile = computed(() => isMultiFileMap(files.value) || Boolean(files.value['mirvm.toml']));
const allRsSource = computed(() =>
  Object.entries(files.value)
    .filter(([k]) => k.endsWith('.rs'))
    .map(([, v]) => v)
    .join('\n\n'),
);
const editorDiagnostics = computed(() => {
  const build = report.value;
  if (!build.ok) return build.diagnostics || [];
  return isStudio.value
    ? deviceDiagnostics(build.native_uses, liveLink.value.preflight.value, zh.value)
    : [];
});
const diagnosticsByFile = computed(() => {
  const map = new Map();
  for (const d of editorDiagnostics.value) {
    const f = d.file || 'lib.rs';
    const arr = map.get(f) || [];
    arr.push(d);
    map.set(f, arr);
  }
  return map;
});
const indexedPreviews = computed(() =>
  (report.value.previews || []).map((preview, idx) => ({ preview, idx })),
);
const previewsByFile = computed(() => {
  const map = new Map();
  for (const item of indexedPreviews.value) {
    const f = item.preview.source_file || 'lib.rs';
    const arr = map.get(f) || [];
    arr.push(item);
    map.set(f, arr);
  }
  return map;
});
const activeFilePreviewItems = computed(() => previewsByFile.value.get(activeFile.value) || []);
const previewStripMeta = computed(() => {
  const all = indexedPreviews.value;
  if (!all.length) return { items: [], sourceFile: null, mode: 'empty' };
  if (!isMultiFile.value) {
    return { items: all, sourceFile: null, mode: 'single' };
  }
  if (pinnedPreviewIdx.value != null && all[pinnedPreviewIdx.value]) {
    const pinnedFile = all[pinnedPreviewIdx.value].preview.source_file || 'lib.rs';
    return {
      items: previewsByFile.value.get(pinnedFile) || all,
      sourceFile: pinnedFile,
      mode: 'pinned',
    };
  }
  if (activeFilePreviewItems.value.length > 0) {
    return {
      items: activeFilePreviewItems.value,
      sourceFile: activeFile.value,
      mode: 'following',
    };
  }
  const fallbackFile = all[activePreviewIdx.value]?.preview.source_file || all[0].preview.source_file || 'lib.rs';
  return {
    items: previewsByFile.value.get(fallbackFile) || all,
    sourceFile: fallbackFile,
    mode: 'sticky',
  };
});
const binaryAssetsList = computed(() => {
  const manifestEntries = parseManifestAssets(files.value['mirvm.toml'] || '');
  const bundledAssets = (report.value.mirx_assets || []).filter(
    a => a.kind && !['mrvm', 'i18n'].includes(a.kind),
  );
  const byKey = new Map(bundledAssets.map(a => [`${a.kind}:${a.name}`, a]));
  const byName = new Map(bundledAssets.map(a => [a.name, a]));
  const items = [];
  const seenPaths = new Set();

  for (const m of manifestEntries) {
    const path = m.path;
    seenPaths.add(path);
    const uploaded = uploadedAssets.value[path];
    const cached = assetInspectCache.value[path];
    const kind = m.kind || cached?.inspect?.detected_kind || uploaded?.inspect?.detected_kind || 'ext';
    const live = byKey.get(`${kind}:${m.name}`) || byName.get(m.name);
    const route = canonicalAssetRoute(kind);
    items.push({
      path,
      name: m.name,
      kind: route.kind,
      section: route.section,
      canonical: route.canonical,
      fontSize: m.size || uploaded?.fontSize || null,
      tomlHeader: formatAssetTomlHeader(route.kind, m.name),
      constExpr: formatAssetConstExpr(route.kind, m.name),
      bytes: uploaded?.bytes?.length || live?.bytes || cached?.inspect?.bytes || 0,
      bundled: Boolean(live),
      uploaded: Boolean(uploaded),
      declared: true,
      inspect: uploaded?.inspect || cached?.inspect || null,
      thumbUrl: uploaded?.thumbUrl || cached?.thumbUrl || null,
    });
  }

  for (const [path, rec] of Object.entries(uploadedAssets.value)) {
    if (seenPaths.has(path)) continue;
    seenPaths.add(path);
    const stem = sanitizeAssetStem(path.split('/').pop());
    const kind = rec.inspect?.detected_kind || rec.sourceKind || 'ext';
    const route = canonicalAssetRoute(kind);
    items.push({
      path,
      name: stem,
      kind: route.kind,
      section: route.section,
      canonical: route.canonical,
      fontSize: rec.fontSize || null,
      tomlHeader: formatAssetTomlHeader(route.kind, stem),
      constExpr: formatAssetConstExpr(route.kind, stem),
      bytes: rec.bytes?.length || rec.inspect?.bytes || 0,
      bundled: false,
      uploaded: true,
      declared: false,
      inspect: rec.inspect || null,
      thumbUrl: rec.thumbUrl || null,
    });
  }
  return items;
});

const activeBinaryAssetView = computed(() => {
  if (!activeBinaryAsset.value) return null;
  const path = typeof activeBinaryAsset.value === 'string'
    ? activeBinaryAsset.value
    : activeBinaryAsset.value.path;
  return binaryAssetsList.value.find(a => a.path === path) || null;
});

const diffHunks = computed(() => {
  const baseFiles = activeProjectObj.value
    ? presetFilesOf(PRESETS.find(p => p.id === activeProjectObj.value.basePreset))
    : presetFilesOf(currentPresetObj.value);
  const baseCode = baseFiles[activeFile.value] ?? '';
  return computeLineDiff(baseCode, source.value);
});
const isDirty = computed(() => {
  if (activeProjectObj.value) return false;
  return !filesEqual(files.value, presetFilesOf(currentPresetObj.value));
});
const studioLaunchUrl = computed(() => {
  const base = withBase('/playground/');
  if (isDirty.value) {
    const payload = isMultiFile.value
      ? { preset: activePreset.value, files: files.value, activeFile: activeFile.value }
      : { preset: activePreset.value, code: primarySourceOf(files.value) };
    return `${base}#${encodeShareHash(payload)}`;
  }
  return `${base}?preset=${encodeURIComponent(activePreset.value)}`;
});
const hasMultiPreviews = computed(() => (report.value.previews?.length || 0) >= 2);
function countTreeEntries(nodes) {
  let count = 0;
  for (const n of nodes || []) {
    count += (n.fields?.length || 0);
    for (const c of n.children || []) {
      count += 1;
      if (c.kind === 'model' && c.node) count += countTreeEntries([c.node]);
    }
  }
  return count;
}
const activeModelCount = computed(() => {
  if (modelTree.value.nodes?.length) return countTreeEntries(modelTree.value.nodes);
  return modelSlots.value.reduce((acc, s) => acc + (s.fields?.length || 0), 0);
});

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

const activeColorTokens = computed(() => {
  if (livePalette.value.tokens?.length) {
    return livePalette.value.tokens;
  }
  const fallback = apiCatalog.value?.color_tokens || [
    { name: 'Primary', dark: '#6f82ff', light: '#3452ff' },
    { name: 'Secondary', dark: '#2b2d33', light: '#1e2024' },
    { name: 'Surface', dark: '#141518', light: '#ffffff' },
    { name: 'SurfaceVariant', dark: '#202227', light: '#f2f3f6' },
    { name: 'OnSurface', dark: '#ececee', light: '#1e2024' },
    { name: 'OnSurfaceVariant', dark: '#9fa2ac', light: '#5f6571' },
    { name: 'Success', dark: '#40c068', light: '#22984a' },
    { name: 'Error', dark: '#f05860', light: '#d83844' },
    { name: 'Outline', dark: '#434650', light: '#d4d7dd' },
  ];
  return fallback.map(c => ({
    name: c.name,
    hex: previewDark.value ? c.dark : c.light,
    overridden: false,
    custom: false,
  }));
});

const liveTokenHexMap = computed(() => new Map(activeColorTokens.value.map(t => [t.name, t.hex])));
const liveTokenMetaMap = computed(() => new Map(activeColorTokens.value.map(t => [t.name, t])));

const scannedColorTokens = computed(() =>
  scanSourceColorTokens(allRsSource.value).map(item => {
    const meta = liveTokenMetaMap.value.get(item.name);
    return {
      ...item,
      hex: meta?.hex || (item.custom ? '#8b5cf6' : '#6f82ff'),
      overridden: Boolean(meta?.overridden),
    };
  }),
);

const otherThemeTokens = computed(() => {
  const used = new Set(scannedColorTokens.value.map(t => t.name));
  return activeColorTokens.value.filter(t => !used.has(t.name));
});

const overriddenTokenCount = computed(() => activeColorTokens.value.filter(t => t.overridden).length);

const bindLines = computed(() => {
  const text = report.value.bind_rs
    || (zh.value
      ? '// 编译成功后将在此展示 mircc 生成的强类型宿主绑定 .bind.rs'
      : '// Typed host bindings generated by mircc appear here after compile');
  return text.split('\n');
});
const highlightedBind = computed(() => highlightMirvmCode(bindLines.value.join('\n')));

const assetsRsLines = computed(() => {
  const text = report.value.assets_rs
    || (zh.value
      ? '// 由 mirvm.toml 自动生成的强类型资产常量模块 assets.rs'
      : '// Typed asset constants generated automatically from mirvm.toml');
  return text.split('\n');
});
const highlightedAssetsRs = computed(() => highlightMirvmCode(assetsRsLines.value.join('\n')));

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
    stageCanvasSize.value = { w: Math.round(w), h: Math.round(h) };
  } else {
    el.style.removeProperty('--preview-width');
    el.style.removeProperty('--preview-height');
  }
}

function syncStageCanvasSize() {
  const el = canvas.value;
  if (el?.clientWidth && el.clientHeight) {
    stageCanvasSize.value = { w: el.clientWidth, h: el.clientHeight };
  }
}

function onPreviewResize(custom) {
  userResized.value = custom;
  deviceFrame.value = 'free';
}

function openPresetPicker() {
  presetPickerOpen.value = !presetPickerOpen.value;
}

function syncActiveFileDiagnostics() {
  cmEditor?.setDiagnostics(diagnosticsByFile.value.get(activeFile.value) || []);
}

// A different device rechecks the last bundle without compiling again.
watch(editorDiagnostics, syncActiveFileDiagnostics, { flush: 'post' });

function followPreviewForFile(fileName) {
  if (pinnedPreviewIdx.value != null || !playground) return;
  const items = previewsByFile.value.get(fileName);
  if (!items?.length) return;
  const alreadyInFile = items.some(it => it.idx === activePreviewIdx.value);
  if (!alreadyInFile) {
    matrixMode.value = false;
    syncMatrixLiveLoop();
    selectPreviewVariant(items[0].idx);
  }
}

function selectFile(fileName, opts = {}) {
  if (files.value[fileName] === undefined) return;
  activeBinaryAsset.value = null;
  activeExtensionPath.value = null;
  activeTab.value = 'code';
  if (activeFile.value !== fileName) {
    activeFile.value = fileName;
    cmEditor?.switchFile(fileName, files.value[fileName] ?? '');
    syncActiveFileDiagnostics();
  }
  nextTick(() => {
    const activeBtn = codeTabsEl.value?.querySelector('.mv-code-tab.active');
    activeBtn?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  });
  if (!opts.skipFollow) {
    followPreviewForFile(fileName);
  }
}

const MAX_PERSIST_ASSET_BYTES = 256 * 1024;
const MAX_PERSIST_PROJECT_ASSETS_BYTES = 512 * 1024;

function serializeUploadedAssetsMap(map = uploadedAssets.value) {
  const out = {};
  let total = 0;
  for (const [path, rec] of Object.entries(map || {})) {
    const bytes = rec?.bytes;
    if (!bytes || !bytes.length) continue;
    if (bytes.length > MAX_PERSIST_ASSET_BYTES || total + bytes.length > MAX_PERSIST_PROJECT_ASSETS_BYTES) {
      continue;
    }
    total += bytes.length;
    out[path] = bytesToBase64(bytes);
  }
  return out;
}

function hydrateUploadedAssetsFromBase64Map(b64Map) {
  const clean = normalizeBinaryAssetsMap(b64Map);
  const nextUploaded = {};
  const nextCache = {};
  for (const [path, b64] of Object.entries(clean)) {
    const bytes = base64ToBytes(b64);
    if (!bytes.length) continue;
    try {
      playground?.put_virtual_asset?.(path, bytes);
    } catch {
      continue;
    }
    let inspect = null;
    if (wasmModule?.MirvmPlayground?.inspect_mirx_asset_json) {
      inspect = parseJsonSafe(wasmModule.MirvmPlayground.inspect_mirx_asset_json(bytes), null);
    }
    let thumbUrl = null;
    if (wasmModule?.MirvmPlayground?.render_mirx_asset_preview) {
      try {
        thumbUrl = packedRgbaToDataUrl(wasmModule.MirvmPlayground.render_mirx_asset_preview(bytes));
      } catch {
        thumbUrl = null;
      }
    }
    nextUploaded[path] = { path, bytes, inspect, thumbUrl };
    nextCache[path] = { inspect, thumbUrl };
  }
  uploadedAssets.value = nextUploaded;
  assetInspectCache.value = nextCache;
}

function showStudioToast(text, tone = 'info', durationMs = 3600) {
  if (!text) return;
  studioToast.value = { tone, text: String(text) };
  clearTimeout(studioToastTimer);
  studioToastTimer = setTimeout(() => {
    studioToast.value = null;
  }, durationMs);
}

const extensionApisList = computed(() =>
  Object.values(uploadedExtensions.value)
    .sort((a, b) => a.path.localeCompare(b.path)),
);

const projectExtensionSummaries = computed(() =>
  extensionApisList.value
    .filter(item => item?.info?.namespace)
    .map(item => ({
      path: item.path,
      namespace: item.info.namespace,
      version: item.info.version,
      fingerprint: item.info.fingerprint,
    })),
);

// Unified list combining local .mrapi files with any live-device advertised extensions
// so developers discover, sync, and inspect extensions in one clean File Explorer section.
const mergedExtensionsList = computed(() => {
  const remoteList = (isStudio.value && liveLink.value.connected.value)
    ? (liveLink.value.deviceExtensions?.value || [])
    : [];
  const remoteByNs = new Map(remoteList.map(r => [r.namespace, r]));
  const seenNs = new Set();
  const rows = [];

  for (const local of extensionApisList.value) {
    const ns = local.info?.namespace || local.path.replace(/^extensions\//, '').replace(/\.mrapi$/i, '');
    seenNs.add(ns);
    const remote = remoteByNs.get(ns) || null;
    let deviceState = null;
    if (remote) {
      const sameVer = Number(local.info?.version) === Number(remote.version);
      const sameFp = String(local.info?.fingerprint || '').toLowerCase() === String(remote.fingerprint || '').toLowerCase();
      deviceState = sameVer && sameFp ? 'synced' : 'outdated';
    }
    rows.push({
      key: local.path,
      path: local.path,
      namespace: ns,
      version: local.info?.version ?? remote?.version ?? null,
      fingerprint: local.info?.fingerprint || remote?.fingerprint || '',
      info: local.info,
      bytes: local.bytes,
      remoteOnly: false,
      deviceState,
      deviceExt: remote,
    });
  }

  for (const remote of remoteList) {
    if (!remote?.namespace || seenNs.has(remote.namespace)) continue;
    rows.push({
      key: `device:${remote.namespace}`,
      path: `extensions/${remote.namespace}.mrapi`,
      namespace: remote.namespace,
      version: remote.version,
      fingerprint: remote.fingerprint || '',
      info: null,
      bytes: null,
      remoteOnly: true,
      deviceState: 'missing',
      deviceExt: remote,
    });
  }

  return rows;
});

const hasPendingDeviceExtensions = computed(() =>
  mergedExtensionsList.value.some(row => row.remoteOnly || row.deviceState === 'outdated'),
);

const activeExtensionView = computed(() => {
  const path = activeExtensionPath.value;
  if (!path) return null;
  const rec = uploadedExtensions.value[path];
  if (!rec) return null;
  let info = rec.info || null;
  // Upgrade any cached summary from older sessions so rich fields/methods/types render immediately.
  if (
    rec.bytes?.length
    && wasmModule?.MirvmPlayground?.inspect_extension_api_json
    && (!info || (Array.isArray(info.models) && info.models.some(m => !Array.isArray(m.field_list))) || !Array.isArray(info.types))
  ) {
    const rich = parseJsonSafe(wasmModule.MirvmPlayground.inspect_extension_api_json(rec.bytes), null);
    if (rich?.valid) info = rich;
  }
  const ns = info?.namespace || path.replace(/^extensions\//, '').replace(/\.mrapi$/i, '');
  const remote = (isStudio.value && liveLink.value.connected.value)
    ? (liveLink.value.deviceExtensions?.value || []).find(r => r.namespace === ns) || null
    : null;
  let deviceState = null;
  if (remote && info) {
    const sameVer = Number(info.version) === Number(remote.version);
    const sameFp = String(info.fingerprint || '').toLowerCase() === String(remote.fingerprint || '').toLowerCase();
    deviceState = sameVer && sameFp ? 'synced' : 'outdated';
  }
  const importNames = [
    ...(info?.models || []).map(m => m.name),
    ...(info?.events || []),
    ...(info?.widgets || []),
  ].filter(Boolean).slice(0, 4);
  const useLine = importNames.length
    ? `use ${ns}::{${importNames.join(', ')}};`
    : `use ${ns}::*;`;
  return {
    path,
    bytes: rec.bytes,
    info,
    namespace: ns,
    deviceState,
    deviceExt: remote,
    useLine,
  };
});

function openExtensionApi(ext) {
  const path = typeof ext === 'string' ? ext : ext?.path;
  if (!path || !uploadedExtensions.value[path]) return;
  pendingDeleteFile.value = null;
  activeBinaryAsset.value = null;
  activeExtensionPath.value = path;
  activeTab.value = 'mrapi';
}

function downloadExtensionApi(ext) {
  const bytes = ext?.bytes;
  if (!(bytes instanceof Uint8Array) || !bytes.length) return;
  const ns = ext?.namespace || ext?.info?.namespace || 'extension';
  const blob = new Blob([bytes], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `${ns}.mrapi`;
  a.click();
  URL.revokeObjectURL(url);
}

async function fetchAndImportDeviceExtension(ext, event) {
  event?.stopPropagation();
  const target = ext?.deviceExt || ext;
  if (!target?.namespace || fetchingDeviceExt.value) return;
  fetchingDeviceExt.value = target.namespace;
  try {
    const bytes = await liveLink.value.queryApiDesc(target.namespace);
    const ok = await importExtensionApiBytes(`${target.namespace}.mrapi`, bytes, {
      expectedNamespace: target.namespace,
      expectedVersion: target.version,
      expectedFingerprint: target.fingerprint,
      openPreview: true,
    });
    if (ok) {
      fileTreeOpen.value = true;
    }
  } catch (err) {
    showStudioToast(String(err?.message || err), 'err', 4200);
  } finally {
    fetchingDeviceExt.value = '';
  }
}

async function onPinDeviceModule(pin) {
  if (pinBusy.value || !liveLink.value.canPinModule?.value) return;
  pinBusy.value = true;
  pinStatus.value = '';
  try {
    const res = await liveLink.value.pinModule(pin);
    pinStatusOk.value = true;
    const msg = pin
      ? (zh.value ? `已固化当前模块到设备 (${res?.bytes || 0} B)` : `Pinned current module to device (${res?.bytes || 0} B)`)
      : (zh.value ? '已清除设备离线固化模块' : 'Cleared pinned module on device');
    pinStatus.value = msg;
    showStudioToast(msg, 'ok', 3200);
  } catch (err) {
    pinStatusOk.value = false;
    const msg = String(err?.message || err);
    pinStatus.value = msg;
    showStudioToast(msg, 'err', 4200);
  } finally {
    pinBusy.value = false;
  }
}

function refreshActiveApiCatalog() {
  if (playground && typeof playground.active_api_catalog_json === 'function') {
    apiCatalog.value = parseJsonSafe(playground.active_api_catalog_json(), apiCatalog.value);
  } else if (wasmModule?.MirvmPlayground?.api_catalog_json) {
    apiCatalog.value = parseJsonSafe(wasmModule.MirvmPlayground.api_catalog_json(), apiCatalog.value);
  }
}

function serializeUploadedExtensionsMap(map = uploadedExtensions.value) {
  const out = {};
  let total = 0;
  for (const [path, rec] of Object.entries(map || {})) {
    const bytes = rec?.bytes;
    if (!bytes || !bytes.length) continue;
    if (bytes.length > MAX_PERSIST_ASSET_BYTES || total + bytes.length > MAX_PERSIST_PROJECT_ASSETS_BYTES) {
      continue;
    }
    total += bytes.length;
    out[path] = bytesToBase64(bytes);
  }
  return out;
}

function hydrateUploadedExtensionsFromBase64Map(b64Map) {
  const clean = normalizeExtensionApisMap(b64Map);
  const nextExts = {};
  for (const [path, b64] of Object.entries(clean)) {
    const bytes = base64ToBytes(b64);
    if (!bytes.length) continue;
    try {
      const json = playground?.put_extension_api?.(path, bytes);
      const info = parseJsonSafe(json, null);
      if (info?.namespace) {
        nextExts[path] = { path, bytes, info };
      }
    } catch {
      continue;
    }
  }
  uploadedExtensions.value = nextExts;
  refreshActiveApiCatalog();
}

function parseManifestExtensionsList(tomlText) {
  if (!tomlText) return [];
  const modMatch = tomlText.match(/(?:^|\n)\[module\]([\s\S]*?)(?=\n\[|$)/);
  if (!modMatch) return [];
  const arrMatch = modMatch[1].match(/(?:^|\n)\s*extensions\s*=\s*\[([\s\S]*?)\]/);
  if (!arrMatch) return [];
  const out = [];
  for (const m of arrMatch[1].matchAll(/"([^"]+)"/g)) {
    if (m[1]) out.push(m[1]);
  }
  return out;
}

function setManifestExtensionsList(tomlText, paths) {
  const unique = Array.from(new Set(paths.filter(Boolean)));
  const base = tomlText && tomlText.trim().length
    ? tomlText
    : `[module]\nname = "playground"\nentry = "lib.rs"\n`;
  const listLine = `extensions = [${unique.map(p => `"${p}"`).join(', ')}]`;
  const modHeaderRe = /(?:^|\n)\[module\]([\s\S]*?)(?=\n\[|$)/;
  const modMatch = base.match(modHeaderRe);
  if (!modMatch) {
    if (!unique.length) return base;
    return `[module]\nname = "playground"\nentry = "lib.rs"\n${listLine}\n\n${base}`;
  }
  const body = modMatch[1];
  const extRe = /(\n?[ \t]*extensions\s*=\s*\[[\s\S]*?\])/;
  let nextBody;
  if (extRe.test(body)) {
    nextBody = unique.length ? body.replace(extRe, `\n${listLine}`) : body.replace(extRe, '');
  } else if (unique.length) {
    nextBody = `${body.replace(/\s*$/, '')}\n${listLine}\n`;
  } else {
    nextBody = body;
  }
  const fullStart = modMatch.index;
  const fullEnd = fullStart + modMatch[0].length;
  const prefix = base.slice(0, fullStart);
  const leadingNl = modMatch[0].startsWith('\n') ? '\n' : '';
  const suffix = base.slice(fullEnd);
  return `${prefix}${leadingNl}[module]${nextBody}${suffix}`.replace(/\n{3,}/g, '\n\n');
}

function triggerExtensionUpload() {
  extensionFileInput.value?.click();
}

async function importExtensionApiBytes(rawName, bytes, opts = {}) {
  if (!(bytes instanceof Uint8Array) || !bytes.length) return false;
  const cleanFile = (rawName || 'extension.mrapi')
    .replace(/^.*[\\/]/, '')
    .replace(/[^a-zA-Z0-9._-]/g, '_');
  const fileName = cleanFile.toLowerCase().endsWith('.mrapi') ? cleanFile : `${cleanFile}.mrapi`;
  const path = `extensions/${fileName}`;

  let info = null;
  try {
    if (playground && typeof playground.put_extension_api === 'function') {
      info = parseJsonSafe(playground.put_extension_api(path, bytes), null);
    } else if (wasmModule?.MirvmPlayground?.inspect_extension_api_json) {
      info = parseJsonSafe(wasmModule.MirvmPlayground.inspect_extension_api_json(bytes), null);
    }
  } catch (err) {
    showStudioToast(String(err?.message || err), 'err', 4200);
    return false;
  }
  if (!info?.namespace) {
    showStudioToast(zh.value ? '无效的 .mrapi 扩展文件' : 'Invalid .mrapi extension file', 'err', 3800);
    return false;
  }
  if (
    (opts.expectedNamespace && info.namespace !== opts.expectedNamespace)
    || (opts.expectedVersion != null && Number(info.version) !== Number(opts.expectedVersion))
    || (opts.expectedFingerprint && String(info.fingerprint).toLowerCase() !== String(opts.expectedFingerprint).toLowerCase())
  ) {
    playground?.remove_extension_api?.(path);
    showStudioToast(
      zh.value
        ? `扩展 ${info.namespace} 指纹与设备清单不匹配`
        : `Extension ${info.namespace} fingerprint does not match device manifest`,
      'err',
      4200,
    );
    return false;
  }

  // Replace any older .mrapi providing the same namespace cleanly.
  const nextExts = { ...uploadedExtensions.value };
  const existingPaths = parseManifestExtensionsList(files.value['mirvm.toml'] || '');
  const filteredPaths = [];
  for (const [oldPath, rec] of Object.entries(nextExts)) {
    if (oldPath !== path && rec?.info?.namespace === info.namespace) {
      delete nextExts[oldPath];
      playground?.remove_extension_api?.(oldPath);
    }
  }
  for (const p of existingPaths) {
    if (p === path || nextExts[p]) filteredPaths.push(p);
  }
  if (!filteredPaths.includes(path)) filteredPaths.push(path);
  nextExts[path] = { path, bytes, info };
  uploadedExtensions.value = nextExts;

  const nextToml = setManifestExtensionsList(files.value['mirvm.toml'] || '', filteredPaths);
  if (nextToml !== files.value['mirvm.toml']) {
    files.value = { ...files.value, 'mirvm.toml': nextToml };
    if (activeFile.value === 'mirvm.toml') {
      cmEditor?.setValue(nextToml);
    }
  }

  refreshActiveApiCatalog();
  fileTreeOpen.value = true;
  if (opts.openPreview !== false) {
    activeBinaryAsset.value = null;
    activeExtensionPath.value = path;
    activeTab.value = 'mrapi';
  }
  scheduleStudioPersist();
  compileNow();
  showStudioToast(
    zh.value
      ? `已导入扩展 API ${info.namespace} v${info.version}`
      : `Imported extension API ${info.namespace} v${info.version}`,
    'ok',
    3000,
  );
  return true;
}

async function importExtensionApiFile(file) {
  if (!file) return;
  const buf = await file.arrayBuffer();
  await importExtensionApiBytes(file.name, new Uint8Array(buf));
}

async function onExtensionInputChange(e) {
  const list = Array.from(e.target?.files || []);
  e.target.value = '';
  for (const file of list) {
    await importExtensionApiFile(file);
  }
}

async function onLiveImportExtension(payload) {
  if (!payload?.namespace || !(payload?.bytes instanceof Uint8Array)) return;
  await importExtensionApiBytes(`${payload.namespace}.mrapi`, payload.bytes, {
    expectedNamespace: payload.namespace,
    expectedVersion: payload.version,
    expectedFingerprint: payload.fingerprint,
  });
}

function removeAssetStanzaFromManifest(tomlText, assetPath) {
  return removeAssetFromManifestToml(tomlText, assetPath);
}

function ensureModDeclInLibRs(fileName) {
  if (!fileName || fileName === 'lib.rs' || !fileName.endsWith('.rs') || fileName.includes('/')) {
    return false;
  }
  const modName = fileName.slice(0, -3);
  if (!/^[a-zA-Z_][a-zA-Z0-9_]*$/.test(modName)) return false;
  const libSrc = files.value['lib.rs'];
  if (typeof libSrc !== 'string') return false;
  const modRe = new RegExp(`^\\s*(?:pub(?:\\([^)]*\\))?\\s+)?mod\\s+${modName}\\s*;`, 'm');
  if (modRe.test(libSrc)) return false;
  const nextLib = `pub mod ${modName};\n${libSrc}`;
  files.value = { ...files.value, 'lib.rs': nextLib };
  if (activeFile.value === 'lib.rs') {
    cmEditor?.setValue(nextLib);
  }
  return true;
}

function grabTreeResizer(event) {
  if (event.button !== 0 || !fileTreeOpen.value) return;
  event.preventDefault();
  treeResizePointer = event.pointerId;
  treeResizeStartX = event.clientX;
  treeResizeStartW = fileTreeWidth.value;
  treeResizing.value = true;
  event.currentTarget.setPointerCapture(treeResizePointer);
}

function moveTreeResizer(event) {
  if (treeResizePointer !== event.pointerId) return;
  const next = Math.max(136, Math.min(280, Math.round(treeResizeStartW + (event.clientX - treeResizeStartX))));
  fileTreeWidth.value = next;
}

function endTreeResizer(event) {
  if (treeResizePointer !== event.pointerId) return;
  treeResizePointer = undefined;
  treeResizing.value = false;
  cmEditor?.requestMeasure?.();
}

function onTreeRailTransitionEnd(event) {
  if (event.propertyName === 'width') {
    cmEditor?.requestMeasure?.();
  }
}

function packedRgbaToDataUrl(packed) {
  if (!packed || packed.length < 4) return null;
  const w = packed[0] | (packed[1] << 8);
  const h = packed[2] | (packed[3] << 8);
  if (!w || !h || packed.length < 4 + w * h * 4) return null;
  if (!thumbCanvas) thumbCanvas = document.createElement('canvas');
  thumbCanvas.width = w;
  thumbCanvas.height = h;
  const ctx = thumbCanvas.getContext('2d');
  if (!ctx) return null;
  const rgba = new Uint8ClampedArray(packed.buffer, packed.byteOffset + 4, w * h * 4);
  ctx.putImageData(new ImageData(rgba, w, h), 0, 0);
  return thumbCanvas.toDataURL('image/png');
}

function inspectAndCacheAsset(path) {
  if (!playground || !path) return;
  let inspect = null;
  if (typeof playground.inspect_project_asset_json === 'function') {
    inspect = parseJsonSafe(playground.inspect_project_asset_json(path), null);
  }
  let thumbUrl = null;
  if (typeof playground.render_project_asset_preview === 'function') {
    try {
      thumbUrl = packedRgbaToDataUrl(playground.render_project_asset_preview(path));
    } catch {
      thumbUrl = null;
    }
  }
  assetInspectCache.value = {
    ...assetInspectCache.value,
    [path]: { inspect, thumbUrl },
  };
}

function openBinaryAsset(asset) {
  const path = typeof asset === 'string' ? asset : asset?.path;
  if (!path) return;
  pendingDeleteFile.value = null;
  activeExtensionPath.value = null;
  activeBinaryAsset.value = path;
  activeTab.value = 'asset';
  inspectAndCacheAsset(path);
}

function triggerAssetUpload() {
  assetFileInput.value?.click();
}

async function importMirxBinaryFile(file) {
  if (!file) return;
  let imported;
  try {
    imported = await importMediaFileToMirx(file, {
      wasmClass: wasmModule?.MirvmPlayground,
      renderMode: effectiveRenderMode.value,
    });
  } catch (err) {
    showStudioToast(
      zh.value
        ? `转换 ${file.name || '文件'} 失败：${err?.message || err}`
        : `Failed to convert ${file.name || 'file'}: ${err?.message || err}`,
      'err',
      4600,
    );
    return;
  }

  const { fileName, stem, bytes, sourceKind, fontSize, width, height, resizedFrom } = imported;
  const path = `assets/${fileName}`;

  if (playground && typeof playground.put_virtual_asset === 'function') {
    try {
      playground.put_virtual_asset(path, bytes);
    } catch (err) {
      showStudioToast(String(err?.message || err), 'err', 4000);
      return;
    }
  }

  let inspect = null;
  if (wasmModule?.MirvmPlayground?.inspect_mirx_asset_json) {
    inspect = parseJsonSafe(wasmModule.MirvmPlayground.inspect_mirx_asset_json(bytes), null);
  }
  let thumbUrl = null;
  if (wasmModule?.MirvmPlayground?.render_mirx_asset_preview) {
    try {
      thumbUrl = packedRgbaToDataUrl(wasmModule.MirvmPlayground.render_mirx_asset_preview(bytes));
    } catch {
      thumbUrl = null;
    }
  }

  uploadedAssets.value = {
    ...uploadedAssets.value,
    [path]: { path, bytes, inspect, thumbUrl, sourceKind, fontSize },
  };
  assetInspectCache.value = {
    ...assetInspectCache.value,
    [path]: { inspect, thumbUrl },
  };

  // Auto-declare in mirvm.toml under its canonical [assets.<section>.<name>] (or [assets.ext.<name>])
  const existingManifest = files.value['mirvm.toml'];
  const declared = parseManifestAssets(existingManifest || '');
  if (!declared.some(d => d.path === path)) {
    const kind = inspect?.detected_kind || sourceKind || 'ext';
    const stanza = formatManifestAssetStanza({
      name: stem,
      kind,
      path,
      fontSize: fontSize || undefined,
    });
    const baseToml = existingManifest ?? `[module]\nname = "playground"\nentry = "lib.rs"\n`;
    const nextToml = `${baseToml.trimEnd()}\n${stanza}`;
    files.value = { ...files.value, 'mirvm.toml': nextToml };
    if (activeFile.value === 'mirvm.toml') {
      cmEditor?.setValue(nextToml);
    }
  }

  fileTreeOpen.value = true;
  activeExtensionPath.value = null;
  activeBinaryAsset.value = path;
  activeTab.value = 'asset';
  scheduleStudioPersist();
  compileNow();

  const kb = (bytes.length / 1024).toFixed(1);
  if (resizedFrom) {
    showStudioToast(
      zh.value
        ? `已缩放并转换 ${file.name} (${resizedFrom.width}×${resizedFrom.height} → ${width}×${height}) → ${path} (${kb} KB)`
        : `Resized & converted ${file.name} (${resizedFrom.width}×${resizedFrom.height} → ${width}×${height}) → ${path} (${kb} KB)`,
      'ok',
      4200,
    );
  } else if (sourceKind && sourceKind !== 'mirx') {
    showStudioToast(
      zh.value
        ? `已自动转换 ${file.name} → ${path} (${kb} KB)`
        : `Converted ${file.name} → ${path} (${kb} KB)`,
      'ok',
      3400,
    );
  } else {
    showStudioToast(
      zh.value ? `已导入资产 ${path} (${kb} KB)` : `Imported asset ${path} (${kb} KB)`,
      'ok',
      3000,
    );
  }
}

async function onAssetInputChange(e) {
  const list = Array.from(e.target?.files || []);
  e.target.value = '';
  for (const file of list) {
    await importMirxBinaryFile(file);
  }
}

function declareAssetInManifest(asset) {
  if (!asset?.path) return;
  const existingManifest = files.value['mirvm.toml'] ?? `[module]\nname = "playground"\nentry = "lib.rs"\n`;
  const kind = asset.inspect?.detected_kind || asset.kind || 'ext';
  const stanza = formatManifestAssetStanza({
    name: asset.name,
    kind,
    path: asset.path,
    fontSize: asset.fontSize || undefined,
  });
  const nextToml = `${existingManifest.trimEnd()}\n${stanza}`;
  files.value = { ...files.value, 'mirvm.toml': nextToml };
  if (activeFile.value === 'mirvm.toml') {
    cmEditor?.setValue(nextToml);
  }
  scheduleStudioPersist();
  compileNow();
}

function requestDeleteFile(kind, path, event) {
  event?.stopPropagation();
  if (kind === 'text' && (path === 'lib.rs' || files.value[path] === undefined)) return;
  if (kind === 'asset' && !uploadedAssets.value[path]) return;
  if (kind === 'extension' && !uploadedExtensions.value[path]) return;
  pendingDeleteFile.value = { kind, path };
}

function cancelPendingDelete(event) {
  event?.stopPropagation();
  pendingDeleteFile.value = null;
}

function confirmDeleteFile(event) {
  event?.stopPropagation();
  const req = pendingDeleteFile.value;
  if (!req) return;
  pendingDeleteFile.value = null;
  clearTimeout(deletedUndoTimer);

  if (req.kind === 'text') {
    const fileName = req.path;
    if (fileName === 'lib.rs' || files.value[fileName] === undefined) return;
    const prevContent = files.value[fileName];
    const prevActive = activeFile.value;
    const next = { ...files.value };
    delete next[fileName];
    files.value = next;
    if (activeFile.value === fileName) {
      const fallback = orderProjectFiles(next)[0] || 'lib.rs';
      activeFile.value = fallback;
      cmEditor?.switchFile(fallback, next[fallback] ?? '', { reset: true });
    }
    deletedUndo.value = {
      kind: 'text',
      path: fileName,
      content: prevContent,
      prevActiveFile: prevActive,
    };
    scheduleStudioPersist();
    scheduleAutoCompile(160);
  } else if (req.kind === 'asset') {
    const path = req.path;
    const rec = uploadedAssets.value[path];
    if (!rec) return;
    const prevManifest = files.value['mirvm.toml'];
    const nextAssets = { ...uploadedAssets.value };
    delete nextAssets[path];
    uploadedAssets.value = nextAssets;
    const nextCache = { ...assetInspectCache.value };
    delete nextCache[path];
    assetInspectCache.value = nextCache;
    playground?.remove_virtual_asset?.(path);
    if (typeof prevManifest === 'string') {
      const cleanedToml = removeAssetStanzaFromManifest(prevManifest, path);
      if (cleanedToml !== prevManifest) {
        files.value = { ...files.value, 'mirvm.toml': cleanedToml };
        if (activeFile.value === 'mirvm.toml') {
          cmEditor?.setValue(cleanedToml);
        }
      }
    }
    if (activeTab.value === 'asset' && activeBinaryAsset.value === path) {
      activeBinaryAsset.value = null;
      activeTab.value = 'code';
    }
    deletedUndo.value = {
      kind: 'asset',
      path,
      assetRecord: rec,
      prevManifest,
    };
    scheduleStudioPersist();
    compileNow();
  } else if (req.kind === 'extension') {
    const path = req.path;
    const rec = uploadedExtensions.value[path];
    if (!rec) return;
    const prevManifest = files.value['mirvm.toml'];
    const nextExts = { ...uploadedExtensions.value };
    delete nextExts[path];
    uploadedExtensions.value = nextExts;
    playground?.remove_extension_api?.(path);
    if (typeof prevManifest === 'string') {
      const remaining = parseManifestExtensionsList(prevManifest).filter(p => p !== path);
      const cleanedToml = setManifestExtensionsList(prevManifest, remaining);
      if (cleanedToml !== prevManifest) {
        files.value = { ...files.value, 'mirvm.toml': cleanedToml };
        if (activeFile.value === 'mirvm.toml') {
          cmEditor?.setValue(cleanedToml);
        }
      }
    }
    if (activeTab.value === 'mrapi' && activeExtensionPath.value === path) {
      activeExtensionPath.value = null;
      activeTab.value = 'code';
    }
    refreshActiveApiCatalog();
    deletedUndo.value = {
      kind: 'extension',
      path,
      extRecord: rec,
      prevManifest,
    };
    scheduleStudioPersist();
    compileNow();
  }

  deletedUndoTimer = setTimeout(() => {
    deletedUndo.value = null;
  }, 6000);
}

function undoDeletedFile() {
  const rec = deletedUndo.value;
  if (!rec) return;
  clearTimeout(deletedUndoTimer);
  deletedUndo.value = null;

  if (rec.kind === 'text') {
    files.value = { ...files.value, [rec.path]: rec.content ?? '' };
    selectFile(rec.path, { skipFollow: true });
    scheduleStudioPersist();
    compileNow();
  } else if (rec.kind === 'asset' && rec.assetRecord) {
    const a = rec.assetRecord;
    playground?.put_virtual_asset?.(a.path, a.bytes);
    uploadedAssets.value = { ...uploadedAssets.value, [a.path]: a };
    assetInspectCache.value = {
      ...assetInspectCache.value,
      [a.path]: { inspect: a.inspect, thumbUrl: a.thumbUrl },
    };
    if (typeof rec.prevManifest === 'string' && files.value['mirvm.toml'] !== rec.prevManifest) {
      files.value = { ...files.value, 'mirvm.toml': rec.prevManifest };
      if (activeFile.value === 'mirvm.toml') {
        cmEditor?.setValue(rec.prevManifest);
      }
    }
    openBinaryAsset(a.path);
    scheduleStudioPersist();
    compileNow();
  } else if (rec.kind === 'extension' && rec.extRecord) {
    const ext = rec.extRecord;
    playground?.put_extension_api?.(ext.path, ext.bytes);
    uploadedExtensions.value = { ...uploadedExtensions.value, [ext.path]: ext };
    if (typeof rec.prevManifest === 'string' && files.value['mirvm.toml'] !== rec.prevManifest) {
      files.value = { ...files.value, 'mirvm.toml': rec.prevManifest };
      if (activeFile.value === 'mirvm.toml') {
        cmEditor?.setValue(rec.prevManifest);
      }
    }
    if (activeTab.value === 'mrapi' && activeExtensionPath.value === path) {
      activeExtensionPath.value = null;
      activeTab.value = 'code';
    }
    refreshActiveApiCatalog();
    scheduleStudioPersist();
    compileNow();
  }
}

function togglePinPreview() {
  if (pinnedPreviewIdx.value != null) {
    pinnedPreviewIdx.value = null;
    followPreviewForFile(activeFile.value);
  } else {
    pinnedPreviewIdx.value = activePreviewIdx.value;
  }
}

function startAddFile() {
  addingFile.value = true;
  newFileName.value = '';
  nextTick(() => newFileInput.value?.focus());
}

function cancelAddFile() {
  newFileName.value = '';
  addingFile.value = false;
}

function commitAddFile() {
  if (!addingFile.value) return;
  const raw = newFileName.value.trim().replace(/^\/+/, '');
  addingFile.value = false;
  newFileName.value = '';
  if (!raw) return;
  const safe = raw.endsWith('.rs') || raw === 'mirvm.toml'
    ? raw
    : `${raw.replace(/[^a-zA-Z0-9_/-]/g, '_')}.rs`;
  if (!safe || files.value[safe] !== undefined) {
    if (files.value[safe] !== undefined) selectFile(safe);
    return;
  }
  const stem = safe.replace(/\.rs$/, '').split('/').pop() || 'part';
  const starter = safe === 'mirvm.toml'
    ? `[module]\nname = "playground"\nentry = "lib.rs"\n`
    : `use mirui::prelude::*;\nuse mirui::ui::widgets::Text;\n\n#[compose]\npub fn ${stem}_view() -> Entity {\n    ui! {\n        Column (padding: 12, gap: 6, bg_color: ColorToken::Surface, border: (ColorToken::Outline, 1), border_radius: 8) {\n            Text (font_size: 13, text_color: ColorToken::OnSurface, "${stem}")\n        }\n    }\n}\n\n#[preview(name = "${stem}", size = (280, 160), theme = "dark")]\npub fn ${stem}_preview() -> Entity {\n    ui! { ${stem}_view() }\n}\n`;
  files.value = { ...files.value, [safe]: starter };
  ensureModDeclInLibRs(safe);
  fileTreeOpen.value = true;
  selectFile(safe, { skipFollow: true });
  scheduleStudioPersist();
  compileNow();
  followPreviewForFile(safe);
}

function renderSourceThumbnailDataUrl(payload, theme) {
  if (!wasmModule?.MirvmPlayground) return null;
  let packed = null;
  if (payload && typeof payload === 'object' && payload.files) {
    if (typeof wasmModule.MirvmPlayground.render_project_thumbnail !== 'function') return null;
    packed = wasmModule.MirvmPlayground.render_project_thumbnail(
      JSON.stringify(payload.files),
      theme || 'minimal',
      isDark.value,
    );
  } else {
    if (typeof wasmModule.MirvmPlayground.render_source_thumbnail !== 'function') return null;
    packed = wasmModule.MirvmPlayground.render_source_thumbnail(
      String(payload || ''),
      theme || 'minimal',
      isDark.value,
    );
  }
  return packedRgbaToDataUrl(packed);
}

function handleModalRenameProject({ id, name }) {
  studioProjects.value = updateStudioProject(id, { name });
}

function toggleDrawer(tab) {
  if (drawerOpen.value && drawerTab.value === tab) {
    if (!isDockedRight.value) {
      drawerOpen.value = false;
    }
    return;
  }
  drawerTab.value = tab;
  drawerOpen.value = true;
  if (tab === 'state' || tab === 'entity') {
    if (tab === 'state' && activePreset.value === 'widgets') challengeDone.value.add('widgets');
    pollRuntimeTelemetry();
  } else if (tab === 'inspect') {
    if (activePreset.value === 'glass') challengeDone.value.add('glass');
  }
}

function toggleStudioDock() {
  studioDock.value = studioDock.value === 'right' ? 'bottom' : 'right';
  drawerOpen.value = true;
  nextTick(() => {
    syncStageCanvasSize();
    if (playground && rafId === undefined) draw();
  });
}

function scheduleStudioPersist() {
  if (!isStudio.value) return;
  clearTimeout(autoSaveTimer);
  autoSaveTimer = setTimeout(() => {
    const snapshot = { ...files.value };
    const binSnapshot = serializeUploadedAssetsMap();
    const extSnapshot = serializeUploadedExtensionsMap();
    const hasUploaded = Object.keys(binSnapshot).length > 0 || Object.keys(extSnapshot).length > 0;
    if (activeProjectId.value) {
      studioProjects.value = updateStudioProject(activeProjectId.value, {
        files: snapshot,
        binaryAssets: binSnapshot,
        extensionApis: extSnapshot,
      });
      saveLastStudioSession({
        projectId: activeProjectId.value,
        presetId: activePreset.value,
        activeFile: activeFile.value,
      });
    } else if (hasUploaded || !filesEqual(snapshot, presetFilesOf(currentPresetObj.value))) {
      presetDrafts.value = savePresetDraft(activePreset.value, snapshot, undefined, binSnapshot, extSnapshot);
      saveLastStudioSession({
        projectId: null,
        presetId: activePreset.value,
        activeFile: activeFile.value,
      });
    } else {
      presetDrafts.value = clearPresetDraft(activePreset.value);
      saveLastStudioSession({
        projectId: null,
        presetId: activePreset.value,
        activeFile: activeFile.value,
      });
    }
    saveIndicator.value = zh.value ? '已保存' : 'Saved';
    clearTimeout(saveBadgeTimer);
    saveBadgeTimer = setTimeout(() => {
      saveIndicator.value = '';
    }, 1800);
  }, 350);
}

function loadVirtualFilesIntoEditor(nextFiles, nextActiveFile = 'lib.rs', nextBinaryAssets = null, nextExtensionApis = null) {
  const normalized = normalizeProjectFiles({ files: nextFiles });
  const targetFile = normalized[nextActiveFile] !== undefined
    ? nextActiveFile
    : (orderProjectFiles(normalized)[0] || 'lib.rs');
  files.value = normalized;
  activeFile.value = targetFile;
  activeTab.value = 'code';
  activeBinaryAsset.value = null;
  pendingDeleteFile.value = null;
  deletedUndo.value = null;
  clearTimeout(deletedUndoTimer);
  uploadedAssets.value = {};
  uploadedExtensions.value = {};
  assetInspectCache.value = {};
  playground?.clear_virtual_assets?.();
  playground?.clear_extension_apis?.();
  if (nextBinaryAssets && Object.keys(nextBinaryAssets).length) {
    if (playground && wasmModule) {
      hydrateUploadedAssetsFromBase64Map(nextBinaryAssets);
    } else {
      pendingBinaryAssetsMap.value = normalizeBinaryAssetsMap(nextBinaryAssets);
    }
  } else {
    pendingBinaryAssetsMap.value = {};
  }
  if (nextExtensionApis && Object.keys(nextExtensionApis).length) {
    if (playground && wasmModule) {
      hydrateUploadedExtensionsFromBase64Map(nextExtensionApis);
    } else {
      pendingExtensionApisMap.value = normalizeExtensionApisMap(nextExtensionApis);
    }
  } else {
    pendingExtensionApisMap.value = {};
    if (activeTab.value === 'mrapi' && activeExtensionPath.value === path) {
      activeExtensionPath.value = null;
      activeTab.value = 'code';
    }
    refreshActiveApiCatalog();
  }
  pinnedPreviewIdx.value = null;
  fileTreeOpen.value = isMultiFileMap(normalized)
    || Object.keys(uploadedAssets.value).length > 0
    || Object.keys(uploadedExtensions.value).length > 0;
  cmEditor?.resetFiles(targetFile, normalized[targetFile] ?? '');
}

function openStudioProject(proj) {
  if (!proj) return;
  presetPickerOpen.value = false;
  colorPicker.value = null;
  sharedBanner.value = false;
  activeProjectId.value = proj.id;
  if (proj.basePreset) activePreset.value = proj.basePreset;
  bundleTheme.value = proj.theme || 'minimal';
  loadVirtualFilesIntoEditor(normalizeProjectFiles(proj), 'lib.rs', proj.binaryAssets, proj.extensionApis);
  activeLine.value = 1;
  activePreviewIdx.value = 0;
  if (!(deviceFrame.value === 'live' && liveDeviceFrame.value)) {
    deviceFrame.value = 'free';
  }
  userResized.value = false;
  matrixMode.value = false;
  if (isStudio.value) saveLastStudioSession({ projectId: proj.id, presetId: activePreset.value, activeFile: activeFile.value });
  switchProjectRuntime();
}

function createProjectFromStarter(starter) {
  const num = studioProjects.value.length + 1;
  const label = zh.value ? `${starter.zh} ${num}` : `${starter.en} ${num}`;
  const res = createStudioProject({
    name: label,
    files: starter.files || { 'lib.rs': starter.code },
    theme: starter.theme,
    basePreset: null,
  });
  studioProjects.value = res.projects;
  openStudioProject(res.project);
}

function forkCurrentAsProject() {
  const baseName = activeProjectObj.value
    ? `${activeProjectObj.value.name} ${zh.value ? '副本' : 'Copy'}`
    : (zh.value ? `${currentPresetObj.value.zh}（副本）` : `${currentPresetObj.value.en} (Fork)`);
  const res = createStudioProject({
    name: baseName,
    files: { ...files.value },
    binaryAssets: serializeUploadedAssetsMap(),
    extensionApis: serializeUploadedExtensionsMap(),
    theme: bundleTheme.value,
    basePreset: activePreset.value,
  });
  studioProjects.value = res.projects;
  sharedBanner.value = false;
  openStudioProject(res.project);
}

function startRenameProject(proj, event) {
  event?.stopPropagation();
  renamingProjectId.value = proj.id;
  renameDraft.value = proj.name;
}

function commitRenameProject(proj) {
  const nextName = renameDraft.value.trim();
  renamingProjectId.value = null;
  if (!nextName || nextName === proj.name) return;
  studioProjects.value = updateStudioProject(proj.id, { name: nextName });
}

function cloneProjectItem(proj, event) {
  event?.stopPropagation();
  const res = duplicateStudioProject(proj.id, zh.value ? ' 副本' : ' Copy');
  studioProjects.value = res.projects;
  if (res.project) openStudioProject(res.project);
}

function removeProjectItem(proj, event) {
  event?.stopPropagation();
  studioProjects.value = deleteStudioProject(proj.id);
  if (activeProjectId.value === proj.id) {
    activeProjectId.value = null;
    selectPreset(currentPresetObj.value);
  }
}

function downloadSourceRs() {
  const filename = isMultiFile.value
    ? activeFile.value
    : `${(activeProjectObj.value?.name || activePreset.value || 'module')
      .toLowerCase()
      .replace(/[^a-z0-9_\-\u4e00-\u9fff]+/g, '_')
      .replace(/^_+|_+$/g, '') || 'module'}.rs`;
  const blob = new Blob([source.value], { type: 'text/plain;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

function hasDraggedFiles(e) {
  const types = e?.dataTransfer?.types;
  if (!types) return false;
  return Array.from(types).includes('Files');
}

function onEditorDragEnter(e) {
  if (isCompact.value) return;
  if (!hasDraggedFiles(e)) return;
  e.preventDefault();
  e.stopPropagation();
  dragDepth += 1;
  dragOverFile.value = true;
}

function onEditorDragOver(e) {
  if (isCompact.value) return;
  if (!hasDraggedFiles(e)) return;
  e.preventDefault();
  e.stopPropagation();
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
  dragOverFile.value = true;
}

function onEditorDragLeave(e) {
  if (isCompact.value) return;
  if (!dragOverFile.value) return;
  dragDepth = Math.max(0, dragDepth - 1);
  if (dragDepth === 0 || !e.currentTarget?.contains?.(e.relatedTarget)) {
    dragDepth = 0;
    dragOverFile.value = false;
  }
}

async function onEditorDrop(e) {
  if (isCompact.value) return;
  if (!hasDraggedFiles(e) && !(e.dataTransfer?.files?.length)) return;
  e.preventDefault();
  e.stopPropagation();
  dragDepth = 0;
  dragOverFile.value = false;
  const dropped = Array.from(e.dataTransfer?.files || []);
  if (!dropped.length) return;
  const mrapiFiles = [];
  const mediaFiles = [];
  const textFiles = [];
  const unsupportedFiles = [];
  for (const f of dropped) {
    const kind = classifyImportFile(f.name);
    if (kind === 'mrapi') mrapiFiles.push(f);
    else if (kind === 'text') textFiles.push(f);
    else if (kind === 'unsupported') unsupportedFiles.push(f);
    else mediaFiles.push(f);
  }
  for (const ef of mrapiFiles) {
    await importExtensionApiFile(ef);
  }
  for (const mf of mediaFiles) {
    await importMirxBinaryFile(mf);
  }
  if (unsupportedFiles.length) {
    const names = unsupportedFiles.map(f => f.name).join(', ');
    showStudioToast(
      zh.value
        ? `暂不支持导入该文件类型：${names}（支持 PNG/JPG/WebP/GIF/SVG/WAV/MP3/TTF/OTF/.mirx/.mrapi/.rs）`
        : `Unsupported file type: ${names} (supports PNG/JPG/WebP/GIF/SVG/WAV/MP3/TTF/OTF/.mirx/.mrapi/.rs)`,
      'err',
      4800,
    );
  }
  if (!textFiles.length) return;
  if (fileTreeOpen.value || isMultiFile.value || !isStudio.value) {
    let lastAdded = null;
    for (const tf of textFiles) {
      const text = await tf.text();
      if (!text.trim()) continue;
      const raw = (tf.name || 'module.rs').replace(/^.*[\\/]/, '').replace(/[^a-zA-Z0-9._-]/g, '_');
      const safe = raw === 'mirvm.toml' || raw.endsWith('.rs') ? raw : `${raw}.rs`;
      files.value = { ...files.value, [safe]: text };
      ensureModDeclInLibRs(safe);
      lastAdded = safe;
    }
    if (lastAdded) {
      fileTreeOpen.value = true;
      selectFile(lastAdded, { skipFollow: true });
      scheduleStudioPersist();
      compileNow();
      followPreviewForFile(lastAdded);
    }
    return;
  }
  const file = textFiles[0];
  const text = await file.text();
  if (!text.trim()) return;
  const cleanName = file.name.replace(/\.rs$/i, '') || 'Imported Sketch';
  const res = createStudioProject({ name: cleanName, code: text, theme: 'minimal' });
  studioProjects.value = res.projects;
  openStudioProject(res.project);
}

function parseJsonSafe(str, fallback) {
  try {
    return JSON.parse(str);
  } catch {
    return fallback;
  }
}

watch(files, () => {
  if (isStudio.value) liveLink.value.invalidateMirx();
}, { flush: 'sync' });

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
    syncPowerLevelFromPlayground();
    if (isStudio.value) liveLink.value.updateDrawing();
  } catch (err) {
    console.error('[mirvm-playground] tick error:', err);
    release();
    status.value = 'error';
  }
}

function release() {
  if (isStudio.value) liveLink.value.invalidateMirx();
  generation++;
  clearTimeout(autoCompileTimer);
  clearTimeout(hotReloadNoticeTimer);
  clearInterval(pollTimer);
  clearInterval(matrixTimer);
  if (rafId !== undefined) {
    cancelAnimationFrame(rafId);
    rafId = undefined;
  }
  if (playground) {
    playground.free();
    playground = undefined;
  }
  lastPaletteJson = '';
  lastModelTreeJson = '';
  lastModelStateJson = '';
}

function onVisibilityChange() {
  if (!document.hidden && playground && rafId === undefined) {
    draw();
  }
}

function syncLivePalette() {
  if (!playground || typeof playground.active_theme_palette_json !== 'function') return;
  const raw = playground.active_theme_palette_json();
  if (raw === lastPaletteJson) return;
  lastPaletteJson = raw;
  const parsed = parseJsonSafe(raw, null);
  if (parsed?.tokens) {
    livePalette.value = parsed;
    previewDark.value = Boolean(parsed.is_dark);
    cmEditor?.refreshSwatches?.();
  }
}

function pollRuntimeTelemetry() {
  if (!playground || status.value !== 'ready') return;
  syncLivePalette();
  frameStats.value = parseJsonSafe(playground.frame_stats_json(), frameStats.value);
  if (xrayEnabled.value || inspect3d.value || (drawerOpen.value && drawerTab.value === 'entity')) {
    xrayNodes.value = parseJsonSafe(playground.layout_tree_json(), []);
  }
  if (typeof playground.model_tree_json === 'function') {
    const rawTree = playground.model_tree_json();
    if (rawTree !== lastModelTreeJson) {
      lastModelTreeJson = rawTree;
      modelTree.value = parseJsonSafe(rawTree, { color_tokens: [], nodes: [] });
    }
  }
  const rawState = playground.model_state_json();
  if (rawState === lastModelStateJson) return;
  lastModelStateJson = rawState;
  const nextSlots = parseJsonSafe(rawState, []);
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

function syncMatrixLiveLoop() {
  clearInterval(matrixTimer);
  if (matrixMode.value && !paused.value) {
    matrixTimer = setInterval(() => {
      if (!document.hidden && matrixMode.value && !paused.value) {
        renderMatrixTiles();
      }
    }, 480);
  }
}

async function boot() {
  release();
  const current = generation;
  status.value = 'loading';
  try {
    const mod = await loadMirvmModule();
    wasmModule = mod;
    if (generation !== current || !canvas.value) return;
    formatSource.value = mod.MirvmPlayground.format_ui_macros;
    if (typeof mod.MirvmPlayground.api_catalog_json === 'function') {
      apiCatalog.value = parseJsonSafe(mod.MirvmPlayground.api_catalog_json(), null);
    }
    playground = new mod.MirvmPlayground(canvas.value, previewDark.value);
    localeZh.value = zh.value;
    playground.set_locale(localeZh.value);
    const initial = parseJsonSafe(playground.initial_report_json(), report.value);
    report.value = initial;
    activePreviewIdx.value = initial.active_preview ?? 0;
    const firstPrev = initial.previews?.[activePreviewIdx.value];
    if (firstPrev?.width && firstPrev?.height) {
      applyStageViewportSize(firstPrev.width, firstPrev.height);
    }
    if (liveDeviceFrame.value && isStudio.value) {
      setDeviceFrame('live');
    } else {
      syncSafeAreaToPlayground();
      syncRenderTargetToPlayground();
    }
    status.value = 'ready';

    pollTimer = setInterval(pollRuntimeTelemetry, 220);

    if (Object.keys(pendingBinaryAssetsMap.value).length) {
      hydrateUploadedAssetsFromBase64Map(pendingBinaryAssetsMap.value);
      pendingBinaryAssetsMap.value = {};
    }
    if (Object.keys(pendingExtensionApisMap.value).length) {
      hydrateUploadedExtensionsFromBase64Map(pendingExtensionApisMap.value);
      pendingExtensionApisMap.value = {};
    }

    const restoredFrame = deviceFrame.value;
    const hasUploadedOnBoot = Object.keys(uploadedAssets.value).length > 0
      || Object.keys(uploadedExtensions.value).length > 0;
    const defaultBootPreset = BASE_PRESETS[0];
    const useInitial = !hasUploadedOnBoot
      && activePreset.value === defaultBootPreset.id
      && filesEqual(files.value, presetFilesOf(defaultBootPreset));
    if (!useInitial) {
      if (typeof playground.prepare_project_switch === 'function') {
        playground.prepare_project_switch(isDark.value);
      }
      compileNow(false, true, false);
      if (report.value.previews?.length) {
        const fileItems = previewsByFile.value.get(activeFile.value);
        const startIdx = fileItems?.length ? fileItems[0].idx : 0;
        if (startIdx !== activePreviewIdx.value) {
          selectPreviewVariant(startIdx, { preservePrefs: true });
        } else {
          const p = report.value.previews[startIdx];
          syncStageSizeForPreview(p);
          syncLivePalette();
        }
      }
    } else {
      if (initial.previews?.length) {
        selectPreviewVariant(activePreviewIdx.value, { preservePrefs: true });
      } else {
        draw();
        pollRuntimeTelemetry();
      }
    }

    // Re-apply user's persisted preview theme / theme ID & device frame after initial mount
    if (!isCompact.value) {
      const activePrev = report.value.previews?.[activePreviewIdx.value];
      if (savedThemeId.value && typeof playground.select_theme_id === 'function' && playground.select_theme_id(savedThemeId.value)) {
        syncLivePalette();
      } else if (!activePrev?.theme && (savedPreviewTheme.value === 'dark' || savedPreviewTheme.value === 'light')) {
        const wantDark = savedPreviewTheme.value === 'dark';
        previewDark.value = wantDark;
        playground.set_dark(wantDark);
        syncLivePalette();
      }
      if (liveDeviceFrame.value && isStudio.value) {
        setDeviceFrame('live');
      } else if (restoredFrame && restoredFrame !== 'free') {
        setDeviceFrame(restoredFrame);
      }
      if (rafId === undefined) draw();
    }
    if (isStudio.value && playground && report.value.ok) {
      liveLink.value.pushMirx(playground.download_mirx(), {
        token: liveModuleToken.value,
        checkDevice: wasmModule.MirvmPlayground.check_device_json,
        drawingSince: revision => playground.drawing_features_since(revision),
        previewIdx: activePreviewIdx.value,
        dark: previewDark.value,
        themeId: savedThemeId.value || 'studio',
      });
    }
  } catch (err) {
    if (generation !== current) return;
    console.warn('[mirvm-playground] wasm bundle unavailable:', err);
    status.value = 'unavailable';
  }
}

function compileNow(forceDevice = false, restart = false, syncDevice = !restart) {
  if (!playground) return;
  clearTimeout(autoCompileTimer);
  if (isStudio.value && syncDevice) liveLink.value.invalidateMirx();
  const raw = restart || isMultiFile.value
    ? playground.compile_and_reload_project(JSON.stringify(files.value), bundleTheme.value, restart)
    : playground.compile_and_reload(primarySourceOf(files.value), bundleTheme.value);
  const next = parseJsonSafe(
    raw,
    { ...report.value, ok: false, error: 'Invalid compile report JSON' },
  );
  report.value = next;
  if (restart) {
    lastPaletteJson = '';
    lastModelTreeJson = '';
    lastModelStateJson = '';
  }
  if (next.ok) {
    faultMode.value = false;
    const prevIdx = activePreviewIdx.value;
    if (next.active_preview != null) {
      activePreviewIdx.value = next.active_preview;
    }
    if (pinnedPreviewIdx.value != null && !next.previews?.[pinnedPreviewIdx.value]) {
      pinnedPreviewIdx.value = null;
    }
    if (
      activePreviewIdx.value !== prevIdx
      && !userResized.value
      && deviceFrame.value === 'free'
    ) {
      const p = next.previews?.[activePreviewIdx.value];
      if (p?.width && p?.height) {
        applyStageViewportSize(p.width, p.height);
      }
    }
    if (restart) {
      clearTimeout(hotReloadNoticeTimer);
      hotReloadNotice.value = null;
    } else if (next.is_reload) {
      reloadCount.value += 1;
      const modelCount = next.models?.length || modelSlots.value.length || 0;
      hotReloadNotice.value = { models: modelCount, seq: reloadCount.value };
      clearTimeout(hotReloadNoticeTimer);
      hotReloadNoticeTimer = setTimeout(() => {
        hotReloadNotice.value = null;
      }, 2200);
    }
    if (activePreset.value === 'counter' && (allRsSource.value.includes('add(10)') || (next.previews?.length || 0) >= 4)) {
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
  if (isStudio.value && syncDevice && next.ok && playground) {
    liveLink.value.pushMirx(playground.download_mirx(), {
      token: liveModuleToken.value,
      checkDevice: wasmModule.MirvmPlayground.check_device_json,
      drawingSince: revision => playground.drawing_features_since(revision),
      previewIdx: activePreviewIdx.value,
      dark: previewDark.value,
      themeId: savedThemeId.value || 'studio',
      force: forceDevice === true,
    });
  }
  if (rafId === undefined) draw();
}

function syncStageSizeForPreview(preview) {
  if (deviceFrame.value !== 'free') {
    const f = deviceFrame.value === 'live' ? liveDeviceFrame.value : DEVICE_FRAMES[deviceFrame.value];
    if (f) {
      applyStageViewportSize(f.w, f.h);
      syncSafeAreaToPlayground();
      return;
    }
  }
  if (preview?.width && preview?.height) {
    applyStageViewportSize(preview.width, preview.height);
  } else {
    applyStageViewportSize(null, null);
  }
  syncSafeAreaToPlayground();
}

function switchProjectRuntime() {
  if (!playground) {
    faultMode.value = false;
    return;
  }
  savedThemeId.value = null;
  lastPaletteJson = '';
  lastModelTreeJson = '';
  lastModelStateJson = '';
  if (typeof playground.prepare_project_switch === 'function') {
    playground.prepare_project_switch(isDark.value);
  }
  compileNow(false, true, true);
  if (report.value.ok && report.value.previews?.length) {
    const fileItems = previewsByFile.value.get(activeFile.value);
    const startIdx = fileItems?.length ? fileItems[0].idx : 0;
    if (startIdx !== activePreviewIdx.value) {
      selectPreviewVariant(startIdx, { preservePrefs: true });
    } else {
      const p = report.value.previews[startIdx];
      syncStageSizeForPreview(p);
      if (p?.locale) {
        localeZh.value = p.locale.toLowerCase().startsWith('zh');
      }
      syncLivePalette();
      if (rafId === undefined) draw();
    }
  } else {
    syncLivePalette();
    syncStageSizeForPreview(null);
  }
}

function selectPreviewVariant(idx, opts = {}) {
  activePreviewIdx.value = idx;
  if (!opts.preservePrefs && !(deviceFrame.value === 'live' && liveDeviceFrame.value)) {
    deviceFrame.value = 'free';
  }
  userResized.value = false;
  if (playground && playground.select_preview(idx)) {
    const p = report.value.previews?.[idx];
    syncStageSizeForPreview(p);
    if (p?.locale) {
      localeZh.value = p.locale.toLowerCase().startsWith('zh');
    }
    lastPaletteJson = '';
    syncLivePalette();
    if (isStudio.value) liveLink.value.selectPreview(idx);
    pollRuntimeTelemetry();
    if (rafId === undefined) draw();
  }
}

function setPreviewTheme(dark) {
  previewDark.value = dark;
  const themeVal = previewDark.value ? 'dark' : 'light';
  savedPreviewTheme.value = themeVal;
  savedThemeId.value = null;
  if (!isCompact.value) {
    saveStudioPrefs({ previewTheme: themeVal, themeId: null });
  }
  if (playground) {
    playground.set_dark(previewDark.value);
    if (isStudio.value) liveLink.value.setTheme(previewDark.value, 'studio');
    syncLivePalette();
    if (matrixMode.value) renderMatrixTiles();
    if (rafId === undefined) draw();
  }
}

function swapModuleVariant(variant) {
  if (!variant || activeSwapVariantId.value === variant.id) return;
  activeSwapVariantId.value = variant.id;
  bundleTheme.value = variant.theme || currentPresetObj.value.theme;
  const nextFiles = { ...files.value, 'lib.rs': variant.code };
  files.value = nextFiles;
  activeBinaryAsset.value = null;
  activeTab.value = 'code';
  if (activeFile.value !== 'lib.rs') {
    activeFile.value = 'lib.rs';
    cmEditor?.switchFile('lib.rs', variant.code);
  } else {
    cmEditor?.setValue(variant.code);
  }
  scheduleStudioPersist();
  compileNow();
  if (activePreset.value === 'telemetry' && variant.id === 'v2') {
    const rpmField = modelSlots.value
      .flatMap(s => s.fields || [])
      .find(f => f.name === 'rpm');
    if (rpmField && Number(rpmField.value) >= 6000) {
      challengeDone.value.add('telemetry');
    }
  }
}

function selectPreset(preset) {
  presetPickerOpen.value = false;
  colorPicker.value = null;
  sharedBanner.value = false;
  activeProjectId.value = null;
  activePreset.value = preset.id;
  activeSwapVariantId.value = preset.swapVariants?.[0]?.id || 'v1';
  bundleTheme.value = preset.theme;
  const savedDraft = isStudio.value ? presetDrafts.value?.[preset.id] : null;
  const nextFiles = savedDraft ? normalizeProjectFiles(savedDraft) : presetFilesOf(preset);
  loadVirtualFilesIntoEditor(nextFiles, 'lib.rs', savedDraft?.binaryAssets, savedDraft?.extensionApis);
  if (preset.swapVariants?.length) {
    const matchedVar = preset.swapVariants.find(v => v.code === nextFiles['lib.rs']);
    if (matchedVar) {
      activeSwapVariantId.value = matchedVar.id;
      bundleTheme.value = matchedVar.theme;
    }
  }
  activeLine.value = 1;
  activePreviewIdx.value = 0;
  if (!(deviceFrame.value === 'live' && liveDeviceFrame.value)) {
    deviceFrame.value = 'free';
  }
  userResized.value = false;
  matrixMode.value = false;
  if (isStudio.value) saveLastStudioSession({ projectId: null, presetId: preset.id, activeFile: activeFile.value });
  switchProjectRuntime();
}

function resetPresetSource() {
  if (isStudio.value && !activeProjectId.value) {
    presetDrafts.value = clearPresetDraft(activePreset.value);
  }
  activeSwapVariantId.value = currentPresetObj.value.swapVariants?.[0]?.id || 'v1';
  bundleTheme.value = currentPresetObj.value.theme;
  loadVirtualFilesIntoEditor(presetFilesOf(currentPresetObj.value), activeFile.value);
  switchProjectRuntime();
}

function setDeviceFrame(id) {
  const f = id === 'live' ? liveDeviceFrame.value : DEVICE_FRAMES[id];
  if (!f) {
    deviceFrame.value = 'free';
    displayRotation.value = 0;
    renderModeOverride.value = false;
    userResized.value = false;
    applyStageViewportSize(null, null);
    playground?.set_display_rotation?.(0);
    syncSafeAreaToPlayground();
    syncRenderTargetToPlayground();
    return;
  }
  deviceFrame.value = id;
  if (id === 'live') {
    renderModeOverride.value = false;
    displayRotation.value = Number(f.rotation) || 0;
  } else {
    displayRotation.value = 0;
  }
  userResized.value = false;
  applyStageViewportSize(f.w, f.h);
  playground?.set_display_rotation?.(displayRotation.value);
  syncSafeAreaToPlayground();
  syncRenderTargetToPlayground();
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

watch([effectiveRenderMode, effectiveScaleQ8], () => {
  syncRenderTargetToPlayground();
  nextTick(() => {
    if (playground && rafId === undefined) draw();
  });
});

watch(liveDeviceFrame, (next, prev) => {
  if (!isStudio.value) return;
  if (next) {
    // Auto-switch Studio preview to the connected hardware's display spec and shell,
    // while still letting the user switch back to Free or any preset anytime.
    const specChanged = !prev
      || next.w !== prev.w
      || next.h !== prev.h
      || next.scale !== prev.scale
      || next.colorFormat !== prev.colorFormat
      || next.rotation !== prev.rotation
      || next.screen !== prev.screen
      || JSON.stringify(next.safeInsets) !== JSON.stringify(prev.safeInsets);
    if (!prev || (deviceFrame.value === 'live' && specChanged)) {
      renderModeOverride.value = false;
      setDeviceFrame('live');
    }
  } else if (deviceFrame.value === 'live') {
    renderModeOverride.value = false;
    setDeviceFrame('free');
  }
});

function toggleXray() {
  xrayEnabled.value = !xrayEnabled.value;
  if (xrayEnabled.value) {
    inspect3d.value = false;
    matrixMode.value = false;
    syncMatrixLiveLoop();
    pollRuntimeTelemetry();
  }
  xrayHovered.value = null;
}

function toggleInspect3D() {
  inspect3d.value = !inspect3d.value;
  if (inspect3d.value) {
    xrayEnabled.value = false;
    matrixMode.value = false;
    syncMatrixLiveLoop();
    syncStageCanvasSize();
    pollRuntimeTelemetry();
  }
}

function onXrayMove(event) {
  if (!xrayEnabled.value || !canvas.value || !xrayNodes.value.length) return;
  const point = canvasPoint(canvas.value, event.clientX, event.clientY);
  if (!point) return;
  const { x, y } = point;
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

function jumpToInspectedNode(node) {
  if (!node) return;
  const loc = findSourceLocationForWidget(files.value, node, xrayNodes.value, activeFile.value);
  if (loc) {
    selectFile(loc.file, { skipFollow: true });
    nextTick(() => cmEditor?.jumpToLine(loc.line, 1));
    if (activePreset.value === 'ecs') {
      challengeDone.value.add('ecs');
    }
  }
}

function selectInspectedNode(node, openDrawer = true) {
  if (!node) return;
  selectedEntityId.value = node.entity;
  if (openDrawer) {
    drawerTab.value = 'entity';
    drawerOpen.value = true;
  }
  jumpToInspectedNode(node);
}

function selectEntityFromTree(entityId) {
  selectedEntityId.value = entityId;
}

function onXrayClick() {
  selectInspectedNode(xrayHovered.value, true);
}

const xraySelectedNode = computed(() => {
  if (selectedEntityId.value == null) return null;
  return xrayNodes.value.find(n => n.entity === selectedEntityId.value) || null;
});

function pushLiveXrayState(force = false) {
  if (!isStudio.value) return;
  liveLink.value.syncXray(
    {
      enabled: xrayEnabled.value || inspect3d.value,
      nodes: xrayNodes.value,
      hovered: xrayHovered.value,
      selected: xraySelectedNode.value,
      canvasW: canvas.value?.clientWidth || stageCanvasSize.value.w,
      canvasH: canvas.value?.clientHeight || stageCanvasSize.value.h,
    },
    force,
  );
}

watch(
  [
    xrayEnabled,
    inspect3d,
    xrayHovered,
    xraySelectedNode,
    xrayNodes,
    () => liveLink.value.syncEnabled.value,
    () => liveLink.value.connected.value,
  ],
  () => pushLiveXrayState(false),
);

let livePointerDown = false;
let livePostClickSyncTimer = 0;
let livePointerMoveTimer = 0;
let livePendingMove = null;
let liveLastMoveSentMs = 0;
const LIVE_POINTER_MOVE_INTERVAL_MS = 33;

function flushPendingLivePointerMove() {
  clearTimeout(livePointerMoveTimer);
  livePointerMoveTimer = 0;
  const pending = livePendingMove;
  livePendingMove = null;
  if (!pending || !canvas.value) return;
  liveLastMoveSentMs = performance.now();
  liveLink.value.sendPointer('move', pending.x, pending.y, canvas.value, xrayNodes.value);
}

function syncPowerLevelFromPlayground() {
  if (!playground || typeof playground.power_level !== 'function') return;
  const current = Math.max(0, Math.min(3, Number(playground.power_level()) || 0));
  if (current !== previewPowerLevel.value) {
    previewPowerLevel.value = current;
  }
}

function onCanvasLivePointerDown(ev) {
  if (ev.isTrusted && ev.pointerType === 'mouse') playground?.notify_host_interaction();
  canvas.value?.focus();
  if (previewPowerLevel.value !== 0) {
    queueMicrotask(syncPowerLevelFromPlayground);
  }
  if (!isStudio.value || xrayEnabled.value || !canvas.value) return;
  livePointerDown = true;
  clearTimeout(livePointerMoveTimer);
  livePointerMoveTimer = 0;
  livePendingMove = null;
  liveLastMoveSentMs = performance.now();
  liveLink.value.sendPointer('down', ev.clientX, ev.clientY, canvas.value, xrayNodes.value);
}
function onCanvasLivePointerMove(ev) {
  if (!livePointerDown || xrayEnabled.value || !canvas.value) return;
  const now = performance.now();
  const elapsed = now - liveLastMoveSentMs;
  if (elapsed >= LIVE_POINTER_MOVE_INTERVAL_MS && !livePointerMoveTimer) {
    liveLastMoveSentMs = now;
    liveLink.value.sendPointer('move', ev.clientX, ev.clientY, canvas.value, xrayNodes.value);
    return;
  }
  livePendingMove = { x: ev.clientX, y: ev.clientY };
  if (!livePointerMoveTimer) {
    livePointerMoveTimer = setTimeout(
      flushPendingLivePointerMove,
      Math.max(8, LIVE_POINTER_MOVE_INTERVAL_MS - elapsed),
    );
  }
}
function onCanvasLivePointerUp(ev) {
  if (ev.isTrusted && ev.type === 'pointerup' && ev.pointerType !== 'mouse') playground?.notify_host_interaction();
  if (!livePointerDown || !canvas.value) return;
  livePointerDown = false;
  flushPendingLivePointerMove();
  liveLink.value.sendPointer('up', ev.clientX, ev.clientY, canvas.value, xrayNodes.value);
  clearTimeout(livePostClickSyncTimer);
  livePostClickSyncTimer = setTimeout(() => {
    const link = liveLink.value;
    if (!playground || !link.connected.value || !link.syncEnabled.value) return;
    const prev = new Map(prevFieldVals.value);
    pollRuntimeTelemetry();
    for (const slot of modelSlots.value) {
      for (const field of slot.fields || []) {
        const key = `${slot.slot}:${field.index}`;
        const k = String(field.kind || '').toLowerCase();
        const mirrorable = (
          k === 'bool'
          || k === 'i8' || k === 'i16' || k === 'i32' || k === 'isize'
          || k === 'u8' || k === 'u16' || k === 'u32' || k === 'usize'
          || k === 'fixed' || k === 'f32' || k === 'string' || k === 'color' || k === 'enum'
        );
        if (prev.get(key) !== field.value && mirrorable) {
          link.setModelField(slot.slot, field.index, field.value, field.kind);
        }
      }
    }
  }, 45);
}

function toggleLiveSync() {
  const link = liveLink.value;
  link.syncEnabled.value = !link.syncEnabled.value;
  if (link.syncEnabled.value && playground && report.value.ok) {
    link.resumeMirx();
    pushLiveXrayState(true);
  }
}

function visibleCompCount(node) {
  if (!node?.components?.length) return 0;
  return node.components.filter(c => !c.internal).length;
}

function togglePaused() {
  paused.value = !paused.value;
  playground?.set_paused(paused.value);
  if (isStudio.value) liveLink.value.setPlayback(paused.value, timeScale.value);
  syncMatrixLiveLoop();
}

function setSpeed(scale) {
  timeScale.value = scale;
  paused.value = false;
  playground?.set_paused(false);
  playground?.set_time_scale(scale);
  if (isStudio.value) liveLink.value.setPlayback(false, scale);
  syncMatrixLiveLoop();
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

/* Type-aware Live Model Tree Edit Dispatcher */
function onModelTreeEdit(ev) {
  if (!playground || !ev) return;
  const ok = typeof playground.edit_model === 'function'
    ? playground.edit_model(ev.slot, ev.generation ?? -1, ev.path, ev.opKind, String(ev.rawValue ?? ''))
    : false;
  if (ok) {
    if (isStudio.value && ev.topLevelWire) {
      liveLink.value.setModelField(
        ev.slot,
        ev.topLevelWire.slotOffset,
        String(ev.topLevelWire.raw),
        ev.topLevelWire.kind,
      );
    }
    pollRuntimeTelemetry();
    if (matrixMode.value) renderMatrixTiles();
    if (rafId === undefined) draw();
  }
}

/* Resizable Runtime Inspector (vertical in bottom drawer, horizontal when docked right in Studio!) */
function grabDrawerResizer(event) {
  if (event.button !== 0) return;
  if (!drawerOpen.value) drawerOpen.value = true;
  drawerPointer = event.pointerId;
  drawerStartY = event.clientY;
  drawerStartH = drawerHeight.value;
  drawerStartX = event.clientX;
  drawerStartW = inspectorWidth.value;
  drawerResizing.value = true;
  event.currentTarget.setPointerCapture(drawerPointer);
}

function moveDrawerResizer(event) {
  if (drawerPointer !== event.pointerId) return;
  if (isDockedRight.value) {
    const maxW = Math.max(280, Math.round((stagePane.value?.clientWidth || 720) * 0.62));
    const next = drawerStartW + (drawerStartX - event.clientX);
    inspectorWidth.value = Math.max(240, Math.min(maxW, Math.round(next)));
    return;
  }
  const maxH = Math.max(180, Math.round((stagePane.value?.clientHeight || 520) * 0.72));
  const next = drawerStartH + (drawerStartY - event.clientY);
  drawerHeight.value = Math.max(96, Math.min(maxH, Math.round(next)));
}

function endDrawerResizer(event) {
  if (drawerPointer !== event.pointerId) return;
  drawerPointer = undefined;
  drawerResizing.value = false;
}

function resetDrawerHeight() {
  if (isDockedRight.value) {
    inspectorWidth.value = 340;
  } else {
    drawerHeight.value = 210;
  }
}

function toggleMatrixMode() {
  matrixMode.value = !matrixMode.value;
  if (matrixMode.value) {
    inspect3d.value = false;
    xrayEnabled.value = false;
    renderMatrixTiles();
  }
  syncMatrixLiveLoop();
}

function downloadMirxBundle() {
  if (!playground) return;
  const bytes = playground.download_mirx();
  if (!bytes?.length) return;
  const stem = (activeProjectObj.value?.name || activePreset.value || 'module')
    .toLowerCase()
    .replace(/[^a-z0-9_\-\u4e00-\u9fff]+/g, '_')
    .replace(/^_+|_+$/g, '') || 'module';
  const blob = new Blob([bytes], { type: 'application/octet-stream' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `${stem}.mirx`;
  a.click();
  URL.revokeObjectURL(url);
}

async function copyShareLink() {
  const payload = isMultiFile.value
    ? { preset: activePreset.value, files: files.value, activeFile: activeFile.value }
    : { preset: activePreset.value, code: primarySourceOf(files.value) };
  const hash = encodeShareHash(payload);
  const targetPath = isStudio.value ? window.location.pathname : withBase('/playground/');
  const url = `${window.location.origin}${targetPath}#${hash}`;
  try {
    if (isStudio.value) {
      window.history.replaceState(null, '', `#${hash}`);
    }
    await navigator.clipboard?.writeText(url);
    shareToast.value = zh.value ? '已复制 Studio 链接' : 'Studio URL copied';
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
  const meta = liveTokenMetaMap.value.get(tokenName);
  const next = meta?.custom ? `ColorToken::custom("${tokenName}")` : `ColorToken::${tokenName}`;
  const nextHex = liveTokenHexMap.value.get(tokenName) || colorPicker.value.color;
  cmEditor.replaceRange(colorPicker.value.from, colorPicker.value.to, next);
  colorPicker.value = {
    ...colorPicker.value,
    to: colorPicker.value.from + next.length,
    rawText: next,
    tokenName,
    color: nextHex,
    isToken: true,
  };
  // Compile immediately so switching ColorToken updates the canvas without lag
  compileNow();
}

function applyPickedColor({ rust, hex }) {
  if (!colorPicker.value || !cmEditor) return;
  cmEditor.replaceRange(colorPicker.value.from, colorPicker.value.to, rust);
  colorPicker.value = {
    ...colorPicker.value,
    to: colorPicker.value.from + rust.length,
    rawText: rust,
    color: hex,
    isToken: false,
  };
  scheduleAutoCompile(65);
}

function applyOverrideThemeToken({ name, rgba, hex }) {
  if (!playground || !name) return;
  if (typeof playground.set_theme_token === 'function') {
    const a = rgba.a ?? 255;
    playground.set_theme_token(name, rgba.r, rgba.g, rgba.b, a);
    if (isStudio.value) liveLink.value.setColorToken(name, rgba.r, rgba.g, rgba.b, a);
    syncLivePalette();
    if (colorPicker.value && colorPicker.value.tokenName === name) {
      colorPicker.value = { ...colorPicker.value, color: hex };
    }
    if (matrixMode.value) renderMatrixTiles();
    if (rafId === undefined) draw();
  }
}

function openThemeTokenPicker(tok, event) {
  const rect = event.currentTarget.getBoundingClientRect();
  colorPicker.value = {
    color: tok.hex || '#6f82ff',
    rawText: tok.custom ? `ColorToken::custom("${tok.name}")` : `ColorToken::${tok.name}`,
    isToken: true,
    tokenName: tok.name,
    initialTarget: 'theme',
    allowTargetSwitch: false,
    from: 0,
    to: 0,
    top: Math.max(12, Math.min(window.innerHeight - 404, rect.top - 360)),
    left: Math.min(window.innerWidth - 282, Math.max(12, rect.left)),
  };
}

function injectCustomThemeToken() {
  const clean = customTokenDraft.value.trim().replace(/^ColorToken::custom\("?|"?\)$/g, '');
  if (!clean || !playground) return;
  customTokenDraft.value = '';
  playground.set_theme_token(clean, 111, 130, 255, 255);
  if (isStudio.value) liveLink.value.setColorToken(clean, 111, 130, 255, 255);
  syncLivePalette();
  if (rafId === undefined) draw();
}

function selectThemeById(themeId) {
  if (!playground || typeof playground.select_theme_id !== 'function') return;
  if (playground.select_theme_id(themeId)) {
    syncLivePalette();
    if (isStudio.value) liveLink.value.setTheme(previewDark.value, themeId);
    savedThemeId.value = themeId;
    savedPreviewTheme.value = previewDark.value ? 'dark' : 'light';
    if (!isCompact.value) {
      saveStudioPrefs({ themeId, previewTheme: savedPreviewTheme.value });
    }
    if (colorPicker.value?.tokenName) {
      const nextHex = liveTokenHexMap.value.get(colorPicker.value.tokenName);
      if (nextHex) {
        colorPicker.value = { ...colorPicker.value, color: nextHex };
      }
    }
    if (matrixMode.value) renderMatrixTiles();
    if (rafId === undefined) draw();
  }
}

function resetThemeTokens() {
  if (!playground || typeof playground.reset_theme_tokens !== 'function') return;
  playground.reset_theme_tokens();
  if (isStudio.value) liveLink.value.resetColorTokens();
  syncLivePalette();
  if (colorPicker.value?.tokenName) {
    const restored = liveTokenHexMap.value.get(colorPicker.value.tokenName);
    if (restored) {
      colorPicker.value = { ...colorPicker.value, color: restored };
    }
  }
  if (rafId === undefined) draw();
}

async function copyThemeOverridesRust() {
  const overridden = activeColorTokens.value.filter(t => t.overridden);
  const lines = [
    `let mut theme = Theme::${previewDark.value ? 'dark' : 'light'}();`,
    ...overridden.map(t => {
      const expr = t.a < 255
        ? `Color::rgba(${t.r}, ${t.g}, ${t.b}, ${t.a})`
        : `Color::rgb(${t.r}, ${t.g}, ${t.b})`;
      return t.custom
        ? `theme.set_custom("${t.name}", ${expr});`
        : `theme.set(ColorToken::${t.name}, ${expr});`;
    }),
  ];
  try {
    await navigator.clipboard?.writeText(lines.join('\n'));
    themeCodeCopied.value = true;
    setTimeout(() => { themeCodeCopied.value = false; }, 1600);
  } catch {
    themeCodeCopied.value = false;
  }
}

function onCanvasKeydown(e) {
  if (e.isTrusted && !e.repeat) playground?.notify_host_interaction();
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
  if (d?.file && files.value[d.file] !== undefined) {
    selectFile(d.file, { skipFollow: true });
  } else {
    activeTab.value = 'code';
  }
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
  if (pendingDeleteFile.value && !e.target?.closest?.('.mv-tree-confirm')) {
    pendingDeleteFile.value = null;
  }
  if (pinMenuOpen.value && !e.target?.closest?.('.mv-pin-wrap')) {
    pinMenuOpen.value = false;
  }
  if (colorPicker.value) {
    const insideColor = e.target?.closest?.('.mv-color-popover')
      || e.target?.closest?.('.cm-mv-swatch')
      || e.target?.closest?.('.mv-tok-card');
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
    if (pinMenuOpen.value) {
      pinMenuOpen.value = false;
      return;
    }
    if (pendingDeleteFile.value) {
      pendingDeleteFile.value = null;
      return;
    }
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
  if (!prefsHydrated.value) return;
  setPreviewTheme(dark);
});

function persistLayoutPrefs(debounced = false) {
  if (!prefsHydrated.value || isCompact.value) return;
  const write = () => {
    const patch = {
      autoReload: autoReload.value,
      deviceFrame: deviceFrame.value,
      renderMode: manualRenderMode.value,
    };
    if (isStudio.value) {
      patch.studioDock = studioDock.value;
      patch.drawerOpen = drawerOpen.value;
      patch.drawerTab = drawerTab.value;
      patch.split = split.value;
      patch.inspectorWidth = inspectorWidth.value;
      patch.drawerHeight = drawerHeight.value;
      patch.fileTreeWidth = fileTreeWidth.value;
    }
    saveStudioPrefs(patch);
  };
  if (debounced) {
    clearTimeout(prefsSaveTimer);
    prefsSaveTimer = setTimeout(write, 120);
  } else {
    clearTimeout(prefsSaveTimer);
    write();
  }
}

watch([studioDock, drawerOpen, drawerTab, autoReload, deviceFrame, manualRenderMode], () => {
  persistLayoutPrefs(false);
});

watch([split, inspectorWidth, drawerHeight, fileTreeWidth], () => {
  persistLayoutPrefs(true);
});

watch(zh, isZh => {
  localeZh.value = isZh;
  if (playground) {
    playground.set_locale(isZh);
    if (isStudio.value) liveLink.value.setLocale(isZh ? 'zh-CN' : 'en-US');
    if (rafId === undefined) draw();
  }
});

function onWindowResize() {
  viewportWide.value = window.innerWidth >= 1120;
}

function triggerBootOnce() {
  if (booted) return;
  booted = true;
  boot();
}

let unsubLiveModelDelta = null;
const pendingLiveDeltas = new Map();
let liveDeltaFlushId = 0;
let liveDeltaFlushViaTimeout = false;

function cancelLiveModelDeltaFlush() {
  pendingLiveDeltas.clear();
  if (liveDeltaFlushId) {
    if (liveDeltaFlushViaTimeout) clearTimeout(liveDeltaFlushId);
    else cancelAnimationFrame(liveDeltaFlushId);
    liveDeltaFlushId = 0;
  }
}

function flushLiveModelDeltas() {
  liveDeltaFlushId = 0;
  if (!pendingLiveDeltas.size) return;
  if (!playground || !liveLink.value.syncEnabled.value) {
    pendingLiveDeltas.clear();
    return;
  }
  const batch = Array.from(pendingLiveDeltas.values());
  pendingLiveDeltas.clear();
  if (typeof playground.set_model_fields_batch === 'function' && batch.length > 1) {
    const slots = new Uint32Array(batch.length);
    const fieldIndices = new Uint16Array(batch.length);
    const values = new Array(batch.length);
    for (let i = 0; i < batch.length; i++) {
      slots[i] = batch[i].slot;
      fieldIndices[i] = batch[i].field_idx;
      values[i] = String(batch[i].value);
    }
    playground.set_model_fields_batch(slots, fieldIndices, values);
  } else {
    for (const delta of batch) {
      playground.set_model_field(delta.slot, delta.field_idx, String(delta.value));
    }
  }
  if (rafId === undefined && !document.hidden) draw();
}

onMounted(() => {
  mounted.value = true;
  if (isStudio.value) {
    liveLink.value.init();
    unsubLiveModelDelta = liveLink.value.onModelDelta((delta) => {
      if (!playground || !liveLink.value.syncEnabled.value) return;
      if (typeof delta?.slot !== 'number' || typeof delta?.field_idx !== 'number') return;
      pendingLiveDeltas.set(`${delta.slot}:${delta.field_idx}`, delta);
      if (!liveDeltaFlushId) {
        if (typeof requestAnimationFrame === 'function' && !document.hidden) {
          liveDeltaFlushViaTimeout = false;
          liveDeltaFlushId = requestAnimationFrame(flushLiveModelDeltas);
        } else {
          liveDeltaFlushViaTimeout = true;
          liveDeltaFlushId = setTimeout(flushLiveModelDeltas, 100);
        }
      }
    });
    studioProjects.value = loadStudioProjects();
    presetDrafts.value = loadPresetDrafts();
  }
  localeZh.value = zh.value;
  viewportWide.value = window.innerWidth >= 1120;

  const params = new URLSearchParams(window.location.search);
  const queryPreset = params.get('preset');
  const queryTab = params.get('tab');
  const shared = !isCompact.value ? decodeShareHash(window.location.hash) : null;

  if (shared) {
    const matched = PRESETS.find(p => p.id === shared.preset);
    if (matched) {
      activePreset.value = matched.id;
      bundleTheme.value = matched.theme;
    }
    const nextFiles = normalizeProjectFiles(shared);
    files.value = nextFiles;
    activeFile.value = (shared.activeFile && nextFiles[shared.activeFile] !== undefined)
      ? shared.activeFile
      : (orderProjectFiles(nextFiles)[0] || 'lib.rs');
    fileTreeOpen.value = isMultiFileMap(nextFiles);
    if (isStudio.value) sharedBanner.value = true;
  } else if (queryPreset && !isCompact.value) {
    const resolvedId = queryPreset === 'track' ? 'telemetry' : queryPreset;
    const matched = PRESETS.find(p => p.id === resolvedId);
    if (matched) {
      activePreset.value = matched.id;
      if (queryPreset === 'track' && matched.swapVariants?.[1]) {
        const v2 = matched.swapVariants[1];
        activeSwapVariantId.value = v2.id;
        bundleTheme.value = v2.theme;
        files.value = { 'lib.rs': v2.code };
        pendingBinaryAssetsMap.value = {};
        pendingExtensionApisMap.value = {};
      } else {
        activeSwapVariantId.value = matched.swapVariants?.[0]?.id || 'v1';
        bundleTheme.value = matched.theme;
        const draft = isStudio.value ? presetDrafts.value?.[matched.id] : null;
        files.value = draft ? normalizeProjectFiles(draft) : presetFilesOf(matched);
        pendingBinaryAssetsMap.value = draft ? normalizeBinaryAssetsMap(draft.binaryAssets) : {};
        pendingExtensionApisMap.value = draft ? normalizeExtensionApisMap(draft.extensionApis) : {};
        if (matched.swapVariants?.length) {
          const matchedVar = matched.swapVariants.find(v => v.code === files.value['lib.rs']);
          if (matchedVar) {
            activeSwapVariantId.value = matchedVar.id;
            bundleTheme.value = matchedVar.theme;
          }
        }
      }
      activeFile.value = orderProjectFiles(files.value)[0] || 'lib.rs';
      fileTreeOpen.value = isMultiFileMap(files.value)
        || Object.keys(pendingBinaryAssetsMap.value).length > 0
        || Object.keys(pendingExtensionApisMap.value).length > 0;
    }
  } else if (isStudio.value) {
    const last = loadLastStudioSession();
    if (last?.projectId) {
      const proj = studioProjects.value.find(p => p.id === last.projectId);
      if (proj) {
        activeProjectId.value = proj.id;
        bundleTheme.value = proj.theme || 'minimal';
        if (proj.basePreset) activePreset.value = proj.basePreset;
        files.value = normalizeProjectFiles(proj);
        pendingBinaryAssetsMap.value = normalizeBinaryAssetsMap(proj.binaryAssets);
        pendingExtensionApisMap.value = normalizeExtensionApisMap(proj.extensionApis);
        activeFile.value = (last.activeFile && files.value[last.activeFile] !== undefined)
          ? last.activeFile
          : (orderProjectFiles(files.value)[0] || 'lib.rs');
        fileTreeOpen.value = isMultiFileMap(files.value)
          || Object.keys(pendingBinaryAssetsMap.value).length > 0
          || Object.keys(pendingExtensionApisMap.value).length > 0;
      }
    } else if (last?.presetId) {
      const resolvedId = last.presetId === 'track' ? 'telemetry' : last.presetId;
      const matched = PRESETS.find(p => p.id === resolvedId);
      if (matched) {
        activePreset.value = matched.id;
        activeSwapVariantId.value = matched.swapVariants?.[0]?.id || 'v1';
        bundleTheme.value = matched.theme;
        const draft = presetDrafts.value?.[matched.id];
        files.value = draft ? normalizeProjectFiles(draft) : presetFilesOf(matched);
        pendingBinaryAssetsMap.value = draft ? normalizeBinaryAssetsMap(draft.binaryAssets) : {};
        pendingExtensionApisMap.value = draft ? normalizeExtensionApisMap(draft.extensionApis) : {};
        if (matched.swapVariants?.length) {
          const matchedVar = matched.swapVariants.find(v => v.code === files.value['lib.rs']);
          if (matchedVar) {
            activeSwapVariantId.value = matchedVar.id;
            bundleTheme.value = matchedVar.theme;
          }
        }
        activeFile.value = (last.activeFile && files.value[last.activeFile] !== undefined)
          ? last.activeFile
          : (orderProjectFiles(files.value)[0] || 'lib.rs');
        fileTreeOpen.value = isMultiFileMap(files.value)
          || Object.keys(pendingBinaryAssetsMap.value).length > 0
          || Object.keys(pendingExtensionApisMap.value).length > 0;
      }
    }
  }

  if (!isCompact.value) {
    const prefs = loadStudioPrefs();
    if (isStudio.value) {
      if (!viewportWide.value && prefs.drawerOpen === undefined) drawerOpen.value = false;
      if (prefs.studioDock) studioDock.value = prefs.studioDock;
      if (typeof prefs.drawerOpen === 'boolean') drawerOpen.value = prefs.drawerOpen;
      if (prefs.drawerTab && !queryTab) drawerTab.value = prefs.drawerTab;
      if (prefs.split !== undefined) split.value = prefs.split;
      if (prefs.inspectorWidth !== undefined) inspectorWidth.value = prefs.inspectorWidth;
      if (prefs.drawerHeight !== undefined) drawerHeight.value = prefs.drawerHeight;
      if (prefs.fileTreeWidth !== undefined) fileTreeWidth.value = prefs.fileTreeWidth;
    }
    if (typeof prefs.autoReload === 'boolean') autoReload.value = prefs.autoReload;
    if (prefs.deviceFrame) deviceFrame.value = prefs.deviceFrame;
    if (prefs.renderMode) manualRenderMode.value = prefs.renderMode;
    if (prefs.previewTheme) savedPreviewTheme.value = prefs.previewTheme;
    if (prefs.themeId) savedThemeId.value = prefs.themeId;
  }

  if (queryTab && ['state', 'theme', 'entity', 'inspect'].includes(queryTab) && !isCompact.value) {
    drawerTab.value = queryTab;
    drawerOpen.value = true;
  }

  previewDark.value = savedPreviewTheme.value
    ? savedPreviewTheme.value === 'dark'
    : isDark.value;
  if (cmHost.value) {
    cmEditor = createMirvmEditor({
      parent: cmHost.value,
      doc: source.value,
      fileKey: activeFile.value,
      dark: isDark.value,
      getCatalog: () => apiCatalog.value,
      getLivePalette: () => livePalette.value,
      onChange: (val, fileKey) => {
        const target = fileKey || activeFile.value;
        if (files.value[target] === val) return;
        files.value = { ...files.value, [target]: val };
        scheduleStudioPersist();
        scheduleAutoCompile(260);
      },
      onCompile: () => compileNow(),
      onFormat: () => formatButton.value?.run() ?? false,
      onScrub: () => {
        scheduleStudioPersist();
        scheduleAutoCompile(75);
      },
      onCursorLine: line => {
        activeLine.value = line;
      },
      onColorPick: info => {
        colorPicker.value = {
          ...info,
          initialTarget: 'literal',
          allowTargetSwitch: Boolean(info.isToken && info.tokenName),
          top: Math.min(window.innerHeight - 446, Math.max(12, info.rect.bottom + 6)),
          left: Math.min(window.innerWidth - 316, Math.max(12, info.rect.left)),
        };
      },
    });
  }

  document.addEventListener('visibilitychange', onVisibilityChange);
  window.addEventListener('keydown', onGlobalKeydown);
  window.addEventListener('pointerdown', onGlobalPointerDown);
  window.addEventListener('resize', onWindowResize);
  nextTick(() => {
    prefsHydrated.value = true;
  });

  // Compact homepage demo pre-boots lazily as soon as user approaches it (600px margin)
  if (isCompact.value && typeof IntersectionObserver !== 'undefined' && workspace.value) {
    bootObserver = new IntersectionObserver(
      entries => {
        if (entries.some(e => e.isIntersecting)) {
          bootObserver?.disconnect();
          bootObserver = undefined;
          triggerBootOnce();
        }
      },
      { rootMargin: '600px 0px' },
    );
    bootObserver.observe(workspace.value);
  } else {
    triggerBootOnce();
  }
});

onBeforeUnmount(() => {
  bootObserver?.disconnect();
  expandAnim?.cancel();
  setExpanded(false, false);
  clearTimeout(toastTimer);
  clearTimeout(studioToastTimer);
  clearTimeout(deletedUndoTimer);
  clearTimeout(autoSaveTimer);
  clearTimeout(saveBadgeTimer);
  clearTimeout(prefsSaveTimer);
  clearTimeout(livePostClickSyncTimer);
  clearTimeout(livePointerMoveTimer);
  livePointerMoveTimer = 0;
  livePendingMove = null;
  cancelLiveModelDeltaFlush();
  unsubLiveModelDelta?.();
  unsubLiveModelDelta = null;
  document.removeEventListener('visibilitychange', onVisibilityChange);
  window.removeEventListener('keydown', onGlobalKeydown);
  window.removeEventListener('pointerdown', onGlobalPointerDown);
  window.removeEventListener('resize', onWindowResize);
  cmEditor?.destroy();
  release();
});
</script>

<template>
  <div
    class="mv-host"
    :class="{ 'mv-mode-studio': isStudio, 'mv-mode-compact': isCompact }"
    :style="{ minHeight: placeholderHeight ? placeholderHeight + 'px' : undefined }"
  >
    <Transition name="mv-scrim">
      <div v-if="expanded && !isStudio" class="mv-scrim" aria-hidden="true"></div>
    </Transition>
    <section
      ref="workspace"
      class="lesson-workspace mv-studio"
      :class="{
        'mv-expanded': expanded && !isStudio,
        'mv-mode-studio': isStudio,
        'mv-mode-compact': isCompact,
        'mv-drop-active': dragOverFile,
      }"
      :aria-label="zh ? 'mircc + mirvm 交互式沙箱' : 'Interactive mircc + mirvm Playground'"
      @dragenter.capture="onEditorDragEnter"
      @dragover.capture="onEditorDragOver"
      @dragleave.capture="onEditorDragLeave"
      @drop.capture="onEditorDrop"
    >
      <Transition name="mv-pop">
        <div v-if="dragOverFile" class="mv-drop-overlay mv-drop-global" aria-hidden="true">
          <div class="mv-drop-badge">
            <strong>{{ zh ? '松开以自动转换并添加到项目' : 'Drop to convert & add to project' }}</strong>
            <span>{{ zh ? '图片 (PNG/JPG/WebP/GIF)、音频 (WAV/MP3)、SVG、字体 (TTF/OTF) 自动烘焙为 .mirx；也支持 .mrapi / .rs' : 'Images, audio, SVG, and fonts auto-bake to .mirx; also accepts .mrapi / .rs' }}</span>
          </div>
        </div>
      </Transition>
      <Transition name="mv-pop">
        <div v-if="studioToast" class="mv-studio-toast" :class="studioToast.tone" role="status">
          <span class="mv-studio-toast-dot"></span>
          <span class="mv-studio-toast-text">{{ studioToast.text }}</span>
          <button type="button" class="mv-studio-toast-close" aria-label="Dismiss" @click="studioToast = null">×</button>
        </div>
      </Transition>
      <!-- Single clean top chrome bar -->
      <header class="mv-topbar">
        <div class="mv-topbar-left">
          <!-- COMPACT MODE (Homepage): 4 curated quick-switch pills -->
          <template v-if="isCompact">
            <div class="mv-compact-pills" role="tablist">
              <button
                v-for="preset in compactPresets"
                :key="preset.id"
                type="button"
                role="tab"
                class="mv-compact-pill"
                :class="{ active: activePreset === preset.id }"
                @click="selectPreset(preset)"
              >
                {{ zh ? preset.compactZh : preset.compactEn }}
              </button>
            </div>
          </template>

          <!-- STUDIO & EMBEDDED MODE: Trigger for Centered Project & Example Gallery Modal -->
          <template v-else>
            <div class="mv-preset-anchor">
              <button
                ref="presetMenuBtn"
                type="button"
                class="mv-preset-trigger"
                :class="{ open: presetPickerOpen, project: Boolean(activeProjectObj) }"
                :aria-expanded="presetPickerOpen"
                @click="openPresetPicker"
              >
                <span class="mv-preset-dot" :class="{ project: Boolean(activeProjectObj) }"></span>
                <span class="mv-preset-current">{{ currentWorkspaceTitle }}</span>
                <span class="mv-preset-count">{{ isStudio ? studioProjects.length + PRESETS.length : PRESETS.length }}</span>
                <svg class="mv-caret" width="12" height="12" viewBox="0 0 12 12" fill="none" aria-hidden="true">
                  <path d="M3 4.5L6 7.5L9 4.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
                </svg>
              </button>
            </div>

            <span class="mv-top-sep" aria-hidden="true"></span>

            <!-- Collapsible File Tree Toggle -->
            <button
              type="button"
              class="mv-tree-toggle"
              :class="{ active: fileTreeOpen, 'has-badge': hasPendingDeviceExtensions && !fileTreeOpen }"
              :title="hasPendingDeviceExtensions
                ? (zh ? '文件树（已发现设备扩展 API 可导入）' : 'File explorer (device extension API available)')
                : (fileTreeOpen ? (zh ? '隐藏文件树' : 'Hide file explorer') : (zh ? '展开文件树（多文件模块 / 资产 / 扩展 API）' : 'Show file explorer (multi-file / assets / extensions)'))"
              :aria-pressed="fileTreeOpen"
              @click="fileTreeOpen = !fileTreeOpen"
            >
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <rect x="2" y="2.5" width="12" height="11" rx="1.8" stroke="currentColor" stroke-width="1.35" />
                <path d="M6 2.5v11" stroke="currentColor" stroke-width="1.35" />
              </svg>
              <span v-if="hasPendingDeviceExtensions && !fileTreeOpen" class="mv-tree-toggle-dot" aria-hidden="true"></span>
            </button>

            <!-- Project File Tabs + Generated Views -->
            <div ref="codeTabsEl" class="mv-code-tabs" role="tablist">
              <button
                v-for="fname in orderedFiles"
                :key="fname"
                type="button"
                role="tab"
                class="mv-code-tab"
                :class="{
                  active: activeTab === 'code' && activeFile === fname,
                  'has-err': Boolean(diagnosticsByFile.get(fname)?.length),
                  manifest: fname === 'mirvm.toml',
                }"
                @click="selectFile(fname)"
              >
                <span v-if="diagnosticsByFile.get(fname)?.length" class="mv-tab-err-dot" aria-hidden="true"></span>
                <span>{{ fname }}</span>
              </button>
              <button
                v-if="!fileTreeOpen"
                type="button"
                class="mv-code-tab mv-add-file-tab"
                :title="zh ? '新建模块文件 (.rs / mirvm.toml)' : 'Add new file (.rs / mirvm.toml)'"
                @click="fileTreeOpen = true; startAddFile()"
              >+</button>
              <span v-if="!fileTreeOpen" class="mv-tab-sep" aria-hidden="true"></span>
              <button
                v-if="!fileTreeOpen && report.assets_rs"
                type="button"
                role="tab"
                class="mv-code-tab generated"
                :class="{ active: activeTab === 'assets_rs' }"
                :title="zh ? '由 mirvm.toml 自动生成的只读资产常量模块' : 'Auto-generated read-only asset constants from mirvm.toml'"
                @click="activeTab = 'assets_rs'"
              >
                assets.rs
              </button>
              <button
                v-if="!fileTreeOpen"
                type="button"
                role="tab"
                class="mv-code-tab generated"
                :class="{ active: activeTab === 'bind' }"
                @click="activeTab = 'bind'"
              >
                .bind.rs
              </button>
              <button v-if="isDirty" type="button" role="tab" class="mv-code-tab dirty" :class="{ active: activeTab === 'diff' }" @click="activeTab = 'diff'">
                Diff <small>{{ diffHunks.length }}</small>
              </button>
            </div>

            <span v-if="isStudio && saveIndicator" class="mv-saved-pill">{{ saveIndicator }}</span>
          </template>
        </div>

        <div class="mv-topbar-right">
          <template v-if="isCompact">
            <button
              v-if="isDirty"
              type="button"
              class="mv-btn subtle"
              @click="resetPresetSource"
            >
              {{ zh ? '重置' : 'Reset' }}
            </button>
            <button
              type="button"
              class="mv-btn subtle"
              :disabled="status !== 'ready'"
              :title="zh ? '立即编译并热重载 (⌘↵)' : 'Compile & reload (⌘↵)'"
              @click="compileNow"
            >
              {{ zh ? '运行' : 'Run' }} <kbd>⌘↵</kbd>
            </button>
            <a class="mv-btn primary mv-studio-link" :href="studioLaunchUrl">
              <span>{{ zh ? '完整版' : 'Full view' }}</span>
              <span aria-hidden="true">↗</span>
            </a>
          </template>

          <template v-else>
            <MirvmLiveLinkControl
              v-if="isStudio"
              :zh="zh"
              :link="liveLink"
              @toggle-sync="toggleLiveSync"
            />
            <slot name="toolbar-extra" :dark="isDark" :zh="zh" />
            <button
              v-if="isStudio"
              type="button"
              class="mv-btn subtle"
              :title="zh ? '另存为我的本地项目' : 'Save a copy into My Projects'"
              @click="forkCurrentAsProject"
            >
              {{ zh ? '存为项目' : 'Fork' }}
            </button>
            <button
              type="button"
              class="mv-btn subtle"
              :disabled="status !== 'ready'"
              :title="zh ? '切换示例模块国际化语言 (zh-CN / en-US)' : 'Toggle module i18n locale (zh-CN / en-US)'"
              @click="toggleLocale"
            >
              {{ localeZh ? '中文' : 'EN' }}
            </button>
            <button
              type="button"
              class="mv-btn subtle mv-icon-btn"
              :class="{ active: Boolean(shareToast) }"
              :title="shareToast || (zh ? '复制 Studio 分享链接' : 'Copy shareable Studio URL')"
              :aria-label="zh ? '分享链接' : 'Copy share link'"
              @click="copyShareLink"
            >
              <svg v-if="shareToast" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M3.5 8.5L6.5 11.5L12.5 4.5" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              <svg v-else width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M6.5 9.5L9.5 6.5M7 4.5l1.5-1.5a2.1 2.1 0 0 1 3 3L10 7.5M9 11.5L7.5 13a2.1 2.1 0 0 1-3-3L6 8.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
              </svg>
            </button>
            <button
              v-if="isStudio"
              type="button"
              class="mv-btn subtle mv-icon-btn"
              :title="zh ? '下载 module.rs 源码（也支持拖入 .rs 文件）' : 'Download module.rs (or drag & drop a .rs file)'"
              :aria-label="zh ? '下载 .rs' : 'Download .rs'"
              @click="downloadSourceRs"
            >
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M4 2.5h5.5L12.5 5.5v8H4v-11z" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round" />
                <path d="M9.5 2.5v3h3M6.2 9.2h3.6M6.2 11.2h2.4" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" />
              </svg>
            </button>
            <button
              type="button"
              class="mv-btn subtle mv-icon-btn"
              :disabled="status !== 'ready'"
              :title="zh ? '下载编译后的自包含 .mirx 模块包' : 'Download compiled self-contained .mirx bundle'"
              :aria-label="zh ? '下载 .mirx' : 'Download .mirx'"
              @click="downloadMirxBundle"
            >
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M8 2.5v7.5m0 0L5.2 7.2M8 10l2.8-2.8M3 12.5h10" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
            </button>

            <!-- Studio 3-column / 2-column Inspector Dock Switch -->
            <button
              v-if="isStudio && viewportWide"
              type="button"
              class="mv-btn subtle mv-icon-btn"
              :class="{ active: studioDock === 'right' && drawerOpen }"
              :title="studioDock === 'right'
                ? (zh ? '切换到底部抽屉布局（两栏模式）' : 'Switch Inspector to bottom drawer (2-column)')
                : (zh ? '切换到右侧常驻面板（三栏 Studio 模式）' : 'Dock Inspector to right sidebar (3-column Studio)')"
              @click="toggleStudioDock"
            >
              <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <rect x="2" y="2.5" width="12" height="11" rx="1.8" stroke="currentColor" stroke-width="1.35" />
                <path v-if="studioDock === 'right'" d="M10.2 2.5v11" stroke="currentColor" stroke-width="1.35" />
                <path v-else d="M2 9.5h12" stroke="currentColor" stroke-width="1.35" />
              </svg>
            </button>

            <!-- Contextual On-Demand Device Pin Popover (only visible when connected & supported) -->
            <div v-if="isStudio && liveLink.connected.value && liveLink.canPinModule?.value" class="mv-pin-wrap">
              <button
                type="button"
                class="mv-btn subtle mv-icon-btn"
                :class="{ active: pinMenuOpen || pinStatusOk }"
                :title="zh ? '离线固化当前模块到设备（断电自启）' : 'Pin current module to device standalone storage'"
                :aria-expanded="pinMenuOpen"
                :aria-label="zh ? '固化到设备' : 'Pin to device'"
                @click="pinMenuOpen = !pinMenuOpen"
              >
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <path d="M9.8 2.4l3.8 3.8-1.4 1.4-1.1-.4-2.5 2.5.4 2.1-1.2 1.2-2.2-2.2-2.9 2.9-.7-.7 2.9-2.9-2.2-2.2 1.2-1.2 2.1.4 2.5-2.5-.4-1.1 1.4-1.4z" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" />
                </svg>
              </button>
              <div v-if="pinMenuOpen" class="mv-pin-popover" role="dialog">
                <div class="mv-pin-pop-head">
                  <strong>{{ zh ? '离线固化到设备' : 'Pin to Device' }}</strong>
                  <span>{{ zh ? '断电重启后自动运行当前模块' : 'Boot into this module offline' }}</span>
                </div>
                <div class="mv-pin-pop-actions">
                  <button
                    type="button"
                    class="mv-btn primary"
                    :disabled="pinBusy || status !== 'ready' || !report.ok"
                    @click="onPinDeviceModule(true)"
                  >
                    {{ pinBusy ? (zh ? '写入中…' : 'Saving…') : (zh ? '固化当前模块' : 'Pin Current') }}
                  </button>
                  <button
                    type="button"
                    class="mv-btn subtle"
                    :disabled="pinBusy"
                    @click="onPinDeviceModule(false)"
                  >
                    {{ zh ? '清除固化' : 'Clear' }}
                  </button>
                </div>
                <div v-if="pinStatus" class="mv-pin-pop-status" :class="{ ok: pinStatusOk, err: !pinStatusOk }">
                  {{ pinStatus }}
                </div>
              </div>
            </div>

            <!-- SwiftUI-style Auto-Sync toggle + Instant Hot-Reload split control -->
            <div class="mv-reload-group" role="group">
              <button
                type="button"
                class="mv-reload-auto mv-restart"
                :disabled="status !== 'ready'"
                :aria-label="zh ? '从头运行当前预览' : 'Restart current preview'"
                :title="zh ? '重新编译并重置当前预览的状态，仅在本地运行' : 'Recompile and restart this preview with fresh state locally'"
                @click="compileNow(false, true)"
              >
                <svg width="15" height="15" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M3 7a6.3 6.3 0 1 1 .9 5.6M3 2.8V7h4.2" />
                </svg>
              </button>
              <button
                type="button"
                class="mv-reload-auto"
                :class="{ active: autoReload }"
                :aria-pressed="autoReload"
                :title="autoReload
                  ? (zh ? '实时预览自动同步中（编辑后 260ms 自动热更新，点击暂停为手动模式）' : 'Auto-sync active (hot-reloads 260ms after edit; click to pause)')
                  : (zh ? '已暂停自动同步（点击恢复编辑后自动热更新）' : 'Auto-sync paused (click to resume automatic hot-reload)')"
                @click="autoReload = !autoReload"
              >
                <span class="mv-auto-dot" :class="{ on: autoReload }"></span>
                <svg v-if="autoReload" width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <rect x="4" y="3.2" width="2.6" height="9.6" rx="0.8" fill="currentColor" />
                  <rect x="9.4" y="3.2" width="2.6" height="9.6" rx="0.8" fill="currentColor" />
                </svg>
                <svg v-else width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <path d="M4.5 3.2L12.5 8L4.5 12.8V3.2z" fill="currentColor" />
                </svg>
              </button>
              <button
                type="button"
                class="mv-reload-run"
                :disabled="status !== 'ready'"
                :title="zh ? '立即编译并原子热重载 (⌘↵ / Ctrl+Enter)' : 'Compile & atomic hot-reload (⌘↵ / Ctrl+Enter)'"
                @click="compileNow(true)"
              >
                <span>{{ zh ? '热重载' : 'Reload' }}</span>
                <kbd>⌘↵</kbd>
              </button>
            </div>

            <!-- Embedded mode: open current code directly in dedicated /playground/ Studio -->
            <a
              v-if="!isStudio"
              class="mv-btn subtle mv-studio-link"
              :href="studioLaunchUrl"
              :title="zh ? '携带当前代码在独立全屏 Studio 打开' : 'Open current code in dedicated mirui Studio'"
            >
              <span>Studio</span>
              <span aria-hidden="true">↗</span>
            </a>

            <button
              v-if="!isStudio"
              type="button"
              class="mv-btn subtle mv-icon-btn"
              :class="{ active: expanded }"
              :aria-pressed="expanded"
              :title="expanded ? (zh ? '退出全屏 (Esc)' : 'Exit fullscreen (Esc)') : (zh ? '全屏工作台' : 'Expand studio')"
              :aria-label="expanded ? 'Exit fullscreen' : 'Expand studio'"
              @click="toggleExpanded"
            >
              <svg v-if="expanded" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M6 2.5V6H2.5M13.5 6H10V2.5M10 13.5V10h3.5M2.5 10H6v3.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              <svg v-else width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
            </button>
          </template>
        </div>
      </header>

      <!-- Shared Snippet Save Banner (when opened via #vm=...) -->
      <div v-if="isStudio && sharedBanner" class="mv-shared-bar">
        <span>{{ zh ? '已从分享链接载入代码快照。' : 'Loaded code snapshot from shared URL.' }}</span>
        <div class="mv-shared-actions">
          <button type="button" class="mv-btn primary" @click="forkCurrentAsProject">
            {{ zh ? '保存到我的项目' : 'Save to My Projects' }}
          </button>
          <button type="button" class="mv-btn subtle" @click="sharedBanner = false">
            {{ zh ? '忽略' : 'Dismiss' }}
          </button>
        </div>
      </div>

      <div ref="panes" class="mv-panes" :style="{ '--mv-split': split + '%' }">
        <!-- LEFT PANE: Optional Animated File Explorer + CodeMirror Editor -->
        <div class="mv-left-pane">
          <div class="mv-editor-shell">
            <!-- Slim Animated Collapsible & Resizable Left File Explorer -->
            <div
              v-if="!isCompact"
              class="mv-file-tree-rail"
              :class="{ open: fileTreeOpen, resizing: treeResizing }"
              :style="{ '--mv-tree-w': fileTreeWidth + 'px' }"
              :inert="!fileTreeOpen"
              @transitionend="onTreeRailTransitionEnd"
            >
              <aside class="mv-file-tree">
                <div class="mv-tree-section">
                  <div class="mv-tree-head">
                    <span>{{ zh ? '源码' : 'SOURCE' }}</span>
                    <button
                      type="button"
                      class="mv-tree-add"
                      :title="zh ? '新建文件 (.rs / mirvm.toml)' : 'New file (.rs / mirvm.toml)'"
                      @click="startAddFile"
                    >+</button>
                  </div>
                  <template v-for="fname in orderedFiles.filter(f => f.endsWith('.rs'))" :key="fname">
                    <div
                      v-if="pendingDeleteFile?.kind === 'text' && pendingDeleteFile?.path === fname"
                      class="mv-tree-confirm"
                    >
                      <span class="mv-tree-confirm-label" :title="fname">{{ zh ? `删除 ${fname}？` : `Delete ${fname}?` }}</span>
                      <div class="mv-tree-confirm-btns">
                        <button type="button" class="mv-tc-btn danger" @click="confirmDeleteFile($event)">
                          {{ zh ? '确认' : 'Delete' }}
                        </button>
                        <button type="button" class="mv-tc-btn" @click="cancelPendingDelete($event)">
                          {{ zh ? '取消' : 'Cancel' }}
                        </button>
                      </div>
                    </div>
                    <button
                      v-else
                      type="button"
                      class="mv-tree-item"
                      :class="{ active: activeTab === 'code' && activeFile === fname }"
                      @click="selectFile(fname)"
                    >
                      <span class="mv-tree-dot" :class="diagnosticsByFile.get(fname)?.length ? 'err' : 'rs'"></span>
                      <span class="mv-tree-name">{{ fname }}</span>
                      <span
                        v-if="previewsByFile.get(fname)?.length"
                        class="mv-tree-prev-badge"
                        :title="zh ? `包含 ${previewsByFile.get(fname).length} 个 #[preview]` : `${previewsByFile.get(fname).length} #[preview]s`"
                      >▶{{ previewsByFile.get(fname).length }}</span>
                      <span
                        v-if="fname !== 'lib.rs'"
                        role="button"
                        tabindex="-1"
                        class="mv-tree-del"
                        :title="zh ? '删除文件' : 'Delete file'"
                        @click="requestDeleteFile('text', fname, $event)"
                      >×</span>
                    </button>
                  </template>
                  <div v-if="addingFile" class="mv-tree-new-wrap">
                    <input
                      ref="newFileInput"
                      v-model="newFileName"
                      type="text"
                      class="mv-tree-new-input"
                      placeholder="widget.rs / mirvm.toml"
                      @keydown.enter.prevent="commitAddFile"
                      @keydown.esc.prevent="cancelAddFile"
                      @blur="commitAddFile"
                    />
                  </div>
                </div>

                <div v-if="files['mirvm.toml'] !== undefined" class="mv-tree-section">
                  <div class="mv-tree-head">
                    <span>{{ zh ? '清单' : 'MANIFEST' }}</span>
                  </div>
                  <div
                    v-if="pendingDeleteFile?.kind === 'text' && pendingDeleteFile?.path === 'mirvm.toml'"
                    class="mv-tree-confirm"
                  >
                    <span class="mv-tree-confirm-label">{{ zh ? '删除 mirvm.toml？' : 'Delete mirvm.toml?' }}</span>
                    <div class="mv-tree-confirm-btns">
                      <button type="button" class="mv-tc-btn danger" @click="confirmDeleteFile($event)">
                        {{ zh ? '确认' : 'Delete' }}
                      </button>
                      <button type="button" class="mv-tc-btn" @click="cancelPendingDelete($event)">
                        {{ zh ? '取消' : 'Cancel' }}
                      </button>
                    </div>
                  </div>
                  <button
                    v-else
                    type="button"
                    class="mv-tree-item"
                    :class="{ active: activeTab === 'code' && activeFile === 'mirvm.toml' }"
                    @click="selectFile('mirvm.toml')"
                  >
                    <span class="mv-tree-dot" :class="diagnosticsByFile.get('mirvm.toml')?.length ? 'err' : 'toml'"></span>
                    <span class="mv-tree-name">mirvm.toml</span>
                    <span
                      role="button"
                      tabindex="-1"
                      class="mv-tree-del"
                      :title="zh ? '删除 mirvm.toml' : 'Delete mirvm.toml'"
                      @click="requestDeleteFile('text', 'mirvm.toml', $event)"
                    >×</span>
                  </button>
                </div>

                <div class="mv-tree-section">
                  <div class="mv-tree-head">
                    <span>{{ zh ? '资产' : 'ASSETS' }}</span>
                    <button
                      type="button"
                      class="mv-tree-add"
                      :title="zh ? '导入 .mirx、图片、音频、SVG 或字体文件（自动转为 .mirx）' : 'Import .mirx, image, audio, SVG, or font file (auto-converted to .mirx)'"
                      @click="triggerAssetUpload"
                    >+</button>
                    <input
                      ref="assetFileInput"
                      type="file"
                      :accept="ACCEPTED_ASSET_INPUT_ATTR"
                      multiple
                      class="mv-sr-file"
                      @change="onAssetInputChange"
                    />
                  </div>
                  <template v-for="asset in binaryAssetsList" :key="asset.path">
                    <div
                      v-if="pendingDeleteFile?.kind === 'asset' && pendingDeleteFile?.path === asset.path"
                      class="mv-tree-confirm"
                    >
                      <span class="mv-tree-confirm-label" :title="asset.path">
                        {{ zh ? `移除 ${asset.path.replace(/^assets\//, '')}？` : `Remove ${asset.path.replace(/^assets\//, '')}?` }}
                      </span>
                      <div class="mv-tree-confirm-btns">
                        <button type="button" class="mv-tc-btn danger" @click="confirmDeleteFile($event)">
                          {{ zh ? '确认' : 'Remove' }}
                        </button>
                        <button type="button" class="mv-tc-btn" @click="cancelPendingDelete($event)">
                          {{ zh ? '取消' : 'Cancel' }}
                        </button>
                      </div>
                    </div>
                    <button
                      v-else
                      type="button"
                      class="mv-tree-item"
                      :class="{ active: activeTab === 'asset' && activeBinaryAssetView?.path === asset.path }"
                      @click="openBinaryAsset(asset)"
                    >
                      <span class="mv-tree-dot asset"></span>
                      <span class="mv-tree-name">{{ asset.path.replace(/^assets\//, '') }}</span>
                      <span v-if="asset.bytes" class="mv-tree-meta">{{ (asset.bytes / 1024).toFixed(1) }}K</span>
                      <span
                        v-if="asset.uploaded"
                        role="button"
                        tabindex="-1"
                        class="mv-tree-del"
                        :title="zh ? '移除上传的资产' : 'Remove uploaded asset'"
                        @click="requestDeleteFile('asset', asset.path, $event)"
                      >×</span>
                    </button>
                  </template>
                  <button
                    v-if="!binaryAssetsList.length"
                    type="button"
                    class="mv-tree-dropzone"
                    @click="triggerAssetUpload"
                  >
                    {{ zh ? '拖入或点击导入媒体 / .mirx' : 'Drop or click to import media / .mirx' }}
                  </button>
                </div>

                <div class="mv-tree-section">
                  <div class="mv-tree-head">
                    <span>{{ zh ? '扩展 API' : 'EXTENSIONS' }}</span>
                    <button
                      type="button"
                      class="mv-tree-add"
                      :title="zh ? '导入 .mrapi 扩展描述文件（也支持直接拖入）' : 'Import .mrapi extension API file (or drag & drop)'"
                      @click="triggerExtensionUpload"
                    >+</button>
                    <input
                      ref="extensionFileInput"
                      type="file"
                      accept=".mrapi"
                      multiple
                      class="mv-sr-file"
                      @change="onExtensionInputChange"
                    />
                  </div>
                  <template v-for="ext in mergedExtensionsList" :key="ext.key">
                    <div
                      v-if="!ext.remoteOnly && pendingDeleteFile?.kind === 'extension' && pendingDeleteFile?.path === ext.path"
                      class="mv-tree-confirm"
                    >
                      <span class="mv-tree-confirm-label" :title="ext.path">
                        {{ zh ? `移除 ${ext.namespace}？` : `Remove ${ext.namespace}?` }}
                      </span>
                      <div class="mv-tree-confirm-btns">
                        <button type="button" class="mv-tc-btn danger" @click="confirmDeleteFile($event)">
                          {{ zh ? '确认' : 'Remove' }}
                        </button>
                        <button type="button" class="mv-tc-btn" @click="cancelPendingDelete($event)">
                          {{ zh ? '取消' : 'Cancel' }}
                        </button>
                      </div>
                    </div>
                    <div
                      v-else-if="ext.remoteOnly"
                      class="mv-tree-item mv-tree-ext-remote"
                      :title="zh ? `已连接设备提供 ${ext.namespace} v${ext.version}，点击导入并预览 API` : `Connected device exposes ${ext.namespace} v${ext.version}; click to import & inspect`"
                    >
                      <span class="mv-tree-dot ext-remote"></span>
                      <span class="mv-tree-name">{{ ext.namespace }}</span>
                      <span class="mv-tree-meta">v{{ ext.version }}</span>
                      <button
                        type="button"
                        class="mv-tree-inline-act"
                        :disabled="Boolean(fetchingDeviceExt)"
                        @click="fetchAndImportDeviceExtension(ext, $event)"
                      >
                        {{ fetchingDeviceExt === ext.namespace ? '…' : (zh ? '导入' : 'Add') }}
                      </button>
                    </div>
                    <button
                      v-else
                      type="button"
                      class="mv-tree-item"
                      :class="{ active: activeTab === 'mrapi' && activeExtensionPath === ext.path }"
                      :title="`${ext.path} (${ext.fingerprint || ''}) — ${zh ? '点击预览扩展 API 详情' : 'Click to inspect extension API'}`"
                      @click="openExtensionApi(ext)"
                    >
                      <span class="mv-tree-dot" :class="ext.deviceState === 'outdated' ? 'err' : 'toml'"></span>
                      <span class="mv-tree-name">{{ ext.namespace }}</span>
                      <span v-if="ext.version != null" class="mv-tree-meta">v{{ ext.version }}</span>
                      <span
                        v-if="ext.deviceState === 'outdated'"
                        role="button"
                        tabindex="-1"
                        class="mv-tree-inline-act"
                        :title="zh ? '同步设备上的新版本' : 'Sync newer version from device'"
                        @click="fetchAndImportDeviceExtension(ext, $event)"
                      >{{ fetchingDeviceExt === ext.namespace ? '…' : (zh ? '更新' : 'Sync') }}</span>
                      <span
                        role="button"
                        tabindex="-1"
                        class="mv-tree-del"
                        :title="zh ? '移除扩展 API' : 'Remove extension API'"
                        @click="requestDeleteFile('extension', ext.path, $event)"
                      >×</span>
                    </button>
                  </template>
                  <button
                    v-if="!mergedExtensionsList.length"
                    type="button"
                    class="mv-tree-dropzone"
                    @click="triggerExtensionUpload"
                  >
                    {{ zh ? '拖入或点击导入 .mrapi' : 'Drop or click to add .mrapi' }}
                  </button>
                </div>

                <div class="mv-tree-section">
                  <div class="mv-tree-head">
                    <span>{{ zh ? '自动生成' : 'GENERATED' }}</span>
                  </div>
                  <button
                    v-if="report.assets_rs"
                    type="button"
                    class="mv-tree-item ro"
                    :class="{ active: activeTab === 'assets_rs' }"
                    @click="activeTab = 'assets_rs'"
                  >
                    <span class="mv-tree-dot gen"></span>
                    <span class="mv-tree-name">assets.rs</span>
                    <span class="mv-tree-meta">RO</span>
                  </button>
                  <button
                    type="button"
                    class="mv-tree-item ro"
                    :class="{ active: activeTab === 'bind' }"
                    @click="activeTab = 'bind'"
                  >
                    <span class="mv-tree-dot gen"></span>
                    <span class="mv-tree-name">.bind.rs</span>
                    <span class="mv-tree-meta">RO</span>
                  </button>
                </div>
              </aside>
              <div
                class="mv-tree-resizer"
                role="separator"
                aria-orientation="vertical"
                :title="zh ? '拖动调整文件树宽度' : 'Drag to resize file explorer'"
                @pointerdown="grabTreeResizer"
                @pointermove="moveTreeResizer"
                @pointerup="endTreeResizer"
                @pointercancel="endTreeResizer"
                @lostpointercapture="endTreeResizer"
                @dblclick="fileTreeWidth = 176"
              ></div>
            </div>

            <div class="mv-editor-main">
              <div v-show="activeTab === 'code'" ref="cmHost" class="mv-cm-host"></div>

              <div v-show="activeTab === 'assets_rs'" class="mv-editor-scroll">
                <div class="mv-ro-banner">
                  <span>{{ zh ? '由 mirvm.toml 自动生成 · 只读（修改 mirvm.toml 会实时更新）' : 'Auto-generated from mirvm.toml · Read-only (edit mirvm.toml to update live)' }}</span>
                  <button v-if="files['mirvm.toml'] !== undefined" type="button" class="mv-ro-jump" @click="selectFile('mirvm.toml')">
                    {{ zh ? '编辑 mirvm.toml' : 'Edit mirvm.toml' }}
                  </button>
                </div>
                <div class="mv-editor-inner" :style="{ '--ln-w': Math.max(2, String(assetsRsLines.length).length) + 'ch' }">
                  <div class="mv-gutter" aria-hidden="true">
                    <div v-for="(_, idx) in assetsRsLines" :key="idx" class="mv-ln">{{ idx + 1 }}</div>
                  </div>
                  <pre class="mv-highlight mv-bind-pre"><code v-html="highlightedAssetsRs"></code></pre>
                </div>
              </div>

              <div v-show="activeTab === 'bind'" class="mv-editor-scroll">
                <div class="mv-editor-inner" :style="{ '--ln-w': Math.max(2, String(bindLines.length).length) + 'ch' }">
                  <div class="mv-gutter" aria-hidden="true">
                    <div v-for="(_, idx) in bindLines" :key="idx" class="mv-ln">{{ idx + 1 }}</div>
                  </div>
                  <pre class="mv-highlight mv-bind-pre"><code v-html="highlightedBind"></code></pre>
                </div>
              </div>

              <div v-show="activeTab === 'asset' && activeBinaryAssetView" class="mv-asset-card-wrap">
                <div v-if="activeBinaryAssetView" class="mv-asset-card">
                  <div class="mv-asset-card-head">
                    <span class="mv-asset-badge">{{ activeBinaryAssetView.kind }}</span>
                    <strong>{{ activeBinaryAssetView.path }}</strong>
                    <span v-if="activeBinaryAssetView.bytes" class="mv-asset-size">
                      {{ (activeBinaryAssetView.bytes / 1024).toFixed(1) }} KB · {{ activeBinaryAssetView.bundled ? (zh ? '已打包进 .mirx' : 'Bundled in .mirx') : (zh ? '未在 mirvm.toml 引用' : 'Not declared in mirvm.toml') }}
                    </span>
                  </div>

                  <div v-if="activeBinaryAssetView.thumbUrl" class="mv-asset-thumb-box">
                    <img
                      :src="activeBinaryAssetView.thumbUrl"
                      :alt="activeBinaryAssetView.path"
                      class="mv-asset-thumb-img"
                    />
                  </div>

                  <div v-if="activeBinaryAssetView.inspect" class="mv-asset-inspect">
                    <div class="mv-asset-summary">
                      <span class="mv-dot" :class="activeBinaryAssetView.inspect.valid ? 'ok' : 'err'"></span>
                      <code>{{ activeBinaryAssetView.inspect.summary }}</code>
                    </div>
                    <div v-if="activeBinaryAssetView.inspect.chunks?.length" class="mv-asset-chunks">
                      <div
                        v-for="(ch, ci) in activeBinaryAssetView.inspect.chunks"
                        :key="ch.tag + '-' + ci"
                        class="mv-chunk-row"
                      >
                        <span class="mv-chunk-tag">{{ ch.tag }}</span>
                        <span class="mv-chunk-detail">{{ ch.detail }}</span>
                        <span class="mv-chunk-bytes">{{ ch.bytes >= 1024 ? (ch.bytes / 1024).toFixed(1) + ' KB' : ch.bytes + ' B' }}</span>
                      </div>
                    </div>
                  </div>

                  <div class="mv-asset-kv">
                    <div class="mv-asset-row">
                      <span>mirvm.toml</span>
                      <code>{{ activeBinaryAssetView.tomlHeader }}<template v-if="!activeBinaryAssetView.canonical"> · kind = "{{ activeBinaryAssetView.kind }}"</template></code>
                    </div>
                    <div class="mv-asset-row">
                      <span>Rust</span>
                      <code>{{ activeBinaryAssetView.constExpr }}</code>
                    </div>
                  </div>

                  <div class="mv-asset-actions">
                    <button
                      v-if="!activeBinaryAssetView.declared"
                      type="button"
                      class="mv-btn primary"
                      @click="declareAssetInManifest(activeBinaryAssetView)"
                    >
                      {{ zh ? '+ 声明到 mirvm.toml' : '+ Declare in mirvm.toml' }}
                    </button>
                    <button v-if="files['mirvm.toml'] !== undefined" type="button" class="mv-btn subtle" @click="selectFile('mirvm.toml')">
                      {{ zh ? '编辑 mirvm.toml' : 'Open mirvm.toml' }}
                    </button>
                    <button v-if="report.assets_rs" type="button" class="mv-btn subtle" @click="activeTab = 'assets_rs'">
                      {{ zh ? '查看 assets.rs' : 'Inspect assets.rs' }}
                    </button>
                  </div>
                </div>
              </div>

              <div v-show="activeTab === 'mrapi' && activeExtensionView" class="mv-asset-card-wrap mv-mrapi-wrap">
                <div v-if="activeExtensionView" class="mv-mrapi-inspector">
                  <div class="mv-mrapi-head">
                    <div class="mv-mrapi-title">
                      <span class="mv-asset-badge">.mrapi</span>
                      <strong>{{ activeExtensionView.namespace }}</strong>
                      <span v-if="activeExtensionView.info?.version != null" class="mv-mrapi-pill">v{{ activeExtensionView.info.version }}</span>
                      <span v-if="activeExtensionView.deviceState === 'synced'" class="mv-mrapi-pill ok">{{ zh ? '已与设备同步' : 'Device synced' }}</span>
                      <span v-else-if="activeExtensionView.deviceState === 'outdated'" class="mv-mrapi-pill warn">{{ zh ? '设备有更新' : 'Outdated' }}</span>
                    </div>
                    <div class="mv-mrapi-head-actions">
                      <button
                        v-if="activeExtensionView.deviceState === 'outdated'"
                        type="button"
                        class="mv-btn primary"
                        :disabled="Boolean(fetchingDeviceExt)"
                        @click="fetchAndImportDeviceExtension(activeExtensionView, $event)"
                      >
                        {{ zh ? '同步设备版本' : 'Sync Device' }}
                      </button>
                      <button
                        type="button"
                        class="mv-btn subtle"
                        @click="downloadExtensionApi(activeExtensionView)"
                      >
                        {{ zh ? '下载 .mrapi' : 'Download .mrapi' }}
                      </button>
                      <button
                        v-if="files['mirvm.toml'] !== undefined"
                        type="button"
                        class="mv-btn subtle"
                        @click="selectFile('mirvm.toml')"
                      >
                        mirvm.toml
                      </button>
                    </div>
                  </div>

                  <div class="mv-mrapi-meta">
                    <span>{{ activeExtensionView.path }}</span>
                    <span v-if="activeExtensionView.info?.fingerprint">FP {{ activeExtensionView.info.fingerprint }}</span>
                    <span v-if="activeExtensionView.info?.callable_count != null">
                      {{ activeExtensionView.info.callable_count }} {{ zh ? '个可调用接口' : 'callables' }}
                    </span>
                    <span v-if="activeExtensionView.bytes?.length">
                      {{ (activeExtensionView.bytes.length / 1024).toFixed(1) }} KB
                    </span>
                  </div>

                  <div class="mv-mrapi-use">
                    <code>{{ activeExtensionView.useLine }}</code>
                  </div>

                  <!-- Models -->
                  <div v-if="activeExtensionView.info?.models?.length" class="mv-mrapi-section">
                    <div class="mv-mrapi-sec-title">
                      {{ zh ? '模型 Models' : 'Models' }} ({{ activeExtensionView.info.models.length }})
                    </div>
                    <div v-for="m in activeExtensionView.info.models" :key="m.name" class="mv-mrapi-card">
                      <div class="mv-mrapi-card-head">
                        <code>struct {{ m.name }}</code>
                        <span v-if="m.singleton" class="mv-mrapi-tag singleton">host singleton</span>
                        <span class="mv-mrapi-count">{{ m.fields }} fields / {{ m.methods }} methods</span>
                      </div>
                      <div v-if="m.field_list?.length" class="mv-mrapi-list">
                        <div v-for="f in m.field_list" :key="f.name" class="mv-mrapi-row">
                          <span class="mv-mrapi-row-code">
                            <span v-if="f.observed" class="mv-mrapi-attr">#[observe]</span>
                            <span v-if="f.owned_child" class="mv-mrapi-attr owned">owned</span>
                            <code>{{ f.name }}: {{ f.ty }}</code>
                          </span>
                        </div>
                      </div>
                      <div v-if="m.method_list?.length" class="mv-mrapi-list methods">
                        <div v-for="fnItem in m.method_list" :key="fnItem.name" class="mv-mrapi-row">
                          <code class="mv-mrapi-sig">{{ fnItem.signature }}</code>
                        </div>
                      </div>
                    </div>
                  </div>

                  <!-- Events -->
                  <div v-if="activeExtensionView.info?.event_list?.length" class="mv-mrapi-section">
                    <div class="mv-mrapi-sec-title">
                      {{ zh ? '事件 Events' : 'Events' }} ({{ activeExtensionView.info.event_list.length }})
                    </div>
                    <div class="mv-mrapi-card">
                      <div v-for="ev in activeExtensionView.info.event_list" :key="ev.name" class="mv-mrapi-row">
                        <code>event {{ ev.name }}({{ ev.payload }})</code>
                        <span v-if="ev.emittable" class="mv-mrapi-tag">emittable</span>
                      </div>
                    </div>
                  </div>

                  <!-- Types / Enums -->
                  <div v-if="activeExtensionView.info?.types?.length" class="mv-mrapi-section">
                    <div class="mv-mrapi-sec-title">
                      {{ zh ? '类型 Types' : 'Types' }} ({{ activeExtensionView.info.types.length }})
                    </div>
                    <div v-for="t in activeExtensionView.info.types" :key="t.name" class="mv-mrapi-card">
                      <div class="mv-mrapi-card-head">
                        <code>{{ t.kind === 'enum' ? 'enum' : t.kind === 'struct' ? 'struct' : 'type' }} {{ t.name }}</code>
                        <span class="mv-mrapi-tag">{{ t.kind }}</span>
                      </div>
                      <div v-if="t.variants?.length" class="mv-mrapi-chips">
                        <code v-for="v in t.variants" :key="v" class="mv-mrapi-chip">{{ v }}</code>
                      </div>
                      <div v-else-if="t.fields?.length" class="mv-mrapi-list">
                        <div v-for="f in t.fields" :key="f.name" class="mv-mrapi-row">
                          <code>{{ f.name }}: {{ f.ty }}</code>
                        </div>
                      </div>
                    </div>
                  </div>

                  <!-- Widgets -->
                  <div v-if="activeExtensionView.info?.widget_list?.length" class="mv-mrapi-section">
                    <div class="mv-mrapi-sec-title">
                      {{ zh ? '控件 Widgets' : 'Widgets' }} ({{ activeExtensionView.info.widget_list.length }})
                    </div>
                    <div v-for="w in activeExtensionView.info.widget_list" :key="w.name" class="mv-mrapi-card">
                      <div class="mv-mrapi-card-head">
                        <code>widget {{ w.name }}</code>
                      </div>
                      <div v-if="w.props?.length" class="mv-mrapi-list">
                        <div v-for="p in w.props" :key="p.name" class="mv-mrapi-row">
                          <code>{{ p.name }}: {{ p.ty }}</code>
                          <span v-if="p.reactive" class="mv-mrapi-tag">reactive</span>
                        </div>
                      </div>
                    </div>
                  </div>

                  <!-- Composes -->
                  <div v-if="activeExtensionView.info?.composes?.length" class="mv-mrapi-section">
                    <div class="mv-mrapi-sec-title">
                      {{ zh ? '组件 Composes' : 'Composes' }} ({{ activeExtensionView.info.composes.length }})
                    </div>
                    <div class="mv-mrapi-card">
                      <div v-for="c in activeExtensionView.info.composes" :key="c.name" class="mv-mrapi-row">
                        <code class="mv-mrapi-sig">{{ c.signature }}</code>
                      </div>
                    </div>
                  </div>

                  <!-- Free Functions & Constants -->
                  <div v-if="activeExtensionView.info?.function_list?.length || activeExtensionView.info?.consts?.length" class="mv-mrapi-section">
                    <div class="mv-mrapi-sec-title">
                      {{ zh ? '函数与常量 Functions & Consts' : 'Functions & Consts' }}
                    </div>
                    <div class="mv-mrapi-card">
                      <div v-for="fnItem in (activeExtensionView.info.function_list || [])" :key="fnItem.path + '::' + fnItem.name" class="mv-mrapi-row">
                        <code class="mv-mrapi-sig">{{ fnItem.path ? `${fnItem.path}::` : '' }}{{ fnItem.signature }}</code>
                      </div>
                      <div v-for="c in (activeExtensionView.info.consts || [])" :key="c.path + '::' + c.name" class="mv-mrapi-row">
                        <code>const {{ c.path ? `${c.path}::` : '' }}{{ c.name }}: {{ c.ty }}</code>
                      </div>
                    </div>
                  </div>
                </div>
              </div>

              <div v-show="activeTab === 'diff'" class="mv-diff-wrap">
                <div class="mv-diff-head">
                  <span class="mv-stat-k">{{ zh ? `相对预设原码的变更 (${activeFile})` : `Changes vs Preset Base (${activeFile})` }}</span>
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
            </div>
          </div>

          <!-- Reversible Delete Undo Toast (6s window) -->
          <Transition name="mv-pop">
            <div v-if="deletedUndo" class="mv-undo-bar" role="status">
              <span>{{ zh ? `已删除 ${deletedUndo.path}` : `Deleted ${deletedUndo.path}` }}</span>
              <div class="mv-undo-actions">
                <button type="button" class="mv-undo-btn" @click="undoDeletedFile">
                  {{ zh ? '撤销' : 'Undo' }}
                </button>
                <button type="button" class="mv-undo-close" aria-label="Dismiss" @click="deletedUndo = null">×</button>
              </div>
            </div>
          </Transition>

          <MirvmDeviceLog
            v-if="isStudio && liveLink.connected.value"
            :zh="zh"
            :records="liveLink.logs.value"
            @clear="liveLink.clearLogs()"
          />

          <!-- Diagnostics & MCU Budget Bar -->
          <div class="mv-status-bar" :class="{ err: !report.ok || editorDiagnostics.length > 0 }">
            <template v-if="faultMode">
              <span class="mv-dot warn"></span>
              <span>{{ zh ? 'Mount Fault 演练中 · 运行时无 panic 安全隔离' : 'Mount Fault active · isolated & panic-free' }}</span>
            </template>
            <template v-else-if="!report.ok || editorDiagnostics.length">
              <span class="mv-dot err"></span>
              <div class="mv-diag-list">
                <button
                  v-for="(d, idx) in (editorDiagnostics.length ? editorDiagnostics : [{ file: activeFile, line: 1, col: 1, code: 'ERR', message: report.error }])"
                  :key="idx"
                  type="button"
                  class="mv-diag-item"
                  @click="jumpToDiagnostic(d)"
                >
                  <strong>{{ isMultiFile && d.file ? `${d.file}:` : '' }}L{{ d.line }}:{{ d.col }}</strong>
                  <span v-if="d.code">[{{ d.code }}]</span>
                  <span>{{ d.message }}</span>
                </button>
              </div>
            </template>
            <template v-else>
              <span class="mv-dot ok" :class="{ pulse: Boolean(hotReloadNotice) }"></span>
              <span v-if="hotReloadNotice" class="mv-reload-pill">
                {{ hotReloadNotice.models > 0
                  ? (zh ? `已热替换 · 保留 ${hotReloadNotice.models} 个 Model 状态` : `Hot-reloaded · ${hotReloadNotice.models} model${hotReloadNotice.models > 1 ? 's' : ''} kept`)
                  : (zh ? '已热替换' : 'Hot-reloaded') }}
              </span>
              <span v-else class="mv-budget-line">
                {{ report.mirx_bytes >= 1024 ? (report.mirx_bytes / 1024).toFixed(1) + ' KB' : report.mirx_bytes + ' B' }} .mirx · {{ frameStats.last_frame_us }} µs/f · {{ frameStats.entity_count }} nodes · 0 B/f
              </span>
              <span class="mv-editor-hint">
                {{ zh ? 'Tab 补全 · Alt+拖调值' : 'Tab snippets · Alt+Drag' }}
              </span>
            </template>
            <MirvmFormatButton
              v-if="activeTab === 'code' && activeFile.endsWith('.rs') && formatSource"
              :key="activeFile"
              ref="formatButton"
              :zh="zh"
              :format="() => cmEditor.format(formatSource)"
            />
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

        <!-- RIGHT PANE: Stage Main (Preview Strip + Canvas + Dock) + Inspector (Bottom Drawer OR Right Studio Sidebar!) -->
        <div ref="stagePane" class="mv-stage-pane" :class="{ 'mv-dock-right': isDockedRight }" :data-status="status">
          <div class="mv-stage-main">
          <!-- Full-width #[preview] Tab Strip (SwiftUI per-file auto-follow + Xcode Pin!) -->
          <div class="mv-preview-strip">
            <span
              v-if="isMultiFile && previewStripMeta.sourceFile"
              class="mv-preview-source-pill"
              :class="previewStripMeta.mode"
              :title="previewStripMeta.mode === 'pinned'
                ? (zh ? `已锁定 ${previewStripMeta.sourceFile} 的预览` : `Pinned to ${previewStripMeta.sourceFile}`)
                : previewStripMeta.mode === 'sticky'
                  ? (zh ? `${activeFile} 未声明 #[preview]，保持显示 ${previewStripMeta.sourceFile}` : `${activeFile} has no #[preview]; showing ${previewStripMeta.sourceFile}`)
                  : (zh ? `跟随当前文件 ${previewStripMeta.sourceFile} 的 #[preview]` : `Following #[preview]s in ${previewStripMeta.sourceFile}`)"
            >
              {{ previewStripMeta.sourceFile }}
            </span>
            <div class="mv-preview-tabs" role="tablist">
              <button
                v-for="item in previewStripMeta.items"
                :key="item.preview.name + '-' + item.idx"
                type="button"
                role="tab"
                class="mv-preview-tab"
                :class="{ active: !matrixMode && activePreviewIdx === item.idx }"
                @click="matrixMode = false; syncMatrixLiveLoop(); selectPreviewVariant(item.idx)"
              >
                <span>{{ item.preview.name }}</span>
                <span class="mv-preview-tab-dim">{{ item.preview.width }}×{{ item.preview.height }}</span>
              </button>
            </div>
            <div
              v-if="activeSwapVariants.length"
              class="mv-hotswap-seg"
              role="group"
              :aria-label="zh ? 'OTA 热替换版本切换' : 'Live OTA hot-swap version'"
              :title="zh ? '一键原子热替换模块源码并保留当前 Model 运行时状态' : 'Atomically hot-swap module source while preserving live Model state'"
            >
              <button
                v-for="v in activeSwapVariants"
                :key="v.id"
                type="button"
                class="mv-hotswap-btn"
                :class="{ active: activeSwapVariantId === v.id }"
                @click="swapModuleVariant(v)"
              >
                {{ zh ? v.zh : v.en }}
              </button>
            </div>
            <button
              v-if="isMultiFile && report.previews?.length"
              type="button"
              class="mv-pin-toggle"
              :class="{ active: pinnedPreviewIdx != null }"
              :aria-pressed="pinnedPreviewIdx != null"
              :title="pinnedPreviewIdx != null
                ? (zh ? '取消固定：切回自动跟随当前文件的 #[preview]' : 'Unpin preview: resume following active file')
                : (zh ? '固定当前预览：切换编辑其他文件时不切画布' : 'Pin current preview while editing other files')"
              @click="togglePinPreview"
            >
              <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <path d="M9.8 2.2l4 4-1.4 1.4-1.2-.4-2.5 2.5.4 1.6-1.1 1.1-2.3-2.3-2.9 2.9-.8-.8 2.9-2.9L2.6 7l1.1-1.1 1.6.4 2.5-2.5-.4-1.2L9.8 2.2z" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" :fill="pinnedPreviewIdx != null ? 'currentColor' : 'none'" />
              </svg>
            </button>
            <button
              v-if="hasMultiPreviews"
              type="button"
              class="mv-matrix-toggle"
              :class="{ active: matrixMode }"
              :title="zh ? '预览矩阵：同屏并排对比当前项目声明的所有 #[preview] 变体' : 'Preview Matrix: compare all #[preview] variants side-by-side'"
              @click="toggleMatrixMode"
            >
              <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                <rect x="2" y="2" width="5" height="5" rx="1.2" stroke="currentColor" stroke-width="1.4" />
                <rect x="9" y="2" width="5" height="5" rx="1.2" stroke="currentColor" stroke-width="1.4" />
                <rect x="2" y="9" width="5" height="5" rx="1.2" stroke="currentColor" stroke-width="1.4" />
                <rect x="9" y="9" width="5" height="5" rx="1.2" stroke="currentColor" stroke-width="1.4" />
              </svg>
              <span>{{ report.previews.length }}</span>
            </button>
          </div>

          <!-- Center Stage Area (smooth animated transitions between Single / 3D / Matrix) -->
          <div class="mv-stage-body">
            <!-- Animated Multi-Variant Matrix Grid -->
            <Transition name="mv-stage-swap">
              <div v-if="matrixMode && hasMultiPreviews" class="mv-matrix-overlay">
                <div class="mv-matrix-basis">
                  <span class="mv-basis-dot"></span>
                  <span>
                    {{ zh
                      ? `基于当前模块声明的 ${report.previews.length} 个 #[preview] 变体（MRVM Previews 段）· 点击卡片切入实时交互`
                      : `Driven by ${report.previews.length} declared #[preview] variants (MRVM Previews section) · click any tile to inspect` }}
                  </span>
                </div>
                <div class="mv-matrix-grid">
                  <div
                    v-for="(p, idx) in report.previews"
                    :key="p.name + '-tile-' + idx"
                    class="mv-matrix-card"
                    :class="{ active: activePreviewIdx === idx }"
                    :style="{ '--tile-idx': idx }"
                    @click="matrixMode = false; syncMatrixLiveLoop(); selectPreviewVariant(idx)"
                  >
                    <div class="mv-matrix-head">
                      <strong>{{ p.name }}</strong>
                      <span>{{ p.width }}×{{ p.height }} · {{ p.theme || livePalette.theme_id }}</span>
                    </div>
                    <canvas
                      :ref="el => { if (el) matrixCanvases[idx] = el; }"
                      class="mv-matrix-canvas"
                    ></canvas>
                  </div>
                </div>
              </div>
            </Transition>

            <!-- Live 3D Exploded UI Inspector Overlay (uinspy style) -->
            <Transition name="mv-stage-swap">
              <MirvmInspect3D
                v-if="inspect3d && !matrixMode"
                class="mv-3d-overlay"
                :nodes="xrayNodes"
                :source-canvas="canvas"
                :canvas-width="stageCanvasSize.w"
                :canvas-height="stageCanvasSize.h"
                :selected-entity="selectedEntityId"
                :zh="zh"
                :dark="previewDark"
                @select-node="node => selectInspectedNode(node, true)"
                @hover-node="node => { xrayHovered = node; }"
              />
            </Transition>

            <MirvmDeviceFrame
              :device="deviceFrame"
              :device-name="liveLink.deviceName.value"
              :live-frame="liveDeviceFrame"
              :show-safe-area="xrayEnabled"
              :zh="zh"
              :class="{ 'mv-stage-hidden': matrixMode || inspect3d }"
              @resize="onPreviewResize"
            >
              <canvas
                ref="canvas"
                tabindex="0"
                :class="{
                  'mv-power-dimmed': previewPowerLevel === 1,
                  'mv-power-ambient': previewPowerLevel === 2,
                  'mv-power-standby': previewPowerLevel >= 3,
                }"
                :aria-label="zh ? 'mirvm 实时渲染画布' : 'mirvm live render canvas'"
                @pointerdown="onCanvasLivePointerDown"
                @pointermove="onCanvasLivePointerMove"
                @pointerup="onCanvasLivePointerUp"
                @pointercancel="onCanvasLivePointerUp"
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
                  v-for="node in xrayNodes.filter(n => n.depth >= 2 && n.w > 0 && n.h > 0)"
                  :key="'wf-' + node.entity"
                  class="mv-xray-wire"
                  :style="{
                    left: node.x + 'px',
                    top: node.y + 'px',
                    width: node.w + 'px',
                    height: node.h + 'px',
                  }"
                ></div>
                <div
                  v-if="xraySelectedNode && (!xrayHovered || xrayHovered.entity !== xraySelectedNode.entity)"
                  class="mv-xray-box mv-xray-selected"
                  :style="{
                    left: xraySelectedNode.x + 'px',
                    top: xraySelectedNode.y + 'px',
                    width: xraySelectedNode.w + 'px',
                    height: xraySelectedNode.h + 'px',
                  }"
                ></div>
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
                    {{ xrayHovered.kind }}{{ xrayHovered.id ? ` #${xrayHovered.id}` : '' }} · {{ Math.round(xrayHovered.w) }}×{{ Math.round(xrayHovered.h) }}<template v-if="visibleCompCount(xrayHovered)"> · {{ visibleCompCount(xrayHovered) }}c</template>
                  </span>
                </div>
              </div>
            </MirvmDeviceFrame>

            <div v-if="!matrixMode && !isCompact" class="mv-stage-dock">
              <MirvmDevicePicker :device="deviceFrame" :live-frame="liveDeviceFrame" :zh="zh" @select="setDeviceFrame" />
              <button
                type="button"
                class="mv-dock-icon standalone"
                :class="{ active: displayRotation !== 0 }"
                :title="zh ? `旋转画布 90°（当前 ${displayRotation * 90}°）` : `Rotate display 90° (${displayRotation * 90}°)`"
                :aria-label="zh ? '旋转画布 90°' : 'Rotate display 90°'"
                @click="rotateStage90"
              >
                <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <path d="M12.6 5.2A5.2 5.2 0 1 0 13.1 9" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" />
                  <path d="M10.4 5.2h2.6V2.6" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" />
                </svg>
              </button>
              <span class="mv-dock-sep" aria-hidden="true"></span>
              <label class="mv-dock-render" :class="{ sw: effectiveRenderMode !== 'web' }" :title="renderDockTooltip">
                <select
                  class="mv-dock-render-select"
                  :value="selectedDockRenderValue"
                  :aria-label="zh ? '渲染模式' : 'Render mode'"
                  @change="onDockRenderModeChange"
                >
                  <option v-if="deviceFrame === 'live' && liveDeviceFrame" value="auto">
                    {{ zh ? `真机 @${liveDeviceFrame.scaleTag} ${liveDeviceFrame.colorFormatLabel}` : `Live @${liveDeviceFrame.scaleTag} ${liveDeviceFrame.colorFormatLabel}` }}
                  </option>
                  <option v-for="opt in RENDER_MODE_OPTIONS" :key="opt.id" :value="opt.id">
                    {{ opt.label }}
                  </option>
                </select>
              </label>
              <label
                class="mv-dock-render"
                :class="{ sw: previewPowerLevel !== 0 }"
                :title="zh ? '预览系统功耗状态（Active / Dimmed / Ambient / Standby）' : 'Preview system PowerLevel (Active / Dimmed / Ambient / Standby)'"
              >
                <select
                  class="mv-dock-render-select"
                  :value="previewPowerLevel"
                  :aria-label="zh ? '功耗状态' : 'Power level'"
                  @change="onDockPowerLevelChange"
                >
                  <option v-for="opt in POWER_LEVEL_OPTIONS" :key="opt.id" :value="opt.id">
                    {{ zh ? opt.zh : opt.en }}
                  </option>
                </select>
              </label>
              <span class="mv-dock-sep" aria-hidden="true"></span>

              <!-- Preview Canvas Theme Toggle (Dark / Light independently of docs site!) -->
              <button
                type="button"
                class="mv-dock-icon standalone"
                :title="previewDark ? (zh ? '预览画布主题：深色（点击切浅色）' : 'Preview theme: Dark (click for Light)') : (zh ? '预览画布主题：浅色（点击切深色）' : 'Preview theme: Light (click for Dark)')"
                @click="setPreviewTheme(!previewDark)"
              >
                <svg v-if="previewDark" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <path d="M12.8 9.8A5.2 5.2 0 1 1 6.2 3.2a4.2 4.2 0 0 0 6.6 6.6z" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round" />
                </svg>
                <svg v-else width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <circle cx="8" cy="8" r="3" stroke="currentColor" stroke-width="1.4" />
                  <path d="M8 2v1.4M8 12.6V14M2 8h1.4M12.6 8H14M3.8 3.8l1 1M11.2 11.2l1 1M12.2 3.8l-1 1M4.8 11.2l-1 1" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
                </svg>
              </button>

              <span class="mv-dock-sep" aria-hidden="true"></span>

              <!-- 2D & 3D (uinspy) Live Inspect Icons -->
              <div class="mv-seg-group" role="group" :aria-label="zh ? '元素检查' : 'Inspectors'">
                <button
                  type="button"
                  class="mv-dock-icon inspect"
                  :class="{ active: xrayEnabled }"
                  :title="zh ? '2D 元素检查：悬停查看盒模型，点击任意控件跳转源码' : '2D Inspect: hover box-model, click any widget to jump to source'"
                  @click="toggleXray"
                >
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <path d="M2.5 5.5V3.5a1 1 0 0 1 1-1h2M10.5 2.5h2a1 1 0 0 1 1 1v2M13.5 10.5v2a1 1 0 0 1-1 1h-2M5.5 13.5h-2a1 1 0 0 1-1-1v-2" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" />
                    <path d="M6.8 6.8l4.2 1.6-1.9.7-.7 1.9-1.6-4.2z" fill="currentColor" />
                  </svg>
                </button>
                <button
                  type="button"
                  class="mv-dock-icon inspect"
                  :class="{ active: inspect3d }"
                  :title="zh ? '3D 分层透视 (uinspy)：拖动旋转、滚轮缩放、点击任意层级跳转源码' : '3D Exploded View (uinspy): orbit, zoom, click any layer to jump'"
                  @click="toggleInspect3D"
                >
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <path d="M8 2L14 5.2L8 8.4L2 5.2L8 2z" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round" />
                    <path d="M2 8.2L8 11.4L14 8.2" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" />
                    <path d="M2 11.2L8 14.4L14 11.2" stroke="currentColor" stroke-width="1.35" stroke-linecap="round" stroke-linejoin="round" opacity="0.65" />
                  </svg>
                </button>
              </div>

              <span class="mv-dock-sep" aria-hidden="true"></span>

              <!-- Motion & Time Icons (Fixed-width, zero shift: Play/Pause + Snail 0.25x + Step +16ms) -->
              <div class="mv-seg-group" role="group" :aria-label="zh ? '动画时间轴' : 'Motion timeline'">
                <button
                  type="button"
                  class="mv-dock-icon"
                  :class="{ active: paused }"
                  :title="paused ? (zh ? '继续运行动画' : 'Resume animations') : (zh ? '暂停动画' : 'Pause animations')"
                  @click="togglePaused"
                >
                  <svg v-if="paused" width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <path d="M4.5 3.2L12.5 8L4.5 12.8V3.2z" fill="currentColor" />
                  </svg>
                  <svg v-else width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <rect x="4" y="3.2" width="2.8" height="9.6" rx="0.9" fill="currentColor" />
                    <rect x="9.2" y="3.2" width="2.8" height="9.6" rx="0.9" fill="currentColor" />
                  </svg>
                </button>
                <button
                  type="button"
                  class="mv-dock-icon slow"
                  :class="{ active: !paused && timeScale === 0.25 }"
                  :title="timeScale === 0.25 ? (zh ? '慢动作 0.25× 已开启（点击恢复 1×）' : 'Slow-mo 0.25× active (click for 1×)') : (zh ? '开启 0.25× 慢动作观察弹簧与过渡曲线' : 'Enable 0.25× slow-motion')"
                  @click="setSpeed(timeScale === 0.25 ? 1.0 : 0.25)"
                >
                  <!-- Cute crisp Snail SVG icon (zero layout shift on/off!) -->
                  <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
                    <path d="M3 17h14.5c2 0 3.5-1.4 3.5-3.2 0-1.1-.6-2.1-1.5-2.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" />
                    <circle cx="10.5" cy="12" r="5" stroke="currentColor" stroke-width="1.8" />
                    <path d="M10.5 12a2 2 0 1 0-2-2" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" />
                    <path d="M18.5 11.2L20.5 7.5M16.5 11.2L17.5 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" />
                  </svg>
                </button>
                <button
                  type="button"
                  class="mv-dock-icon"
                  :title="zh ? '单步推进 1 帧 (+16ms)' : 'Step forward 1 frame (+16ms)'"
                  @click="stepSingleFrame"
                >
                  <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                    <path d="M3.5 3.5L10 8L3.5 12.5V3.5z" fill="currentColor" />
                    <rect x="11" y="3.5" width="1.8" height="9" rx="0.7" fill="currentColor" />
                  </svg>
                </button>
              </div>
            </div>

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
          </div>
          </div>

          <!-- Resizable Runtime Inspector (Bottom Drawer in 2-col, Docked Right Sidebar in 3-col Studio; hidden in compact mode) -->
          <div
            v-if="!isCompact"
            class="mv-drawer"
            :class="{ open: drawerOpen, resizing: drawerResizing, 'dock-right': isDockedRight }"
            :style="isDockedRight ? { width: drawerOpen ? inspectorWidth + 'px' : '38px' } : undefined"
          >
            <!-- Drag Handle (vertical in bottom drawer, horizontal when docked right) -->
            <div
              class="mv-drawer-resizer"
              :title="isDockedRight
                ? (zh ? '左右拖动调节面板宽度（双击恢复默认）' : 'Drag left/right to resize sidebar (double-click to reset)')
                : (zh ? '上下拖动调节抽屉高度（双击恢复默认）' : 'Drag up/down to resize drawer (double-click to reset)')"
              @pointerdown.prevent="grabDrawerResizer"
              @pointermove="moveDrawerResizer"
              @pointerup="endDrawerResizer"
              @pointercancel="endDrawerResizer"
              @lostpointercapture="endDrawerResizer"
              @dblclick="resetDrawerHeight"
            >
              <span class="mv-resizer-pill"></span>
            </div>

            <div class="mv-drawer-bar">
              <div class="mv-drawer-tabs">
                <button
                  type="button"
                  class="mv-drawer-tab"
                  :class="{ active: drawerOpen && drawerTab === 'state' }"
                  :title="zh ? '实时编辑 #[model] 响应式状态' : 'Live #[model] state inspector'"
                  @click="toggleDrawer('state')"
                >
                  <span>{{ zh ? '状态' : 'State' }}</span>
                  <span v-if="activeModelCount" class="mv-drawer-badge">{{ activeModelCount }}</span>
                </button>
                <button
                  type="button"
                  class="mv-drawer-tab"
                  :class="{ active: drawerOpen && drawerTab === 'theme' }"
                  :title="zh ? '切换 ThemeId 与实时注入 ColorToken' : 'Switch ThemeId & inject live ColorTokens'"
                  @click="toggleDrawer('theme')"
                >
                  <span>{{ zh ? '主题' : 'Theme' }}</span>
                  <span v-if="scannedColorTokens.length" class="mv-drawer-badge">{{ scannedColorTokens.length }}</span>
                </button>
                <button
                  type="button"
                  class="mv-drawer-tab"
                  :class="{ active: drawerOpen && drawerTab === 'entity' }"
                  :title="zh ? '实体层级、匹配 Views 与完整 1-to-1 Components 面板' : 'Entity hierarchy, matched Views & 1-to-1 Components'"
                  @click="toggleDrawer('entity')"
                >
                  <span>{{ zh ? '节点' : 'Entity' }}</span>
                  <span v-if="frameStats.entity_count" class="mv-drawer-badge">{{ frameStats.entity_count }}</span>
                </button>
                <button
                  type="button"
                  class="mv-drawer-tab"
                  :class="{ active: drawerOpen && drawerTab === 'inspect' }"
                  :title="zh ? '.mirx 容器段与 MRVM 字节码反汇编' : '.mirx container sections & MRVM disassembly'"
                  @click="toggleDrawer('inspect')"
                >
                  .mirx
                </button>
              </div>
              <div class="mv-drawer-right">
                <button
                  type="button"
                  class="mv-drawer-fault"
                  :class="{ active: faultMode }"
                  :disabled="status !== 'ready'"
                  :title="zh ? '模拟缺失符号时的非 panic 安全故障画框' : 'Simulate non-panicking Mount Fault box'"
                  @click="triggerMountFault"
                >
                  {{ zh ? 'Fault' : 'Fault' }}
                </button>
                <button
                  type="button"
                  class="mv-drawer-chev"
                  :aria-label="drawerOpen ? 'Collapse inspector' : 'Expand inspector'"
                  @click="drawerOpen = !drawerOpen"
                >
                  {{ isDockedRight ? (drawerOpen ? '▸' : '◂') : (drawerOpen ? '▾' : '▴') }}
                </button>
              </div>
            </div>

            <div
              class="mv-drawer-content"
              :style="isDockedRight ? undefined : { height: drawerOpen ? drawerHeight + 'px' : '0px' }"
            >
              <div v-if="drawerOpen" class="mv-drawer-inner" :class="{ flush: drawerTab === 'entity' }">
                <!-- Live Editable Recursive Model Tree (powered by mirvm::inspect) -->
                <div v-if="drawerTab === 'state'" class="mv-state-grid">
                  <div v-if="!modelTree.nodes?.length" class="mv-empty">
                    {{ zh ? '当前模块无活跃的 #[model] 实例。' : 'No active #[model] slots in this module.' }}
                  </div>
                  <MirvmModelTree
                    v-for="node in modelTree.nodes"
                    :key="`${node.slot}:${node.generation}`"
                    :node="node"
                    :color-tokens="modelTree.color_tokens || []"
                    :flashed-fields="flashedFields"
                    :zh="zh"
                    @edit="onModelTreeEdit"
                  />
                </div>

                <!-- Live Scanned Theme & ColorToken Injector -->
                <div v-else-if="drawerTab === 'theme'" class="mv-theme-panel">
                  <div class="mv-theme-head">
                    <div class="mv-theme-switcher" role="group" :aria-label="zh ? '切换 Theme ID' : 'Select Theme ID'">
                      <button
                        v-for="tid in (livePalette.available_themes?.length ? livePalette.available_themes : ['dark', 'light'])"
                        :key="tid"
                        type="button"
                        class="mv-theme-pill"
                        :class="{ active: livePalette.theme_id === tid }"
                        @click="selectThemeById(tid)"
                      >
                        <i v-if="livePalette.theme_id === tid" class="mv-theme-dot" :style="{ background: liveTokenHexMap.get('Primary') || '#6f82ff' }"></i>
                        <span>{{ tid }}</span>
                      </button>
                    </div>
                    <div class="mv-theme-actions">
                      <form class="mv-custom-tok-form" @submit.prevent="injectCustomThemeToken">
                        <input
                          v-model="customTokenDraft"
                          type="text"
                          class="mv-custom-tok-input"
                          :placeholder="zh ? '+ 自定义 token…' : '+ custom token…'"
                        />
                      </form>
                      <button
                        v-if="overriddenTokenCount"
                        type="button"
                        class="mv-theme-btn"
                        @click="copyThemeOverridesRust"
                      >
                        {{ themeCodeCopied ? (zh ? '已复制' : 'Copied') : (zh ? '复制代码' : 'Copy Rust') }}
                      </button>
                      <button
                        v-if="overriddenTokenCount"
                        type="button"
                        class="mv-theme-btn warn"
                        @click="resetThemeTokens"
                      >
                        {{ zh ? `重置 (${overriddenTokenCount})` : `Reset (${overriddenTokenCount})` }}
                      </button>
                    </div>
                  </div>

                  <div v-if="scannedColorTokens.length" class="mv-tok-section">
                    <div class="mv-tok-sec-title">
                      {{ zh ? `源码扫描到的 ColorToken（点击实时调色注入 Theme）` : `Scanned from module.rs (click to edit live in Theme)` }}
                    </div>
                    <div class="mv-tok-grid">
                      <button
                        v-for="tok in scannedColorTokens"
                        :key="'scan-' + tok.name"
                        type="button"
                        class="mv-tok-card"
                        :class="{ overridden: tok.overridden }"
                        @click="openThemeTokenPicker(tok, $event)"
                      >
                        <span class="mv-tok-swatch" :style="{ background: tok.hex }"></span>
                        <span class="mv-tok-meta">
                          <strong>{{ tok.custom ? `custom("${tok.name}")` : tok.name }}</strong>
                          <small>{{ tok.hex }}</small>
                        </span>
                        <span class="mv-tok-count" :title="zh ? `第 ${tok.lines.join(', ')} 行引用` : `Used on lines ${tok.lines.join(', ')}`">×{{ tok.count }}</span>
                      </button>
                    </div>
                  </div>

                  <div v-if="otherThemeTokens.length" class="mv-tok-section">
                    <div class="mv-tok-sec-title">{{ zh ? '其他 Theme ColorToken' : 'Other Theme Tokens' }}</div>
                    <div class="mv-tok-grid">
                      <button
                        v-for="tok in otherThemeTokens"
                        :key="'all-' + tok.name"
                        type="button"
                        class="mv-tok-card subtle"
                        :class="{ overridden: tok.overridden }"
                        @click="openThemeTokenPicker(tok, $event)"
                      >
                        <span class="mv-tok-swatch" :style="{ background: tok.hex }"></span>
                        <span class="mv-tok-meta">
                          <strong>{{ tok.custom ? `custom("${tok.name}")` : tok.name }}</strong>
                          <small>{{ tok.hex }}</small>
                        </span>
                      </button>
                    </div>
                  </div>
                </div>

                <!-- Full Entity / View / 1-to-1 Component Inspector -->
                <MirvmEntityInspector
                  v-else-if="drawerTab === 'entity'"
                  :nodes="xrayNodes"
                  :selected-entity="selectedEntityId"
                  :zh="zh"
                  @select-entity="selectEntityFromTree"
                  @jump-source="jumpToInspectedNode"
                />

                <!-- Redesigned .mirx Visual Container & MRVM Bytecode Inspector -->
                <MirvmMirxInspector
                  v-else
                  :report="report"
                  :zh="zh"
                  @select-preview="idx => { matrixMode = false; inspect3d = false; syncMatrixLiveLoop(); selectPreviewVariant(idx); }"
                />
              </div>
            </div>
          </div>
        </div>
      </div>

      <footer v-if="!isStudio && !isCompact" class="lesson-footer mv-footer">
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

    <!-- Centered Project & Example Gallery Modal with Live WASM Card Previews -->
    <MirvmProjectModal
      :open="presetPickerOpen"
      :ready="status === 'ready'"
      :is-studio="isStudio"
      :zh="zh"
      :dark="isDark"
      :presets="PRESETS"
      :categories="PRESET_CATEGORIES"
      :starters="STUDIO_STARTERS"
      :projects="studioProjects"
      :preset-drafts="presetDrafts"
      :active-preset-id="activePreset"
      :active-project-id="activeProjectId"
      :fault-mode="faultMode"
      :challenge-done="challengeDone"
      :render-thumb="renderSourceThumbnailDataUrl"
      @close="presetPickerOpen = false"
      @select-preset="selectPreset"
      @select-project="openStudioProject"
      @create-starter="createProjectFromStarter"
      @fork-current="forkCurrentAsProject"
      @rename-project="handleModalRenameProject"
      @duplicate-project="proj => cloneProjectItem(proj)"
      @delete-project="proj => removeProjectItem(proj)"
    />

    <!-- Custom Multi-Color-Space Picker Popover (HEX / RGB / HSL / HSV / OKLCH / ColorToken + Live Theme Injection) -->
    <Transition name="mv-pop">
      <MirvmColorPicker
        v-if="colorPicker"
        :color="colorPicker.color"
        :raw-text="colorPicker.rawText"
        :is-token="colorPicker.isToken"
        :token-name="colorPicker.tokenName || ''"
        :initial-target="colorPicker.initialTarget || 'literal'"
        :allow-target-switch="Boolean(colorPicker.allowTargetSwitch)"
        :tokens="activeColorTokens"
        :dark="isDark"
        :top="colorPicker.top"
        :left="colorPicker.left"
        :zh="zh"
        @pick-color="applyPickedColor"
        @pick-token="applyPickedColorToken"
        @override-token="applyOverrideThemeToken"
        @close="colorPicker = null"
      />
    </Transition>
  </div>
</template>

<style>
html.mv-lock-scroll {
  overflow: hidden !important;
}
</style>

<style scoped>
.mv-host { position: relative; margin: 22px 0 30px; }
.mv-host.mv-mode-studio { margin: 0; }
.mv-host.mv-mode-compact { margin: 0; }
.mv-scrim { position: fixed; inset: 0; z-index: 199; background: rgba(10, 12, 18, 0.52); backdrop-filter: blur(6px); }
.mv-studio { --preview-height: clamp(260px, 42vh, 380px); display: flex; flex-direction: column; margin: 0; overflow: visible; }
.mv-studio.mv-mode-studio {
  height: calc(100dvh - var(--vp-nav-height, 64px));
  min-height: 540px;
  border: 0;
  border-radius: 0;
  box-shadow: none;
  --preview-height: clamp(280px, 54vh, 620px);
}
.mv-studio.mv-mode-studio .mv-topbar { border-radius: 0; }
.mv-studio.mv-mode-studio .mv-panes { flex: 1 1 0; height: auto; min-height: 0; }
.mv-studio.mv-mode-compact .mv-panes { height: 430px; min-height: 380px; }
.mv-studio.mv-expanded { position: fixed; inset: 0; z-index: 200; width: 100vw; height: 100dvh; margin: 0; border: 0; border-radius: 0; --preview-height: clamp(320px, 60vh, 660px); }

/* Compact Mode Quick Pills & Studio Link */
.mv-compact-pills { display: flex; align-items: center; gap: 4px; overflow-x: auto; scrollbar-width: none; }
.mv-compact-pills::-webkit-scrollbar { display: none; }
.mv-compact-pill {
  height: 27px;
  padding: 0 10px;
  border-radius: 7px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--site-muted);
  font: 550 12px/1 var(--font-ui, sans-serif);
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease, border-color 120ms ease;
}
.mv-compact-pill:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-compact-pill.active {
  background: var(--site-panel-2);
  color: var(--site-ink);
  border-color: var(--site-rule-strong);
}
.mv-studio-link { text-decoration: none !important; }
.mv-saved-pill {
  padding: 2px 7px;
  border-radius: 999px;
  background: rgba(34, 197, 94, 0.14);
  color: #22c55e;
  font: 600 10.5px/1.3 var(--font-ui, sans-serif);
}
.mv-preset-dot.project { background: #a855f7; }
.mv-studio-quick {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 6px 8px;
  border-bottom: 1px solid var(--site-rule);
  flex-wrap: wrap;
}
.mv-studio-new-btn {
  height: 24px;
  padding: 0 8px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease;
}
.mv-studio-new-btn:hover { border-color: var(--vp-c-brand-1); background: var(--site-hover); }
.mv-studio-new-btn.fork { margin-left: auto; color: var(--vp-c-brand-1); border-color: color-mix(in srgb, var(--vp-c-brand-1) 42%, transparent); }
.mv-proj-row { cursor: pointer; }
.mv-proj-actions { display: inline-flex; align-items: center; gap: 2px; margin-left: auto; opacity: 0.72; }
.mv-proj-row:hover .mv-proj-actions { opacity: 1; }
.mv-proj-act {
  width: 20px;
  height: 20px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--site-muted);
  font-size: 11px;
  cursor: pointer;
}
.mv-proj-act:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-proj-act.danger:hover { background: rgba(239, 68, 68, 0.16); color: #ef4444; }
.mv-proj-rename-input {
  width: 100%;
  height: 24px;
  padding: 0 6px;
  border-radius: 5px;
  border: 1px solid var(--vp-c-brand-1);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 550 12px/1 var(--font-ui, sans-serif);
  outline: none;
}
.mv-preset-draft-dot { color: var(--vp-c-brand-1); font-size: 9px; margin-left: auto; }
.mv-shared-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--site-rule);
  background: color-mix(in srgb, var(--vp-c-brand-1) 10%, var(--site-panel-2));
  font: 500 12px/1.3 var(--font-ui, sans-serif);
  color: var(--site-ink);
}
.mv-shared-actions { display: flex; align-items: center; gap: 6px; }
.mv-studio.mv-drop-active { outline: 2px dashed var(--vp-c-brand-1); outline-offset: -3px; }
.mv-drop-overlay.mv-drop-global { position: absolute; inset: 0; z-index: 95; }

/* Visible Studio Notification Toast (media conversion, .mrapi import, pin status, errors) */
.mv-studio-toast {
  position: absolute;
  left: 50%;
  bottom: 18px;
  transform: translateX(-50%);
  z-index: 98;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  max-width: min(560px, calc(100% - 32px));
  padding: 8px 12px;
  border-radius: 10px;
  border: 1px solid var(--site-rule-strong);
  background: var(--vp-c-bg-elv, #181a20);
  color: var(--site-ink);
  font: 550 12px/1.35 var(--font-ui, sans-serif);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.36);
}
.mv-studio-toast.ok { border-color: rgba(34, 197, 94, 0.45); }
.mv-studio-toast.err { border-color: rgba(239, 68, 68, 0.55); color: #fca5a5; }
.mv-studio-toast-dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  flex: 0 0 auto;
  background: var(--vp-c-brand-1);
}
.mv-studio-toast.ok .mv-studio-toast-dot { background: #22c55e; }
.mv-studio-toast.err .mv-studio-toast-dot { background: #ef4444; }
.mv-studio-toast-text { overflow-wrap: anywhere; }
.mv-studio-toast-close {
  border: 0;
  background: transparent;
  color: var(--site-muted);
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
  padding: 0 2px;
}
.mv-studio-toast-close:hover { color: var(--site-ink); }

/* File Explorer Toggle Pending-Extension Badge & Inline Sync Chip */
.mv-tree-toggle { position: relative; }
.mv-tree-toggle-dot {
  position: absolute;
  top: 4px;
  right: 4px;
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: var(--vp-c-brand-1);
  box-shadow: 0 0 0 1.5px var(--site-panel);
}
.mv-tree-dot.ext-remote { background: #22c55e; }
.mv-tree-ext-remote { cursor: default; }
.mv-tree-inline-act {
  margin-left: auto;
  height: 18px;
  padding: 0 6px;
  border-radius: 4px;
  border: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 55%, var(--site-rule-strong));
  background: color-mix(in srgb, var(--vp-c-brand-1) 16%, transparent);
  color: var(--vp-c-brand-1);
  font: 600 9.5px/16px var(--font-ui, sans-serif);
  cursor: pointer;
  flex: 0 0 auto;
}
.mv-tree-inline-act:hover { background: var(--vp-c-brand-1); color: #fff; }

/* Contextual Device Pin Popover (rendered only when connected & supported) */
.mv-pin-wrap { position: relative; display: inline-flex; align-items: center; }
.mv-pin-popover {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 82;
  width: 244px;
  padding: 10px;
  border-radius: 11px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel, #14171f);
  box-shadow: 0 14px 34px rgba(0, 0, 0, 0.34);
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.mv-pin-pop-head { display: flex; flex-direction: column; gap: 2px; }
.mv-pin-pop-head strong { font: 600 12px/1.25 var(--font-ui, sans-serif); color: var(--site-ink); }
.mv-pin-pop-head span { font: 450 11px/1.35 var(--font-ui, sans-serif); color: var(--site-muted); }
.mv-pin-pop-actions { display: flex; gap: 6px; }
.mv-pin-pop-actions .mv-btn { flex: 1 1 0; justify-content: center; height: 27px; font-size: 11px; }
.mv-pin-pop-status {
  font: 500 10.5px/1.35 var(--font-mono);
  padding: 5px 7px;
  border-radius: 6px;
}
.mv-pin-pop-status.ok { color: #22c55e; background: rgba(34, 197, 94, 0.12); }
.mv-pin-pop-status.err { color: #f87171; background: rgba(239, 68, 68, 0.12); }

/* Read-only .mrapi Extension API Inspector Tab */
.mv-mrapi-wrap { align-items: flex-start; overflow-y: auto; }
.mv-mrapi-inspector {
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: 12px;
  padding: 4px 2px 18px;
}
.mv-mrapi-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.mv-mrapi-title { display: inline-flex; align-items: center; gap: 7px; flex-wrap: wrap; }
.mv-mrapi-title strong { font: 700 14px/1.2 var(--font-mono); color: var(--site-ink); }
.mv-mrapi-pill {
  padding: 2px 6px;
  border-radius: 5px;
  background: var(--site-panel-2);
  border: 1px solid var(--site-rule-strong);
  font: 600 10px/1.2 var(--font-mono);
  color: var(--site-muted);
}
.mv-mrapi-pill.ok { color: #22c55e; border-color: rgba(34, 197, 94, 0.35); background: rgba(34, 197, 94, 0.12); }
.mv-mrapi-pill.warn { color: #f59e0b; border-color: rgba(245, 158, 11, 0.35); background: rgba(245, 158, 11, 0.12); }
.mv-mrapi-head-actions { display: inline-flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.mv-mrapi-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 10px;
  font: 500 11px/1.3 var(--font-mono);
  color: var(--site-muted);
}
.mv-mrapi-use {
  padding: 7px 10px;
  border-radius: 8px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  font: 550 11.5px/1.4 var(--font-mono);
  color: var(--site-blue-ink);
  overflow-x: auto;
}
.mv-mrapi-section { display: flex; flex-direction: column; gap: 7px; }
.mv-mrapi-sec-title {
  font: 700 10.5px/1.2 var(--font-mono);
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--site-muted);
}
.mv-mrapi-card {
  border-radius: 9px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  padding: 9px 11px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.mv-mrapi-card-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}
.mv-mrapi-card-head code { font: 650 12px/1.3 var(--font-mono); color: var(--site-ink); }
.mv-mrapi-count { margin-left: auto; font: 500 10px/1.2 var(--font-mono); color: var(--site-muted); }
.mv-mrapi-tag {
  padding: 1px 5px;
  border-radius: 4px;
  background: rgba(128, 128, 128, 0.15);
  font: 600 9.5px/1.3 var(--font-mono);
  color: var(--site-muted);
}
.mv-mrapi-tag.singleton { background: rgba(56, 189, 248, 0.15); color: #38bdf8; }
.mv-mrapi-list { display: flex; flex-direction: column; gap: 3px; }
.mv-mrapi-list.methods { padding-top: 5px; border-top: 1px dashed var(--site-rule-strong); }
.mv-mrapi-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font: 500 11px/1.45 var(--font-mono);
  color: var(--site-ink);
}
.mv-mrapi-row-code { display: inline-flex; align-items: center; gap: 5px; flex-wrap: wrap; }
.mv-mrapi-attr {
  padding: 0 4px;
  border-radius: 3px;
  background: rgba(167, 139, 250, 0.16);
  color: #a78bfa;
  font: 600 9.5px/1.4 var(--font-mono);
}
.mv-mrapi-attr.owned { background: rgba(52, 211, 153, 0.16); color: #34d399; }
.mv-mrapi-sig { color: var(--site-blue-ink); word-break: break-word; }
.mv-mrapi-chips { display: flex; flex-wrap: wrap; gap: 5px; }
.mv-mrapi-chip {
  padding: 2px 6px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  font: 500 10.5px/1.3 var(--font-mono);
  color: var(--site-ink);
}

/* Stage Main + Docked Right 3-Column Studio Inspector */
.mv-stage-main {
  flex: 1 1 0;
  min-width: 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
  position: relative;
}
.mv-stage-pane.mv-dock-right {
  flex-direction: row;
}
.mv-drawer.dock-right {
  position: relative;
  flex: 0 0 auto;
  height: 100%;
  display: flex;
  flex-direction: column;
  border-top: 0;
  border-left: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  transition: width 180ms ease;
}
.mv-drawer.dock-right.resizing { transition: none; }
.mv-drawer.dock-right .mv-drawer-resizer {
  position: absolute;
  top: 0;
  bottom: 0;
  left: -4px;
  width: 8px;
  height: auto;
  cursor: col-resize;
  z-index: 8;
}
.mv-drawer.dock-right .mv-resizer-pill {
  width: 3px;
  height: 36px;
}
.mv-drawer.dock-right .mv-drawer-bar {
  flex: 0 0 auto;
  height: 36px;
  border-bottom: 1px solid var(--site-rule);
}
.mv-drawer.dock-right:not(.open) .mv-drawer-bar {
  height: 100%;
  flex-direction: column;
  justify-content: flex-start;
  padding: 8px 4px;
  border-bottom: 0;
}
.mv-drawer.dock-right:not(.open) .mv-drawer-tabs,
.mv-drawer.dock-right:not(.open) .mv-drawer-fault {
  display: none;
}
.mv-drawer.dock-right .mv-drawer-content {
  flex: 1 1 0;
  min-height: 0;
  height: auto !important;
  overflow: hidden;
  transition: none;
}
.mv-drawer.dock-right:not(.open) .mv-drawer-content {
  display: none;
}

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
.mv-topbar-left { display: flex; align-items: center; gap: 7px; flex: 1 1 0; min-width: 0; }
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
.mv-preset-current { max-width: 146px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv-preset-count { padding: 1px 5px; border-radius: 999px; background: color-mix(in srgb, var(--site-rule-strong) 55%, transparent); font: 600 10px/1.3 var(--font-mono); color: var(--site-muted); }
.mv-caret { color: var(--site-muted); transition: transform 160ms ease; }
.mv-preset-trigger.open .mv-caret { transform: rotate(180deg); }

.mv-preset-popover {
  position: absolute;
  top: calc(100% + 6px);
  left: 0;
  z-index: 60;
  width: min(310px, 100cqw - 20px);
  max-height: 410px;
  display: flex;
  flex-direction: column;
  border-radius: 12px;
  border: 1px solid var(--site-rule-strong);
  background: var(--vp-c-bg-elv, #181a20);
  box-shadow: 0 18px 44px rgba(0, 0, 0, 0.34);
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

/* Collapsible File Tree Toggle + File Tabs */
.mv-tree-toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 27px;
  height: 27px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--site-muted);
  cursor: pointer;
  flex: 0 0 auto;
  transition: background-color 120ms ease, color 120ms ease;
}
.mv-tree-toggle:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-tree-toggle.active { color: var(--vp-c-brand-1); background: var(--site-blue-wash); }

.mv-code-tabs { display: flex; align-items: center; gap: 2px; flex: 1 1 0; min-width: 64px; overflow-x: auto; scrollbar-width: none; }
.mv-code-tabs::-webkit-scrollbar { display: none; }
.mv-code-tab {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 27px;
  padding: 0 9px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--site-muted);
  font: 550 11.5px/1 var(--font-mono);
  white-space: nowrap;
  flex: 0 0 auto;
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mv-code-tab:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-code-tab.active { background: var(--site-panel-2); color: var(--site-ink); box-shadow: inset 0 0 0 1px var(--site-rule-strong); }
.mv-code-tab.has-err { color: #f87171; }
.mv-code-tab.generated { opacity: 0.78; font-style: italic; }
.mv-code-tab.generated.active { opacity: 1; font-style: normal; }
.mv-code-tab.mv-add-file-tab { width: 24px; padding: 0; justify-content: center; font-size: 14px; font-weight: 500; }
.mv-code-tab.dirty small { margin-left: 3px; color: var(--vp-c-brand-1); }
.mv-tab-err-dot { width: 6px; height: 6px; border-radius: 50%; background: #ef4444; flex: 0 0 auto; }
.mv-tab-sep { width: 1px; height: 14px; margin: 0 3px; background: var(--site-rule); flex: 0 0 auto; }

/* Action Buttons */
.mv-btn { display: inline-flex; align-items: center; justify-content: center; gap: 4px; height: 28px; padding: 0 9px; border: 1px solid var(--site-rule-strong); border-radius: 8px; background: var(--site-panel); color: var(--site-ink); font: 550 11.5px/1 var(--font-ui, sans-serif); cursor: pointer; transition: background-color 130ms ease, border-color 130ms ease, color 130ms ease; }
.mv-btn.mv-icon-btn { width: 28px; padding: 0; }
.mv-btn:disabled { opacity: 0.45; cursor: not-allowed; }
.mv-btn.subtle:hover:not(:disabled) { background: var(--site-hover); }
.mv-btn.subtle.active { border-color: color-mix(in srgb, var(--vp-c-brand-1) 50%, var(--site-rule-strong)); background: var(--site-blue-wash); color: var(--site-blue-ink); }
.mv-btn.warn { color: #d9534f; border-color: rgba(217, 83, 79, 0.36); }
.mv-btn.primary { background: var(--vp-c-brand-1); border-color: var(--vp-c-brand-1); color: #fff; }
.mv-btn kbd { padding: 1px 4px; border-radius: 4px; background: rgba(255, 255, 255, 0.18); font: 600 10px/1.3 var(--font-mono); }

/* SwiftUI-style Auto-Sync Play/Pause + Instant Reload Split Pill */
.mv-reload-group {
  display: inline-flex;
  align-items: stretch;
  height: 28px;
  border-radius: 8px;
  overflow: hidden;
  border: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 65%, var(--site-rule-strong));
}
.mv-reload-auto {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  width: 34px;
  padding: 0;
  border: 0;
  border-right: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 30%, var(--site-rule-strong));
  background: var(--site-panel-2);
  color: var(--site-muted);
  cursor: pointer;
  transition: background-color 130ms ease, color 130ms ease;
}
.mv-reload-auto:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-reload-auto.active { color: var(--site-ink); }
.mv-auto-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--site-faint);
  transition: background-color 180ms ease, box-shadow 180ms ease;
}
.mv-auto-dot.on {
  background: #22c55e;
  box-shadow: 0 0 0 2px rgba(34, 197, 94, 0.24);
}
.mv-reload-run {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0 9px;
  border: 0;
  background: var(--vp-c-brand-1);
  color: #fff;
  font: 550 11.5px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: filter 130ms ease;
}
.mv-reload-run:hover:not(:disabled) { filter: brightness(1.08); }
.mv-reload-run:disabled { opacity: 0.45; cursor: not-allowed; }
.mv-reload-run kbd { padding: 1px 4px; border-radius: 4px; background: rgba(255, 255, 255, 0.18); font: 600 10px/1.3 var(--font-mono); }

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

/* Left Pane + Animated Collapsible & Resizable File Explorer */
.mv-left-pane { position: relative; display: flex; flex-direction: column; min-width: 0; min-height: 0; background: var(--code-bg); overflow: hidden; }
.mv-drop-overlay {
  position: absolute;
  inset: 6px;
  z-index: 30;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 10px;
  border: 1.5px dashed var(--vp-c-brand-1);
  background: color-mix(in srgb, var(--site-panel) 84%, transparent);
  backdrop-filter: blur(5px);
  pointer-events: none;
}
.mv-drop-badge {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: 12px 18px;
  border-radius: 10px;
  border: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 45%, var(--site-rule-strong));
  background: var(--site-panel);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.25);
  text-align: center;
}
.mv-drop-badge strong { font: 600 12.5px/1.3 var(--font-ui, sans-serif); color: var(--site-ink); }
.mv-drop-badge span { font: 450 11px/1.3 var(--font-mono); color: var(--site-muted); }
.mv-editor-shell { display: flex; flex: 1 1 0; min-width: 0; min-height: 0; overflow: hidden; }
.mv-editor-main { display: flex; flex-direction: column; flex: 1 1 0; min-width: 0; min-height: 0; overflow: hidden; }
.mv-file-tree-rail {
  position: relative;
  flex: 0 0 auto;
  box-sizing: border-box;
  width: 0;
  opacity: 0;
  overflow: hidden;
  border-right: 0 solid transparent;
  background: var(--site-panel);
  transition:
    width 220ms cubic-bezier(0.22, 1, 0.36, 1),
    opacity 170ms ease,
    border-right-color 180ms ease;
  will-change: width, opacity;
}
.mv-file-tree-rail.open {
  width: var(--mv-tree-w, 176px);
  opacity: 1;
  border-right: 1px solid var(--site-rule-strong);
}
.mv-file-tree-rail.resizing {
  transition: none !important;
  user-select: none;
}
.mv-file-tree {
  width: var(--mv-tree-w, 176px);
  height: 100%;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 10px 7px;
  overflow-y: auto;
  overflow-x: hidden;
  user-select: none;
  transform: translateX(-10px);
  transition: transform 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-file-tree-rail.open .mv-file-tree {
  transform: translateX(0);
}
.mv-file-tree-rail.resizing .mv-file-tree {
  transition: none !important;
}
.mv-tree-resizer {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 5px;
  cursor: col-resize;
  z-index: 6;
  background: transparent;
  transition: background-color 140ms ease;
}
.mv-tree-resizer:hover,
.mv-file-tree-rail.resizing .mv-tree-resizer {
  background: color-mix(in srgb, var(--vp-c-brand-1) 42%, transparent);
}
@media (prefers-reduced-motion: reduce) {
  .mv-file-tree-rail,
  .mv-file-tree {
    transition: none !important;
  }
}
.mv-tree-section { display: flex; flex-direction: column; gap: 2px; }
.mv-tree-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 2px 6px 4px;
  font: 650 10px/1 var(--font-mono);
  letter-spacing: 0.06em;
  color: var(--site-faint);
}
.mv-tree-add {
  width: 18px;
  height: 18px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--site-muted);
  font-size: 13px;
  line-height: 1;
  cursor: pointer;
}
.mv-tree-add:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-tree-item {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  height: 26px;
  padding: 0 6px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--site-muted);
  font: 500 11.5px/1 var(--font-mono);
  text-align: left;
  cursor: pointer;
  transition: background-color 110ms ease, color 110ms ease;
}
.mv-tree-item:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-tree-item.active { background: var(--site-blue-wash); color: var(--site-blue-ink); font-weight: 600; }
.mv-tree-item.ro { opacity: 0.84; }
.mv-tree-dot { width: 6px; height: 6px; border-radius: 50%; flex: 0 0 auto; }
.mv-tree-dot.rs { background: #f97316; }
.mv-tree-dot.toml { background: #38bdf8; }
.mv-tree-dot.asset { background: #a855f7; }
.mv-tree-dot.gen { background: #64748b; }
.mv-tree-dot.err { background: #ef4444; box-shadow: 0 0 0 2px rgba(239, 68, 68, 0.25); }
.mv-tree-name { flex: 1 1 0; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv-tree-prev-badge {
  flex: 0 0 auto;
  padding: 1px 4px;
  border-radius: 4px;
  background: color-mix(in srgb, var(--vp-c-brand-1) 14%, transparent);
  color: var(--vp-c-brand-1);
  font: 600 9.5px/1.2 var(--font-mono);
}
.mv-tree-meta { flex: 0 0 auto; font: 550 9.5px/1 var(--font-mono); opacity: 0.65; }
.mv-tree-del {
  display: none;
  flex: 0 0 auto;
  width: 16px;
  height: 16px;
  align-items: center;
  justify-content: center;
  border-radius: 4px;
  color: var(--site-muted);
  font-size: 12px;
}
.mv-tree-item:hover .mv-tree-del { display: inline-flex; }
.mv-tree-del:hover { background: rgba(239, 68, 68, 0.16); color: #ef4444; }
.mv-sr-file { display: none; }
.mv-tree-dropzone {
  width: 100%;
  padding: 7px 8px;
  margin-top: 2px;
  border-radius: 7px;
  border: 1px dashed var(--site-rule-strong);
  background: transparent;
  font: 500 10.5px/1.35 var(--font-ui, sans-serif);
  color: var(--site-muted);
  text-align: center;
  cursor: pointer;
  transition: border-color 140ms ease, color 140ms ease, background-color 140ms ease;
}
.mv-tree-dropzone:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--site-ink);
  background: var(--site-blue-wash);
}
@keyframes mv-confirm-in {
  from { opacity: 0; transform: translateY(-2px) scale(0.98); }
  to { opacity: 1; transform: translateY(0) scale(1); }
}
.mv-tree-confirm {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 6px;
  margin: 2px 0;
  border-radius: 7px;
  border: 1px solid rgba(239, 68, 68, 0.38);
  background: rgba(239, 68, 68, 0.09);
  animation: mv-confirm-in 150ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-tree-confirm-label {
  font: 550 11px/1.3 var(--font-mono);
  color: var(--site-ink);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mv-tree-confirm-btns {
  display: flex;
  align-items: center;
  gap: 4px;
}
.mv-tc-btn {
  flex: 1 1 0;
  height: 22px;
  padding: 0 6px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  color: var(--site-muted);
  font: 550 10.5px/1 var(--font-ui, sans-serif);
  cursor: pointer;
}
.mv-tc-btn:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-tc-btn.danger {
  border-color: rgba(239, 68, 68, 0.5);
  background: #dc2626;
  color: #fff;
}
.mv-tc-btn.danger:hover { filter: brightness(1.08); }
.mv-undo-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 12px;
  border-top: 1px solid var(--site-rule-strong);
  background: color-mix(in srgb, var(--vp-c-brand-1) 12%, var(--site-panel));
  font: 550 11.5px/1.3 var(--font-ui, sans-serif);
  color: var(--site-ink);
  flex: 0 0 auto;
}
.mv-undo-actions { display: flex; align-items: center; gap: 6px; }
.mv-undo-btn {
  height: 22px;
  padding: 0 9px;
  border-radius: 5px;
  border: 1px solid var(--vp-c-brand-1);
  background: var(--vp-c-brand-1);
  color: #fff;
  font: 600 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
}
.mv-undo-btn:hover { filter: brightness(1.08); }
.mv-undo-close {
  width: 20px;
  height: 20px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--site-muted);
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}
.mv-undo-close:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-tree-new-wrap { padding: 3px 4px; }
.mv-tree-new-input {
  width: 100%;
  height: 24px;
  padding: 0 6px;
  border-radius: 5px;
  border: 1px solid var(--vp-c-brand-1);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 500 11.5px/1 var(--font-mono);
  outline: none;
}
.mv-ro-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--site-rule);
  background: var(--site-panel-2);
  font: 500 11px/1.3 var(--font-ui, sans-serif);
  color: var(--site-muted);
}
.mv-ro-jump {
  border: 1px solid var(--site-rule-strong);
  border-radius: 6px;
  padding: 2px 8px;
  background: var(--site-panel);
  color: var(--site-ink);
  font: 550 11px/1.3 var(--font-ui, sans-serif);
  cursor: pointer;
}
.mv-ro-jump:hover { border-color: var(--vp-c-brand-1); color: var(--vp-c-brand-1); }
.mv-asset-card-wrap {
  flex: 1 1 0;
  min-height: 0;
  overflow: auto;
  padding: 20px;
  background: var(--site-panel-2);
}
.mv-asset-card {
  max-width: 520px;
  padding: 16px;
  border-radius: 12px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  display: flex;
  flex-direction: column;
  gap: 12px;
}
.mv-asset-card-head { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.mv-asset-badge {
  padding: 2px 7px;
  border-radius: 999px;
  background: rgba(168, 85, 247, 0.16);
  color: #c084fc;
  font: 600 10.5px/1.3 var(--font-mono);
}
.mv-asset-size { margin-left: auto; font: 500 11px/1 var(--font-mono); color: var(--site-muted); }
.mv-asset-thumb-box {
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 10px;
  border-radius: 8px;
  border: 1px solid var(--site-rule);
  background: #11161f;
}
.mv-asset-thumb-img {
  display: block;
  width: 160px;
  height: 120px;
  object-fit: contain;
  image-rendering: pixelated;
  border-radius: 4px;
}
.mv-asset-inspect { display: flex; flex-direction: column; gap: 8px; }
.mv-asset-summary {
  display: flex;
  align-items: center;
  gap: 7px;
  font: 550 11.5px/1.4 var(--font-mono);
  color: var(--site-ink);
}
.mv-asset-chunks {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 10px;
  border-radius: 8px;
  background: var(--site-panel-2);
  border: 1px solid var(--site-rule);
}
.mv-chunk-row {
  display: flex;
  align-items: baseline;
  gap: 10px;
  font: 500 11px/1.4 var(--font-mono);
}
.mv-chunk-tag {
  min-width: 56px;
  font-weight: 700;
  color: var(--vp-c-brand-1);
}
.mv-chunk-detail { flex: 1 1 0; min-width: 0; color: var(--site-ink); }
.mv-chunk-bytes { flex: 0 0 auto; white-space: nowrap; color: var(--site-muted); }
.mv-asset-kv { display: flex; flex-direction: column; gap: 6px; padding: 10px; border-radius: 8px; background: var(--site-panel-2); border: 1px solid var(--site-rule); }
.mv-asset-row { display: flex; align-items: baseline; gap: 10px; font: 500 11.5px/1.4 var(--font-mono); }
.mv-asset-row span { flex: 0 0 auto; min-width: 74px; color: var(--site-faint); }
.mv-asset-row code { color: var(--site-ink); overflow-wrap: anywhere; word-break: normal; }
.mv-asset-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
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
.mv-diag-list { display: flex; flex-direction: column; gap: 3px; width: 100%; min-width: 0; max-height: min(9rem, 22vh); overflow: auto; }
.mv-diag-item span { white-space: pre-line; overflow-wrap: anywhere; }
.mv-diag-item { display: flex; flex-wrap: wrap; gap: 5px; border: 0; padding: 2px 4px; border-radius: 4px; background: transparent; color: inherit; font: inherit; text-align: left; cursor: pointer; }
.mv-diag-item:hover { background: rgba(224, 49, 49, 0.14); }
.mv-budget-line { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.mv-reload-pill {
  color: #2f9e44;
  font-weight: 600;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.mv-editor-hint { margin-left: auto; color: var(--site-faint); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.mv-dot { flex: 0 0 auto; width: 7px; height: 7px; border-radius: 50%; }
.mv-dot.ok { background: #2f9e44; }
.mv-dot.ok.pulse { box-shadow: 0 0 0 3px rgba(47, 158, 68, 0.28); }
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
.mv-preview-source-pill {
  align-self: center;
  flex: 0 0 auto;
  padding: 2px 7px;
  border-radius: 5px;
  font: 600 10.5px/1.3 var(--font-mono);
  background: var(--site-panel-2);
  border: 1px solid var(--site-rule-strong);
  color: var(--site-muted);
}
.mv-preview-source-pill.following {
  color: var(--site-ink);
}
.mv-preview-source-pill.pinned {
  color: var(--vp-c-brand-1);
  border-color: color-mix(in srgb, var(--vp-c-brand-1) 45%, var(--site-rule-strong));
  background: var(--site-blue-wash);
}
.mv-preview-source-pill.sticky {
  opacity: 0.72;
  font-style: italic;
}
.mv-pin-toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex: 0 0 auto;
  align-self: center;
  width: 24px;
  height: 24px;
  padding: 0;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-muted);
  cursor: pointer;
  transition: all 130ms ease;
}
.mv-pin-toggle:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-pin-toggle.active { border-color: var(--vp-c-brand-1); background: var(--site-blue-wash); color: var(--site-blue-ink); }
.mv-hotswap-seg {
  display: inline-flex;
  align-items: center;
  align-self: center;
  flex: 0 0 auto;
  padding: 2px;
  gap: 2px;
  border-radius: 7px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
}
.mv-hotswap-btn {
  height: 20px;
  padding: 0 8px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--site-muted);
  font: 600 10.5px/1 var(--font-ui, sans-serif);
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 130ms ease, color 130ms ease;
}
.mv-hotswap-btn:hover { color: var(--site-ink); }
.mv-hotswap-btn.active {
  background: var(--site-blue-wash);
  color: var(--site-blue-ink);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--vp-c-brand-1) 40%, transparent);
}
.mv-matrix-toggle {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  flex: 0 0 auto;
  align-self: center;
  height: 24px;
  padding: 0 8px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-muted);
  font: 600 10.5px/1 var(--font-mono);
  cursor: pointer;
  transition: all 130ms ease;
}
.mv-matrix-toggle:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-matrix-toggle.active { border-color: var(--vp-c-brand-1); background: var(--site-blue-wash); color: var(--site-blue-ink); }

/* Stage Body + Smooth Mode Swap + Icon-First Floating Dock */
.mv-stage-body { position: relative; flex: 1 1 0; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
.mv-stage-body canvas { transition: filter 220ms ease; }
.mv-stage-body canvas.mv-power-dimmed { filter: brightness(0.45); }
.mv-stage-body canvas.mv-power-ambient { filter: brightness(0.75) saturate(0.72); }
.mv-stage-body canvas.mv-power-standby { filter: brightness(0.05) contrast(0.6); }
.mv-stage-swap-enter-active, .mv-stage-swap-leave-active {
  transition: opacity 220ms ease, transform 260ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-stage-swap-enter-from, .mv-stage-swap-leave-to {
  opacity: 0;
  transform: scale(0.965);
}

.mv-3d-overlay {
  position: absolute;
  inset: 0;
  z-index: 6;
}

/* Icon-First Floating Frosted Stage Dock (Fixed-width buttons -> ZERO layout shift!) */
.mv-stage-dock {
  --dock-key: 26px;
  --dock-gap: 1px;
  position: absolute;
  left: 50%;
  bottom: 12px;
  transform: translateX(-50%);
  z-index: 14;
  display: inline-flex;
  align-items: center;
  gap: 5px;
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
.mv-seg-group { display: inline-flex; align-items: center; padding: 2px; border-radius: 7px; background: color-mix(in srgb, var(--site-rule-strong) 40%, transparent); gap: var(--dock-gap); flex: 0 0 auto; }
.mv-dock-sep { width: 1px; height: 14px; background: var(--site-rule-strong); flex: 0 0 auto; }
.mv-dock-render {
  position: relative;
  display: inline-flex;
  align-items: center;
  height: 24px;
  border-radius: 6px;
  border: 1px solid transparent;
  background: color-mix(in srgb, var(--site-rule-strong) 34%, transparent);
  color: var(--site-ink-muted);
  flex: 0 0 auto;
  transition: background-color 140ms ease, color 140ms ease, border-color 140ms ease;
}
.mv-dock-render:hover {
  color: var(--site-ink);
  background: var(--site-hover);
}
.mv-dock-render.sw {
  border-color: color-mix(in srgb, #10b981 42%, transparent);
  background: color-mix(in srgb, #10b981 12%, transparent);
  color: var(--site-ink);
}
.mv-dock-render::after {
  content: "";
  position: absolute;
  right: 6px;
  top: 50%;
  width: 5px;
  height: 5px;
  border-right: 1.3px solid currentColor;
  border-bottom: 1.3px solid currentColor;
  transform: translateY(-65%) rotate(45deg);
  pointer-events: none;
  opacity: 0.7;
}
.mv-dock-render-select {
  appearance: none;
  -webkit-appearance: none;
  border: none;
  background: transparent;
  color: inherit;
  font: 600 10.5px/1 var(--font-mono, monospace);
  padding: 0 18px 0 7px;
  height: 100%;
  cursor: pointer;
  outline: none;
}
.mv-stage-dock :deep(.mv-dock-icon) {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--dock-key);
  height: 24px;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 5px;
  background: transparent;
  color: var(--site-muted);
  cursor: pointer;
  flex: 0 0 auto;
  transition: background-color 140ms ease, color 140ms ease, border-color 140ms ease, box-shadow 140ms ease;
}
.mv-stage-dock :deep(.mv-dock-icon:hover) { color: var(--site-ink); background: var(--site-hover); }
.mv-dock-icon.active {
  background: var(--site-panel);
  color: var(--site-ink);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.14);
}
.mv-dock-icon.inspect.active {
  border-color: rgba(2, 132, 199, 0.45);
  background: rgba(2, 132, 199, 0.14);
  color: #0284c7;
  box-shadow: none;
}
.mv-dock-icon.slow.active {
  border-color: rgba(245, 158, 11, 0.5);
  background: rgba(245, 158, 11, 0.16);
  color: #d97706;
  box-shadow: none;
}
.mv-dock-icon.standalone { border-radius: 6px; }

/* X-Ray Overlay */
.mv-xray-layer { position: absolute; inset: 0; z-index: 6; cursor: crosshair; }
.mv-xray-box { position: absolute; border: 1.5px solid #38bdf8; background: rgba(56, 189, 248, 0.14); pointer-events: none; box-sizing: border-box; transition: left 60ms ease, top 60ms ease, width 60ms ease, height 60ms ease; }
.mv-xray-box.mv-xray-selected { border: 1.5px dashed #818cf8; background: rgba(129, 140, 248, 0.10); }
.mv-xray-tag { position: absolute; left: 0; top: -18px; padding: 1px 5px; border-radius: 4px; background: #0284c7; color: #fff; font: 600 10px/1.3 var(--font-mono); white-space: nowrap; }

/* Animated Matrix Overlay */
.mv-matrix-overlay {
  position: absolute;
  inset: 0;
  z-index: 7;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  background: radial-gradient(circle, var(--dot) 1px, transparent 1px) 0 0 / 10px 10px var(--site-panel-2);
}
.mv-matrix-basis {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 7px 14px;
  border-bottom: 1px solid var(--site-rule);
  background: color-mix(in srgb, var(--site-panel) 84%, transparent);
  font: 500 11px/1.3 var(--font-ui, sans-serif);
  color: var(--site-muted);
  flex: 0 0 auto;
}
.mv-basis-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--vp-c-brand-1); flex: 0 0 auto; }
.mv-matrix-grid { flex: 1 1 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 12px; padding: 14px; overflow: auto; align-content: start; }
@keyframes mv-tile-in {
  from { opacity: 0; transform: translateY(8px) scale(0.96); }
  to { opacity: 1; transform: translateY(0) scale(1); }
}
.mv-matrix-card {
  border: 1px solid var(--site-rule-strong);
  border-radius: 12px;
  background: var(--site-panel);
  padding: 10px;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 8px;
  cursor: pointer;
  animation: mv-tile-in 280ms cubic-bezier(0.22, 1, 0.36, 1) backwards;
  animation-delay: calc(var(--tile-idx, 0) * 45ms);
  transition: border-color 150ms ease, transform 180ms cubic-bezier(0.22, 1, 0.36, 1), box-shadow 180ms ease;
}
.mv-matrix-card:hover { border-color: var(--vp-c-brand-1); transform: translateY(-2px); box-shadow: 0 10px 24px rgba(0, 0, 0, 0.14); }
.mv-matrix-card.active { border-color: var(--vp-c-brand-1); box-shadow: 0 0 0 2px color-mix(in srgb, var(--vp-c-brand-1) 24%, transparent); }
.mv-matrix-head { width: 100%; display: flex; align-items: center; justify-content: space-between; gap: 6px; font: 600 11px/1.3 var(--font-mono); color: var(--site-ink); }
.mv-matrix-head strong { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv-matrix-head span { flex: 0 0 auto; color: var(--site-faint); font-weight: 500; font-size: 10px; }
.mv-matrix-canvas { margin: auto 0; max-width: 100%; height: auto; border-radius: 8px; border: 1px solid var(--site-rule-strong); }

/* Vertically Resizable Runtime Inspector Drawer beneath Live Canvas */
.mv-drawer { position: relative; border-top: 1px solid var(--site-rule-strong); background: var(--site-panel); flex: 0 0 auto; display: flex; flex-direction: column; }
.mv-drawer-resizer {
  position: absolute;
  top: -4px;
  left: 0;
  right: 0;
  height: 9px;
  z-index: 16;
  cursor: ns-resize;
  display: flex;
  align-items: center;
  justify-content: center;
}
.mv-resizer-pill {
  width: 34px;
  height: 3px;
  border-radius: 999px;
  background: transparent;
  transition: background-color 140ms ease, width 140ms ease;
}
.mv-drawer-resizer:hover .mv-resizer-pill,
.mv-drawer.resizing .mv-resizer-pill {
  width: 48px;
  background: var(--vp-c-brand-1);
}
.mv-drawer-bar { display: flex; align-items: center; justify-content: space-between; gap: 6px; height: 32px; padding: 0 8px; background: var(--site-panel-2); }
.mv-drawer-tabs { display: flex; align-items: center; gap: 3px; min-width: 0; overflow-x: auto; scrollbar-width: none; flex-wrap: nowrap; }
.mv-drawer-tabs::-webkit-scrollbar { display: none; }
.mv-drawer-tab {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: 0 0 auto;
  height: 24px;
  padding: 0 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--site-muted);
  font: 550 11px/1 var(--font-ui, sans-serif);
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mv-drawer-tab:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-drawer-tab.active { background: var(--site-panel); color: var(--vp-c-brand-1); box-shadow: inset 0 0 0 1px var(--site-rule-strong); }
.mv-drawer-badge { padding: 0 5px; border-radius: 999px; background: var(--site-blue-wash); color: var(--site-blue-ink); font: 600 9.5px/1.4 var(--font-mono); }
.mv-drawer-right { display: flex; align-items: center; gap: 4px; flex: 0 0 auto; }
.mv-drawer-fault { height: 22px; padding: 0 7px; border-radius: 5px; border: 1px solid rgba(217, 83, 79, 0.3); background: transparent; color: #d9534f; font: 550 10.5px/1 var(--font-ui, sans-serif); white-space: nowrap; cursor: pointer; }
.mv-drawer-fault:hover, .mv-drawer-fault.active { background: rgba(217, 83, 79, 0.12); }
.mv-drawer-chev { width: 22px; height: 22px; border: 0; border-radius: 5px; background: transparent; color: var(--site-muted); cursor: pointer; font-size: 12px; }
.mv-drawer-chev:hover { background: var(--site-hover); color: var(--site-ink); }

.mv-drawer-content {
  overflow: hidden;
  transition: height 220ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-drawer.resizing .mv-drawer-content { transition: none !important; }
.mv-drawer.open .mv-drawer-content { border-top: 1px solid var(--site-rule); }
.mv-drawer-inner { height: 100%; overflow: auto; padding: 10px 12px; box-sizing: border-box; }
.mv-drawer-inner.flush { padding: 0; overflow: hidden; }

/* Type-aware Live State Controls */
.mv-state-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); gap: 8px; }
.mv-model-card { border: 1px solid var(--site-rule-strong); border-radius: 9px; background: var(--site-panel-2); padding: 8px 10px; display: flex; flex-direction: column; gap: 6px; }
.mv-model-title { display: flex; align-items: center; justify-content: space-between; font: 600 12px/1.2 var(--font-mono); color: var(--site-ink); }
.mv-field-list { display: flex; flex-direction: column; gap: 5px; }
.mv-field-row { display: flex; align-items: center; gap: 6px; padding: 3px 5px; border-radius: 6px; transition: background-color 320ms ease; }
.mv-field-row.flashed { background: rgba(64, 192, 104, 0.24); }
.mv-field-name { font: 600 11.5px/1.3 var(--font-mono); color: var(--site-ink); }
.mv-field-name.scrubbable { cursor: ew-resize; text-decoration: underline dotted color-mix(in srgb, var(--site-muted) 55%, transparent); text-underline-offset: 2px; }
.mv-field-type { font: 500 10px/1.3 var(--font-mono); color: var(--site-faint); }

.mv-num-ctrl { margin-left: auto; display: inline-flex; align-items: center; gap: 2px; }
.mv-step-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 22px;
  height: 22px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-muted);
  font: 600 12px/1 var(--font-mono);
  cursor: pointer;
  transition: background-color 110ms ease, color 110ms ease;
}
.mv-step-btn:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-field-input { width: 68px; height: 22px; padding: 0 6px; border: 1px solid var(--site-rule-strong); border-radius: 5px; background: var(--site-panel); color: var(--site-ink); font: 600 11.5px/1 var(--font-mono); text-align: right; outline: none; }
.mv-field-input:focus { border-color: var(--vp-c-brand-1); }

.mv-switch {
  margin-left: auto;
  position: relative;
  width: 34px;
  height: 19px;
  padding: 0;
  border: 1px solid var(--site-rule-strong);
  border-radius: 999px;
  background: color-mix(in srgb, var(--site-rule-strong) 65%, transparent);
  cursor: pointer;
  transition: background-color 160ms ease, border-color 160ms ease;
}
.mv-switch.on { background: var(--vp-c-brand-1); border-color: var(--vp-c-brand-1); }
.mv-switch-thumb {
  position: absolute;
  top: 2px;
  left: 2px;
  width: 13px;
  height: 13px;
  border-radius: 50%;
  background: #fff;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.25);
  transition: transform 160ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mv-switch.on .mv-switch-thumb { transform: translateX(15px); }

.mv-enum-ctrl { margin-left: auto; display: inline-flex; flex-wrap: wrap; align-items: center; gap: 3px; justify-content: flex-end; }
.mv-enum-pill {
  height: 21px;
  padding: 0 7px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  color: var(--site-muted);
  font: 550 10.5px/1 var(--font-mono);
  cursor: pointer;
  transition: all 120ms ease;
}
.mv-enum-pill:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-enum-pill.active { border-color: var(--vp-c-brand-1); background: var(--site-blue-wash); color: var(--site-blue-ink); }
.mv-enum-num { min-width: 28px; text-align: center; font: 600 11px/1 var(--font-mono); color: var(--site-ink); }

.mv-field-val { margin-left: auto; display: inline-flex; align-items: center; gap: 5px; font: 500 11.5px/1.3 var(--font-mono); color: var(--site-muted); }
.mv-ro-swatch { width: 10px; height: 10px; border-radius: 3px; border: 1px solid rgba(128, 128, 128, 0.4); display: inline-block; }

.mv-chip { padding: 2px 7px; border-radius: 6px; border: 1px solid var(--site-rule-strong); background: var(--site-panel); font: 600 10.5px/1.4 var(--font-mono); color: var(--site-blue-ink); }
.mv-stat-k { font: 600 10px/1.4 var(--font-mono); text-transform: uppercase; letter-spacing: 0.04em; color: var(--site-muted); }
.mv-empty { font: 500 11.5px/1.4 var(--font-mono); color: var(--site-muted); }

/* Live Theme & ColorToken Injector Panel */
.mv-theme-panel { display: flex; flex-direction: column; gap: 10px; }
.mv-theme-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 6px; }
.mv-theme-switcher { display: inline-flex; flex-wrap: wrap; align-items: center; gap: 3px; }
.mv-theme-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 23px;
  padding: 0 8px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-muted);
  font: 600 10.5px/1 var(--font-mono);
  cursor: pointer;
  transition: all 120ms ease;
}
.mv-theme-pill:hover { color: var(--site-ink); background: var(--site-hover); }
.mv-theme-pill.active { border-color: var(--vp-c-brand-1); background: var(--site-blue-wash); color: var(--site-blue-ink); }
.mv-theme-dot { width: 7px; height: 7px; border-radius: 50%; flex: 0 0 auto; }
.mv-theme-actions { display: inline-flex; align-items: center; gap: 5px; }
.mv-custom-tok-form { display: inline-flex; }
.mv-custom-tok-input {
  width: 118px;
  height: 22px;
  padding: 0 7px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 500 10.5px/1 var(--font-mono);
  outline: none;
}
.mv-custom-tok-input:focus { border-color: var(--vp-c-brand-1); }
.mv-theme-btn {
  height: 22px;
  padding: 0 7px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  color: var(--site-ink);
  font: 550 10.5px/1 var(--font-ui, sans-serif);
  cursor: pointer;
}
.mv-theme-btn:hover { background: var(--site-hover); }
.mv-theme-btn.warn { color: #d9534f; border-color: rgba(217, 83, 79, 0.35); }
.mv-tok-section { display: flex; flex-direction: column; gap: 5px; }
.mv-tok-sec-title { font: 600 10px/1.2 var(--font-mono); color: var(--site-faint); }
.mv-tok-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(148px, 1fr)); gap: 5px; }
.mv-tok-card {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 5px 7px;
  border-radius: 7px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  cursor: pointer;
  text-align: left;
  transition: border-color 120ms ease, background-color 120ms ease;
}
.mv-tok-card.subtle { opacity: 0.82; }
.mv-tok-card:hover { opacity: 1; border-color: var(--vp-c-brand-1); background: var(--site-hover); }
.mv-tok-card.overridden { border-color: color-mix(in srgb, var(--vp-c-brand-1) 65%, var(--site-rule-strong)); background: var(--site-blue-wash); }
.mv-tok-swatch { width: 18px; height: 18px; border-radius: 5px; flex: 0 0 auto; border: 1px solid rgba(128, 128, 128, 0.35); box-shadow: inset 0 0 0 1px rgba(255, 255, 255, 0.08); }
.mv-tok-meta { display: flex; flex-direction: column; gap: 1px; min-width: 0; flex: 1 1 0; }
.mv-tok-meta strong { font: 600 10.5px/1.2 var(--font-mono); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mv-tok-meta small { font: 500 9.5px/1.1 var(--font-mono); color: var(--site-muted); }
.mv-tok-count { font: 600 9.5px/1 var(--font-mono); color: var(--site-faint); flex: 0 0 auto; }

/* Footer */
.mv-footer { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 10px; border-top: 1px solid var(--site-rule-strong); border-radius: 0 0 16px 16px; }
.mv-studio.mv-expanded .mv-footer { border-radius: 0; }
.mv-challenge-pill { display: inline-flex; align-items: center; gap: 6px; padding: 4px 10px; border-radius: 999px; border: 1px solid var(--site-rule-strong); background: var(--site-panel-2); color: var(--site-muted); font: 550 11px/1.35 var(--font-ui, sans-serif); }
.mv-challenge-pill.done { border-color: rgba(47, 158, 68, 0.45); background: rgba(47, 158, 68, 0.14); color: #2f9e44; }
.mv-unavail-sub { max-width: 300px; font-size: 12px; color: var(--site-muted); text-align: center; }
.mv-xray-wire { position: absolute; pointer-events: none; border: 1px solid rgba(56, 189, 248, 0.34); box-sizing: border-box; }

/* Size the embedded editor against the space left by the two reading columns. */
@container (max-width: 830px) {
  .mv-studio .mv-panes {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(350px, 1fr) minmax(345px, 1fr);
    height: max(700px, 80svh);
    min-height: 700px;
  }
  .mv-studio.mv-mode-compact .mv-panes { height: 700px; }
  .mv-stage-pane { grid-row: 1; border-bottom: 1px solid var(--site-rule-strong); }
  .mv-left-pane { grid-row: 2; }
  .mv-divider, .mv-editor-hint { display: none; }
  .mv-studio:not(.mv-mode-compact) .mv-topbar { height: auto; padding: 8px; flex-wrap: wrap; gap: 6px; }
  .mv-studio:not(.mv-mode-compact) .mv-topbar-left { flex-basis: 100%; }
  .mv-topbar-right { max-width: 100%; flex-wrap: wrap; }
  .mv-preset-current { max-width: min(130px, 31cqw); }
  .mv-code-tabs { min-width: 0; }
  .mv-topbar-right .mv-btn { padding-inline: 6px; }
  .mv-topbar-right .mv-btn.mv-icon-btn { padding-inline: 0; }
}
@container (max-width: 510px) {
  .mv-studio.mv-mode-compact .mv-topbar { height: auto; flex-wrap: wrap; gap: 5px; padding: 7px 8px; }
  .mv-studio.mv-mode-compact .mv-topbar-left { flex-basis: 100%; }
  .mv-compact-pills { flex: 1; justify-content: space-between; }
  .mv-compact-pill { padding: 0 5px; }
  .mv-studio.mv-mode-compact .mv-topbar-right { margin-left: auto; }
  .mv-reload-run kbd { display: none; }
  .mv-topbar-right { gap: 4px; }
  .mv-studio:not(.mv-mode-studio,.mv-mode-compact) .mv-topbar-right { flex: 1 1 100%; justify-content: space-between; }
  .mv-studio:not(.mv-mode-studio) .mv-reload-run { padding-inline: 7px; }
  .mv-studio:not(.mv-mode-studio,.mv-mode-compact) .mv-studio-link span[aria-hidden] { display: none; }
  .mv-studio.mv-mode-studio .mv-reload-group { margin-left: auto; }
  .mv-studio.mv-mode-studio .mv-topbar-right { flex: 1 1 100%; }
}
@media (max-width: 830px) {
  .mv-studio.mv-mode-studio { height: auto; min-height: calc(100dvh - var(--vp-nav-height)); }
  .mv-studio.mv-mode-studio .mv-panes { flex: 1 auto; }
}
</style>
