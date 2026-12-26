use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec;

use super::*;
use crate::PayloadLimits;
use crate::path::PathCmd;
use crate::scene::codec::TAG_POP_CLIP;
use crate::scene::{
    CompositeMode, FillRule, GradientStop, GradientUnits, LineCap, LineJoin, LinearGradient,
    RadialGradient, SpreadMode,
};
use crate::types::{Color, Fixed, Fixed64, Point, Rect, Transform, Transform3D};

fn fixed(value: i32) -> Fixed {
    Fixed::from_int(value)
}

fn point(x: i32, y: i32) -> Point {
    Point {
        x: fixed(x),
        y: fixed(y),
    }
}

fn color(value: u8) -> Color {
    Color::rgba(value, value.wrapping_add(1), value.wrapping_add(2), 255)
}

fn close_path() -> Path {
    Path::from_cmds(vec![PathCmd::Close])
}

fn empty_group() -> SceneOp {
    SceneOp::GroupBegin {
        transform: None,
        projective: None,
        opacity: None,
        clip: None,
        mask: None,
        filter: None,
        disjoint_hint: false,
    }
}

fn representative_scene() -> Scene {
    let transform = Transform::translate(fixed(1), fixed(2));
    let quad = Some([point(0, 0), point(2, 0), point(2, 2), point(0, 2)]);
    Scene::from_ops(vec![
        SceneOp::GroupBegin {
            transform: Some(transform),
            projective: Some(Transform3D {
                m20: Fixed64::from_ratio(1, 800),
                ..Transform3D::IDENTITY
            }),
            opacity: Some(200),
            clip: Some(ResourceRef::Token(String::from("clip"))),
            mask: Some(ResourceRef::Inline(close_path())),
            filter: Some(ResourceRef::Index(7)),
            disjoint_hint: true,
        },
        empty_group(),
        SceneOp::GroupEnd,
        SceneOp::PushClip {
            path: close_path(),
            transform,
            fill_rule: FillRule::EvenOdd,
        },
        SceneOp::PopClip,
        SceneOp::FillPath {
            path: Path::from_cmds(vec![
                PathCmd::MoveTo(point(0, 0)),
                PathCmd::LineTo(point(3, 4)),
                PathCmd::QuadTo {
                    ctrl: point(1, 2),
                    end: point(4, 5),
                },
                PathCmd::CubicTo {
                    ctrl1: point(1, 1),
                    ctrl2: point(2, 2),
                    end: point(5, 5),
                },
                PathCmd::Close,
            ]),
            transform,
            paint: Paint::LinearGradient(LinearGradient {
                start: point(0, 0),
                end: point(4, 4),
                stops: Cow::Owned(vec![
                    GradientStop {
                        offset: Fixed::ZERO,
                        color: color(1),
                    },
                    GradientStop {
                        offset: Fixed::ONE,
                        color: color(2),
                    },
                ]),
                spread: SpreadMode::Pad,
                units: GradientUnits::UserSpaceOnUse,
                transform,
            }),
            opa: 240,
            fill_rule: FillRule::NonZero,
        },
        SceneOp::FillPath {
            path: Path::default(),
            transform: Transform::IDENTITY,
            paint: Paint::Color(color(3)),
            opa: 255,
            fill_rule: FillRule::EvenOdd,
        },
        SceneOp::StrokePath {
            path: close_path(),
            transform,
            paint: Paint::RadialGradient(RadialGradient {
                center: point(2, 2),
                radius: fixed(2),
                focal: point(1, 1),
                focal_radius: fixed(1),
                stops: Cow::Owned(vec![GradientStop {
                    offset: Fixed::ZERO,
                    color: color(4),
                }]),
                spread: SpreadMode::Reflect,
                units: GradientUnits::ObjectBoundingBox,
                transform,
            }),
            width: fixed(1),
            opa: 230,
            line_cap: LineCap::Round,
            line_join: LineJoin::Bevel,
            miter_limit: fixed(4),
            dash: Cow::Owned(vec![fixed(1), fixed(2)]),
        },
        SceneOp::FillRect {
            area: Rect::new(fixed(0), fixed(0), fixed(4), fixed(3)),
            transform,
            quad,
            color: color(5),
            radius: fixed(1),
            opa: 220,
        },
        SceneOp::Border {
            area: Rect::new(fixed(0), fixed(0), fixed(4), fixed(3)),
            transform: Transform::IDENTITY,
            quad: None,
            color: color(6),
            width: fixed(1),
            radius: Fixed::ZERO,
            opa: 210,
            overlay: crate::scene::OverlayKind::None,
        },
        SceneOp::GlyphRun {
            font: ResourceRef::Index(3),
            ppem: 18,
            pos: point(2, 3),
            transform,
            color: color(8),
            style: crate::scene::GlyphStyle::PLAIN,
            opa: 195,
            glyphs: vec![
                crate::scene::GlyphPlacement::new(42, point(0, 14)),
                crate::scene::GlyphPlacement::new(43, point(9, 14)).with_offset(point(0, -1)),
            ],
        },
        SceneOp::Line {
            p1: point(0, 0),
            p2: point(3, 3),
            transform,
            color: color(8),
            width: fixed(1),
            opa: 190,
        },
        SceneOp::Arc {
            center: point(2, 2),
            transform,
            radius: fixed(2),
            start_angle: Fixed::ZERO,
            end_angle: fixed(1),
            color: color(9),
            width: fixed(1),
            opa: 180,
        },
        SceneOp::Blit {
            texture: ResourceRef::Inline(close_path()),
            pos: point(0, 0),
            size: point(2, 2),
            transform,
            quad,
            src_rect: Some(Rect {
                x: fixed(1),
                y: fixed(2),
                w: fixed(4),
                h: fixed(5),
            }),
            opa: 170,
            radius: fixed(1),
            composite: CompositeMode::Multiply,
        },
        SceneOp::Blit {
            texture: ResourceRef::Index(9),
            pos: Point::ZERO,
            size: point(1, 1),
            transform: Transform::IDENTITY,
            quad: None,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        },
        SceneOp::GroupEnd,
    ])
}

