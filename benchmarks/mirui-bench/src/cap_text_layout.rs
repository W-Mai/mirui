//! Layer 1C & 1D: Typography layout, glyph rasterization, deep Flexbox relayout,
//! dirty-pruning/hit-test floor, LazyList scrolling, and offscreen blur/shadow benchmarks.

use alloc::format;
use alloc::string::String;
use alloc::vec;

use mirui::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use mirui::input::event::sim::{SimAction, SimTimeline};
use mirui::prelude::*;
use mirui::render::font::FontStack;
use mirui::types::{Dimension, Fixed, Point};
use mirui::ui::Style;
use mirui::ui::layout::Padding;
use mirui::ui::widgets::lazy_list::CreateCell;
use mirui::ui::widgets::{LazyList, ParagraphStyle, TextOverflow, TextWrap};
use mirui_macros::{component, compose, event, model, system, ui};

#[cfg(feature = "tier-effects")]
use mirui::types::Color;
#[cfg(feature = "tier-effects")]
use mirui::ui::widgets::Canvas;

use crate::assets::{FONT_DISPLAY_SDF, ui_font_stack};
use crate::cap_graphics::build_bench_app;
use crate::metrics::ThroughputMetric;
use crate::profile::{BenchProfile, find_spec};
use crate::runner::{RunConfig, VisualRunOutput, run_visual_passes};
use crate::theme::palette;

#[cfg(feature = "tier-effects")]
use mirui::ui::OffscreenRender;
#[cfg(feature = "tier-effects")]
use mirui::ui::widgets::{BackgroundBlur, DropShadow};

#[derive(Clone, Copy)]
struct StepTick(u32);

#[model]
struct ReflowState {
    #[observe]
    box_width: i32,
}

#[model]
impl ReflowState {
    fn set_width(&mut self, w: i32) {
        self.box_width = w;
    }
}

