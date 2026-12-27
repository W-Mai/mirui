use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mirui::anim::{Presence, Transition, ease};
use mirui::ecs::World;
use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
use mirui::prelude::backend::{
    ActiveFlush, BandAccess, BandBuffer, PixelTransport, PresentError, PresentTimings,
    SwBandRendererFactory, TransferFrame,
};
use mirui::prelude::*;
use mirui::render::canvas::Paint;
use mirui::render::font::Font;
use mirui::render::path::Path;
use mirui::render::raster::FillRule;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::render::{
    BandRendererMaker, DrawCommand, DrawRequest, PosedGlyphs, PreparedDraw, RenderEngine,
    RenderError, RenderFeature, RenderRoute, Renderer, RendererFactory, SwBandRenderer, SwQuality,
    SwRasterizer, SwRenderer, present_band_frame,
};
use mirui::surface::band::BandSurface;
use mirui::surface::framebuf::FramebufSurface;
use mirui::surface::{
    BackbufferPersistence, DisplayInfo, HostCapabilities, InputEvent, RedrawStrategy, Surface,
};
use mirui::text::{FlowPoint, PositionedGlyph, TextPath};
use mirui::types::{Color, Fixed, PhysicalRect, Point, Rect, Transform, Viewport};
use mirui::ui::Hidden;
use mirui::ui::paint_phase::{PaintPhaseHost, PaintPhaseHosts};
use mirui::ui::property::{apply_to_world, prop};
use mirui::ui::widgets::{BackgroundBlur, Text, WidgetTransform};
use mirui_macros::compose_backend;
use mirui_test_support::alloc_track::tracked_allocations;
use textflow::placement::GlyphFrame;

/// Virtual panel GRAM receiving either tightly packed band strips or
/// full-frame dirty region transfers, with zero per-frame allocations.
#[derive(Clone)]
struct VirtualDisplay {
    width: u16,
    height: u16,
    format: ColorFormat,
    pixels: Vec<u8>,
}

impl VirtualDisplay {
    fn new(width: u16, height: u16, format: ColorFormat) -> Self {
        let len = usize::from(width) * usize::from(height) * format.bytes_per_pixel();
        Self {
            width,
            height,
            format,
            pixels: vec![0u8; len],
        }
    }

    fn apply_packed_strip(&mut self, bytes: &[u8], area: PhysicalRect) {
        assert!(area.right() <= self.width && area.bottom() <= self.height);
        let bpp = self.format.bytes_per_pixel();
        let row_bytes = usize::from(area.width()) * bpp;
        let expected_len = row_bytes * usize::from(area.height());
        assert_eq!(
            bytes.len(),
            expected_len,
            "strip slice must be tightly packed"
        );
        let dst_stride = usize::from(self.width) * bpp;
        let dst_x = usize::from(area.x()) * bpp;
        for row in 0..usize::from(area.height()) {
            let src_start = row * row_bytes;
            let dst_start = (usize::from(area.y()) + row) * dst_stride + dst_x;
            self.pixels[dst_start..dst_start + row_bytes]
                .copy_from_slice(&bytes[src_start..src_start + row_bytes]);
        }
    }

    fn apply_transfer_frame(&mut self, buf: &[u8], frame: TransferFrame<'_>) {
        assert_eq!(frame.format, self.format);
        assert!(!frame.regions.is_empty());
        let bpp = self.format.bytes_per_pixel();
        let dst_stride = usize::from(self.width) * bpp;
        for &rect in frame.regions {
            assert!(!rect.is_empty());
            assert!(rect.right() <= self.width && rect.bottom() <= self.height);
            let dst_x = usize::from(rect.x()) * bpp;
            for (row_idx, src_range) in frame.row_ranges(rect).enumerate() {
                let dst_start = (usize::from(rect.y()) + row_idx) * dst_stride + dst_x;
                let row_len = src_range.end - src_range.start;
                self.pixels[dst_start..dst_start + row_len].copy_from_slice(&buf[src_range]);
            }
        }
    }
}

/// Custom DMA buffer wrapper that deliberately does NOT implement `AsRef<[u8]>`
/// or `AsMut<[u8]>`, verifying `PixelTransport`'s built-in slice projection.
struct DmaBuf {
    bytes: Vec<u8>,
}

impl DmaBuf {
    fn new(len: usize) -> Self {
        Self {
            bytes: vec![0u8; len],
        }
    }
}

struct PendingDma {
    buf: DmaBuf,
    fail_wait: Option<RenderError>,
}

struct MockDmaTransport {
    display: VirtualDisplay,
    start_calls: usize,
    wait_calls: usize,
    last_regions: [PhysicalRect; 16],
    last_region_len: usize,
    done_flag: Rc<Cell<bool>>,
    fail_start: Rc<Cell<Option<RenderError>>>,
    fail_wait: Rc<Cell<Option<RenderError>>>,
}

impl MockDmaTransport {
    fn new(width: u16, height: u16, format: ColorFormat) -> Self {
        Self {
            display: VirtualDisplay::new(width, height, format),
            start_calls: 0,
            wait_calls: 0,
            last_regions: [PhysicalRect::EMPTY; 16],
            last_region_len: 0,
            done_flag: Rc::new(Cell::new(false)),
            fail_start: Rc::new(Cell::new(None)),
            fail_wait: Rc::new(Cell::new(None)),
        }
    }

    fn pixels(&self) -> &[u8] {
        &self.display.pixels
    }

    fn last_regions(&self) -> &[PhysicalRect] {
        &self.last_regions[..self.last_region_len]
    }
}

impl PixelTransport<DmaBuf> for MockDmaTransport {
    type Transfer = PendingDma;

    fn buffer_slice(buf: &DmaBuf) -> &[u8] {
        &buf.bytes
    }

    fn buffer_slice_mut(buf: &mut DmaBuf) -> &mut [u8] {
        &mut buf.bytes
    }

    fn start(
        &mut self,
        buf: DmaBuf,
        frame: TransferFrame<'_>,
    ) -> Result<Self::Transfer, (DmaBuf, RenderError)> {
        self.start_calls += 1;
        if let Some(err) = self.fail_start.take() {
            return Err((buf, err));
        }
        let len = frame.regions.len().min(self.last_regions.len());
        self.last_regions[..len].copy_from_slice(&frame.regions[..len]);
        self.last_region_len = len;
        self.display.apply_transfer_frame(&buf.bytes, frame);
        Ok(PendingDma {
            buf,
            fail_wait: self.fail_wait.take(),
        })
    }

    fn wait(&mut self, transfer: Self::Transfer) -> Result<DmaBuf, (DmaBuf, RenderError)> {
        self.wait_calls += 1;
        if let Some(err) = transfer.fail_wait {
            return Err((transfer.buf, err));
        }
        Ok(transfer.buf)
    }

    fn is_done(&self, _transfer: &Self::Transfer) -> bool {
        self.done_flag.get()
    }
}

/// Custom widget rendering the AET 255-LSB slope counterexample path and a
/// rotated `PosedGlyphRun` that crosses band boundaries.
#[mirui::component]
struct BandEdgeProbe;

#[mirui::view(component = BandEdgeProbe, priority = 65)]
fn paint_band_edge_probe(paint: paint!()) {
    let rect = paint.rect();
    // Slope (0,0) -> (257/256, 3) is the exact AET edge-stepping counterexample.
    let mut counter_path = Path::new();
    counter_path
        .move_to(Point {
            x: rect.x + Fixed::from_int(2),
            y: rect.y + Fixed::from_int(2),
        })
        .line_to(Point {
            x: rect.x + Fixed::from_int(2) + Fixed::from_bits(257),
            y: rect.y + Fixed::from_int(5),
        })
        .line_to(Point {
            x: rect.x + Fixed::from_int(22),
            y: rect.y + Fixed::from_int(17),
        })
        .line_to(Point {
            x: rect.x + Fixed::from_int(20),
            y: rect.y + Fixed::from_int(3),
        })
        .close();
    let fill_paint = Paint::Color(Color::rgba(235, 95, 130, 220));
    paint.draw(&DrawCommand::FillPath {
        path: &counter_path,
        transform: Transform::IDENTITY,
        paint: &fill_paint,
        opa: 255,
        fill_rule: FillRule::NonZero,
    });

    // Cross-band rotated PosedGlyphRun.
    let font = Font::default();
    let glyphs = [
        PositionedGlyph::new(font.map_char('M').unwrap(), FlowPoint { x: 0, y: 7 << 8 }),
        PositionedGlyph::new(
            font.map_char('g').unwrap(),
            FlowPoint {
                x: 8 << 8,
                y: 7 << 8,
            },
        ),
    ];
    let frames = [
        GlyphFrame {
            local_origin: FlowPoint {
                x: 10 << 8,
                y: 6 << 8,
            },
            unit_tangent: FlowPoint { x: 181, y: 181 },
        },
        GlyphFrame {
            local_origin: FlowPoint {
                x: 20 << 8,
                y: 10 << 8,
            },
            unit_tangent: FlowPoint { x: 0, y: 1 << 8 },
        },
    ];
    if let Some(posed) = PosedGlyphs::new(&glyphs, &frames) {
        paint.draw(&DrawCommand::PosedGlyphRun {
            pos: Point {
                x: rect.x + Fixed::from_int(4),
                y: rect.y + Fixed::from_int(4),
            },
            glyphs: posed,
            font: &font,
            transform: Transform::IDENTITY,
            color: Color::rgb(250, 220, 110),
            style: mirui::render::GlyphStyle::PLAIN,
            opa: 240,
        });
    }
}

fn build_rich_scene<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> (Entity, Entity) {
    app.with_widget(paint_band_edge_probe::view());
    let curve_path = {
        let mut p = Path::new();
        p.move_to(Point::new(2, 12))
            .quad_to(Point::new(20, 2), Point::new(40, 12));
        app.paths().insert(p).unwrap()
    };
    let root = app
        .spawn_root()
        .bg_color(Color::rgb(16, 20, 28))
        .direction(FlexDirection::Column)
        .id();
    let rot = Transform::translate(Fixed::from_int(26), Fixed::from_int(22))
        .compose(&Transform::rotate_deg(Fixed::from_int(17)))
        .compose(&Transform::translate(
            Fixed::from_int(-26),
            Fixed::from_int(-22),
        ));
    app.compose(root, |cx| {
        ui! {
            Column (grow: 1.0) {
                Row (height: 24, gap: 4, padding: Padding::px(2)) {
                    View (
                        id: "badge",
                        width: 28,
                        height: 18,
                        bg_color: Color::rgba(45, 130, 225, 220),
                        border_radius: 5,
                        border_width: 2,
                        border_color: Color::rgb(240, 244, 255)
                    ) {
                        Text (
                            "Hi",
                            id: "label",
                            font_size: 8,
                            text_color: Color::rgb(255, 255, 255)
                        )
                    }
                    // Analytic circle border (w == h == 2 * radius).
                    View (
                        width: 18,
                        height: 18,
                        border_radius: 9,
                        border_width: 2,
                        border_color: Color::rgb(90, 230, 165)
                    )
                    View (
                        width: 16,
                        height: 14,
                        bg_color: Color::rgba(220, 90, 60, 200),
                        border_radius: 3
                    ) [
                        WidgetTransform(rot),
                    ]
                }
                View (width: 56, height: 22) [
                    BandEdgeProbe,
                ]
                Text (
                    "Arc",
                    width: 48,
                    height: 16,
                    font_size: 8,
                    text_color: Color::rgb(175, 235, 255)
                ) [
                    TextPath::new(curve_path),
                ]
                Column (
                    id: "scroller",
                    width: 60,
                    height: 20,
                    clip_children: true,
                    bg_color: Color::rgb(24, 28, 40)
                ) [
                    ScrollOffset::default(),
                    ScrollConfig::default(),
                ] {
                    View (height: 12, shrink: 0.0, bg_color: Color::rgb(80, 160, 90)) {
                        Text ("Row 0", font_size: 8, text_color: Color::rgb(255, 255, 255))
                    }
                    View (height: 12, shrink: 0.0, bg_color: Color::rgb(170, 90, 140)) {
                        Text ("Row 1", font_size: 8, text_color: Color::rgb(255, 255, 255))
                    }
                    View (height: 12, shrink: 0.0, bg_color: Color::rgb(90, 120, 200)) {
                        Text ("Row 2", font_size: 8, text_color: Color::rgb(255, 255, 255))
                    }
                }
            }
        };
    });
    let scroller = app.find_by_id("scroller").unwrap();
    let label = app.find_by_id("label").unwrap();
    (scroller, label)
}