fn assert_same_bytes(scene: &Scene) {
    assert_eq!(scene.encode().unwrap(), scene.encode().unwrap());
}

#[test]
fn checked_encoder_matches_legacy_for_every_wire_shape() {
    let scene = representative_scene();
    let legacy = scene.encode().unwrap();
    let needed = scene.encoded_len().unwrap();
    assert_eq!(needed, legacy.len());
    assert_eq!(scene.encode().unwrap(), legacy);
    assert_eq!(scene.encode().unwrap(), scene.encode().unwrap());

    let mut out = vec![0xa5; needed + 3];
    assert_eq!(scene.encode_into(&mut out), Ok(needed));
    assert_eq!(&out[..needed], legacy);
    assert_eq!(&out[needed..], &[0xa5; 3]);
    assert_eq!(Scene::preflight(&legacy, &PayloadLimits::HOST), Ok(()));
    assert_eq!(Scene::decode(&legacy).unwrap(), scene);
}

#[test]
fn projective_group_costs_one_shared_matrix_and_omits_identity() {
    let without = Scene::from_ops(vec![empty_group(), SceneOp::GroupEnd]);
    let with_identity = Scene::from_ops(vec![
        SceneOp::GroupBegin {
            transform: None,
            projective: Some(Transform3D::IDENTITY),
            opacity: None,
            clip: None,
            mask: None,
            filter: None,
            disjoint_hint: false,
        },
        SceneOp::GroupEnd,
    ]);
    let with_perspective = Scene::from_ops(vec![
        SceneOp::GroupBegin {
            transform: None,
            projective: Some(Transform3D {
                m20: Fixed64::from_ratio(1, 800),
                ..Transform3D::IDENTITY
            }),
            opacity: None,
            clip: None,
            mask: None,
            filter: None,
            disjoint_hint: false,
        },
        SceneOp::GroupEnd,
    ]);

    assert_eq!(without.encode().unwrap(), with_identity.encode().unwrap());
    assert_eq!(
        with_perspective.encoded_len().unwrap(),
        without.encoded_len().unwrap() + Transform3D::WIRE_SIZE
    );
    assert_eq!(
        Scene::decode(&with_perspective.encode().unwrap()).unwrap(),
        with_perspective
    );
}

