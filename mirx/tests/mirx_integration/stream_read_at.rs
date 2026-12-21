use std::ops::Range;

use mirx::coding::{Lz4, Rle};
use mirx::extension::{Critical, Extension, Policy, Relocation, ReservedFlags};
use mirx::image::{
    ColorDescription, ColorFormat, EncodedImageAsset, FlatImageAsset, RawImageAsset, Region,
    SampleLayout, SurfaceDescriptor, SurfaceRequirements, UnitGroup, UnitIndex,
};
use mirx::reader::{PayloadLimits, ReadAt, ReadError, ReadOptions, StreamError, StreamReader};
use mirx::types::{ByteAlignment, DataIntegrity};
use mirx::{ChunkFlags, ChunkType, Document};

/// Mock external SPI Flash device counting exact read calls and byte ranges.
struct SpiFlash {
    data: Vec<u8>,
    read_calls: usize,
    total_bytes_read: usize,
    ranges: Vec<Range<u64>>,
}

impl SpiFlash {
    fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            read_calls: 0,
            total_bytes_read: 0,
            ranges: Vec::new(),
        }
    }

    fn reset_stats(&mut self) {
        self.read_calls = 0;
        self.total_bytes_read = 0;
        self.ranges.clear();
    }
}

#[derive(Debug, Eq, PartialEq)]
struct FlashIoError;

impl core::fmt::Display for FlashIoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("simulated SPI flash read out of bounds")
    }
}

impl core::error::Error for FlashIoError {}

impl ReadAt for SpiFlash {
    type Error = FlashIoError;

    fn read_at(&mut self, offset: u64, dst: &mut [u8]) -> Result<(), Self::Error> {
        let start = usize::try_from(offset).map_err(|_| FlashIoError)?;
        let end = start.checked_add(dst.len()).ok_or(FlashIoError)?;
        if end > self.data.len() {
            return Err(FlashIoError);
        }
        dst.copy_from_slice(&self.data[start..end]);
        self.read_calls += 1;
        self.total_bytes_read += dst.len();
        self.ranges.push(offset..offset + dst.len() as u64);
        Ok(())
    }
}

#[repr(C, align(64))]
struct Aligned64<const N: usize>([u8; N]);

