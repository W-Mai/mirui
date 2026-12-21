use super::*;
use crate::render::texture::ColorFormat;

#[test]
fn mirror_copies_pixels_across_padded_rows_without_allocating() {
    for format in [
        ColorFormat::RGB565,
        ColorFormat::RGB888,
        ColorFormat::RGBA8888,
    ] {
        let bpp = format.bytes_per_pixel();
        let mut source_bytes = [0x39; 64];
        let mut target_bytes = [0xa5; 64];
        let source = Texture::new(&mut source_bytes[..24 + 3 * bpp], 3, 3, format)
            .unwrap()
            .with_stride(12)
            .unwrap();
        let mut target = Texture::new(&mut target_bytes[..32 + 3 * bpp], 3, 3, format)
            .unwrap()
            .with_stride(16)
            .unwrap()
            .with_cache_revision(41);
        let allocations = crate::test_support::tracked_allocations(|| {
            blit_region(&mut target, &source, PhysicalRect::new(1, 1, 2, 2).unwrap()).unwrap();
        });
        assert_eq!(allocations, 0);
        assert_eq!(target.cache_revision, 42);
        for (offset, byte) in target.read_pixels().unwrap().bytes().iter().enumerate() {
            let copied = offset / 16 >= 1 && (bpp..3 * bpp).contains(&(offset % 16));
            assert_eq!(*byte, if copied { 0x39 } else { 0xa5 });
        }
    }
}

#[test]
fn transfers_reject_read_only_or_invalid_destinations_without_copying() {
    let bytes = [0u8; 16];
    let source = Texture::from_ref(&bytes, 2, 2, ColorFormat::RGBA8888).unwrap();
    let mut readonly = Texture::from_ref(&bytes, 2, 2, ColorFormat::RGBA8888).unwrap();
    let area = PhysicalRect::from_size(2, 2);
    assert_eq!(
        blit_region(&mut readonly, &source, area),
        Err(RenderError::InvalidTexture)
    );
    assert_eq!(
        texture_scroll_in_place(&mut readonly, area, 0, 1),
        Err(RenderError::InvalidTexture)
    );
    assert_eq!(
        readonly.read_pixels().unwrap().bytes().as_ptr(),
        bytes.as_ptr()
    );
    assert_eq!(readonly.cache_revision, 0);

    let mut target = Texture::owned(2, 2, ColorFormat::RGBA8888).unwrap();
    let outside = PhysicalRect::from_size(3, 2);
    assert_eq!(
        blit_region(&mut target, &source, outside),
        Err(RenderError::InvalidGeometry)
    );
    assert_eq!(
        texture_scroll_in_place(&mut target, outside, 0, 1),
        Err(RenderError::InvalidGeometry)
    );
    assert_eq!(target.cache_revision, 0);
    assert!(
        target
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .all(|byte| *byte == 0)
    );
}

#[test]
fn scroll_advances_revision_once_and_preserves_padding() {
    let mut bytes = [0x72; 28];
    let mut target = Texture::new(&mut bytes, 2, 3, ColorFormat::RGB565)
        .unwrap()
        .with_stride(12)
        .unwrap()
        .with_cache_revision(7);
    let area = PhysicalRect::from_size(2, 3);
    let allocations = crate::test_support::tracked_allocations(|| {
        texture_scroll_in_place(&mut target, area, 0, 0).unwrap();
        assert_eq!(target.cache_revision, 7);
        texture_scroll_in_place(&mut target, area, 0, 1).unwrap();
        assert_eq!(target.cache_revision, 8);
    });
    assert_eq!(allocations, 0);
    assert_eq!(target.read_pixels().unwrap().bytes(), &[0x72; 28]);
}
