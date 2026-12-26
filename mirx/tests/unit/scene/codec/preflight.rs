use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::path::Path;
use crate::scene::{
    CompositeMode, FillRule, GradientUnits, LinearGradient, Paint, RadialGradient, ResourceRef,
    SpreadMode,
};
use crate::types::{Color, Point, Rect, Transform};

const OP_COUNT: u32 = 12;
const PATH_COUNT: u32 = 6;
const STOP_COUNT: u32 = 3;
const DASH_COUNT: u32 = 2;
const GLYPH_COUNT: u32 = 2;
const STRING_BYTES: usize = 1;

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
    Color {
        r: value,
        g: value.wrapping_add(1),
        b: value.wrapping_add(2),
        a: 255,
    }
}

fn one_command_path() -> Path {
    Path::from_cmds(vec![PathCmd::Close])
}

fn representative_scene() -> Scene {
    let transform = Transform::translate(fixed(1), fixed(2));
    let quad = Some([point(0, 0), point(2, 0), point(2, 2), point(0, 2)]);
    Scene::from_ops(vec![
        SceneOp::GroupBegin {
            transform: Some(transform),
            projective: None,
            opacity: Some(200),
            clip: Some(ResourceRef::Token(String::from("c"))),
            mask: Some(ResourceRef::Inline(one_command_path())),
            filter: Some(ResourceRef::Index(7)),
            disjoint_hint: true,
        },
        SceneOp::PushClip {
            path: one_command_path(),
            transform,
            fill_rule: FillRule::EvenOdd,
        },
        SceneOp::PopClip,
        SceneOp::FillPath {
            path: Path::from_cmds(vec![
                PathCmd::MoveTo(point(0, 0)),
                PathCmd::LineTo(point(3, 4)),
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
        SceneOp::StrokePath {
            path: one_command_path(),
            transform,
            paint: Paint::RadialGradient(RadialGradient {
                center: point(2, 2),
                radius: fixed(2),
                focal: point(1, 1),
                focal_radius: fixed(1),
                stops: Cow::Owned(vec![GradientStop {
                    offset: Fixed::ZERO,
                    color: color(3),
                }]),
                spread: SpreadMode::Reflect,
                units: GradientUnits::ObjectBoundingBox,
                transform,
            }),
            width: fixed(1),
            opa: 230,
            line_cap: crate::scene::LineCap::Round,
            line_join: crate::scene::LineJoin::Bevel,
            miter_limit: fixed(4),
            dash: Cow::Owned(vec![fixed(1), fixed(2)]),
        },
        SceneOp::FillRect {
            area: Rect {
                x: fixed(0),
                y: fixed(0),
                w: fixed(4),
                h: fixed(3),
            },
            transform,
            quad,
            color: color(4),
            radius: fixed(1),
            opa: 220,
        },
        SceneOp::Border {
            area: Rect {
                x: fixed(0),
                y: fixed(0),
                w: fixed(4),
                h: fixed(3),
            },
            transform,
            quad,
            color: color(5),
            width: fixed(1),
            radius: fixed(1),
            opa: 210,
            overlay: crate::scene::OverlayKind::None,
        },
        SceneOp::GlyphRun {
            font: ResourceRef::Index(3),
            ppem: 18,
            pos: point(1, 2),
            transform,
            color: color(7),
            style: crate::scene::GlyphStyle::PLAIN,
            opa: 195,
            glyphs: vec![
                GlyphPlacement::new(42, point(0, 14)),
                GlyphPlacement::new(43, point(9, 14)).with_offset(point(0, -1)),
            ],
        },
        SceneOp::Line {
            p1: point(0, 0),
            p2: point(3, 3),
            transform,
            color: color(7),
            width: fixed(1),
            opa: 190,
        },
        SceneOp::Arc {
            center: point(2, 2),
            transform,
            radius: fixed(2),
            start_angle: Fixed::ZERO,
            end_angle: fixed(1),
            color: color(8),
            width: fixed(1),
            opa: 180,
        },
        SceneOp::Blit {
            texture: ResourceRef::Inline(one_command_path()),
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
        SceneOp::GroupEnd,
    ])
}

fn decoded_bytes() -> usize {
    OP_COUNT as usize * size_of::<SceneOp>()
        + PATH_COUNT as usize * size_of::<PathCmd>()
        + STOP_COUNT as usize * size_of::<GradientStop>()
        + DASH_COUNT as usize * size_of::<Fixed>()
        + GLYPH_COUNT as usize * size_of::<GlyphPlacement>()
        + STRING_BYTES
}

fn exact_limits() -> PayloadLimits {
    PayloadLimits::HOST
        .with_max_scene_ops(OP_COUNT)
        .with_max_path_commands(PATH_COUNT)
        .with_max_gradient_stops(STOP_COUNT)
        .with_max_dash_elements(DASH_COUNT)
        .with_max_positioned_glyphs(GLYPH_COUNT)
        .with_max_string_bytes(STRING_BYTES)
        .with_max_decoded_bytes(decoded_bytes())
}

fn payload_from_body(body: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(VectorChunkHeader::SIZE + body.len());
    payload.push(VectorChunkHeader::MAGIC);
    payload.push(VERSION);
    payload.push(DEFAULT_SCALE);
    payload.push(0);
    payload.extend_from_slice(&crate::crc32::compute(body).to_le_bytes());
    payload.extend_from_slice(body);
    payload
}

fn refresh_payload_crc(payload: &mut [u8]) {
    let crc = crate::crc32::compute(&payload[VectorChunkHeader::SIZE..]);
    payload[4..8].copy_from_slice(&crc.to_le_bytes());
}

#[derive(Default)]
struct TrackingAllocator {
    calls: usize,
    fail_at: Option<usize>,
    reserve_requests: Vec<usize>,
    string_requests: Vec<usize>,
}

impl TrackingAllocator {
    fn failing_at(call: usize) -> Self {
        Self {
            fail_at: Some(call),
            ..Self::default()
        }
    }

    fn begin_call(&mut self) -> Result<(), VectorReadError> {
        let call = self.calls;
        self.calls += 1;
        if self.fail_at == Some(call) {
            Err(VectorReadError::AllocationFailed)
        } else {
            Ok(())
        }
    }
}

impl DecodeAllocator for TrackingAllocator {
    type Error = VectorReadError;

    fn reserve<T>(&mut self, values: &mut Vec<T>, additional: usize) -> Result<(), Self::Error> {
        self.reserve_requests.push(additional);
        self.begin_call()?;
        values
            .try_reserve_exact(additional)
            .map_err(|_| VectorReadError::AllocationFailed)
    }

    fn copy_string(&mut self, value: &str) -> Result<String, Self::Error> {
        self.string_requests.push(value.len());
        self.begin_call()?;
        let mut string = String::new();
        string
            .try_reserve_exact(value.len())
            .map_err(|_| VectorReadError::AllocationFailed)?;
        string.push_str(value);
        Ok(string)
    }
}

#[test]
fn accepts_every_shipped_op_and_exact_component_budgets() {
    let scene = representative_scene();
    let payload = scene.encode().unwrap();
    assert_eq!(Scene::preflight(&payload, &exact_limits()), Ok(()));
    assert_eq!(
        Scene::decode_with_limits(&payload, &exact_limits()),
        Ok(scene)
    );
}

#[test]
fn typed_scene_validation_uses_the_preflight_budget_model() {
    let scene = representative_scene();
    let exact = exact_limits();
    assert_eq!(scene.validate_limits(&exact), Ok(()));
    assert_eq!(
        scene.validate_limits(&exact.with_max_scene_ops(OP_COUNT - 1)),
        Err(VectorReadError::TooManySceneOps {
            count: OP_COUNT,
            limit: OP_COUNT - 1,
        })
    );
    assert_eq!(
        scene.validate_limits(&exact.with_max_path_commands(PATH_COUNT - 1)),
        Err(VectorReadError::TooManyPathCommands {
            count: PATH_COUNT,
            limit: PATH_COUNT - 1,
        })
    );
    assert_eq!(
        scene.validate_limits(&exact.with_max_gradient_stops(STOP_COUNT - 1)),
        Err(VectorReadError::TooManyGradientStops {
            count: STOP_COUNT,
            limit: STOP_COUNT - 1,
        })
    );
    assert_eq!(
        scene.validate_limits(&exact.with_max_dash_elements(DASH_COUNT - 1)),
        Err(VectorReadError::TooManyDashElements {
            count: DASH_COUNT,
            limit: DASH_COUNT - 1,
        })
    );
    assert_eq!(
        scene.validate_limits(&exact.with_max_string_bytes(STRING_BYTES - 1)),
        Err(VectorReadError::StringBytesLimitExceeded {
            needed: STRING_BYTES,
            limit: STRING_BYTES - 1,
        })
    );
    assert_eq!(
        scene.validate_limits(&exact.with_max_decoded_bytes(decoded_bytes() - 1)),
        Err(VectorReadError::DecodedBytesLimitExceeded {
            needed: decoded_bytes(),
            limit: decoded_bytes() - 1,
        })
    );
}

#[test]
fn bounded_decode_reports_each_owned_reserve_failure() {
    let scene = representative_scene();
    let payload = scene.encode().unwrap();
    let mut successful = TrackingAllocator::default();
    assert_eq!(
        decode_payload_with_allocator(&payload, &exact_limits(), &mut successful),
        Ok(scene)
    );
    assert!(successful.calls > 1);

    for fail_at in 0..successful.calls {
        let mut failing = TrackingAllocator::failing_at(fail_at);
        assert_eq!(
            decode_payload_with_allocator(&payload, &exact_limits(), &mut failing),
            Err(VectorReadError::AllocationFailed),
            "allocation call {fail_at} did not fail"
        );
        assert_eq!(failing.calls, fail_at + 1);
    }
}

#[test]
fn bounded_decode_completes_preflight_before_the_first_reserve() {
    let payload = representative_scene().encode().unwrap();
    let limits = exact_limits().with_max_scene_ops(OP_COUNT - 1);
    let mut allocator = TrackingAllocator::failing_at(0);
    assert_eq!(
        decode_payload_with_allocator(&payload, &limits, &mut allocator),
        Err(VectorReadError::TooManySceneOps {
            count: OP_COUNT,
            limit: OP_COUNT - 1,
        })
    );
    assert_eq!(allocator.calls, 0);
}

#[test]
fn enforces_every_aggregate_budget() {
    let payload = representative_scene().encode().unwrap();
    let exact = exact_limits();

    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_scene_ops(OP_COUNT - 1)),
        Err(VectorReadError::TooManySceneOps {
            count: OP_COUNT,
            limit: OP_COUNT - 1,
        })
    );
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_path_commands(PATH_COUNT - 1),),
        Err(VectorReadError::TooManyPathCommands {
            count: PATH_COUNT,
            limit: PATH_COUNT - 1,
        })
    );
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_gradient_stops(STOP_COUNT - 1),),
        Err(VectorReadError::TooManyGradientStops {
            count: STOP_COUNT,
            limit: STOP_COUNT - 1,
        })
    );
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_dash_elements(DASH_COUNT - 1),),
        Err(VectorReadError::TooManyDashElements {
            count: DASH_COUNT,
            limit: DASH_COUNT - 1,
        })
    );
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_positioned_glyphs(GLYPH_COUNT - 1),),
        Err(VectorReadError::TooManyPositionedGlyphs {
            count: GLYPH_COUNT,
            limit: GLYPH_COUNT - 1,
        })
    );
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_string_bytes(STRING_BYTES - 1),),
        Err(VectorReadError::StringBytesLimitExceeded {
            needed: STRING_BYTES,
            limit: STRING_BYTES - 1,
        })
    );
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_decoded_bytes(decoded_bytes() - 1),),
        Err(VectorReadError::DecodedBytesLimitExceeded {
            needed: decoded_bytes(),
            limit: decoded_bytes() - 1,
        })
    );
}

