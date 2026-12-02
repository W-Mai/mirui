<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useData, withBase } from 'vitepress';

const { lang, isDark } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const PRESETS = [
  {
    id: 'telemetry',
    theme: 'telemetry',
    en: 'Telemetry HUD',
    zh: '遥测仪表盘',
    hintEn: 'Initial dynamic module with #[model(export)], walk 0..14, co-packaged font/image/vector & i18n.',
    hintZh: '初始动态模块：含 #[model(export)]、walk 0..14、同包字体/图像/矢量与多语言。',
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
        Column (style: PANEL_CARD, frame: (332, 232)) {
            Row (width: 304, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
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

            Row (width: 304, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: 34,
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

            Column (style: GAUGE_WELL, width: 304, height: 24) {
                Row (gap: 3, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            frame: (18, 14),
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

            Row (width: 304, gap: 8) {
                Button (style: BTN_PRIMARY, frame: (116, 30), capacity: 16, "+400 RPM") on Tap {
                    state.rev(400);
                }
                Button (style: BTN_NEUTRAL, frame: (90, 30), capacity: 12, "Mode") on Tap {
                    state.cycle_mode();
                }
                Button (style: BTN_GHOST, frame: (82, 30), capacity: 12, "Reset") on Tap {
                    state.reset();
                }
            }

            Row (width: 304, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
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
    hintEn: 'Hot-reloads layout, green gauge bars & track_emblem while keeping live Telemetry::rpm intact!',
    hintZh: '热替换界面布局、绿色灯条与 track_emblem，实时保留当前 Telemetry::rpm 与驾驶模式！',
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
        Column (style: PANEL_CARD, frame: (332, 232)) {
            Row (width: 304, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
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

            Row (width: 304, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                Row (gap: 6, align: AlignItems::FlexEnd) {
                    Text (
                        capacity: 12,
                        font_size: 34,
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

            Column (style: GAUGE_WELL, width: 304, height: 24) {
                Row (gap: 3, align: AlignItems::Center) {
                    walk 0..14 with idx {
                        Column (
                            frame: (18, 14),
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

            Row (width: 304, gap: 8) {
                Button (style: BTN_PRIMARY, frame: (116, 30), capacity: 16, "+600 REV") on Tap {
                    state.rev(600);
                }
                Button (style: BTN_NEUTRAL, frame: (90, 30), capacity: 12, "Map") on Tap {
                    state.cycle_mode();
                }
                Button (style: BTN_GHOST, frame: (82, 30), capacity: 12, "Zero") on Tap {
                    state.reset();
                }
            }

            Row (width: 304, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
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
    hintEn: 'Compact starter module — edit labels, step values, or colors and press Cmd/Ctrl+Enter.',
    hintZh: '极简入门模块：任意修改文案、步长或颜色，按 Cmd/Ctrl+Enter 即可热编译生效。',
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
            frame: (332, 232),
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
                font_size: 42,
                text_color: \${ if state.count() < 0 { ColorToken::Error } else { ColorToken::Primary } },
                \${ format_args!("{:+}", state.count()) }
            )
            Row (gap: 8) {
                Button (
                    frame: (86, 32),
                    border_radius: 8,
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface,
                    "-1"
                ) on Tap {
                    state.add(-1);
                }
                Button (
                    frame: (96, 32),
                    border_radius: 8,
                    normal_color: ColorToken::Primary,
                    pressed_color: ColorToken::Secondary,
                    text_color: ColorToken::OnPrimary,
                    "+5"
                ) on Tap {
                    state.add(5);
                }
                Button (
                    frame: (76, 32),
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
    hintEn: 'mircc rejects unsafe blocks at compile time while keeping the running HUD and its state untouched.',
    hintZh: 'mircc 在编译期直接拒绝 unsafe 代码块，运行中的界面与状态保持原样不受影响。',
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

const canvas = ref(null);
const activePreset = ref('telemetry');
const activeTab = ref('code'); // 'code' | 'bind' | 'inspect'
const source = ref(PRESETS[0].code);
const bundleTheme = ref('telemetry');
const localeZh = ref(false);
const status = ref('loading'); // 'loading' | 'ready' | 'unavailable' | 'error'
const faultMode = ref(false);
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
const reloadCount = ref(0);

let playground;
let rafId;
let generation = 0;

const currentPresetObj = computed(() => PRESETS.find(p => p.id === activePreset.value) || PRESETS[0]);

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
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    canvas.value.width = Math.round(380 * dpr);
    canvas.value.height = Math.round(280 * dpr);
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
  activePreset.value = preset.id;
  bundleTheme.value = preset.theme;
  source.value = preset.code;
  faultMode.value = false;
  if (playground) {
    compileNow();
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

function onEditorKeydown(event) {
  if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
    event.preventDefault();
    compileNow();
    return;
  }
  if (event.key === 'Tab') {
    event.preventDefault();
    const el = event.target;
    const start = el.selectionStart;
    const end = el.selectionEnd;
    source.value = `${source.value.slice(0, start)}    ${source.value.slice(end)}`;
    requestAnimationFrame(() => {
      el.selectionStart = el.selectionEnd = start + 4;
    });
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
  if (playground) {
    playground.set_locale(isZh);
    if (rafId === undefined) draw();
  }
});

onMounted(() => {
  document.addEventListener('visibilitychange', onVisibilityChange);
  boot();
});

onBeforeUnmount(() => {
  document.removeEventListener('visibilitychange', onVisibilityChange);
  release();
});
</script>

<template>
  <section class="mv-studio" :aria-label="zh ? 'mircc + mirvm 交互式沙箱' : 'Interactive mircc + mirvm Playground'">
    <header class="mv-head">
      <div class="mv-head-left">
        <span class="mv-badge">LIVE WASM · mircc → .mirx → mirvm</span>
        <strong class="mv-title">
          {{ zh ? '浏览器内实时编译与热更新工作台' : 'In-Browser Compiler & Hot-Reload Sandbox' }}
        </strong>
      </div>
      <div class="mv-head-actions">
        <button type="button" class="mv-btn subtle" @click="toggleLocale" :disabled="status !== 'ready'">
          {{ localeZh ? 'I18n: 中文' : 'I18n: EN' }}
        </button>
        <button
          type="button"
          class="mv-btn warn"
          :class="{ active: faultMode }"
          @click="triggerMountFault"
          :disabled="status !== 'ready'"
        >
          {{ zh ? '触发 Mount Fault' : 'Mount Fault' }}
        </button>
        <button type="button" class="mv-btn primary" @click="compileNow" :disabled="status !== 'ready'">
          <span>{{ zh ? '编译并热重载' : 'Compile & Reload' }}</span>
          <kbd>⌘↵</kbd>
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
    </div>

    <div class="mv-body">
      <div class="mv-editor-pane">
        <div class="mv-tabs">
          <button
            type="button"
            class="mv-tab"
            :class="{ active: activeTab === 'code' }"
            @click="activeTab = 'code'"
          >
            module.rs
          </button>
          <button
            type="button"
            class="mv-tab"
            :class="{ active: activeTab === 'bind' }"
            @click="activeTab = 'bind'"
          >
            generated .bind.rs
          </button>
          <button
            type="button"
            class="mv-tab"
            :class="{ active: activeTab === 'inspect' }"
            @click="activeTab = 'inspect'"
          >
            {{ zh ? '模块检视' : 'Inspector' }}
          </button>
          <span class="mv-tab-hint">
            {{ zh ? currentPresetObj.hintZh : currentPresetObj.hintEn }}
          </span>
        </div>

        <div v-show="activeTab === 'code'" class="mv-code-wrap">
          <textarea
            v-model="source"
            class="mv-textarea"
            spellcheck="false"
            autocomplete="off"
            autocorrect="off"
            autocapitalize="off"
            :aria-label="zh ? '动态模块 Rust DSL 源码' : 'Dynamic module Rust DSL source'"
            @keydown="onEditorKeydown"
          ></textarea>
        </div>

        <div v-show="activeTab === 'bind'" class="mv-pre-wrap">
          <pre class="mv-pre"><code>{{ report.bind_rs || (zh ? '// 编译成功后将在此展示 mircc 生成的强类型宿主管线 .bind.rs' : '// Typed host bindings generated by mircc appear here after compile') }}</code></pre>
        </div>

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
                ? '正在展示 mirvm::mount("playground::missing_panel") 的非 panic 故障画框 — 点击「编译并热重载」立即恢复。'
                : 'Showing non-panicking mirvm::mount("playground::missing_panel") fault frame — click Compile & Reload to recover.' }}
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
                ? `已加载 · ${report.mirx_bytes} B .mirx（MRVM ${report.mrvm_bytes} B）· 热重载 ${reloadCount} 次`
                : `Live · ${report.mirx_bytes} B .mirx (${report.mrvm_bytes} B MRVM) · ${reloadCount} hot-reloads` }}
            </span>
          </template>
        </div>
      </div>

      <div class="mv-stage-pane">
        <div class="mv-canvas-bezel">
          <canvas
            ref="canvas"
            class="mv-canvas"
            width="380"
            height="280"
            style="width: 380px; height: 280px"
          ></canvas>
          <div v-if="status === 'loading'" class="mv-overlay">
            <span>{{ zh ? '正在按需加载 mircc + mirvm WebAssembly 模块…' : 'Lazy-loading mircc + mirvm WebAssembly bundle…' }}</span>
          </div>
          <div v-else-if="status === 'unavailable'" class="mv-overlay">
            <strong>{{ zh ? '本地尚未构建 /play-vm/ Wasm 产物' : 'Local /play-vm/ Wasm bundle not built yet' }}</strong>
            <p>
              {{ zh
                ? '在仓库根目录运行 `bun run --cwd docs playground`（需要 trunk），即可启用浏览器内实时编译与画布预览。'
                : 'Run `bun run --cwd docs playground` (requires trunk) to enable the live in-browser compiler and canvas.' }}
            </p>
          </div>
          <div v-else-if="status === 'error'" class="mv-overlay">
            <strong>{{ zh ? '沙箱运行时异常' : 'Playground runtime halted' }}</strong>
            <button type="button" class="mv-btn primary" @click="boot">
              {{ zh ? '重新初始化' : 'Restart' }}
            </button>
          </div>
        </div>
        <p class="mv-stage-tip">
          {{ zh
            ? '试试先点两次 +400 RPM 或切换 Mode，再点上方「赛道模式（热替换保状态）」：界面、贴图与算法当场切换，但当前 RPM 数值毫发无损。'
            : 'Try tapping +400 RPM twice or cycling Mode, then click "Track HUD (Hot-Swap)": layout, artwork, and formulas swap live while your RPM survives.' }}
        </p>
      </div>
    </div>
  </section>
</template>

<style scoped>
.mv-studio {
  margin: 22px 0 30px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 16px;
  overflow: hidden;
  background: var(--site-panel);
  box-shadow: inset 0 1px 0 var(--rim-top), var(--site-shadow);
}

.mv-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px 14px;
  padding: 11px 15px;
  border-bottom: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
}

.mv-head-left {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px 10px;
  min-width: 0;
}

.mv-badge {
  padding: 2px 8px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 6px;
  background: var(--site-panel);
  color: var(--site-blue-ink);
  font: 600 10.5px/1.5 var(--font-mono);
  letter-spacing: 0.02em;
}

.mv-title {
  font-size: 13.5px;
  color: var(--site-ink);
}

.mv-head-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 7px;
}

.mv-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 30px;
  padding: 0 11px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 8px;
  background: var(--site-panel);
  color: var(--site-ink);
  font: 600 12px/1 var(--font-sans);
  cursor: pointer;
  transition: background-color 140ms ease, border-color 140ms ease, opacity 140ms ease;
}

.mv-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.mv-btn.subtle:hover:not(:disabled) {
  background: var(--site-hover);
}

.mv-btn.warn {
  color: #d9534f;
  border-color: rgba(217, 83, 79, 0.38);
}

.mv-btn.warn.active,
.mv-btn.warn:hover:not(:disabled) {
  background: rgba(217, 83, 79, 0.12);
}

.mv-btn.primary {
  background: var(--vp-c-brand-1);
  border-color: var(--vp-c-brand-1);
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
  gap: 6px;
  padding: 9px 15px;
  border-bottom: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
}

.mv-body {
  display: grid;
  grid-template-columns: minmax(0, 1.25fr) minmax(380px, 412px);
  min-height: 410px;
}

.mv-editor-pane {
  display: flex;
  flex-direction: column;
  min-width: 0;
  border-right: 1px solid var(--site-rule-strong);
}

.mv-tabs {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px;
  padding: 7px 12px;
  border-bottom: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
}

.mv-tab {
  height: 26px;
  padding: 0 9px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--site-muted);
  font: 500 11.5px/1 var(--font-mono);
  cursor: pointer;
}

.mv-tab.active {
  border-color: var(--site-rule-strong);
  background: var(--site-panel);
  color: var(--site-ink);
}

.mv-tab-hint {
  margin-left: auto;
  font-size: 11px;
  color: var(--site-muted);
  max-width: 320px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.mv-code-wrap,
.mv-pre-wrap,
.mv-inspect-wrap {
  flex: 1 1 auto;
  min-height: 330px;
  max-height: 440px;
  overflow: auto;
  background: var(--site-panel);
}

.mv-textarea {
  display: block;
  width: 100%;
  height: 372px;
  padding: 12px 14px;
  border: 0;
  outline: none;
  resize: vertical;
  background: transparent;
  color: var(--site-ink);
  font: 400 12px/1.55 var(--font-mono);
  tab-size: 4;
  white-space: pre;
}

.mv-pre {
  margin: 0;
  padding: 12px 14px;
  font: 400 11.5px/1.55 var(--font-mono);
  color: var(--site-ink);
  white-space: pre-wrap;
  word-break: break-word;
}

.mv-inspect-wrap {
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 14px;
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
  padding: 8px 12px;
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

.mv-dot.ok {
  background: #2f9e44;
}

.mv-dot.warn {
  background: #e67700;
}

.mv-dot.err {
  background: #e03131;
}

.mv-stage-pane {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
  padding: 16px;
  background: var(--site-panel-2);
}

.mv-canvas-bezel {
  position: relative;
  width: 380px;
  height: 280px;
  border-radius: 12px;
  overflow: hidden;
  border: 1px solid var(--site-rule-strong);
  box-shadow: 0 10px 28px rgba(0, 0, 0, 0.18);
  background: #14171f;
}

.mv-canvas {
  display: block;
  touch-action: none;
}

.mv-overlay {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 20px;
  text-align: center;
  background: rgba(16, 19, 26, 0.88);
  color: #edf1f7;
  font-size: 12.5px;
  line-height: 1.5;
}

.mv-overlay p {
  margin: 0;
  font-size: 11.5px;
  color: #aeb7c4;
}

.mv-stage-tip {
  margin: 0;
  max-width: 380px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--site-muted);
  text-align: center;
}

@media (max-width: 960px) {
  .mv-body {
    grid-template-columns: 1fr;
  }

  .mv-editor-pane {
    border-right: 0;
    border-bottom: 1px solid var(--site-rule-strong);
  }

  .mv-tab-hint {
    display: none;
  }
}
</style>