#[test]
fn posed_records_are_fixed_size_and_validate_directions_before_output() {
    let make_scene = |glyphs| {
        Scene::from_ops(vec![SceneOp::PosedGlyphRun {
            font: ResourceRef::Index(1),
            ppem: 16,
            pos: Point::ZERO,
            transform: Transform::IDENTITY,
            color: color(1),
            style: crate::scene::GlyphStyle::PLAIN,
            opa: 255,
            glyphs,
        }])
    };
    let empty = make_scene(vec![]);
    let one = make_scene(vec![crate::scene::GlyphPose::new(
        5,
        point(2, 3),
        Point::new(Fixed::ONE, Fixed::ZERO),
    )]);
    assert_eq!(
        one.encoded_len().unwrap(),
        empty.encoded_len().unwrap() + crate::scene::GlyphPose::WIRE_SIZE
    );

    let invalid = make_scene(vec![crate::scene::GlyphPose::new(
        5,
        point(2, 3),
        Point::ZERO,
    )]);
    assert_eq!(
        invalid.encoded_len(),
        Err(VectorEncodeError::InvalidPayload(VectorReadError::Codec(
            CodecError::InvalidGlyphDirection
        )))
    );
    let mut output = [0xa5; 64];
    let before = output;
    assert!(invalid.encode_into(&mut output).is_err());
    assert_eq!(output, before);
}

#[test]
fn empty_scene_checked_bytes_have_an_independent_golden() {
    let expected = [
        VectorChunkHeader::MAGIC,
        VERSION,
        DEFAULT_SCALE,
        0,
        0x8d,
        0xef,
        0x02,
        0xd2,
        TAG_EOF,
    ];
    let scene = Scene::default();
    assert_eq!(scene.encoded_len(), Ok(expected.len()));
    assert_eq!(scene.encode().as_deref(), Ok(expected.as_slice()));
}

#[test]
fn enum_values_keep_the_canonical_legacy_encoding() {
    for fill_rule in [FillRule::EvenOdd, FillRule::NonZero] {
        assert_same_bytes(&Scene::from_ops(vec![SceneOp::FillPath {
            path: Path::default(),
            transform: Transform::IDENTITY,
            paint: Paint::Color(color(1)),
            opa: 255,
            fill_rule,
        }]));
    }

    for spread in [SpreadMode::Pad, SpreadMode::Reflect, SpreadMode::Repeat] {
        for units in [
            GradientUnits::UserSpaceOnUse,
            GradientUnits::ObjectBoundingBox,
        ] {
            assert_same_bytes(&Scene::from_ops(vec![SceneOp::FillPath {
                path: Path::default(),
                transform: Transform::IDENTITY,
                paint: Paint::LinearGradient(LinearGradient {
                    start: Point::ZERO,
                    end: point(1, 1),
                    stops: Cow::Owned(vec![GradientStop {
                        offset: Fixed::ZERO,
                        color: color(1),
                    }]),
                    spread,
                    units,
                    transform: Transform::IDENTITY,
                }),
                opa: 255,
                fill_rule: FillRule::NonZero,
            }]));
        }
    }

    for line_cap in [LineCap::Butt, LineCap::Round, LineCap::Square] {
        for line_join in [LineJoin::Miter, LineJoin::Round, LineJoin::Bevel] {
            assert_same_bytes(&Scene::from_ops(vec![SceneOp::StrokePath {
                path: Path::default(),
                transform: Transform::IDENTITY,
                paint: Paint::Color(color(2)),
                width: fixed(1),
                opa: 255,
                line_cap,
                line_join,
                miter_limit: fixed(4),
                dash: Cow::Borrowed(&[]),
            }]));
        }
    }

    for composite in [
        CompositeMode::SourceOver,
        CompositeMode::Add,
        CompositeMode::Screen,
        CompositeMode::Multiply,
        CompositeMode::Darken,
        CompositeMode::Lighten,
        CompositeMode::Difference,
    ] {
        assert_same_bytes(&Scene::from_ops(vec![SceneOp::Blit {
            texture: ResourceRef::Index(1),
            pos: Point::ZERO,
            size: point(1, 1),
            transform: Transform::IDENTITY,
            quad: None,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite,
        }]));
    }
}

