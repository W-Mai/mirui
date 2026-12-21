use super::*;
use crate::render::texture::Region;
use crate::types::Color;
use mirx::image::{ColorDescription, RawImageAsset, SampleLayout, SurfaceDescriptor};

#[test]
fn every_index_width_preserves_packed_samples_across_nested_crops_and_blits() {
    use IndexedFormat::*;
    for (bit, format) in [(1usize, I1), (2, I2), (4, I4), (8, I8)] {
        let colors: alloc::vec::Vec<u8> = (0..1usize << bit)
            .flat_map(|i| [i as u8, 12, 28, (255 - i) as u8])
            .collect();
        let stride = format.minimum_stride(17).unwrap() as usize + 2;
        let mut samples = alloc::vec![0; 3 * stride];
        let index_at = |x: usize, y: usize| (29 * x + 37 * y + 1) % (1usize << bit);
        for y in 0..3 {
            for x in 0..17 {
                let value = index_at(x, y);
                for j in 0..bit {
                    let dst = x * bit + j;
                    samples[y * stride + dst / 8] |=
                        (((value >> (bit - 1 - j)) & 1) << (7 - dst % 8)) as u8;
                }
            }
        }
        let mut source = Texture::from_indexed(&samples, 17, 3, format, &colors)
            .unwrap()
            .with_stride(stride)
            .unwrap();
        assert!(source.pixels_mut().is_err());
        let region = source
            .pixels_in(Region::new(1, 1, 15, 2).unwrap())
            .unwrap()
            .unwrap();
        let pixels = region.pixels().unwrap();
        let cropped = pixels.as_texture();
        let inner = cropped
            .pixels_in(Region::new(2, 0, 10, 2).unwrap())
            .unwrap()
            .unwrap();
        let sub = inner.pixels().unwrap();
        assert_eq!(sub.direct_format(), None);
        assert_eq!(sub.sample_format(), SampleFormat::Indexed(format));
        assert_eq!(sub.indexed_format(), Some(format));
        assert_eq!(
            sub.indexed_palette().unwrap().as_bytes().as_ptr(),
            colors.as_ptr()
        );
        assert_eq!(
            sub.bytes().as_ptr(),
            samples[stride + 3 * bit / 8..].as_ptr()
        );
        assert_eq!(sub.bit_offset() as usize, (3 * bit) % 8);
        for y in 0..2 {
            for x in 0..10 {
                let index = index_at(3 + x, 1 + y);
                assert_eq!(sub.get_index(x as i32, y as i32), Some(index as u8));
                assert_eq!(
                    sub.get_pixel(x as i32, y as i32),
                    Color::rgba(index as u8, 12, 28, (255 - index) as u8)
                );
            }
        }
    }
}

#[test]
fn raw_file_and_caller_reconstruction_keep_indices_and_palette() {
    let colors = [255, 0, 0, 64, 0, 255, 0, 255];
    let samples = [0b1011_1000, 0b0011_0000];
    let descriptor =
        SurfaceDescriptor::new(5, 2, SampleLayout::I1, ColorDescription::SRGB).unwrap();
    let mut document = mirx::Document::new();
    let chunk = document
        .push_image(&RawImageAsset::new(descriptor, &[&samples]).with_color_table(&colors))
        .unwrap();
    document.set_primary(chunk).unwrap();
    let bytes: &'static [u8] = alloc::boxed::Box::leak(
        document
            .encode(&mirx::document::EncodeOptions::new())
            .unwrap()
            .into_boxed_slice(),
    );
    let source = Texture::from_mirx(bytes).unwrap();
    assert_eq!(
        source.sample_format(),
        SampleFormat::Indexed(IndexedFormat::I1)
    );
    assert_eq!(source.indexed_format(), Some(IndexedFormat::I1));
    let pixels = source.read_pixels().unwrap();
    assert_eq!(pixels.bytes(), samples);
    let plan = Texture::plan_mirx(bytes, super::super::MirxDecodeOptions::new(), &mut []).unwrap();
    assert_eq!(plan.output_len(), samples.len());
    let mut out = [0; 2];
    let decoded = plan.decode_into(&mut out, &mut []).unwrap();
    let actual = decoded.read_pixels().unwrap();
    assert_eq!(actual.bytes(), samples);
    assert_eq!(actual.get_pixel(1, 0), Color::rgba(255, 0, 0, 64));
    assert_eq!(
        actual.indexed_palette().unwrap().as_bytes().as_ptr(),
        pixels.indexed_palette().unwrap().as_bytes().as_ptr()
    );
}

