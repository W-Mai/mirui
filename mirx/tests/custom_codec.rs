use mirx::coding::{
    BuiltInCodecs, CodecUnitBudget, CodingId, CodingRecord, Lz4, Rle, UnitCodec, UnitCodecError,
};
use mirx::frames::{
    FrameDecodeError, FrameSequence, FramesAsset, FramesView, FramesWithCodec, PlaybackStorage,
};
use mirx::image::{
    ColorDescription, DecodeError, DecodeUnitRef, EncodedImageAsset, ImageView, ImageWithCodec,
    Region, SampleLayout, SurfaceDescriptor, SurfaceRequirements, SurfaceView, UnitGroup,
    UnitMemoryPlan, UnitSelection,
};
use mirx::reader::{PayloadLimits, ReadOptions};
use mirx::types::ByteAlignment;
use mirx::{ChunkFlags, Document, PrimaryHints, Reader};

/// Private coding ID in the `0x8000..=0xFFFF` application-private band:
/// stores each sample byte XORed with a 1-byte key from `coding.params()[0]`.
const CODING_XOR: CodingId = CodingId::new(0x8001);

/// Simulated stateful bare-metal hardware decoder peripheral.
struct HwPeripheral {
    xor_calls: usize,
    lz4_hw_calls: usize,
    fail_next: bool,
}

impl HwPeripheral {
    fn new() -> Self {
        Self {
            xor_calls: 0,
            lz4_hw_calls: 0,
            fail_next: false,
        }
    }

    fn decode_xor(&mut self, key: u8, input: &[u8], dst: &mut [u8]) -> Result<(), UnitCodecError> {
        if self.fail_next {
            self.fail_next = false;
            return Err(UnitCodecError::DecodeFailed);
        }
        if input.len() != dst.len() {
            return Err(UnitCodecError::InvalidData);
        }
        for (out, &b) in dst.iter_mut().zip(input) {
            *out = b ^ key;
        }
        self.xor_calls += 1;
        Ok(())
    }

    fn decode_lz4_hw(
        &mut self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
        dst: &mut [u8],
    ) -> Result<(), UnitCodecError> {
        let codec =
            Lz4::from_record(unit.coding()).map_err(|_| UnitCodecError::InvalidParameters)?;
        let plan = codec
            .plan(unit.data(), memory.sample_byte_len())
            .map_err(|_| UnitCodecError::InvalidData)?;
        plan.decode_into(dst)
            .map_err(|_| UnitCodecError::DecodeFailed)?;
        self.lz4_hw_calls += 1;
        Ok(())
    }
}

struct ChipHwDecoder<'hw> {
    hw: &'hw mut HwPeripheral,
    accelerate_lz4: bool,
}

impl UnitCodec for ChipHwDecoder<'_> {
    fn plan_unit(
        &self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
    ) -> Option<Result<CodecUnitBudget, UnitCodecError>> {
        match unit.coding().id() {
            CODING_XOR => {
                if unit.coding().params().len() != 1 {
                    return Some(Err(UnitCodecError::InvalidParameters));
                }
                if unit.data().len() != memory.sample_byte_len() {
                    return Some(Err(UnitCodecError::InvalidData));
                }
                Some(Ok(CodecUnitBudget {
                    workspace_bytes: memory.sample_byte_len(),
                    extra_work: memory.sample_byte_len() as u64,
                }))
            }
            CodingId::LZ4 if self.accelerate_lz4 => {
                if Lz4::from_record(unit.coding()).is_err() {
                    return Some(Err(UnitCodecError::InvalidParameters));
                }
                Some(Ok(CodecUnitBudget {
                    workspace_bytes: memory.sample_byte_len(),
                    extra_work: 0,
                }))
            }
            _ => None,
        }
    }

    fn decode_unit(
        &mut self,
        unit: DecodeUnitRef<'_>,
        memory: UnitMemoryPlan,
        _reference: Option<SurfaceView<'_>>,
        output: &mut [u8],
        workspace: &mut [u8],
    ) -> Result<(), UnitCodecError> {
        let sample_len = memory.sample_byte_len();
        match unit.coding().id() {
            CODING_XOR => {
                let key = unit.coding().params()[0];
                self.hw
                    .decode_xor(key, unit.data(), &mut workspace[..sample_len])?;
                memory.expand_tight_into(workspace, output)?;
                Ok(())
            }
            CodingId::LZ4 => {
                self.hw
                    .decode_lz4_hw(unit, memory, &mut workspace[..sample_len])?;
                memory.expand_tight_into(workspace, output)?;
                Ok(())
            }
            other => Err(UnitCodecError::UnsupportedCoding(other)),
        }
    }
}

