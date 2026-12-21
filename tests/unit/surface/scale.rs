use super::*;

#[test]
fn scale_falls_back_to_one_when_panel_reports_zero_mm() {
    let s = compute_scale(ScaleMode::default(), 800, 600, 0, 0);
    assert_eq!(s, Fixed::ONE);
}

#[test]
fn scale_quantises_high_dpi_to_quarter_steps() {
    let s = compute_scale(ScaleMode::default(), 800, 480, 154, 86);
    assert_eq!(s, Fixed::from_f32(1.25));
}

#[test]
fn scale_phone_class_panel() {
    let s = compute_scale(ScaleMode::default(), 720, 1440, 72, 145);
    assert_eq!(s, Fixed::from_f32(2.5));
}

#[test]
fn scale_clamps_at_four_when_driver_reports_bogus_size() {
    let s = compute_scale(ScaleMode::default(), 800, 600, 1, 1);
    assert_eq!(s, Fixed::from_int(4));
}

#[test]
fn scale_fixed_mode_passes_through_unchanged() {
    let s = compute_scale(ScaleMode::Fixed(Fixed::from_f32(2.5)), 800, 600, 154, 86);
    assert_eq!(s, Fixed::from_f32(2.5));
}

#[test]
fn presentation_native_preserves_device_scale_and_full_rect() {
    let r = resolve_presentation([1600, 1200], Fixed::from_int(2), ScalePolicy::Native, 4);
    assert_eq!((r.logical_width, r.logical_height), (800, 600));
    assert_eq!((r.physical_width, r.physical_height), (1600, 1200));
    assert_eq!(r.scale, Fixed::from_int(2));
    assert_eq!(r.present_rect, [0, 0, 1600, 1200]);
    assert!(r.covers_host());
    assert!(r.is_exact_size());
    assert_eq!(r.ndc_quad(), [-1.0, -1.0, 1.0, 1.0]);
}

#[test]
fn presentation_integer_clamps_dpr_and_steps_down_for_pixel_budget() {
    // 2x Retina 1280x720 logical capped at max_scale=1 -> 1280x720 physical.
    let one_x = resolve_presentation(
        [2560, 1440],
        Fixed::from_int(2),
        ScalePolicy::Integer {
            max_scale: 1,
            max_pixels: None,
        },
        4,
    );
    assert_eq!((one_x.logical_width, one_x.logical_height), (1280, 720));
    assert_eq!((one_x.physical_width, one_x.physical_height), (1280, 720));
    assert_eq!(one_x.scale, Fixed::ONE);
    assert!(one_x.covers_host());
    assert!(!one_x.is_exact_size());

    // Fractional 1.5x DPR floors to 1x rather than supersampling.
    let frac = resolve_presentation(
        [1500, 900],
        Fixed::from_ratio(3, 2),
        ScalePolicy::Integer {
            max_scale: 2,
            max_pixels: None,
        },
        4,
    );
    assert_eq!((frac.logical_width, frac.logical_height), (1000, 600));
    assert_eq!((frac.physical_width, frac.physical_height), (1000, 600));
    assert_eq!(frac.scale, Fixed::ONE);

    // 960x540 @ 2x = 2.07M px > 1M budget -> steps down cleanly to 1x (960x540 = 518k px).
    let stepped = resolve_presentation(
        [1920, 1080],
        Fixed::from_int(2),
        ScalePolicy::Integer {
            max_scale: 2,
            max_pixels: Some(1_000_000),
        },
        4,
    );
    assert_eq!((stepped.logical_width, stepped.logical_height), (960, 540));
    assert_eq!(
        (stepped.physical_width, stepped.physical_height),
        (960, 540)
    );
    assert_eq!(stepped.scale, Fixed::ONE);

    // 1920x1080 @ 2x -> even 1x exceeds 1M px -> shrinks 1:1 proportionally within 1M px.
    let shrunk = resolve_presentation(
        [3840, 2160],
        Fixed::from_int(2),
        ScalePolicy::Integer {
            max_scale: 2,
            max_pixels: Some(1_000_000),
        },
        4,
    );
    assert_eq!(shrunk.scale, Fixed::ONE);
    assert_eq!(
        (shrunk.logical_width, shrunk.logical_height),
        (shrunk.physical_width, shrunk.physical_height)
    );
    assert!(u64::from(shrunk.physical_width) * u64::from(shrunk.physical_height) <= 1_000_000);
    assert!(shrunk.physical_width > 1300 && shrunk.physical_height > 730);
}

#[test]
fn presentation_budget_one_to_one_matches_mobile_phone_aspect_ratios() {
    // 1.19 MiB (311,296 px) on 20:9 (1080x2400) and 21:9 (1080x2520) phones.
    let budget = 1_216 * 1024;
    let p20 = resolve_presentation(
        [1080, 2400],
        Fixed::from_int(3),
        ScalePolicy::BudgetOneToOne { max_bytes: budget },
        4,
    );
    assert_eq!((p20.logical_width, p20.logical_height), (374, 831));
    assert_eq!((p20.physical_width, p20.physical_height), (374, 831));
    assert_eq!(p20.scale, Fixed::ONE);
    assert!(usize::from(p20.physical_width) * usize::from(p20.physical_height) * 4 <= budget);

    let p21 = resolve_presentation(
        [1080, 2520],
        Fixed::from_int(3),
        ScalePolicy::BudgetOneToOne { max_bytes: budget },
        4,
    );
    assert_eq!((p21.logical_width, p21.logical_height), (365, 852));
    assert_eq!((p21.physical_width, p21.physical_height), (365, 852));
    assert_eq!(p21.scale, Fixed::ONE);

    // Small window below budget stays 1:1 at native size without upscaling.
    let small = resolve_presentation(
        [320, 240],
        Fixed::ONE,
        ScalePolicy::BudgetOneToOne { max_bytes: budget },
        4,
    );
    assert_eq!((small.physical_width, small.physical_height), (320, 240));
    assert!(small.is_exact_size());
}

