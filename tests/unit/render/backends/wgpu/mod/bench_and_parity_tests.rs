use super::*;
use crate::render::texture::ColorFormat;
use crate::surface::wgpu_surface::WgpuDeviceContext;
use crate::surface::{DisplayInfo, InputEvent, Surface};
use alloc::sync::Arc;
use std::time::Instant;

static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct HeadlessWgpuSurface {
    context: Arc<WgpuDeviceContext>,
    target: wgpu::Texture,
    msaa: Option<wgpu::Texture>,
    width: u16,
    height: u16,
    scale: Fixed,
    samples: u32,
}

impl HeadlessWgpuSurface {
    fn new(width: u16, height: u16, scale: Fixed, samples: u32) -> Option<Self> {
        let ctx = crate::test_support::WgpuTestContext::try_default("headless wgpu surface")?;
        let context = ctx.into_device_context();
        let target = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mirui-headless-target"),
            size: wgpu::Extent3d {
                width: u32::from(width),
                height: u32::from(height),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let msaa = (samples > 1).then(|| {
            context.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("mirui-headless-msaa"),
                size: wgpu::Extent3d {
                    width: u32::from(width),
                    height: u32::from(height),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        });
        Some(Self {
            context,
            target,
            msaa,
            width,
            height,
            scale,
            samples,
        })
    }

    fn viewport(&self) -> Viewport {
        Viewport::new(self.width, self.height, self.scale)
    }

    fn readback_all(&self) -> alloc::vec::Vec<u8> {
        readback_pixels(
            &self.context.device,
            &self.context.queue,
            &self.target,
            PhysicalRect::from_size(self.width, self.height),
        )
        .expect("headless readback must succeed")
    }
}

impl Surface for HeadlessWgpuSurface {
    fn display_info(&self) -> DisplayInfo {
        DisplayInfo::new(self.width, self.height, self.scale, ColorFormat::RGBA8888)
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        None
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }
}

impl WgpuTarget for HeadlessWgpuSurface {
    fn state(&self) -> Option<&crate::surface::wgpu_surface::WgpuState> {
        None
    }

    fn state_mut(&mut self) -> Option<&mut crate::surface::wgpu_surface::WgpuState> {
        None
    }

    fn frame_texture(&self) -> Option<&wgpu::SurfaceTexture> {
        None
    }

    fn device_context(&self) -> Option<&Arc<WgpuDeviceContext>> {
        Some(&self.context)
    }

    fn target_extent(&self) -> Option<(u32, u32)> {
        Some((u32::from(self.width), u32::from(self.height)))
    }

    fn target_samples(&self) -> u32 {
        self.samples
    }

    fn frame_attachments(&self) -> Option<(wgpu::TextureView, Option<wgpu::TextureView>)> {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let msaa_view = self
            .msaa
            .as_ref()
            .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()));
        Some((view, msaa_view))
    }
}

fn make_glyphs(font: &Font, text: &str) -> alloc::vec::Vec<textflow::shaping::PositionedGlyph> {
    let mut x = 0i32;
    text.chars()
        .filter_map(|ch| {
            let gid = font.map_char(ch)?;
            let glyph = textflow::shaping::PositionedGlyph::new(
                gid,
                textflow::shaping::FlowPoint { x, y: 0 },
            );
            x += 8 * 256;
            Some(glyph)
        })
        .collect()
}

fn make_checker_texture(size: u16, a: Color, b: Color) -> Texture<'static> {
    let mut tex = Texture::owned(size, size, ColorFormat::RGBA8888).unwrap();
    {
        let mut pixels = tex.pixels_mut().unwrap();
        for y in 0..size {
            for x in 0..size {
                let c = if ((x / 4) + (y / 4)) % 2 == 0 { a } else { b };
                pixels.set_pixel(i32::from(x), i32::from(y), &c);
            }
        }
    }
    tex
}

