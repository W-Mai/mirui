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
                assert_eq!(src.pixel_bounds(), (x, y, x + side, y + side));
            }
        }
    });
    assert_eq!(allocations, 0);
}
