
use super::*;
use mirui::render::scene::codec::decode_scene;

#[test]
fn parse_encode_decode_roundtrips() {
    let text = "\
# group with a rect + line, plus a top-level arc
group 10 20
  rect 0 0 32 16 4 255 100 50 255 200
  line 0 0 32 16 1.5 0 0 0 255 255
endgroup
arc 50 50 20 0 90 2 10 20 30 255 128
";
    let ops = parse_scene(text).unwrap();
    assert_eq!(ops.len(), 5);
    assert!(matches!(ops[0], SceneOp::GroupBegin { .. }));
    assert!(matches!(ops[3], SceneOp::GroupEnd));

    let payload = encode_scene(&ops).unwrap();
    let back = decode_scene(&payload).unwrap();
    assert_eq!(back, ops);
}

#[test]
fn wrong_arity_is_rejected() {
    assert!(parse_scene("rect 0 0 1 1\n").is_err());
}

#[test]
fn unknown_op_is_rejected() {
    assert!(parse_scene("wiggle 1 2 3\n").is_err());
}

#[test]
fn border_and_blit_roundtrip() {
    let text = "\
border 0 0 64 32 2 4 200 200 200 255 255
blit thumb-1 0 0 16 16
";
    let ops = parse_scene(text).unwrap();
    assert_eq!(ops.len(), 2);
    assert!(matches!(ops[0], SceneOp::Border { .. }));
    assert!(matches!(ops[1], SceneOp::Blit { .. }));

    let payload = encode_scene(&ops).unwrap();
    let back = decode_scene(&payload).unwrap();
    assert_eq!(back, ops);
}

#[test]
fn group_opacity_and_disjoint_args_parse() {
    let text = "\
group 10 20
endgroup
group 10 20 128
endgroup
group 10 20 200 disjoint
endgroup
";
    let ops = parse_scene(text).unwrap();
    let mut idx = 0;
    for (expected_opacity, expected_hint) in
        [(None, false), (Some(128u8), false), (Some(200u8), true)]
    {
        match &ops[idx] {
            SceneOp::GroupBegin {
                opacity,
                disjoint_hint,
                ..
            } => {
                assert_eq!(*opacity, expected_opacity);
                assert_eq!(*disjoint_hint, expected_hint);
            }
            _ => panic!("expected GroupBegin at {idx}"),
        }
        idx += 2;
    }

    let payload = encode_scene(&ops).unwrap();
    let back = decode_scene(&payload).unwrap();
    assert_eq!(back, ops);
}

#[test]
fn group_rejects_bad_disjoint_token() {
    assert!(parse_scene("group 10 20 128 wat\n").is_err());
}
