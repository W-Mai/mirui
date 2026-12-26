//! Interactive `mirui` Crossterm TUI Workbench: Real-Time Charts, Code Viewer & Task/Log Console.
//!
//! Exercises `mirui`'s full high-level widget & reactive stack on a live terminal with zero raw
//! `World` manipulation:
//! - Multi-tab navigation (`TabBar` + animated indicator + `TabContent` + keys `1`/`2`/`3`)
//! - Real-time animated `Canvas` charts (`view_box` isotropic across HalfBlock, Braille & GUI):
//!   multi-series scrolling waveform + interactive threshold line, dual circular `arc` donut
//!   gauges, and 8-bin latency bar histogram
//! - Interactive controls: `Slider` (freq & threshold), `ProgressBar` (clickable/draggable per-core
//!   load & completion), `Switch` (live stream & `TabKey`), `Checkbox` (grid/net toggles & tasks),
//!   `Button`, `Scroll` live event log, reactive `walk` over `ModelList`, `TextInput` with shared
//!   `TextDocument` + `TextInputCaret` (Bar/Block) + CJK/Emoji, `TextSpan` syntax highlight +
//!   LSP red `UnderlineStyle::Curly`, and `AppLayer::Top` `FocusScope::modal()` Command Palette.
//!
//! Run live in your terminal:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase
//! ```
//! Or with 2×4 Braille subcell graphics, Kitty Graphics, or Sixel:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --braille
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --kitty
//! ```
//! Or jump directly to a tab (`--tab 0|1|2`), override target FPS (`--fps 60`), or run `--headless`:
//! ```bash
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --fps 60
//! cargo run -p gallery --no-default-features --features crossterm --example tui_showcase -- --headless --tab 0
//! ```

use std::borrow::Cow;

use mirui::app::plugins::{
    ArrowFocus, KeyBinding, KeyChord, KeyStroke, KeyboardFocusPlugin, KeymapPlugin, KeymapTriggered,
};
use mirui::app::{App, AppLayer};
use mirui::core::model::{ModelHandle, ModelList};
use mirui::ecs::DeltaTimeMs;
use mirui::input::event::focus::{FocusScope, Focusable, InitialFocus};
use mirui::input::event::input::{KEY_ESCAPE, Key, PhysicalKey};
use mirui::prelude::*;
use mirui::render::text_style::UnderlineStyle;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::surface::{
    CrosstermSurface, MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder, TuiViewport,
};
use mirui::ui::layout::{AlignItems, FlexDirection, JustifyContent};
use mirui::ui::text_input::{CursorShape, TextInputCaret};
use mirui::ui::theme::{ColorToken, Theme};
use mirui::ui::widgets::lazy_list::CreateCell;
use mirui::ui::widgets::switch::Toggled as SwitchToggled;
use mirui::ui::widgets::{
    Canvas, CanvasFit, ImageSource, ListItem, ParagraphStyle, TabContent, TabKey, TabSize,
    TextAlign, TextDocument, TextEditing, TextSpan, TextUnderline,
};

const EMBLEM_W: usize = 32;
const EMBLEM_H: usize = 16;

const fn build_emblem_rgba() -> [u8; EMBLEM_W * EMBLEM_H * 4] {
    let mut buf = [0u8; EMBLEM_W * EMBLEM_H * 4];
    let mut y = 0;
    while y < EMBLEM_H {
        let mut x = 0;
        while x < EMBLEM_W {
            let dx = x as i32 - (EMBLEM_W as i32 / 2);
            let dy = (y as i32 - (EMBLEM_H as i32 / 2)) * 2;
            let dist2 = dx * dx + dy * dy;
            let idx = (y * EMBLEM_W + x) * 4;
            let (r, g, b) = if dist2 <= 42 {
                (96, 175, 255)
            } else if dist2 <= 78 {
                (140, 214, 232)
            } else {
                (
                    (28 + x * 2) as u8,
                    (32 + y * 3) as u8,
                    (52 + x + y * 2) as u8,
                )
            };
            buf[idx] = r;
            buf[idx + 1] = g;
            buf[idx + 2] = b;
            buf[idx + 3] = 255;
            x += 1;
        }
        y += 1;
    }
    buf
}

static EMBLEM_RGBA: [u8; EMBLEM_W * EMBLEM_H * 4] = build_emblem_rgba();

fn emblem_image_source() -> ImageSource {
    let tex = Texture::from_static(
        &EMBLEM_RGBA,
        EMBLEM_W as u16,
        EMBLEM_H as u16,
        ColorFormat::RGBA8888,
    )
    .expect("static RGBA emblem");
    ImageSource::from(tex)
}

const SERVICE_COLUMNS: &[TableColumn] = &[
    TableColumn::const_fill("SERVICE", Fixed::ONE)
        .with_min_width_fixed(Fixed::from_int(10))
        .sortable(),
    TableColumn::const_px("STATE", Fixed::from_int(6)).sortable(),
    TableColumn::const_px("CPU", Fixed::from_int(5))
        .with_align(TextAlign::End)
        .sortable(),
];

const WAVE_SAMPLES: usize = 64;
const WAVE_WINDOW_SEC: f64 = 6.4;
const HISTOGRAM_BINS: usize = 8;
const MAX_SPIKES: usize = 8;
const MAX_TASKS: usize = 16;
const MAX_LOGS: usize = 24;

const DEMO_TREE_NAMES: [&str; 7] = [
    "src/",
    "ui/widgets/",
    "scrollbar.rs",
    "table.rs",
    "popover.rs",
    "split_pane.rs",
    "tui_showcase.rs",
];

const DEMO_SERVICES: [(&str, &str, u8); 6] = [
    ("api-gw", "RUN", 42),
    ("auth", "RUN", 18),
    ("cache", "RUN", 61),
    ("db-main", "WARN", 84),
    ("ingest", "RUN", 53),
    ("metrics", "IDLE", 9),
];

struct ShowcaseTree {
    expanded: [bool; 7],
}

impl TreeSource for ShowcaseTree {
    fn root_count(&self) -> usize {
        1
    }
    fn root_at(&self, _index: usize) -> TreeNodeId {
        TreeNodeId(0)
    }
    fn child_count(&self, id: TreeNodeId) -> usize {
        match id.0 {
            0 => 2, // ui/widgets/, tui_showcase.rs
            1 => 4, // scrollbar.rs, table.rs, popover.rs, split_pane.rs
            _ => 0,
        }
    }
    fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId {
        match (id.0, index) {
            (0, 0) => TreeNodeId(1),
            (0, 1) => TreeNodeId(6),
            (1, 0) => TreeNodeId(2),
            (1, 1) => TreeNodeId(3),
            (1, 2) => TreeNodeId(4),
            (1, 3) => TreeNodeId(5),
            _ => TreeNodeId(0),
        }
    }
    fn is_expanded(&self, id: TreeNodeId) -> bool {
        self.expanded.get(id.0 as usize).copied().unwrap_or(false)
    }
}

#[derive(Clone, Copy, Default)]
struct SpikePulse {
    time_sec: f64,
    amplitude: f32,
}

#[model]
#[derive(Default)]
struct TaskItem {
    title: String,
    #[observe]
    done: bool,
}

#[model]
impl TaskItem {
    fn set_done(&mut self, done: bool) {
        self.done = done;
    }
}

#[model]
#[derive(Default)]
struct LogEntry {
    seq: u32,
    tag: String,
    message: String,
}

#[model]
impl LogEntry {}

#[model]
struct WorkbenchState {
    #[observe]
    active_tab: u8,
    #[observe]
    modal_open: bool,
    #[observe]
    popover_open: bool,
    #[observe]
    tree_count: u32,
    #[observe]
    tree_rev: u32,
    #[observe]
    service_sort_rev: u32,
    #[observe]
    block_cursor: bool,
    #[observe]
    tab_insert: bool,
    #[observe]
    theme_idx: u8,
    #[observe]
    live_stream: bool,
    #[observe]
    show_grid: bool,
    #[observe]
    show_net: bool,
    #[observe]
    sample_freq: Fixed,
    #[observe]
    alert_threshold: Fixed,
    #[observe]
    cpu_pct: u8,
    #[observe]
    mem_pct: u8,
    #[observe]
    net_pct: u8,
    #[observe]
    temp_c: u8,
    #[observe]
    core_loads: [u8; 4],
    #[observe]
    cpu_min: u8,
    #[observe]
    cpu_avg: u8,
    #[observe]
    cpu_peak: u8,
    #[observe]
    alert_active: bool,
    #[observe]
    fps_display: u16,
    #[observe]
    status: String,
    #[observe]
    last_log: String,
    sim_time_sec: f64,
    wall_time_sec: f64,
    cpu_smooth: f32,
    mem_smooth: f32,
    latency_bins_f: [f32; HISTOGRAM_BINS],
    core_loads_f: [f32; 4],
    core_override_bias: [f32; 4],
    spikes: [SpikePulse; MAX_SPIKES],
    next_spike_slot: usize,
    fps_window_ms: u32,
    fps_window_frames: u32,
    chart_rev: u64,
    next_log_seq: u32,
    tree_expanded: [bool; 7],
    tree_proj: TreeProjection,
    service_order: [usize; 6],
    tasks: model!(owned ModelList<TaskItem>),
    logs: model!(owned ModelList<LogEntry>),
}

