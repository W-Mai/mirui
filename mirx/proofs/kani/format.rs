use super::{ColorFormat, minimum_stride_for_bits};

#[kani::proof]
fn proof_color_format_u8_roundtrip_and_metadata() {
    let raw: u8 = kani::any();
    let Some(format) = ColorFormat::from_u8(raw) else {
        return;
    };

    assert_eq!(format.to_u8(), raw);
    assert_eq!(ColorFormat::from_u8(format.to_u8()), Some(format));

    let bpp = format.bits_per_pixel();
    assert!(matches!(bpp, 1 | 2 | 4 | 8 | 16 | 24 | 32));

    if let Some(entries) = format.palette_entries() {
        assert_eq!(format.indexed_bit_depth(), Some(bpp));
        assert_eq!(entries, 1u32 << bpp);
    } else {
        assert_eq!(format.indexed_bit_depth(), None);
    }
}

#[kani::proof]
fn proof_minimum_stride_exact_ceiling() {
    let raw: u8 = kani::any();
    let width: u32 = kani::any();
    let Some(format) = ColorFormat::from_u8(raw) else {
        return;
    };

    let bpp = format.bits_per_pixel();
    let total_bits = u64::from(width) * u64::from(bpp);
    let stride = format.minimum_stride(width);
    assert_eq!(stride, minimum_stride_for_bits(width, bpp));

    match stride {
        Some(bytes) => {
            assert!(u64::from(bytes) * 8 >= total_bits);
            if total_bits == 0 {
                assert_eq!(bytes, 0);
            } else {
                assert!(bytes > 0);
                assert!(u64::from(bytes - 1) * 8 < total_bits);
            }
        }
        None => {
            assert!(total_bits > u64::from(u32::MAX) * 8);
        }
    }
}

#[kani::proof]
fn proof_extra_size_contract() {
    let raw: u8 = kani::any();
    let width: u32 = kani::any();
    let height: u32 = kani::any();
    let stride: u32 = kani::any();
    let Some(format) = ColorFormat::from_u8(raw) else {
        return;
    };

    let extra = format.extra_size(width, height, stride);
    if let Some(entries) = format.palette_entries() {
        assert_eq!(extra, Some(entries * 4));
    } else if matches!(format, ColorFormat::RGB565A8) {
        assert_eq!(extra, width.checked_mul(height));
    } else {
        assert_eq!(extra, Some(0));
    }
}