fn run_reference_full_scene(
    w: u16,
    h: u16,
    format: ColorFormat,
    scale: Fixed,
    quality: SwQuality,
    scroll_steps: &[i32],
) -> Vec<Vec<u8>> {
    let surface = FramebufSurface::builder(w, h, |_, _| {})
        .format(format)
        .scale(scale)
        .build();
    let mut app = App::builder(surface)
        .manual_clock()
        .sw_quality(quality)
        .affine()
        .build();
    let (scroller, label) = build_rich_scene(&mut app);
    let mut frames = Vec::new();
    app.render().unwrap();
    frames.push(app.backend.pixels().to_vec());
    for (idx, &dy) in scroll_steps.iter().enumerate() {
        app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(dy);
        app.world.invalidate_visual(scroller);
        app.world
            .get_mut::<Text>(label)
            .unwrap()
            .set_content(if idx % 2 == 0 { "Go" } else { "Ok" });
        app.render_dirty().unwrap();
        frames.push(app.backend.pixels().to_vec());
    }
    frames
}

fn assert_pixels_eq(
    actual: &[u8],
    expected: &[u8],
    w: u16,
    h: u16,
    format: ColorFormat,
    context: &str,
) {
    if actual == expected {
        return;
    }
    let bpp = format.bytes_per_pixel();
    assert_eq!(actual.len(), expected.len(), "{context}: length mismatch");
    let mut diffs = Vec::new();
    let mut total = 0usize;
    for y in 0..usize::from(h) {
        for x in 0..usize::from(w) {
            let off = (y * usize::from(w) + x) * bpp;
            let a = &actual[off..off + bpp];
            let e = &expected[off..off + bpp];
            if a != e {
                total += 1;
                if diffs.len() < 8 {
                    diffs.push(format!("({x},{y}): actual={a:?} expected={e:?}"));
                }
            }
        }
    }
    panic!(
        "{context}: {total} differing pixels, first diffs: {}",
        diffs.join(", ")
    );
}

#[test]
fn band_surfaces_match_full_framebuffer_zero_lsb_across_formats_qualities_and_caps() {
    let (w, h) = (64u16, 84u16);
    let scroll_steps = [5, 11];

    let matrix: &[(ColorFormat, Fixed, SwQuality, &[usize])] = &[
        (
            ColorFormat::RGBA8888,
            Fixed::ONE,
            SwQuality::STANDARD,
            &[
                1,
                37,
                usize::from(w) * 8,
                usize::from(w) * 16,
                usize::from(w) * usize::from(h),
            ],
        ),
        (
            ColorFormat::RGB565Swapped,
            Fixed::ONE,
            SwQuality::CRISP,
            &[
                1,
                37,
                usize::from(w) * 8,
                usize::from(w) * 16,
                usize::from(w) * usize::from(h),
            ],
        ),
        (
            ColorFormat::RGBA8888,
            Fixed::from_ratio(3, 2),
            SwQuality::STANDARD,
            &[37, usize::from(w) * 8],
        ),
        (
            ColorFormat::RGB565Swapped,
            Fixed::from_ratio(3, 2),
            SwQuality::CRISP,
            &[37, usize::from(w) * 16],
        ),
    ];

    for &(format, scale, quality, caps) in matrix {
        let reference = run_reference_full_scene(w, h, format, scale, quality, &scroll_steps);
        let bpp = format.bytes_per_pixel();

        for &cap_pixels in caps {
            let buf_bytes = cap_pixels * bpp;

            // 1. BandSurface::single
            {
                let stitched = Rc::new(RefCell::new(VirtualDisplay::new(w, h, format)));
                let stitched_cb = stitched.clone();
                let mut strip_storage = vec![0u8; buf_bytes];
                let surface = BandSurface::single(
                    &mut strip_storage[..],
                    w,
                    h,
                    format,
                    move |bytes, area| {
                        stitched_cb.borrow_mut().apply_packed_strip(bytes, area);
                    },
                )
                .scale(scale)
                .build()
                .unwrap();
                let mut app = App::builder(surface)
                    .manual_clock()
                    .sw_quality(quality)
                    .affine()
                    .build();
                let (scroller, label) = build_rich_scene(&mut app);
                app.render().unwrap();
                assert_pixels_eq(
                    &stitched.borrow().pixels,
                    &reference[0],
                    w,
                    h,
                    format,
                    &format!(
                        "BandSurface::single initial format={format:?} scale={scale:?} quality={quality:?} cap={cap_pixels}"
                    ),
                );
                for (idx, &dy) in scroll_steps.iter().enumerate() {
                    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(dy);
                    app.world.invalidate_visual(scroller);
                    app.world
                        .get_mut::<Text>(label)
                        .unwrap()
                        .set_content(if idx % 2 == 0 { "Go" } else { "Ok" });
                    app.render_dirty().unwrap();
                    assert_pixels_eq(
                        &stitched.borrow().pixels,
                        &reference[idx + 1],
                        w,
                        h,
                        format,
                        &format!(
                            "BandSurface::single dirty {idx} format={format:?} cap={cap_pixels}"
                        ),
                    );
                }
            }

            // 2. BandSurface::with_transport (N = 1)
            {
                let surface = BandSurface::with_transport(
                    DmaBuf::new(buf_bytes),
                    w,
                    h,
                    format,
                    MockDmaTransport::new(w, h, format),
                )
                .scale(scale)
                .build()
                .unwrap();
                let mut app = App::builder(surface)
                    .manual_clock()
                    .sw_quality(quality)
                    .affine()
                    .build();
                let (scroller, label) = build_rich_scene(&mut app);
                app.render().unwrap();
                assert_eq!(
                    app.backend.transport().pixels(),
                    reference[0].as_slice(),
                    "BandSurface::with_transport initial mismatch format={format:?} cap={cap_pixels}"
                );
                for (idx, &dy) in scroll_steps.iter().enumerate() {
                    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(dy);
                    app.world.invalidate_visual(scroller);
                    app.world
                        .get_mut::<Text>(label)
                        .unwrap()
                        .set_content(if idx % 2 == 0 { "Go" } else { "Ok" });
                    app.render_dirty().unwrap();
                    assert_eq!(
                        app.backend.transport().pixels(),
                        reference[idx + 1].as_slice(),
                        "BandSurface::with_transport dirty step {idx} mismatch format={format:?} cap={cap_pixels}"
                    );
                }
            }

            // 3. BandSurface::ping_pong (N = 2)
            {
                let surface = BandSurface::ping_pong(
                    DmaBuf::new(buf_bytes),
                    DmaBuf::new(buf_bytes),
                    w,
                    h,
                    format,
                    MockDmaTransport::new(w, h, format),
                )
                .scale(scale)
                .build()
                .unwrap();
                let mut app = App::builder(surface)
                    .manual_clock()
                    .sw_quality(quality)
                    .affine()
                    .build();
                let (scroller, label) = build_rich_scene(&mut app);
                app.render().unwrap();
                assert_eq!(
                    app.backend.transport().pixels(),
                    reference[0].as_slice(),
                    "BandSurface::ping_pong initial mismatch format={format:?} cap={cap_pixels}"
                );
                for (idx, &dy) in scroll_steps.iter().enumerate() {
                    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(dy);
                    app.world.invalidate_visual(scroller);
                    app.world
                        .get_mut::<Text>(label)
                        .unwrap()
                        .set_content(if idx % 2 == 0 { "Go" } else { "Ok" });
                    app.render_dirty().unwrap();
                    assert_eq!(
                        app.backend.transport().pixels(),
                        reference[idx + 1].as_slice(),
                        "BandSurface::ping_pong dirty step {idx} mismatch format={format:?} cap={cap_pixels}"
                    );
                }
            }
        }
    }
}

fn spawn_deep_chain<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    depth: usize,
) -> Entity {
    let root = app
        .spawn_root()
        .bg_color(Color::rgb(12, 14, 20))
        .direction(FlexDirection::Column)
        .id();
    let mut parent = root;
    for level in 0..depth {
        let color = Color::rgb(
            (30 + (level * 7) % 180) as u8,
            (40 + (level * 11) % 180) as u8,
            (60 + (level * 13) % 180) as u8,
        );
        let child = app.compose(parent, |cx| {
            ui! {
                View (
                    width: 40,
                    height: 28,
                    clip_children: level % 5 == 0
                )
            }
        });
        {
            let style = app.world.get_mut::<Style>(child).unwrap();
            if level % 4 == 0 {
                style.bg_color = Some(color.into());
            }
            if level == 3 {
                style.font_size = FontSize::pixels(8);
            }
            if level % 7 == 0 {
                style.text_color = Some(Color::rgb(250, 230, 140).into());
            }
        }
        if level == 6 || level == 20 {
            app.world.insert(
                child,
                WidgetTransform(Transform::translate(Fixed::ONE, Fixed::ZERO)),
            );
        }
        parent = child;
    }
    app.compose(parent, |cx| {
        ui! {
            Text ("Deep!", id: "deep-leaf", text_color: Color::rgb(255, 255, 255))
        }
    });
    app.find_by_id("deep-leaf").unwrap()
}