impl WorkbenchState {
    fn new(initial_tab: u8, target_fps: u32) -> Self {
        let mut tasks = ModelList::bounded(MAX_TASKS);
        let seeds = [
            ("Wire Canvas::view_box 1:1 charts", true),
            ("Verify HalfBlock & Braille layering", true),
            ("Audit CJK + Emoji width (你好 👍🏽)", true),
            ("Inspect Slider & ProgressBar telemetry", false),
            ("Test Scroll event log & modal focus trap", false),
            ("Verify crossterm TUI backend & Kitty/Sixel image", false),
        ];
        for (title, done) in seeds {
            let _ = tasks.try_push(TaskItem {
                title: String::from(title),
                done,
            });
        }

        let mut logs = ModelList::bounded(MAX_LOGS);
        let boot_logs = [
            ("BOOT", "CrosstermSurface opened (TIOCGWINSZ aspect probed)"),
            ("UI", "3-tab Workbench ready: Telemetry / Code / Tasks"),
            ("TIP", "Drag sliders or click cores; press 1-3, P, T, S, R"),
        ];
        for (idx, (tag, msg)) in boot_logs.iter().enumerate() {
            let _ = logs.try_push(LogEntry {
                seq: (idx + 1) as u32,
                tag: String::from(*tag),
                message: String::from(*msg),
            });
        }

        let mut tree_expanded = [false; 7];
        tree_expanded[0] = true;
        tree_expanded[1] = true;
        let mut tree_proj = TreeProjection::with_capacity(8);
        tree_proj.rebuild(&ShowcaseTree {
            expanded: tree_expanded,
        });
        let tree_count = tree_proj.len() as u32;

        let mut state = Self {
            active_tab: initial_tab.min(2),
            modal_open: false,
            popover_open: false,
            tree_count,
            tree_rev: 1,
            service_sort_rev: 1,
            block_cursor: false,
            tab_insert: false,
            theme_idx: 0,
            live_stream: true,
            show_grid: true,
            show_net: true,
            sample_freq: Fixed::from_int(4),
            alert_threshold: Fixed::from_int(75),
            cpu_pct: 52,
            mem_pct: 46,
            net_pct: 34,
            temp_c: 54,
            core_loads: [58, 44, 62, 41],
            cpu_min: 30,
            cpu_avg: 52,
            cpu_peak: 72,
            alert_active: false,
            fps_display: target_fps.min(999) as u16,
            status: String::from("LIVE"),
            last_log: String::from("1-3:Tabs | R:Pause | S:Spike | P:Palette | T:Theme"),
            sim_time_sec: 4.5,
            wall_time_sec: 0.0,
            cpu_smooth: 52.0,
            mem_smooth: 46.0,
            latency_bins_f: [18.0, 34.0, 62.0, 85.0, 58.0, 40.0, 24.0, 14.0],
            core_loads_f: [58.0, 44.0, 62.0, 41.0],
            core_override_bias: [0.0; 4],
            spikes: [SpikePulse::default(); MAX_SPIKES],
            next_spike_slot: 0,
            fps_window_ms: 0,
            fps_window_frames: 0,
            chart_rev: 1,
            next_log_seq: boot_logs.len() as u32 + 1,
            tree_expanded,
            tree_proj,
            service_order: [0, 1, 2, 3, 4, 5],
            tasks: tasks.into(),
            logs: logs.into(),
        };
        // Seed smooth continuous state so frame 0 looks immediately alive and consistent.
        state.sync_continuous_metrics(0.0, true);
        state
    }

    fn eval_signals(&self, t: f64) -> (f32, f32, f32) {
        let tf = t as f32;
        let mut spike = 0.0f32;
        for pulse in self.spikes {
            if pulse.amplitude > 0.1 {
                let dt = (t - pulse.time_sec) as f32;
                if dt.abs() < 2.2 {
                    spike += pulse.amplitude * (-dt * dt * 3.8).exp();
                }
            }
        }
        let cpu = (48.0
            + 20.0 * (tf * 1.15).sin()
            + 11.0 * (tf * 2.6 + 0.7).cos()
            + 5.0 * (tf * 4.3).sin()
            + spike)
            .clamp(6.0, 98.0);
        let net = (32.0 + 18.0 * (tf * 0.85 + 1.4).sin() + 10.0 * (tf * 2.1).cos() + spike * 0.42)
            .clamp(4.0, 95.0);
        let mem = (44.0 + 12.0 * (tf * 0.35 + 0.4).sin() + spike * 0.25).clamp(12.0, 96.0);
        (cpu, net, mem)
    }

    fn push_log_inner(&mut self, tag: &str, message: String) {
        self.last_log = message.clone();
        if self.logs.len() >= MAX_LOGS {
            let oldest = self.logs.entries().next().map(|(id, _)| id);
            if let Some(id) = oldest {
                let _ = self.logs.remove(id);
            }
        }
        let seq = self.next_log_seq;
        self.next_log_seq = self.next_log_seq.saturating_add(1);
        let _ = self.logs.try_push(LogEntry {
            seq,
            tag: String::from(tag),
            message,
        });
    }

    fn sync_continuous_metrics(&mut self, dt_sec: f32, snap: bool) {
        let (cpu_f, net_f, mem_f) = self.eval_signals(self.sim_time_sec);
        let ease = if snap {
            1.0
        } else {
            1.0 - (-dt_sec * 14.0).exp()
        };
        let bias_decay = if snap { 1.0 } else { (-dt_sec * 0.45).exp() };

        self.cpu_smooth += (cpu_f - self.cpu_smooth) * ease;
        self.mem_smooth += (mem_f - self.mem_smooth) * ease;

        let tf = self.sim_time_sec as f32;
        let mut next_cores = self.core_loads;
        for (i, load_f) in self.core_loads_f.iter_mut().enumerate() {
            let offset = (i as f32) * 1.35;
            self.core_override_bias[i] *= bias_decay;
            if self.core_override_bias[i].abs() < 0.2 {
                self.core_override_bias[i] = 0.0;
            }
            let target = (cpu_f + 14.0 * (tf * 1.4 + offset).sin() + self.core_override_bias[i])
                .clamp(4.0, 99.0);
            *load_f += (target - *load_f) * ease;
            next_cores[i] = load_f.round() as u8;
        }
        if self.core_loads != next_cores {
            self.core_loads = next_cores;
        }

        // Smooth 8-bin latency distribution tracking live CPU load at 60 Hz.
        let center = 1.6 + (self.cpu_smooth / 100.0) * 4.2;
        for (i, bin_f) in self.latency_bins_f.iter_mut().enumerate() {
            let d = (i as f32) - center;
            let bell = (-0.55 * d * d).exp();
            let wobble = 0.85 + 0.15 * (tf * 1.7 + i as f32 * 0.9).sin();
            let target = ((bell * 92.0 * wobble) + 6.0).clamp(6.0, 98.0);
            *bin_f += (target - *bin_f) * ease;
        }

        // Compute rolling window stats across the visible curve.
        let mut min_v = 100.0f32;
        let mut max_v = 0.0f32;
        let mut sum_v = 0.0f32;
        for i in 0..WAVE_SAMPLES {
            let frac = i as f64 / (WAVE_SAMPLES - 1) as f64;
            let sample_t = self.sim_time_sec - (1.0 - frac) * WAVE_WINDOW_SEC;
            let (c, _, _) = self.eval_signals(sample_t);
            min_v = min_v.min(c);
            max_v = max_v.max(c);
            sum_v += c;
        }

        // Only mutate `#[observe]` integer fields when rounded values actually change so
        // 60 Hz canvas animations don't trigger redundant text layout passes every frame.
        let cpu = self.cpu_smooth.round() as u8;
        let mem = self.mem_smooth.round() as u8;
        let net = net_f.round() as u8;
        let temp = (41.0 + self.cpu_smooth * 0.34).clamp(38.0, 89.0).round() as u8;
        let min_u = min_v.round() as u8;
        let max_u = max_v.round() as u8;
        let avg_u = (sum_v / WAVE_SAMPLES as f32).round() as u8;

        if self.cpu_pct != cpu {
            self.cpu_pct = cpu;
        }
        if self.mem_pct != mem {
            self.mem_pct = mem;
        }
        if self.net_pct != net {
            self.net_pct = net;
        }
        if self.temp_c != temp {
            self.temp_c = temp;
        }
        if self.cpu_min != min_u {
            self.cpu_min = min_u;
        }
        if self.cpu_peak != max_u {
            self.cpu_peak = max_u;
        }
        if self.cpu_avg != avg_u {
            self.cpu_avg = avg_u;
        }

        let thresh = self.alert_threshold.to_int().clamp(10, 95) as u8;
        let now_alert = cpu >= thresh;
        if self.alert_active != now_alert {
            self.alert_active = now_alert;
            if now_alert {
                self.push_log_inner("WARN", format!("CPU {cpu}% exceeded threshold {thresh}%"));
            }
        }
        self.chart_rev = self.chart_rev.wrapping_add(1);
    }
}