#[test]
fn presentation_virtual_fit_modes_and_pointer_safe_area_mapping() {
    // 480x270 (16:9) inside 1000x600 host drawable.
    let contain = resolve_presentation(
        [1000, 600],
        Fixed::from_int(2),
        ScalePolicy::Virtual {
            size: [480, 270],
            fit: VirtualFit::Contain,
        },
        4,
    );
    assert_eq!((contain.logical_width, contain.logical_height), (480, 270));
    assert_eq!(
        (contain.physical_width, contain.physical_height),
        (480, 270)
    );
    assert_eq!(contain.scale, Fixed::ONE);
    assert_eq!(contain.present_rect, [0, 18, 1000, 563]);
    assert!(!contain.covers_host());

    // Center of host maps to exact center of virtual viewport.
    let (cx, cy) = contain.map_physical_point(Fixed::from_int(500), Fixed::from_f32(299.5));
    assert_eq!(cx, Fixed::from_int(240));
    assert!((cy - Fixed::from_int(135)).abs() <= Fixed::from_ratio(1, 4));
    // Point inside top letterbox bar maps to negative logical Y.
    let (_, bar_y) = contain.map_physical_point(Fixed::from_int(500), Fixed::from_int(5));
    assert!(bar_y < Fixed::ZERO);

    // Host window coordinates (500x300 at 2x DPR) map identically via map_host_point.
    let (hx, hy) = contain.map_host_point(
        Fixed::from_int(250),
        Fixed::from_int(150),
        (Fixed::from_int(500), Fixed::from_int(300)),
    );
    assert_eq!(hx, Fixed::from_int(240));
    assert!((hy - Fixed::from_int(135)).abs() <= Fixed::from_ratio(1, 2));

    // Safe area smaller than the 18px top letterbox bar is absorbed completely (0 inset).
    let shielded = contain.map_physical_safe_area([15, 0, 15, 0]);
    assert_eq!(shielded, SafeAreaInsets::default());
    // Safe area larger than the 18px bar reports only the encroaching remainder.
    let encroaching = contain.map_physical_safe_area([40, 0, 0, 0]);
    assert!(encroaching.top > Fixed::from_int(10) && encroaching.top < Fixed::from_int(11));

    // Cover mode overflows width symmetrically on 1000x600.
    let cover = resolve_presentation(
        [1000, 600],
        Fixed::ONE,
        ScalePolicy::Virtual {
            size: [480, 270],
            fit: VirtualFit::Cover,
        },
        4,
    );
    assert_eq!(cover.present_rect, [-33, 0, 1067, 600]);
    let (vx, vy) = cover.map_physical_point(Fixed::from_int(500), Fixed::from_int(300));
    assert!((vx - Fixed::from_int(240)).abs() <= Fixed::from_ratio(1, 2));
    assert_eq!(vy, Fixed::from_int(135));
    // Cover mode adds cropped left/right margin to safe area.
    let cover_safe = cover.map_physical_safe_area([0, 10, 0, 10]);
    assert!(cover_safe.left > Fixed::from_int(18) && cover_safe.right > Fixed::from_int(18));

    // Stretch fills host drawable completely.
    let stretch = resolve_presentation(
        [1000, 600],
        Fixed::ONE,
        ScalePolicy::Virtual {
            size: [480, 270],
            fit: VirtualFit::Stretch,
        },
        4,
    );
    assert_eq!(stretch.present_rect, [0, 0, 1000, 600]);
    assert!(stretch.covers_host());
    assert_eq!(
        stretch.map_physical_point(Fixed::from_int(500), Fixed::from_int(300)),
        (Fixed::from_int(240), Fixed::from_int(135))
    );
}

#[test]
fn presentation_resolver_and_mappers_allocate_zero_bytes() {
    let allocs = crate::test_support::tracked_allocations(|| {
        for policy in [
            ScalePolicy::Native,
            ScalePolicy::Integer {
                max_scale: 2,
                max_pixels: Some(1_000_000),
            },
            ScalePolicy::BudgetOneToOne {
                max_bytes: 1_216 * 1024,
            },
            ScalePolicy::Virtual {
                size: [480, 270],
                fit: VirtualFit::Contain,
            },
        ] {
            let r = resolve_presentation([1920, 1080], Fixed::from_int(2), policy, 4);
            let _ = r.map_physical_point(Fixed::from_int(960), Fixed::from_int(540));
            let _ = r.map_host_point(
                Fixed::from_int(480),
                Fixed::from_int(270),
                (Fixed::from_int(960), Fixed::from_int(540)),
            );
            let _ = r.map_physical_delta(Fixed::from_int(12), Fixed::from_int(-8));
            let _ = r.map_physical_safe_area([44, 0, 34, 0]);
            let _ = r.ndc_quad();
        }
    });
    assert_eq!(allocs, 0);
}