#[test]
fn band_deep_tree_and_exiting_z_order_match_full_framebuffer_zero_lsb() {
    // 1. Deep nested trees: 24 levels (overflows 16-entry inline stack) and 68 levels
    //    (overflows 64-entry node pointer cache into safe ancestor re-walk).
    for depth in [24usize, 68usize] {
        let (w, h) = (48u16, 36u16);
        let mut full_app = App::headless(w, h);
        let full_leaf = spawn_deep_chain(&mut full_app, depth);
        full_app.render().unwrap();

        let band_surface = BandSurface::ping_pong(
            DmaBuf::new(usize::from(w) * 6 * 4),
            DmaBuf::new(usize::from(w) * 6 * 4),
            w,
            h,
            ColorFormat::RGBA8888,
            MockDmaTransport::new(w, h, ColorFormat::RGBA8888),
        )
        .build()
        .unwrap();
        let mut band_app = App::builder(band_surface).manual_clock().build();
        let band_leaf = spawn_deep_chain(&mut band_app, depth);
        band_app.render().unwrap();

        assert_eq!(
            band_app.backend.transport().pixels(),
            full_app.backend.pixels(),
            "deep tree depth={depth} initial render diverged"
        );

        // Mutate the deepest leaf and verify incremental dirty parity.
        full_app
            .world
            .get_mut::<Text>(full_leaf)
            .unwrap()
            .set_content("Updated");
        band_app
            .world
            .get_mut::<Text>(band_leaf)
            .unwrap()
            .set_content("Updated");
        full_app.render_dirty().unwrap();
        band_app.render_dirty().unwrap();
        assert_eq!(
            band_app.backend.transport().pixels(),
            full_app.backend.pixels(),
            "deep tree depth={depth} dirty render diverged"
        );
    }

    // 2. Two-pass Exiting Z-order: cached branch exit stays painted ON TOP of later sibling.
    const EXIT: Presence = Transition::tween(160, &ease::LINEAR).slide_px(20, 0);
    let (w, h) = (48u16, 36u16);

    let setup_exiting = |selected: Signal<bool>| {
        move |cx: &mut mirui::ui::UiScope<'_>| {
            ui! {
                Row () {
                    if ${ selected.get() } {
                        View (
                            id: "next-branch",
                            width: 24,
                            height: 24,
                            bg_color: Color::rgb(20, 80, 230),
                            exit: EXIT
                        )
                    } else {
                        View (
                            id: "old-branch",
                            width: 24,
                            height: 24,
                            bg_color: Color::rgb(235, 50, 40),
                            exit: EXIT
                        )
                    }
                }
            };
        }
    };

    let mut full_app = App::headless(w, h);
    let full_root = full_app.spawn_root().bg_color(Color::rgb(10, 10, 10)).id();
    let full_sel = Signal::new(false);
    full_app.compose(full_root, setup_exiting(full_sel.clone()));
    full_app.render().unwrap();

    let band_surface = BandSurface::ping_pong(
        DmaBuf::new(usize::from(w) * 6 * 4),
        DmaBuf::new(usize::from(w) * 6 * 4),
        w,
        h,
        ColorFormat::RGBA8888,
        MockDmaTransport::new(w, h, ColorFormat::RGBA8888),
    )
    .build()
    .unwrap();
    let mut band_app = App::builder(band_surface).manual_clock().build();
    let band_root = band_app.spawn_root().bg_color(Color::rgb(10, 10, 10)).id();
    let band_sel = Signal::new(false);
    band_app.compose(band_root, setup_exiting(band_sel.clone()));
    band_app.render().unwrap();

    // Flip branch so the red "old-branch" enters ExitCompletion::HideBranch while the blue
    // "next-branch" enters underneath it — the exiting red branch MUST remain on top!
    full_sel.set(true);
    band_sel.set(true);
    full_app.render_dirty().unwrap();
    band_app.render_dirty().unwrap();

    let band_px = band_app.backend.transport().pixels();
    assert_eq!(band_px, full_app.backend.pixels());
    // Sample pixel (4, 4) inside the overlapping region: must be exiting red, NOT blue.
    let idx = (4 * usize::from(w) + 4) * 4;
    assert_eq!(&band_px[idx..idx + 4], &[235, 50, 40, 255]);
}

#[derive(Default)]
struct OriginSpyEngine {
    origins: Rc<RefCell<Vec<(u16, u16)>>>,
}

impl<'a> RenderEngine<SwRenderer<'a>> for OriginSpyEngine {
    fn route(
        &self,
        target: &SwRenderer<'a>,
        request: &DrawRequest<'_, '_>,
    ) -> Result<RenderRoute, RenderError> {
        target.route(request)
    }

    fn prepare<'data>(
        &mut self,
        target: &mut SwRenderer<'a>,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<PreparedDraw<'data>, RenderError>> {
        target.prepare(request, route, cx)
    }

    fn submit(
        &mut self,
        target: &mut SwRenderer<'a>,
        draw: &PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        self.origins.borrow_mut().push(target.target_origin());
        target.submit(draw)
    }
}

compose_backend! {
    struct HybridBandRenderer {
        sw: SwRenderer,
        fills: OriginSpyEngine,
    }
    route {
        default => sw,
        fill_rect => fills,
    }
}

struct HybridBandFactory {
    rasterizer: SwRasterizer,
    origins: Rc<RefCell<Vec<(u16, u16)>>>,
}

impl BandRendererMaker for HybridBandFactory {
    type Renderer<'a>
        = SwBandRenderer<HybridBandRenderer<SwRenderer<'a>, OriginSpyEngine>>
    where
        Self: 'a;

    fn make_band<'a>(
        &'a mut self,
        pixels: &'a mut [u8],
        band_area: PhysicalRect,
        format: ColorFormat,
        viewport: &Viewport,
    ) -> Result<Self::Renderer<'a>, RenderError> {
        let tex = Texture::new(pixels, band_area.width(), band_area.height(), format)?;
        let mut sw = self
            .rasterizer
            .renderer(tex)
            .with_target_origin((band_area.x(), band_area.y()));
        sw.viewport = *viewport;
        let hybrid = HybridBandRenderer::new(
            sw,
            OriginSpyEngine {
                origins: self.origins.clone(),
            },
        );
        Ok(SwBandRenderer::new(hybrid, band_area, *viewport))
    }
}

impl<B: BandAccess> RendererFactory<B> for HybridBandFactory {
    fn supports_projective(&self) -> Option<bool> {
        Some(self.rasterizer.supports_projective())
    }

    fn supports_scroll_blit(&self) -> bool {
        false
    }

    fn supports_snapshot(&self) -> bool {
        false
    }

    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        _plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut mirui::render::FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        present_band_frame(self, flush, viewport, physical, clock_ns, paint)
    }
}

#[test]
fn band_compose_backend_hybrid_matches_full_framebuffer_zero_lsb() {
    let (w, h) = (64u16, 84u16);
    let reference = run_reference_full_scene(
        w,
        h,
        ColorFormat::RGB565Swapped,
        Fixed::ONE,
        SwQuality::CRISP,
        &[6],
    );

    let origins = Rc::new(RefCell::new(Vec::new()));
    let band_bytes = usize::from(w) * 12 * 2;
    let surface = BandSurface::ping_pong(
        DmaBuf::new(band_bytes),
        DmaBuf::new(band_bytes),
        w,
        h,
        ColorFormat::RGB565Swapped,
        MockDmaTransport::new(w, h, ColorFormat::RGB565Swapped),
    )
    .build()
    .unwrap();
    let factory = HybridBandFactory {
        rasterizer: SwRasterizer::AFFINE.with_quality(SwQuality::CRISP),
        origins: origins.clone(),
    };
    let mut app = App::builder(surface)
        .manual_clock()
        .renderer(factory)
        .build();
    let (scroller, label) = build_rich_scene(&mut app);
    app.render().unwrap();
    assert_pixels_eq(
        app.backend.transport().pixels(),
        &reference[0],
        w,
        h,
        ColorFormat::RGB565Swapped,
        "HybridBand initial",
    );
    assert!(
        origins.borrow().iter().any(|&(_, y)| y > 0),
        "hybrid engine must observe non-zero band target_origin"
    );

    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(6);
    app.world.invalidate_visual(scroller);
    app.world.get_mut::<Text>(label).unwrap().set_content("Go");
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().pixels(), reference[1].as_slice());

    // Snapshot fails closed on custom SwBandRenderer<Hybrid> factory as well.
    assert_eq!(
        app.snapshot().err(),
        Some(RenderError::Unsupported(RenderFeature::Readback))
    );
}

#[cfg(feature = "std")]
#[test]
fn slow_surface_band_matches_full_framebuffer_zero_lsb() {
    use mirui::surface::slow::SlowSurface;

    let (w, h) = (48u16, 48u16);
    let reference = run_reference_full_scene(
        w,
        h,
        ColorFormat::RGBA8888,
        Fixed::ONE,
        SwQuality::STANDARD,
        &[4],
    );

    let band = BandSurface::ping_pong(
        DmaBuf::new(usize::from(w) * 8 * 4),
        DmaBuf::new(usize::from(w) * 8 * 4),
        w,
        h,
        ColorFormat::RGBA8888,
        MockDmaTransport::new(w, h, ColorFormat::RGBA8888),
    )
    .build()
    .unwrap();
    let slow = SlowSurface::new(band, 1);
    let mut app = App::builder(slow).manual_clock().affine().build();
    let (scroller, label) = build_rich_scene(&mut app);
    app.render().unwrap();
    assert_eq!(
        app.backend.inner().transport().pixels(),
        reference[0].as_slice()
    );

    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(4);
    app.world.invalidate_visual(scroller);
    app.world.get_mut::<Text>(label).unwrap().set_content("Go");
    app.render_dirty().unwrap();
    assert_eq!(
        app.backend.inner().transport().pixels(),
        reference[1].as_slice()
    );
}

fn spawn_moving_dot_scene<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> Entity {
    let root = app.spawn_root().bg_color(Color::rgb(14, 18, 26)).id();
    app.compose(root, |cx| {
        ui! {
            View (grow: 1.0) {
                View (
                    id: "dot",
                    position: Position::Absolute,
                    left: 4,
                    top: 4,
                    width: 10,
                    height: 10,
                    border_radius: 3,
                    bg_color: Color::rgb(240, 120, 40)
                )
                Text (
                    "Static",
                    position: Position::Absolute,
                    left: 20,
                    top: 26,
                    font_size: 8,
                    text_color: Color::rgb(200, 220, 255)
                )
            }
        };
    });
    app.find_by_id("dot").unwrap()
}

#[test]
fn dma_framebuf_single_and_ping_pong_age2_end_to_end_zero_lsb_and_no_full_loop() {
    let (w, h) = (64u16, 48u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * format.bytes_per_pixel();
    let full_screen = PhysicalRect::from_size(w, h);

    // Reference: single-buffered Persistent FramebufSurface.
    let mut ref_app = App::headless(w, h);
    let ref_dot = spawn_moving_dot_scene(&mut ref_app);

    // Subject 1: FramebufSurface::with_transport (N = 1, Persistent).
    let single_surface = FramebufSurface::with_transport(
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        MockDmaTransport::new(w, h, format),
    )
    .build()
    .unwrap();
    assert_eq!(
        single_surface.persistence(),
        BackbufferPersistence::Persistent
    );
    let mut single_app = App::builder(single_surface).manual_clock().build();
    let single_dot = spawn_moving_dot_scene(&mut single_app);

    // Subject 2: FramebufSurface::ping_pong (N = 2, DoubleBuffered Age-2).
    let pp_surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        MockDmaTransport::new(w, h, format),
    )
    .build()
    .unwrap();
    assert_eq!(
        pp_surface.persistence(),
        BackbufferPersistence::DoubleBuffered
    );
    let mut pp_app = App::builder(pp_surface).manual_clock().build();
    let pp_dot = spawn_moving_dot_scene(&mut pp_app);

    // Frame 0 (global_full): all three match 0-LSB.
    ref_app.render_dirty().unwrap();
    single_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().last_regions(), &[full_screen]);
    assert_eq!(
        single_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    // Frame 1..6: move the dot across distinct corners and sizes.
    let moves = [
        (48, 4, Color::rgb(60, 210, 120)),
        (48, 32, Color::rgb(90, 140, 250)),
        (4, 32, Color::rgb(240, 60, 160)),
        (26, 12, Color::rgb(250, 220, 60)),
        (8, 16, Color::rgb(120, 240, 220)),
    ];
    for (step, &(x, y, color)) in moves.iter().enumerate() {
        for (world, dot) in [
            (&mut ref_app.world, ref_dot),
            (&mut single_app.world, single_dot),
            (&mut pp_app.world, pp_dot),
        ] {
            apply_to_world::<prop::Left>(world, dot, Dimension::px(x));
            apply_to_world::<prop::Top>(world, dot, Dimension::px(y));
            apply_to_world::<prop::BackgroundColor>(world, dot, color.into());
        }
        ref_app.render_dirty().unwrap();
        single_app.render_dirty().unwrap();
        pp_app.render_dirty().unwrap();

        assert_eq!(
            single_app.backend.transport().pixels(),
            ref_app.backend.pixels(),
            "N=1 DMA mismatch at step {step}"
        );
        assert_eq!(
            pp_app.backend.transport().pixels(),
            ref_app.backend.pixels(),
            "N=2 DoubleBuffered mismatch at step {step}"
        );

        let pp_regions = pp_app.backend.transport().last_regions();
        if step == 0 {
            // Frame 1 MUST be catchup_full so the second buffer catches up to Frame 0.
            assert_eq!(pp_regions, &[full_screen], "Frame 1 must be catchup_full");
        } else {
            // Frame 2+ MUST stay strictly incremental (no infinite full-redraw loop!).
            let bounds = pp_regions
                .iter()
                .copied()
                .fold(PhysicalRect::EMPTY, PhysicalRect::union);
            assert_ne!(
                bounds,
                full_screen,
                "Frame {} regressed into full-screen redraw: {pp_regions:?}",
                step + 1
            );
        }
    }
}