#[test]
fn validates_fixed_header_crc_and_exact_payload_end() {
    let valid = payload_from_body(&[TAG_EOF]);
    let zero = PayloadLimits::HOST
        .with_max_scene_ops(0)
        .with_max_path_commands(0)
        .with_max_gradient_stops(0)
        .with_max_dash_elements(0)
        .with_max_string_bytes(0)
        .with_max_decoded_bytes(0);
    assert_eq!(Scene::preflight(&valid, &zero), Ok(()));
    for available in 0..VectorChunkHeader::SIZE {
        assert_eq!(
            Scene::preflight(&valid[..available], &PayloadLimits::HOST),
            Err(VectorReadError::Codec(CodecError::UnexpectedEof))
        );
    }

    let mut magic = valid.clone();
    magic[0] = 0xff;
    assert_eq!(
        Scene::preflight(&magic, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::BadMagic))
    );

    let mut version = valid.clone();
    version[1] = VERSION + 1;
    assert_eq!(
        Scene::preflight(&version, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnknownVersion(
            VERSION + 1
        )))
    );

    let mut scale = valid.clone();
    scale[2] = DEFAULT_SCALE + 1;
    assert_eq!(
        Scene::preflight(&scale, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnsupportedScale(
            DEFAULT_SCALE + 1
        )))
    );

    let mut flags = valid.clone();
    flags[3] = 1;
    assert_eq!(
        Scene::preflight(&flags, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnknownFlags(1)))
    );

    let mut crc = valid.clone();
    crc[8] = TAG_POP_CLIP;
    assert!(matches!(
        Scene::preflight(&crc, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::CrcMismatch { .. }))
    ));

    let trailing = payload_from_body(&[TAG_EOF, 0xaa]);
    assert_eq!(
        Scene::preflight(&trailing, &PayloadLimits::HOST),
        Err(VectorReadError::PayloadLengthMismatch {
            expected: VectorChunkHeader::SIZE + 1,
            actual: VectorChunkHeader::SIZE + 2,
        })
    );
    assert_eq!(
        Scene::decode(&trailing),
        Err(VectorReadError::PayloadLengthMismatch {
            expected: VectorChunkHeader::SIZE + 1,
            actual: VectorChunkHeader::SIZE + 2,
        })
    );

    let empty_body = payload_from_body(&[]);
    assert_eq!(
        Scene::preflight(&empty_body, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnexpectedEof))
    );
}