#[test]
fn private_coding_id_roundtrips_through_critical_image_preflight_and_roi_decode() {
    assert!(CODING_XOR.is_private());
    assert!(!CODING_XOR.is_standard());
    assert_eq!(format!("{CODING_XOR}"), "0x8001");

    // 4x2 RGB565 tiled into 2x1 tiles (2x2 tiles -> 4 tiles, 4 bytes each).
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGB565, ColorDescription::SRGB).unwrap();
    let key = 0x5Au8;
    let plain_tiles: [u8; 16] = [
        1, 2, 3, 4, // tile (0, 0)
        5, 6, 7, 8, // tile (2, 0)
        9, 10, 11, 12, // tile (0, 1)
        13, 14, 15, 16, // tile (2, 1)
    ];
    let xor_tiles: Vec<u8> = plain_tiles.iter().map(|b| b ^ key).collect();
    let key_param = [key];
    let record = CodingRecord::new(CODING_XOR, 1, &key_param);
    let groups = [UnitGroup::builder(surface, record, &xor_tiles)
        .with_tiles(2, 1)
        .build()
        .unwrap()];
    let img_asset = EncodedImageAsset::from_groups(surface, &groups);
    let mut hw = HwPeripheral::new();
    let mut decoder = ChipHwDecoder {
        hw: &mut hw,
        accelerate_lz4: false,
    };

    let mut doc = Document::new();
    // Default push_encoded_image_with_flags validates with BuiltInCodecs and rejects private IDs.
    assert!(
        doc.push_encoded_image_with_flags(&img_asset, ChunkFlags::CRITICAL)
            .is_err()
    );
    let id = doc
        .push_encoded_image_with_codec(&img_asset, ChunkFlags::CRITICAL, &decoder)
        .unwrap();
    doc.set_primary_with_hints(
        id,
        PrimaryHints::new(
            surface.sample_layout(),
            surface.width(),
            surface.height(),
            0,
        ),
    )
    .unwrap();
    let bytes = doc.finish().unwrap();

    // Default BuiltInCodecs preflight must reject the unknown private CodingId in a CRITICAL IMAGE.
    assert!(Reader::open_for::<ImageView<'_>>(&bytes, &ReadOptions::new()).is_err());

    // Opening with stateful ImageWithCodec succeeds and validates all units.
    let profile = ImageWithCodec::new(&decoder);
    let reader = Reader::open_with_profile(&bytes, &ReadOptions::new(), &profile).unwrap();
    let ImageView::Encoded(img) = reader
        .open_primary::<ImageView<'_>>(&PayloadLimits::EMBEDDED)
        .unwrap()
        .unwrap()
    else {
        panic!("expected encoded image");
    };

    // Whole-image decode into 64B-aligned output with 64B stride.
    let mut slots = [None; 2];
    let groups = img
        .groups_into(&mut slots, &PayloadLimits::EMBEDDED)
        .unwrap();
    let req = SurfaceRequirements::aligned(ByteAlignment::B64).with_stride_multiple(64);
    let plan = groups
        .decode_plan_with(&decoder, req, &PayloadLimits::EMBEDDED)
        .unwrap();
    // ImageDecodePlan stays Copy!
    let plan_copy = plan;
    assert_eq!(plan.memory_plan().byte_len(), 128);
    assert_eq!(plan.workspace_requirements().byte_len(), 8); // 4B unit out + 4B codec scratch

    #[repr(C, align(64))]
    struct Aligned64<const N: usize>([u8; N]);
    let mut out = Aligned64([0xEE; 128]);
    let mut ws = Aligned64([0; 64]);
    let decoded = plan_copy
        .decode_into_with(&mut decoder, &mut out.0, &mut ws.0)
        .unwrap();
    assert_eq!(
        decoded.plane(0).unwrap().row(0).unwrap(),
        Some(&[1, 2, 3, 4, 5, 6, 7, 8][..])
    );
    assert_eq!(
        decoded.plane(0).unwrap().row(1).unwrap(),
        Some(&[9, 10, 11, 12, 13, 14, 15, 16][..])
    );
    assert_eq!(decoder.hw.xor_calls, 4);

    // ROI region decode only decodes the right half (2 tiles).
    let roi = Region::new(2, 0, 2, 2).unwrap();
    let roi_plan = groups
        .decode_region_plan_with(
            &decoder,
            roi,
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
        )
        .unwrap();
    let mut roi_out = [0u8; 8];
    let roi_surface = roi_plan
        .decode_into_with(&mut decoder, &mut roi_out, &mut ws.0)
        .unwrap();
    assert_eq!(
        roi_surface.plane(0).unwrap().row(0).unwrap(),
        Some(&[5, 6, 7, 8][..])
    );
    assert_eq!(
        roi_surface.plane(0).unwrap().row(1).unwrap(),
        Some(&[13, 14, 15, 16][..])
    );
    assert_eq!(decoder.hw.xor_calls, 6);

    // Hardware failure propagates cleanly without panicking.
    decoder.hw.fail_next = true;
    let err = plan
        .decode_into_with(&mut decoder, &mut out.0, &mut ws.0)
        .unwrap_err();
    assert_eq!(err, DecodeError::Codec(UnitCodecError::DecodeFailed));
    assert!(!format!("{err}").is_empty());
}