#[test]
fn dma_framebuf_idle_frame_skip_and_frame_end_cs_release() {
    let (w, h) = (32u16, 32u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * 4;
    let transport = MockDmaTransport::new(w, h, format);
    let done_flag = transport.done_flag.clone();

    let surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        transport,
    )
    .build()
    .unwrap();
    let mut app = App::builder(surface).manual_clock().build();
    let dot = spawn_moving_dot_scene(&mut app);

    // Initial dirty frame starts transfer 1 (in-flight while done_flag == false).
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().start_calls, 1);
    assert_eq!(app.backend.transport().wait_calls, 0);

    // Idle frame_end while hardware is still busy: must NOT block/wait.
    app.backend.frame_end().unwrap();
    assert_eq!(app.backend.transport().wait_calls, 0);

    // Idle render_dirty: must NOT start a new transfer or flip slots.
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().start_calls, 1);

    // Hardware signals completion (is_done() == true): frame_end() releases CS via wait().
    done_flag.set(true);
    app.backend.frame_end().unwrap();
    assert_eq!(app.backend.transport().wait_calls, 1);

    // Another idle frame_end is a no-op (no double wait).
    app.backend.frame_end().unwrap();
    assert_eq!(app.backend.transport().wait_calls, 1);

    // Subsequent dirty frame still works cleanly after idle release.
    apply_to_world::<prop::Left>(&mut app.world, dot, Dimension::px(18));
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().start_calls, 2);
}

#[test]
fn dma_framebuf_render_and_snapshot_resync_dual_slots() {
    let (w, h) = (48u16, 40u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * 4;
    let full_screen = PhysicalRect::from_size(w, h);

    let mut ref_app = App::headless(w, h);
    let ref_dot = spawn_moving_dot_scene(&mut ref_app);

    let surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        MockDmaTransport::new(w, h, format),
    )
    .build()
    .unwrap();
    let mut pp_app = App::builder(surface).manual_clock().build();
    let pp_dot = spawn_moving_dot_scene(&mut pp_app);

    // Reach steady-state incremental mode: Frame 0 (full) -> Frame 1 (catchup) -> Frame 2 (inc).
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    for x in [16, 28] {
        apply_to_world::<prop::Left>(&mut ref_app.world, ref_dot, Dimension::px(x));
        apply_to_world::<prop::Left>(&mut pp_app.world, pp_dot, Dimension::px(x));
        ref_app.render_dirty().unwrap();
        pp_app.render_dirty().unwrap();
    }
    assert_ne!(pp_app.backend.transport().last_regions(), &[full_screen]);

    // Explicit App::render() updates only the active slot, so the next dirty frame MUST
    // perform catchup_full to resync the second slot, then resume incremental updates.
    apply_to_world::<prop::Top>(&mut ref_app.world, ref_dot, Dimension::px(22));
    apply_to_world::<prop::Top>(&mut pp_app.world, pp_dot, Dimension::px(22));
    ref_app.render().unwrap();
    pp_app.render().unwrap();
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    apply_to_world::<prop::Left>(&mut ref_app.world, ref_dot, Dimension::px(8));
    apply_to_world::<prop::Left>(&mut pp_app.world, pp_dot, Dimension::px(8));
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().last_regions(), &[full_screen]);
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    apply_to_world::<prop::Left>(&mut ref_app.world, ref_dot, Dimension::px(12));
    apply_to_world::<prop::Left>(&mut pp_app.world, pp_dot, Dimension::px(12));
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    assert_ne!(pp_app.backend.transport().last_regions(), &[full_screen]);
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    // App::snapshot() also returns exact pixels and triggers dual-slot catchup on next dirty frame.
    apply_to_world::<prop::Top>(&mut ref_app.world, ref_dot, Dimension::px(6));
    apply_to_world::<prop::Top>(&mut pp_app.world, pp_dot, Dimension::px(6));
    ref_app.render().unwrap();
    let snap = pp_app.snapshot().unwrap().expect("snapshot texture");
    assert_eq!(
        snap.read_pixels().unwrap().bytes(),
        ref_app.backend.pixels()
    );
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    apply_to_world::<prop::Left>(&mut ref_app.world, ref_dot, Dimension::px(20));
    apply_to_world::<prop::Left>(&mut pp_app.world, pp_dot, Dimension::px(20));
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    assert_eq!(pp_app.backend.transport().last_regions(), &[full_screen]);
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    apply_to_world::<prop::Left>(&mut ref_app.world, ref_dot, Dimension::px(24));
    apply_to_world::<prop::Left>(&mut pp_app.world, pp_dot, Dimension::px(24));
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    assert_ne!(pp_app.backend.transport().last_regions(), &[full_screen]);
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );
}

fn setup_scroll_blur_scene<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
) -> (Entity, Entity) {
    let root = app.spawn_root().bg_color(Color::rgb(12, 16, 24)).id();
    app.compose(root, |cx| {
        ui! {
            View (grow: 1.0) {
                Column (
                    id: "scroller",
                    position: Position::Absolute,
                    left: 4,
                    top: 4,
                    width: 40,
                    height: 44,
                    clip_children: true,
                    bg_color: Color::rgb(24, 30, 42)
                ) [
                    ScrollOffset::default(),
                    ScrollConfig::default(),
                ] {
                    View (height: 16, shrink: 0.0, bg_color: Color::rgb(220, 60, 60))
                    View (height: 16, shrink: 0.0, bg_color: Color::rgb(60, 210, 90))
                    View (height: 16, shrink: 0.0, bg_color: Color::rgb(70, 120, 240))
                    View (height: 16, shrink: 0.0, bg_color: Color::rgb(230, 190, 50))
                }
                View (
                    id: "mover",
                    position: Position::Absolute,
                    left: 38,
                    top: 10,
                    width: 12,
                    height: 12,
                    bg_color: Color::rgb(240, 80, 200)
                )
                View (
                    position: Position::Absolute,
                    left: 14,
                    top: 14,
                    width: 32,
                    height: 24,
                    border_radius: 4,
                    bg_color: Color::rgba(255, 255, 255, 45)
                ) [
                    BackgroundBlur::new(4),
                ]
            }
        };
    });
    (
        app.find_by_id("scroller").unwrap(),
        app.find_by_id("mover").unwrap(),
    )
}

#[test]
fn dma_framebuf_scroll_flattening_and_background_blur_damage_expansion_zero_lsb() {
    let (w, h) = (64u16, 56u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * 4;

    let mut ref_app = App::headless(w, h);
    let (ref_scroller, ref_mover) = setup_scroll_blur_scene(&mut ref_app);

    let surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        MockDmaTransport::new(w, h, format),
    )
    .build()
    .unwrap();
    let mut pp_app = App::builder(surface).manual_clock().build();
    let (pp_scroller, pp_mover) = setup_scroll_blur_scene(&mut pp_app);

    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );

    // Step through scroll changes and background mutations intersecting BackgroundBlur.
    for &(scroll_y, mover_y) in &[(6, 10), (14, 10), (14, 24), (2, 16), (10, 12)] {
        ref_app
            .world
            .get_mut::<ScrollOffset>(ref_scroller)
            .unwrap()
            .y = Fixed::from_int(scroll_y);
        ref_app.world.invalidate_visual(ref_scroller);
        pp_app.world.get_mut::<ScrollOffset>(pp_scroller).unwrap().y = Fixed::from_int(scroll_y);
        pp_app.world.invalidate_visual(pp_scroller);

        apply_to_world::<prop::Top>(&mut ref_app.world, ref_mover, Dimension::px(mover_y));
        apply_to_world::<prop::Top>(&mut pp_app.world, pp_mover, Dimension::px(mover_y));

        ref_app.render_dirty().unwrap();
        pp_app.render_dirty().unwrap();
        assert_eq!(
            pp_app.backend.transport().pixels(),
            ref_app.backend.pixels(),
            "DoubleBuffered scroll+blur mismatch at scroll_y={scroll_y}, mover_y={mover_y}"
        );
    }
}

fn setup_24_dots_scene<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> Vec<Entity> {
    let root = app.spawn_root().bg_color(Color::rgb(10, 12, 18)).id();
    let mut dots = Vec::with_capacity(24);
    for i in 0..24u16 {
        let col = i % 6;
        let row = i / 6;
        let x = 2 + col * 15;
        let y = 2 + row * 15;
        let dot = app.compose(root, |cx| {
            ui! {
                View (
                    position: Position::Absolute,
                    left: x as i32,
                    top: y as i32,
                    width: 6,
                    height: 6,
                    bg_color: Color::rgb(80, 120, 200)
                )
            }
        });
        dots.push(dot);
    }
    dots
}

#[test]
fn dma_framebuf_overflow_over_16_dirty_regions_coalesces_with_zero_allocs() {
    let (w, h) = (96u16, 64u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * 4;

    let mut ref_app = App::headless(w, h);
    let ref_dots = setup_24_dots_scene(&mut ref_app);

    let pp_surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        MockDmaTransport::new(w, h, format),
    )
    .build()
    .unwrap();
    let mut pp_app = App::builder(pp_surface).manual_clock().build();
    let pp_dots = setup_24_dots_scene(&mut pp_app);

    // Warm Frame 0 (full) and Frame 1 (catchup).
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();
    apply_to_world::<prop::BackgroundColor>(
        &mut ref_app.world,
        ref_dots[0],
        Color::rgb(200, 80, 80).into(),
    );
    apply_to_world::<prop::BackgroundColor>(
        &mut pp_app.world,
        pp_dots[0],
        Color::rgb(200, 80, 80).into(),
    );
    ref_app.render_dirty().unwrap();
    pp_app.render_dirty().unwrap();

    // Dirty all 24 disjoint widgets simultaneously (>16 regions): must coalesce with 0 allocs!
    for (idx, (&rd, &pd)) in ref_dots.iter().zip(&pp_dots).enumerate() {
        let c = Color::rgb((40 + idx * 8) as u8, 220, (240 - idx * 6) as u8);
        apply_to_world::<prop::BackgroundColor>(&mut ref_app.world, rd, c.into());
        apply_to_world::<prop::BackgroundColor>(&mut pp_app.world, pd, c.into());
    }
    ref_app.render_dirty().unwrap();
    let allocs = tracked_allocations(|| {
        pp_app.render_dirty().unwrap();
    });
    assert_eq!(
        allocs, 0,
        "coalescing >16 dirty regions must allocate 0 bytes"
    );
    assert!(pp_app.backend.transport().last_regions().len() <= 16);
    assert_eq!(
        pp_app.backend.transport().pixels(),
        ref_app.backend.pixels()
    );
}

#[mirui::component]
struct PendingResourceWidget {
    pending: Rc<Cell<bool>>,
}

#[mirui::view(component = PendingResourceWidget, priority = 65)]
fn paint_pending_resource(widget: component!(), paint: paint!()) {
    if widget.pending.get() {
        paint.fail(RenderError::ResourcePending);
    }
}

