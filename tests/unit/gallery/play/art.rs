use super::*;
use crate::render::texture::IndexedFormat;

#[test]
fn scenes_and_sprites_use_rom_palettes_and_borrow_their_index_planes() {
    const ASSETS: &[(&[u8], i32, i32)] = &[
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/shrine.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/waves.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/charts.mirx"),
            384,
            192,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/harbor.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/ruins.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/linen.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/rain.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/ice.mirx"),
            240,
            160,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/pegboard.mirx"),
            96,
            96,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/alps.mirx"),
            480,
            320,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/galaxy.mirx"),
            360,
            240,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/cirrus.mirx"),
            384,
            256,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/ark_roll.mirx"),
            800,
            240,
        ),
    ];
    const SHEETS: &[(&[u8], i32, u8)] = &[
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/sprout.mirx"),
            24,
            96,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/gulls.mirx"),
            24,
            192,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/parcels.mirx"),
            22,
            120,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/lantern.mirx"),
            36,
            64,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/stride.mirx"),
            44,
            80,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/airbox.mirx"),
            56,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/beacons.mirx"),
            32,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/ark.mirx"),
            34,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/isles.mirx"),
            48,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/moon.mirx"),
            48,
            16,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/yarn.mirx"),
            24,
            28,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/garden.mirx"),
            22,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/sockets.mirx"),
            40,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/prisms.mirx"),
            48,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/mills.mirx"),
            40,
            16,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/wheel.mirx"),
            22,
            80,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/orbit.mirx"),
            40,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/shuttle.mirx"),
            28,
            240,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/havens.mirx"),
            68,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/airmail.mirx"),
            36,
            156,
        ),
    ];
    let allocations = crate::test_support::tracked_allocations(|| {
        for &(file, w, h) in ASSETS {
            let image = Backdrop::open(file).0;
            assert_eq!((i32::from(image.width), i32::from(image.height)), (w, h));
            assert_eq!(image.indexed_format(), Some(IndexedFormat::I8));
            assert!(image.indexed_palette().is_some());
        }
        for &(file, side, count) in SHEETS {
            let sheet = Tiles::open(file, side);
            assert_eq!(sheet.image.indexed_format(), Some(IndexedFormat::I8));
            assert!(sheet.image.indexed_palette().is_some());
            let columns = i32::from(sheet.image.width) / side;
            let rows = i32::from(sheet.image.height) / side;
            assert_eq!(columns * rows, i32::from(count));
            for slot in 0..count {
                let x = i32::from(slot) % columns * side;
                let y = i32::from(slot) / columns * side;
                let src = sheet.source(slot);
                // Fractional display scales must never sample across the atlas seam.
                assert_eq!(src.x, Fixed::from_int(x) + Fixed::HALF);
                assert_eq!(src.y, Fixed::from_int(y) + Fixed::HALF);
                assert_eq!(src.x + src.w, Fixed::from_int(x + side) - Fixed::HALF);
                assert_eq!(src.y + src.h, Fixed::from_int(y + side) - Fixed::HALF);
                let cell = (x, y, x + side, y + side);
                assert_eq!(src.pixel_bounds(), cell);
                assert_eq!(
                    sheet
                        .cap_source(slot, Rect::new(0, 0, 84, 28))
                        .pixel_bounds(),
                    cell
                );
                let scaled = crate::types::Transform::scale(
                    Fixed::from_ratio(3, 2),
                    Fixed::from_ratio(3, 2),
                );
                for (w, h) in [(86, 31), (87, 30), (87, 31)] {
                    let output = scaled.apply_rect_bbox(Rect::new(0, 0, w, h));
                    assert_eq!(
                        sheet.cap_source(slot, output).pixel_bounds(),
                        (x, y, x + side - (w % 2), y + side - (h % 2))
                    );
                }
            }
        }
    });
    assert_eq!(allocations, 0);
}