#[test]
fn bounds_extension_records_without_charging_decoded_bytes() {
    let payload = payload_from_body(&[0x40, 0, 0x7f, 1, 0xaa, TAG_EOF]);
    let exact = PayloadLimits::HOST
        .with_max_scene_ops(2)
        .with_max_decoded_bytes(0);
    assert_eq!(Scene::preflight(&payload, &exact), Ok(()));
    let mut allocator = TrackingAllocator::default();
    assert_eq!(
        decode_payload_with_allocator(&payload, &exact, &mut allocator),
        Ok(Scene::default())
    );
    assert_eq!(allocator.reserve_requests, vec![0]);
    assert!(allocator.string_requests.is_empty());
    assert_eq!(
        Scene::preflight(&payload, &exact.with_max_scene_ops(1)),
        Err(VectorReadError::TooManySceneOps { count: 2, limit: 1 })
    );

    let truncated = payload_from_body(&[0x40, 2, 0xaa]);
    assert_eq!(
        Scene::preflight(&truncated, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnexpectedEof))
    );
}

#[test]
fn declared_lengths_must_fit_before_caller_limits_are_applied() {
    let mut path = vec![TAG_PUSH_CLIP, 0];
    super::super::write_varuint(&mut path, u32::MAX);
    let path = payload_from_body(&path);
    assert_eq!(
        Scene::preflight(&path, &PayloadLimits::HOST.with_max_path_commands(0),),
        Err(VectorReadError::Codec(CodecError::UnexpectedEof))
    );

    let mut token = vec![TAG_GLYPH_RUN, 0, RES_KIND_TOKEN];
    super::super::write_varuint(&mut token, u32::MAX);
    let token = payload_from_body(&token);
    assert_eq!(
        Scene::preflight(&token, &PayloadLimits::HOST.with_max_string_bytes(0)),
        Err(VectorReadError::Codec(CodecError::UnexpectedEof))
    );

    let overflow = payload_from_body(&[0x40, 0xff, 0xff, 0xff, 0xff, 0x10]);
    assert_eq!(
        Scene::preflight(&overflow, &PayloadLimits::HOST),
        Err(VectorReadError::SizeOverflow)
    );
}

