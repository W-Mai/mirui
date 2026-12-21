use super::*;
use crate::document::EncodeOptions;
use crate::frames::{FrameEncodingSet, FrameSequence, FramesEncoder};
use crate::image::{ColorDescription, SampleLayout, SurfaceDescriptor};
use crate::meta::Meta;
use crate::{PayloadLimits, Reader};

fn encoded(value: u8, input_alignment: u32) -> EncodedFrames {
    let sequence = FrameSequence::new(2, 1_000, 40)
        .unwrap()
        .with_max_delta_frames(1)
        .unwrap();
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let profiles = FrameEncodingSet::lossless()
        .with_rle(false)
        .with_pixel(false)
        .with_lz4(false)
        .with_reversible_frequency(false)
        .with_delta(false);
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(profiles)
        .unwrap()
        .with_input_alignment(crate::ByteAlignment::new(input_alignment).unwrap())
        .unwrap();
    encoder.push(&[value, value + 1]).unwrap();
    encoder.push(&[value + 2, value + 3]).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn typed_insert_access_and_replacement_share_the_sectioned_contract() {
    let mut document = Document::new();
    let first = encoded(1, 1);
    let id = document.push_frames(&first).unwrap();
    let view = document.get(id).unwrap().frames().unwrap();
    assert_eq!(view.sequence().frame_count(), 2);
    assert_eq!(view.surface().sample_layout(), SampleLayout::A8);

    let second = encoded(10, 1);
    document
        .get_mut(id)
        .unwrap()
        .replace_frames(&second)
        .unwrap();
    assert_eq!(
        document
            .get(id)
            .unwrap()
            .frames()
            .unwrap()
            .sequence()
            .frame_count(),
        2
    );
    assert_eq!(document.get(id).unwrap().id(), id);
}

#[test]
fn writer_places_aligned_frame_data_at_an_absolute_address() {
    let mut document = Document::new();
    let aligned = encoded(1, 64);
    document.push_frames(&aligned).unwrap();
    let bytes = document.encode(&EncodeOptions::new()).unwrap();
    let reader = Reader::open(&bytes).unwrap();
    reader
        .validate_known_payloads(&PayloadLimits::HOST)
        .unwrap();
    let chunk = reader.chunks().next().unwrap();
    let frames = chunk.frames(&PayloadLimits::HOST).unwrap().unwrap();
    assert_eq!(
        frames.input_alignment().map(crate::ByteAlignment::get),
        Ok(64)
    );
    assert_eq!(
        frames.media().validate_file_alignment(
            chunk.payload_offset(),
            crate::ByteAlignment::new(64).unwrap(),
        ),
        Ok(())
    );
}

#[test]
fn typed_access_rejects_other_chunk_types_and_unknown_ids() {
    let mut document = Document::new();
    let meta = Meta::new();
    let meta_id = document.push_meta(&meta).unwrap();
    assert!(matches!(
        document.frames(meta_id),
        Err(ChunkAccessError::UnexpectedChunkType {
            expected: ChunkType::FRAMES,
            actual: ChunkType::META
        })
    ));
    assert_eq!(
        document.frames(ChunkId::new(99)),
        Err(ChunkAccessError::InvalidChunkId)
    );
}