/// `cap_text_layout`: continuous `textflow` word-wrap & ellipsis reflow under oscillating width.
pub fn run_text_layout(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_text_layout").expect("spec");
    let (mut app, collector) = build_bench_app(config.profile);
    let compact = config.profile == BenchProfile::Compact;
    let max_w = i32::from(config.profile.width()) - if compact { 12 } else { 28 };
    let min_w = (max_w * 58) / 100;
    let span = (max_w - min_w).max(8);

    #[cfg(feature = "cjk-font")]
    const PROSE_A: &str = "mirui textflow 排版引擎支持中文字体排版折行测速与自动省略：zero-alloc line breaking across compact embedded viewports.";
    #[cfg(not(feature = "cjk-font"))]
    const PROSE_A: &str = "mirui textflow deterministic word wrapping and ellipsis reflow benchmark across oscillating container widths with embedded cache limits.";

    #[cfg(feature = "cjk-font")]
    const PROSE_B: &str = "轨道遥测状态正常：实时帧率、布局耗时、字形缓存命中与多行文本折行协同检验，保持零堆增长与稳定尾延迟。";
    #[cfg(not(feature = "cjk-font"))]
    const PROSE_B: &str = "Orbit Console telemetry status nominal: frame latency, text reflow cache locality, and bounded multi-line ellipsis clipping.";

    let char_count = (PROSE_A.chars().count() + PROSE_B.chars().count()) as f64;
    let stack = ui_font_stack();
    let wrap_style = ParagraphStyle {
        wrap: TextWrap::Word,
        overflow: TextOverflow::Ellipsis,
        max_lines: Some(if compact { 3 } else { 5 }),
        ..ParagraphStyle::default()
    };

    // @bench-snippet:start cap_text_layout
    let state = app.add_model(ReflowState { box_width: max_w }).finish();
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let model = state.clone();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(if compact { 6 } else { 14 }), gap: if compact { 4 } else { 10 }, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: if compact { 14 } else { 22 }, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if compact { "REFLOW" } else { "TEXTFLOW · REFLOW" }, font_size: if compact { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("WRAP", font_size: if compact { 8 } else { 11 }, text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_end())
                }
                Column (
                    width: ${ Dimension::px(model.box_width()) },
                    grow: 1.0,
                    padding: Padding::px(if compact { 6 } else { 12 }),
                    gap: if compact { 4 } else { 10 },
                    bg_color: palette::PANEL,
                    border_radius: 8,
                    border_width: 1,
                    border_color: palette::BORDER
                ) {
                    Text (
                        PROSE_A,
                        width: Dimension::FULL,
                        font_size: if compact { 11 } else { 15 },
                        font_stack: stack.clone(),
                        text_color: ColorToken::OnSurface,
                        paragraph: wrap_style.clone()
                    )
                    walk 0..(if compact { 0usize } else { 1usize }) with _b {
                        Text (
                            PROSE_B,
                            width: Dimension::FULL,
                            font_size: 14,
                            font_stack: stack.clone(),
                            text_color: ColorToken::OnSurfaceVariant,
                            paragraph: wrap_style.clone()
                        )
                    }
                }
            }
        }
    });
    // @bench-snippet:end

    let state_drive = state.clone();
    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |_app, frame| {
            let tri = ((frame as i32) * 7) % (span * 2);
            let offset = if tri <= span { tri } else { span * 2 - tri };
            state_drive.set_width(min_w + offset);
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_chars_s = (char_count / eff_s) / 1e3;
            (
                ThroughputMetric::new("chars_per_sec", "kChars/s", k_chars_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[model]
struct GlyphMatrixState {
    #[observe]
    frame: u32,
}

#[model]
impl GlyphMatrixState {
    fn set_frame(&mut self, f: u32) {
        self.frame = f;
    }
}

fn format_glyph_row(r: usize, f: u32, compact: bool) -> String {
    if compact {
        format!("CH{:02} {:04}·{:02}FPS", r, (f * 13) % 9999, 58 + f % 5)
    } else {
        #[cfg(feature = "cjk-font")]
        {
            format!(
                "CH{:02} 帧率 {:02}.{} · 延迟 {:02}.{}ms · {:04X}",
                r,
                58 + f % 5,
                f % 10,
                11 + f % 8,
                (f * 3) % 10,
                (f * 257) & 0xFFFF
            )
        }
        #[cfg(not(feature = "cjk-font"))]
        {
            format!(
                "CH{:02} RATE {:02}.{}FPS · LAT {:02}.{}ms · {:04X}",
                r,
                58 + f % 5,
                f % 10,
                11 + f % 8,
                (f * 3) % 10,
                (f * 257) & 0xFFFF
            )
        }
    }
}

#[compose]
fn glyph_row_item(
    model: model!(GlyphMatrixState),
    r: usize,
    compact: bool,
    stack: FontStack,
) -> Entity {
    ui! {
        Text (
            text: ${ format_glyph_row(r, model.frame().wrapping_add((r as u32) * 17), compact) },
            width: Dimension::FULL,
            font_size: if compact { 10 } else { 15 },
            font_stack: stack,
            text_color: if r.is_multiple_of(2) { ColorToken::OnSurface } else { ColorToken::OnSurfaceVariant },
            paragraph: ParagraphStyle::label_start()
        )
    }
}

/// `cap_glyph_render`: dense fixed-cell 16px 4-bit coverage text + scaled 20px/44px SDF digits.
pub fn run_glyph_render(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_glyph_render").expect("spec");
    let (mut app, collector) = build_bench_app(config.profile);
    let compact = config.profile == BenchProfile::Compact;
    let rows = match config.profile {
        BenchProfile::Compact => 3usize,
        BenchProfile::Embedded => 7usize,
        BenchProfile::Rich => 9usize,
    };
    let sdf_stack = FontStack::new(FONT_DISPLAY_SDF);
    let ui_stack = ui_font_stack();
    let glyphs_per_frame = (rows * if compact { 16 } else { 32 } + 16) as f64;

    // @bench-snippet:start cap_glyph_render
    let state = app.add_model(GlyphMatrixState { frame: 0 }).finish();
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let model = state.clone();
    app.compose(root, move |cx| {
        let m_pct = model.clone();
        let m_ms = model.clone();
        ui! {
            Column (grow: 1.0, padding: Padding::px(if compact { 4 } else { 12 }), gap: if compact { 4 } else { 8 }, bg_color: palette::BG_DEEP) {
                // Top SDF scaled display banner (exercises 32px SDF scaled to 20px & 44px)
                Row (
                    width: Dimension::FULL,
                    height: if compact { 34 } else { 62 },
                    padding: Padding::px(if compact { 4 } else { 10 }),
                    justify: JustifyContent::SpaceBetween,
                    align: AlignItems::Center,
                    bg_color: palette::PANEL,
                    border_radius: 8,
                    border_width: 1,
                    border_color: palette::BORDER
                ) {
                    Text (
                        text: ${ format!("{:03}.{}%", 60 + (m_pct.frame() % 39), m_pct.frame() % 10) },
                        font_size: if compact { 22 } else { 44 },
                        font_stack: sdf_stack.clone(),
                        text_color: ColorToken::Primary,
                        paragraph: ParagraphStyle::label_start()
                    )
                    Text (
                        text: ${ format!("{:02}ms", 10 + (m_ms.frame() % 9)) },
                        font_size: if compact { 14 } else { 20 },
                        font_stack: sdf_stack.clone(),
                        text_color: ColorToken::Secondary,
                        paragraph: ParagraphStyle::label_end()
                    )
                }
                // Dense 16px 4-bit coverage glyph rows
                Column (
                    grow: 1.0,
                    width: Dimension::FULL,
                    padding: Padding::px(if compact { 4 } else { 10 }),
                    gap: if compact { 2 } else { 6 },
                    bg_color: palette::PANEL,
                    border_radius: 8
                ) {
                    walk 0..rows with r {
                        glyph_row_item (model.clone(), r, compact, ui_stack.clone())
                    }
                }
            }
        }
    });
    // @bench-snippet:end

    let drive = state.clone();
    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |_app, frame| {
            drive.set_frame(frame);
        },
        |timing, _dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_glyphs_s = (glyphs_per_frame / eff_s) / 1e3;
            let us_per_glyph = timing.avg_us() / glyphs_per_frame;
            (
                ThroughputMetric::new("glyphs_per_sec", "kGlyphs/s", k_glyphs_s),
                vec![ThroughputMetric::new(
                    "us_per_glyph",
                    "µs/glyph",
                    us_per_glyph,
                )],
            )
        },
    )
}

#[component]
struct FlexWeight {
    stride: i32,
    modulo: i32,
    slot: i32,
}

#[system]
fn pulse_flex_weights_system(tick: res!(StepTick), nodes: query!(mut Style, FlexWeight)) {
    let phase = (tick.0 % 16) as i32;
    for (mut style, w) in nodes {
        style.layout.grow = Fixed::from_ratio(10 + ((phase + w.slot * w.stride) % w.modulo), 10);
    }
}

/// `cap_flex_relayout`: deep 5-level nested Flexbox tree (`~64` nodes Compact / `~96` nodes Embedded+)
/// forcing full-tree Flexbox recomputation every frame.
pub fn run_flex_relayout(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_flex_relayout").expect("spec");
    let (mut app, collector) = build_bench_app(config.profile);
    let compact = config.profile == BenchProfile::Compact;
    // 5 levels deep: root -> main -> sections (3/4) -> rows (2/3) -> cards (2) -> inner bars (2)
    let sections = if compact { 3usize } else { 4usize };
    let rows_per_sec = if compact { 2usize } else { 3usize };
    // Total widget nodes in tree: 1 + 1 + sections * (1 + rows * (1 + 2 * 3))
    let total_nodes = (2 + sections * (1 + rows_per_sec * 7)) as f64;

    // @bench-snippet:start cap_flex_relayout
    app.add_resource(StepTick(0));
    app.add_system(pulse_flex_weights_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(if compact { 4 } else { 10 }), gap: if compact { 3 } else { 6 }, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: if compact { 12 } else { 20 }, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if compact { "FLEXBOX" } else { "FLEXBOX · 5-LEVEL TREE" }, font_size: if compact { 8 } else { 12 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("LAYOUT", font_size: if compact { 8 } else { 11 }, text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_end())
                }
                Column (grow: 1.0, width: Dimension::FULL, gap: if compact { 3 } else { 6 }) {
                    walk 0..sections with s {
                        Column (
                            grow: 1.0,
                            width: Dimension::FULL,
                            padding: Padding::px(if compact { 2 } else { 5 }),
                            gap: if compact { 2 } else { 4 },
                            bg_color: palette::PANEL,
                            border_radius: 6
                        ) [FlexWeight { stride: 3, modulo: 8, slot: s as i32 }] {
                            walk 0..rows_per_sec with r {
                                Row (grow: 1.0, width: Dimension::FULL, gap: if compact { 2 } else { 4 }) {
                                    walk 0..2usize with c {
                                        Row (
                                            grow: 1.0,
                                            height: Dimension::FULL,
                                            padding: 2,
                                            gap: 2,
                                            bg_color: palette::PANEL_ELEVATED,
                                            border_radius: 4
                                        ) [FlexWeight { stride: 5, modulo: 10, slot: (s + c) as i32 }] {
                                            View (
                                                grow: 1.0,
                                                height: Dimension::FULL,
                                                bg_color: if (s + r + c).is_multiple_of(3) {
                                                    palette::ACCENT_BLUE
                                                } else if (s + r + c) % 3 == 1 {
                                                    palette::ACCENT_CYAN
                                                } else {
                                                    palette::ACCENT_MINT
                                                },
                                                border_radius: 2
                                            )
                                            View (grow: 2.0, height: Dimension::FULL, bg_color: palette::BORDER, border_radius: 2)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    // @bench-snippet:end

    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |app, frame| {
            app.add_resource(StepTick(frame));
        },
        |timing, _dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_nodes_s = (total_nodes / eff_s) / 1e3;
            let us_per_node = timing.avg_us() / total_nodes;
            (
                ThroughputMetric::new("nodes_per_sec", "kNodes/s", k_nodes_s),
                vec![ThroughputMetric::new("us_per_node", "µs/node", us_per_node)],
            )
        },
    )
}

#[model]
struct SingleLeafState {
    #[observe]
    badge_value: u32,
}

#[model]
impl SingleLeafState {
    fn set_value(&mut self, v: u32) {
        self.badge_value = v;
    }
}

/// `cap_dirty_and_hit_floor`: 80-node real tree measuring 0px idle floor, single-leaf dirty
/// pruning, and non-visual `PointerMove` hit-test traversal.
pub fn run_dirty_and_hit_floor(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_dirty_and_hit_floor").expect("spec");
    let (mut app, collector) = build_bench_app(config.profile);
    let compact = config.profile == BenchProfile::Compact;
    let w = i32::from(config.profile.width());
    let h = i32::from(config.profile.height());

    // @bench-snippet:start cap_dirty_and_hit_floor
    let leaf = app.add_model(SingleLeafState { badge_value: 0 }).finish();
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let model = leaf.clone();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(if compact { 4 } else { 10 }), gap: if compact { 3 } else { 6 }, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: if compact { 16 } else { 24 }, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if compact { "DIRTY · HIT" } else { "DIRTY PRUNE · HIT FLOOR" }, font_size: if compact { 8 } else { 12 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    // Only this single leaf badge updates on single-leaf frames!
                    View (
                        width: if compact { 34 } else { 54 },
                        height: if compact { 14 } else { 20 },
                        bg_color: palette::ACCENT_BLUE,
                        border_radius: 4,
                        align: AlignItems::Center,
                        justify: JustifyContent::Center
                    ) {
                        Text (
                            text: ${ format!("{:03}", model.badge_value() % 1000) },
                            font_size: if compact { 9 } else { 12 },
                            text_color: ColorToken::OnPrimary,
                            paragraph: ParagraphStyle::label()
                        )
                    }
                }
                // 8 rows × 8 static instrumented cells = 64+ static siblings to test pruning & hit-test.
                Column (grow: 1.0, width: Dimension::FULL, gap: if compact { 2 } else { 4 }) {
                    walk 0..8usize with r {
                        Row (grow: 1.0, width: Dimension::FULL, gap: if compact { 2 } else { 4 }) {
                            walk 0..8usize with c {
                                View (
                                    grow: 1.0,
                                    height: Dimension::FULL,
                                    bg_color: if (r + c).is_multiple_of(2) { palette::PANEL } else { palette::PANEL_ELEVATED },
                                    border_radius: 3
                                ) [mirui::ui::HitTarget]
                            }
                        }
                    }
                }
            }
        }
    });
    // @bench-snippet:end

    // Measure the 3 distinct sub-floors cleanly before the unified pass so submetrics are exact.
    let _ = app.try_step();
    let _ = app.try_step();
    let probe_frames = 12u32;
    let t_idle_0 = mirui::core::time::clock_now_ns();
    for _ in 0..probe_frames {
        app.advance_clock_ns(16_000_000);
        let _ = app.try_step();
    }
    let idle_us = (mirui::core::time::clock_now_ns().saturating_sub(t_idle_0) as f64)
        / f64::from(probe_frames)
        / 1_000.0;

    let t_hit_0 = mirui::core::time::clock_now_ns();
    for i in 0..probe_frames {
        let px = Fixed::from_int(((i as i32) * 19) % w.max(1));
        let py = Fixed::from_int(((i as i32) * 13) % h.max(1));
        app.send_input(mirui::surface::InputEvent::PointerMove {
            kind: mirui::surface::PointerKind::Touch,
            id: 0,
            x: px,
            y: py,
        });
        app.advance_clock_ns(16_000_000);
        let _ = app.try_step();
    }
    let hittest_us = (mirui::core::time::clock_now_ns().saturating_sub(t_hit_0) as f64)
        / f64::from(probe_frames)
        / 1_000.0;

    let drive = leaf.clone();
    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        move |app, frame| {
            // Alternate single-leaf update (frame % 2 == 0) with pointer move (frame % 2 == 1)
            if frame.is_multiple_of(2) {
                drive.set_value(frame);
            } else {
                app.send_input(mirui::surface::InputEvent::PointerMove {
                    kind: mirui::surface::PointerKind::Touch,
                    id: 0,
                    x: Fixed::from_int(((frame as i32) * 23) % w.max(1)),
                    y: Fixed::from_int(((frame as i32) * 17) % h.max(1)),
                });
            }
        },
        move |timing, dirty| {
            (
                ThroughputMetric::new("fps", "FPS", timing.fps),
                vec![
                    ThroughputMetric::new("idle_us", "µs", idle_us),
                    ThroughputMetric::new("hittest_us", "µs", hittest_us),
                    ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px),
                ],
            )
        },
    )
}

#[compose]
fn scroll_row_subtitle(item: model!(mirui::ui::widgets::lazy_list::ListItem)) -> Entity {
    ui! {
        Text (
            text: ${ format!("LINK {}dB · BUS {}MHz", -42 - (item.index() as i32 % 30), 80 + (item.index() % 4) * 20) },
            font_size: 11,
            text_color: ColorToken::OnSurfaceVariant,
            paragraph: ParagraphStyle::label_start()
        )
    }
}

#[compose]
fn scroll_row_pill(item: model!(mirui::ui::widgets::lazy_list::ListItem)) -> Entity {
    ui! {
        View (
            width: 48,
            height: 20,
            border_radius: 10,
            bg_color: palette::GRID_SUBTLE,
            align: AlignItems::Center,
            justify: JustifyContent::Center
        ) {
            Text (
                text: ${ format!("{:02}%", 50 + (item.index() * 7) % 50) },
                font_size: 10,
                text_color: ColorToken::Success,
                paragraph: ParagraphStyle::label()
            )
        }
    }
}

#[event]
fn build_scroll_row(event: event!(CreateCell), compact: bool) -> Entity {
    let it_bg = event.item.clone();
    let it_bar = event.item.clone();
    let it_title = event.item.clone();
    let it_sub = event.item.clone();
    let it_pill = event.item.clone();
    let row_h = if compact { 26 } else { 44 };
    ui! {
        Row (
            width: Dimension::FULL,
            height: row_h,
            padding: Padding::hv_px(if compact { 6 } else { 10 }, if compact { 3 } else { 6 }),
            gap: if compact { 6 } else { 10 },
            align: AlignItems::Center,
            bg_color: ${
                if it_bg.index().is_multiple_of(2) {
                    palette::PANEL
                } else {
                    palette::PANEL_ELEVATED
                }
            },
            border_radius: 6
        ) {
            View (
                width: if compact { 6 } else { 8 },
                height: if compact { 14 } else { 24 },
                border_radius: 4,
                bg_color: ${
                    match it_bar.index() % 3 {
                        0 => palette::ACCENT_BLUE,
                        1 => palette::ACCENT_CYAN,
                        _ => palette::ACCENT_MINT,
                    }
                }
            )
            Column (grow: 1.0, gap: 1) {
                Text (
                    text: ${ format!("NODE {:03} · TELEMETRY", it_title.index()) },
                    font_size: if compact { 10 } else { 13 },
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label_start()
                )
                walk 0..(if compact { 0usize } else { 1usize }) with _sub {
                    scroll_row_subtitle (it_sub.clone())
                }
            }
            walk 0..(if compact { 0usize } else { 1usize }) with _pill {
                scroll_row_pill (it_pill.clone())
            }
        }
    }
}

/// `cap_scroll_lazylist`: 200-item `LazyList` driven by `SimTimeline` slow smooth drag
/// (`RegionShift` fast path) and fast inertial fling (`CreateCell` recycling).
pub fn run_scroll_lazylist(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_scroll_lazylist").expect("spec");
    let (mut app, collector) = build_bench_app(config.profile);
    let compact = config.profile == BenchProfile::Compact;
    let w = i32::from(config.profile.width());
    let h = i32::from(config.profile.height());
    let row_h = if compact { 26 } else { 44 };

    // @bench-snippet:start cap_scroll_lazylist
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(if compact { 4 } else { 10 }), gap: 6, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: if compact { 14 } else { 22 }, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if compact { "LAZYLIST" } else { "LAZYLIST · 200 ITEMS" }, font_size: if compact { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("SHIFT", font_size: if compact { 8 } else { 11 }, text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_end())
                }
                LazyList (
                    id: "bench_lazylist",
                    grow: 1.0,
                    width: Dimension::FULL,
                    items: 200u32,
                    item_extent: Fixed::from_int(row_h),
                    clip_children: true
                ) [
                    ScrollOffset { x: Fixed::ZERO, y: Fixed::ZERO },
                    ScrollConfig {
                        direction: ScrollAxis::Vertical,
                        elastic: false,
                        ..Default::default()
                    },
                ] on LazyList::CreateCell(build_scroll_row::callback(compact))
            }
        }
    });

    // Looping SimTimeline: smooth steady drag (RegionShift) followed by fast fling (recycling).
    let cx = Fixed::from_int(w / 2);
    let y_bot = Fixed::from_int((h * 78) / 100);
    let y_top = Fixed::from_int((h * 26) / 100);
    app.add_resource(
        SimTimeline::new(vec![
            SimAction::drag(
                Point { x: cx, y: y_bot },
                Point { x: cx, y: y_top },
                420,
                mirui::anim::ease::linear,
            ),
            SimAction::wait(60),
            SimAction::drag(
                Point { x: cx, y: y_bot },
                Point { x: cx, y: y_top },
                140,
                mirui::anim::ease::ease_out_cubic,
            ),
            SimAction::wait(180),
        ])
        .looping(true),
    );
    // @bench-snippet:end

    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        |_app, _frame| {},
        |timing, dirty| {
            (
                ThroughputMetric::new("fps", "FPS", timing.fps),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[cfg(feature = "tier-effects")]
#[component]
struct BackdropCanvas {
    width: u16,
    height: u16,
}

#[cfg(feature = "tier-effects")]
#[system]
fn animate_backdrop_system(tick: res!(StepTick), canvases: query!(mut Canvas, BackdropCanvas)) {
    let f = tick.0 as i32;
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let w = i32::from(cfg.width);
        let h = i32::from(cfg.height);
        canvas.fill_rect(0, 0, w, h, palette::BG_DEEP);
        let colors = [
            palette::ACCENT_BLUE,
            palette::ACCENT_CYAN,
            palette::ACCENT_VIOLET,
            palette::ACCENT_MINT,
        ];
        for i in 0..6 {
            let deg = Fixed::from_int((f * 4 + i * 60) % 360);
            let cx = Fixed::from_int(w / 2) + Fixed::cos_deg(deg) * Fixed::from_int(w / 3);
            let cy = Fixed::from_int(h / 2) + Fixed::sin_deg(deg) * Fixed::from_int(h / 3);
            let r = Fixed::from_int((w.min(h) / 5).max(16));
            canvas.fill_circle(cx, cy, r, colors[(i as usize) % colors.len()]);
        }
    }
}

/// `cap_offscreen_effects`: `BackgroundBlur`, `DropShadow`, and explicit `OffscreenRender`
/// layered over an animated geometric backdrop.
#[cfg(feature = "tier-effects")]
pub fn run_offscreen_effects(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_offscreen_effects").expect("spec");
    let (mut app, collector) = build_bench_app(config.profile);
    let w = config.profile.width();
    let h = config.profile.height();
    let card_w = (i32::from(w) * 62) / 100;
    let card_h = (i32::from(h) * 46) / 100;
    let card_x = (i32::from(w) - card_w) / 2;
    let card_y = (i32::from(h) - card_h) / 2;

    // @bench-snippet:start cap_offscreen_effects
    app.add_resource(StepTick(0));
    app.add_system(animate_backdrop_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            View (grow: 1.0, width: Dimension::FULL, height: Dimension::FULL) {
                Canvas (left: 0, top: 0, width: Dimension::FULL, height: Dimension::FULL) [
                    BackdropCanvas { width: w, height: h }
                ]
                View (
                    id: "bench_fx_glass",
                    left: card_x,
                    top: card_y,
                    width: card_w,
                    height: card_h,
                    padding: 14,
                    bg_color: Color::rgba(26, 29, 36, 155),
                    border_radius: 14,
                    border_width: 1,
                    border_color: Color::rgba(255, 255, 255, 48)
                ) [
                    OffscreenRender::new(),
                    BackgroundBlur::new(10),
                ] {
                    Column (grow: 1.0, justify: JustifyContent::SpaceBetween) {
                        Text ("OFFSCREEN · BLUR · SHADOW", font_size: if w < 200 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                        Text ("FROSTED SURFACE · 10px IIR", font_size: if w < 200 { 8 } else { 11 }, text_color: ColorToken::OnSurfaceVariant, paragraph: ParagraphStyle::label_start())
                    }
                }
                View (left: card_x, top: card_y, width: card_w, height: card_h) [
                    DropShadow::new(id("bench_fx_glass"))
                        .with_blur_radius(10)
                        .with_offset(0, 6)
                        .with_opacity(170)
                ]
            }
        }
    });
    // @bench-snippet:end

    run_visual_passes(
        &mut app,
        spec,
        config,
        &collector,
        capture_snapshot,
        |app, frame| {
            app.add_resource(StepTick(frame));
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let mpix_s = (dirty.avg_dirty_px / eff_s) / 1e6;
            (
                ThroughputMetric::new("effects_throughput", "MPix/s", mpix_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}