#[test]
fn dma_framebuf_fault_recovery_and_resource_pending() {
    let (w, h) = (40u16, 32u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * 4;

    let mut ref_app = App::headless(w, h);
    let ref_root = ref_app.spawn_root().bg_color(Color::rgb(12, 16, 22)).id();
    let ref_box = ref_app.compose(ref_root, |cx| {
        ui! {
            View (width: 16, height: 12, bg_color: Color::rgb(90, 200, 120))
        }
    });

    let transport = MockDmaTransport::new(w, h, format);
    let fail_start = transport.fail_start.clone();
    let fail_wait = transport.fail_wait.clone();
    let surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        transport,
    )
    .build()
    .unwrap();
    let mut app = App::builder(surface).manual_clock().build();
    let pending_flag = Rc::new(Cell::new(false));
    app.with_widget(paint_pending_resource::view());
    let root = app.spawn_root().bg_color(Color::rgb(12, 16, 22)).id();
    let box_entity = app.compose(root, |cx| {
        ui! {
            View (width: 16, height: 12, bg_color: Color::rgb(90, 200, 120)) [
                PendingResourceWidget {
                    pending: pending_flag.clone(),
                },
            ]
        }
    });

    // Baseline Frame 0 succeeds.
    ref_app.render_dirty().unwrap();
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().pixels(), ref_app.backend.pixels());

    // 1. Fail transport.start() during end_flush -> error propagated, needs_redraw latched,
    //    subsequent frame recovers cleanly with 0-LSB parity.
    fail_start.set(Some(RenderError::BackendFailure));
    apply_to_world::<prop::BackgroundColor>(
        &mut ref_app.world,
        ref_box,
        Color::rgb(220, 60, 60).into(),
    );
    apply_to_world::<prop::BackgroundColor>(
        &mut app.world,
        box_entity,
        Color::rgb(220, 60, 60).into(),
    );
    assert_eq!(app.render_dirty(), Err(RenderError::BackendFailure));
    assert!(app.backend.needs_redraw());
    ref_app.render_dirty().unwrap();
    app.render_dirty().unwrap();
    assert!(!app.backend.needs_redraw());
    assert_eq!(app.backend.transport().pixels(), ref_app.backend.pixels());

    // 2. Fail transport.wait() when begin_flush reclaims the in-flight slot -> error
    //    propagated cleanly, next frame recovers cleanly.
    fail_wait.set(Some(RenderError::SurfaceUnavailable));
    apply_to_world::<prop::BackgroundColor>(
        &mut ref_app.world,
        ref_box,
        Color::rgb(60, 140, 240).into(),
    );
    apply_to_world::<prop::BackgroundColor>(
        &mut app.world,
        box_entity,
        Color::rgb(60, 140, 240).into(),
    );
    ref_app.render_dirty().unwrap();
    // Submit current frame with armed wait failure, then next frame's begin_flush/submit drains it.
    app.render_dirty().unwrap();
    apply_to_world::<prop::BackgroundColor>(
        &mut ref_app.world,
        ref_box,
        Color::rgb(240, 200, 60).into(),
    );
    apply_to_world::<prop::BackgroundColor>(
        &mut app.world,
        box_entity,
        Color::rgb(240, 200, 60).into(),
    );
    ref_app.render_dirty().unwrap();
    assert_eq!(app.render_dirty(), Err(RenderError::SurfaceUnavailable));
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().pixels(), ref_app.backend.pixels());

    // 3. ResourcePending during paint -> abort_flush releases checked-out slot cleanly,
    //    and once the resource is ready + invalidated, rendering succeeds with 0-LSB parity.
    pending_flag.set(true);
    apply_to_world::<prop::BackgroundColor>(
        &mut ref_app.world,
        ref_box,
        Color::rgb(180, 90, 230).into(),
    );
    apply_to_world::<prop::BackgroundColor>(
        &mut app.world,
        box_entity,
        Color::rgb(180, 90, 230).into(),
    );
    assert_eq!(app.render_dirty(), Err(RenderError::ResourcePending));
    // Re-running at identical paint revision fast-returns ResourcePending without touching surface.
    assert_eq!(app.render_dirty(), Err(RenderError::ResourcePending));
    pending_flag.set(false);
    app.world.invalidate_visual(box_entity);
    ref_app.render_dirty().unwrap();
    app.render_dirty().unwrap();
    assert_eq!(app.backend.transport().pixels(), ref_app.backend.pixels());
}

#[test]
fn dma_framebuf_dirty_regions_query_parity_and_wait_idle() {
    let (w, h) = (48u16, 36u16);
    let format = ColorFormat::RGBA8888;
    let frame_bytes = usize::from(w) * usize::from(h) * 4;
    let full_logical = Rect::new(0, 0, w as i32, h as i32);

    let transport = MockDmaTransport::new(w, h, format);
    let done_flag = transport.done_flag.clone();
    let fail_wait = transport.fail_wait.clone();
    let surface = FramebufSurface::ping_pong(
        DmaBuf::new(frame_bytes),
        DmaBuf::new(frame_bytes),
        w,
        h,
        format,
        transport,
    )
    .build()
    .unwrap();
    let mut app = App::builder(surface).manual_clock().build();
    let dot = spawn_moving_dot_scene(&mut app);

    // Frame 0: global_full.
    assert_eq!(app.dirty_region().unwrap(), Some(full_logical));
    app.render_dirty().unwrap();
    assert!(app.dirty_regions().unwrap().is_empty());

    // Frame 1: catchup_full -> dirty_regions() must report full viewport!
    apply_to_world::<prop::Left>(&mut app.world, dot, Dimension::px(30));
    assert_eq!(app.dirty_region().unwrap(), Some(full_logical));
    app.render_dirty().unwrap();

    // Frame 2: incremental -> dirty_regions() reports Age-2 union (strictly smaller than full screen).
    apply_to_world::<prop::Left>(&mut app.world, dot, Dimension::px(34));
    let queried = app.dirty_region().unwrap().expect("non-empty Age-2 union");
    assert_ne!(queried, full_logical);
    app.render_dirty().unwrap();

    // Hiding root reports full viewport via dirty_regions().
    let root = app.root().unwrap();
    app.world.insert(root, Hidden);
    app.world.invalidate(root);
    assert_eq!(app.dirty_region().unwrap(), Some(full_logical));
    app.world.remove::<Hidden>(root);
    app.world.invalidate(root);
    app.render_dirty().unwrap();

    // wait_idle() drains active transfer and surfaces deferred error recorded by frame_end().
    fail_wait.set(Some(RenderError::BackendFailure));
    apply_to_world::<prop::Left>(&mut app.world, dot, Dimension::px(12));
    app.render_dirty().unwrap();
    done_flag.set(true);
    assert_eq!(app.backend.frame_end(), Err(RenderError::BackendFailure));
    assert_eq!(app.backend.wait_idle(), Err(RenderError::BackendFailure));
    // Subsequent wait_idle() is clean once deferred error is consumed and bus is idle.
    app.backend.wait_idle().unwrap();
}

#[test]
fn builder_quality_and_affine_order_equivalence() {
    let (w, h) = (40u16, 32u16);
    let format = ColorFormat::RGB565Swapped;

    // BandSurface: .sw_quality(CRISP).affine() == .affine().sw_quality(CRISP)
    let make_band = || {
        BandSurface::ping_pong(
            DmaBuf::new(usize::from(w) * 8 * 2),
            DmaBuf::new(usize::from(w) * 8 * 2),
            w,
            h,
            format,
            MockDmaTransport::new(w, h, format),
        )
        .build()
        .unwrap()
    };
    let mut band_qa = App::builder(make_band())
        .manual_clock()
        .sw_quality(SwQuality::CRISP)
        .affine()
        .build();
    let mut band_aq = App::builder(make_band())
        .manual_clock()
        .affine()
        .sw_quality(SwQuality::CRISP)
        .build();
    assert_eq!(band_qa.factory.quality(), SwQuality::CRISP);
    assert_eq!(band_aq.factory.quality(), SwQuality::CRISP);
    assert!(!band_qa.factory.rasterizer().supports_projective());
    assert!(!band_aq.factory.rasterizer().supports_projective());
    build_rich_scene(&mut band_qa);
    build_rich_scene(&mut band_aq);
    band_qa.render().unwrap();
    band_aq.render().unwrap();
    assert_eq!(
        band_qa.backend.transport().pixels(),
        band_aq.backend.transport().pixels()
    );

    // FramebufSurface::ping_pong: .sw_quality(CRISP).affine() == .affine().sw_quality(CRISP)
    let frame_bytes = usize::from(w) * usize::from(h) * 2;
    let make_fb = || {
        FramebufSurface::ping_pong(
            DmaBuf::new(frame_bytes),
            DmaBuf::new(frame_bytes),
            w,
            h,
            format,
            MockDmaTransport::new(w, h, format),
        )
        .build()
        .unwrap()
    };
    let mut fb_qa = App::builder(make_fb())
        .manual_clock()
        .sw_quality(SwQuality::CRISP)
        .affine()
        .build();
    let mut fb_aq = App::builder(make_fb())
        .manual_clock()
        .affine()
        .sw_quality(SwQuality::CRISP)
        .build();
    assert_eq!(fb_qa.factory.quality(), SwQuality::CRISP);
    assert_eq!(fb_aq.factory.quality(), SwQuality::CRISP);
    assert!(!fb_qa.factory.rasterizer().supports_projective());
    assert!(!fb_aq.factory.rasterizer().supports_projective());
    build_rich_scene(&mut fb_qa);
    build_rich_scene(&mut fb_aq);
    fb_qa.render().unwrap();
    fb_aq.render().unwrap();
    assert_eq!(
        fb_qa.backend.transport().pixels(),
        fb_aq.backend.transport().pixels()
    );
    // And band output matches framebuffer output 0-LSB under CRISP!
    assert_eq!(
        band_qa.backend.transport().pixels(),
        fb_qa.backend.transport().pixels()
    );
}

fn spawn_local_leaf_alloc_scene<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
) -> (Entity, Entity) {
    let root = app
        .spawn_root()
        .bg_color(Color::rgb(12, 16, 22))
        .direction(FlexDirection::Column)
        .id();
    app.compose(root, |cx| {
        ui! {
            Column (grow: 1.0) {
                View (
                    width: 56,
                    height: 16,
                    bg_color: Color::rgb(26, 36, 56),
                    justify: JustifyContent::Center,
                    align: AlignItems::Center
                ) {
                    Text (
                        "100",
                        id: "counter",
                        font_size: 8,
                        text_color: Color::rgb(255, 255, 255),
                        paragraph: mirui::ui::widgets::ParagraphStyle::label()
                    )
                }
                View (width: 56, height: 10, bg_color: Color::rgb(30, 30, 40)) {
                    View (id: "bar", width: 12, height: 10, bg_color: Color::rgb(60, 210, 120))
                }
            }
        };
    });
    (
        app.find_by_id("counter").unwrap(),
        app.find_by_id("bar").unwrap(),
    )
}