#[model]
impl WorkbenchState {
    #[observe]
    fn tasks_done(&self) -> usize {
        self.tasks.iter().filter(|t| t.done()).count()
    }

    #[observe]
    fn tasks_total(&self) -> usize {
        self.tasks.len()
    }

    fn select_tab(&mut self, tab: u8) {
        let clamped = tab.min(2);
        if self.active_tab != clamped {
            self.active_tab = clamped;
            self.popover_open = false;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            let name = match clamped {
                0 => "Telemetry & Charts",
                1 => "Code & LSP",
                _ => "Tasks & Logs",
            };
            self.push_log_inner("TAB", format!("Switched to [{}: {name}]", clamped + 1));
        }
    }

    fn open_modal(&mut self) {
        self.modal_open = true;
        self.push_log_inner("MODAL", String::from("Opened Command Palette"));
    }

    fn close_modal(&mut self) {
        if self.modal_open {
            self.modal_open = false;
            self.push_log_inner("MODAL", String::from("Closed Command Palette"));
        }
    }

    fn toggle_modal(&mut self) {
        if self.modal_open {
            self.close_modal();
        } else {
            self.open_modal();
        }
    }

    fn toggle_popover(&mut self) {
        self.popover_open = !self.popover_open;
        self.push_log_inner(
            "POP",
            String::from(if self.popover_open {
                "Opened LSP Popover"
            } else {
                "Closed LSP Popover"
            }),
        );
    }

    fn close_popover(&mut self) {
        self.popover_open = false;
    }

    fn expand_tree_row(&mut self, idx: u32) {
        let Some(&row) = self.tree_proj.rows().get(idx as usize) else {
            return;
        };
        if !row.has_children {
            return;
        }
        let id = row.id.0 as usize;
        if !self.tree_expanded[id] {
            self.tree_expanded[id] = true;
            self.tree_proj.rebuild(&ShowcaseTree {
                expanded: self.tree_expanded,
            });
            self.tree_count = self.tree_proj.len() as u32;
            self.tree_rev = self.tree_rev.wrapping_add(1);
            self.push_log_inner("TREE", format!("Expanded {}", DEMO_TREE_NAMES[id]));
        }
    }

    fn collapse_tree_row(&mut self, idx: u32) {
        if let Some(&row) = self.tree_proj.rows().get(idx as usize) {
            let id = row.id.0 as usize;
            if row.has_children && self.tree_expanded[id] {
                self.tree_expanded[id] = false;
                self.tree_proj.rebuild(&ShowcaseTree {
                    expanded: self.tree_expanded,
                });
                self.tree_count = self.tree_proj.len() as u32;
                self.tree_rev = self.tree_rev.wrapping_add(1);
                self.push_log_inner("TREE", format!("Collapsed {}", DEMO_TREE_NAMES[id]));
            }
        }
    }

    fn tree_row_info(&self, idx: u32) -> (TreeRow, Cow<'static, str>) {
        let row = self
            .tree_proj
            .rows()
            .get(idx as usize)
            .copied()
            .unwrap_or(TreeRow {
                id: TreeNodeId(0),
                depth: 0,
                has_children: false,
                expanded: false,
                is_last: true,
                guides_mask: 0,
                parent: None,
            });
        let name = DEMO_TREE_NAMES
            .get(row.id.0 as usize)
            .copied()
            .unwrap_or("file");
        (row, Cow::Borrowed(name))
    }

    fn sort_services(&mut self, col: usize, desc: bool) {
        self.service_order.sort_by(|&a, &b| {
            let ord = match col {
                1 => DEMO_SERVICES[a].1.cmp(DEMO_SERVICES[b].1),
                2 => DEMO_SERVICES[a].2.cmp(&DEMO_SERVICES[b].2),
                _ => DEMO_SERVICES[a].0.cmp(DEMO_SERVICES[b].0),
            };
            if desc { ord.reverse() } else { ord }
        });
        self.service_sort_rev = self.service_sort_rev.wrapping_add(1);
        self.push_log_inner(
            "TABLE",
            format!("Sorted col {col} ({})", if desc { "desc" } else { "asc" }),
        );
    }

    fn service_row_info(&self, visible_idx: u32) -> (Cow<'static, str>, Cow<'static, str>, u8) {
        let (name, st, cpu) = self
            .service_order
            .get(visible_idx as usize)
            .and_then(|&idx| DEMO_SERVICES.get(idx))
            .copied()
            .unwrap_or(("", "", 0));
        (Cow::Borrowed(name), Cow::Borrowed(st), cpu)
    }

    fn select_service(&mut self, idx: Option<u32>) {
        if let Some(i) = idx {
            let (name, st, cpu) = self.service_row_info(i);
            if !name.is_empty() {
                self.push_log_inner("SVC", format!("Selected {name} [{st}] {cpu}%"));
            }
        }
    }

    fn toggle_live_stream(&mut self) {
        self.set_live_stream(!self.live_stream);
    }

    fn set_live_stream(&mut self, live: bool) {
        if self.live_stream != live {
            self.live_stream = live;
            self.status = if live {
                String::from("LIVE")
            } else {
                String::from("PAUSED")
            };
            self.push_log_inner(
                "STREAM",
                if live {
                    String::from("Telemetry stream resumed")
                } else {
                    String::from("Telemetry stream paused")
                },
            );
        }
    }

    fn set_show_grid(&mut self, show: bool) {
        if self.show_grid != show {
            self.show_grid = show;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            self.push_log_inner(
                "CHART",
                format!("Gridlines -> {}", if show { "ON" } else { "OFF" }),
            );
        }
    }

    fn set_show_net(&mut self, show: bool) {
        if self.show_net != show {
            self.show_net = show;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            self.push_log_inner(
                "CHART",
                format!("Net series -> {}", if show { "ON" } else { "OFF" }),
            );
        }
    }

    fn set_sample_freq(&mut self, val: Fixed) {
        let clamped = val.clamp(Fixed::ONE, Fixed::from_int(10));
        if self.sample_freq != clamped {
            self.sample_freq = clamped;
            self.push_log_inner(
                "FREQ",
                format!("Sample rate -> {}x", clamped.round().to_int()),
            );
        }
    }

    fn set_alert_threshold(&mut self, val: Fixed) {
        let clamped = val.clamp(Fixed::from_int(15), Fixed::from_int(95));
        if self.alert_threshold != clamped {
            self.alert_threshold = clamped;
            let t = clamped.round().to_int() as u8;
            self.alert_active = self.cpu_pct >= t;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            self.push_log_inner("ALERT", format!("CPU threshold -> {t}%"));
        }
    }

    fn set_core_load(&mut self, idx: usize, ratio: Fixed) {
        if idx < self.core_loads.len() {
            let pct_f = (ratio.clamp(Fixed::ZERO, Fixed::ONE).to_f32() * 100.0).clamp(0.0, 100.0);
            let pct = pct_f.round() as u8;
            let tf = self.sim_time_sec as f32;
            let (cpu_f, _, _) = self.eval_signals(self.sim_time_sec);
            let natural = (cpu_f + 14.0 * (tf * 1.4 + (idx as f32) * 1.35).sin()).clamp(4.0, 99.0);
            self.core_override_bias[idx] = pct_f - natural;
            self.core_loads_f[idx] = pct_f;
            if self.core_loads[idx] != pct {
                self.core_loads[idx] = pct;
                self.push_log_inner("CORE", format!("Core C{idx} override -> {pct}%"));
            }
        }
    }

    fn inject_spike(&mut self) {
        let slot = self.next_spike_slot % MAX_SPIKES;
        self.next_spike_slot = slot + 1;
        self.spikes[slot] = SpikePulse {
            time_sec: self.sim_time_sec,
            amplitude: 44.0,
        };
        self.sync_continuous_metrics(0.0, true);
        self.push_log_inner(
            "SPIKE",
            format!("Injected load burst -> CPU {}%", self.cpu_pct),
        );
    }

    fn advance_telemetry(&mut self, dt_ms: u16) {
        let dt_clamped = if dt_ms == 0 { 16 } else { dt_ms.min(50) };
        if !self.live_stream {
            return;
        }
        self.fps_window_ms = self.fps_window_ms.saturating_add(u32::from(dt_clamped));
        self.fps_window_frames = self.fps_window_frames.saturating_add(1);
        if self.fps_window_ms >= 400 {
            let measured = ((self.fps_window_frames * 1000 + self.fps_window_ms / 2)
                / self.fps_window_ms)
                .clamp(1, 999) as u16;
            if self.fps_display != measured {
                self.fps_display = measured;
            }
            self.fps_window_ms = 0;
            self.fps_window_frames = 0;
        }

        let dt_sec = f64::from(dt_clamped) * 0.001;
        let freq = f64::from(self.sample_freq.to_f32().clamp(1.0, 10.0));
        // Continuous velocity integration so changing `Freq` smoothly speeds/slows without jumps.
        let speed = 0.28 + freq * 0.22;
        self.sim_time_sec += dt_sec * speed;
        self.wall_time_sec += dt_sec;
        self.sync_continuous_metrics(dt_sec as f32, false);
    }