#[test]
fn validates_utf8_tags_groups_and_skip_offsets() {
    let invalid_token = payload_from_body(&[TAG_GLYPH_RUN, 0, RES_KIND_TOKEN, 1, 0xff, TAG_EOF]);
    assert_eq!(
        Scene::preflight(&invalid_token, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::BadUtf8))
    );

    let unknown = payload_from_body(&[0x3f, TAG_EOF]);
    assert_eq!(
        Scene::preflight(&unknown, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnknownTag(0x3f)))
    );

    let unbalanced = payload_from_body(&[TAG_GROUP_END, TAG_EOF]);
    assert_eq!(
        Scene::preflight(&unbalanced, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::UnbalancedGroup))
    );

    let mut bad_skip = vec![TAG_GROUP_BEGIN, 0];
    bad_skip.extend_from_slice(&2u32.to_le_bytes());
    bad_skip.push(TAG_EOF);
    let bad_skip = payload_from_body(&bad_skip);
    assert_eq!(
        Scene::preflight(&bad_skip, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::BadSkipOffset))
    );

    // Skip offset pointing inside GroupBegin's own header (at bits byte 0x02 == SLOT_OPACITY).
    let mut header_skip = vec![TAG_GROUP_BEGIN, SLOT_OPACITY as u8];
    header_skip.extend_from_slice(&2u32.to_le_bytes());
    header_skip.push(255); // opacity payload
    header_skip.push(TAG_GROUP_END);
    header_skip.push(TAG_EOF);
    let header_skip = payload_from_body(&header_skip);
    assert_eq!(
        Scene::preflight(&header_skip, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::BadSkipOffset))
    );
    assert_eq!(
        Scene::decode(&header_skip),
        Err(VectorReadError::Codec(CodecError::BadSkipOffset))
    );

    // Nested groups whose skip targets are swapped (inner points to outer's TAG_GROUP_END).
    // Outer GroupBegin: [0]=TAG_GROUP_BEGIN, [1]=0, [2..6]=target(14)
    // Inner GroupBegin: [6]=TAG_GROUP_BEGIN, [7]=0, [8..12]=target(14)  <-- wrong! should be 13
    // Inner GroupEnd:   [12]=TAG_GROUP_END
    // Outer GroupEnd:   [13]=TAG_GROUP_END
    // EOF:              [14]=TAG_EOF
    let mut swapped_nested = vec![TAG_GROUP_BEGIN, 0];
    swapped_nested.extend_from_slice(&14u32.to_le_bytes());
    swapped_nested.push(TAG_GROUP_BEGIN);
    swapped_nested.push(0);
    swapped_nested.extend_from_slice(&14u32.to_le_bytes());
    swapped_nested.push(TAG_GROUP_END);
    swapped_nested.push(TAG_GROUP_END);
    swapped_nested.push(TAG_EOF);
    let swapped_nested = payload_from_body(&swapped_nested);
    assert_eq!(
        Scene::preflight(&swapped_nested, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::BadSkipOffset))
    );
    assert_eq!(
        Scene::decode(&swapped_nested),
        Err(VectorReadError::Codec(CodecError::BadSkipOffset))
    );
}