#[test]
fn first_dirty_frame_and_steady_state_zero_allocations_on_band_and_ping_pong() {
    let (w, h) = (64u16, 32u16);
    let format = ColorFormat::RGB565Swapped;

    // 1. BandSurface::single: first dirty frame AND steady-state frames allocate 0 bytes.
    {
        let mut strip = [0u8; 64 * 8 * 2];
        let mut display = VirtualDisplay::new(w, h, format);
        let surface = BandSurface::single(&mut strip[..], w, h, format, move |bytes, area| {
            display.apply_packed_strip(bytes, area);
        })
        .build()
        .unwrap();
        let mut app = App::builder(surface)
            .manual_clock()
            .sw_quality(SwQuality::CRISP)
            .affine()
            .build();
        let (counter, bar) = spawn_local_leaf_alloc_scene(&mut app);
        app.render().unwrap();

        // First dirty frame (local Text leaf + local FixedBox leaf): strictly 0 allocs!
        app.world
            .get_mut::<Text>(counter)
            .unwrap()
            .set_content("42");
        apply_to_world::<prop::Width>(&mut app.world, bar, Dimension::px(28));
        assert_eq!(
            tracked_allocations(|| app.render_dirty().unwrap()),
            0,
            "BandSurface::single first dirty frame must allocate 0 bytes"
        );

        // Steady-state dirty frames: strictly 0 allocs!
        for (text, bw) in [("99", 40), ("7", 18), ("123", 48)] {
            app.world
                .get_mut::<Text>(counter)
                .unwrap()
                .set_content(text);
            apply_to_world::<prop::Width>(&mut app.world, bar, Dimension::px(bw));
            assert_eq!(
                tracked_allocations(|| app.render_dirty().unwrap()),
                0,
                "BandSurface::single steady-state dirty frame must allocate 0 bytes"
            );
        }
    }

    // 2. BandSurface::ping_pong: first dirty frame AND steady-state frames allocate 0 bytes.
    {
        let surface = BandSurface::ping_pong(
            DmaBuf::new(usize::from(w) * 8 * 2),
            DmaBuf::new(usize::from(w) * 8 * 2),
            w,
            h,
            format,
            MockDmaTransport::new(w, h, format),
        )
        .build()
        .unwrap();
        let mut app = App::builder(surface)
            .manual_clock()
            .sw_quality(SwQuality::CRISP)
            .affine()
            .build();
        let (counter, bar) = spawn_local_leaf_alloc_scene(&mut app);
        app.render().unwrap();

        app.world
            .get_mut::<Text>(counter)
            .unwrap()
            .set_content("24");
        apply_to_world::<prop::Width>(&mut app.world, bar, Dimension::px(32));
        assert_eq!(
            tracked_allocations(|| app.render_dirty().unwrap()),
            0,
            "BandSurface::ping_pong first dirty frame must allocate 0 bytes"
        );

        for (text, bw) in [("88", 44), ("5", 16)] {
            app.world
                .get_mut::<Text>(counter)
                .unwrap()
                .set_content(text);
            apply_to_world::<prop::Width>(&mut app.world, bar, Dimension::px(bw));
            assert_eq!(
                tracked_allocations(|| app.render_dirty().unwrap()),
                0,
                "BandSurface::ping_pong steady-state dirty frame must allocate 0 bytes"
            );
        }
    }

    // 3. FramebufSurface::ping_pong (DoubleBuffered Age-2): Frame 1 catchup, Frame 2 incremental,
    //    Frame 3 moving dirty, and idle frame all allocate 0 bytes.
    {
        let frame_bytes = usize::from(w) * usize::from(h) * 2;
        let surface = FramebufSurface::ping_pong(
            DmaBuf::new(frame_bytes),
            DmaBuf::new(frame_bytes),
            w,
            h,
            format,
            MockDmaTransport::new(w, h, format),
        )
        .build()
        .unwrap();
        let mut app = App::builder(surface)
            .manual_clock()
            .sw_quality(SwQuality::CRISP)
            .affine()
            .build();
        let (counter, bar) = spawn_local_leaf_alloc_scene(&mut app);
        app.render().unwrap();

        for (idx, (text, bw)) in [("11", 20), ("22", 36), ("33", 48)].into_iter().enumerate() {
            app.world
                .get_mut::<Text>(counter)
                .unwrap()
                .set_content(text);
            apply_to_world::<prop::Width>(&mut app.world, bar, Dimension::px(bw));
            assert_eq!(
                tracked_allocations(|| app.render_dirty().unwrap()),
                0,
                "FramebufSurface::ping_pong dirty frame {idx} must allocate 0 bytes"
            );
        }
        // Idle frame also allocates 0 bytes.
        assert_eq!(tracked_allocations(|| app.render_dirty().unwrap()), 0);
    }

    // 4. Deep (>16 level) tree retains PaintWalkScratch overflow capacity for 0 steady-state
    //    allocs and recovers cleanly after handle_memory_warning().
    {
        let surface = BandSurface::ping_pong(
            DmaBuf::new(usize::from(w) * 8 * 4),
            DmaBuf::new(usize::from(w) * 8 * 4),
            w,
            h,
            ColorFormat::RGBA8888,
            MockDmaTransport::new(w, h, ColorFormat::RGBA8888),
        )
        .build()
        .unwrap();
        let mut app = App::builder(surface).manual_clock().affine().build();
        let leaf = spawn_deep_chain(&mut app, 24);
        app.render().unwrap();

        apply_to_world::<prop::TextColor>(&mut app.world, leaf, Color::rgb(120, 240, 180).into());
        assert_eq!(
            tracked_allocations(|| app.render_dirty().unwrap()),
            0,
            "deep tree must reuse PaintWalkScratch with 0 steady-state allocs"
        );

        app.handle_memory_warning();
        app.render().unwrap();
        apply_to_world::<prop::TextColor>(&mut app.world, leaf, Color::rgb(240, 140, 100).into());
        assert_eq!(
            tracked_allocations(|| app.render_dirty().unwrap()),
            0,
            "deep tree must return to 0 steady-state allocs after memory warning"
        );
    }
}

struct PaintPhaseCounter(Rc<Cell<usize>>);

struct CountingPaintHost;

impl PaintPhaseHost for CountingPaintHost {
    fn before_paint(world: &mut World) {
        if let Some(counter) = world.resource::<PaintPhaseCounter>() {
            counter.0.set(counter.0.get() + 1);
        }
    }

    fn after_paint(_world: &mut World) {}
}

struct BeginCountingBand<S> {
    inner: S,
    begin_calls: Rc<Cell<usize>>,
}

impl<S: Surface> Surface for BeginCountingBand<S> {
    fn display_info(&self) -> DisplayInfo {
        self.inner.display_info()
    }
    fn physical_size(&self) -> (u32, u32) {
        self.inner.physical_size()
    }
    fn flush(&mut self, area: PhysicalRect) -> Result<(), RenderError> {
        self.inner.flush(area)
    }
    fn begin_flush(&mut self) -> Result<(), RenderError> {
        self.begin_calls.set(self.begin_calls.get() + 1);
        self.inner.begin_flush()
    }
    fn end_flush(&mut self) -> Result<(), RenderError> {
        self.inner.end_flush()
    }
    fn abort_flush(&mut self) {
        self.inner.abort_flush();
    }
    fn poll_event(&mut self) -> Option<InputEvent> {
        self.inner.poll_event()
    }
    fn persistence(&self) -> BackbufferPersistence {
        self.inner.persistence()
    }
    fn redraw_strategy(&self) -> RedrawStrategy {
        self.inner.redraw_strategy()
    }
    fn host_capabilities(&self) -> HostCapabilities {
        self.inner.host_capabilities()
    }
}

impl<S: BandAccess> BandAccess for BeginCountingBand<S> {
    fn band_capacity_pixels(&self) -> usize {
        self.inner.band_capacity_pixels()
    }
    fn acquire_band(&mut self, area: PhysicalRect) -> Result<BandBuffer<'_>, RenderError> {
        self.inner.acquire_band(area)
    }
    fn submit_band(&mut self, slot: usize, area: PhysicalRect) -> Result<(), RenderError> {
        self.inner.submit_band(slot, area)
    }
}

impl<S: BandAccess> mirui::render::DefaultRenderer for BeginCountingBand<S> {
    type Factory = SwBandRendererFactory;
    fn default_renderer(&self) -> Self::Factory {
        SwBandRendererFactory::platform_default()
    }
}

#[test]
fn band_surface_fail_closed_for_background_blur_and_snapshot() {
    let (w, h) = (32u16, 24u16);
    let begin_calls = Rc::new(Cell::new(0usize));
    let before_paint_calls = Rc::new(Cell::new(0usize));

    let inner = BandSurface::ping_pong(
        DmaBuf::new(usize::from(w) * 6 * 4),
        DmaBuf::new(usize::from(w) * 6 * 4),
        w,
        h,
        ColorFormat::RGBA8888,
        MockDmaTransport::new(w, h, ColorFormat::RGBA8888),
    )
    .build()
    .unwrap();
    let surface = BeginCountingBand {
        inner,
        begin_calls: begin_calls.clone(),
    };
    let mut app = App::builder(surface).manual_clock().affine().build();
    app.add_resource(PaintPhaseCounter(before_paint_calls.clone()));
    PaintPhaseHosts::install::<CountingPaintHost>(&mut app.world);

    // 1. App::snapshot() with NO root returns Ok(None) without begin_flush or before_paint.
    assert!(app.snapshot().unwrap().is_none());
    assert_eq!(begin_calls.get(), 0);
    assert_eq!(before_paint_calls.get(), 0);

    // 2. App::snapshot() WITH a root returns Unsupported(Readback) BEFORE begin_flush / before_paint.
    let root = app.spawn_root().bg_color(Color::rgb(20, 30, 40)).id();
    let blur_panel = app.compose(root, |cx| {
        ui! {
            View (
                position: Position::Absolute,
                left: 4,
                top: 4,
                width: 16,
                height: 12,
                bg_color: Color::rgba(255, 255, 255, 64)
            ) [
                BackgroundBlur::new(4),
            ]
        }
    });
    assert_eq!(
        app.snapshot().err(),
        Some(RenderError::Unsupported(RenderFeature::Readback))
    );
    assert_eq!(
        begin_calls.get(),
        0,
        "snapshot fail-closed must not call begin_flush"
    );
    assert_eq!(
        before_paint_calls.get(),
        0,
        "snapshot fail-closed must not invoke PaintPhaseHosts::before_paint"
    );

    // 3. BackgroundBlur on BandSurface fails closed with Unsupported(Readback), aborts flush
    //    cleanly, and removing BackgroundBlur allows subsequent rendering to succeed.
    assert_eq!(
        app.render(),
        Err(RenderError::Unsupported(RenderFeature::Readback))
    );
    assert_eq!(begin_calls.get(), 1);
    assert_eq!(before_paint_calls.get(), 1);

    app.world.remove::<BackgroundBlur>(blur_panel);
    app.world.invalidate(blur_panel);
    app.render().unwrap();
    assert_eq!(begin_calls.get(), 2);
    assert_eq!(before_paint_calls.get(), 2);
}

struct ClipBalanceTarget {
    descriptor: mirui::render::TargetDescriptor,
    #[cfg(feature = "sync")]
    storage: Option<mirui::render::target::TargetStorage>,
}

impl mirui::render::BackendTarget for ClipBalanceTarget {
    fn descriptor(&self) -> mirui::render::TargetDescriptor {
        self.descriptor
    }
    fn allocated_bytes(&self) -> usize {
        self.descriptor.layout.required_bytes()
    }
    #[cfg(feature = "sync")]
    fn retain_storage(
        &mut self,
        storage: mirui::render::target::TargetStorage,
    ) -> Result<(), RenderError> {
        if self.storage.is_some() {
            return Err(RenderError::InvalidScope);
        }
        self.storage = Some(storage);
        Ok(())
    }
    fn validate(&self) -> Result<(), RenderError> {
        Ok(())
    }
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
    fn read_pixels_into(
        &self,
        region: mirui::render::texture::Region,
        destination: &mut mirui::render::texture::TexturePixelsMut<'_>,
    ) -> Result<(), RenderError> {
        let _ = self.descriptor.readback_region(region, destination)?;
        destination.bytes_mut().fill(0);
        Ok(())
    }
}

struct ClipBalanceRenderer<'a> {
    inner: SwRenderer<'a>,
    events: Rc<RefCell<Vec<(&'static str, Rect)>>>,
}