    fn toggle_cursor_shape(&mut self) {
        self.block_cursor = !self.block_cursor;
        let mode = if self.block_cursor {
            "Normal (Block)"
        } else {
            "Insert (Bar)"
        };
        self.push_log_inner("CARET", format!("Caret shape -> {mode}"));
    }

    fn set_tab_insert(&mut self, insert: bool) {
        if self.tab_insert != insert {
            self.tab_insert = insert;
            let mode = if insert { "Insert (\\t)" } else { "Focus" };
            self.push_log_inner("EDITOR", format!("TextInput TabKey -> {mode}"));
        }
    }

    fn next_theme(&mut self) {
        self.theme_idx = (self.theme_idx + 1) % 3;
        let name = self.theme_label();
        self.push_log_inner("THEME", format!("Theme -> {name}"));
    }

    #[observe]
    fn theme_label(&self) -> String {
        String::from(match self.theme_idx {
            0 => "Dark (TrueColor)",
            1 => "ANSI 16",
            _ => "Monochrome",
        })
    }

    fn active_theme(&self) -> Theme {
        match self.theme_idx {
            0 => Theme::dark(),
            1 => Theme::ansi16(),
            _ => Theme::monochrome(),
        }
    }

    fn add_task_text(&mut self, title: String) {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.tasks.len() >= MAX_TASKS {
            let oldest = self.tasks.entries().next().map(|(id, _)| id);
            if let Some(id) = oldest {
                let _ = self.tasks.remove(id);
            }
        }
        let label = String::from(trimmed);
        let _ = self.tasks.try_push(TaskItem {
            title: label.clone(),
            done: false,
        });
        self.push_log_inner("TASK", format!("Added \"{label}\""));
    }

    fn clear_done_tasks(&mut self) {
        let before = self.tasks.len();
        self.tasks.retain(|t| !t.done());
        let removed = before.saturating_sub(self.tasks.len());
        self.push_log_inner("TASK", format!("Cleared {removed} completed task(s)"));
    }