#[test]
fn spi_flash_tiled_compressed_chunk_reads_only_intersecting_tiles() {
    // 16x16 RGB565 divided into 4x4 grid of 4x4 tiles (16 tiles total, 32B raw each).
    let surface =
        SurfaceDescriptor::new(16, 16, SampleLayout::RGB565, ColorDescription::SRGB).unwrap();
    let mut reference = vec![0u8; 16 * 16 * 2];
    for y in 0..16usize {
        for x in 0..16usize {
            let idx = (y * 16 + x) * 2;
            reference[idx] = ((x as u8) << 4) | (y as u8);
            reference[idx + 1] = 0xA0 ^ (x as u8).wrapping_mul(7) ^ (y as u8);
        }
    }

    let mut lz4_table = [0u32; Lz4::TABLE_LEN];
    let mut encoded_stream = Vec::new();
    let mut tile_ranges = Vec::new();
    let mut tile_buf = [0u8; 64];
    for ty in 0..4usize {
        for tx in 0..4usize {
            let mut tile_raw = [0u8; 4 * 4 * 2];
            for row in 0..4usize {
                let src = ((ty * 4 + row) * 16 + tx * 4) * 2;
                let dst = row * 4 * 2;
                tile_raw[dst..dst + 8].copy_from_slice(&reference[src..src + 8]);
            }
            let start = encoded_stream.len() as u32;
            let len = Lz4::new()
                .encoder(&mut lz4_table)
                .unwrap()
                .encode_into(&tile_raw, &mut tile_buf)
                .unwrap();
            encoded_stream.extend_from_slice(&tile_buf[..len]);
            let end = encoded_stream.len() as u32;
            tile_ranges.push(start..end);
        }
    }
    let total_encoded_data_len = encoded_stream.len();

    let group = UnitGroup::builder(surface, Lz4::new().record(), &encoded_stream)
        .with_tiles(4, 4)
        .with_index(UnitIndex::ranges(&tile_ranges, ByteAlignment::B1).unwrap())
        .build()
        .unwrap();
    let groups = [group];
    let asset =
        EncodedImageAsset::from_groups(surface, &groups).with_integrity(DataIntegrity::Whole);
    let mut doc = Document::new();
    let id = doc
        .push_encoded_image_with_flags(&asset, ChunkFlags::CRITICAL)
        .unwrap();
    doc.set_primary(id).unwrap();
    let file_bytes = doc.finish().unwrap().into_owned();

    let mut flash = SpiFlash::new(file_bytes);
    let mut reader = StreamReader::open(&mut flash, &ReadOptions::new()).unwrap();
    let info = reader
        .probe_primary_image(&PayloadLimits::EMBEDDED)
        .unwrap();
    assert_eq!(info.width(), 16);
    assert_eq!(info.height(), 16);
    assert!(info.is_encoded());
    assert!(info.metadata_bytes() > 0);
    // Probing metadata must not read the encoded DATA body.
    assert!(reader.source().total_bytes_read < total_encoded_data_len);

    // Cache metadata/index once into caller-owned buffer.
    let mut meta_buf = vec![0u8; info.metadata_bytes()];
    let image = reader
        .open_primary_image(&mut meta_buf, &PayloadLimits::EMBEDDED)
        .unwrap();
    assert!(image.is_encoded());
    assert_eq!(image.workspace_bytes(), 32); // 4x4 RGB565 tile

    // Reset SPI Flash stats before ROI decode to prove zero metadata re-reads
    // and zero reads of non-intersecting tiles.
    let source = reader.source_mut();
    source.reset_stats();

    // ROI 1: exact single tile (tx=2, ty=1 -> x=8, y=4, w=4, h=4) into 64B-aligned strided output.
    let tile_idx = |tx: usize, ty: usize| ty * 4 + tx;
    let tile_index = tile_idx(2, 1);
    let expected_tile_io = (tile_ranges[tile_index].end - tile_ranges[tile_index].start) as usize;
    let roi1 = Region::new(8, 4, 4, 4).unwrap();
    let req = SurfaceRequirements::aligned(ByteAlignment::B64).with_stride_multiple(64);
    let mut tile_io = vec![0u8; image.max_unit_input_bytes()];
    let mut out = Aligned64([0xEE; 256]);
    let mut ws = vec![0u8; image.workspace_bytes()];
    let decoded1 = image
        .decode_region_into(
            source,
            roi1,
            req,
            &PayloadLimits::EMBEDDED,
            &mut tile_io,
            &mut out.0,
            &mut ws,
        )
        .unwrap();
    assert_eq!(
        source.read_calls, 1,
        "must read exactly 1 intersecting tile"
    );
    assert_eq!(
        source.total_bytes_read, expected_tile_io,
        "must not read non-intersecting tiles or re-read metadata"
    );
    for row in 0..4usize {
        let src = ((4 + row) * 16 + 8) * 2;
        assert_eq!(
            decoded1.plane(0).unwrap().row(row as u32).unwrap(),
            Some(&reference[src..src + 8])
        );
    }

    // ROI 2: straddles 2 horizontally adjacent tiles (tx=1 & tx=2, ty=1 -> x=6, y=4, w=4, h=4).
    source.reset_stats();
    let roi2 = Region::new(6, 4, 4, 4).unwrap();
    let left_tile = &tile_ranges[tile_idx(1, 1)];
    let expected_two_tiles = (left_tile.end - left_tile.start) as usize + expected_tile_io;
    let mut out2 = [0u8; 32];
    let decoded2 = image
        .decode_region_into(
            source,
            roi2,
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
            &mut tile_io,
            &mut out2,
            &mut ws,
        )
        .unwrap();
    assert_eq!(
        source.read_calls, 2,
        "must read exactly 2 intersecting tiles"
    );
    assert_eq!(source.total_bytes_read, expected_two_tiles);
    for row in 0..4usize {
        let src = ((4 + row) * 16 + 6) * 2;
        assert_eq!(
            decoded2.plane(0).unwrap().row(row as u32).unwrap(),
            Some(&reference[src..src + 8])
        );
    }
}