#[test]
fn nested_group_targets_are_body_relative_and_crc_covers_final_patches() {
    let scene = Scene::from_ops(vec![
        empty_group(),
        empty_group(),
        SceneOp::PopClip,
        SceneOp::GroupEnd,
        SceneOp::GroupEnd,
    ]);
    let payload = scene.encode().unwrap();
    let body = &payload[VectorChunkHeader::SIZE..];
    assert_eq!(body[0], TAG_GROUP_BEGIN);
    assert_eq!(body[6], TAG_GROUP_BEGIN);
    assert_eq!(body[12], TAG_POP_CLIP);
    assert_eq!(body[13], TAG_GROUP_END);
    assert_eq!(body[14], TAG_GROUP_END);
    assert_eq!(body[15], TAG_EOF);
    assert_eq!(u32::from_le_bytes(body[2..6].try_into().unwrap()), 15);
    assert_eq!(u32::from_le_bytes(body[8..12].try_into().unwrap()), 14);
    assert_eq!(
        u32::from_le_bytes(payload[4..8].try_into().unwrap()),
        crate::crc32::compute(body)
    );
    assert_eq!(payload, scene.encode().unwrap());
}

#[test]
fn planning_and_capacity_failures_leave_the_complete_backing_unchanged() {
    let group_error =
        VectorEncodeError::InvalidPayload(VectorReadError::Codec(CodecError::UnbalancedGroup));
    for invalid in [
        Scene::from_ops(vec![SceneOp::GroupEnd]),
        Scene::from_ops(vec![empty_group()]),
    ] {
        assert_eq!(invalid.encoded_len(), Err(group_error));

        let mut reserve_called = false;
        assert_eq!(
            invalid.encode_payload_with(|_, _| {
                reserve_called = true;
                Err(VectorEncodeError::AllocationFailed)
            }),
            Err(group_error)
        );
        assert!(!reserve_called);

        let mut backing = [0xa5; 16];
        let before = backing;
        assert_eq!(invalid.encode_into(&mut backing[3..13]), Err(group_error));
        assert_eq!(backing, before);
    }

    let scene = representative_scene();
    let needed = scene.encoded_len().unwrap();
    let mut backing = vec![0xa5; needed + 8];
    let before = backing.clone();
    assert_eq!(
        scene.encode_into(&mut backing[3..3 + needed - 1]),
        Err(VectorEncodeError::BufferTooSmall {
            needed,
            available: needed - 1,
        })
    );
    assert_eq!(backing, before);

    assert_eq!(
        scene.encode_into(&mut backing[3..3 + needed + 2]),
        Ok(needed)
    );
    assert_eq!(&backing[..3], &[0xa5; 3]);
    assert_eq!(&backing[3 + needed..], &[0xa5; 5]);
}

#[test]
fn allocation_failure_is_reported_after_exact_sizing() {
    let scene = representative_scene();
    let needed = scene.encoded_len().unwrap();
    let mut reserve_called = false;
    assert_eq!(
        scene.encode_payload_with(|out, requested| {
            reserve_called = true;
            assert!(out.is_empty());
            assert_eq!(requested, needed);
            Err(VectorEncodeError::AllocationFailed)
        }),
        Err(VectorEncodeError::AllocationFailed)
    );
    assert!(reserve_called);
}

#[test]
fn sizing_helpers_cover_varuint_and_wire_boundaries_without_allocating() {
    for (value, expected) in [
        (0, 1),
        (1, 1),
        (127, 1),
        (128, 2),
        (16_383, 2),
        (16_384, 3),
        (u32::MAX, 5),
    ] {
        assert_eq!(varuint_len(value), expected);
        let mut encoded = Vec::new();
        write_varuint(&mut encoded, value);
        assert_eq!(encoded.len(), expected);
    }
    for bytes in [0usize, 1, 127, 128, 16_383, 16_384] {
        assert_eq!(
            string_len(bytes),
            Ok(bytes + varuint_len(u32::try_from(bytes).unwrap()))
        );
    }

    assert_eq!(checked_wire_len(u32::MAX as usize), Ok(u32::MAX));
    #[cfg(target_pointer_width = "64")]
    assert_eq!(
        checked_wire_len(u32::MAX as usize + 1),
        Err(size_overflow())
    );

    assert_eq!(
        checked_payload_len(u32::MAX as usize - VectorChunkHeader::SIZE),
        Ok(u32::MAX as usize)
    );
    assert_eq!(
        checked_payload_len(u32::MAX as usize - VectorChunkHeader::SIZE + 1),
        Err(size_overflow())
    );
    assert_eq!(wire_collection_len(2, 4, 8), Ok(20));

    let mut len = CheckedLen::new(usize::MAX);
    assert_eq!(len.add(1), Err(size_overflow()));
    let mut len = CheckedLen::default();
    assert_eq!(len.add_product(usize::MAX, 2), Err(size_overflow()));
}