    fn clear_logs(&mut self) {
        self.logs.clear();
        self.push_log_inner("LOG", String::from("Log buffer cleared"));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChartKind {
    Waveform,
    Donuts,
    Histogram,
    Emblem,
}

#[component]
#[derive(Clone, Copy)]
struct ChartStage {
    kind: ChartKind,
    painted_rev: u64,
}

impl ChartStage {
    const fn new(kind: ChartKind) -> Self {
        Self {
            kind,
            painted_rev: 0,
        }
    }
}

#[component]
struct CodeInput;

#[component]
struct TaskInput;

#[system(order = Animation)]
fn tick_telemetry(dt: res!(DeltaTimeMs), state: model!(WorkbenchState)) {
    state.advance_telemetry(dt.0);
}

#[system(order = Animation)]
fn paint_charts(state: model!(WorkbenchState), stages: query!(mut Canvas, mut ChartStage)) {
    // Snapshot smooth telemetry once per frame (0 heap allocations).
    let (
        active_tab,
        chart_rev,
        sim_t,
        wall_t,
        spikes,
        bins,
        cpu_smooth,
        mem_smooth,
        thresh,
        show_grid,
        show_net,
        alert,
    ) = state.read(|s| {
        (
            s.active_tab,
            s.chart_rev,
            s.sim_time_sec,
            s.wall_time_sec,
            s.spikes,
            s.latency_bins_f,
            s.cpu_smooth,
            s.mem_smooth,
            s.alert_threshold.to_f32().clamp(10.0, 95.0),
            s.show_grid,
            s.show_net,
            s.alert_active,
        )
    });

    let eval_at = |t: f64| -> (f32, f32) {
        let tf = t as f32;
        let mut spike = 0.0f32;
        for pulse in spikes {
            if pulse.amplitude > 0.1 {
                let dt = (t - pulse.time_sec) as f32;
                if dt.abs() < 2.2 {
                    spike += pulse.amplitude * (-dt * dt * 3.8).exp();
                }
            }
        }
        let cpu = (48.0
            + 20.0 * (tf * 1.15).sin()
            + 11.0 * (tf * 2.6 + 0.7).cos()
            + 5.0 * (tf * 4.3).sin()
            + spike)
            .clamp(6.0, 98.0);
        let net = (32.0 + 18.0 * (tf * 0.85 + 1.4).sin() + 10.0 * (tf * 2.1).cos() + spike * 0.42)
            .clamp(4.0, 95.0);
        (cpu, net)
    };

    for (mut canvas, mut stage) in stages {
        let visible_tab = match stage.kind {
            ChartKind::Waveform | ChartKind::Donuts | ChartKind::Histogram => 0,
            ChartKind::Emblem => 1,
        };
        if active_tab != visible_tab || stage.painted_rev == chart_rev {
            continue;
        }
        stage.painted_rev = chart_rev;
        canvas.clear();
        match stage.kind {
            ChartKind::Waveform => {
                if show_grid {
                    // Clean dotted tick grid (15 light lines for fast 60 FPS even in debug builds).
                    let grid_col = Color::rgba(96, 104, 132, 130);
                    for y in [28, 52, 76] {
                        for col in 0..5 {
                            let x = 14 + col * 62;
                            canvas.line(x, y, x + 16, y, 1, grid_col);
                        }
                    }
                }
                // Interactive Alert Threshold horizontal marker (10 crisp red dashes).
                let ty = (92.0 - thresh * 0.84).clamp(8.0, 92.0);
                for seg in 0..10 {
                    let tx = 8 + seg * 31;
                    canvas.line(
                        tx,
                        Fixed::from_f32(ty),
                        (tx + 15).min(314),
                        Fixed::from_f32(ty),
                        Fixed::from_f32(1.5),
                        ColorToken::Error,
                    );
                }

                let mut cpu_pts = [0.0f32; WAVE_SAMPLES];
                let mut net_pts = [0.0f32; WAVE_SAMPLES];
                for i in 0..WAVE_SAMPLES {
                    let frac = i as f64 / (WAVE_SAMPLES - 1) as f64;
                    let sample_t = sim_t - (1.0 - frac) * WAVE_WINDOW_SEC;
                    let (c, n) = eval_at(sample_t);
                    cpu_pts[i] = c;
                    net_pts[i] = n;
                }

                let step_x = 308.0 / (WAVE_SAMPLES - 1) as f32;
                if show_net {
                    for i in 0..(WAVE_SAMPLES - 1) {
                        let x1 = 6.0 + i as f32 * step_x;
                        let y1 = 92.0 - net_pts[i] * 0.84;
                        let x2 = 6.0 + (i + 1) as f32 * step_x;
                        let y2 = 92.0 - net_pts[i + 1] * 0.84;
                        canvas.line(
                            Fixed::from_f32(x1),
                            Fixed::from_f32(y1),
                            Fixed::from_f32(x2),
                            Fixed::from_f32(y2),
                            Fixed::from_f32(2.0),
                            ColorToken::Secondary,
                        );
                    }
                }

                let cpu_color = if alert {
                    ColorToken::Error
                } else {
                    ColorToken::Primary
                };
                for i in 0..(WAVE_SAMPLES - 1) {
                    let x1 = 6.0 + i as f32 * step_x;
                    let y1 = 92.0 - cpu_pts[i] * 0.84;
                    let x2 = 6.0 + (i + 1) as f32 * step_x;
                    let y2 = 92.0 - cpu_pts[i + 1] * 0.84;
                    canvas.line(
                        Fixed::from_f32(x1),
                        Fixed::from_f32(y1),
                        Fixed::from_f32(x2),
                        Fixed::from_f32(y2),
                        Fixed::from_f32(2.8),
                        cpu_color,
                    );
                }
            }
            ChartKind::Donuts => {
                let cpu_sweep = (cpu_smooth * 3.6).clamp(8.0, 359.0);
                let mem_sweep = (mem_smooth * 3.6).clamp(8.0, 359.0);
                let pulse_r = 9.5 + 2.2 * (wall_t as f32 * 4.2).sin();
                let cpu_color = if alert {
                    ColorToken::Error
                } else {
                    ColorToken::Primary
                };
                // Left donut: CPU %
                canvas.arc(62, 50, 35, 0, 360, 11, ColorToken::Outline);
                canvas.arc(
                    62,
                    50,
                    35,
                    -90,
                    Fixed::from_f32(-90.0 + cpu_sweep),
                    11,
                    cpu_color,
                );
                canvas.fill_circle(62, 50, Fixed::from_f32(pulse_r), ColorToken::Focus);
                // Right donut: MEM %
                canvas.arc(178, 50, 35, 0, 360, 11, ColorToken::Outline);
                canvas.arc(
                    178,
                    50,
                    35,
                    -90,
                    Fixed::from_f32(-90.0 + mem_sweep),
                    11,
                    ColorToken::Secondary,
                );
                canvas.fill_circle(178, 50, 10, ColorToken::Success);
            }
            ChartKind::Histogram => {
                let slot_w = 240.0 / HISTOGRAM_BINS as f32;
                let bar_w = slot_w * 0.68;
                let pad = (slot_w - bar_w) * 0.5;
                for (i, &val) in bins.iter().enumerate() {
                    let h = (val * 0.44).clamp(4.0, 44.0);
                    let x = i as f32 * slot_w + pad;
                    let y = 46.0 - h;
                    let color = if i >= 6 {
                        ColorToken::Error
                    } else if i >= 4 {
                        ColorToken::Secondary
                    } else {
                        ColorToken::Primary
                    };
                    canvas.fill_rect(
                        Fixed::from_f32(x),
                        Fixed::from_f32(y),
                        Fixed::from_f32(bar_w),
                        Fixed::from_f32(h),
                        color,
                    );
                }
            }
            ChartKind::Emblem => {
                let theta = wall_t as f32 * 2.1;
                let tilt = 36.0 + 8.0 * (theta * 0.5).sin();
                canvas.line(
                    12,
                    Fixed::from_f32(50.0 + tilt),
                    228,
                    Fixed::from_f32(50.0 - tilt),
                    5,
                    ColorToken::Secondary,
                );
                canvas.fill_circle(120, 50, 36, ColorToken::Primary);
                canvas.stroke_circle(120, 50, 36, 5, ColorToken::Focus);
                // Orbiting moon gliding smoothly along the tilted ring at 60 FPS.
                let phase = theta.cos();
                let mx = 120.0 + phase * 96.0;
                let my = 50.0 - phase * tilt;
                canvas.fill_circle(
                    Fixed::from_f32(mx),
                    Fixed::from_f32(my),
                    9,
                    ColorToken::Success,
                );
            }
        }
    }
}

#[event]
fn toggle_caret(state: model!(WorkbenchState), rows: query!(mut TextInputCaret; with CodeInput;)) {
    state.toggle_cursor_shape();
    let block = state.block_cursor();
    for mut caret in rows {
        caret.shape = if block {
            CursorShape::Block
        } else {
            CursorShape::Bar
        };
        caret.ime_enabled = !block;
    }
}

#[event]
fn modal_toggle_caret(
    state: model!(WorkbenchState),
    rows: query!(mut TextInputCaret; with CodeInput;),
) {
    state.toggle_cursor_shape();
    let block = state.block_cursor();
    for mut caret in rows {
        caret.shape = if block {
            CursorShape::Block
        } else {
            CursorShape::Bar
        };
        caret.ime_enabled = !block;
    }
    state.close_modal();
}

#[event]
fn toggle_tab_key(
    toggled: event!(SwitchToggled),
    state: model!(WorkbenchState),
    rows: query!(mut TextEditing; with CodeInput;),
) {
    state.set_tab_insert(toggled.now);
    let mode = if toggled.now {
        TabKey::Insert
    } else {
        TabKey::Focus
    };
    for mut editing in rows {
        editing.set_tab_key(mode);
    }
}

#[event]
fn cycle_theme(state: model!(WorkbenchState), commands: commands!()) {
    state.next_theme();
    commands.set_theme(state.active_theme());
}

#[event]
fn modal_cycle_theme(state: model!(WorkbenchState), commands: commands!()) {
    state.next_theme();
    commands.set_theme(state.active_theme());
    state.close_modal();
}

#[event]
fn add_task_from_input(
    state: model!(WorkbenchState),
    task_doc: model!(TextDocument),
    rows: query!(mut TextEditing; with TaskInput;),
) {
    let text = task_doc.read(|slice| slice.chars().collect::<String>());
    if text.trim().is_empty() {
        return;
    }
    state.add_task_text(text);
    for mut editing in rows {
        let _ = editing.set_text("");
    }
}

#[event]
fn global_shortcuts(
    key: event!(Key),
    state: model!(WorkbenchState),
    editors: query!(TextEditing),
    commands: commands!(),
) -> bool {
    if !key.pressed {
        return false;
    }
    let mods = key.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }

    // Esc always closes an open modal first.
    if state.modal_open() && (key.code == KEY_ESCAPE || key.physical == Some(PhysicalKey::Escape)) {
        state.close_modal();
        return true;
    }

    // Do not hijack printable keys while typing in a focused TextInput or inside a modal.
    if state.modal_open() {
        return false;
    }
    for ed in editors {
        if ed.focused() {
            return false;
        }
    }

    match char::from_u32(key.code) {
        Some('1') => {
            state.select_tab(0);
            true
        }
        Some('2') => {
            state.select_tab(1);
            true
        }
        Some('3') => {
            state.select_tab(2);
            true
        }
        Some('p' | 'P') => {
            state.open_modal();
            true
        }
        Some('r' | 'R') => {
            state.toggle_live_stream();
            true
        }
        Some('s' | 'S') => {
            state.inject_spike();
            true
        }
        Some('t' | 'T') => {
            state.next_theme();
            commands.set_theme(state.active_theme());
            true
        }
        _ => false,
    }
}

#[event]
fn on_keymap_action(ev: event!(KeymapTriggered), state: model!(WorkbenchState)) {
    if state.modal_open() {
        return;
    }
    match ev.action {
        "tab.telemetry" => state.select_tab(0),
        "tab.code" => state.select_tab(1),
        "tab.tasks" => state.select_tab(2),
        "modal.palette" => state.open_modal(),
        _ => {}
    }
}

#[event]
fn quit_app(commands: commands!()) {
    commands.request_exit();
}

#[compose]
fn code_preview_lines() -> Entity {
    let line1 = "pub fn render(g: &mut Grid) { oops } // 中文 👍🏽";
    let spans1 = vec![
        TextSpan::new(0..6).color(ColorToken::Primary).bold(),
        TextSpan::new(7..13).color(ColorToken::Secondary),
        TextSpan::new(30..34).with_underline(TextUnderline {
            style: UnderlineStyle::Curly,
            color: Some(ColorToken::Error.into()),
        }),
        TextSpan::new(37..line1.len())
            .color(ColorToken::OnSurfaceVariant)
            .italic(),
    ];
    let line2 = "\tlet aspect = display.effective_pixel_aspect();";
    let spans2 = vec![
        TextSpan::new(1..4).color(ColorToken::Primary).bold(),
        TextSpan::new(22..44).color(ColorToken::Secondary),
    ];
    let line3 = "\tcanvas.arc(62, 50, 35, -90, sweep, 14, Primary);";
    let spans3 = vec![
        TextSpan::new(8..11).color(ColorToken::Secondary),
        TextSpan::new(40..47).color(ColorToken::Focus),
    ];
    let code_para = || ParagraphStyle::label_start().with_tab_size(TabSize::spaces(4));
    ui! {
        Column () {
            Text (line1, paragraph: code_para(), spans: spans1)
            Text (line2, paragraph: code_para(), spans: spans2)
            Text (line3, paragraph: code_para(), spans: spans3)
        }
    }
}

#[compose]
fn core_bar_row(state: model!(WorkbenchState), idx: usize, fill: ColorToken) -> Entity {
    ui! {
        Row (gap: 1, align: AlignItems::Center) {
            Text (format!("C{idx}"), width: 2, text_color: ColorToken::OnSurfaceVariant)
            ProgressBar (
                grow: Fixed::ONE,
                height: 1,
                value: ${ Fixed::from_ratio(i32::from(state.core_loads()[idx]), 100) },
                fill_color: fill,
                track_color: ColorToken::SurfaceVariant
            ) on ValueChanged { state.set_core_load(idx, event.new); }
            Text (
                ${ format!("{:>3}%", state.core_loads() [idx]) },
                width: 4,
                text_color: ColorToken::OnSurface
            )
        }
    }
}

#[compose]
fn telemetry_tab(state: model!(WorkbenchState)) -> Entity {
    ui! {
        Row (grow: Fixed::ONE, gap: 1) {
            // Left Column: Live Multi-Series Waveform + Per-Core Load + Latency Histogram.
            Column (grow: Fixed::ONE, gap: 1) {
                Column (
                    grow: Fixed::ONE,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Row (gap: 2) {
                        Text ("Telemetry Waveform (320x100)", text_color: ColorToken::Secondary)
                        Spacer ()
                        Text (
                            ${
                                if state.alert_active() {
                                    format!("! ALERT >{}%", state.alert_threshold().round().to_int())
                                } else {
                                    format!("CPU:{}% NET:{}%", state.cpu_pct(), state.net_pct())
                                }
                            },
                            text_color: ${ if state.alert_active() { ColorToken::Error } else { ColorToken::Primary } }
                        )
                    }
                    Canvas (
                        width: Dimension::FULL,
                        grow: Fixed::ONE,
                        min_height: 5,
                        bg_color: ColorToken::SurfaceVariant,
                        view_box: (320, 100),
                        fit: CanvasFit::Stretch
                    ) [
                        ChartStage::new(ChartKind::Waveform),
                    ]
                    Row (gap: 2) {
                        Text (
                            ${
                                format!(
                                    "min:{}% avg:{}% peak:{}% | warn:{}%", state.cpu_min(), state.cpu_avg(), state
                                    .cpu_peak(), state.alert_threshold().round().to_int()
                                )
                            },
                            text_color: ColorToken::OnSurfaceVariant
                        )
                    }
                }
                Column (
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Row (gap: 2) {
                        Text (
                            "Per-Core Load (click/drag) & Latency Histogram",
                            text_color: ColorToken::Secondary
                        )
                    }
                    Row (gap: 2) {
                        Column (grow: Fixed::ONE) {
                            core_bar_row (state.clone(), 0, ColorToken::Primary)
                            core_bar_row (state.clone(), 1, ColorToken::Secondary)
                            core_bar_row (state.clone(), 2, ColorToken::Success)
                            core_bar_row (state.clone(), 3, ColorToken::Focus)
                        }
                        Canvas (
                            frame: (22, 4),
                            bg_color: ColorToken::SurfaceVariant,
                            view_box: (240, 48),
                            fit: CanvasFit::Stretch
                        ) [
                            ChartStage::new(ChartKind::Histogram),
                        ]
                    }
                }
            }

            // Right Column: Dual Circular Donut Gauges + Live Signal Controls.
            Column (width: 36, gap: 1) {
                Column (
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline
                ) {
                    Text ("Donut Gauges (Canvas::arc 1:1)", text_color: ColorToken::Secondary)
                    Canvas (
                        frame: (32, 5),
                        bg_color: ColorToken::SurfaceVariant,
                        view_box: (240, 100)
                    ) [
                        ChartStage::new(ChartKind::Donuts),
                    ]
                    Text (
                        ${
                            format!(
                                "CPU {:>2}%   MEM {:>2}%   TMP {:>2}C", state.cpu_pct(), state.mem_pct(), state
                                .temp_c()
                            )
                        },
                        text_color: ColorToken::OnSurface
                    )
                }
                Column (
                    grow: Fixed::ONE,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Text ("Controls (Slider/Switch/Check)", text_color: ColorToken::Secondary)
                    Row (gap: 1, align: AlignItems::Center) {
                        Text ("Freq", width: 4, text_color: ColorToken::OnSurfaceVariant)
                        Slider (
                            frame: (18, 1),
                            min: Fixed::ONE,
                            max: Fixed::from_int(10),
                            value: ${ state.sample_freq() }
                        ) [
                            Focusable,
                        ] on ValueChanged { state.set_sample_freq(event.new); }
                        Text (
                            ${ format!("{:>2}x", state.sample_freq().round().to_int()) },
                            width: 3,
                            text_color: ColorToken::Primary
                        )
                    }
                    Row (gap: 1, align: AlignItems::Center) {
                        Text ("Warn", width: 4, text_color: ColorToken::OnSurfaceVariant)
                        Slider (
                            frame: (18, 1),
                            min: Fixed::from_int(15),
                            max: Fixed::from_int(95),
                            value: ${ state.alert_threshold() },
                            fill_color: ColorToken::Error
                        ) [
                            Focusable,
                        ] on ValueChanged { state.set_alert_threshold(event.new); }
                        Text (
                            ${ format!("{:>2}%", state.alert_threshold().round().to_int()) },
                            width: 3,
                            text_color: ColorToken::Error
                        )
                    }
                    Row (gap: 1, align: AlignItems::Center) {
                        Switch (
                            on: ${ state.live_stream() },
                            frame: (6, 1)
                        ) [
                            Focusable,
                        ] on Toggled { state.set_live_stream(event.now); }
                        Text ("Live", text_color: ColorToken::OnSurface)
                        Checkbox (
                            checked: ${ state.show_grid() },
                            frame: (3, 1),
                            justify: JustifyContent::Center
                        ) [
                            Focusable,
                        ] {
                            Text (
                                ${ if state.show_grid() { "✓" } else { " " } },
                                text_color: ColorToken::OnPrimary
                            )
                        } on Toggled { state.set_show_grid(event.now); }
                        Text ("Grid", text_color: ColorToken::OnSurface)
                        Checkbox (
                            checked: ${ state.show_net() },
                            frame: (3, 1),
                            justify: JustifyContent::Center
                        ) [
                            Focusable,
                        ] {
                            Text (
                                ${ if state.show_net() { "✓" } else { " " } },
                                text_color: ColorToken::OnPrimary
                            )
                        } on Toggled { state.set_show_net(event.now); }
                        Text ("Net", text_color: ColorToken::OnSurface)
                    }
                    Row (gap: 1) {
                        Button ("Palette") [
                            Focusable,
                        ] on Tap { state.toggle_modal(); }
                        Button ("Spike") [
                            Focusable,
                        ] on Tap { state.inject_spike(); }
                        Button ("Theme") [
                            Focusable,
                        ] on Tap(cycle_theme::callback(state.clone()))
                    }
                }
            }
        }
    }
}

#[compose]
fn tree_explorer_row(item: model!(ListItem), state: model!(WorkbenchState)) -> Entity {
    ui! {
        Row (
            height: 1,
            bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
        ) {
            TreeGuides (
                depth: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.depth
                    }
                },
                has_children: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.has_children
                    }
                },
                expanded: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.expanded
                    }
                },
                is_last: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.is_last
                    }
                },
                guides_mask: ${
                    {
                        let _ = state.tree_rev();
                        state.tree_row_info(item.index()).0.guides_mask
                    }
                }
            )
            Text (
                ${
                    let _ = state.tree_rev();
                    state.tree_row_info(item.index()).1
                },
                grow: Fixed::ONE,
                text_color: ${ if item.is_active() { ColorToken::Primary } else { ColorToken::OnSurface } }
            )
        }
    }
}

