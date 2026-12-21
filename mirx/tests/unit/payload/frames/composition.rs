use super::*;
use crate::image::{ColorDescription, SampleLayout};

fn surface() -> SurfaceDescriptor {
    SurfaceDescriptor::new(16, 12, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap()
}

fn sequence() -> FrameSequence {
    FrameSequence::new(5, 1_000, 40).unwrap()
}

#[test]
fn sparse_overrides_roundtrip_and_missing_frames_use_defaults() {
    let region = surface().region(4, 2, 8, 6).unwrap();
    let records = [
        FrameCompositionOverride::new(
            1,
            FrameComposition::new(BlendMode::SourceOver, DisposalMode::Keep),
        ),
        FrameCompositionOverride::new(
            4,
            FrameComposition::new(BlendMode::Replace, DisposalMode::Clear).with_region(region),
        ),
    ];
    let asset = FrameCompositionAsset::new(&records, sequence(), surface()).unwrap();
    let mut bytes = [0; FRAME_COMPOSITION_RECORD_LEN * 2];
    asset.encode_into(&mut bytes);
    let table = FrameCompositionTable::open(&bytes, sequence(), surface()).unwrap();
    assert_eq!(
        table.get(0),
        Some(FrameComposition::new(
            BlendMode::Replace,
            DisposalMode::Keep
        ))
    );
    assert_eq!(table.get(1), Some(records[0].composition()));
    assert_eq!(table.get(4), Some(records[1].composition()));
    assert_eq!(table.get(5), None);
}

#[test]
fn redundant_out_of_order_and_out_of_bounds_records_are_rejected() {
    let default = FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::Replace, DisposalMode::Keep),
    );
    assert_eq!(
        FrameCompositionAsset::new(&[default], sequence(), surface()),
        Err(FrameCompositionError::RedundantDefault { frame: 1 })
    );
    let changed = FrameComposition::new(BlendMode::SourceOver, DisposalMode::Keep);
    assert_eq!(
        FrameCompositionAsset::new(
            &[
                FrameCompositionOverride::new(2, changed),
                FrameCompositionOverride::new(1, changed),
            ],
            sequence(),
            surface(),
        ),
        Err(FrameCompositionError::FramesOutOfOrder {
            previous: 2,
            next: 1
        })
    );
    assert_eq!(
        FrameCompositionAsset::new(
            &[FrameCompositionOverride::new(5, changed)],
            sequence(),
            surface(),
        ),
        Err(FrameCompositionError::FrameOutOfBounds {
            frame: 5,
            frame_count: 5
        })
    );
}

#[test]
fn explicit_regions_must_be_nonempty_and_inside_the_surface() {
    let empty = Region::new(0, 0, 0, 1).unwrap();
    let record = FrameCompositionOverride::new(
        2,
        FrameComposition::new(BlendMode::Replace, DisposalMode::Clear).with_region(empty),
    );
    assert_eq!(
        FrameCompositionAsset::new(&[record], sequence(), surface()),
        Err(FrameCompositionError::EmptyRegion { frame: 2 })
    );

    let outside = Region::new(15, 0, 2, 1).unwrap();
    let record = FrameCompositionOverride::new(
        2,
        FrameComposition::new(BlendMode::Replace, DisposalMode::Clear).with_region(outside),
    );
    assert_eq!(
        FrameCompositionAsset::new(&[record], sequence(), surface()),
        Err(FrameCompositionError::Region {
            frame: 2,
            error: RegionError::OutOfBounds
        })
    );
}

#[test]
fn explicit_yuv_regions_cannot_split_chroma_samples() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let record = [FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::Replace, DisposalMode::Clear)
            .with_region(surface.region(1, 0, 2, 2).unwrap()),
    )];
    assert!(matches!(
        FrameCompositionAsset::new(&record, sequence(), surface),
        Err(FrameCompositionError::Region {
            frame: 1,
            error: RegionError::UnalignedPlaneRegion { index: 1, .. },
        })
    ));
}

#[test]
fn malformed_flags_and_reserved_fields_are_rejected() {
    let record = FrameCompositionOverride::new(
        1,
        FrameComposition::new(BlendMode::SourceOver, DisposalMode::Keep),
    );
    let records = [record];
    let asset = FrameCompositionAsset::new(&records, sequence(), surface()).unwrap();
    let mut bytes = [0; FRAME_COMPOSITION_RECORD_LEN];
    asset.encode_into(&mut bytes);

    let mut unknown = bytes;
    unknown[22] = 2;
    assert_eq!(
        FrameCompositionTable::open(&unknown, sequence(), surface()),
        Err(FrameCompositionError::UnknownFlags { frame: 1, flags: 2 })
    );
    unknown = bytes;
    unknown[23] = 1;
    assert_eq!(
        FrameCompositionTable::open(&unknown, sequence(), surface()),
        Err(FrameCompositionError::NonCanonicalReserved { frame: 1 })
    );
}
