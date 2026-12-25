//! Layer 1A & 1B: Graphics, vector rasterization, image blit, 2D transform, and 3D perspective
//! capability benchmarks — all authored with high-level mirui APIs and Orbit-Console visual craft.

use alloc::vec;

use mirui::app::App;
use mirui::core::cache::Handle;
use mirui::prelude::*;
use mirui::render::command::{CompositeMode, DrawCommand, ImageMode, NineSlice};
use mirui::render::raster::FillRule;
use mirui::render::scene::{LineCap, LineJoin, Paint};
use mirui::render::texture::IndexedPalette;
use mirui::types::{Color, Dimension, Fixed, Transform};
use mirui::ui::dirty::Dirty;
use mirui::ui::layout::Padding;
use mirui::ui::widgets::{Canvas, ParagraphStyle, WidgetTransform};
use mirui_macros::{component, system, ui, view};

use crate::assets::{BenchFontPlugin, BenchTextures};
use crate::metrics::ThroughputMetric;
use crate::profile::{BenchProfile, find_spec};
use crate::runner::{
    BenchTimingPlugin, PhaseCollector, RunConfig, VisualRunOutput, run_visual_passes,
};
use crate::surface::{BenchRendererFactory, BenchSurface};
use crate::theme::{
    PATH_HEX_BADGE, PATH_ORBIT_RIBBON, PATH_STAR, PATH_WAVE_CREST, install_theme, palette,
};

#[cfg(feature = "tier-projective")]
use mirui::types::Transform3D;
#[cfg(feature = "tier-projective")]
use mirui::ui::widgets::WidgetTransform3D;

/// Shared helper to construct a benchmark `App` with manual clock, Orbit theme, compact fonts,
/// optional `compose_backend!` pixel accelerator, and the zero-overhead Pass-2 timing plugin.
pub(crate) fn build_bench_app(
    config: RunConfig,
) -> (App<BenchSurface, BenchRendererFactory>, PhaseCollector) {
    let profile = config.profile;
    let (surface, band_mode) = match config.band_height {
        Some(lines) => (BenchSurface::for_profile_banded(profile, lines), true),
        None => (BenchSurface::for_profile(profile), false),
    };
    let collector = PhaseCollector::new();
    #[cfg(feature = "tier-projective")]
    let factory = if profile.use_projective() {
        BenchRendererFactory::projective(config.accelerator)
            .with_quality(config.quality)
            .with_band_mode(band_mode)
    } else {
        BenchRendererFactory::affine(config.accelerator)
            .with_quality(config.quality)
            .with_band_mode(band_mode)
    };
    #[cfg(not(feature = "tier-projective"))]
    let factory = BenchRendererFactory::affine(config.accelerator)
        .with_quality(config.quality)
        .with_band_mode(band_mode);
    let mut app = App::builder(surface)
        .config(profile.app_config())
        .text_engine(config.text_engine)
        .manual_clock()
        .renderer(factory)
        .build();
    install_theme(&mut app);
    app.add_plugin(BenchFontPlugin::with_mode(config.font_mode));
    app.add_plugin(BenchTimingPlugin::new(collector.clone()));
    (app, collector)
}

#[derive(Clone, Copy)]
struct FrameDriver {
    frame: u32,
}

#[component]
struct RectGridCanvas {
    cols: u16,
    rows: u16,
}