#[event]
fn make_tree_explorer_row(state: model!(WorkbenchState), event: event!(CreateCell)) -> Entity {
    ui! {
        tree_explorer_row (event.item.clone(), state.clone())
    }
}

#[compose]
fn service_grid_row(item: model!(ListItem), state: model!(WorkbenchState)) -> Entity {
    ui! {
        Row (
            height: 1,
            bg_color: ${ if item.is_active() { ColorToken::SurfaceVariant } else { ColorToken::Surface } }
        ) {
            Text (
                ${
                    {
                        let _ = state.service_sort_rev();
                        state.service_row_info(item.index()).0
                    }
                },
                text_color: ${ if item.is_active() { ColorToken::Primary } else { ColorToken::OnSurface } }
            )
            Text (
                ${
                    {
                        let _ = state.service_sort_rev();
                        state.service_row_info(item.index()).1
                    }
                },
                text_color: ${
                    let _ = state.service_sort_rev();
                    match state.service_row_info(item.index()).1.as_ref() {
                        "WARN" => ColorToken::Error,
                        "IDLE" => ColorToken::OnSurfaceVariant,
                        _ => ColorToken::Success,
                    }
                }
            )
            Text (
                ${
                    {
                        let _ = state.service_sort_rev();
                        format!("{}%", state.service_row_info(item.index()).2)
                    }
                },
                paragraph: ParagraphStyle::label().with_align(TextAlign::End),
                text_color: ColorToken::OnSurface
            )
        }
    }
}

#[event]
fn make_service_grid_row(state: model!(WorkbenchState), event: event!(CreateRow)) -> Entity {
    ui! {
        service_grid_row (event.item.clone(), state.clone())
    }
}