#[test]
fn spi_flash_flat_and_chunk_raw_roi_reads_only_roi_rows_and_indexed_palette() {
    // 1. FLAT 8x8 RGB565 (128B pixels): ROI (2, 3, 4, 2) needs 0 meta_buf, 0 tile_io, 0 workspace,
    // and reads only 2 rows x 8 bytes = 16 bytes directly into output!
    let mut flat_pixels = vec![0u8; 8 * 8 * 2];
    for (i, b) in flat_pixels.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(3).wrapping_add(1);
    }
    let flat_bytes = Document::new_flat(FlatImageAsset::new(
        8,
        8,
        ColorFormat::RGB565,
        16,
        std::borrow::Cow::Borrowed(&flat_pixels),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();

    let mut flash = SpiFlash::new(flat_bytes);
    let mut reader = StreamReader::open(&mut flash, &ReadOptions::new()).unwrap();
    let info = reader
        .probe_primary_image(&PayloadLimits::EMBEDDED)
        .unwrap();
    assert!(!info.is_encoded());
    assert_eq!(info.metadata_bytes(), 0);
    let image = reader
        .open_primary_image(&mut [], &PayloadLimits::EMBEDDED)
        .unwrap();
    assert_eq!(image.max_unit_input_bytes(), 0);
    assert_eq!(image.workspace_bytes(), 0);

    let source = reader.source_mut();
    source.reset_stats();
    let mut out = [0u8; 16];
    let cropped = image
        .decode_region_into(
            source,
            Region::new(2, 3, 4, 2).unwrap(),
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
            &mut [],
            &mut out,
            &mut [],
        )
        .unwrap();
    assert_eq!(source.read_calls, 2);
    assert_eq!(source.total_bytes_read, 16);
    assert_eq!(
        cropped.plane(0).unwrap().row(0).unwrap(),
        Some(&flat_pixels[(3 * 8 + 2) * 2..(3 * 8 + 6) * 2])
    );
    assert_eq!(
        cropped.plane(0).unwrap().row(1).unwrap(),
        Some(&flat_pixels[(4 * 8 + 2) * 2..(4 * 8 + 6) * 2])
    );

    // 2. CHUNK RAW indexed I4 (8x4) with sub-byte odd-x ROI (1, 1, 5, 2) and inline color table.
    let surface = SurfaceDescriptor::new(8, 4, SampleLayout::I4, ColorDescription::SRGB).unwrap();
    // Each row has 4 bytes = 8 nibbles (MSB first): pixel (x, y) = ((x + y) & 0xF).
    let mut i4_pixels = [0u8; 16];
    for y in 0..4usize {
        for x_pair in 0..4usize {
            let hi = ((x_pair * 2 + y) & 0x0F) as u8;
            let lo = ((x_pair * 2 + 1 + y) & 0x0F) as u8;
            i4_pixels[y * 4 + x_pair] = (hi << 4) | lo;
        }
    }
    let mut palette = [0u8; 16 * 4];
    for i in 0..16usize {
        palette[i * 4] = (i * 16) as u8;
        palette[i * 4 + 3] = 255;
    }
    let planes: [&[u8]; 1] = [&i4_pixels];
    let raw_asset = RawImageAsset::new(surface, &planes).with_color_table(&palette);
    let mut doc = Document::new();
    let id = doc
        .push_image_with_flags(&raw_asset, ChunkFlags::CRITICAL)
        .unwrap();
    doc.set_primary(id).unwrap();
    let chunk_bytes = doc.finish().unwrap().into_owned();

    let mut slice_src = chunk_bytes.as_slice();
    let mut reader = StreamReader::open(&mut slice_src, &ReadOptions::new()).unwrap();
    let info = reader
        .probe_primary_image(&PayloadLimits::EMBEDDED)
        .unwrap();
    assert!(!info.is_encoded());
    assert_eq!(info.color_table_bytes(), 64);
    assert_eq!(info.metadata_bytes(), 64);
    let mut meta_buf = [0u8; 64];
    let image = reader
        .open_primary_image(&mut meta_buf, &PayloadLimits::EMBEDDED)
        .unwrap();
    assert_eq!(image.color_table().unwrap().as_bytes(), &palette[..]);
    let mut tile_io = vec![0u8; image.max_unit_input_bytes()];
    let mut out = [0xAAu8; 6]; // 5 pixels at 4bpp = 3 bytes/row x 2 rows
    let cropped = image
        .decode_region_into(
            reader.source_mut(),
            Region::new(1, 1, 5, 2).unwrap(),
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
            &mut tile_io,
            &mut out,
            &mut [],
        )
        .unwrap();
    assert_eq!(cropped.color_table().unwrap().as_bytes(), &palette[..]);
    // Row y=1, x=1..6 -> nibbles 2,3,4,5,6 (+ 0 tail nibble) -> [0x23, 0x45, 0x60]
    assert_eq!(
        cropped.plane(0).unwrap().row(0).unwrap(),
        Some(&[0x23, 0x45, 0x60][..])
    );
    // Row y=2, x=1..6 -> nibbles 3,4,5,6,7 (+ 0 tail nibble) -> [0x34, 0x56, 0x70]
    assert_eq!(
        cropped.plane(0).unwrap().row(1).unwrap(),
        Some(&[0x34, 0x56, 0x70][..])
    );
}

#[test]
fn stream_reader_rejects_unknown_critical_unless_declared_or_allowed() {
    let custom_type = ChunkType::new(0x9001).unwrap();
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let rle = [0x83u8, 42];
    let group = UnitGroup::builder(surface, Rle::new().record(), &rle)
        .build()
        .unwrap();
    let asset = EncodedImageAsset::from_groups(surface, core::slice::from_ref(&group));

    let mut doc = Document::new();
    let img_id = doc
        .push_encoded_image_with_flags(&asset, ChunkFlags::CRITICAL)
        .unwrap();
    doc.push_extension(
        Extension::borrowed(custom_type, b"custom-payload")
            .with_flags(ChunkFlags::CRITICAL)
            .with_policy(Policy {
                relocation: Relocation::AssumeRelocatable,
                critical_semantics: Critical::AssumeCriticalUnderstood,
                reserved_flag_bits: ReservedFlags::Reject,
            }),
    )
    .unwrap();
    doc.set_primary(img_id).unwrap();
    let bytes = doc.finish().unwrap().into_owned();

    // Default ReadOptions must reject unrecognized CRITICAL chunk 0x9001.
    let err = StreamReader::open(bytes.as_slice(), &ReadOptions::new())
        .err()
        .expect("unknown critical chunk must be rejected");
    assert!(matches!(
        err,
        StreamError::Read(ReadError::UnknownCriticalChunk {
            index: 1,
            chunk_type,
            ..
        }) if chunk_type == custom_type
    ));

    // Declaring custom_type in ReadOptions::with_critical_chunks allows opening.
    let allowed = [custom_type];
    let opts = ReadOptions::new().with_critical_chunks(&allowed);
    let mut reader = StreamReader::open(bytes.as_slice(), &opts).unwrap();
    let loc = reader.find_chunk(custom_type).unwrap().unwrap();
    assert_eq!(loc.chunk_type(), custom_type);
    assert_eq!(loc.payload_range().len(), b"custom-payload".len());

    // allow_unknown_critical() also opens cleanly.
    let mut reader2 = StreamReader::open(
        bytes.as_slice(),
        &ReadOptions::new().allow_unknown_critical(),
    )
    .unwrap();
    let info = reader2
        .probe_primary_image(&PayloadLimits::EMBEDDED)
        .unwrap();
    let mut meta = vec![0u8; info.metadata_bytes()];
    let img = reader2
        .open_primary_image(&mut meta, &PayloadLimits::EMBEDDED)
        .unwrap();
    let mut io = vec![0u8; img.max_unit_input_bytes()];
    let mut out = [0u8; 4];
    let mut ws = vec![0u8; img.workspace_bytes()];
    let decoded = img
        .decode_whole_into(
            reader2.source_mut(),
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
            &mut io,
            &mut out,
            &mut ws,
        )
        .unwrap();
    assert_eq!(decoded.plane(0).unwrap().bytes(), &[42, 42, 42, 42]);
}

#[cfg(feature = "std")]
#[test]
fn std_file_read_at_roundtrip() {
    let pixels = [1u8, 2, 3, 4, 5, 6, 7, 8];
    let flat_bytes = Document::new_flat(FlatImageAsset::new(
        2,
        2,
        ColorFormat::RGB565,
        4,
        std::borrow::Cow::Borrowed(&pixels),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();

    let path =
        std::env::temp_dir().join(format!("mirx_stream_read_at_{}.mirx", std::process::id()));
    std::fs::write(&path, &flat_bytes).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let mut reader = StreamReader::open(file, &ReadOptions::new()).unwrap();
    let image = reader
        .open_primary_image(&mut [], &PayloadLimits::EMBEDDED)
        .unwrap();
    let mut out = [0u8; 4];
    let decoded = image
        .decode_region_into(
            reader.source_mut(),
            Region::new(1, 0, 1, 2).unwrap(),
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
            &mut [],
            &mut out,
            &mut [],
        )
        .unwrap();
    assert_eq!(decoded.plane(0).unwrap().row(0).unwrap(), Some(&[3, 4][..]));
    assert_eq!(decoded.plane(0).unwrap().row(1).unwrap(), Some(&[7, 8][..]));
    let _ = std::fs::remove_file(&path);
}
