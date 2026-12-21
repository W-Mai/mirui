use super::*;

#[test]
fn parses_one_shared_decode_contract() {
    let mut args = DecodeArgs::default();
    for (option, value) in [
        ("--output-align", "64"),
        ("--plane-align", "32"),
        ("--width-multiple", "8"),
        ("--height-multiple", "2"),
        ("--stride-multiple", "64"),
        ("--workspace-align", "128"),
        ("--input-memory", "flash"),
        ("--output-memory", "shared-noncoherent"),
        ("--workspace-memory", "shared-coherent"),
    ] {
        assert!(args.parse(option, value).unwrap());
    }
    assert!(!args.parse("--other", "1").unwrap());
    let request = args.request().unwrap();
    assert_eq!(request.requirements().base_alignment(), 64);
    assert_eq!(request.requirements().plane_alignment(), 32);
    assert_eq!(request.requirements().width_multiple(), 8);
    assert_eq!(request.requirements().height_multiple(), 2);
    assert_eq!(request.requirements().stride_multiple(), 64);
    assert_eq!(request.workspace_alignment(), 128);
    assert_eq!(request.input(), MemoryPlacement::Flash);
    assert_eq!(request.output(), MemoryPlacement::SharedNoncoherent);
    assert_eq!(request.workspace(), MemoryPlacement::SharedCoherent);
}

#[test]
fn rejects_invalid_geometry_and_inaccessible_memory() {
    for (option, value) in [
        ("--output-align", "3"),
        ("--plane-align", "0"),
        ("--width-multiple", "0"),
        ("--height-multiple", "no"),
        ("--stride-multiple", "0"),
        ("--workspace-align", "6"),
        ("--input-memory", "unknown"),
    ] {
        assert!(DecodeArgs::default().parse(option, value).is_err());
    }

    let mut output = DecodeArgs::default();
    output.parse("--output-memory", "device").unwrap();
    assert!(output.request().is_err());

    let mut workspace = DecodeArgs::default();
    workspace.parse("--workspace-memory", "flash").unwrap();
    assert!(workspace.request().is_err());
}