#[compose]
fn editor_tab(state: model!(WorkbenchState), code_doc: model!(TextDocument)) -> Entity {
    let editing = TextEditing::new(code_doc.clone())
        .with_capacity(256)
        .expect("editor capacity")
        .with_text("hello 你好 👍🏽")
        .expect("initial editor text")
        .with_tab_size(TabSize::spaces(4))
        .with_tab_key(TabKey::Focus);

    ui! {
        Row (grow: Fixed::ONE, gap: 1) {
            Column (
                grow: Fixed::ONE,
                padding: (1, 0),
                border_width: 1,
                border_color: ColorToken::Outline,
                gap: 1
            ) {
                Text (
                    "Rust Code View (Tab=4, Spans, LSP Curly Undercurl):",
                    text_color: ColorToken::Secondary
                )
                code_preview_lines ()
                Text (
                    ${
                        let rev = code_doc.revision();
                        let mode = if state.tab_insert() { "Insert" } else { "Focus" };
                        format!(
                            "Auto-Grow TextInput 1..=3 rows (rev={rev}, {}B, TabKey={mode}):", code_doc.len()
                        )
                    },
                    text_color: ColorToken::OnSurfaceVariant
                )
                TextInput (
                    lines: 1,
                    max_rows: 3,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border_width: 0
                ) [
                    CodeInput,
                    editing,
                    TextInputCaret::new(),
                ]
                Text ("Diagnostics:", text_color: ColorToken::Secondary)
                Text (
                    "  E0425 [L1:31] cannot find value `oops` in this scope",
                    text_color: ColorToken::Error
                )
                Row (gap: 1) {
                    Button (id: "lsp_inspect_btn", text: "LSP Popover") [
                        Focusable,
                    ] on Tap { state.toggle_popover(); }
                    Button ("Caret") [
                        Focusable,
                    ] on Tap(toggle_caret::callback(state.clone()))
                    Button ("Palette") [
                        Focusable,
                    ] on Tap { state.toggle_modal(); }
                }
            }
            Column (
                width: 30,
                padding: (1, 0),
                border_width: 1,
                border_color: ColorToken::Outline,
                gap: 1
            ) {
                Text ("Vector + RGBA Emblem:", text_color: ColorToken::Secondary)
                Row (gap: 1) {
                    Canvas (
                        frame: (17, 4),
                        bg_color: ColorToken::SurfaceVariant,
                        view_box: (240, 100)
                    ) [
                        ChartStage::new(ChartKind::Emblem),
                    ]
                    Image (
                        src: emblem_image_source(),
                        frame: (8, 4)
                    )
                }
                Divider (label: "TreeView")
                LazyList (
                    grow: Fixed::ONE,
                    items: ${ state.tree_count() },
                    item_extent: 1
                ) [
                    Focusable,
                    ListSelection::single().with_active(Some(ListKey::Index(0))),
                    TreeNavigation,
                    Scrollbar::vertical(),
                ]
                    on CreateCell(make_tree_explorer_row::callback(state.clone()))
                    on TreeExpandRequested { state.expand_tree_row(event.index); }
                    on TreeCollapseRequested { state.collapse_tree_row(event.index); }
                Row (gap: 1, align: AlignItems::Center) {
                    Switch (
                        on: ${ state.tab_insert() },
                        frame: (6, 1)
                    ) [
                        Focusable,
                    ] on Toggled(toggle_tab_key::callback(state.clone()))
                    Text (
                        ${ if state.tab_insert() { "TabKey: Insert" } else { "TabKey: Focus" } },
                        text_color: ColorToken::OnSurface
                    )
                }
            }
        }
    }
}

#[compose]
fn task_row(item: model!(TaskItem)) -> Entity {
    let title = item.read(|t| t.title.clone());
    ui! {
        Row (gap: 1, align: AlignItems::Center) {
            Checkbox (
                checked: ${ item.done() },
                frame: (3, 1),
                justify: JustifyContent::Center
            ) [
                Focusable,
            ] {
                Text (
                    ${ if item.done() { "✓" } else { " " } },
                    text_color: ColorToken::OnPrimary
                )
            } on Toggled { item.set_done(event.now); }
            Text (
                title,
                grow: Fixed::ONE,
                text_color: ${ if item.done() { ColorToken::OnSurfaceVariant } else { ColorToken::OnSurface } }
            )
        }
    }
}

#[compose]
fn log_row(entry: model!(LogEntry)) -> Entity {
    let (seq, tag, message) = entry.read(|e| (e.seq, e.tag.clone(), e.message.clone()));
    let tag_color = match tag.as_str() {
        "WARN" | "ALERT" => ColorToken::Error,
        "SPIKE" | "TAB" => ColorToken::Primary,
        "TASK" | "BOOT" => ColorToken::Success,
        _ => ColorToken::Secondary,
    };
    ui! {
        Row (gap: 1) {
            Text (format!("#{seq:02}"), width: 3, text_color: ColorToken::OnSurfaceVariant)
            Text (format!("{tag:<6}"), width: 6, text_color: tag_color)
            Text (message, grow: Fixed::ONE, text_color: ColorToken::OnSurface)
        }
    }
}

#[compose]
fn tasks_logs_tab(state: model!(WorkbenchState), task_doc: model!(TextDocument)) -> Entity {
    let task_editing = TextEditing::new(task_doc.clone())
        .with_text("Review TUI charts")
        .expect("initial task draft")
        .with_tab_key(TabKey::Focus);

    ui! {
        Column (grow: Fixed::ONE, gap: 1) {
            Row (padding: Padding::horizontal(1), gap: 1, align: AlignItems::Center) {
                Text ("New Task:", text_color: ColorToken::Secondary)
                TextInput (
                    grow: Fixed::ONE,
                    height: 1,
                    padding: Padding::horizontal(1),
                    bg_color: ColorToken::SurfaceVariant,
                    border_width: 0
                ) [
                    TaskInput,
                    task_editing,
                    TextInputCaret::new(),
                ]
                Button ("+ Add") [
                    Focusable,
                ] on Tap(add_task_from_input::callback(state.clone(), task_doc.clone()))
                Button ("Clear Done") [
                    Focusable,
                ] on Tap { state.clear_done_tasks(); }
                Button ("Clear Logs") [
                    Focusable,
                ] on Tap { state.clear_logs(); }
            }
            Divider (label: "SplitPane (drag handle or Left/Right when focused)")
            SplitPane (
                grow: Fixed::ONE,
                orientation: SplitDirection::Horizontal,
                ratio: Fixed::HALF,
                min_first: 24,
                min_second: 24
            ) [
                Focusable,
            ] {
                Column (
                    grow: Fixed::ONE,
                    min_width: 0,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Row (gap: 2) {
                        Text ("Services Table", text_color: ColorToken::Secondary)
                        Spacer ()
                        Text (
                            ${ format!("{}/{} done", state.tasks_done(), state.tasks_total()) },
                            text_color: ColorToken::Success
                        )
                    }
                    Table (
                        height: 6,
                        columns: Cow::Borrowed(SERVICE_COLUMNS),
                        items: DEMO_SERVICES.len() as u32,
                        row_height: 1,
                        header_height: 1
                    ) [
                        Focusable,
                        ListSelection::single().with_active(Some(ListKey::Index(0))),
                        Scrollbar::vertical(),
                    ]
                        on CreateRow(make_service_grid_row::callback(state.clone()))
                        on SortChanged { state.sort_services(event.column, event.descending); }
                        on ListActiveChanged { state.select_service(event.index); }
                    Divider (label: "Checklist")
                    Scroll (grow: Fixed::ONE, gap: 1) [
                        Scrollbar::vertical(),
                    ] {
                        walk ${ state.tasks().entries() } with row by row.0 {
                            task_row (row.1)
                        }
                    }
                }
                Column (
                    grow: Fixed::ONE,
                    min_width: 0,
                    padding: (1, 0),
                    border_width: 1,
                    border_color: ColorToken::Outline,
                    gap: 1
                ) {
                    Text (
                        "Live Event Log (Scroll + Mouse Wheel)",
                        text_color: ColorToken::Secondary
                    )
                    Scroll (grow: Fixed::ONE) [
                        Scrollbar::vertical(),
                    ] {
                        walk ${ state.logs().entries() } with row by row.0 {
                            log_row (row.1)
                        }
                    }
                }
            }
        }
    }
}

#[compose]
fn workbench_main(
    state: model!(WorkbenchState),
    code_doc: model!(TextDocument),
    task_doc: model!(TextDocument),
) {
    ui! {
        Column (grow: Fixed::ONE) {
            // Persistent Top Header Bar.
            Row (
                bg_color: ColorToken::SurfaceVariant,
                padding: Padding::horizontal(1),
                gap: 2,
                align: AlignItems::Center
            ) {
                Row (gap: 1, align: AlignItems::Center) {
                    Spinner (
                        active: ${ state.live_stream() },
                        color: ColorToken::Success
                    )
                    Text ("mirui TUI Workbench", text_color: ColorToken::Primary)
                }
                Text (
                    ${ format!("{:>2}Hz", state.fps_display()) },
                    text_color: ColorToken::Success
                )
                Text (
                    ${
                        format!(
                            "CPU:{:>2}% MEM:{:>2}% NET:{:>2}% | CJK:你好 | Emoji:👍🏽 🚀", state
                            .cpu_pct(), state.mem_pct(), state.net_pct(),
                        )
                    },
                    text_color: ColorToken::OnSurface
                )
                Spacer ()
                Text (
                    ${ state.theme_label() },
                    text_color: ColorToken::OnSurfaceVariant
                )
            }

            // Animated TabBar (`height: 2`: labels on row 0, sliding indicator on row 1).
            TabBar (
                id: "main_tabs",
                height: 2,
                count: 3,
                selected: ${ state.active_tab() },
                indicator_height: Fixed::ONE,
                indicator_color: ColorToken::Primary
            ) [
                Focusable,
            ] {
                Text (
                    "[1] Telemetry & Charts",
                    grow: Fixed::ONE,
                    height: 1,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        if state.active_tab() == 0 {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurfaceVariant
                        }
                    }
                )
                Text (
                    "[2] Code & LSP",
                    grow: Fixed::ONE,
                    height: 1,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        if state.active_tab() == 1 {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurfaceVariant
                        }
                    }
                )
                Text (
                    "[3] Tasks & Logs",
                    grow: Fixed::ONE,
                    height: 1,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        if state.active_tab() == 2 {
                            ColorToken::Primary
                        } else {
                            ColorToken::OnSurfaceVariant
                        }
                    }
                )
            } on SelectionChanged { state.select_tab(event.new); }

            // Tab Content Deck (all 3 tabs stay alive in memory; TabContent syncs `Hidden`).
            Stack (grow: Fixed::ONE, padding: Padding::vertical(1)) {
                Column (grow: Fixed::ONE) [
                    TabContent {
                        tab_bar: id("main_tabs"),
                        index: 0,
                    },
                ] {
                    telemetry_tab (state.clone())
                }
                Column (grow: Fixed::ONE) [
                    TabContent {
                        tab_bar: id("main_tabs"),
                        index: 1,
                    },
                ] {
                    editor_tab (state.clone(), code_doc)
                }
                Column (grow: Fixed::ONE) [
                    TabContent {
                        tab_bar: id("main_tabs"),
                        index: 2,
                    },
                ] {
                    tasks_logs_tab (state.clone(), task_doc)
                }
            }

            // Persistent Bottom Status Bar.
            Row (
                bg_color: ColorToken::SurfaceVariant,
                padding: Padding::horizontal(1),
                gap: 2
            ) {
                Text (
                    ${ state.status() },
                    text_color: ${ if state.live_stream() { ColorToken::Success } else { ColorToken::Error } }
                )
                Text (
                    ${ state.last_log() },
                    grow: Fixed::ONE,
                    text_color: ColorToken::OnSurfaceVariant
                )
                HelpBar (
                    width: 39,
                    max_items: 4
                )
            }
        }
    };
}