#[system]
fn animate_rect_grid_system(
    driver: res!(FrameDriver),
    canvases: query!(mut Canvas, RectGridCanvas),
) {
    let f = driver.frame as i32;
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let cols = i32::from(cfg.cols);
        let rows = i32::from(cfg.rows);
        let cell_w = if cols <= 4 { 24 } else { 40 };
        let cell_h = if rows <= 3 { 24 } else { 32 };
        let gap = if cols <= 4 { 4 } else { 6 };
        let pad_x = 4;

        // Row 0: opaque axis-aligned fills (fast path)
        for c in 0..cols {
            let x = pad_x + c * (cell_w + gap);
            let pulse = ((f * 5 + c * 23) & 63) as u8;
            let color = Color::rgb(
                36u8.saturating_add(pulse / 2),
                44u8.saturating_add(pulse / 2),
                74u8.saturating_add(pulse),
            );
            canvas.fill_rect(x, 0, cell_w, cell_h, color);
        }
        // Row 1: layered translucent alpha blend tiles (opa = 160)
        let y1 = cell_h + gap;
        for c in 0..cols {
            let x = pad_x + c * (cell_w + gap);
            let shift = ((f * 2 + c * 7) % 10) - 5;
            canvas.fill_rect(x, y1, cell_w, cell_h, palette::PANEL_ELEVATED);
            canvas.fill_rect(
                x + 3 + shift / 2,
                y1 + 3,
                cell_w - 6,
                cell_h - 6,
                Color::rgba(111, 130, 255, 160),
            );
            canvas.fill_rect(
                x + 6 - shift / 2,
                y1 + 6,
                cell_w - 12,
                cell_h - 12,
                Color::rgba(78, 205, 196, 160),
            );
        }
        // Row 2+: rounded rectangles with 2px crisp borders
        for r in 2..rows {
            let y = r * (cell_h + gap);
            for c in 0..cols {
                let x = pad_x + c * (cell_w + gap);
                let accent = if (c + r) % 3 == 0 {
                    palette::ACCENT_BLUE
                } else if (c + r) % 3 == 1 {
                    palette::ACCENT_CYAN
                } else {
                    palette::ACCENT_MINT
                };
                let radius = if cols <= 4 { 6 } else { 10 };
                let slide = ((f + c * 3 + r * 5) % 6) - 3;
                canvas.fill_rounded_rect(x + slide, y, cell_w, cell_h, radius, palette::PANEL);
                canvas.stroke_rect(x + slide, y, cell_w, cell_h, radius, 2, accent);
            }
        }
    }
}

