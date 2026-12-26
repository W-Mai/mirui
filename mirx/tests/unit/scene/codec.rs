use super::*;
use alloc::vec;

fn red() -> Color {
    Color::rgb(255, 0, 0)
}

fn roundtrip(ops: Vec<SceneOp>) {
    let scene = Scene { ops: ops.clone() };
    let bytes = scene.encode().unwrap();
    let back = Scene::decode(&bytes).unwrap();
    assert_eq!(back.ops, ops);
}

#[test]
fn fill_rect_identity_roundtrips() {
    roundtrip(vec![SceneOp::FillRect {
        area: Rect::new(
            Fixed::from_int(1),
            Fixed::from_int(2),
            Fixed::from_int(3),
            Fixed::from_int(4),
        ),
        transform: Transform::IDENTITY,
        quad: None,
        color: red(),
        radius: Fixed::ZERO,
        opa: 200,
    }]);
}

#[test]
fn positioned_glyph_run_roundtrips() {
    roundtrip(vec![SceneOp::GlyphRun {
        font: ResourceRef::Index(7),
        ppem: 24,
        pos: Point::new(Fixed::from_int(2), Fixed::from_int(3)),
        transform: Transform::translate(Fixed::ONE, Fixed::from_int(2)),
        color: red(),
        style: GlyphStyle::from_raw(
            GlyphStyle::BOLD.bits() | GlyphStyle::ITALIC.bits(),
            Some(GlyphUnderline {
                style: UnderlineStyle::Curly,
                color: Some(Color::rgb(255, 64, 64)),
            }),
        ),
        opa: 211,
        glyphs: vec![
            GlyphPlacement::new(53, Point::new(Fixed::from_int(1), Fixed::from_int(18))),
            GlyphPlacement::new(54, Point::new(Fixed::from_int(12), Fixed::from_int(18)))
                .with_offset(Point::new(
                    Fixed::from_ratio(1, 2),
                    Fixed::from_ratio(-1, 2),
                )),
        ],
    }]);
}

#[test]
fn projective_group_roundtrips() {
    let projective = Transform3D {
        m20: Fixed64::from_ratio(1, 640),
        m21: Fixed64::from_ratio(-1, 960),
        ..Transform3D::IDENTITY
    };
    roundtrip(vec![
        SceneOp::GroupBegin {
            transform: None,
            projective: Some(projective),
            opacity: None,
            clip: None,
            mask: None,
            filter: None,
            disjoint_hint: false,
        },
        SceneOp::GroupEnd,
    ]);
}

#[test]
fn posed_glyph_run_roundtrips() {
    let scene = Scene::from_ops(vec![SceneOp::PosedGlyphRun {
        font: ResourceRef::Index(4),
        ppem: 18,
        pos: Point::new(Fixed::from_int(2), Fixed::from_int(3)),
        transform: Transform::translate(Fixed::ONE, Fixed::from_int(2)),
        color: red(),
        style: GlyphStyle::PLAIN,
        opa: 207,
        glyphs: vec![GlyphPose::new(
            71,
            Point::new(Fixed::from_int(12), Fixed::from_int(8)),
            Point::new(Fixed::ZERO, Fixed::ONE),
        )],
    }]);
    roundtrip(scene.ops.clone());

    let payload = scene.encode().unwrap();
    let mut unaligned = vec![0xa5];
    unaligned.extend_from_slice(&payload);
    assert_eq!(Scene::decode(&unaligned[1..]).unwrap(), scene);
}

#[test]
fn positioned_glyph_run_rejects_zero_ppem() {
    let scene = Scene::from_ops(vec![SceneOp::GlyphRun {
        font: ResourceRef::Index(0),
        ppem: 0,
        pos: Point::ZERO,
        transform: Transform::IDENTITY,
        color: red(),
        style: GlyphStyle::PLAIN,
        opa: 255,
        glyphs: Vec::new(),
    }]);

    assert!(matches!(
        scene.encode(),
        Err(VectorEncodeError::InvalidPayload(VectorReadError::Codec(
            CodecError::InvalidPpem
        )))
    ));
}

