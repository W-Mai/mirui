use super::*;
use crate::preview::PreviewTheme;
use crate::preview::hud::studio_theme_for;

#[test]
fn device_art_stays_within_bezel_pad_and_keeps_screen_opening_transparent() {
    let cases = [
        (StageFrameKind::Watch, 240u16, 240u16),
        (StageFrameKind::Watch, 300, 300),
        (StageFrameKind::Watch, 810, 810),
        (StageFrameKind::Handheld, 320, 240),
        (StageFrameKind::Bar, 480, 160),
        (StageFrameKind::Compact, 128, 128),
        (StageFrameKind::Compact, 256, 256),
        (StageFrameKind::Compact, 384, 384),
        (StageFrameKind::Compact, 512, 512),
    ];

    for theme_mode in [PreviewTheme::Dark, PreviewTheme::Light] {
        let pal = DevicePalette::from_theme(&studio_theme_for(theme_mode));
        for (kind, w, h) in cases {
            let geom = kind.chassis_geometry(f32::from(w), f32::from(h));
            let entry =
                build_device_art(kind, w, h, 1, pal).expect("device artwork builds cleanly");
            assert!(
                entry.pad_l <= geom.pad_l.to_f32()
                    && entry.pad_t <= geom.pad_t.to_f32()
                    && entry.pad_r <= geom.pad_r.to_f32()
                    && entry.pad_b <= geom.pad_b.to_f32(),
                "{kind:?} ({w}×{h}) padding ({}, {}, {}, {}) exceeded dynamic chassis pad ({}, {}, {}, {})",
                entry.pad_l,
                entry.pad_t,
                entry.pad_r,
                entry.pad_b,
                geom.pad_l.to_f32(),
                geom.pad_t.to_f32(),
                geom.pad_r.to_f32(),
                geom.pad_b.to_f32(),
            );

            let pixels = entry
                .texture
                .read_pixels()
                .expect("device art pixels readable");
            // Center of the screen opening must always be 100% transparent.
            let cx = (entry.pad_l + f32::from(w) * 0.5) as i32;
            let cy = (entry.pad_t + f32::from(h) * 0.5) as i32;
            let center = pixels.get_pixel(cx, cy);
            assert_eq!(
                center.a, 0,
                "{kind:?} ({w}×{h}) screen center ({cx},{cy}) must be transparent"
            );

            // For Watch at any scale (including 4× 810×810), verify upper and
            // lower straps tuck seamlessly behind the curved bezel outer edges
            // with zero horizontal gap.
            if kind == StageFrameKind::Watch {
                let d = f32::from(w.min(h));
                let s = (d / 240.0).clamp(0.55, 1.25);
                let outer_r = d * 0.5 + (21.0 * s).round();
                let shoulder_dx = outer_r * 0.48;
                let shoulder_dy = (outer_r * outer_r - shoulder_dx * shoulder_dx).sqrt() + 2.0;
                for sign in [-1.0f32, 1.0f32] {
                    let sx = (entry.pad_l + f32::from(w) * 0.5 + shoulder_dx).round() as i32;
                    let sy = (entry.pad_t + f32::from(h) * 0.5 + sign * shoulder_dy).round() as i32;
                    let px = pixels.get_pixel(sx, sy);
                    assert!(
                        px.a > 120,
                        "Watch ({w}×{h}) strap shoulder at ({sx},{sy}) must tuck cleanly behind bezel (alpha={})",
                        px.a
                    );
                }
            }
        }
    }
}