#[test]
fn owned_indexed_decode_checks_storage_before_copy_and_keeps_the_table() {
    use crate::render::texture::{MirxDecodeOptions, MirxLoadError, open_mirx_image};
    let colors = [1, 2, 4, 129, 255, 0, 0, 255];
    let samples = [0b1011_1000, 0b0011_0000];
    let owned = {
        let desc = SurfaceDescriptor::new(5, 2, SampleLayout::I1, ColorDescription::SRGB).unwrap();
        let mut document = mirx::Document::new();
        let id = document
            .push_image(&RawImageAsset::new(desc, &[&samples]).with_color_table(&colors))
            .unwrap();
        document.set_primary(id).unwrap();
        let mut bytes = document
            .encode(&mirx::document::EncodeOptions::new())
            .unwrap();
        let image = open_mirx_image(&bytes, &mirx::reader::PayloadLimits::EMBEDDED).unwrap();
        let options = MirxDecodeOptions::new().with_memory_limit(samples.len() + colors.len() - 1);
        assert!(matches!(
            Texture::from_image(image, options),
            Err(MirxLoadError::MemoryLimit)
        ));
        let texture = Texture::from_image(image, MirxDecodeOptions::new()).unwrap();
        bytes.fill(0);
        texture
    };
    assert_eq!(
        owned.sample_format(),
        SampleFormat::Indexed(IndexedFormat::I1)
    );
    assert_eq!(owned.indexed_palette().unwrap().as_bytes(), colors);
    let pixels = owned.read_pixels().unwrap();
    assert_eq!(pixels.bytes(), samples);
    assert_eq!(pixels.get_pixel(1, 0), Color::rgba(1, 2, 4, 129));

    // Zero-copy palette override on owned indexed texture.
    let alt_colors = [10, 20, 30, 255, 200, 150, 100, 128];
    let recolored = owned.with_palette(&alt_colors).unwrap();
    let recolored_pixels = recolored.read_pixels().unwrap();
    assert_eq!(recolored_pixels.bytes().as_ptr(), pixels.bytes().as_ptr());
    assert_eq!(
        recolored_pixels.get_pixel(1, 0),
        Color::rgba(10, 20, 30, 255)
    );
    assert_eq!(
        recolored_pixels.get_pixel(0, 0),
        Color::rgba(200, 150, 100, 128)
    );
    // Wrong palette size or direct texture is rejected.
    assert!(owned.with_palette(&[0u8; 4]).is_err());
    let direct = Texture::owned(2, 2, ColorFormat::RGBA8888).unwrap();
    assert!(direct.with_palette(&alt_colors).is_err());
}

#[test]
fn with_palette_preserves_cropped_bit_offset_and_zero_copy_ptr() {
    let pal_a: alloc::vec::Vec<u8> = (0..16u8).flat_map(|i| [i * 10, 20, 30, 255]).collect();
    let pal_b: alloc::vec::Vec<u8> = (0..16u8)
        .flat_map(|i| [255 - i * 10, 80, 120, 200])
        .collect();
    // 5x2 I4 image: row 0 = [1, 2, 3, 4, 5], row 1 = [6, 7, 8, 9, 10]
    let samples = [0x12u8, 0x34, 0x50, 0x67, 0x89, 0xa0];
    let base = Texture::from_indexed(&samples, 5, 2, IndexedFormat::I4, &pal_a).unwrap();
    let sub_region = base
        .pixels_in(Region::new(1, 0, 3, 2).unwrap())
        .unwrap()
        .unwrap();
    let sub_pixels = sub_region.pixels().unwrap();
    let cropped = sub_pixels.as_texture();
    let recolored = cropped.with_palette(&pal_b).unwrap();
    let px = recolored.read_pixels().unwrap();
    assert_eq!(px.bit_offset(), 4);
    assert_eq!(px.bytes().as_ptr(), sub_pixels.bytes().as_ptr());
    // Pixel (0, 0) of cropped region is original (1, 0) -> index 2.
    assert_eq!(px.get_index(0, 0), Some(2));
    assert_eq!(px.get_pixel(0, 0), Color::rgba(235, 80, 120, 200));
    // Pixel (2, 1) of cropped region is original (3, 1) -> index 9.
    assert_eq!(px.get_index(2, 1), Some(9));
    assert_eq!(px.get_pixel(2, 1), Color::rgba(165, 80, 120, 200));
}
