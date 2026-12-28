//! Reactive `WorkbenchState`, `TaskItem`, `LogEntry`, and continuous telemetry simulation.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use alloc::borrow::Cow;

use crate::core::model::ModelList;
use crate::prelude::*;
use crate::ui::theme::Theme;

use super::analyzer::{CompletionCandidate, RustAnalysis, analyze_rust_source, byte_to_line_col};
use super::completion::{compute_completions, inspect_at_cursor};
use super::data::{
    DEMO_SERVICES, DEMO_TREE_NAMES, HISTOGRAM_BINS, MAX_LOGS, MAX_SPIKES, MAX_TASKS,
    SAMPLE_RUST_SOURCE, ShowcaseTree, WAVE_SAMPLES, WAVE_WINDOW_MS,
};

#[derive(Clone, Copy, Default)]
pub(crate) struct SpikePulse {
    pub(crate) time_ms: i64,
    pub(crate) amplitude: Fixed,
}

#[crate::model]
#[derive(Default)]
pub(crate) struct TaskItem {
    pub(crate) title: String,
    #[observe]
    pub(crate) done: bool,
}

#[crate::model]
impl TaskItem {
    pub(crate) fn set_done(&mut self, done: bool) {
        self.done = done;
    }
}

#[crate::model]
#[derive(Default)]
pub(crate) struct LogEntry {
    pub(crate) seq: u32,
    pub(crate) tag: String,
    pub(crate) message: String,
}

#[crate::model]
impl LogEntry {}

#[crate::model]
pub(crate) struct WorkbenchState {
    #[observe]
    pub(crate) active_tab: u8,
    #[observe]
    pub(crate) modal_open: bool,
    #[observe]
    pub(crate) popover_open: bool,
    #[observe]
    pub(crate) completion_open: bool,
    #[observe]
    pub(crate) completion_rev: u64,
    #[observe]
    pub(crate) completion_selected: usize,
    #[observe]
    pub(crate) completion_count: usize,
    #[observe]
    pub(crate) completion_trigger: String,
    #[observe]
    pub(crate) editor_line: u32,
    #[observe]
    pub(crate) editor_col: u32,
    #[observe]
    pub(crate) editor_errors: u16,
    #[observe]
    pub(crate) editor_warnings: u16,
    #[observe]
    pub(crate) editor_fn_count: u16,
    #[observe]
    pub(crate) editor_var_count: u16,
    #[observe]
    pub(crate) hover_line1: String,
    #[observe]
    pub(crate) hover_line2: String,
    #[observe]
    pub(crate) hover_line3: String,
    #[observe]
    pub(crate) hover_has_error: bool,
    #[observe]
    pub(crate) tree_count: u32,
    #[observe]
    pub(crate) tree_rev: u32,
    #[observe]
    pub(crate) service_sort_rev: u32,
    #[observe]
    pub(crate) block_cursor: bool,
    #[observe]
    pub(crate) tab_insert: bool,
    #[observe]
    pub(crate) theme_idx: u8,
    #[observe]
    pub(crate) live_stream: bool,
    #[observe]
    pub(crate) show_grid: bool,
    #[observe]
    pub(crate) show_net: bool,
    #[observe]
    pub(crate) sample_freq: Fixed,
    #[observe]
    pub(crate) alert_threshold: Fixed,
    #[observe]
    pub(crate) cpu_pct: u8,
    #[observe]
    pub(crate) mem_pct: u8,
    #[observe]
    pub(crate) net_pct: u8,
    #[observe]
    pub(crate) temp_c: u8,
    #[observe]
    pub(crate) core_loads: [u8; 4],
    #[observe]
    pub(crate) cpu_min: u8,
    #[observe]
    pub(crate) cpu_avg: u8,
    #[observe]
    pub(crate) cpu_peak: u8,
    #[observe]
    pub(crate) alert_active: bool,
    #[observe]
    pub(crate) fps_display: u16,
    #[observe]
    pub(crate) status: String,
    #[observe]
    pub(crate) last_log: String,
    pub(crate) sim_time_ms: i64,
    pub(crate) wall_time_ms: i64,
    pub(crate) cpu_smooth: Fixed,
    pub(crate) mem_smooth: Fixed,
    pub(crate) latency_bins: [Fixed; HISTOGRAM_BINS],
    core_loads_q: [Fixed; 4],
    core_override_bias: [Fixed; 4],
    pub(crate) spikes: [SpikePulse; MAX_SPIKES],
    next_spike_slot: usize,
    fps_window_ms: u32,
    fps_window_frames: u32,
    pub(crate) chart_rev: u64,
    next_log_seq: u32,
    tree_expanded: [bool; 7],
    tree_proj: TreeProjection,
    service_order: [usize; 6],
    completion_replace_start: usize,
    completion_replace_end: usize,
    completion_items: Vec<CompletionCandidate>,
    suppress_completion_rev: Option<u64>,
    last_analysis: RustAnalysis,
    pub(crate) tasks: model!(owned ModelList<TaskItem>),
    pub(crate) logs: model!(owned ModelList<LogEntry>),
}

