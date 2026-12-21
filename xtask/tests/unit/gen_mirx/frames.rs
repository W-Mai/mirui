use super::*;
use mirx::image::{CacheSync, MemoryPlacement, SurfaceRequirements};

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

#[test]
fn parses_sequence_geometry_recovery_and_loss_options() {
    let options = Options::parse(&args(&[
        "--in",
        "000.png",
        "--in",
        "001.png",
        "--out",
        "animation.mirx",
        "--format",
        "rgb888",
        "--timebase",
        "90000",
        "--duration",
        "3000",
        "--play-count",
        "3",
        "--max-delta-frames",
        "12",
        "--tile",
        "16x8",
        "--input-align",
        "64",
        "--output-align",
        "64",
        "--plane-align",
        "64",
        "--width-multiple",
        "8",
        "--height-multiple",
        "2",
        "--stride-multiple",
        "64",
        "--workspace-align",
        "64",
        "--input-memory",
        "flash",
        "--output-memory",
        "shared-noncoherent",
        "--workspace-memory",
        "shared-coherent",
        "--quality",
        "70",
    ]))
    .unwrap();
    assert_eq!(options.inputs.len(), 2);
    assert_eq!(options.tiles, Some((16, 8)));
    assert_eq!(options.input_alignment, 64);
    assert_eq!(options.play_count, 3);
    let request = options.decode_request;
    assert_eq!(request.requirements().base_alignment(), 64);
    assert_eq!(request.requirements().plane_alignment(), 64);
    assert_eq!(request.requirements().width_multiple(), 8);
    assert_eq!(request.requirements().height_multiple(), 2);
    assert_eq!(request.requirements().stride_multiple(), 64);
    assert_eq!(request.workspace_alignment(), 64);
    assert_eq!(request.input(), MemoryPlacement::Flash);
    assert_eq!(request.output(), MemoryPlacement::SharedNoncoherent);
    assert_eq!(request.workspace(), MemoryPlacement::SharedCoherent);
    assert_eq!(options.quality, Some(70));
    assert_eq!(options.max_delta_frames, 12);
}

#[test]
fn rejects_missing_frames_invalid_tiles_and_implicit_loss() {
    assert!(Options::parse(&args(&["--out", "a.mirx"])).is_err());
    assert!(Options::parse(&args(&["--in", "a.png", "--out", "a.mirx", "--tile", "16"])).is_err());
    assert!(
        Options::parse(&args(&[
            "--in",
            "a.png",
            "--out",
            "a.mirx",
            "--quality",
            "0"
        ]))
        .is_err()
    );
    assert!(
        Options::parse(&args(&[
            "--in",
            "a.png",
            "--out",
            "a.mirx",
            "--workspace-align",
            "3",
        ]))
        .is_err()
    );
    assert!(
        Options::parse(&args(&[
            "--in",
            "a.png",
            "--out",
            "a.mirx",
            "--output-memory",
            "device",
        ]))
        .is_err()
    );
    assert!(
        Options::parse(&args(&[
            "--in",
            "a.png",
            "--out",
            "a.mirx",
            "--output-align",
            "3",
        ]))
        .is_err()
    );
    assert!(
        Options::parse(&args(&[
            "--in",
            "a.png",
            "--out",
            "a.mirx",
            "--stride-multiple",
            "0",
        ]))
        .is_err()
    );
    assert_eq!(
        Options::parse(&args(&[
            "--in", "a.png", "--out", "a.mirx", "--tile", "none"
        ]))
        .unwrap()
        .tiles,
        None
    );
}

#[test]
fn output_report_requires_primary_and_applies_runtime_layout() {
    use mirx::image::{ColorDescription, SampleLayout};

    let surface =
        SurfaceDescriptor::new(2, 1, SampleLayout::RGB888, ColorDescription::SRGB).unwrap();
    let sequence = FrameSequence::new(1, 1_000, 40).unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(FrameEncodingSet::lossless().with_delta(false))
        .unwrap();
    encoder.push(&[1, 2, 3, 4, 5, 6]).unwrap();
    let encoded = encoder.finish().unwrap();

    let mut missing_primary = Document::new();
    missing_primary.push_frames(&encoded).unwrap();
    let bytes = missing_primary.encode(&EncodeOptions::new()).unwrap();
    assert!(inspect_output(&bytes, DecodeRequest::default()).is_err());

    let mut document = Document::new();
    let id = document.push_frames(&encoded).unwrap();
    document.set_primary(id).unwrap();
    let bytes = document.encode(&EncodeOptions::new()).unwrap();
    let report = inspect_output(
        &bytes,
        DecodeRequest::new(
            SurfaceRequirements::new()
                .with_base_alignment(mirx::types::ByteAlignment::new(64).unwrap())
                .with_width_multiple(64)
                .with_stride_multiple(64),
        )
        .with_input(MemoryPlacement::Flash)
        .with_output(MemoryPlacement::SharedNoncoherent)
        .with_workspace(MemoryPlacement::SharedCoherent)
        .with_workspace_alignment(mirx::types::ByteAlignment::new(64).unwrap()),
    )
    .unwrap();
    assert_eq!(report.memory.byte_len(), 192);
    assert_eq!(report.memory.base_alignment(), 64);
    assert_eq!(report.memory.plane(0).unwrap().stride(), 192);
    assert_eq!(report.group_slots, 1);
    assert_eq!(report.workspace.byte_len(), 6);
    assert_eq!(report.workspace.base_alignment(), 64);
    assert_eq!(report.backup.byte_len(), 0);
    assert_eq!(report.contract.request().input_sync(), CacheSync::None);
    assert_eq!(
        report.contract.request().output_sync(),
        CacheSync::CleanAfterWrite
    );
    assert!(report.contract.input_addresses_are_aligned());
}