impl mirui::render::Canvas for ClipBalanceRenderer<'_> {
    fn fill_path(&mut self, path: &Path, clip: &Rect, paint: &Paint, opa: u8, fill_rule: FillRule) {
        self.inner.fill_path(path, clip, paint, opa, fill_rule);
    }
    fn stroke_path(
        &mut self,
        path: &Path,
        clip: &Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: mirui::render::raster::LineCap,
        join: mirui::render::raster::LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        self.inner
            .stroke_path(path, clip, width, paint, opa, cap, join, miter_limit, dash);
    }
    fn blit(
        &mut self,
        src: &Texture,
        src_rect: &Rect,
        dst: Point,
        dst_size: Point,
        clip: &Rect,
        opa: u8,
        radius: Fixed,
        composite: mirui::render::command::CompositeMode,
    ) {
        self.inner
            .blit(src, src_rect, dst, dst_size, clip, opa, radius, composite);
    }
    fn clear(&mut self, area: &PhysicalRect, color: &Color) {
        self.inner.clear(area, color);
    }
    fn draw_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[PositionedGlyph],
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.inner
            .draw_glyph_run(pos, glyphs, font, clip, color, opa);
    }
    fn draw_posed_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: PosedGlyphs<'_>,
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) {
        self.inner
            .draw_posed_glyph_run(pos, glyphs, font, clip, color, opa);
    }
    fn flush(&mut self) -> Result<(), RenderError> {
        mirui::render::Canvas::flush(&mut self.inner)
    }
}

impl Renderer for ClipBalanceRenderer<'_> {
    type TargetState = ();

    fn software_rasterizer(&self) -> SwRasterizer {
        self.inner.software_rasterizer()
    }

    fn supports_offscreen(&self) -> bool {
        true
    }

    fn offscreen_format(&self) -> Option<ColorFormat> {
        Some(ColorFormat::RGBA8888)
    }

    fn plan_target(
        &self,
        layout: mirui::render::PlaneLayout,
    ) -> Result<Option<mirui::render::TargetPlan>, RenderError> {
        Ok(Some(mirui::render::TargetPlan {
            descriptor: mirui::render::TargetDescriptor {
                layout,
                alpha: mirui::render::TargetAlpha::Straight,
            },
            storage_bytes: layout.required_bytes(),
            workspace_bytes: 0,
            readback_bytes: 0,
        }))
    }

    fn can_reuse_target(
        &self,
        target: &dyn mirui::render::BackendTarget,
        plan: &mirui::render::TargetPlan,
    ) -> Result<bool, RenderError> {
        Ok(target.descriptor() == plan.descriptor)
    }

    fn create_target(
        &mut self,
        plan: &mirui::render::TargetPlan,
    ) -> Result<Box<dyn mirui::render::BackendTarget>, RenderError> {
        Ok(Box::new(ClipBalanceTarget {
            descriptor: plan.descriptor,
            #[cfg(feature = "sync")]
            storage: None,
        }))
    }

    fn with_target(
        &mut self,
        _target: &mut dyn mirui::render::BackendTarget,
        viewport: Viewport,
        _update: mirui::render::TargetUpdate,
        _workspace: &mut [u8],
        body: &mut dyn FnMut(&mut dyn Renderer) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        let prev = self.inner.viewport;
        self.inner.viewport = viewport;
        let res = body(self);
        self.inner.viewport = prev;
        res
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        if matches!(request.command, DrawCommand::Blit { .. }) {
            return Ok(RenderRoute::Native);
        }
        self.inner.route(request)
    }

    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<PreparedDraw<'data>, RenderError>> {
        if matches!(request.command, DrawCommand::Blit { .. }) {
            return core::task::Poll::Ready(PreparedDraw::native(
                request,
                route,
                self.output_scale(),
            ));
        }
        self.inner.prepare(request, route, cx)
    }

    fn submit(&mut self, draw: &PreparedDraw<'_>) -> Result<(), RenderError> {
        let req = draw.request();
        match req.command {
            DrawCommand::PushClip { .. } => self.events.borrow_mut().push(("push", req.clip)),
            DrawCommand::PopClip => self.events.borrow_mut().push(("pop", req.clip)),
            DrawCommand::Blit { .. } => return Ok(()),
            _ => {}
        }
        self.inner.submit(draw)
    }

    fn flush(&mut self) -> Result<(), RenderError> {
        Renderer::flush(&mut self.inner)
    }

    fn output_scale(&self) -> Fixed {
        self.inner.output_scale()
    }
}

struct ClipBalanceFactory {
    events: Rc<RefCell<Vec<(&'static str, Rect)>>>,
}

impl<B: mirui::surface::FramebufferAccess> mirui::render::FullFrameFactory<B>
    for ClipBalanceFactory
{
    type Renderer<'a>
        = ClipBalanceRenderer<'a>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a> {
        let mut sw = SwRasterizer::PROJECTIVE.renderer(backend.framebuffer());
        sw.viewport = *transform;
        ClipBalanceRenderer {
            inner: sw,
            events: self.events.clone(),
        }
    }
}

impl<B: mirui::surface::FramebufferAccess> RendererFactory<B> for ClipBalanceFactory {
    fn supports_projective(&self) -> Option<bool> {
        Some(true)
    }

    fn present_frame(
        &mut self,
        flush: ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut mirui::render::FramePaintContext<'_>,
    ) -> Result<PresentTimings, PresentError> {
        mirui::render::present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }
}

#[test]
fn iterative_walk_unwinds_follow_bounds_clips_in_reverse_on_error() {
    use mirui::ui::OffscreenRender;
    use mirui::ui::widgets::FollowBounds;

    let events = Rc::new(RefCell::new(Vec::new()));
    let pending = Rc::new(Cell::new(false));
    let surface = FramebufSurface::headless(64, 64);
    let mut app = App::builder(surface)
        .config(AppConfig::default().offscreen_pool_budget(1024 * 1024))
        .manual_clock()
        .renderer(ClipBalanceFactory {
            events: events.clone(),
        })
        .build();
    app.with_widget(paint_pending_resource::view());
    let root = app.spawn_root().bg_color(Color::rgb(12, 14, 18)).id();
    let rot = Transform::translate(Fixed::from_int(24), Fixed::from_int(24))
        .compose(&Transform::rotate_deg(Fixed::from_int(25)))
        .compose(&Transform::translate(
            Fixed::from_int(-24),
            Fixed::from_int(-24),
        ));
    app.compose(root, |cx| {
        ui! {
            View (
                position: Position::Absolute,
                left: 8,
                top: 8,
                width: 32,
                height: 32,
                clip_children: true,
                bg_color: Color::rgb(30, 40, 60)
            ) {
                View (
                    id: "follow-target",
                    position: Position::Absolute,
                    left: 6,
                    top: 6,
                    width: 16,
                    height: 16,
                    bg_color: Color::rgb(80, 180, 240)
                )
            }
        };
    });
    let target = app.find_by_id("follow-target").unwrap();
    // Place an offscreen rotated host containing nested FollowBounds followers: because the
    // offscreen local coordinate frame differs from screen coordinates by a rotation,
    // follow_bounds::clip::enter emits nested DrawCommand::PushClip calls inside the
    // iterative walk.
    let offscreen_host = app.compose(root, |cx| {
        ui! {
            View (
                position: Position::Absolute,
                left: 4,
                top: 4,
                width: 48,
                height: 48
            ) [
                WidgetTransform(rot),
                OffscreenRender::default(),
            ]
        }
    });
    let follower_outer = app.compose(offscreen_host, |cx| {
        ui! {
            View (bg_color: Color::rgba(250, 200, 60, 120)) [
                FollowBounds::new(target),
            ]
        }
    });
    app.compose(follower_outer, |cx| {
        ui! {
            View (bg_color: Color::rgba(100, 240, 160, 120)) [
                FollowBounds::new(target),
            ] {
                View (
                    width: 8,
                    height: 8,
                    bg_color: Color::rgb(240, 240, 255)
                ) [
                    PendingResourceWidget {
                        pending: pending.clone(),
                    },
                ]
            }
        }
    });

    // Warm normal render: PushClip and PopClip balanced in LIFO order.
    app.render().unwrap();
    {
        let ev = events.borrow();
        let mut stack = Vec::new();
        let mut pushes = 0usize;
        for &(kind, rect) in ev.iter() {
            if kind == "push" {
                pushes += 1;
                stack.push(rect);
            } else {
                assert_eq!(
                    stack.pop(),
                    Some(rect),
                    "normal PopClip must match PushClip LIFO"
                );
            }
        }
        assert!(
            pushes >= 2,
            "expected nested FollowBounds PushClips, got {ev:?}"
        );
        assert!(stack.is_empty());
    }

    // Failing child inside nested rotated FollowBounds clips: iterative unwind must emit
    // matching PopClips in strict reverse (LIFO) order!
    events.borrow_mut().clear();
    pending.set(true);
    app.world.invalidate(offscreen_host);
    assert_eq!(app.render(), Err(RenderError::ResourcePending));
    {
        let ev = events.borrow();
        let mut stack = Vec::new();
        let mut pushes = 0usize;
        for &(kind, rect) in ev.iter() {
            if kind == "push" {
                pushes += 1;
                stack.push(rect);
            } else {
                assert_eq!(
                    stack.pop(),
                    Some(rect),
                    "error unwind PopClip must match PushClip in strict LIFO order: {ev:?}"
                );
            }
        }
        assert!(
            pushes >= 2,
            "error frame must have entered nested PushClips, got {ev:?}"
        );
        assert!(
            stack.is_empty(),
            "iterative error unwind left unpopped clips: {ev:?}"
        );
    }
}

#[mirui::component]
struct PathBandCullProbe;