/// Wrap `(t_ms * deg_per_sec / 1000 + offset_deg)` into `[0, 360)` as Q24.8 `Fixed`.
#[inline]
pub(super) fn phase_deg(t_ms: i64, deg_per_sec: i64, offset_deg: i32) -> Fixed {
    const TURN_BITS: i64 = 360 * 256;
    let bits = (t_ms.saturating_mul(deg_per_sec).saturating_mul(256) / 1000
        + i64::from(offset_deg) * 256)
        .rem_euclid(TURN_BITS);
    Fixed::from_bits(bits as i32)
}

/// Smooth exponential-like decay `exp(-x)` for `x >= 0` in pure Q24.8 `Fixed`.
#[inline]
fn decay_fixed(x: Fixed) -> Fixed {
    if x <= Fixed::ZERO {
        return Fixed::ONE;
    }
    if x >= Fixed::from_int(10) {
        return Fixed::ZERO;
    }
    let half_x = x / Fixed::from_int(2);
    if half_x.is_zero() {
        return Fixed::ONE - x;
    }
    let q = Fixed::ONE + half_x + (half_x * half_x) / Fixed::from_int(2);
    Fixed::ONE / (q * q)
}

#[inline]
fn round_u8(val: Fixed) -> u8 {
    val.round().to_int().clamp(0, 255) as u8
}

pub(super) fn eval_signals(t_ms: i64, spikes: [SpikePulse; MAX_SPIKES]) -> (Fixed, Fixed, Fixed) {
    let mut spike = Fixed::ZERO;
    for pulse in spikes {
        if pulse.amplitude > Fixed::from_ratio(1, 10) {
            let dt_ms = t_ms - pulse.time_ms;
            if dt_ms.abs() < 2_200 {
                let dt_s = Fixed::from_ratio(dt_ms as i32, 1000);
                spike += pulse.amplitude * decay_fixed(dt_s * dt_s * Fixed::from_ratio(38, 10));
            }
        }
    }
    let cpu = (Fixed::from_int(48)
        + Fixed::from_int(20) * Fixed::sin_deg(phase_deg(t_ms, 66, 0))
        + Fixed::from_int(11) * Fixed::cos_deg(phase_deg(t_ms, 149, 40))
        + Fixed::from_int(5) * Fixed::sin_deg(phase_deg(t_ms, 246, 0))
        + spike)
        .clamp(Fixed::from_int(6), Fixed::from_int(98));
    let net = (Fixed::from_int(32)
        + Fixed::from_int(18) * Fixed::sin_deg(phase_deg(t_ms, 49, 80))
        + Fixed::from_int(10) * Fixed::cos_deg(phase_deg(t_ms, 120, 0))
        + spike * Fixed::from_ratio(42, 100))
    .clamp(Fixed::from_int(4), Fixed::from_int(95));
    let mem = (Fixed::from_int(44)
        + Fixed::from_int(12) * Fixed::sin_deg(phase_deg(t_ms, 20, 23))
        + spike * Fixed::from_ratio(25, 100))
    .clamp(Fixed::from_int(12), Fixed::from_int(96));
    (cpu, net, mem)
}

