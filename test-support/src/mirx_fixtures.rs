//! Shared MIRX test asset builders (enabled via the `mirx-fixtures` feature).
//!
//! Only crates strictly above `mirx` enable this feature, avoiding any
//! dependency cycle.

use std::borrow::Cow;

use mirx::coding::{Lz4, Rle};
use mirx::document::EncodeOptions;
use mirx::image::{
    ColorDescription, ColorFormat, EncodedImageAsset, FlatImageAsset, RawImageAsset, SampleLayout,
    SurfaceDescriptor,
};
use mirx::meta::{Meta, MetaEntry};
use mirx::{ChunkFlags, Document};

/// Encode a 4×2 RGB888 RLE-compressed MIRX image container with metadata.
pub fn encoded_rle_rgb888_image(tool_tag: &str) -> Vec<u8> {
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGB888, ColorDescription::SRGB).unwrap();
    let samples = [
        200, 30, 40, 200, 30, 40, 200, 30, 40, 200, 30, 40, // row 0
        10, 180, 90, 10, 180, 90, 10, 180, 90, 10, 180, 90, // row 1
    ];
    let rle = Rle::new().with_element_size(3).unwrap();
    let mut stream = [0u8; 64];
    let len = rle.encode_into(&samples, &mut stream).unwrap();

    let mut doc = Document::new();
    let id = doc
        .push_encoded_image_with_flags(
            &EncodedImageAsset::new(surface, rle.record(), &stream[..len]),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    doc.set_primary(id).unwrap();
    doc.push_meta(&Meta::from_entries(vec![MetaEntry::text("tool", tool_tag)]))
        .unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

/// Encode a 4×2 RGBA8888 LZ4-compressed MIRX image container.
pub fn encoded_lz4_rgba_image() -> Vec<u8> {
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let mut samples = [0u8; 4 * 2 * 4];
    for px in samples.chunks_exact_mut(4) {
        px.copy_from_slice(&[0x12, 0x88, 0xee, 0xff]);
    }
    let lz4 = Lz4::new();
    let mut table = [0u32; Lz4::TABLE_LEN];
    let mut stream = [0u8; 128];
    let len = lz4
        .encoder(&mut table)
        .unwrap()
        .encode_into(&samples, &mut stream)
        .unwrap();

    let mut doc = Document::new();
    let id = doc
        .push_encoded_image_with_flags(
            &EncodedImageAsset::new(surface, lz4.record(), &stream[..len]),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    doc.set_primary(id).unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

/// Encode a 2×2 RGB565 flat MIRX image container.
pub fn flat_rgb565_image() -> Vec<u8> {
    let pixels = [0x1fu8; 2 * 2 * 2];
    let asset = FlatImageAsset::new(2, 2, ColorFormat::RGB565, 4, Cow::Borrowed(&pixels));
    let doc = Document::new_flat(asset).unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

/// Encode a solid RGBA8888 flat MIRX image container.
pub fn solid_flat_rgba_image(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let count = (width as usize) * (height as usize);
    let mut pixels = Vec::with_capacity(count * 4);
    for _ in 0..count {
        pixels.extend_from_slice(&rgba);
    }
    let asset = FlatImageAsset::new(
        width,
        height,
        ColorFormat::RGBA8888,
        width * 4,
        Cow::Owned(pixels),
    );
    let doc = Document::new_flat(asset).unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

/// Encode a solid RGBA8888 raw MIRX image asset wrapped in a chunked container.
pub fn solid_raw_rgba_image(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    let surface = SurfaceDescriptor::new(
        width,
        height,
        SampleLayout::RGBA8888,
        ColorDescription::SRGB,
    )
    .expect("valid surface descriptor");
    let count = (width as usize) * (height as usize);
    let mut pixels = Vec::with_capacity(count * 4);
    for _ in 0..count {
        pixels.extend_from_slice(&rgba);
    }
    let planes: [&[u8]; 1] = [&pixels];
    let raw = RawImageAsset::new(surface, &planes);
    let mut doc = Document::new();
    let id = doc.push_image(&raw).unwrap();
    doc.set_primary(id).unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}
