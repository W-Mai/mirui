<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';
import { mountPreviewFrame } from '../../examples/first-app/preview-frame.js';
import { getMirvmCompletions, highlightMirvmCode } from './mirvm-editor';

const { lang, isDark } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const PRESETS = [
  {
    id: 'telemetry',
    theme: 'telemetry',
    en: 'Telemetry HUD',
    zh: '遥测仪表盘',
    tipEn: 'Tap +400 RPM twice or switch Mode, then pick "Track HUD (Hot-Swap)": layout, artwork, and formulas swap live while your RPM survives.',
    tipZh: '先点两次 +400 RPM 或切换 Mode，再点上方「赛道模式（热替换保状态）」：界面、贴图与算法当场切换，但当前 RPM 数值毫发无损。',
    code: `const PANEL_CARD: StylePreset = style! {
    padding: 14,
    gap: 12,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Outline, 1),
    border_radius: 10,
};

const GAUGE_WELL: StylePreset = style! {
    padding: 4,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 7,
};

const BTN_PRIMARY: StylePreset<Button> = style! {
    normal_color: ColorToken::Primary,
    pressed_color: ColorToken::Secondary,
    text_color: ColorToken::OnPrimary,
    border_radius: 8,
    font_size: 11,
};

const BTN_NEUTRAL: StylePreset<Button> = style! {
    normal_color: ColorToken::SurfaceVariant,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurface,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

const BTN_GHOST: StylePreset<Button> = style! {
    normal_color: ColorToken::Surface,
    pressed_color: ColorToken::SurfaceVariant,
    text_color: ColorToken::OnSurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

pub enum DriveMode {
    Eco,
    Sport,
    Boost,
}

#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub mode: DriveMode,
}

#[model]
impl Telemetry {
    pub fn new() -> Self {
        Self { rpm: 4800, mode: DriveMode::Sport }
    }

    pub fn rev(&mut self, delta: i32) {
        let bonus = match self.mode {
            DriveMode::Eco => 0,
            DriveMode::Sport => 300,
            DriveMode::Boost => 600,
        };
        self.rpm = (self.rpm + delta + bonus).clamp(800, 9000);
    }

    pub fn cycle_mode(&mut self) {
        self.mode = match self.mode {
            DriveMode::Eco => DriveMode::Sport,
            DriveMode::Sport => DriveMode::Boost,
            DriveMode::Boost => DriveMode::Eco,
        };
    }

    pub fn reset(&mut self) {
        self.rpm = 2400;
        self.mode = DriveMode::Eco;
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (
            id: "hud",
            style: PANEL_CARD,
            width: Dimension::FULL,
            grow: 1,
            justify: JustifyContent::SpaceBetween
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 8, align: AlignItems::Center) {
                    Image (src: "emblem_img", frame: (22, 22))
                    Column (gap: 1) {
                        Text (font_size: 14, text_color: ColorToken::OnSurface, t!("hud.banner"))
                        Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "mircc -> .mirx -> mirvm")
                    }
                }
                Row (
                    padding: Padding::hv(9, 3),
                    gap: 5,
                    border_radius: 10,
                    align: AlignItems::Center,
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Outline, 1)
                ) {
                    Column (
                        frame: (6, 6),
                        border_radius: 3,
                        bg_color: \${ match state.mode() {
                            DriveMode::Eco => ColorToken::Success,
                            DriveMode::Sport => ColorToken::Primary,
                            DriveMode::Boost => ColorToken::Error,
                        }}
                    ) {}
                    Text (
                        capacity: 12,
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        \${ match state.mode() {
                            DriveMode::Eco => "ECO",
                            DriveMode::Sport => "SPORT",
                            DriveMode::Boost => "BOOST",
                        }}
                    )
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: @(id(hud).width) {
                            if hud.width < Fixed::from_int(280) { 24_u16 }
                            else if hud.width > Fixed::from_int(440) { 44_u16 }
                            else { 34_u16 }
                        },
                        text_color: ColorToken::OnSurface,
                        \${ format_args!("{:04}", state.rpm()) }
                    )
                    Text (font_size: 11, text_color: ColorToken::OnSurfaceVariant, "RPM")
                }
                Column (gap: 3, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 20,
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        \${ format_args!("BOOST +{}.{} BAR", (state.rpm() / 400 + 2) / 10, (state.rpm() / 400 + 2) % 10) }
                    )
                    Text (
                        capacity: 20,
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        \${ format_args!("OIL  {}.{} C", 72 + state.rpm() / 320, (state.rpm() / 32) % 10) }
                    )
                }
            }

            Column (style: GAUGE_WELL, width: Dimension::FULL, height: 26) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 3, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            grow: 1,
                            height: Dimension::FULL,
                            border_radius: 3,
                            bg_color: \${
                                if state.rpm() >= (idx + 1) * 600 {
                                    if idx >= 11 { ColorToken::Error } else { ColorToken::Primary }
                                } else {
                                    ColorToken::Surface
                                }
                            }
                        ) {}
                    }
                }
            }

            Row (width: Dimension::FULL, gap: 8) {
                Button (style: BTN_PRIMARY, grow: 1.4, height: 32, capacity: 16, "+400 RPM") on Tap {
                    state.rev(400);
                }
                Button (style: BTN_NEUTRAL, grow: 1.0, height: 32, capacity: 12, "Mode") on Tap {
                    state.cycle_mode();
                }
                Button (style: BTN_GHOST, grow: 0.9, height: 32, capacity: 12, "Reset") on Tap {
                    state.reset();
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::Center) {
                    Image (src: "bolt_vec", frame: (14, 14), color: ColorToken::Primary)
                    Text (font: FontToken::custom("hud_mono"), font_size: 10, text_color: ColorToken::OnSurfaceVariant, "hud_mono + bolt_vec")
                }
                Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, t!("bundle.tag"))
            }
        }
    }
}`,
  },
  {
    id: 'track',
    theme: 'track',
    en: 'Track HUD (Hot-Swap)',
    zh: '赛道模式（热替换保状态）',
    tipEn: 'Hot-swapped with live Telemetry::rpm preserved — try editing the LOAD formula or gauge colors, or switch back to Telemetry HUD.',
    tipZh: '已热切换并完整保留当前 Telemetry::rpm — 试试改动代码中的 LOAD 公式或灯条颜色，或切回「遥测仪表盘」继续观察状态保留。',
    code: `const PANEL_CARD: StylePreset = style! {
    padding: 14,
    gap: 12,
    bg_color: ColorToken::Surface,
    border: (ColorToken::Primary, 1),
    border_radius: 10,
};

const GAUGE_WELL: StylePreset = style! {
    padding: 4,
    bg_color: ColorToken::SurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 7,
};

const BTN_PRIMARY: StylePreset<Button> = style! {
    normal_color: ColorToken::Primary,
    pressed_color: ColorToken::Secondary,
    text_color: ColorToken::OnPrimary,
    border_radius: 8,
    font_size: 11,
};

const BTN_NEUTRAL: StylePreset<Button> = style! {
    normal_color: ColorToken::SurfaceVariant,
    pressed_color: ColorToken::Outline,
    text_color: ColorToken::OnSurface,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

const BTN_GHOST: StylePreset<Button> = style! {
    normal_color: ColorToken::Surface,
    pressed_color: ColorToken::SurfaceVariant,
    text_color: ColorToken::OnSurfaceVariant,
    border: (ColorToken::Outline, 1),
    border_radius: 8,
    font_size: 11,
};

pub enum DriveMode {
    Eco,
    Sport,
    Boost,
}

#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub mode: DriveMode,
}

#[model]
impl Telemetry {
    pub fn new() -> Self {
        Self { rpm: 4800, mode: DriveMode::Sport }
    }

    pub fn rev(&mut self, delta: i32) {
        let bonus = match self.mode {
            DriveMode::Eco => 0,
            DriveMode::Sport => 350,
            DriveMode::Boost => 700,
        };
        self.rpm = (self.rpm + delta + bonus).clamp(800, 9000);
    }

    pub fn cycle_mode(&mut self) {
        self.mode = match self.mode {
            DriveMode::Eco => DriveMode::Sport,
            DriveMode::Sport => DriveMode::Boost,
            DriveMode::Boost => DriveMode::Eco,
        };
    }

    pub fn reset(&mut self) {
        self.rpm = 3000;
        self.mode = DriveMode::Sport;
    }
}

#[compose(export)]
pub fn panel(state: model!(Telemetry)) -> Entity {
    ui! {
        Column (
            id: "hud",
            style: PANEL_CARD,
            width: Dimension::FULL,
            grow: 1,
            justify: JustifyContent::SpaceBetween
        ) {
            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 8, align: AlignItems::Center) {
                    Image (src: "track_emblem", frame: (22, 22))
                    Column (gap: 1) {
                        Text (font_size: 14, text_color: ColorToken::OnSurface, t!("track.banner"))
                        Text (font_size: 10, text_color: ColorToken::Primary, "HOT-SWAPPED | STATE KEPT")
                    }
                }
                Row (
                    padding: Padding::hv(9, 3),
                    gap: 5,
                    border_radius: 10,
                    align: AlignItems::Center,
                    bg_color: ColorToken::SurfaceVariant,
                    border: (ColorToken::Primary, 1)
                ) {
                    Column (frame: (6, 6), border_radius: 3, bg_color: ColorToken::Success) {}
                    Text (
                        capacity: 16,
                        font_size: 10,
                        text_color: ColorToken::OnSurface,
                        \${ match state.mode() {
                            DriveMode::Eco => "CRUISE",
                            DriveMode::Sport => "ATTACK",
                            DriveMode::Boost => "OVERDRIVE",
                        }}
                    )
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: @(id(hud).width) {
                            if hud.width < Fixed::from_int(280) { 24_u16 }
                            else if hud.width > Fixed::from_int(440) { 44_u16 }
                            else { 34_u16 }
                        },
                        text_color: ColorToken::OnSurface,
                        \${ format_args!("{:04}", state.rpm()) }
                    )
                    Text (font_size: 11, text_color: ColorToken::OnSurfaceVariant, "RPM")
                }
                Column (gap: 3, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 24,
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        \${ format_args!("LOAD  {:.1}%", Fixed::from_int(state.rpm()) / Fixed::from_int(90)) }
                    )
                    Text (
                        capacity: 24,
                        font_size: 11,
                        text_color: ColorToken::OnSurfaceVariant,
                        \${ format_args!("HEX   0x{:04X}", state.rpm()) }
                    )
                }
            }

            Column (style: GAUGE_WELL, width: Dimension::FULL, height: 26) {
                Row (width: Dimension::FULL, height: Dimension::FULL, gap: 3, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            grow: 1,
                            height: Dimension::FULL,
                            border_radius: 3,
                            bg_color: \${
                                if state.rpm() >= (idx + 1) * 600 {
                                    if idx >= 10 { ColorToken::Error } else { ColorToken::Success }
                                } else {
                                    ColorToken::Surface
                                }
                            }
                        ) {}
                    }
                }
            }

            Row (width: Dimension::FULL, gap: 8) {
                Button (style: BTN_PRIMARY, grow: 1.4, height: 32, capacity: 16, "+600 REV") on Tap {
                    state.rev(600);
                }
                Button (style: BTN_NEUTRAL, grow: 1.0, height: 32, capacity: 12, "Map") on Tap {
                    state.cycle_mode();
                }
                Button (style: BTN_GHOST, grow: 0.9, height: 32, capacity: 12, "Zero") on Tap {
                    state.reset();
                }
            }

            Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::Center) {
                    Image (src: "bolt_vec", frame: (14, 14), color: ColorToken::Success)
                    Text (font: FontToken::custom("hud_mono"), font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Apex Crest + hud_mono")
                }
                Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, t!("bundle.tag"))
            }
        }
    }
}`,
  },
  {
    id: 'counter',
    theme: 'telemetry',
    en: 'Minimal Counter',
    zh: '极简计数器',
    tipEn: 'Compact starter module — edit the button steps (-1 / +5), clamp range, or colors (try typing ColorToken::), then press Cmd/Ctrl+Enter.',
    tipZh: '极简计数器模块 — 随意修改按钮步长（-1 / +5）、clamp 区间或颜色（试试输入 ColorToken:: 触发补全），按 Cmd/Ctrl+Enter 热重载。',
    code: `#[model(export)]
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
}`,
  },
  {
    id: 'unsafe',
    theme: 'telemetry',
    en: 'Denylist (unsafe)',
    zh: '沙箱拦截（unsafe）',
    tipEn: 'mircc rejects unsafe blocks before emitting bytecode — notice the diagnostic error bar while the live canvas and model state stay untouched.',
    tipZh: 'mircc 在生成字节码前直接拦截 unsafe 代码块 — 注意下方状态栏报红，但右侧运行中的画布与状态毫发无损。',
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

#[compose(export)]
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
const editorEl = ref(null);

const expanded = ref(false);
const placeholderHeight = ref(0);
const split = ref(54);
const activePreset = ref('telemetry');
const activeTab = ref('code'); // 'code' | 'bind' | 'inspect'
const source = ref(PRESETS[0].code);
const bundleTheme = ref('telemetry');
const localeZh = ref(false);
const status = ref('loading'); // 'loading' | 'ready' | 'unavailable' | 'error'
const faultMode = ref(false);
const reloadCount = ref(0);
const activeLine = ref(1);

// Autocomplete state
const ac = ref({
  open: false,
  from: 0,
  to: 0,
  items: [],
  index: 0,
  top: 24,
  left: 16,
});

const report = ref({
  ok: true,
  error: null,
  mirx_bytes: 0,
  mrvm_bytes: 0,
  fn_count: 0,
  blueprint_count: 0,
  capabilities: [],
  models: [],
  composes: [],
  bind_rs: '',
  is_reload: false,
  elapsed_ms: 0,
});

let playground;
let rafId;
let generation = 0;
let detachFrame;
let dividerPointer;
let expandAnim;

const currentPresetObj = computed(() => PRESETS.find(p => p.id === activePreset.value) || PRESETS[0]);
const sourceLines = computed(() => source.value.split('\n'));
const lineNumWidth = computed(() => `${Math.max(2, String(sourceLines.value.length).length)}ch`);
const highlightedSource = computed(() => `${highlightMirvmCode(source.value)}\n`);
const bindLines = computed(() => {
  const text = report.value.bind_rs
    || (zh.value
      ? '// 编译成功后将在此展示 mircc 生成的强类型宿主绑定 .bind.rs'
      : '// Typed host bindings generated by mircc appear here after compile');
  return text.split('\n');
});
const highlightedBind = computed(() => highlightMirvmCode(bindLines.value.join('\n')));

const footerTip = computed(() => {
  if (faultMode.value) {
    return zh.value
      ? '正在展示 mirvm::mount("playground::missing_panel") 的非 panic 故障画框 — 点击「编译并热重载」或切换任意预设即可恢复。'
      : 'Showing non-panicking mirvm::mount("playground::missing_panel") fault box — click Compile & Reload or pick any preset to recover.';
  }
  return zh.value ? currentPresetObj.value.tipZh : currentPresetObj.value.tipEn;
});

function parseReport(jsonStr) {
  try {
    return JSON.parse(jsonStr);
  } catch (err) {
    return {
      ...report.value,
      ok: false,
      error: String(err),
    };
  }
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

async function boot() {
  release();
  const current = generation;
  status.value = 'loading';
  try {
    const mod = await loadMirvmModule();
    if (generation !== current || !canvas.value) return;
    playground = new mod.MirvmPlayground(canvas.value, isDark.value);
    localeZh.value = zh.value;
    playground.set_locale(localeZh.value);
    report.value = parseReport(playground.initial_report_json());
    status.value = 'ready';
    draw();
  } catch (err) {
    if (generation !== current) return;
    console.warn('[mirvm-playground] wasm bundle unavailable:', err);
    status.value = 'unavailable';
  }
}

function compileNow() {
  closeAutocomplete();
  if (!playground) return;
  faultMode.value = false;
  const next = parseReport(playground.compile_and_reload(source.value, bundleTheme.value));
  report.value = next;
  if (next.ok && next.is_reload) {
    reloadCount.value += 1;
  }
  if (rafId === undefined) draw();
}

function selectPreset(preset) {
  closeAutocomplete();
  activePreset.value = preset.id;
  bundleTheme.value = preset.theme;
  source.value = preset.code;
  activeLine.value = 1;
  faultMode.value = false;
  if (playground) {
    compileNow();
  }
}

function triggerMountFault() {
  closeAutocomplete();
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
  if (el) {
    el.style.removeProperty('--preview-width');
    el.style.removeProperty('--preview-height');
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
        {
          transform: `translate(${dx}px, ${dy}px) scale(${sx}, ${sy})`,
          borderRadius: next ? '16px' : '0px',
          opacity: 0.94,
        },
        {
          transform: 'translate(0px, 0px) scale(1, 1)',
          borderRadius: next ? '0px' : '16px',
          opacity: 1,
        },
      ],
      {
        duration: next ? 320 : 260,
        easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
      },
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

// Split pane divider dragging (same interaction as TutorialWorkspace)
function setSplit(percent) {
  split.value = Math.max(30, Math.min(75, Math.round(percent)));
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

// Editor cursor tracking & contextual autocomplete
function closeAutocomplete() {
  if (ac.value.open) {
    ac.value = { ...ac.value, open: false, items: [], index: 0 };
  }
}

function updateCaretMeta(el) {
  if (!el) return;
  const pos = el.selectionStart || 0;
  const before = source.value.slice(0, pos);
  const lines = before.split('\n');
  activeLine.value = lines.length;
}

function refreshAutocomplete(el, force = false) {
  if (!el) return;
  const pos = el.selectionStart || 0;
  if (el.selectionEnd !== pos && !force) {
    closeAutocomplete();
    return;
  }
  const result = getMirvmCompletions(source.value, pos, force);
  if (!result) {
    closeAutocomplete();
    return;
  }
  const before = source.value.slice(0, pos);
  const lines = before.split('\n');
  const lineIdx = lines.length - 1;
  const col = lines[lineIdx].length;
  const lineHeight = 21.25; // 12.5px * 1.7
  const charWidth = 7.5;
  ac.value = {
    open: true,
    from: result.from,
    to: result.to,
    items: result.items,
    index: 0,
    top: Math.round(12 + (lineIdx + 1) * lineHeight),
    left: Math.min(Math.round(14 + col * charWidth), 320),
  };
}

function acceptCompletion(item) {
  const el = editorEl.value;
  if (!el || !item) return;
  const { from, to } = ac.value;
  const insert = item.insert;
  const nextVal = source.value.slice(0, from) + insert + source.value.slice(to);
  source.value = nextVal;
  // Place cursor sensibly inside empty braces/parens if snippet has them
  let caret = from + insert.length;
  const emptyPair = insert.indexOf('{\n    \n}');
  if (emptyPair >= 0) {
    caret = from + emptyPair + 6;
  } else if (insert.endsWith('()')) {
    caret = from + insert.length - 1;
  } else if (insert.endsWith('""')) {
    caret = from + insert.length - 1;
  }
  closeAutocomplete();
  nextTick(() => {
    el.focus();
    el.selectionStart = el.selectionEnd = caret;
    updateCaretMeta(el);
    if (insert.endsWith('::')) {
      refreshAutocomplete(el, true);
    }
  });
}

function onEditorInput(event) {
  updateCaretMeta(event.target);
  refreshAutocomplete(event.target, false);
}

function onEditorClick(event) {
  updateCaretMeta(event.target);
  closeAutocomplete();
}

function onEditorKeydown(event) {
  const el = event.target;

  if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
    event.preventDefault();
    compileNow();
    return;
  }

  if (event.ctrlKey && event.code === 'Space') {
    event.preventDefault();
    refreshAutocomplete(el, true);
    return;
  }

  if (ac.value.open) {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      ac.value.index = (ac.value.index + 1) % ac.value.items.length;
      return;
    }
    if (event.key === 'ArrowUp') {
      event.preventDefault();
      ac.value.index = (ac.value.index - 1 + ac.value.items.length) % ac.value.items.length;
      return;
    }
    if (event.key === 'Tab' || event.key === 'Enter') {
      event.preventDefault();
      acceptCompletion(ac.value.items[ac.value.index]);
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      closeAutocomplete();
      return;
    }
  }

  if (event.key === 'Tab') {
    event.preventDefault();
    const start = el.selectionStart;
    const end = el.selectionEnd;
    source.value = `${source.value.slice(0, start)}    ${source.value.slice(end)}`;
    nextTick(() => {
      el.selectionStart = el.selectionEnd = start + 4;
      updateCaretMeta(el);
    });
    return;
  }

  if (event.key === 'Enter') {
    event.preventDefault();
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const lineStart = source.value.lastIndexOf('\n', start - 1) + 1;
    const currentLine = source.value.slice(lineStart, start);
    const indent = (currentLine.match(/^\s*/) || [''])[0];
    const extra = /\{\s*$/.test(currentLine) ? '    ' : '';
    const insertion = `\n${indent}${extra}`;
    source.value = source.value.slice(0, start) + insertion + source.value.slice(end);
    nextTick(() => {
      el.selectionStart = el.selectionEnd = start + insertion.length;
      updateCaretMeta(el);
    });
  }
}

function onGlobalKeydown(event) {
  if (event.key === 'Escape' && expanded.value && !ac.value.open) {
    setExpanded(false);
  }
}

watch(isDark, dark => {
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
  if (previewFrame.value) {
    detachFrame = mountPreviewFrame(previewFrame.value, zh.value);
  }
  document.addEventListener('visibilitychange', onVisibilityChange);
  window.addEventListener('keydown', onGlobalKeydown);
  boot();
});

onBeforeUnmount(() => {
  expandAnim?.cancel();
  setExpanded(false, false);
  document.removeEventListener('visibilitychange', onVisibilityChange);
  window.removeEventListener('keydown', onGlobalKeydown);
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
    <header class="lesson-tools mv-tools">
      <div class="lesson-meta">
        <span class="lesson-badge">LIVE WASM · mircc → mirvm</span>
        <div class="lesson-tabs" role="tablist" :aria-label="zh ? '模块视图' : 'Module views'">
          <button
            type="button"
            role="tab"
            class="lesson-tab"
            :class="{ active: activeTab === 'code' }"
            :aria-selected="activeTab === 'code'"
            @click="activeTab = 'code'"
          >
            module.rs
          </button>
          <button
            type="button"
            role="tab"
            class="lesson-tab"
            :class="{ active: activeTab === 'bind' }"
            :aria-selected="activeTab === 'bind'"
            @click="activeTab = 'bind'"
          >
            .bind.rs
          </button>
          <button
            type="button"
            role="tab"
            class="lesson-tab"
            :class="{ active: activeTab === 'inspect' }"
            :aria-selected="activeTab === 'inspect'"
            @click="activeTab = 'inspect'"
          >
            {{ zh ? '模块检视' : 'Inspector' }}
          </button>
        </div>
      </div>

      <div class="mv-actions">
        <button
          type="button"
          class="mv-btn subtle"
          :disabled="status !== 'ready'"
          @click="toggleLocale"
        >
          {{ localeZh ? 'I18n: 中文' : 'I18n: EN' }}
        </button>
        <button
          type="button"
          class="mv-btn warn"
          :class="{ active: faultMode }"
          :disabled="status !== 'ready'"
          @click="triggerMountFault"
        >
          {{ zh ? '触发 Fault' : 'Mount Fault' }}
        </button>
        <button
          type="button"
          class="mv-btn primary"
          :disabled="status !== 'ready'"
          @click="compileNow"
        >
          <span>{{ zh ? '编译并热重载' : 'Compile & Reload' }}</span>
          <kbd>⌘↵</kbd>
        </button>
        <button
          type="button"
          class="mv-btn icon-only"
          :class="{ active: expanded }"
          :aria-pressed="expanded"
          :title="expanded ? (zh ? '退出全屏 (Esc)' : 'Exit fullscreen (Esc)') : (zh ? '放大铺满窗口' : 'Expand to full window')"
          :aria-label="expanded ? (zh ? '退出全屏' : 'Exit fullscreen') : (zh ? '放大铺满窗口' : 'Expand to full window')"
          @click="toggleExpanded"
        >
          <svg v-if="!expanded" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path d="M9.5 2.5H13.5V6.5M6.5 13.5H2.5V9.5M13.5 2.5L9 7M2.5 13.5L7 9" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
          <svg v-else width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path d="M13.5 6.5H9.5V2.5M2.5 9.5H6.5V13.5M9.5 6.5L14 2M6.5 9.5L2 14" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
          </svg>
          <span class="mv-expand-label">{{ expanded ? (zh ? '还原' : 'Exit') : (zh ? '全屏' : 'Expand') }}</span>
        </button>
      </div>
    </header>

    <div class="mv-presets">
      <button
        v-for="preset in PRESETS"
        :key="preset.id"
        type="button"
        class="mirui-pill"
        :class="{ active: !faultMode && activePreset === preset.id }"
        @click="selectPreset(preset)"
      >
        {{ zh ? preset.zh : preset.en }}
      </button>
      <span class="mv-shortcut-note">
        {{ zh ? 'Ctrl+Space 代码补全 · ⌘↵ 热编译' : 'Ctrl+Space autocomplete · ⌘↵ reload' }}
      </span>
    </div>

    <div ref="panes" class="mv-panes" :style="{ '--mv-split': split + '%' }">
      <div class="mv-left-pane">
        <!-- Live Syntax-Highlighted Editor -->
        <div v-show="activeTab === 'code'" class="mv-editor-scroll">
          <div class="mv-editor-inner" :style="{ '--ln-w': lineNumWidth }">
            <div class="mv-gutter" aria-hidden="true">
              <div
                v-for="(_, idx) in sourceLines"
                :key="idx"
                class="mv-ln"
                :class="{ current: activeLine === idx + 1 }"
              >{{ idx + 1 }}</div>
            </div>
            <div class="mv-code-stack">
              <pre class="mv-highlight" aria-hidden="true"><code v-html="highlightedSource"></code></pre>
              <textarea
                ref="editorEl"
                v-model="source"
                class="mv-textarea"
                spellcheck="false"
                autocomplete="off"
                autocorrect="off"
                autocapitalize="off"
                :aria-label="zh ? '动态模块 Rust DSL 源码编辑器' : 'Dynamic module Rust DSL code editor'"
                @input="onEditorInput"
                @click="onEditorClick"
                @keyup="e => updateCaretMeta(e.target)"
                @keydown="onEditorKeydown"
                @blur="() => setTimeout(closeAutocomplete, 120)"
              ></textarea>

              <div
                v-if="ac.open && ac.items.length"
                class="mv-ac-menu"
                role="listbox"
                :style="{ top: ac.top + 'px', left: ac.left + 'px' }"
              >
                <button
                  v-for="(item, idx) in ac.items"
                  :key="item.label + '-' + item.kind"
                  type="button"
                  role="option"
                  class="mv-ac-item"
                  :class="{ active: idx === ac.index }"
                  :aria-selected="idx === ac.index"
                  @mousedown.prevent="acceptCompletion(item)"
                >
                  <span class="mv-ac-kind" :data-kind="item.kind">{{ item.kind }}</span>
                  <span class="mv-ac-label">{{ item.label }}</span>
                  <span class="mv-ac-detail">{{ item.detail }}</span>
                </button>
              </div>
            </div>
          </div>
        </div>

        <!-- Syntax-Highlighted Generated .bind.rs -->
        <div v-show="activeTab === 'bind'" class="mv-editor-scroll">
          <div class="mv-editor-inner" :style="{ '--ln-w': Math.max(2, String(bindLines.length).length) + 'ch' }">
            <div class="mv-gutter" aria-hidden="true">
              <div v-for="(_, idx) in bindLines" :key="idx" class="mv-ln">{{ idx + 1 }}</div>
            </div>
            <pre class="mv-highlight mv-bind-pre"><code v-html="highlightedBind"></code></pre>
          </div>
        </div>

        <!-- Module Inspector -->
        <div v-show="activeTab === 'inspect'" class="mv-inspect-wrap">
          <div class="mv-stat-grid">
            <div class="mv-stat">
              <span class="mv-stat-k">.mirx bundle</span>
              <strong class="mv-stat-v">{{ report.mirx_bytes }} B</strong>
            </div>
            <div class="mv-stat">
              <span class="mv-stat-k">MRVM bytecode</span>
              <strong class="mv-stat-v">{{ report.mrvm_bytes }} B</strong>
            </div>
            <div class="mv-stat">
              <span class="mv-stat-k">{{ zh ? '函数 / 蓝图' : 'Fns / Blueprints' }}</span>
              <strong class="mv-stat-v">{{ report.fn_count }} / {{ report.blueprint_count }}</strong>
            </div>
            <div class="mv-stat">
              <span class="mv-stat-k">{{ zh ? '编译耗时' : 'Compile time' }}</span>
              <strong class="mv-stat-v">{{ Number(report.elapsed_ms || 0).toFixed(1) }} ms</strong>
            </div>
          </div>

          <div class="mv-inspect-block">
            <span class="mv-stat-k">{{ zh ? '推导权限掩码（CapabilityMask）' : 'Derived CapabilityMask' }}</span>
            <div class="mv-chip-row">
              <code v-for="cap in report.capabilities" :key="cap" class="mv-chip">{{ cap }}</code>
              <span v-if="!report.capabilities?.length" class="mv-empty">NONE</span>
            </div>
          </div>

          <div class="mv-inspect-block">
            <span class="mv-stat-k">{{ zh ? '导出符号（Exports）' : 'Exported Symbols' }}</span>
            <div class="mv-chip-row">
              <code v-for="m in report.models" :key="'m-' + m" class="mv-chip model">model {{ m }}</code>
              <code v-for="c in report.composes" :key="'c-' + c" class="mv-chip compose">compose {{ c }}</code>
            </div>
          </div>
        </div>

        <div class="mv-status-bar" :class="{ err: !report.ok }">
          <template v-if="faultMode">
            <span class="mv-dot warn"></span>
            <span>
              {{ zh
                ? 'Mount Fault 演示中 · 原始模块与 Model 状态仍保持安全隔离'
                : 'Mount Fault active · module runtime remains panic-free and isolated' }}
            </span>
          </template>
          <template v-else-if="!report.ok">
            <span class="mv-dot err"></span>
            <span class="mv-err-text">{{ report.error }}</span>
          </template>
          <template v-else>
            <span class="mv-dot ok"></span>
            <span>
              {{ zh
                ? `已加载 · ${report.mirx_bytes} B .mirx（MRVM ${report.mrvm_bytes} B）· ${Number(report.elapsed_ms || 0).toFixed(1)} ms · 热重载 ${reloadCount} 次`
                : `Live · ${report.mirx_bytes} B .mirx (${report.mrvm_bytes} B MRVM) · ${Number(report.elapsed_ms || 0).toFixed(1)} ms · ${reloadCount} hot-reloads` }}
            </span>
          </template>
        </div>
      </div>

      <div
        role="separator"
        tabindex="0"
        aria-orientation="vertical"
        class="lesson-divider mv-divider"
        :aria-label="zh ? '调整分栏宽度' : 'Adjust pane widths'"
        :aria-valuenow="split"
        aria-valuemin="30"
        aria-valuemax="75"
        @pointerdown.prevent="grabDivider"
        @pointermove="moveDivider"
        @lostpointercapture="endDivider"
        @pointercancel="endDivider"
        @pointerup="endDivider"
        @keydown.left.prevent="setSplit(split - 2)"
        @keydown.right.prevent="setSplit(split + 2)"
        @keydown.home.prevent="setSplit(54)"
        @dblclick="setSplit(54)"
      ></div>

      <div class="lesson-preview mv-preview" :data-status="status">
        <div class="lesson-device">
          <div ref="previewFrame" class="preview-frame">
            <canvas
              ref="canvas"
              tabindex="0"
              :aria-label="zh ? 'mirvm 实时渲染画布' : 'mirvm live render canvas'"
            ></canvas>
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
                {{ zh
                  ? '运行 `bun run --cwd docs playground`（需要 trunk）即可启用实时画布。'
                  : 'Run `bun run --cwd docs playground` (requires trunk) to enable the live canvas.' }}
              </span>
            </template>
            <template v-else>
              <span>{{ zh ? '沙箱运行时异常' : 'Playground runtime halted' }}</span>
              <button type="button" class="site-cta" @click="boot">
                {{ zh ? '重新打开' : 'Reopen preview' }}
              </button>
            </template>
          </div>
        </Transition>
      </div>
    </div>

    <footer class="lesson-footer">
      <div class="lesson-exercise">
        <span class="lesson-try-dot" aria-hidden="true"></span>
        <p>{{ footerTip }}</p>
      </div>
      <div class="lesson-footer-actions">
        <button
          v-if="expanded"
          type="button"
          class="lesson-open-ext"
          @click="setExpanded(false)"
        >
          {{ zh ? '退出全屏 (Esc)' : 'Exit fullscreen (Esc)' }}
        </button>
      </div>
    </footer>
    </section>
  </div>
</template>

<style>
html.mv-lock-scroll {
  overflow: hidden !important;
}
</style>

<style scoped>
.mv-host {
  position: relative;
  margin: 22px 0 30px;
}

.mv-scrim {
  position: fixed;
  inset: 0;
  z-index: 199;
  background: rgba(10, 12, 18, 0.52);
  backdrop-filter: blur(6px);
}

.mv-scrim-enter-active,
.mv-scrim-leave-active {
  transition: opacity 260ms ease;
}

.mv-scrim-enter-from,
.mv-scrim-leave-to {
  opacity: 0;
}

.mv-studio {
  --preview-height: clamp(320px, 46vh, 420px);
  display: flex;
  flex-direction: column;
  margin: 0;
}

.mv-studio.mv-expanded {
  position: fixed;
  inset: 0;
  z-index: 200;
  width: 100vw;
  height: 100dvh;
  margin: 0;
  border: 0;
  border-radius: 0;
  container-type: normal;
  --preview-height: clamp(360px, 68vh, 720px);
}

.mv-tools {
  border-bottom: 1px solid var(--site-rule-strong);
}

.mv-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.mv-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 29px;
  padding: 0 10px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 8px;
  background: var(--site-panel);
  box-shadow: inset 0 1px 0 var(--rim-top);
  color: var(--site-ink);
  font: 550 12px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: background-color 140ms ease, border-color 140ms ease, color 140ms ease, opacity 140ms ease;
}

.mv-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.mv-btn.subtle:hover:not(:disabled),
.mv-btn.icon-only:hover:not(:disabled) {
  background: var(--site-hover);
}

.mv-btn.icon-only.active {
  border-color: color-mix(in srgb, var(--site-blue) 45%, var(--site-rule-strong));
  background: var(--site-blue-wash);
  color: var(--site-blue-ink);
}

.mv-btn.warn {
  color: #d9534f;
  border-color: rgba(217, 83, 79, 0.36);
}

.mv-btn.warn.active,
.mv-btn.warn:hover:not(:disabled) {
  background: rgba(217, 83, 79, 0.12);
}

.mv-btn.primary {
  background: var(--vp-c-brand-1);
  border-color: var(--vp-c-brand-1);
  box-shadow: none;
  color: #fff;
}

.mv-btn.primary:hover:not(:disabled) {
  filter: brightness(1.06);
}

.mv-btn kbd {
  padding: 1px 5px;
  border-radius: 4px;
  background: rgba(255, 255, 255, 0.18);
  font: 600 10px/1.3 var(--font-mono);
}

.mv-presets {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  padding: 8px 14px;
  border-bottom: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
}

.mv-shortcut-note {
  margin-left: auto;
  font: 500 11px/1.4 var(--font-mono);
  color: var(--site-faint);
}

.mv-panes {
  position: relative;
  display: grid;
  grid-template-columns: minmax(280px, var(--mv-split, 54%)) minmax(280px, 1fr);
  height: max(clamp(440px, 56vh, 540px), calc(var(--preview-height, 360px) + 44px));
  min-height: 360px;
}

.mv-studio.mv-expanded .mv-panes {
  flex: 1 1 0;
  height: auto;
  min-height: 0;
}

.mv-panes.dragging {
  user-select: none;
}

.mv-left-pane {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  background: var(--code-bg);
}

.mv-editor-scroll {
  flex: 1 1 0;
  min-height: 0;
  overflow: auto;
  overscroll-behavior: contain;
  background: var(--code-bg);
}

.mv-editor-inner {
  display: flex;
  align-items: stretch;
  min-height: 100%;
  min-width: max-content;
}

.mv-gutter {
  position: sticky;
  left: 0;
  z-index: 2;
  flex: 0 0 auto;
  padding: 12px 0 28px;
  background: var(--code-bg);
  border-right: 1px solid color-mix(in srgb, var(--site-rule) 75%, transparent);
  user-select: none;
}

.mv-ln {
  box-sizing: content-box;
  width: var(--ln-w, 3ch);
  padding: 0 11px 0 14px;
  color: var(--site-faint);
  font: 450 12.5px/1.7 var(--font-mono);
  font-variant-numeric: tabular-nums;
  text-align: right;
}

.mv-ln.current {
  color: var(--site-blue-ink);
  font-weight: 600;
}

.mv-code-stack {
  position: relative;
  flex: 1 0 auto;
  min-width: 360px;
}

.mv-highlight,
.mv-textarea {
  margin: 0;
  padding: 12px 24px 28px 14px;
  font: 450 12.5px/1.7 var(--font-mono);
  letter-spacing: 0;
  tab-size: 4;
  white-space: pre;
  word-wrap: normal;
}

.mv-highlight {
  min-height: 100%;
  color: var(--code-ink);
  pointer-events: none;
}

.mv-highlight code {
  font: inherit;
  color: inherit;
  background: transparent;
  padding: 0;
}

.mv-bind-pre {
  flex: 1 0 auto;
  pointer-events: auto;
  user-select: text;
}

.mv-textarea {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  border: 0;
  outline: none;
  resize: none;
  overflow: hidden;
  background: transparent;
  color: transparent;
  -webkit-text-fill-color: transparent;
  caret-color: var(--site-ink);
}

.mv-textarea::selection {
  background: color-mix(in srgb, var(--site-blue) 28%, transparent);
  -webkit-text-fill-color: transparent;
}

.mv-ac-menu {
  position: absolute;
  z-index: 20;
  min-width: 240px;
  max-width: 340px;
  max-height: 220px;
  overflow-y: auto;
  padding: 4px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 10px;
  background: var(--site-panel);
  box-shadow: 0 12px 30px rgba(0, 0, 0, 0.28), inset 0 1px 0 var(--rim-top);
}

.mv-ac-item {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 5px 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--site-ink);
  font: 500 12px/1.35 var(--font-mono);
  text-align: left;
  cursor: pointer;
}

.mv-ac-item:hover,
.mv-ac-item.active {
  background: var(--site-blue-wash);
  color: var(--site-blue-ink);
}

.mv-ac-kind {
  flex: 0 0 auto;
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--site-panel-2);
  color: var(--site-muted);
  font: 600 9.5px/1.3 var(--font-mono);
  text-transform: uppercase;
}

.mv-ac-kind[data-kind="widget"],
.mv-ac-kind[data-kind="type"] { color: var(--syn-type, var(--site-blue-ink)); }
.mv-ac-kind[data-kind="macro"] { color: var(--syn-mac); }
.mv-ac-kind[data-kind="attr"] { color: var(--syn-attr); }
.mv-ac-kind[data-kind="token"],
.mv-ac-kind[data-kind="enum"] { color: var(--syn-str); }
.mv-ac-kind[data-kind="keyword"],
.mv-ac-kind[data-kind="event"] { color: var(--syn-kw); }

.mv-ac-label {
  flex: 1 1 auto;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.mv-ac-detail {
  flex: 0 1 auto;
  font-size: 10.5px;
  color: var(--site-faint);
  white-space: nowrap;
}

.mv-inspect-wrap {
  flex: 1 1 0;
  min-height: 0;
  overflow: auto;
  padding: 16px;
  display: flex;
  flex-direction: column;
  gap: 14px;
  background: var(--site-panel);
}

.mv-stat-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.mv-stat {
  padding: 10px 12px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 10px;
  background: var(--site-panel-2);
  display: flex;
  flex-direction: column;
  gap: 3px;
}

.mv-stat-k {
  font: 600 10.5px/1.4 var(--font-mono);
  text-transform: uppercase;
  letter-spacing: 0.04em;
  color: var(--site-muted);
}

.mv-stat-v {
  font: 600 16px/1.3 var(--font-mono);
  color: var(--site-ink);
}

.mv-inspect-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.mv-chip-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.mv-chip {
  padding: 3px 8px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  font: 600 11px/1.4 var(--font-mono);
  color: var(--site-blue-ink);
}

.mv-chip.model {
  color: #2e8b57;
}

.mv-chip.compose {
  color: var(--vp-c-brand-1);
}

.mv-empty {
  font: 500 11.5px/1.4 var(--font-mono);
  color: var(--site-muted);
}

.mv-status-bar {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 7px 12px;
  border-top: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  font: 500 11.5px/1.45 var(--font-mono);
  color: var(--site-muted);
}

.mv-status-bar.err {
  background: rgba(217, 83, 79, 0.1);
  color: #e05252;
}

.mv-err-text {
  white-space: pre-wrap;
  word-break: break-word;
}

.mv-dot {
  flex: 0 0 auto;
  width: 7px;
  height: 7px;
  margin-top: 5px;
  border-radius: 50%;
}

.mv-dot.ok { background: #2f9e44; }
.mv-dot.warn { background: #e67700; }
.mv-dot.err { background: #e03131; }

.mv-preview {
  min-width: 0;
  min-height: 0;
  overflow: auto;
}

.mv-unavail-sub {
  max-width: 300px;
  font-size: 12px;
  color: var(--site-muted);
  text-align: center;
}

.lesson-footer {
  border-top: 1px solid var(--site-rule-strong);
}

@media (max-width: 860px) {
  .mv-panes {
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(280px, auto) minmax(320px, 1fr);
    height: auto;
  }

  .mv-preview {
    grid-row: 1;
    border-bottom: 1px solid var(--site-rule-strong);
  }

  .mv-left-pane {
    grid-row: 2;
    min-height: 360px;
  }

  .mv-divider,
  .mv-shortcut-note {
    display: none;
  }
}
</style>