#[test]
fn blit_per_composite_mode_roundtrips() {
    for m in [
        CompositeMode::Add,
        CompositeMode::Screen,
        CompositeMode::Multiply,
        CompositeMode::Darken,
        CompositeMode::Lighten,
        CompositeMode::Difference,
    ] {
        roundtrip(vec![SceneOp::Blit {
            texture: ResourceRef::Index(3),
            pos: Point::ZERO,
            size: Point::new(Fixed::from_int(8), Fixed::from_int(8)),
            transform: Transform::IDENTITY,
            quad: None,
            src_rect: Some(Rect {
                x: Fixed::from_int(1),
                y: Fixed::from_int(2),
                w: Fixed::from_int(4),
                h: Fixed::from_int(6),
            }),
            opa: 255,
            radius: Fixed::ZERO,
            composite: m,
        }]);
    }
}

#[test]
fn stroke_path_roundtrips() {
    for cap in [LineCap::Butt, LineCap::Round, LineCap::Square] {
        for join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
            roundtrip(vec![SceneOp::StrokePath {
                path: Path::from_cmds(vec![
                    PathCmd::MoveTo(Point::new(Fixed::from_int(1), Fixed::from_int(2))),
                    PathCmd::LineTo(Point::new(Fixed::from_int(10), Fixed::from_int(20))),
                    PathCmd::Close,
                ]),
                transform: Transform::IDENTITY,
                paint: Paint::Color(red()),
                width: Fixed::from_int(3),
                opa: 200,
                line_cap: cap,
                line_join: join,
                miter_limit: Fixed::from_int(4),
                dash: alloc::borrow::Cow::Borrowed(&[]),
            }]);
        }
    }
}

#[test]
fn golden_bytes_are_stable() {
    let ops = vec![
        SceneOp::FillRect {
            area: Rect::new(
                Fixed::from_int(1),
                Fixed::from_int(2),
                Fixed::from_int(3),
                Fixed::from_int(4),
            ),
            transform: Transform::IDENTITY,
            quad: None,
            color: Color::rgba(0x11, 0x22, 0x33, 0x44),
            radius: Fixed::ZERO,
            opa: 0xAB,
        },
        SceneOp::Line {
            p1: Point::ZERO,
            p2: Point::new(Fixed::from_int(5), Fixed::ZERO),
            transform: Transform::IDENTITY,
            color: Color::rgba(1, 2, 3, 4),
            width: Fixed::from_int(1),
            opa: 0xFF,
        },
    ];
    let golden: &[u8] = &[
        0x03, 0x01, 0x08, 0x00, 0x84, 0xcc, 0x5e, 0xd3, 0x04, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        0x02, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x11, 0x22, 0x33, 0x44,
        0xab, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x01, 0x02, 0x03, 0x04, 0xff, 0x00,
    ];
    let scene = Scene { ops };
    assert_eq!(scene.encode().unwrap(), golden);
    assert_eq!(Scene::decode(golden).unwrap().ops, scene.ops);
}

#[test]
fn corrupt_crc_is_rejected() {
    let scene = Scene {
        ops: vec![SceneOp::Line {
            p1: Point::ZERO,
            p2: Point::ZERO,
            transform: Transform::IDENTITY,
            color: red(),
            width: Fixed::from_int(1),
            opa: 255,
        }],
    };
    let mut bytes = scene.encode().unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xFF;
    assert!(matches!(
        Scene::decode(&bytes),
        Err(VectorReadError::Codec(CodecError::CrcMismatch { .. }))
    ));
}

#[test]
fn unbalanced_group_end_is_rejected_at_encode() {
    let scene = Scene {
        ops: vec![SceneOp::GroupEnd],
    };
    assert!(matches!(
        scene.encode(),
        Err(VectorEncodeError::InvalidPayload(VectorReadError::Codec(
            CodecError::UnbalancedGroup
        )))
    ));
}

#[test]
fn unsupported_scale_is_rejected() {
    let scene = Scene::default();
    let mut bytes = scene.encode().unwrap();
    bytes[2] = 7;
    let new_crc = crc32::compute(&bytes[VectorChunkHeader::SIZE..]);
    bytes[4..8].copy_from_slice(&new_crc.to_le_bytes());
    assert!(matches!(
        Scene::decode(&bytes),
        Err(VectorReadError::Codec(CodecError::UnsupportedScale(7)))
    ));
}
