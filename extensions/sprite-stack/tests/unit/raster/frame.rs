use super::*;

#[test]
fn large_viewports_reserve_the_full_rotated_diagonal() {
    assert_eq!(
        super::super::sheet_side(6000, 8000, Fixed::from_int(4000)),
        10004
    );
    assert_eq!(super::super::sheet_side(60000, 65000, Fixed::ZERO), 143184);
}

#[test]
fn roll_bounds_cover_every_output_corner_in_all_quadrants() {
    for (width, height) in [
        (8, 8),
        (32, 32),
        (128, 128),
        (128, 64),
        (64, 128),
        (127, 113),
    ] {
        for degrees in (-360..360).step_by(5) {
            let angle = Fixed::from_int(degrees) * Fixed::PI / 180;
            let pivot = (Fixed::from_int(height as i32) * Fixed::from_ratio(34, 100)).round();
            let mapping = RollMapping::new(
                [width, height],
                pivot,
                Some((Fixed::sin_rad(angle), Fixed::cos_rad(angle))),
            );
            for y in (0..height).step_by(TILE_SIDE) {
                for x in (0..width).step_by(TILE_SIDE) {
                    let right = (x + TILE_SIDE).min(width) - 1;
                    let bottom = (y + TILE_SIDE).min(height) - 1;
                    let corners = [[x, y], [right, y], [x, bottom], [right, bottom]]
                        .map(|[x, y]| mapping.source_at(x as i32, y as i32));
                    let low = [
                        corners.iter().map(|p| p[0]).min().unwrap() - 2,
                        corners.iter().map(|p| p[1]).min().unwrap() - 2,
                    ];
                    for point in corners {
                        assert!(
                            point[0] >= mapping.bounds[0]
                                && point[1] >= mapping.bounds[1]
                                && point[0] < mapping.bounds[2]
                                && point[1] < mapping.bounds[3],
                            "{width}x{height} at {degrees}: {point:?} outside {:?}",
                            mapping.bounds
                        );
                        assert!(
                            point[0] > low[0]
                                && point[1] > low[1]
                                && point[0] < low[0] + SOURCE_SIDE as i32 - 1
                                && point[1] < low[1] + SOURCE_SIDE as i32 - 1
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn rows_stop_at_the_first_failed_scene_tile() {
    let mut output = Frame::new(9, 11).unwrap();
    let mut workspace = Workspace::new(9, 4).unwrap();
    let mut calls = 0;
    let result = workspace.render_rows(&mut output, |tile| {
        calls += 1;
        if calls == 2 {
            return Err(RenderError::InvalidGeometry);
        }
        tile.color.bytes.fill(42);
        Ok(())
    });
    assert!(matches!(result, Err(RenderError::InvalidGeometry)));
    assert_eq!(calls, 2);
    let pixels = output.texture.read_pixels().unwrap();
    assert!(pixels.bytes()[..4 * 9 * 4].iter().all(|v| *v == 42));
    assert!(pixels.bytes()[4 * 9 * 4..].iter().all(|v| *v == 0));
}

#[test]
fn opaque_overlay_skips_scene_tiles_and_effect_queries_share_a_depth_tile() {
    struct Solid;
    impl FrameOverlay for Solid {
        fn covers(&self, _: [i32; 4], _: &mut [u8]) -> bool {
            true
        }
        fn paint(&self, canvas: &mut Canvas<'_>) {
            let [left, top, right, bottom] = canvas.clip;
            for y in top..bottom {
                for x in left..right {
                    canvas.point(x, y, 0xff00_00ff);
                }
            }
        }
    }
    struct Sample(Option<[i32; 2]>);
    impl DepthQuery for Sample {
        fn next_point(&self) -> Option<[i32; 2]> {
            self.0
        }
        fn resolve(&mut self, tile: &SceneCanvas<'_, '_>) {
            if let Some([x, y]) = self.0
                && tile.sample_depth(x, y).is_some()
            {
                self.0 = None;
            }
        }
    }
    let mapping = RollMapping::new([65, 42], Fixed::ZERO, None);
    let mut workspace = CameraWorkspace::new([65, 42], Fixed::ZERO, true).unwrap();
    for format in [
        ColorFormat::RGBA8888,
        ColorFormat::RGB565,
        ColorFormat::RGB565Swapped,
    ] {
        let mut output = Frame::with_format(65, 42, format).unwrap();
        workspace
            .render(
                &mut output,
                &mapping,
                Some(&Solid),
                |_| panic!("covered scene drawn"),
                |_| Ok(()),
            )
            .unwrap();
        let packed = format
            .pack(&mirui::types::Color::rgb(255, 0, 0))
            .to_le_bytes();
        let bpp = format.bytes_per_pixel();
        let pixels = output.texture.read_pixels().unwrap();
        assert!(
            pixels
                .bytes()
                .chunks_exact(bpp)
                .all(|p| p == &packed[..bpp])
        );
    }
    let mut queries = [Sample(Some([4, 5])), Sample(Some([40, 39]))];
    let mut fills = 0;
    workspace
        .finish_depth_queries(&mapping, &mut queries, |tile, _| {
            tile.clear_depth();
            fills += 1;
            Ok(())
        })
        .unwrap();
    assert_eq!(fills, 1);
    assert!(queries.iter().all(|sample| sample.next_point().is_none()));
}

#[test]
fn post_tile_sees_rendered_depth_in_color_pass_and_skips_depth_pass() {
    use core::cell::Cell;

    struct Stylize {
        calls: Cell<u32>,
    }

    impl SceneLayers for Stylize {
        fn background(&self, tile: &mut SceneCanvas<'_, '_>) {
            for px in tile.color.bytes.chunks_exact_mut(4) {
                px.copy_from_slice(&[10, 20, 30, 255]);
            }
        }

        fn post_tile(&self, tile: &mut SceneCanvas<'_, '_>) {
            self.calls.set(self.calls.get() + 1);
            for (px, &d) in tile.color.bytes.chunks_exact_mut(4).zip(tile.depth.iter()) {
                if d < Fixed::MAX {
                    px.copy_from_slice(&[250, 240, 230, 255]);
                }
            }
        }
    }

    let layers = Stylize {
        calls: Cell::new(0),
    };
    let mut output = Frame::new(4, 4).unwrap();
    let mut workspace = Workspace::new(4, 4).unwrap();

    workspace
        .render_rows(&mut output, |tile| {
            draw_layers_with_objects(&layers, tile, FramePass::Color, |tile, styled| {
                if styled {
                    tile.depth[0] = Fixed::from_int(5);
                }
                Ok(())
            })
        })
        .unwrap();
    assert_eq!(layers.calls.get(), 1);
    let pixels = output.texture.read_pixels().unwrap();
    assert_eq!(&pixels.bytes()[0..4], &[250, 240, 230, 255]);
    assert_eq!(&pixels.bytes()[4..8], &[10, 20, 30, 255]);

    workspace
        .render_rows(&mut output, |tile| {
            draw_layers(
                &layers,
                tile,
                FramePass::Depth {
                    limit: Fixed::from_int(20),
                },
            )
        })
        .unwrap();
    assert_eq!(layers.calls.get(), 1);
}

#[test]
fn translucent_runs_after_opaque_before_post_tile_only_in_color_pass_and_matches_across_tiles() {
    use super::super::BlendMode;
    use core::cell::Cell;

    struct TranslucentScene {
        projection: Projection,
        translucent_calls: Cell<u32>,
        saw_opaque_depth: Cell<bool>,
        order: Cell<u32>,
    }

    impl SceneLayers for TranslucentScene {
        fn background(&self, tile: &mut SceneCanvas<'_, '_>) {
            for px in tile.color.bytes.chunks_exact_mut(4) {
                px.copy_from_slice(&[18, 22, 30, 255]);
            }
        }

        fn objects(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
            // Opaque wall at depth = 12 crossing tile boundary x = 32 and y = 32.
            let z = Fixed::from_int(12);
            crate::raster::quads::draw_quad(
                tile,
                &self.projection,
                [
                    [Fixed::from_int(-6), z, Fixed::from_int(-14)],
                    [Fixed::from_int(6), z, Fixed::from_int(-14)],
                    [Fixed::from_int(6), z, Fixed::from_int(14)],
                    [Fixed::from_int(-6), z, Fixed::from_int(14)],
                ],
                u32::from_le_bytes([60, 90, 140, 255]),
            );
            Ok(())
        }

        fn translucent(&self, tile: &mut SceneCanvas<'_, '_>) {
            self.translucent_calls.set(self.translucent_calls.get() + 1);
            if self.order.get() == 0 {
                self.order.set(1);
            }
            if tile.depth.iter().any(|&d| d < Fixed::MAX) {
                self.saw_opaque_depth.set(true);
            }
            // Translucent 3D laser crossing the 32x32 tile boundary AND the opaque wall.
            tile.draw_depth_segment(
                &self.projection,
                [
                    Fixed::from_int(-20),
                    Fixed::from_int(4),
                    Fixed::from_int(-10),
                ],
                [
                    Fixed::from_int(20),
                    Fixed::from_int(20),
                    Fixed::from_int(10),
                ],
                Fixed::from_int(5),
                u32::from_le_bytes([255, 100, 40, 140]),
                BlendMode::SourceOver,
                Fixed::ZERO,
                false,
            );
            // Translucent textured glass panel crossing tile boundaries.
            tile.draw_textured_quad(
                &self.projection,
                [
                    [
                        Fixed::from_int(-16),
                        Fixed::from_int(8),
                        Fixed::from_int(-8),
                    ],
                    [
                        Fixed::from_int(16),
                        Fixed::from_int(16),
                        Fixed::from_int(-8),
                    ],
                    [Fixed::from_int(16), Fixed::from_int(16), Fixed::from_int(8)],
                    [Fixed::from_int(-16), Fixed::from_int(8), Fixed::from_int(8)],
                ],
                [
                    [mirui::types::Fixed64::ZERO, mirui::types::Fixed64::ZERO],
                    [
                        mirui::types::Fixed64::from_int(32),
                        mirui::types::Fixed64::ZERO,
                    ],
                    [
                        mirui::types::Fixed64::from_int(32),
                        mirui::types::Fixed64::from_int(32),
                    ],
                    [
                        mirui::types::Fixed64::ZERO,
                        mirui::types::Fixed64::from_int(32),
                    ],
                ],
                BlendMode::Additive,
                Fixed::ZERO,
                false,
                |u, v, _| {
                    let stripe = ((u.to_int() + v.to_int()) & 4) != 0;
                    if stripe {
                        u32::from_le_bytes([40, 120, 80, 96])
                    } else {
                        u32::from_le_bytes([10, 40, 80, 64])
                    }
                },
            );
        }

        fn post_tile(&self, _tile: &mut SceneCanvas<'_, '_>) {
            assert_eq!(self.order.get(), 1, "post_tile must run after translucent");
        }
    }

    let size = [72, 72];
    let projection = Projection {
        perspective: mirui::types::Fixed64::from_ratio(1, 60),
        slope: Fixed::ZERO,
        scale: Fixed::from_int(2),
        center: [Fixed::from_int(36), Fixed::from_int(36)],
    };

    for rotation in [
        None,
        Some((
            Fixed::sin_deg(Fixed::from_int(15)),
            Fixed::cos_deg(Fixed::from_int(15)),
        )),
    ] {
        let mapping = RollMapping::new(size, Fixed::from_int(36), rotation);
        let mut proj = projection;
        if mapping.rolled {
            proj.center = mapping.projection_center(proj.center);
        }

        // Full output vs Bounded tiled output must be bit-for-bit identical (zero seams).
        let render_mode = |bounded: bool| {
            let scene = TranslucentScene {
                projection: proj,
                translucent_calls: Cell::new(0),
                saw_opaque_depth: Cell::new(false),
                order: Cell::new(0),
            };
            let mut ws = CameraWorkspace::new(size, Fixed::from_int(36), bounded).unwrap();
            let mut out = Frame::new(size[0], size[1]).unwrap();
            ws.render_layers(&mut out, &mapping, None, &scene, &mut ())
                .unwrap();
            assert!(scene.translucent_calls.get() > 0);
            assert!(scene.saw_opaque_depth.get());

            // Steady-state re-render must perform 0 heap allocations.
            let allocs = crate::allocations::tracked_allocations(|| {
                ws.render_layers(&mut out, &mapping, None, &scene, &mut ())
                    .unwrap();
            });
            assert_eq!(allocs, 0, "translucent render_layers must not allocate");

            // Depth pass must NEVER invoke translucent().
            let before = scene.translucent_calls.get();
            let mut depth_out = Frame::new(8, 8).unwrap();
            let mut depth_ws = Workspace::new(8, 8).unwrap();
            depth_ws
                .render_rows(&mut depth_out, |tile| {
                    draw_layers(
                        &scene,
                        tile,
                        FramePass::Depth {
                            limit: Fixed::from_int(30),
                        },
                    )
                })
                .unwrap();
            assert_eq!(
                scene.translucent_calls.get(),
                before,
                "FramePass::Depth must skip translucent()"
            );
            out.texture.read_pixels().unwrap().bytes().to_vec()
        };

        let full_pixels = render_mode(false);
        let bounded_pixels = render_mode(true);
        assert_eq!(
            full_pixels, bounded_pixels,
            "Full and Bounded tiled rendering must be pixel-identical across translucent tile seams (rolled={})",
            mapping.rolled
        );
    }
}