impl WorkbenchState {
    pub(crate) fn new(initial_tab: u8, target_fps: u32) -> Self {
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

        let initial_analysis = analyze_rust_source(SAMPLE_RUST_SOURCE);
        let (hover_line1, hover_line2, hover_line3, hover_has_error) =
            inspect_at_cursor(SAMPLE_RUST_SOURCE, 0, &initial_analysis);

        let mut state = Self {
            active_tab: initial_tab.min(2),
            modal_open: false,
            popover_open: false,
            completion_open: false,
            completion_rev: 0,
            completion_selected: 0,
            completion_count: 0,
            completion_trigger: String::new(),
            editor_line: 1,
            editor_col: 1,
            editor_errors: initial_analysis.error_count,
            editor_warnings: initial_analysis.warning_count,
            editor_fn_count: initial_analysis.fn_count,
            editor_var_count: initial_analysis.var_count,
            hover_line1,
            hover_line2,
            hover_line3,
            hover_has_error,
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
            status: String::from("RUN"),
            last_log: String::from("1-3:Tabs | R:Pause | S:Spike | P:Palette | T:Theme"),
            sim_time_ms: 4_500,
            wall_time_ms: 0,
            cpu_smooth: Fixed::from_int(52),
            mem_smooth: Fixed::from_int(46),
            latency_bins: [
                Fixed::from_int(18),
                Fixed::from_int(34),
                Fixed::from_int(62),
                Fixed::from_int(85),
                Fixed::from_int(58),
                Fixed::from_int(40),
                Fixed::from_int(24),
                Fixed::from_int(14),
            ],
            core_loads_q: [
                Fixed::from_int(58),
                Fixed::from_int(44),
                Fixed::from_int(62),
                Fixed::from_int(41),
            ],
            core_override_bias: [Fixed::ZERO; 4],
            spikes: [SpikePulse::default(); MAX_SPIKES],
            next_spike_slot: 0,
            fps_window_ms: 0,
            fps_window_frames: 0,
            chart_rev: 1,
            next_log_seq: boot_logs.len() as u32 + 1,
            tree_expanded,
            tree_proj,
            service_order: [0, 1, 2, 3, 4, 5],
            completion_replace_start: 0,
            completion_replace_end: 0,
            completion_items: Vec::new(),
            suppress_completion_rev: None,
            last_analysis: initial_analysis,
            tasks: tasks.into(),
            logs: logs.into(),
        };
        // Seed smooth continuous state so frame 0 looks immediately alive and consistent.
        state.sync_continuous_metrics(0, true);
        state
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

    fn sync_continuous_metrics(&mut self, dt_ms: u16, snap: bool) {
        let (cpu_q, net_q, mem_q) = eval_signals(self.sim_time_ms, self.spikes);
        let ease = if snap {
            Fixed::ONE
        } else {
            Fixed::ONE - decay_fixed(Fixed::from_ratio(14 * i32::from(dt_ms), 1000))
        };
        let bias_decay = if snap {
            Fixed::ONE
        } else {
            decay_fixed(Fixed::from_ratio(45 * i32::from(dt_ms), 100_000))
        };

        self.cpu_smooth += (cpu_q - self.cpu_smooth) * ease;
        self.mem_smooth += (mem_q - self.mem_smooth) * ease;

        let mut next_cores = self.core_loads;
        for (i, load_q) in self.core_loads_q.iter_mut().enumerate() {
            self.core_override_bias[i] = self.core_override_bias[i] * bias_decay;
            if self.core_override_bias[i].abs() < Fixed::from_ratio(2, 10) {
                self.core_override_bias[i] = Fixed::ZERO;
            }
            let target = (cpu_q
                + Fixed::from_int(14)
                    * Fixed::sin_deg(phase_deg(self.sim_time_ms, 80, (i as i32) * 77))
                + self.core_override_bias[i])
                .clamp(Fixed::from_int(4), Fixed::from_int(99));
            *load_q += (target - *load_q) * ease;
            next_cores[i] = round_u8(*load_q);
        }
        if self.core_loads != next_cores {
            self.core_loads = next_cores;
        }

        // Smooth 8-bin latency distribution tracking live CPU load at 60 Hz.
        let center = Fixed::from_ratio(16, 10) + self.cpu_smooth * Fixed::from_ratio(42, 1000);
        for (i, bin_q) in self.latency_bins.iter_mut().enumerate() {
            let d = Fixed::from_int(i as i32) - center;
            let bell = decay_fixed(Fixed::from_ratio(55, 100) * d * d);
            let wobble = Fixed::from_ratio(85, 100)
                + Fixed::from_ratio(15, 100)
                    * Fixed::sin_deg(phase_deg(self.sim_time_ms, 97, (i as i32) * 52));
            let target = (bell * Fixed::from_int(92) * wobble + Fixed::from_int(6))
                .clamp(Fixed::from_int(6), Fixed::from_int(98));
            *bin_q += (target - *bin_q) * ease;
        }

        // Compute rolling window stats across the visible curve.
        let mut min_v = Fixed::from_int(100);
        let mut max_v = Fixed::ZERO;
        let mut sum_v = Fixed::ZERO;
        let denom = (WAVE_SAMPLES - 1) as i64;
        for i in 0..WAVE_SAMPLES {
            let sample_t_ms = self.sim_time_ms - ((denom - i as i64) * WAVE_WINDOW_MS) / denom;
            let (c, _, _) = eval_signals(sample_t_ms, self.spikes);
            min_v = min_v.min(c);
            max_v = max_v.max(c);
            sum_v += c;
        }

        // Only mutate `#[observe]` integer fields when rounded values actually change so
        // 60 Hz canvas animations don't trigger redundant text layout passes every frame.
        let cpu = round_u8(self.cpu_smooth);
        let mem = round_u8(self.mem_smooth);
        let net = round_u8(net_q);
        let temp = round_u8(
            (Fixed::from_int(41) + self.cpu_smooth * Fixed::from_ratio(34, 100))
                .clamp(Fixed::from_int(38), Fixed::from_int(89)),
        );
        let min_u = round_u8(min_v);
        let max_u = round_u8(max_v);
        let avg_u = round_u8(sum_v / Fixed::from_int(WAVE_SAMPLES as i32));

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

#[crate::model]
impl WorkbenchState {
    #[observe]
    pub(crate) fn tasks_done(&self) -> usize {
        self.tasks.iter().filter(|t| t.done()).count()
    }

    #[observe]
    pub(crate) fn tasks_total(&self) -> usize {
        self.tasks.len()
    }

    pub(crate) fn select_tab(&mut self, tab: u8) {
        let clamped = tab.min(2);
        if self.active_tab != clamped {
            self.active_tab = clamped;
            self.popover_open = false;
            self.completion_open = false;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            let name = match clamped {
                0 => "Telemetry & Charts",
                1 => "Code & LSP",
                _ => "Tasks & Logs",
            };
            self.push_log_inner("TAB", format!("Switched to [{}: {name}]", clamped + 1));
        }
    }

    pub(crate) fn open_modal(&mut self) {
        self.modal_open = true;
        self.popover_open = false;
        self.completion_open = false;
        self.push_log_inner("MODAL", String::from("Opened Command Palette"));
    }

    pub(crate) fn close_modal(&mut self) {
        if self.modal_open {
            self.modal_open = false;
            self.push_log_inner("MODAL", String::from("Closed Command Palette"));
        }
    }

    pub(crate) fn toggle_modal(&mut self) {
        if self.modal_open {
            self.close_modal();
        } else {
            self.open_modal();
        }
    }

    pub(crate) fn toggle_popover(&mut self) {
        self.popover_open = !self.popover_open;
        if self.popover_open {
            self.completion_open = false;
        }
        self.push_log_inner(
            "LSP",
            String::from(if self.popover_open {
                "Opened Live LSP Hover Inspector"
            } else {
                "Closed LSP Hover Inspector"
            }),
        );
    }

    pub(crate) fn close_popover(&mut self) {
        self.popover_open = false;
    }

    pub(crate) fn close_completion(&mut self) {
        if self.completion_open {
            self.completion_open = false;
        }
    }

    pub(crate) fn step_completion(&mut self, delta: isize) {
        if !self.completion_open || self.completion_count == 0 {
            return;
        }
        let len = self.completion_count as isize;
        let next = (self.completion_selected as isize + delta).rem_euclid(len) as usize;
        if self.completion_selected != next {
            self.completion_selected = next;
            self.completion_rev = self.completion_rev.wrapping_add(1);
        }
    }

    pub(crate) fn record_analysis(
        &mut self,
        src: &str,
        analysis: RustAnalysis,
        cursor_byte: usize,
        doc_rev: Option<u64>,
        trigger_completion: bool,
        manual_completion: bool,
    ) {
        let (line, col) = byte_to_line_col(src, cursor_byte);
        let (h1, h2, h3, has_err) = inspect_at_cursor(src, cursor_byte, &analysis);

        self.editor_line = (line + 1) as u32;
        self.editor_col = (col + 1) as u32;
        self.editor_errors = analysis.error_count;
        self.editor_warnings = analysis.warning_count;
        self.editor_fn_count = analysis.fn_count;
        self.editor_var_count = analysis.var_count;
        self.hover_line1 = h1;
        self.hover_line2 = h2;
        self.hover_line3 = h3;
        self.hover_has_error = has_err;
        self.last_analysis = analysis;

        let suppressed = doc_rev.is_some() && self.suppress_completion_rev == doc_rev;
        if suppressed {
            self.suppress_completion_rev = None;
            self.completion_open = false;
        } else if trigger_completion {
            if let Some(res) =
                compute_completions(src, cursor_byte, &self.last_analysis, manual_completion)
            {
                self.popover_open = false;
                self.completion_trigger = res.trigger;
                self.completion_replace_start = res.replace_start;
                self.completion_replace_end = res.replace_end;
                self.completion_count = res.items.len();
                self.completion_items = res.items;
                self.completion_selected = 0;
                self.completion_open = true;
                self.completion_rev = self.completion_rev.wrapping_add(1);
            } else {
                self.completion_open = false;
                self.completion_count = 0;
                self.completion_items.clear();
            }
        }
    }

    pub(crate) fn update_cursor_hover(&mut self, src: &str, cursor_byte: usize) {
        let (line, col) = byte_to_line_col(src, cursor_byte);
        let (h1, h2, h3, has_err) = inspect_at_cursor(src, cursor_byte, &self.last_analysis);
        self.editor_line = (line + 1) as u32;
        self.editor_col = (col + 1) as u32;
        self.hover_line1 = h1;
        self.hover_line2 = h2;
        self.hover_line3 = h3;
        self.hover_has_error = has_err;
        if self.completion_open {
            if let Some(res) = compute_completions(src, cursor_byte, &self.last_analysis, false) {
                self.completion_trigger = res.trigger;
                self.completion_replace_start = res.replace_start;
                self.completion_replace_end = res.replace_end;
                self.completion_count = res.items.len();
                self.completion_items = res.items;
                self.completion_selected = self
                    .completion_selected
                    .min(self.completion_count.saturating_sub(1));
                self.completion_rev = self.completion_rev.wrapping_add(1);
            } else {
                self.completion_open = false;
                self.completion_count = 0;
                self.completion_items.clear();
            }
        }
    }

    pub(crate) fn peek_completion_choice(
        &self,
        index: Option<usize>,
    ) -> Option<(usize, usize, String, String)> {
        if !self.completion_open {
            return None;
        }
        let idx = index.unwrap_or(self.completion_selected);
        let cand = self.completion_items.get(idx)?;
        Some((
            self.completion_replace_start,
            self.completion_replace_end,
            cand.insert.clone(),
            cand.label.clone(),
        ))
    }

    pub(crate) fn finish_completion(&mut self, label: String, next_doc_rev: u64) {
        self.completion_open = false;
        self.suppress_completion_rev = Some(next_doc_rev);
        self.push_log_inner("LSP", format!("Completed -> {label}"));
    }

    pub(crate) fn completion_row_info(&self, idx: usize) -> (Cow<'static, str>, String, String) {
        match self.completion_items.get(idx) {
            Some(c) => (Cow::Borrowed(c.kind), c.label.clone(), c.detail.clone()),
            None => (Cow::Borrowed("   "), String::new(), String::new()),
        }
    }

    pub(crate) fn expand_tree_row(&mut self, idx: u32) {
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

    pub(crate) fn collapse_tree_row(&mut self, idx: u32) {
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

    pub(crate) fn tree_row_info(&self, idx: u32) -> (TreeRow, Cow<'static, str>) {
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

    pub(crate) fn sort_services(&mut self, col: usize, desc: bool) {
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

    pub(crate) fn service_row_info(
        &self,
        visible_idx: u32,
    ) -> (Cow<'static, str>, Cow<'static, str>, u8) {
        let (name, st, cpu) = self
            .service_order
            .get(visible_idx as usize)
            .and_then(|&idx| DEMO_SERVICES.get(idx))
            .copied()
            .unwrap_or(("", "", 0));
        (Cow::Borrowed(name), Cow::Borrowed(st), cpu)
    }

    pub(crate) fn select_service(&mut self, idx: Option<u32>) {
        if let Some(i) = idx {
            let (name, st, cpu) = self.service_row_info(i);
            if !name.is_empty() {
                self.push_log_inner("SVC", format!("Selected {name} [{st}] {cpu}%"));
            }
        }
    }

    pub(crate) fn toggle_live_stream(&mut self) {
        self.set_live_stream(!self.live_stream);
    }

    pub(crate) fn set_live_stream(&mut self, live: bool) {
        if self.live_stream != live {
            self.live_stream = live;
            self.status = if live {
                String::from("RUN")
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

    pub(crate) fn set_show_grid(&mut self, show: bool) {
        if self.show_grid != show {
            self.show_grid = show;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            self.push_log_inner(
                "CHART",
                format!("Gridlines -> {}", if show { "ON" } else { "OFF" }),
            );
        }
    }

    pub(crate) fn set_show_net(&mut self, show: bool) {
        if self.show_net != show {
            self.show_net = show;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            self.push_log_inner(
                "CHART",
                format!("Net series -> {}", if show { "ON" } else { "OFF" }),
            );
        }
    }

    pub(crate) fn set_sample_freq(&mut self, val: Fixed) {
        let clamped = val.clamp(Fixed::ONE, Fixed::from_int(10));
        if self.sample_freq != clamped {
            self.sample_freq = clamped;
            self.push_log_inner(
                "FREQ",
                format!("Sample rate -> {}x", clamped.round().to_int()),
            );
        }
    }

    pub(crate) fn set_alert_threshold(&mut self, val: Fixed) {
        let clamped = val.clamp(Fixed::from_int(15), Fixed::from_int(95));
        if self.alert_threshold != clamped {
            self.alert_threshold = clamped;
            let t = clamped.round().to_int() as u8;
            self.alert_active = self.cpu_pct >= t;
            self.chart_rev = self.chart_rev.wrapping_add(1);
            self.push_log_inner("ALERT", format!("CPU threshold -> {t}%"));
        }
    }

    pub(crate) fn set_core_load(&mut self, idx: usize, ratio: Fixed) {
        if idx < self.core_loads.len() {
            let pct_q = (ratio.clamp(Fixed::ZERO, Fixed::ONE) * Fixed::from_int(100))
                .clamp(Fixed::ZERO, Fixed::from_int(100));
            let pct = round_u8(pct_q);
            let (cpu_q, _, _) = eval_signals(self.sim_time_ms, self.spikes);
            let natural = (cpu_q
                + Fixed::from_int(14)
                    * Fixed::sin_deg(phase_deg(self.sim_time_ms, 80, (idx as i32) * 77)))
            .clamp(Fixed::from_int(4), Fixed::from_int(99));
            self.core_override_bias[idx] = pct_q - natural;
            self.core_loads_q[idx] = pct_q;
            if self.core_loads[idx] != pct {
                self.core_loads[idx] = pct;
                self.push_log_inner("CORE", format!("Core C{idx} override -> {pct}%"));
            }
        }
    }

    pub(crate) fn inject_spike(&mut self) {
        let slot = self.next_spike_slot % MAX_SPIKES;
        self.next_spike_slot = slot + 1;
        self.spikes[slot] = SpikePulse {
            time_ms: self.sim_time_ms,
            amplitude: Fixed::from_int(44),
        };
        self.sync_continuous_metrics(0, true);
        self.push_log_inner(
            "SPIKE",
            format!("Injected load burst -> CPU {}%", self.cpu_pct),
        );
    }

    pub(crate) fn advance_telemetry(&mut self, dt_ms: u16) {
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

        // Continuous velocity integration so changing `Freq` smoothly speeds/slows without jumps.
        let freq = self.sample_freq.clamp(Fixed::ONE, Fixed::from_int(10));
        let speed = Fixed::from_ratio(28, 100) + freq * Fixed::from_ratio(22, 100);
        let sim_dt_ms = i64::from(
            (Fixed::from_int(i32::from(dt_clamped)) * speed)
                .round()
                .to_int(),
        );
        self.sim_time_ms = self.sim_time_ms.saturating_add(sim_dt_ms);
        self.wall_time_ms = self.wall_time_ms.saturating_add(i64::from(dt_clamped));
        self.sync_continuous_metrics(dt_clamped, false);
    }

    pub(crate) fn toggle_cursor_shape(&mut self) {
        self.block_cursor = !self.block_cursor;
        let mode = if self.block_cursor {
            "Normal (Block)"
        } else {
            "Insert (Bar)"
        };
        self.push_log_inner("CARET", format!("Caret shape -> {mode}"));
    }

    pub(crate) fn set_tab_insert(&mut self, insert: bool) {
        if self.tab_insert != insert {
            self.tab_insert = insert;
            let mode = if insert { "Insert (\\t)" } else { "Focus" };
            self.push_log_inner("EDITOR", format!("TextInput TabKey -> {mode}"));
        }
    }

    pub(crate) fn next_theme(&mut self) {
        self.theme_idx = (self.theme_idx + 1) % 4;
        let name = self.theme_label();
        self.push_log_inner("THEME", format!("Theme -> {name}"));
    }

    #[observe]
    pub(crate) fn theme_label(&self) -> String {
        String::from(match self.theme_idx {
            0 => "Dark",
            1 => "Light",
            2 => "ANSI 16",
            _ => "Monochrome",
        })
    }

    pub(crate) fn active_theme(&self) -> Theme {
        match self.theme_idx {
            0 => Theme::dark(),
            1 => Theme::light(),
            2 => Theme::ansi16(),
            _ => Theme::monochrome(),
        }
    }

    pub(crate) fn add_task_text(&mut self, title: String) {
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

    pub(crate) fn clear_done_tasks(&mut self) {
        let before = self.tasks.len();
        self.tasks.retain(|t| !t.done());
        let removed = before.saturating_sub(self.tasks.len());
        self.push_log_inner("TASK", format!("Cleared {removed} completed task(s)"));
    }

    pub(crate) fn clear_logs(&mut self) {
        self.logs.clear();
        self.push_log_inner("LOG", String::from("Log buffer cleared"));
    }
}