#[test]
fn book_and_key_cuts_meet_on_the_same_device_pixel() {
    for (area, edges) in [
        (Rect::new(13, 43, 454, 241), NineSlice::hv_px(56, 44)),
        (Rect::new(29, 209, 87, 28), NineSlice::px(6)),
        (Rect::new(4, 0, 44, 25), NineSlice::px(12)),
        (
            Rect::new(14, 14, 227, 292),
            NineSlice::new_px(88, 4, 12, 96),
        ),
        (
            Rect::new(240, 58, 202, 204),
            NineSlice::new_px(12, 96, 72, 4),
        ),
    ] {
        assert_eq!(
            snap_cuts(area, Transform::IDENTITY, Fixed::ONE, edges),
            area
        );
        for dpi in [
            Fixed::from_ratio(3, 2),
            Fixed::from_ratio(23, 16),
            Fixed::from_ratio(19, 8),
        ] {
            let result = snap_cuts(area, Transform::IDENTITY, dpi, edges);
            for (start, size, before, after) in [
                (result.x, result.w, edges.left, edges.right),
                (result.y, result.h, edges.top, edges.bottom),
            ] {
                for seam in [start + before, start + size - after] {
                    let pixel = seam * dpi;
                    assert!((pixel - pixel.round()).abs() <= Fixed::from_ratio(1, 64));
                }
            }
        }
    }
}

#[test]
fn snapping_inner_cuts_never_extends_a_key_beyond_its_damage_pixels() {
    let cuts = NineSlice::px(6);
    let key = Rect::new(390, 39, 78, 24);
    for scale in [5, 6, 7, 8, 9, 11, 13, 15] {
        let dpi = Fixed::from_ratio(scale, 4);
        let output = Transform::scale(dpi, dpi);
        for offset in 0..4 {
            let rect = Rect::new(
                key.x + Fixed::from_int(offset),
                key.y + Fixed::from_int(offset),
                key.w,
                key.h,
            );
            let (l, t, r, b) = output.apply_rect_bbox(rect).pixel_bounds();
            let snapped = snap_cuts(rect, Transform::IDENTITY, dpi, cuts);
            let bounds = output.apply_rect_bbox(snapped).pixel_bounds();
            assert!(
                bounds.0 >= l && bounds.1 >= t && bounds.2 <= r && bounds.3 <= b,
                "painted {bounds:?} outside ({l}, {t}, {r}, {b}) at {scale}/4"
            );
        }
    }
}

#[test]
fn fractional_keycaps_retain_the_last_border_texel_away_from_pixel_centers() {
    let sheet = Tiles::open(
        include_bytes!("../../../../src/gallery/demos/assets/play/isles.mirx"),
        48,
    );
    let dpi = Fixed::from_ratio(5, 4);
    let to_screen = Transform::scale(dpi, dpi);
    for button in [Rect::new(411, 6, 28, 25), Rect::new(442, 6, 28, 25)] {
        let rect = snap_cuts(button, Transform::IDENTITY, dpi, NineSlice::px(12));
        let output = to_screen.apply_rect_bbox(rect);
        assert_eq!(
            sheet.cap_source(11, output).pixel_bounds(),
            (144, 96, 192, 144)
        );
    }

    let shifted = |bits| Fixed::from_int(31) + Fixed::from_bits(bits);
    for offset in [-4, -1, 0, 1, 4] {
        let half = shifted(Fixed::HALF.to_bits() + offset);
        let whole = shifted(offset);
        let horiz = Rect::new(Fixed::ZERO, Fixed::ZERO, half, whole);
        let vert = Rect::new(Fixed::ZERO, Fixed::ZERO, whole, half);
        assert_eq!(sheet.cap_source(0, horiz).pixel_bounds(), (0, 0, 47, 48));
        assert_eq!(sheet.cap_source(0, vert).pixel_bounds(), (0, 0, 48, 47));
    }
}