#[test]
fn headless_renderer_pixel_parity_covers_fills_borders_blits_glyphs_and_paths() {
    let _gpu = GPU.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(mut surface) = HeadlessWgpuSurface::new(256, 256, Fixed::from_int(2), 4) else {
        return;
    };
    let viewport = surface.viewport();
    let clip = Rect::new(0, 0, 128, 128);
    let icon = make_checker_texture(16, Color::rgb(20, 200, 120), Color::rgb(20, 80, 220));
    let font = Font::default();
    let glyphs = make_glyphs(&font, "HI");
    let mut triangle = Path::new();
    triangle
        .move_to(Point::new(80, 80))
        .line_to(Point::new(116, 80))
        .line_to(Point::new(98, 116))
        .close();
    let mut factory = WgpuRendererFactory::new();

    {
        let mut renderer = <WgpuRendererFactory as FullFrameFactory<HeadlessWgpuSurface>>::make(
            &mut factory,
            &mut surface,
            &viewport,
        );
        // 1. Clear full surface to dark slate.
        renderer.clear(&PhysicalRect::from_size(256, 256), &Color::rgb(16, 24, 32));
        // 2. Square opaque fill at logical (4, 4, 24, 24) -> physical (8..56, 8..56).
        renderer.fill_rect(
            &Rect::new(4, 4, 24, 24),
            &clip,
            &Color::rgb(220, 40, 40),
            Fixed::ZERO,
            255,
        );
        // 3. Rounded fill at logical (34, 4, 28, 28), radius 10 -> corners untouched, center solid.
        renderer.fill_rect(
            &Rect::new(34, 4, 28, 28),
            &clip,
            &Color::rgb(40, 180, 90),
            Fixed::from_int(10),
            255,
        );
        // 4. Square 1 lpx border at logical (68, 4, 24, 24) -> physical 2px border at 2x Retina.
        renderer.stroke_rect(
            &Rect::new(68, 4, 24, 24),
            &clip,
            Fixed::ONE,
            &Color::rgb(240, 210, 40),
            Fixed::ZERO,
            255,
        );
        // 5. Rounded 2 lpx border at logical (98, 4, 24, 24), radius 8.
        renderer.stroke_rect(
            &Rect::new(98, 4, 24, 24),
            &clip,
            Fixed::from_int(2),
            &Color::rgb(80, 160, 250),
            Fixed::from_int(8),
            255,
        );
        // 6. Thick border (2 * width >= min(w, h)) -> solid outer rounded rect at (4, 38, 20, 20).
        renderer.stroke_rect(
            &Rect::new(4, 38, 20, 20),
            &clip,
            Fixed::from_int(10),
            &Color::rgb(200, 90, 220),
            Fixed::from_int(4),
            255,
        );
        // 7. Cached texture blit at logical (34, 38, 24, 24).
        renderer.blit(
            &icon,
            &Rect::new(0, 0, 16, 16),
            Point::new(34, 38),
            Point::new(24, 24),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        // 8. Glyph run at logical (4, 72).
        renderer.draw_glyph_run(
            &Point::new(4, 72),
            &glyphs,
            &font,
            &clip,
            &Color::rgb(255, 255, 255),
            255,
        );
        // 9. FillPath triangle at logical (80..116, 80..116).
        renderer.fill_path(
            &triangle,
            &clip,
            &Paint::Color(Color::rgb(250, 120, 40)),
            255,
            FillRule::NonZero,
        );
        // 10. Projected QuadSdf fill at logical (4, 96, 24, 20).
        let q_area = Rect::new(4, 96, 24, 20);
        let q = [
            Point::new(6, 96),
            Point::new(26, 96),
            Point::new(28, 116),
            Point::new(4, 116),
        ];
        renderer.fill_quad_inner(
            &q_area,
            &q,
            Fixed::ZERO,
            &clip,
            &Color::rgb(50, 220, 220),
            255,
        );
        Renderer::flush(&mut renderer).unwrap();
    }

    let pixels = surface.readback_all();
    let px = |x: usize, y: usize| -> [u8; 4] {
        let idx = (y * 256 + x) * 4;
        [
            pixels[idx],
            pixels[idx + 1],
            pixels[idx + 2],
            pixels[idx + 3],
        ]
    };

    // Background clear
    assert_eq!(px(1, 1), [16, 24, 32, 255]);
    // 2. Square fill interior
    assert_eq!(px(30, 30), [220, 40, 40, 255]);
    // 3. Rounded fill corner stays background, center is green
    assert_eq!(px(68, 8), [16, 24, 32, 255]);
    assert_eq!(px(96, 36), [40, 180, 90, 255]);
    // 4. Square 1 lpx border (2 physical px at 2x): top edge at y=8,9 is yellow, interior y=16 is bg
    assert!(
        px(160, 8)[0] > 200 && px(160, 8)[1] > 180,
        "top outer border pixel: {:?}",
        px(160, 8)
    );
    assert!(
        px(160, 9)[0] > 200 && px(160, 9)[1] > 180,
        "top inner border pixel: {:?}",
        px(160, 9)
    );
    assert_eq!(px(160, 32), [16, 24, 32, 255]);
    // 5. Rounded 2 lpx border: outer corner untouched, top edge blue, center untouched
    assert_eq!(px(196, 8), [16, 24, 32, 255]);
    assert!(
        px(220, 10)[2] > 200,
        "rounded border edge: {:?}",
        px(220, 10)
    );
    assert_eq!(px(220, 32), [16, 24, 32, 255]);
    // 6. Thick border fills center solidly (no center-line hole)
    assert_eq!(px(28, 96), [200, 90, 220, 255]);
    // 7. Blit checker sampled
    assert_eq!(px(72, 80), [20, 200, 120, 255]);
    // 8. Glyph run painted white pixels inside logical (4..24, 72..84) -> physical (8..48, 144..168)
    let glyph_lit = (144..168)
        .flat_map(|y| (8..48).map(move |x| px(x, y)))
        .filter(|p| p[0] > 180 && p[1] > 180 && p[2] > 180)
        .count();
    assert!(glyph_lit > 10, "expected glyph pixels, found {glyph_lit}");
    // 9. FillPath triangle center (logical 98, 94 -> physical 196, 188)
    assert_eq!(px(196, 188), [250, 120, 40, 255]);
    // 10. Projected QuadSdf center (logical 16, 106 -> physical 32, 212)
    assert_eq!(px(32, 212), [50, 220, 220, 255]);
}

#[test]
fn instanced_rects_borders_and_glyphs_coalesce_and_reuse_device_workspace() {
    let _gpu = GPU.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(mut surface) = HeadlessWgpuSurface::new(256, 256, Fixed::from_int(2), 1) else {
        return;
    };
    let viewport = surface.viewport();
    let clip = Rect::new(0, 0, 128, 128);
    let font = Font::default();
    let glyphs = make_glyphs(&font, "ABCD");
    let icon = make_checker_texture(16, Color::rgb(20, 200, 120), Color::rgb(20, 80, 220));
    let mut factory = WgpuRendererFactory::new();

    // Frame 1: warm device workspace, pipeline cache, and bind groups.
    {
        let mut renderer = <WgpuRendererFactory as FullFrameFactory<HeadlessWgpuSurface>>::make(
            &mut factory,
            &mut surface,
            &viewport,
        );
        for i in 0..50i32 {
            let area = Rect::new((i % 10) * 12, (i / 10) * 12, 10, 10);
            renderer.fill_rect(
                &area,
                &clip,
                &Color::rgb(40, 80, 120),
                Fixed::from_int(2),
                255,
            );
            renderer.stroke_rect(
                &area,
                &clip,
                Fixed::ONE,
                &Color::rgb(200, 210, 220),
                Fixed::from_int(2),
                255,
            );
        }
        // All 100 interleaved fills + borders inside the same clip coalesce into 1 DrawOp.
        assert_eq!(renderer.factory.frame.as_ref().unwrap().ops.len(), 1);
        assert_eq!(
            renderer.factory.frame.as_ref().unwrap().ops[0].instance_count,
            100
        );

        for i in 0..5i32 {
            renderer.draw_glyph_run(
                &Point::new(4, 70 + i * 10),
                &glyphs,
                &font,
                &clip,
                &Color::rgb(240, 240, 240),
                255,
            );
        }
        // Consecutive same-style glyph runs coalesce into 1 DrawOp (20 glyph instances).
        assert_eq!(renderer.factory.frame.as_ref().unwrap().ops.len(), 2);
        assert_eq!(
            renderer.factory.frame.as_ref().unwrap().ops[1].instance_count,
            20
        );

        renderer.blit(
            &icon,
            &Rect::new(0, 0, 16, 16),
            Point::new(80, 80),
            Point::new(16, 16),
            &clip,
            255,
            Fixed::ZERO,
            CompositeMode::SourceOver,
        );
        assert_eq!(renderer.factory.frame.as_ref().unwrap().ops.len(), 3);
        Renderer::flush(&mut renderer).unwrap();
    }

    // Frame workspace GPU buffers survive renderer drop and are reused across frames.
    let viewport_buf = factory.frame.as_ref().unwrap().viewport_buf.clone();
    let uniform_buf = factory.frame.as_ref().unwrap().uniforms.buffer.clone();
    assert!(factory.frame.as_ref().unwrap().target.is_none());

    // Frame 2: verify exact buffer reuse and identical coalescing.
    {
        let mut renderer = <WgpuRendererFactory as FullFrameFactory<HeadlessWgpuSurface>>::make(
            &mut factory,
            &mut surface,
            &viewport,
        );
        for i in 0..20i32 {
            let area = Rect::new(i * 5, 4, 4, 4);
            renderer.fill_rect(&area, &clip, &Color::rgb(90, 130, 180), Fixed::ZERO, 255);
            renderer.stroke_rect(
                &area,
                &clip,
                Fixed::ONE,
                &Color::rgb(255, 255, 255),
                Fixed::ZERO,
                255,
            );
        }
        assert_eq!(renderer.factory.frame.as_ref().unwrap().ops.len(), 1);
        assert_eq!(
            renderer.factory.frame.as_ref().unwrap().ops[0].instance_count,
            40
        );
        Renderer::flush(&mut renderer).unwrap();
    }

    assert_eq!(factory.frame.as_ref().unwrap().viewport_buf, viewport_buf);
    assert_eq!(factory.frame.as_ref().unwrap().uniforms.buffer, uniform_buf);
}

#[test]
fn mid_pass_arena_rollover_flushes_cleanly_and_resets_glyph_coalesce() {
    let _gpu = GPU.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(mut surface) = HeadlessWgpuSurface::new(256, 256, Fixed::from_int(2), 1) else {
        return;
    };
    let viewport = surface.viewport();
    let clip = Rect::new(0, 0, 128, 128);
    let font = Font::default();
    let top_glyphs = make_glyphs(&font, "MMMMMMMMMMMMMMMMMMMM"); // 20 glyphs
    let bottom_glyphs = make_glyphs(&font, "WWWW");
    let mut factory = WgpuRendererFactory::new();

    {
        let mut renderer = <WgpuRendererFactory as FullFrameFactory<HeadlessWgpuSurface>>::make(
            &mut factory,
            &mut surface,
            &viewport,
        );
        renderer.clear(&PhysicalRect::from_size(256, 256), &Color::rgb(12, 14, 18));

        // 220 runs * 20 glyphs = 4,400 glyphs > GLYPH_BUFFER_CAPACITY (4,096),
        // forcing an automatic mid-pass flush_ops rollover inside draw_glyph_run.
        for _ in 0..220 {
            renderer.draw_glyph_run(
                &Point::new(4, 10),
                &top_glyphs,
                &font,
                &clip,
                &Color::rgb(240, 120, 60),
                255,
            );
        }
        // After rollover, only the remainder glyphs live in the post-rollover pass.
        let post_rollover_ops = renderer.factory.frame.as_ref().unwrap().ops.len();
        assert_eq!(post_rollover_ops, 1);
        assert!(
            renderer.factory.frame.as_ref().unwrap().ops[0].instance_count < 4_400,
            "expected mid-pass glyph arena rollover to flush earlier instances"
        );

        // Paint a distinct band below the top line to confirm post-rollover draws
        // still attach to the same render target with LoadOp::Load.
        renderer.draw_glyph_run(
            &Point::new(8, 84),
            &bottom_glyphs,
            &font,
            &clip,
            &Color::rgb(60, 220, 240),
            255,
        );
        Renderer::flush(&mut renderer).unwrap();
    }

    let pixels = surface.readback_all();
    let px = |x: usize, y: usize| -> [u8; 4] {
        let idx = (y * 256 + x) * 4;
        [
            pixels[idx],
            pixels[idx + 1],
            pixels[idx + 2],
            pixels[idx + 3],
        ]
    };

    // Pre-rollover top glyphs (orange) survived the mid-pass flush.
    let top_lit = (20..48)
        .flat_map(|y| (8..240).map(move |x| px(x, y)))
        .filter(|p| p[0] > 180 && p[2] < 120)
        .count();
    assert!(
        top_lit > 20,
        "pre-rollover glyphs missing after rollover: {top_lit}"
    );

    // Post-rollover bottom glyphs (cyan) rendered cleanly on top of LoadOp::Load.
    let bottom_lit = (168..204)
        .flat_map(|y| (16..120).map(move |x| px(x, y)))
        .filter(|p| p[2] > 180 && p[0] < 120)
        .count();
    assert!(
        bottom_lit > 10,
        "post-rollover glyphs missing after rollover: {bottom_lit}"
    );
}

#[test]
#[ignore = "solo performance benchmark; run with -- --ignored --nocapture"]
fn bench_large_desktop_ui_frame() {
    let _gpu = GPU.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some(mut surface) = HeadlessWgpuSurface::new(2560, 1600, Fixed::from_int(2), 4) else {
        return;
    };
    let viewport = surface.viewport();
    let icons = [
        make_checker_texture(32, Color::rgb(90, 180, 255), Color::rgb(30, 60, 120)),
        make_checker_texture(32, Color::rgb(255, 160, 90), Color::rgb(120, 60, 30)),
        make_checker_texture(32, Color::rgb(120, 230, 150), Color::rgb(30, 90, 50)),
        make_checker_texture(32, Color::rgb(230, 120, 210), Color::rgb(90, 30, 80)),
    ];
    let font = Font::default();
    let glyphs = make_glyphs(&font, "Inspector Node 0123");
    let mut path = Path::new();
    path.move_to(Point::new(0, 0))
        .line_to(Point::new(14, 7))
        .line_to(Point::new(0, 14))
        .close();

    let clips = [
        Rect::new(0, 0, 1280, 44),     // toolbar
        Rect::new(0, 44, 240, 728),    // sidebar
        Rect::new(240, 44, 760, 728),  // main canvas
        Rect::new(1000, 44, 280, 728), // inspector
        Rect::new(0, 772, 1280, 28),   // status bar
    ];

    let mut factory = WgpuRendererFactory::new();
    let render_one =
        |factory: &mut WgpuRendererFactory, surface: &mut HeadlessWgpuSurface| -> usize {
            let mut renderer = <WgpuRendererFactory as FullFrameFactory<HeadlessWgpuSurface>>::make(
                factory, surface, &viewport,
            );
            renderer.clear(
                &PhysicalRect::from_size(2560, 1600),
                &Color::rgb(18, 20, 26),
            );

            // 1,200 fills + 400 borders interleaved across 5 UI panels (like real cards/rows/controls)
            for (panel, &clip) in clips.iter().enumerate() {
                let base_x = clip.x.to_int();
                let base_y = clip.y.to_int();
                for i in 0..240usize {
                    let x = base_x + ((i % 12) as i32) * 20;
                    let y = base_y + ((i / 12) as i32) * 28;
                    let area = Rect::new(x, y, 18, 22);
                    let radius = if i % 2 == 0 {
                        Fixed::from_int(6)
                    } else {
                        Fixed::ZERO
                    };
                    renderer.fill_rect(
                        &area,
                        &clip,
                        &Color::rgb(32 + (i % 40) as u8, 36 + (panel * 10) as u8, 48),
                        radius,
                        255,
                    );
                    if i % 3 == 0 {
                        renderer.stroke_rect(
                            &area,
                            &clip,
                            Fixed::ONE,
                            &Color::rgb(80, 110, 160),
                            radius,
                            220,
                        );
                    }
                }
            }

            // 150 cached icon blits across panels
            for i in 0..150usize {
                let clip = clips[i % 5];
                let tex = &icons[i % icons.len()];
                let x = clip.x.to_int() + ((i % 10) as i32) * 22;
                let y = clip.y.to_int() + ((i / 10) as i32) * 22;
                renderer.blit(
                    tex,
                    &Rect::new(0, 0, 32, 32),
                    Point::new(x, y),
                    Point::new(16, 16),
                    &clip,
                    255,
                    if i % 4 == 0 {
                        Fixed::from_int(4)
                    } else {
                        Fixed::ZERO
                    },
                    CompositeMode::SourceOver,
                );
            }

            // 200 glyph runs (19 glyphs each = 3,800 glyphs/frame)
            for i in 0..200usize {
                let clip = clips[1 + (i % 3)];
                let x = clip.x.to_int() + 8 + ((i % 2) as i32) * 160;
                let y = clip.y.to_int() + 8 + ((i / 2) as i32) * 14;
                renderer.draw_glyph_run(
                    &Point::new(x, y),
                    &glyphs,
                    &font,
                    &clip,
                    &Color::rgb(220, 226, 236),
                    255,
                );
            }

            // 20 small vector paths + 10 projected quads
            for i in 0..20usize {
                let clip = clips[2];
                let cmd = DrawCommand::FillPath {
                    path: &path,
                    transform: Transform::translate(
                        Fixed::from_int(260 + (i as i32) * 24),
                        Fixed::from_int(60),
                    ),
                    paint: &Paint::Color(Color::rgb(100, 200, 240)),
                    opa: 255,
                    fill_rule: FillRule::NonZero,
                };
                renderer.draw(&cmd, &clip, None);
            }
            for i in 0..10usize {
                let clip = clips[2];
                let x = 260 + (i as i32) * 48;
                let area = Rect::new(x, 120, 40, 28);
                let q = [
                    Point::new(x + 2, 120),
                    Point::new(x + 38, 122),
                    Point::new(x + 40, 148),
                    Point::new(x, 146),
                ];
                renderer.fill_quad_inner(
                    &area,
                    &q,
                    Fixed::from_int(4),
                    &clip,
                    &Color::rgb(70, 90, 140),
                    255,
                );
            }

            let ops = renderer
                .factory
                .frame
                .as_ref()
                .map_or(0, |frame| frame.ops.len());
            Renderer::flush(&mut renderer).unwrap();
            ops
        };

    // Warmup 5 frames
    for _ in 0..5 {
        let _ = render_one(&mut factory, &mut surface);
        let _ = surface
            .context
            .device
            .poll(wgpu::PollType::wait_indefinitely());
    }

    let mut cpu_ms = std::vec::Vec::with_capacity(40);
    let mut total_ms = std::vec::Vec::with_capacity(40);
    let mut last_ops = 0usize;
    let mut allocs_steady = 0usize;
    for frame_idx in 0..40usize {
        let t0 = Instant::now();
        let ops = if frame_idx == 20 {
            let mut recorded_ops = 0usize;
            allocs_steady = crate::test_support::tracked_allocations(|| {
                recorded_ops = render_one(&mut factory, &mut surface);
            });
            recorded_ops
        } else {
            render_one(&mut factory, &mut surface)
        };
        let t_cpu = t0.elapsed();
        let _ = surface
            .context
            .device
            .poll(wgpu::PollType::wait_indefinitely());
        let t_total = t0.elapsed();
        cpu_ms.push(t_cpu.as_secs_f64() * 1000.0);
        total_ms.push(t_total.as_secs_f64() * 1000.0);
        last_ops = ops;
    }
    cpu_ms.sort_by(|a, b| a.total_cmp(b));
    total_ms.sort_by(|a, b| a.total_cmp(b));
    let med_cpu = cpu_ms[cpu_ms.len() / 2];
    let p95_cpu = cpu_ms[(cpu_ms.len() * 95) / 100];
    let med_tot = total_ms[total_ms.len() / 2];
    let p95_tot = total_ms[(total_ms.len() * 95) / 100];
    std::eprintln!(
        "[wgpu-bench] backend={:?} profile={} ops={} steady_allocs={} cpu_med={:.3}ms cpu_p95={:.3}ms total_med={:.3}ms total_p95={:.3}ms",
        surface.context.adapter.get_info().backend,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        last_ops,
        allocs_steady,
        med_cpu,
        p95_cpu,
        med_tot,
        p95_tot,
    );

    let pixels = surface.readback_all();
    assert!(
        pixels.chunks_exact(4).any(|p| p != [18, 20, 26, 255]),
        "benchmark frame must render visible non-background pixels"
    );
}
