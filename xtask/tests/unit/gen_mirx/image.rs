use super::*;

fn args(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).into()).collect()
}

#[test]
fn parses_explicit_lossless_profile() {
    let options = Options::parse(&args(&[
        "--in",
        "source.png",
        "--out",
        "asset.mirx",
        "--format",
        "rgb888",
        "--coding",
        "lz4",
    ]))
    .unwrap();
    assert_eq!(options.input, PathBuf::from("source.png"));
    assert_eq!(options.output, PathBuf::from("asset.mirx"));
    assert_eq!(options.format, "rgb888");
    assert_eq!(options.coding, "lz4");
    assert_eq!(options.quality, None);
    assert_eq!(options.stride_alignment, 1);
    assert_eq!(options.decode_request, DecodeRequest::default());
}

#[test]
fn rejects_profile_and_layout_mismatches() {
    assert_eq!(
        Options::parse(&args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--stride-align",
            "64",
        ]))
        .unwrap()
        .stride_alignment,
        64
    );
    assert!(
        Options::parse(&args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--format",
            "i4",
            "--coding",
            "pixel",
        ]))
        .is_err()
    );
    assert!(
        Options::parse(&args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--stride-align",
            "3",
        ]))
        .is_err()
    );
}

#[test]
fn parses_frequency_quality_and_rejects_ambiguous_options() {
    let options = Options::parse(&args(&[
        "--in",
        "source.png",
        "--out",
        "asset.mirx",
        "--format",
        "bgra8888",
        "--coding",
        "frequency-quantized",
        "--quality",
        "63",
    ]))
    .unwrap();
    assert_eq!(options.quality, Some(63));

    for invalid in [
        args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--coding",
            "frequency-reversible",
            "--quality",
            "80",
        ]),
        args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--format",
            "rgb565",
            "--coding",
            "frequency-quantized",
        ]),
        args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--coding",
            "lz4",
            "--stride-align",
            "64",
        ]),
    ] {
        assert!(Options::parse(&invalid).is_err());
    }
}

#[test]
fn parses_deployment_memory_contract() {
    use mirx::image::{CacheSync, MemoryPlacement};

    let options = Options::parse(&args(&[
        "--in",
        "source.png",
        "--out",
        "asset.mirx",
        "--coding",
        "lz4",
        "--output-align",
        "64",
        "--plane-align",
        "64",
        "--width-multiple",
        "16",
        "--height-multiple",
        "2",
        "--stride-multiple",
        "64",
        "--workspace-align",
        "128",
        "--input-memory",
        "flash",
        "--output-memory",
        "shared-noncoherent",
        "--workspace-memory",
        "shared-coherent",
    ]))
    .unwrap();
    let request = options.decode_request;
    assert_eq!(request.requirements().base_alignment(), 64);
    assert_eq!(request.requirements().plane_alignment(), 64);
    assert_eq!(request.requirements().width_multiple(), 16);
    assert_eq!(request.requirements().height_multiple(), 2);
    assert_eq!(request.requirements().stride_multiple(), 64);
    assert_eq!(request.workspace_alignment(), 128);
    assert_eq!(request.input(), MemoryPlacement::Flash);
    assert_eq!(request.output(), MemoryPlacement::SharedNoncoherent);
    assert_eq!(request.workspace(), MemoryPlacement::SharedCoherent);
    assert_eq!(request.input_sync(), CacheSync::None);
    assert_eq!(request.output_sync(), CacheSync::CleanAfterWrite);
}

#[test]
fn rejects_inaccessible_deployment_memory() {
    for invalid in [
        args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--output-memory",
            "device",
        ]),
        args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--workspace-memory",
            "flash",
        ]),
        args(&[
            "--in",
            "source.png",
            "--out",
            "asset.mirx",
            "--workspace-align",
            "3",
        ]),
    ] {
        assert!(Options::parse(&invalid).is_err());
    }
}