#[compose]
fn command_palette_overlay(state: model!(WorkbenchState)) {
    ui! {
        Stack (grow: Fixed::ONE) {
            if ${ state.popover_open() } {
                Column (
                    width: 34,
                    height: 5,
                    padding: (1, 0),
                    bg_color: ColorToken::Surface,
                    border: (ColorToken::Primary, 1)
                ) [
                    Popover::at_entity(id("lsp_inspect_btn"))
                        .with_placement(Placement::TopStart)
                        .with_offset(1),
                ] {
                    Text ("LSP Hover: fn render(&mut Grid)", text_color: ColorToken::Primary)
                    Text (
                        "Cross-layer Popover (Esc/click)",
                        text_color: ColorToken::OnSurfaceVariant
                    )
                } on PopoverDismissed { state.close_popover(); }
            }
            if ${ state.modal_open() } {
                Column (
                    grow: Fixed::ONE,
                    padding: 4,
                    bg_color: mirui::types::Color::rgba(0, 0, 0, 150),
                    justify: JustifyContent::Center,
                    align: AlignItems::Center
                ) {
                    Column (
                        frame: (56, 11),
                        padding: (2, 1),
                        bg_color: ColorToken::Surface,
                        border_width: 1,
                        border_color: ColorToken::Focus,
                        gap: 1
                    ) [
                        FocusScope::modal(),
                    ] {
                        Text (
                            "Command Palette (FocusScope::modal)",
                            text_color: ColorToken::Primary
                        )
                        Text (
                            "Tab traps inside modal | Esc or Close exits",
                            text_color: ColorToken::OnSurfaceVariant
                        )
                        Row (gap: 1) {
                            Button ("Telemetry") [
                                Focusable,
                                InitialFocus,
                            ] on Tap {
                                state.select_tab(0);
                                state.close_modal();
                            }
                            Button ("Code & LSP") [
                                Focusable,
                            ] on Tap {
                                state.select_tab(1);
                                state.close_modal();
                            }
                            Button ("Tasks & Logs") [
                                Focusable,
                            ] on Tap {
                                state.select_tab(2);
                                state.close_modal();
                            }
                        }
                        Row (gap: 1) {
                            Button ("Pause/Run") [
                                Focusable,
                            ] on Tap {
                                state.toggle_live_stream();
                                state.close_modal();
                            }
                            Button ("Spike") [
                                Focusable,
                            ] on Tap {
                                state.inject_spike();
                                state.close_modal();
                            }
                            Button ("Caret") [
                                Focusable,
                            ] on Tap(modal_toggle_caret::callback(state.clone()))
                            Button ("Theme") [
                                Focusable,
                            ] on Tap(modal_cycle_theme::callback(state.clone()))
                            Button ("Close") [
                                Focusable,
                            ] on Tap { state.close_modal(); }
                            Button ("Quit") [
                                Focusable,
                            ] on Tap(quit_app::callback())
                        }
                    }
                }
            }
        }
    };
}

fn wire_app<B: mirui::surface::Surface, F: mirui::render::factory::RendererFactory<B>>(
    app: &mut App<B, F>,
    initial_tab: u8,
    target_fps: u32,
) {
    let state = app
        .add_model(WorkbenchState::new(initial_tab, target_fps))
        .finish();
    let code_doc = app.add_model(TextDocument::new()).finish();
    let task_doc = app.add_model(TextDocument::new()).finish();

    app.add_system(tick_telemetry::system(state.clone()));
    app.add_system(paint_charts::system(state.clone()));

    // Register KeymapPlugin BEFORE single-key global_shortcuts so `g 1`/`g 2`/`g 3`/`g p`
    // chords complete instead of being hijacked by `1`/`2`/`3`/`p`, and both precede
    // KeyboardFocusPlugin.
    app.add_plugin(
        KeymapPlugin::new()
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit1),
                ),
                "tab.telemetry",
                "Tab1",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit2),
                ),
                "tab.code",
                "Tab2",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::Digit3),
                ),
                "tab.tasks",
                "Tab3",
            ))
            .bind(KeyBinding::global(
                KeyChord::pair(
                    KeyStroke::key(PhysicalKey::KeyG),
                    KeyStroke::key(PhysicalKey::KeyP),
                ),
                "modal.palette",
                "Cmd",
            )),
    );
    app.on_event(Key::EVENT, global_shortcuts::callback(state.clone()));
    app.on_event(
        KeymapTriggered::EVENT,
        on_keymap_action::callback(state.clone()),
    );
    app.add_plugin(
        KeyboardFocusPlugin::new()
            .with_arrows(ArrowFocus::Fallback)
            .with_escape_blur(true),
    );

    let main_root = app.spawn_root().direction(FlexDirection::Column).id();
    app.compose(main_root, workbench_main(state.clone(), code_doc, task_doc));

    let top_root = app.spawn_layer(AppLayer::Top).id();
    app.compose(top_root, command_palette_overlay(state));
}

fn parse_tab_arg(args: &[String]) -> u8 {
    args.windows(2)
        .find(|w| w[0] == "--tab")
        .and_then(|w| w[1].parse::<u8>().ok())
        .unwrap_or(0)
        .min(2)
}

fn parse_fps_arg(args: &[String]) -> u32 {
    args.windows(2)
        .find(|w| w[0] == "--fps")
        .and_then(|w| w[1].parse::<u32>().ok())
        .unwrap_or(60)
        .clamp(10, 240)
}

fn parse_inline_arg(args: &[String]) -> Option<u16> {
    args.windows(2)
        .find(|w| w[0] == "--inline")
        .and_then(|w| w[1].parse::<u16>().ok())
        .filter(|&rows| rows >= 12)
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let headless = args.iter().any(|arg| arg == "--headless");
    let initial_tab = parse_tab_arg(&args);
    let target_fps = parse_fps_arg(&args);
    let inline_rows = parse_inline_arg(&args);
    let graphics = if args.iter().any(|arg| arg == "--braille") {
        TuiGraphics::Braille
    } else if args.iter().any(|arg| arg == "--kitty") {
        TuiGraphics::Kitty
    } else if args.iter().any(|arg| arg == "--sixel") {
        TuiGraphics::Sixel
    } else {
        TuiGraphics::HalfBlock
    };

    if headless {
        let surface = MemoryTuiSurface::builder(100, inline_rows.unwrap_or(30))
            .color(TuiColor::TrueColor)
            .graphics(graphics)
            .build();
        let mut app = App::builder(surface).theme(Theme::dark()).build();
        wire_app(&mut app, initial_tab, target_fps);
        app.tick();
        app.render().expect("headless render");
        println!("{}", app.backend.to_plain_text());
        return Ok(());
    }

    let viewport = inline_rows
        .map(TuiViewport::inline)
        .unwrap_or(TuiViewport::Fullscreen);
    let surface = CrosstermSurface::builder()
        .viewport(viewport)
        .color(TuiColor::Auto)
        .graphics(graphics)
        .kitty_keyboard(true)
        .mouse(true)
        .ctrl_c_quits(true)
        .open()?;

    let mut app = App::builder(surface)
        .theme(Theme::dark())
        .max_fps(target_fps)
        .build();
    wire_app(&mut app, initial_tab, target_fps);
    // Prime reactive tab selection & initial chart canvas before the first live frame.
    app.tick();
    app.run();
    Ok(())
}