#[test]
fn every_truncated_complex_body_is_rejected_without_panicking() {
    let payload = representative_scene().encode().unwrap();
    let body = &payload[VectorChunkHeader::SIZE..];
    for available in 0..body.len() {
        let truncated = payload_from_body(&body[..available]);
        assert!(
            Scene::preflight(&truncated, &PayloadLimits::HOST).is_err(),
            "accepted body prefix of {available} bytes"
        );
    }
}

#[test]
fn posed_run_preflight_rejects_truncation_and_non_unit_direction() {
    let scene = Scene::from_ops(vec![SceneOp::PosedGlyphRun {
        font: ResourceRef::Index(1),
        ppem: 16,
        pos: Point::ZERO,
        transform: Transform::IDENTITY,
        color: color(1),
        style: crate::scene::GlyphStyle::PLAIN,
        opa: 255,
        glyphs: vec![GlyphPose::new(
            7,
            point(2, 3),
            Point::new(Fixed::ONE, Fixed::ZERO),
        )],
    }]);
    let payload = scene.encode().unwrap();
    let body = &payload[VectorChunkHeader::SIZE..];
    for available in 0..body.len() {
        let truncated = payload_from_body(&body[..available]);
        assert!(Scene::preflight(&truncated, &PayloadLimits::HOST).is_err());
    }

    let mut invalid = payload;
    invalid[VectorChunkHeader::SIZE + 33..VectorChunkHeader::SIZE + 41].fill(0);
    refresh_payload_crc(&mut invalid);
    assert_eq!(
        Scene::preflight(&invalid, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::InvalidGlyphDirection))
    );
}