#[mirui::view(component = PathBandCullProbe, priority = 65)]
fn paint_path_band_cull_probe(paint: paint!()) {
    use mirui::render::paint::{GradientStop, GradientUnits, LinearGradient, SpreadMode};
    use mirui::render::path::PathCmd;
    use mirui::render::raster::{LineCap, LineJoin};

    // 1. Filled cubic Bezier straddling multiple strips + off-band transforms.
    let mut cubic = Path::new();
    cubic
        .move_to(Point::new(4, 3))
        .cubic_to(Point::new(52, -4), Point::new(8, 38), Point::new(56, 26))
        .quad_to(Point::new(30, 44), Point::new(6, 30))
        .close();
    let fill_a = Paint::Color(Color::rgba(70, 165, 240, 220));
    paint.draw(&DrawCommand::FillPath {
        path: &cubic,
        transform: Transform::IDENTITY,
        paint: &fill_a,
        opa: 245,
        fill_rule: FillRule::NonZero,
    });
    let fill_b = Paint::Color(Color::rgba(240, 130, 80, 210));
    paint.draw(&DrawCommand::FillPath {
        path: &cubic,
        transform: Transform::translate(Fixed::from_int(2), Fixed::from_int(44)),
        paint: &fill_b,
        opa: 230,
        fill_rule: FillRule::EvenOdd,
    });

    // 2. Stroked curves & sharp corners across all cap/join combinations (including acute miter & acute round hairpin).
    let mut acute = Path::new();
    acute
        .move_to(Point::new(8, 18))
        .line_to(Point::new(52, 22))
        .line_to(Point::new(10, 25));
    let mut hairpin_curve = Path::new();
    hairpin_curve
        .move_to(Point::new(10, 52))
        .cubic_to(Point::new(58, 44), Point::new(58, 60), Point::new(12, 54))
        .line_to(Point::new(46, 76));

    let combos = [
        (LineCap::Butt, LineJoin::Miter, Fixed::from_int(6), &[][..]),
        (
            LineCap::Square,
            LineJoin::Bevel,
            Fixed::from_int(4),
            &[Fixed::from_int(5), Fixed::from_int(3)][..],
        ),
        (LineCap::Round, LineJoin::Round, Fixed::from_int(4), &[][..]),
    ];
    for (idx, &(cap, join, miter_limit, dash)) in combos.iter().enumerate() {
        let color = Paint::Color(Color::rgba(
            120 + (idx as u8) * 50,
            220 - (idx as u8) * 40,
            100 + (idx as u8) * 60,
            235,
        ));
        let dy = Fixed::from_int((idx as i32) * 8);
        paint.draw(&DrawCommand::StrokePath {
            path: &acute,
            transform: Transform::translate(Fixed::ZERO, dy),
            paint: &color,
            width: Fixed::from_int(3),
            opa: 240,
            line_cap: cap,
            line_join: join,
            miter_limit,
            dash,
        });
        paint.draw(&DrawCommand::StrokePath {
            path: &hairpin_curve,
            transform: Transform::translate(Fixed::ZERO, Fixed::from_int((idx as i32) * 3)),
            paint: &color,
            width: Fixed::from_ratio(5, 2),
            opa: 225,
            line_cap: cap,
            line_join: join,
            miter_limit,
            dash,
        });
    }

    // 3. Diagonal lines spanning top/middle/bottom strips.
    for i in 0..8 {
        let y0 = Fixed::from_int(4 + i * 9);
        let y1 = Fixed::from_int(12 + i * 9);
        paint.draw(&DrawCommand::Line {
            p1: Point {
                x: Fixed::from_int(5),
                y: y0,
            },
            p2: Point {
                x: Fixed::from_int(59),
                y: y1,
            },
            transform: Transform::IDENTITY,
            width: Fixed::from_ratio(3, 2),
            color: Color::rgb(250, 235, 130),
            opa: 210,
        });
    }

    // 4. Degenerate leading-LineTo path (starts implicitly at (0, 0) -> (54, 70)).
    let leading_line = Path::from_owned(vec![PathCmd::LineTo(Point::new(54, 70))]);
    let lead_paint = Paint::Color(Color::rgb(130, 250, 210));
    paint.draw(&DrawCommand::StrokePath {
        path: &leading_line,
        transform: Transform::IDENTITY,
        paint: &lead_paint,
        width: Fixed::from_int(2),
        opa: 220,
        line_cap: LineCap::Butt,
        line_join: LineJoin::Miter,
        miter_limit: Fixed::from_int(4),
        dash: &[],
    });

    // 5. Path clip restricted to upper half (off-band for lower strips) + nested fill.
    let mut upper_clip = Path::new();
    upper_clip
        .move_to(Point::new(14, 6))
        .quad_to(Point::new(48, 2), Point::new(50, 28))
        .line_to(Point::new(12, 26))
        .close();
    const GRAD_STOPS: &[GradientStop] = &[
        GradientStop::new(Fixed::ZERO, Color::rgba(255, 80, 120, 200)),
        GradientStop::new(Fixed::ONE, Color::rgba(80, 120, 255, 200)),
    ];
    let grad_paint = Paint::LinearGradient(LinearGradient {
        start: Point::new(0, 0),
        end: Point::new(1, 0),
        stops: std::borrow::Cow::Borrowed(GRAD_STOPS),
        spread: SpreadMode::Pad,
        units: GradientUnits::ObjectBoundingBox,
        transform: Transform::IDENTITY,
    });
    paint.with_clip_path(
        &upper_clip,
        Transform::IDENTITY,
        FillRule::NonZero,
        |paint| {
            paint.draw(&DrawCommand::FillPath {
                path: &cubic,
                transform: Transform::IDENTITY,
                paint: &grad_paint,
                opa: 180,
                fill_rule: FillRule::NonZero,
            });
        },
    );
}

#[test]
fn band_path_and_stroke_early_cull_matches_full_framebuffer_zero_lsb() {
    use mirui::render::paint::{GradientStop, GradientUnits, LinearGradient, SpreadMode};
    use mirui::render::raster::{LineCap, LineJoin};

    let (w, h) = (64u16, 84u16);
    for (format, quality) in [
        (ColorFormat::RGBA8888, SwQuality::STANDARD),
        (ColorFormat::RGB565Swapped, SwQuality::CRISP),
    ] {
        let full_surface = FramebufSurface::builder(w, h, |_, _| {})
            .format(format)
            .build();
        let mut full_app = App::builder(full_surface)
            .manual_clock()
            .sw_quality(quality)
            .build();
        full_app.with_widget(paint_path_band_cull_probe::view());
        let root = full_app.spawn_root().bg_color(Color::rgb(14, 18, 26)).id();
        full_app.compose(root, |cx| {
            ui! {
                View (width: 64, height: 84) [
                    PathBandCullProbe,
                ]
            };
        });
        full_app.render().unwrap();
        let expected = full_app.backend.pixels().to_vec();

        let bpp = format.bytes_per_pixel();
        for strip_h in [7usize, 11usize, 19usize] {
            let mut strip_buf = vec![0u8; usize::from(w) * strip_h * bpp];
            let stitched = Rc::new(RefCell::new(VirtualDisplay::new(w, h, format)));
            let stitched_cb = stitched.clone();
            let band_surface =
                BandSurface::single(&mut strip_buf[..], w, h, format, move |bytes, area| {
                    stitched_cb.borrow_mut().apply_packed_strip(bytes, area);
                })
                .build()
                .unwrap();
            let mut band_app = App::builder(band_surface)
                .manual_clock()
                .sw_quality(quality)
                .build();
            band_app.with_widget(paint_path_band_cull_probe::view());
            let broot = band_app.spawn_root().bg_color(Color::rgb(14, 18, 26)).id();
            band_app.compose(broot, |cx| {
                ui! {
                    View (width: 64, height: 84) [
                        PathBandCullProbe,
                    ]
                };
            });
            band_app.render().unwrap();
            assert_pixels_eq(
                &stitched.borrow().pixels,
                &expected,
                w,
                h,
                format,
                &format!(
                    "path/stroke early cull format={format:?} quality={quality:?} strip_h={strip_h}"
                ),
            );
        }
    }

    // Fail-closed capability check: gradient paint on a completely off-band path
    // must still report `RenderError::Unsupported(RenderFeature::GradientPaint)`.
    let mut off_band_path = Path::new();
    off_band_path
        .move_to(Point::new(10, 200))
        .line_to(Point::new(30, 200))
        .line_to(Point::new(20, 220))
        .close();
    const GRAD_STOPS: &[GradientStop] = &[
        GradientStop::new(Fixed::ZERO, Color::rgb(255, 0, 0)),
        GradientStop::new(Fixed::ONE, Color::rgb(0, 0, 255)),
    ];
    let grad = Paint::LinearGradient(LinearGradient {
        start: Point::new(0, 0),
        end: Point::new(1, 0),
        stops: std::borrow::Cow::Borrowed(GRAD_STOPS),
        spread: SpreadMode::Pad,
        units: GradientUnits::ObjectBoundingBox,
        transform: Transform::IDENTITY,
    });
    let no_grad = SwRasterizer::BASIC.with_path();
    let clip = Rect::new(0, 0, 32, 16);

    // Off-band FillPath with unsupported gradient must still fail closed.
    {
        use mirui::render::Canvas;

        let mut renderer = no_grad.renderer(Texture::owned(32, 16, ColorFormat::RGBA8888).unwrap());
        renderer.fill_path(&off_band_path, &clip, &grad, 255, FillRule::NonZero);
        assert_eq!(
            Renderer::flush(&mut renderer),
            Err(RenderError::Unsupported(RenderFeature::GradientPaint))
        );
    }

    // Off-band StrokePath with unsupported gradient must still fail closed.
    {
        use mirui::render::Canvas;

        let mut renderer = no_grad.renderer(Texture::owned(32, 16, ColorFormat::RGBA8888).unwrap());
        renderer.stroke_path(
            &off_band_path,
            &clip,
            Fixed::from_int(2),
            &grad,
            255,
            LineCap::Round,
            LineJoin::Round,
            Fixed::from_int(4),
            &[],
        );
        assert_eq!(
            Renderer::flush(&mut renderer),
            Err(RenderError::Unsupported(RenderFeature::GradientPaint))
        );
    }
}

#[mirui::component]
#[derive(Clone, Copy)]
struct PostBadge(Color);

#[mirui::view(component = PostBadge, name = "PostBadge", phase = AfterChildren)]
fn paint_post_badge(badge: component!(), paint: paint!()) {
    let r = paint.padding_rect();
    let bar = Rect::new(
        r.x + r.w - Fixed::from_int(4),
        r.y + Fixed::from_int(2),
        Fixed::from_int(3),
        (r.h - Fixed::from_int(4)).max(Fixed::ZERO),
    );
    paint.draw(&DrawCommand::Fill {
        area: bar,
        transform: paint.transform(),
        quad: paint.quad_for(bar),
        color: badge.0,
        radius: Fixed::ZERO,
        opa: 255,
    });
}

#[test]
fn band_inward_border_outline_and_after_children_match_full_zero_lsb() {
    let (w, h) = (64u16, 48u16);
    let badge_color = Color::rgb(255, 220, 40);
    let outline_color = Color::rgb(240, 40, 200);
    let border_color = Color::rgb(60, 200, 240);
    let child_fill = Color::rgb(30, 140, 70);

    let mut full_app = App::new(FramebufSurface::new(w, h, |_, _| {}));
    full_app.with_widget(paint_post_badge::view());
    let full_root = full_app.spawn_root().id();
    full_app.compose(full_root, move |cx| {
        ui! {
            View (grow: 1.0, bg_color: Color::rgb(12, 14, 18)) {
                View (
                    position: Position::Absolute,
                    left: 4,
                    top: 4,
                    width: 28,
                    height: 36,
                    border: (border_color, 2),
                    border_radius: 4,
                    outline: (outline_color, 1)
                ) [
                    PostBadge(badge_color),
                ] {
                    View (width: Dimension::FULL, height: Dimension::FULL, bg_color: child_fill)
                }
                View (
                    position: Position::Absolute,
                    left: 36,
                    top: 6,
                    width: 22,
                    height: 30,
                    bg_color: child_fill,
                    border: (border_color, 2),
                    outline: (outline_color, 1)
                ) [
                    PostBadge(badge_color),
                ]
            }
        }
    });
    full_app.render().unwrap();

    let band_surface = BandSurface::ping_pong(
        DmaBuf::new(usize::from(w) * 7 * 4),
        DmaBuf::new(usize::from(w) * 7 * 4),
        w,
        h,
        ColorFormat::RGBA8888,
        MockDmaTransport::new(w, h, ColorFormat::RGBA8888),
    )
    .build()
    .unwrap();
    let mut band_app = App::new(band_surface);
    band_app.with_widget(paint_post_badge::view());
    let band_root = band_app.spawn_root().id();
    band_app.compose(band_root, move |cx| {
        ui! {
            View (grow: 1.0, bg_color: Color::rgb(12, 14, 18)) {
                View (
                    position: Position::Absolute,
                    left: 4,
                    top: 4,
                    width: 28,
                    height: 36,
                    border: (border_color, 2),
                    border_radius: 4,
                    outline: (outline_color, 1)
                ) [
                    PostBadge(badge_color),
                ] {
                    View (width: Dimension::FULL, height: Dimension::FULL, bg_color: child_fill)
                }
                View (
                    position: Position::Absolute,
                    left: 36,
                    top: 6,
                    width: 22,
                    height: 30,
                    bg_color: child_fill,
                    border: (border_color, 2),
                    outline: (outline_color, 1)
                ) [
                    PostBadge(badge_color),
                ]
            }
        }
    });
    band_app.render().unwrap();

    let band_px = band_app.backend.transport().pixels();
    assert_eq!(band_px, full_app.backend.pixels());
    // Verify AfterChildren PostBadge painted over child fill in container:
    // container padding_rect = (6, 6, 24, 32), bar = (26, 8, 3, 28) -> (27, 12) is badge_color.
    let px = |x: usize, y: usize| {
        let i = (y * usize::from(w) + x) * 4;
        Color::rgba(band_px[i], band_px[i + 1], band_px[i + 2], band_px[i + 3])
    };
    assert_eq!(px(27, 12), badge_color);
    // Container outline at outer edge (10, 4) painted over border.
    assert_eq!(px(10, 4), outline_color);
}