/// `cap_rect_fill_blend`: calibrated opaque fill, translucent blend, and rounded border grid.
pub fn run_rect_fill_blend(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_rect_fill_blend").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let (cols, rows, pad, hdr_h) = match config.profile {
        BenchProfile::Compact => (4u16, 3u16, 6i32, 16i32),
        BenchProfile::Embedded => (7u16, 8u16, 12i32, 22i32),
        BenchProfile::Rich => (15u16, 11u16, 16i32, 26i32),
    };

    // @bench-snippet:start cap_rect_fill_blend
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(animate_rect_grid_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: 6, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: hdr_h, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if cols <= 4 { "RECT · FILL" } else { "RECT · ALPHA · BORDER" }, font_size: if cols <= 4 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("FILL", font_size: if cols <= 4 { 9 } else { 11 }, text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_end())
                }
                Canvas (grow: 1.0, width: Dimension::FULL) [RectGridCanvas { cols, rows }]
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
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let mpix_s = (dirty.avg_dirty_px / eff_s) / 1e6;
            (
                ThroughputMetric::new("fill_throughput", "MPix/s", mpix_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[component]
struct LinesCanvas {
    rays: u16,
    segments: u16,
    width: u16,
    height: u16,
}

#[system]
fn animate_lines_system(driver: res!(FrameDriver), canvases: query!(mut Canvas, LinesCanvas)) {
    let f = driver.frame as i32;
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let w = i32::from(cfg.width);
        let h = i32::from(cfg.height);
        let top_h = (h * 55) / 100;
        let cx = Fixed::from_int(w / 2);
        let cy = Fixed::from_int(top_h / 2);
        let radius = Fixed::from_int((w.min(top_h) / 2 - 6).max(12));

        // Subtle divider
        canvas.line(0, top_h, w, top_h, 1, palette::BORDER);

        // Multi-angle radial starburst
        let rays = i32::from(cfg.rays);
        for i in 0..rays {
            let deg = Fixed::from_int((i * 360 / rays + f * 3) % 360);
            let x2 = cx + Fixed::cos_deg(deg) * radius;
            let y2 = cy + Fixed::sin_deg(deg) * radius;
            let stroke = if i % 2 == 0 {
                Fixed::ONE
            } else {
                Fixed::from_ratio(5, 2)
            };
            let color = if i % 3 == 0 {
                palette::ACCENT_BLUE
            } else if i % 3 == 1 {
                palette::ACCENT_CYAN
            } else {
                palette::TEXT_MUTED
            };
            canvas.line(cx, cy, x2, y2, stroke, color);
        }

        // Dual-channel 64-segment animated oscilloscope polylines
        let segs = i32::from(cfg.segments);
        let bot_y = top_h + 6;
        let bot_h = (h - bot_y - 4).max(16);
        let mid_y = Fixed::from_int(bot_y + bot_h / 2);
        let amp = Fixed::from_int((bot_h / 2 - 4).max(4));

        for ch in 0..2 {
            let color = if ch == 0 {
                palette::ACCENT_MINT
            } else {
                palette::ACCENT_AMBER
            };
            let stroke = if ch == 0 {
                Fixed::from_ratio(3, 2)
            } else {
                Fixed::ONE
            };
            let mut prev_x = Fixed::ZERO;
            let mut prev_y = mid_y;
            for s in 0..=segs {
                let x = Fixed::from_ratio(s * w, segs);
                let phase =
                    Fixed::from_int((s * 18 + f * (if ch == 0 { 9 } else { 13 }) + ch * 75) % 360);
                let phase2 = Fixed::from_int((s * 31 + f * 5) % 360);
                let y = mid_y
                    + (Fixed::sin_deg(phase) * Fixed::from_ratio(7, 10)
                        + Fixed::cos_deg(phase2) * Fixed::from_ratio(3, 10))
                        * amp;
                if s > 0 {
                    canvas.line(prev_x, prev_y, x, y, stroke, color);
                }
                prev_x = x;
                prev_y = y;
            }
        }
    }
}

/// `cap_lines_polylines`: radial starburst vectors + dual 64-segment dynamic oscilloscope polylines.
pub fn run_lines_polylines(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_lines_polylines").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let pad = if config.profile == BenchProfile::Compact {
        6
    } else {
        12
    };
    let hdr_h = if config.profile == BenchProfile::Compact {
        16
    } else {
        22
    };
    let cw = config.profile.width().saturating_sub((pad * 2) as u16);
    let ch = config
        .profile
        .height()
        .saturating_sub((pad * 2 + hdr_h + 6) as u16);
    let rays: u16 = match config.profile {
        BenchProfile::Compact => 24,
        BenchProfile::Embedded => 40,
        BenchProfile::Rich => 56,
    };
    let segments: u16 = 64;
    let total_lines = f64::from(rays) + f64::from(segments) * 2.0 + 1.0;

    // @bench-snippet:start cap_lines_polylines
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(animate_lines_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: 6, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: hdr_h, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if rays <= 24 { "LINES · WAVE" } else { "LINES · POLYLINES" }, font_size: if rays <= 24 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("AA", font_size: if rays <= 24 { 9 } else { 11 }, text_color: ColorToken::Secondary, paragraph: ParagraphStyle::label_end())
                }
                Canvas (grow: 1.0, width: Dimension::FULL, bg_color: palette::PANEL, border_radius: 8) [
                    LinesCanvas { rays, segments, width: cw, height: ch }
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
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_lines_s = (total_lines / eff_s) / 1e3;
            (
                ThroughputMetric::new("lines_per_sec", "kLines/s", k_lines_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[component]
struct ArcsCanvas {
    rings: u16,
    width: u16,
    height: u16,
}

#[system]
fn animate_arcs_system(driver: res!(FrameDriver), canvases: query!(mut Canvas, ArcsCanvas)) {
    let f = driver.frame as i32;
    for (mut canvas, cfg) in canvases {
        canvas.clear();
        let w = i32::from(cfg.width);
        let h = i32::from(cfg.height);
        let cx = Fixed::from_int(w / 2);
        let cy = Fixed::from_int(h / 2);
        let max_r = (w.min(h) / 2 - 6).max(16);
        let rings = i32::from(cfg.rings);
        let colors = [
            palette::ACCENT_BLUE,
            palette::ACCENT_CYAN,
            palette::ACCENT_MINT,
            palette::ACCENT_AMBER,
            palette::ACCENT_VIOLET,
            palette::ACCENT_CORAL,
        ];

        for i in 0..rings {
            let r = Fixed::from_int(max_r - i * ((max_r - 8) / rings.max(1)));
            let stroke = Fixed::from_int((2 + (i % 4) * 3).min(if w < 140 { 5 } else { 12 }));
            // Background track circle
            canvas.stroke_circle(cx, cy, r, Fixed::ONE, palette::GRID_SUBTLE);
            let start = Fixed::from_int((f * (4 + i) + i * 35) % 360);
            let sweep = Fixed::from_int(110 + ((f * 3 + i * 29) % 190));
            canvas.arc(
                cx,
                cy,
                r,
                start,
                start + sweep,
                stroke,
                colors[(i as usize) % colors.len()],
            );
        }
    }
}

/// `cap_arcs_circles`: concentric multi-stroke analytic arcs & track rings sweeping smoothly.
pub fn run_arcs_circles(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_arcs_circles").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let pad = if config.profile == BenchProfile::Compact {
        6
    } else {
        12
    };
    let hdr_h = if config.profile == BenchProfile::Compact {
        16
    } else {
        22
    };
    let cw = config.profile.width().saturating_sub((pad * 2) as u16);
    let ch = config
        .profile
        .height()
        .saturating_sub((pad * 2 + hdr_h + 6) as u16);
    let rings: u16 = match config.profile {
        BenchProfile::Compact => 6,
        BenchProfile::Embedded => 10,
        BenchProfile::Rich => 14,
    };

    // @bench-snippet:start cap_arcs_circles
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(animate_arcs_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: 6, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: hdr_h, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if rings <= 6 { "ARCS" } else { "ARCS · RINGS" }, font_size: if rings <= 6 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("ANALYTIC", font_size: if rings <= 6 { 9 } else { 11 }, text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_end())
                }
                Canvas (grow: 1.0, width: Dimension::FULL, bg_color: palette::PANEL, border_radius: 8) [
                    ArcsCanvas { rings, width: cw, height: ch }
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
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_arcs_s = (f64::from(rings) * 2.0 / eff_s) / 1e3;
            let ns_per_px = timing.avg_ns / dirty.avg_dirty_px.max(1.0);
            (
                ThroughputMetric::new("arcs_per_sec", "kArcs/s", k_arcs_s),
                vec![ThroughputMetric::new("ns_per_dirty_px", "ns/px", ns_per_px)],
            )
        },
    )
}

#[component]
#[derive(Clone, Copy)]
pub(crate) struct VectorGlyphMatrix {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) phase: u32,
}

#[view(component = VectorGlyphMatrix, name = "VectorGlyphMatrix", priority = 60)]
fn render_vector_matrix(state: component!(), paint: paint!()) {
    let rect = paint.rect();
    let cols = i32::from(state.cols).max(1);
    let rows = i32::from(state.rows).max(1);
    let cell_w = rect.w / Fixed::from_int(cols);
    let cell_h = rect.h / Fixed::from_int(rows);
    let scale = (cell_w.min(cell_h) / Fixed::from_int(28)).max(Fixed::from_ratio(1, 2));
    let paths = [
        &PATH_STAR,
        &PATH_ORBIT_RIBBON,
        &PATH_HEX_BADGE,
        &PATH_WAVE_CREST,
    ];
    let colors = [
        palette::ACCENT_BLUE,
        palette::ACCENT_CYAN,
        palette::ACCENT_MINT,
        palette::ACCENT_VIOLET,
    ];

    let phase = state.phase as i32;
    for r in 0..rows {
        for c in 0..cols {
            let idx = (r * cols + c) as usize;
            let cx = rect.x + cell_w * Fixed::from_int(c) + cell_w / 2;
            let cy = rect.y + cell_h * Fixed::from_int(r) + cell_h / 2;
            let deg = Fixed::from_int((phase * 6 + (idx as i32) * 19) % 360);
            let ox = Fixed::cos_deg(deg) * Fixed::from_int(2);
            let oy = Fixed::sin_deg(deg) * Fixed::from_int(2);

            let local = Transform::translate(cx + ox, cy + oy)
                .compose(&Transform::scale(scale, scale))
                .compose(&Transform::translate(
                    Fixed::from_int(-12),
                    Fixed::from_int(-12),
                ));
            let xform = paint.transform().compose(&local);
            let paint_fill = Paint::Color(colors[idx % colors.len()]);
            paint.draw(&DrawCommand::FillPath {
                path: paths[idx % paths.len()],
                transform: xform,
                paint: &paint_fill,
                fill_rule: if idx.is_multiple_of(2) {
                    FillRule::NonZero
                } else {
                    FillRule::EvenOdd
                },
                opa: 215,
            });
            let stroke_paint = Paint::Color(palette::TEXT_PRIMARY);
            paint.draw(&DrawCommand::StrokePath {
                path: paths[idx % paths.len()],
                transform: xform,
                paint: &stroke_paint,
                width: Fixed::ONE,
                opa: 180,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                miter_limit: Fixed::from_int(4),
                dash: &[],
            });
        }
    }
}

#[system]
fn step_vector_matrix_system(driver: res!(FrameDriver), items: query!(mut VectorGlyphMatrix)) {
    for mut m in items {
        m.phase = driver.frame;
    }
}

/// `cap_vector_paths`: compile-time `path!` Bezier & polygon AET rasterization array.
pub fn run_vector_paths(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_vector_paths").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let (cols, rows, pad, hdr_h) = match config.profile {
        BenchProfile::Compact => (4u16, 3u16, 6i32, 16i32),
        BenchProfile::Embedded => (6u16, 5u16, 12i32, 22i32),
        BenchProfile::Rich => (10u16, 6u16, 16i32, 26i32),
    };
    let path_count = f64::from(cols) * f64::from(rows) * 2.0; // FillPath + StrokePath each

    // @bench-snippet:start cap_vector_paths
    app.with_widget(render_vector_matrix::view());
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(step_vector_matrix_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: 6, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: hdr_h, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if cols <= 4 { "PATHS · AET" } else { "VECTOR PATHS · AET" }, font_size: if cols <= 4 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("BEZIER", font_size: if cols <= 4 { 9 } else { 11 }, text_color: ColorToken::Tertiary, paragraph: ParagraphStyle::label_end())
                }
                View (grow: 1.0, width: Dimension::FULL, bg_color: palette::PANEL, border_radius: 8) [
                    VectorGlyphMatrix { cols, rows, phase: 0 }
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
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_paths_s = (path_count / eff_s) / 1e3;
            (
                ThroughputMetric::new("paths_per_sec", "kPaths/s", k_paths_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[component]
struct BlitSlide(u8);

#[system]
fn slide_sprites_system(
    driver: res!(FrameDriver),
    sprites: query!(Entity, mut WidgetTransform, BlitSlide),
    commands: commands!(),
) {
    let f = driver.frame as i32;
    for (entity, mut xf, tag) in sprites {
        let dir = if tag.0 % 2 == 0 { 1 } else { -1 };
        let dx = Fixed::from_int((((f * 2 + i32::from(tag.0) * 5) % 16) - 8) * dir);
        let dy = Fixed::from_int((((f + i32::from(tag.0) * 3) % 8) - 4) * dir);
        xf.0 = Transform::translate(dx, dy);
        commands.insert(entity, Dirty);
    }
}

#[component]
struct RepalettedEmblem {
    source: Handle<mirui::render::texture::Texture<'static>>,
}

static ALT_I4_PALETTE: [u8; 64] = [
    0, 0, 0, 0, 20, 28, 32, 255, 30, 44, 52, 255, 46, 68, 78, 255, 64, 102, 114, 255, 78, 148, 152,
    255, 78, 184, 176, 255, 78, 205, 196, 255, 112, 224, 214, 255, 160, 238, 230, 255, 244, 179,
    80, 255, 255, 204, 112, 255, 165, 138, 245, 255, 255, 106, 90, 255, 214, 226, 228, 255, 245,
    250, 250, 255,
];

#[view(component = RepalettedEmblem, name = "RepalettedEmblem", priority = 60)]
fn render_repaletted_emblem(state: component!(), paint: paint!()) {
    let palette = IndexedPalette::from_rgba_bytes(&ALT_I4_PALETTE).expect("palette");
    let repaletted = state.source.repaletted(palette).expect("repalette i4");
    let rect = paint.rect();
    paint.draw(&DrawCommand::Blit {
        pos: Point {
            x: rect.x,
            y: rect.y,
        },
        size: Point {
            x: rect.w,
            y: rect.h,
        },
        transform: paint.transform(),
        quad: None,
        texture: &repaletted,
        src_rect: None,
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    });
}

/// `cap_image_blit`: RGB565 fast blit, RGBA8888 alpha sprites, NineSlice bezel, Repeat tiling,
/// and zero-copy `I4` indexed `Texture::repaletted` emblem.
pub fn run_image_blit(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_image_blit").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let tex = BenchTextures::load();

    let compact = config.profile == BenchProfile::Compact;
    let pad = if compact { 4 } else { 12 };
    let hdr_h = if compact { 14 } else { 22 };
    let repeat_count = match config.profile {
        BenchProfile::Compact => 1usize,
        BenchProfile::Embedded => 2usize,
        BenchProfile::Rich => 5usize,
    };

    // @bench-snippet:start cap_image_blit
    app.with_widget(render_repaletted_emblem::view());
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(slide_sprites_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    let radar = tex.radar_rgb565.clone();
    let orb = tex.orb_rgba8888.clone();
    let bezel = tex.bezel_9slice.clone();
    let emblem = tex.emblem_i4.clone();
    let repalette_src = tex.emblem_i4.clone();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: if compact { 4 } else { 8 }, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: hdr_h, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if compact { "BLIT · I4" } else { "BLIT · 9SLICE · I4" }, font_size: if compact { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("1:1", font_size: if compact { 9 } else { 11 }, text_color: ColorToken::Success, paragraph: ParagraphStyle::label_end())
                }
                // Row 1: Opaque RGB565 fast-blit radar tiles + RGBA8888 alpha orbs
                Row (width: Dimension::FULL, height: if compact { 48 } else { 76 }, gap: if compact { 4 } else { 10 }, align: AlignItems::Center, justify: JustifyContent::SpaceAround) {
                    walk 0..repeat_count with i {
                        Image (src: radar.clone(), width: if compact { 42 } else { 64 }, height: if compact { 42 } else { 64 }) [
                            WidgetTransform(Transform::IDENTITY),
                            BlitSlide(i as u8),
                        ]
                        Image (src: orb.clone(), width: if compact { 36 } else { 48 }, height: if compact { 36 } else { 48 }) [
                            WidgetTransform(Transform::IDENTITY),
                            BlitSlide((i + 1) as u8),
                        ]
                    }
                }
                // Row 2: NineSlice chamfered bezel + I4 original & zero-copy repaletted emblems
                Row (width: Dimension::FULL, grow: 1.0, gap: if compact { 4 } else { 10 }, align: AlignItems::Center) {
                    Image (
                        src: bezel.clone(),
                        grow: 1.0,
                        height: if compact { 36 } else { 64 },
                        mode: ImageMode::NineSlice(NineSlice::px(7))
                    ) [WidgetTransform(Transform::IDENTITY), BlitSlide(2)]
                    Image (src: emblem.clone(), width: 32, height: 32) [
                        WidgetTransform(Transform::IDENTITY),
                        BlitSlide(3),
                    ]
                    View (width: 32, height: 32) [
                        RepalettedEmblem { source: repalette_src.clone() },
                        WidgetTransform(Transform::IDENTITY),
                        BlitSlide(4),
                    ]
                }
                // Row 3 (Embedded/Rich): ImageMode::Repeat tiled strip
                walk 0..(if compact { 0usize } else { 1usize }) with _row {
                    Image (
                        src: emblem.clone(),
                        width: Dimension::FULL,
                        height: 64,
                        mode: ImageMode::repeat()
                    ) [WidgetTransform(Transform::IDENTITY), BlitSlide(5)]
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
        |app, frame| {
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let mpix_s = (dirty.avg_dirty_px / eff_s) / 1e6;
            (
                ThroughputMetric::new("blit_throughput", "MPix/s", mpix_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[component]
struct SpinSprite {
    index: u8,
    size: i32,
}

#[system]
fn spin_sprites_system(
    driver: res!(FrameDriver),
    sprites: query!(Entity, mut WidgetTransform, SpinSprite),
    commands: commands!(),
) {
    let f = driver.frame as i32;
    for (entity, mut xf, sp) in sprites {
        let deg = Fixed::from_int((f * 9 + i32::from(sp.index) * 47) % 360);
        // Smooth non-integer scale oscillation in 0.65x .. 1.45x using fixed-point sine.
        let s_wave = Fixed::sin_deg(Fixed::from_int((f * 6 + i32::from(sp.index) * 60) % 360));
        let scale = Fixed::from_ratio(105, 100) + s_wave * Fixed::from_ratio(40, 100);
        let _ = sp.size;
        xf.0 = Transform::rotate_deg(deg).compose(&Transform::scale(scale, scale));
        commands.insert(entity, Dirty);
    }
}

/// `cap_image_rotate_scale`: continuous 360 deg 2D rotation + non-integer scaling (`0.65x..1.45x`).
pub fn run_image_rotate_scale(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_image_rotate_scale").expect("spec");
    let (mut app, collector) = build_bench_app(config);
    let tex = BenchTextures::load();
    let (cols, rows, sprite_sz, pad, hdr_h) = match config.profile {
        BenchProfile::Compact => (2usize, 2usize, 36i32, 6i32, 14i32),
        BenchProfile::Embedded => (3usize, 3usize, 56i32, 12i32, 22i32),
        BenchProfile::Rich => (6usize, 3usize, 64i32, 16i32, 26i32),
    };

    // @bench-snippet:start cap_image_rotate_scale
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(spin_sprites_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: 6, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: hdr_h, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if cols <= 2 { "2D XFORM" } else { "2D ROTATE · SCALE" }, font_size: if cols <= 2 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text ("0.65-1.45x", font_size: if cols <= 2 { 8 } else { 11 }, text_color: ColorToken::Primary, paragraph: ParagraphStyle::label_end())
                }
                Column (grow: 1.0, width: Dimension::FULL, justify: JustifyContent::SpaceAround, align: AlignItems::Center, bg_color: palette::PANEL, border_radius: 8) {
                    walk 0..rows with r {
                        Row (width: Dimension::FULL, justify: JustifyContent::SpaceAround, align: AlignItems::Center) {
                            walk 0..cols with c {
                                Image (
                                    src: if (r * cols + c).is_multiple_of(2) {
                                        tex.radar_rgb565.clone()
                                    } else {
                                        tex.orb_rgba8888.clone()
                                    },
                                    width: sprite_sz,
                                    height: sprite_sz
                                ) [
                                    WidgetTransform(Transform::IDENTITY),
                                    SpinSprite { index: (r * cols + c) as u8, size: sprite_sz },
                                ]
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
        |app, frame| {
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let mpix_s = (dirty.avg_dirty_px / eff_s) / 1e6;
            (
                ThroughputMetric::new("xform_throughput", "MPix/s", mpix_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}

#[cfg(feature = "tier-projective")]
#[component]
struct Card3D {
    index: u8,
    width: i32,
    height: i32,
}

#[cfg(feature = "tier-projective")]
#[system]
fn flip_3d_cards_system(
    driver: res!(FrameDriver),
    cards: query!(Entity, mut WidgetTransform3D, Card3D),
    commands: commands!(),
) {
    let f = driver.frame as i32;
    for (entity, mut xf, card) in cards {
        let deg_y = Fixed::from_int(((f * 5 + i32::from(card.index) * 35) % 90) - 45);
        let deg_x = Fixed::from_int(((f * 3 + i32::from(card.index) * 20) % 40) - 20);
        let _ = (card.width, card.height);
        let perspective = Fixed::from_int(420);
        xf.0 = Transform3D::rotate_y_perspective(deg_y, perspective)
            .compose(&Transform3D::rotate_x_perspective(deg_x, perspective));
        commands.insert(entity, Dirty);
    }
}

/// `cap_transform_3d`: perspective-projected textured panels via `WidgetTransform3D`.
#[cfg(feature = "tier-projective")]
pub fn run_transform_3d(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("cap_transform_3d").expect("spec");
    let surface = BenchSurface::wrap(
        mirui::surface::framebuf::FramebufSurface::builder(
            config.profile.width(),
            config.profile.height(),
            (|_, _| {}) as crate::surface::NoopBenchFlush,
        )
        .format(config.profile.format())
        .headless(true)
        .build(),
        true,
    );
    let collector = PhaseCollector::new();
    let mut app = App::builder(surface)
        .config(config.profile.app_config())
        .renderer(BenchRendererFactory::projective(config.accelerator).with_quality(config.quality))
        .manual_clock()
        .build();
    install_theme(&mut app);
    app.add_plugin(BenchFontPlugin::with_mode(config.font_mode));
    app.add_plugin(BenchTimingPlugin::new(collector.clone()));

    let tex = BenchTextures::load();
    let (count, card_w, card_h, pad) = match config.profile {
        BenchProfile::Compact => (2usize, 48i32, 64i32, 6i32),
        BenchProfile::Embedded => (3usize, 92i32, 148i32, 14i32),
        BenchProfile::Rich => (4usize, 150i32, 240i32, 20i32),
    };

    // @bench-snippet:start cap_transform_3d
    app.add_resource(FrameDriver { frame: 0 });
    app.add_system(flip_3d_cards_system::system());
    let root = app.spawn_root().bg_color(palette::BG_DEEP).id();
    app.compose(root, move |cx| {
        ui! {
            Column (grow: 1.0, padding: Padding::px(pad), gap: 10, bg_color: palette::BG_DEEP) {
                Row (width: Dimension::FULL, height: 22, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text (if count <= 2 { "3D QUAD" } else { "3D PERSPECTIVE · QUAD" }, font_size: if count <= 2 { 9 } else { 13 }, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label_start())
                    Text (if count <= 2 { "3D" } else { "PROJECTIVE" }, font_size: if count <= 2 { 8 } else { 11 }, text_color: ColorToken::Tertiary, paragraph: ParagraphStyle::label_end())
                }
                Row (grow: 1.0, width: Dimension::FULL, justify: JustifyContent::SpaceAround, align: AlignItems::Center) {
                    walk 0..count with i {
                        Column (
                            width: card_w,
                            height: card_h,
                            padding: 8,
                            gap: 8,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            bg_color: palette::PANEL_ELEVATED,
                            border_radius: 10,
                            border_width: 1,
                            border_color: palette::ACCENT_BLUE
                        ) [
                            WidgetTransform3D(Transform3D::IDENTITY),
                            Card3D { index: i as u8, width: card_w, height: card_h },
                        ] {
                            Image (src: tex.radar_rgb565.clone(), width: (card_w - 20).max(24), height: (card_w - 20).max(24))
                            walk 0..(if count > 2 { 1usize } else { 0usize }) with _lbl {
                                Text ("NODE 3D", font_size: 11, text_color: ColorToken::OnSurface, paragraph: ParagraphStyle::label())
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
        |app, frame| {
            app.add_resource(FrameDriver { frame });
        },
        |timing, dirty| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let mpix_s = (dirty.avg_dirty_px / eff_s) / 1e6;
            (
                ThroughputMetric::new("proj_throughput", "MPix/s", mpix_s),
                vec![ThroughputMetric::new("dirty_px", "px", dirty.avg_dirty_px)],
            )
        },
    )
}