#[test]
fn retained_field_bits_and_nonminimal_varuint_match_the_legacy_codec() {
    let scene = Scene::from_ops(vec![SceneOp::FillRect {
        area: Rect {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            w: Fixed::ONE,
            h: Fixed::ONE,
        },
        transform: Transform::IDENTITY,
        quad: None,
        color: color(9),
        radius: Fixed::ZERO,
        opa: 255,
    }]);
    let mut unknown_field = scene.encode().unwrap();
    unknown_field[VectorChunkHeader::SIZE + 1] |= 0x80;
    refresh_payload_crc(&mut unknown_field);
    assert_eq!(
        Scene::preflight(&unknown_field, &PayloadLimits::HOST),
        Ok(())
    );
    assert!(Scene::decode(&unknown_field).is_ok());

    let unknown_slot = payload_from_body(&[
        TAG_GROUP_BEGIN,
        0x80,
        0x01,
        8,
        0,
        0,
        0,
        TAG_GROUP_END,
        TAG_EOF,
    ]);
    assert_eq!(
        Scene::preflight(&unknown_slot, &PayloadLimits::HOST),
        Ok(())
    );
    assert!(Scene::decode(&unknown_slot).is_ok());

    let nonminimal = payload_from_body(&[0x40, 0x80, 0, TAG_EOF]);
    assert_eq!(Scene::preflight(&nonminimal, &PayloadLimits::HOST), Ok(()));
    assert!(Scene::decode(&nonminimal).is_ok());
}

#[test]
fn gradient_stops_fail_before_allocating_or_writing_output() {
    let mut scene = representative_scene();
    let gradient = scene
        .ops
        .iter_mut()
        .find_map(|op| match op {
            SceneOp::FillPath {
                paint: Paint::LinearGradient(gradient),
                ..
            } => Some(gradient),
            _ => None,
        })
        .unwrap();
    gradient.stops = Cow::Owned(vec![
        GradientStop {
            offset: Fixed::ONE,
            color: color(1),
        },
        GradientStop {
            offset: Fixed::ZERO,
            color: color(2),
        },
    ]);

    assert_eq!(
        scene.encode(),
        Err(crate::scene::VectorEncodeError::InvalidPayload(
            VectorReadError::Codec(CodecError::InvalidGradientStops)
        ))
    );
    assert_eq!(
        scene.validate_limits(&PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::InvalidGradientStops))
    );
    let mut output = [0xa5; 512];
    assert!(scene.encode_into(&mut output).is_err());
    assert!(output.iter().all(|byte| *byte == 0xa5));

    let stop_bytes = |offsets: &[Fixed]| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(offsets.len() as u32).to_le_bytes());
        for offset in offsets {
            bytes.extend_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&[1, 2, 3, 4]);
        }
        bytes
    };
    for offsets in [
        &[][..],
        &[Fixed::from_int(-1)][..],
        &[Fixed::from_int(2)][..],
        &[Fixed::ONE, Fixed::ZERO][..],
    ] {
        let bytes = stop_bytes(offsets);
        assert_eq!(
            Scanner::new(&bytes, PayloadLimits::HOST).scan_gradient_stops(),
            Err(VectorReadError::Codec(CodecError::InvalidGradientStops))
        );
    }
    let valid = stop_bytes(&[Fixed::ZERO, Fixed::ZERO, Fixed::ONE]);
    assert_eq!(
        Scanner::new(&valid, PayloadLimits::HOST).scan_gradient_stops(),
        Ok(())
    );

    let mut payload = representative_scene().encode().unwrap();
    let encoded_stops = [
        2, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 255, 0, 1, 0, 0, 2, 3, 4, 255,
    ];
    let offset = payload
        .windows(encoded_stops.len())
        .position(|window| window == encoded_stops)
        .unwrap();
    payload[offset + 4..offset + 8].copy_from_slice(&Fixed::from_int(2).to_le_bytes());
    refresh_payload_crc(&mut payload);
    assert_eq!(
        Scene::preflight(&payload, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::InvalidGradientStops))
    );
    assert_eq!(
        Scene::decode_with_limits(&payload, &PayloadLimits::HOST),
        Err(VectorReadError::Codec(CodecError::InvalidGradientStops))
    );
    assert_eq!(
        Scene::decode(&payload),
        Err(VectorReadError::Codec(CodecError::InvalidGradientStops))
    );
}
