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
            32,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/havens.mirx"),
            68,
            12,
        ),
        (
            include_bytes!("../../../../src/gallery/demos/assets/play/airmail.mirx"),
            36,
            8,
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
            assert_eq!(sheet.source(0), Rect::new(0, 0, side, side));
            let last = sheet.source(count - 1);
            assert_eq!(
                last.x + last.w,
                Fixed::from_int(i32::from(sheet.image.width))
            );
            assert_eq!(
                last.y + last.h,
                Fixed::from_int(i32::from(sheet.image.height))
            );
        }
    });
    assert_eq!(allocations, 0);
}