#[test]
fn hw_codec_overrides_builtin_lz4_while_falling_back_for_rle() {
    let surface = SurfaceDescriptor::new(4, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    // Group 0 (left 2x2): LZ4 (will be overridden by HwPeripheral)
    // Group 1 (right 2x2): RLE (declined by codec -> built-in scalar fallback)
    let left_pixels = [10u8, 11, 12, 13];
    let mut table = [0u32; Lz4::TABLE_LEN];
    let mut lz4_buf = [0u8; 32];
    let lz4_len = Lz4::new()
        .encoder(&mut table)
        .unwrap()
        .encode_into(&left_pixels, &mut lz4_buf)
        .unwrap();
    let lz4_data = &lz4_buf[..lz4_len];
    let rle_data = [0x83u8, 77]; // 4 bytes of 77

    let g0 = UnitGroup::builder(surface, Lz4::new().record(), lz4_data)
        .with_tiles(2, 2)
        .with_selection(UnitSelection::cells(2, &[0]).unwrap())
        .build()
        .unwrap();
    let g1 = UnitGroup::builder(surface, Rle::new().record(), &rle_data)
        .with_tiles(2, 2)
        .with_selection(UnitSelection::cells(2, &[1]).unwrap())
        .build()
        .unwrap();
    let bytes = EncodedImageAsset::from_groups(surface, &[g0, g1])
        .encode()
        .unwrap();

    let img = mirx::image::EncodedImageView::open(&bytes).unwrap();
    let mut slots = [None; 2];
    let groups = img
        .groups_into(&mut slots, &PayloadLimits::EMBEDDED)
        .unwrap();

    // First verify built-in path produces expected reference output.
    let builtin_plan = groups
        .decode_plan_with(
            &BuiltInCodecs,
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
        )
        .unwrap();
    let mut ref_out = [0u8; 8];
    let mut ref_ws = [0u8; 16];
    builtin_plan.decode_into(&mut ref_out, &mut ref_ws).unwrap();
    assert_eq!(ref_out, [10, 11, 77, 77, 12, 13, 77, 77]);

    // Now accelerate LZ4 via stateful HwPeripheral while RLE stays built-in.
    let mut hw = HwPeripheral::new();
    let mut decoder = ChipHwDecoder {
        hw: &mut hw,
        accelerate_lz4: true,
    };
    let hw_plan = groups
        .decode_plan_with(
            &decoder,
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
        )
        .unwrap();
    let mut hw_out = [0u8; 8];
    let mut hw_ws = [0u8; 16];
    hw_plan
        .decode_into_with(&mut decoder, &mut hw_out, &mut hw_ws)
        .unwrap();
    assert_eq!(hw_out, ref_out);
    assert_eq!(decoder.hw.lz4_hw_calls, 1);
    assert_eq!(decoder.hw.xor_calls, 0);
}

#[test]
fn private_coding_id_works_in_critical_frames_with_stateful_session() {
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let key = 0xA5u8;
    let f0_plain = [1u8, 2, 3, 4];
    let f1_plain = [10u8, 20, 30, 40];
    let f0_xor: Vec<u8> = f0_plain.iter().map(|b| b ^ key).collect();
    let f1_xor: Vec<u8> = f1_plain.iter().map(|b| b ^ key).collect();
    let key_param = [key];
    let record = CodingRecord::new(CODING_XOR, 1, &key_param);

    let g0 = UnitGroup::builder(surface, record, &f0_xor)
        .build()
        .unwrap();
    let g1 = UnitGroup::builder(surface, record, &f1_xor)
        .build()
        .unwrap();
    let sequence = FrameSequence::new(2, 1_000, 33).unwrap();
    let frames_payload = FramesAsset::new(sequence, surface, &[g0, g1], &[1, 1])
        .unwrap()
        .encode()
        .unwrap();
    let frames_view = FramesView::open(&frames_payload, &PayloadLimits::EMBEDDED).unwrap();
    let mut doc = Document::new();
    let id = doc
        .push_frames_view_with_flags(frames_view, ChunkFlags::CRITICAL)
        .unwrap();
    doc.set_primary(id).unwrap();
    let bytes = doc.finish().unwrap();

    let mut hw = HwPeripheral::new();
    let mut decoder = ChipHwDecoder {
        hw: &mut hw,
        accelerate_lz4: false,
    };

    // FramesWithCodec validates all private-coded units during container open.
    let profile = FramesWithCodec::new(&decoder);
    let reader = Reader::open_with_profile(&bytes, &ReadOptions::new(), &profile).unwrap();
    let view = reader
        .open_primary::<FramesView<'_>>(&PayloadLimits::EMBEDDED)
        .unwrap()
        .unwrap();

    let mut groups = [None; 2];
    let plan = view
        .playback_plan_with(
            &decoder,
            SurfaceRequirements::new(),
            &PayloadLimits::EMBEDDED,
            &mut groups,
        )
        .unwrap();
    let mut canvas = [0u8; 4];
    let mut workspace = [0u8; 8];
    let mut session = plan
        .bind(PlaybackStorage {
            groups: &mut groups,
            canvas: &mut canvas,
            workspace: &mut workspace,
            backup: &mut [],
        })
        .unwrap();

    let s0 = session.present_with(0, &mut decoder).unwrap();
    assert_eq!(s0.plane(0).unwrap().bytes(), &f0_plain);
    let s1 = session.present_with(1, &mut decoder).unwrap();
    assert_eq!(s1.plane(0).unwrap().bytes(), &f1_plain);
    assert_eq!(decoder.hw.xor_calls, 2);

    // Hardware failure during FrameSession::present_with propagates cleanly.
    session.reset();
    decoder.hw.fail_next = true;
    let err = session.present_with(0, &mut decoder).unwrap_err();
    assert_eq!(err, FrameDecodeError::Codec(UnitCodecError::DecodeFailed));
}
