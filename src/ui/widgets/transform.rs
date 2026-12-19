use crate::types::Transform;

/// Per-entity 2D affine. Absent = identity, zero cost.
/// Update through `commands.set::<prop::Transform>(entity, transform)` to invalidate visual output without changing layout.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WidgetTransform(pub Transform);

impl crate::ecs::Component for WidgetTransform {}

impl From<Transform> for WidgetTransform {
    fn from(t: Transform) -> Self {
        Self(t)
    }
}

#[cfg(test)]
mod tests {
    use crate::anim::SNAPPY;
    use crate::app::{App, AppConfig};
    use crate::core::reactive::Signal;
    use crate::render::texture::{ColorFormat, Region, Texture};
    use crate::surface::{FramebufferAccess, framebuf::FramebufSurface};
    use crate::types::{Color, Dimension, Fixed, Rect};
    use crate::ui::layout::{AlignItems, JustifyContent, Position};
    use crate::ui::widgets::TransformOrigin;

    /// Regression test for animated `scale` (`1.0 → 0.88`) on a circular pill
    /// (`border_radius = height / 2`) at fractional Y (`371.9922`) across both
    /// `1×` and `2×` HiDPI scales:
    /// 1. Near-identity scales (`0.996`, `0.988`) must never collapse to pure
    ///    `TransformClass::Translate` (no +5px vertical jump or orphaned right-edge line).
    /// 2. Incremental dirty redraws must match a clean full redraw pixel-for-pixel.
    /// 3. Scaled pill caps must remain symmetric true semicircles (radius scaled
    ///    proportionally with `scale` rather than crossing corner centers).
    #[test]
    fn scaled_pill_shrink_has_zero_ghosting_no_vertical_jump_and_round_caps_at_1x_and_2x() {
        for scale_int in [1u16, 2u16] {
            let (logical_w, logical_h) = (348u16, 436u16);
            let (phys_w, phys_h) = (logical_w * scale_int, logical_h * scale_int);
            let surface = FramebufSurface::with_scale(
                phys_w,
                phys_h,
                Fixed::from_int(i32::from(scale_int)),
                (|_, _| {}) as fn(&[u8], crate::types::PhysicalRect),
            );
            let mut app = App::builder(surface)
                .with_config(AppConfig::default())
                .build();
            app.with_default_systems();
            let held = Signal::new(false);
            let held_ui = held.clone();
            let root = app.spawn_root().bg_color(Color::rgb(12, 14, 18)).id();
            let top_y = Fixed::from_bits(372 * 256 - 2); // 371.9922 (exact Pace fractional Y)
            app.compose(root, |cx| {
                let _ = crate::ui! {
                    View (frame: Dimension::FULL) {
                        Row (
                            id: "action",
                            position: Position::Absolute,
                            left: 16,
                            top: top_y,
                            width: 218,
                            height: 48,
                            align: AlignItems::Center,
                            justify: JustifyContent::Center,
                            border_radius: 24,
                            bg_color: Color::rgb(64, 168, 255),
                            origin: TransformOrigin::CENTER,
                            scale: ${ if held_ui.get() { 0.88 } else { 1.0 } },
                            animate: (scale = SNAPPY)
                        )
                    }
                };
            });
            app.step();

            let read_fb =
                |app: &mut App<FramebufSurface<fn(&[u8], crate::types::PhysicalRect)>>| {
                    let fb = app.backend.framebuffer();
                    let mut buf = alloc::vec![0u8; usize::from(phys_w) * usize::from(phys_h) * 4];
                    let src = fb.read_pixels().unwrap();
                    let mut dst =
                        Texture::new(&mut buf, phys_w, phys_h, ColorFormat::RGBA8888).unwrap();
                    dst.pixels_mut()
                        .unwrap()
                        .copy_region_from(
                            &src,
                            Region::new(0, 0, u32::from(phys_w), u32::from(phys_h)).unwrap(),
                            [0, 0],
                        )
                        .unwrap();
                    buf
                };
            let blue_bounds = |buf: &[u8]| -> (u16, u16, u16, u16) {
                let (mut x0, mut x1, mut y0, mut y1) = (phys_w, 0u16, phys_h, 0u16);
                for y in 0..phys_h {
                    for x in 0..phys_w {
                        let o = (usize::from(y) * usize::from(phys_w) + usize::from(x)) * 4;
                        if buf[o + 2] > 180 && buf[o] < 100 && buf[o + 1] > 100 {
                            x0 = x0.min(x);
                            x1 = x1.max(x);
                            y0 = y0.min(y);
                            y1 = y1.max(y);
                        }
                    }
                }
                (x0, x1, y0, y1)
            };

            let init_bounds = blue_bounds(&read_fb(&mut app));
            held.set(true);
            app.step();
            let mut prev_y0 = init_bounds.2;
            let mut prev_y1 = init_bounds.3;
            for f in 0..40 {
                app.advance_clock_ns(8_333_333);
                let _ = app.try_step();
                let fb = read_fb(&mut app);
                let (x0, x1, y0, y1) = blue_bounds(&fb);
                // During the initial 20 frames (before SNAPPY's tiny 0.4% overshoot),
                // top/bottom edges must shrink monotonically inward with zero vertical jump.
                if f < 20 {
                    assert!(
                        y0 >= prev_y0 && y1 <= prev_y1,
                        "scale={scale_int}x f={f}: pill jumped vertically from ({prev_y0}..={prev_y1}) to ({y0}..={y1})"
                    );
                    prev_y0 = y0;
                    prev_y1 = y1;
                }
                // Pill must stay centered horizontally within 1 physical pixel (no right-edge ghost).
                let center_2x = i32::from(x0) + i32::from(x1);
                let expected_center_2x = i32::from(init_bounds.0) + i32::from(init_bounds.1);
                assert!(
                    (center_2x - expected_center_2x).abs() <= 2,
                    "scale={scale_int}x f={f}: pill drifted horizontally: bounds=({x0}..={x1}), init=({}..={})",
                    init_bounds.0,
                    init_bounds.1
                );
            }

            let inc = read_fb(&mut app);
            // Verify horizontal symmetry of the shrunk circular pill caps (left cap mirrors right cap)
            // and true semicircular width at quarter-height (y = cy - r/2 -> inset = r * (1 - sqrt(3)/2) ≈ 0.134 * r).
            let (x0, x1, y0, y1) = blue_bounds(&inc);
            let h_px = f32::from(y1 - y0 + 1);
            let r_px = h_px * 0.5;
            let q_y = (f32::from(y0) + r_px * 0.5).round() as usize;
            let mut row_x0 = phys_w as usize;
            let mut row_x1 = 0usize;
            for x in 0..usize::from(phys_w) {
                let o = (q_y * usize::from(phys_w) + x) * 4;
                if inc[o + 2] > 180 {
                    row_x0 = row_x0.min(x);
                    row_x1 = row_x1.max(x);
                }
            }
            let inset_left = row_x0 as f32 - f32::from(x0);
            let inset_right = f32::from(x1) - row_x1 as f32;
            let expected_inset = r_px * (1.0 - 0.866_025_4);
            assert!(
                (inset_left - expected_inset).abs() <= 1.5
                    && (inset_right - expected_inset).abs() <= 1.5,
                "scale={scale_int}x: pill cap should follow a true semicircle (r={r_px:.1}, expected inset {expected_inset:.1}, got left={inset_left:.1} right={inset_right:.1})"
            );

            // Pixel-for-pixel parity against a clean full redraw (zero orphaned pixels).
            app.world
                .invalidate_rect(Rect::new(0, 0, logical_w, logical_h));
            app.step();
            let clean = read_fb(&mut app);
            assert_eq!(
                inc, clean,
                "scale={scale_int}x: incremental scaled pill shrink must match clean redraw pixel-for-pixel"
            );
        }
    }
}
