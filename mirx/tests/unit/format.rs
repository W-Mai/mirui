use super::*;

#[test]
fn round_trip_byte_values() {
    for byte in 0u8..=255 {
        if let Some(fmt) = ColorFormat::from_u8(byte) {
            assert_eq!(fmt.to_u8(), byte, "from_u8({byte:#x}) round-trips");
        }
    }
}

#[test]
fn unknown_byte_is_none() {
    assert!(ColorFormat::from_u8(0x00).is_none());
    assert!(ColorFormat::from_u8(0x14).is_none());
    assert!(ColorFormat::from_u8(0x24).is_none());
    assert!(ColorFormat::from_u8(0x63).is_none());
    assert!(ColorFormat::from_u8(0xFF).is_none());
}

#[test]
fn palette_entries_match_bpp() {
    assert_eq!(ColorFormat::I1.palette_entries(), Some(2));
    assert_eq!(ColorFormat::I2.palette_entries(), Some(4));
    assert_eq!(ColorFormat::I4.palette_entries(), Some(16));
    assert_eq!(ColorFormat::I8.palette_entries(), Some(256));
    assert_eq!(ColorFormat::RGB565.palette_entries(), None);
}

#[test]
fn extra_size_for_indexed_formats() {
    assert_eq!(ColorFormat::I1.extra_size(64, 64, 8), Some(8));
    assert_eq!(ColorFormat::I2.extra_size(64, 64, 16), Some(16));
    assert_eq!(ColorFormat::I4.extra_size(64, 64, 32), Some(64));
    assert_eq!(ColorFormat::I8.extra_size(64, 64, 64), Some(1024));
}

#[test]
fn extra_size_for_rgb565a8_is_alpha_plane() {
    assert_eq!(ColorFormat::RGB565A8.extra_size(16, 16, 32), Some(256));
}

#[test]
fn extra_size_for_simple_formats_is_zero() {
    assert_eq!(ColorFormat::RGB565.extra_size(100, 50, 200), Some(0));
    assert_eq!(ColorFormat::RGBA8888.extra_size(1, 1, 4), Some(0));
    assert_eq!(ColorFormat::BGRA8888.extra_size(2, 2, 8), Some(0));
    assert_eq!(ColorFormat::A8.extra_size(8, 8, 8), Some(0));
}

#[test]
fn minimum_stride_covers_every_format_family() {
    assert_eq!(ColorFormat::I1.minimum_stride(9), Some(2));
    assert_eq!(ColorFormat::A1.minimum_stride(8), Some(1));
    assert_eq!(ColorFormat::I2.minimum_stride(5), Some(2));
    assert_eq!(ColorFormat::A2.minimum_stride(4), Some(1));
    assert_eq!(ColorFormat::I4.minimum_stride(3), Some(2));
    assert_eq!(ColorFormat::A4.minimum_stride(2), Some(1));
    assert_eq!(ColorFormat::I8.minimum_stride(7), Some(7));
    assert_eq!(ColorFormat::A8.minimum_stride(7), Some(7));
    assert_eq!(ColorFormat::L8.minimum_stride(7), Some(7));
    assert_eq!(ColorFormat::RGB565.minimum_stride(7), Some(14));
    assert_eq!(ColorFormat::RGB565Swapped.minimum_stride(7), Some(14));
    assert_eq!(ColorFormat::RGB565A8.minimum_stride(7), Some(14));
    assert_eq!(ColorFormat::RGB888.minimum_stride(7), Some(21));
    assert_eq!(ColorFormat::XRGB8888.minimum_stride(7), Some(28));
    assert_eq!(ColorFormat::RGBA8888.minimum_stride(7), Some(28));
    assert_eq!(ColorFormat::BGRA8888.minimum_stride(7), Some(28));
    assert_eq!(ColorFormat::A8.minimum_stride(u32::MAX), Some(u32::MAX));
    assert_eq!(ColorFormat::RGBA8888.minimum_stride(u32::MAX), None);
    assert_eq!(ColorFormat::RGB565.minimum_stride(u32::MAX), None);
    assert_eq!(ColorFormat::RGB888.minimum_stride(u32::MAX), None);
}

#[test]
fn bits_per_pixel_describes_the_main_plane() {
    assert_eq!(ColorFormat::I1.bits_per_pixel(), 1);
    assert_eq!(ColorFormat::A2.bits_per_pixel(), 2);
    assert_eq!(ColorFormat::I4.bits_per_pixel(), 4);
    assert_eq!(ColorFormat::L8.bits_per_pixel(), 8);
    assert_eq!(ColorFormat::RGB565.bits_per_pixel(), 16);
    assert_eq!(ColorFormat::RGB565A8.bits_per_pixel(), 16);
    assert_eq!(ColorFormat::RGB888.bits_per_pixel(), 24);
    assert_eq!(ColorFormat::RGBA8888.bits_per_pixel(), 32);
}