#[test]
fn reports_encoded_output_geometry_and_workspace() {
    use mirx::image::{
        ColorDescription, EncodedImageAsset, MemoryPlacement, SampleLayout, SurfaceDescriptor,
        SurfaceRequirements,
    };
    use mirx::{Document, coding::Rle, document::EncodeOptions};

    let surface = SurfaceDescriptor::new(4, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let asset = EncodedImageAsset::new(surface, Rle::new().record(), &[0x87, 42])
        .with_input_alignment(mirx::types::ByteAlignment::new(64).unwrap());
    let mut document = Document::new();
    let id = document.push_encoded_image(&asset).unwrap();
    document.set_primary(id).unwrap();
    let bytes = document.encode(&EncodeOptions::new()).unwrap();
    let raw_options = Options::parse(&args(&[
        "--in",
        "source.png",
        "--out",
        "asset.mirx",
        "--coding",
        "raw",
    ]))
    .unwrap();
    assert!(
        raw_options
            .validate_generated_coding(Reader::open(&bytes).unwrap())
            .is_err()
    );
    let request = DecodeRequest::new(
        SurfaceRequirements::new()
            .with_base_alignment(mirx::types::ByteAlignment::new(64).unwrap())
            .with_width_multiple(8)
            .with_stride_multiple(64),
    )
    .with_input(MemoryPlacement::Flash)
    .with_output(MemoryPlacement::SharedNoncoherent)
    .with_workspace(MemoryPlacement::SharedCoherent)
    .with_workspace_alignment(mirx::types::ByteAlignment::new(128).unwrap());
    let report = inspect_output(&bytes, request).unwrap();

    assert_eq!(report.memory.byte_len(), 128);
    assert_eq!(report.memory.base_alignment(), 64);
    assert_eq!(report.memory.plane(0).unwrap().stride(), 64);
    assert_eq!(report.group_slots, 1);
    assert_eq!(report.workspace_byte_len(), 8);
    assert_eq!(report.workspace_alignment(), 128);
    assert_eq!(report.contract.input_alignment(), 64);
    assert_eq!(report.contract.request(), request);
}

#[test]
fn reports_flat_storage_without_a_chunk_primary() {
    use mirx::Document;
    use mirx::image::{ColorFormat, FlatImageAsset, SurfaceRequirements};
    use std::borrow::Cow;

    let bytes = Document::new_flat(FlatImageAsset::new(
        2,
        1,
        ColorFormat::RGBA8888,
        8,
        Cow::Borrowed(&[1, 2, 3, 4, 5, 6, 7, 8]),
    ))
    .unwrap()
    .finish()
    .unwrap()
    .into_owned();
    let raw_options =
        Options::parse(&args(&["--in", "source.png", "--out", "asset.mirx"])).unwrap();
    raw_options
        .validate_generated_coding(Reader::open(&bytes).unwrap())
        .unwrap();
    let encoded_options = Options::parse(&args(&[
        "--in",
        "source.png",
        "--out",
        "asset.mirx",
        "--coding",
        "lz4",
    ]))
    .unwrap();
    assert!(
        encoded_options
            .validate_generated_coding(Reader::open(&bytes).unwrap())
            .is_err()
    );
    let request = DecodeRequest::new(
        SurfaceRequirements::new()
            .with_base_alignment(mirx::types::ByteAlignment::new(64).unwrap())
            .with_stride_multiple(64),
    )
    .with_workspace_alignment(mirx::types::ByteAlignment::new(64).unwrap());
    let report = inspect_output(&bytes, request).unwrap();

    assert_eq!(report.memory.byte_len(), 64);
    assert_eq!(report.memory.base_alignment(), 64);
    assert_eq!(report.memory.plane(0).unwrap().stride(), 64);
    assert_eq!(report.group_slots, 0);
    assert_eq!(report.workspace_byte_len(), 0);
    assert_eq!(report.workspace_alignment(), 64);
    assert_eq!(report.contract.input_alignment(), 1);
}
