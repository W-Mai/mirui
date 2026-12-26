use alloc::vec::Vec;

use super::{
    ByteSink, CodecError, DEFAULT_SCALE, FIELD_ALPHA, FIELD_COMPOSITE, FIELD_QUAD, FIELD_RADIUS,
    FIELD_SRC_RECT, FIELD_TRANSFORM, SLOT_CLIP, SLOT_DISJOINT_HINT, SLOT_FILTER, SLOT_MASK,
    SLOT_OPACITY, SLOT_PROJECTIVE, SLOT_TRANSFORM, TAG_EOF, TAG_GROUP_BEGIN, TAG_GROUP_END,
    VERSION, field_bits, write_op, write_resource_ref, write_transform, write_transform_3d,
    write_varuint,
};
use crate::path::{Path, PathCmd};
use crate::scene::{
    GlyphPlacement, GlyphPose, Paint, ResourceRef, Scene, SceneOp, VectorChunkHeader,
    VectorReadError,
};

/// Failure while encoding a canonical MIRX VECTOR payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum VectorEncodeError {
    /// The scene cannot produce a structurally valid VECTOR payload.
    InvalidPayload(VectorReadError),
    /// The caller-provided output slice cannot hold the complete payload.
    BufferTooSmall { needed: usize, available: usize },
    /// The exact output allocation could not be reserved.
    AllocationFailed,
}

impl core::fmt::Display for VectorEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidPayload(err) => write!(f, "invalid VECTOR scene: {err}"),
            Self::BufferTooSmall { needed, available } => write!(
                f,
                "VECTOR output buffer too small: needed {needed} bytes, available {available}"
            ),
            Self::AllocationFailed => f.write_str("VECTOR encode allocation failed"),
        }
    }
}

impl core::error::Error for VectorEncodeError {}

impl From<VectorReadError> for VectorEncodeError {
    fn from(value: VectorReadError) -> Self {
        Self::InvalidPayload(value)
    }
}

impl Scene {
    /// Returns the exact size of this scene's canonical VECTOR payload.
    pub fn encoded_len(&self) -> Result<usize, VectorEncodeError> {
        Ok(self.payload_plan()?.encoded_len())
    }

    /// Encodes a canonical VECTOR payload into the start of `out`.
    ///
    /// The complete scene is validated before output capacity is inspected.
    /// Errors leave `out` unchanged, and success preserves any unused suffix.
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, VectorEncodeError> {
        self.payload_plan()?.copy_payload_into(out)
    }

    /// Allocates and encodes one exact-length canonical VECTOR payload.
    pub fn encode(&self) -> Result<Vec<u8>, VectorEncodeError> {
        self.payload_plan()?.payload_to_vec()
    }

    pub(crate) fn payload_plan(&self) -> Result<VectorPayloadPlan<'_>, VectorEncodeError> {
        VectorPayloadPlan::new(self)
    }

    #[cfg(test)]
    fn encode_payload_with(
        &self,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), VectorEncodeError>,
    ) -> Result<Vec<u8>, VectorEncodeError> {
        self.payload_plan()?.payload_to_vec_with(reserve)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct VectorPayloadPlan<'a> {
    scene: &'a Scene,
    body_len: usize,
    payload_len: usize,
}

impl<'a> VectorPayloadPlan<'a> {
    fn new(scene: &'a Scene) -> Result<Self, VectorEncodeError> {
        let body_len = checked_body_len(scene)?;
        let payload_len = checked_payload_len(body_len)?;
        Ok(Self {
            scene,
            body_len,
            payload_len,
        })
    }

    pub(crate) const fn encoded_len(self) -> usize {
        self.payload_len
    }

    pub(crate) fn copy_payload_into(self, out: &mut [u8]) -> Result<usize, VectorEncodeError> {
        let needed = self.encoded_len();
        if out.len() < needed {
            return Err(VectorEncodeError::BufferTooSmall {
                needed,
                available: out.len(),
            });
        }
        self.emit_payload(&mut out[..needed]);
        Ok(needed)
    }

    pub(crate) fn payload_to_vec(self) -> Result<Vec<u8>, VectorEncodeError> {
        self.payload_to_vec_with(|out, needed| {
            out.try_reserve_exact(needed)
                .map_err(|_| VectorEncodeError::AllocationFailed)
        })
    }

    fn payload_to_vec_with(
        self,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), VectorEncodeError>,
    ) -> Result<Vec<u8>, VectorEncodeError> {
        let needed = self.encoded_len();
        let mut out = Vec::new();
        reserve(&mut out, needed)?;
        out.resize(needed, 0);
        self.emit_payload(&mut out);
        Ok(out)
    }

    fn emit_payload(self, out: &mut [u8]) {
        debug_assert_eq!(out.len(), self.payload_len);
        out.fill(0);
        let (header, body) = out.split_at_mut(VectorChunkHeader::SIZE);

        {
            let mut writer = SliceWriter::new(body);
            let mut group_head = None;
            for op in &self.scene.ops {
                match op {
                    SceneOp::GroupBegin {
                        transform,
                        projective,
                        opacity,
                        clip,
                        mask,
                        filter,
                        disjoint_hint,
                    } => {
                        writer.push(TAG_GROUP_BEGIN);
                        let bits = group_bits(
                            transform,
                            projective,
                            opacity,
                            clip,
                            mask,
                            filter,
                            *disjoint_hint,
                        );
                        write_varuint(&mut writer, bits);
                        let patch_pos = writer.position();
                        let previous = group_head
                            .map(|position| {
                                u32::try_from(position).expect("validated VECTOR group offset")
                            })
                            .unwrap_or(0);
                        writer.extend_from_slice(&previous.to_le_bytes());
                        if let Some(transform) = transform {
                            write_transform(&mut writer, *transform);
                        }
                        if let Some(value) = projective.filter(|value| !value.is_identity()) {
                            write_transform_3d(&mut writer, value);
                        }
                        if let Some(opacity) = opacity {
                            writer.push(*opacity);
                        }
                        if let Some(clip) = clip {
                            write_resource_ref(&mut writer, clip);
                        }
                        if let Some(mask) = mask {
                            write_resource_ref(&mut writer, mask);
                        }
                        if let Some(filter) = filter {
                            write_resource_ref(&mut writer, filter);
                        }
                        group_head = Some(patch_pos);
                    }
                    SceneOp::GroupEnd => {
                        let patch_pos = group_head.expect("validated VECTOR group balance");
                        let previous = writer.read_u32(patch_pos);
                        group_head = if previous == 0 {
                            None
                        } else {
                            Some(usize::try_from(previous).expect("u32 fits usize"))
                        };
                        writer.push(TAG_GROUP_END);
                        let target = u32::try_from(writer.position())
                            .expect("validated VECTOR group target");
                        writer.patch_u32(patch_pos, target);
                    }
                    _ => write_op(&mut writer, op).expect("validated non-group VECTOR op"),
                }
            }
            debug_assert!(group_head.is_none());
            writer.push(TAG_EOF);
            debug_assert_eq!(writer.position(), self.body_len);
        }

        let crc = crate::crc32::compute(body);
        header[0] = VectorChunkHeader::MAGIC;
        header[1] = VERSION;
        header[2] = DEFAULT_SCALE;
        header[3] = 0;
        header[4..8].copy_from_slice(&crc.to_le_bytes());
    }
}

#[derive(Clone, Copy, Default)]
struct CheckedLen(usize);

impl CheckedLen {
    const fn new(value: usize) -> Self {
        Self(value)
    }

    fn add(&mut self, bytes: usize) -> Result<(), VectorEncodeError> {
        self.0 = self.0.checked_add(bytes).ok_or_else(size_overflow)?;
        Ok(())
    }

    fn add_product(&mut self, count: usize, item_size: usize) -> Result<(), VectorEncodeError> {
        let bytes = count.checked_mul(item_size).ok_or_else(size_overflow)?;
        self.add(bytes)
    }

    const fn get(self) -> usize {
        self.0
    }
}

fn checked_body_len(scene: &Scene) -> Result<usize, VectorEncodeError> {
    let mut len = CheckedLen::default();
    let mut depth = 0usize;
    for op in &scene.ops {
        match op {
            SceneOp::GroupBegin { .. } => {
                depth = depth.checked_add(1).ok_or_else(size_overflow)?;
                len.add(group_begin_len(op)?)?;
            }
            SceneOp::GroupEnd => {
                if depth == 0 {
                    return Err(invalid_scene(CodecError::UnbalancedGroup));
                }
                depth -= 1;
                len.add(1)?;
            }
            _ => len.add(op_len(op)?)?,
        }
    }
    if depth != 0 {
        return Err(invalid_scene(CodecError::UnbalancedGroup));
    }
    len.add(1)?;
    Ok(len.get())
}

fn checked_payload_len(body_len: usize) -> Result<usize, VectorEncodeError> {
    let payload_len = VectorChunkHeader::SIZE
        .checked_add(body_len)
        .ok_or_else(size_overflow)?;
    u32::try_from(payload_len).map_err(|_| size_overflow())?;
    Ok(payload_len)
}

fn group_begin_len(op: &SceneOp) -> Result<usize, VectorEncodeError> {
    let SceneOp::GroupBegin {
        transform,
        projective,
        opacity,
        clip,
        mask,
        filter,
        disjoint_hint,
    } = op
    else {
        unreachable!("group size requires a group begin")
    };
    let bits = group_bits(
        transform,
        projective,
        opacity,
        clip,
        mask,
        filter,
        *disjoint_hint,
    );
    let mut len = CheckedLen::new(1 + varuint_len(bits) + 4);
    if transform.is_some() {
        len.add(24)?;
    }
    if projective.is_some_and(|value| !value.is_identity()) {
        len.add(crate::types::Transform3D::WIRE_SIZE)?;
    }
    if opacity.is_some() {
        len.add(1)?;
    }
    if let Some(resource) = clip {
        len.add(resource_ref_len(resource)?)?;
    }
    if let Some(resource) = mask {
        len.add(resource_ref_len(resource)?)?;
    }
    if let Some(resource) = filter {
        len.add(resource_ref_len(resource)?)?;
    }
    Ok(len.get())
}

fn op_len(op: &SceneOp) -> Result<usize, VectorEncodeError> {
    let mut len = CheckedLen::new(2);
    match op {
        SceneOp::GroupBegin { .. } | SceneOp::GroupEnd => {
            unreachable!("group ops have dedicated sizing")
        }
        SceneOp::FillPath {
            path,
            transform,
            paint,
            ..
        } => {
            len.add(path_len(path)?)?;
            len.add(paint_len(paint)?)?;
            len.add(2)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
        }
        SceneOp::StrokePath {
            path,
            transform,
            paint,
            dash,
            ..
        } => {
            len.add(path_len(path)?)?;
            len.add(paint_len(paint)?)?;
            len.add(11)?;
            len.add(wire_collection_len(dash.len(), 4, 4)?)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
        }
        SceneOp::PushClip {
            path, transform, ..
        } => {
            len.add(path_len(path)?)?;
            len.add(1)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
        }
        SceneOp::PopClip => return Ok(1),
        SceneOp::FillRect {
            transform,
            quad,
            radius,
            ..
        } => {
            len.add(21)?;
            len.add(optional_len(field_bits(transform, quad, Some(*radius))))?;
        }
        SceneOp::Border {
            transform,
            quad,
            radius,
            ..
        } => {
            len.add(25)?;
            len.add(optional_len(field_bits(transform, quad, Some(*radius))))?;
        }
        SceneOp::GlyphRun {
            font,
            ppem,
            transform,
            style,
            glyphs,
            ..
        } => {
            if *ppem == 0 {
                return Err(invalid_scene(CodecError::InvalidPpem));
            }
            len.add(resource_ref_len(font)?)?;
            len.add(15)?;
            let count = checked_wire_len(glyphs.len())?;
            len.add(wire_collection_len(
                glyphs.len(),
                varuint_len(count),
                GlyphPlacement::WIRE_SIZE,
            )?)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
            if !style.is_plain() {
                len.add(match style.underline_spec() {
                    Some(ul) if ul.color.is_some() => 6,
                    _ => 2,
                })?;
            }
        }
        SceneOp::PosedGlyphRun {
            font,
            ppem,
            transform,
            style,
            glyphs,
            ..
        } => {
            if *ppem == 0 {
                return Err(invalid_scene(CodecError::InvalidPpem));
            }
            if glyphs.iter().any(|glyph| !glyph.has_unit_tangent()) {
                return Err(invalid_scene(CodecError::InvalidGlyphDirection));
            }
            len.add(resource_ref_len(font)?)?;
            len.add(15)?;
            let count = checked_wire_len(glyphs.len())?;
            len.add(wire_collection_len(
                glyphs.len(),
                varuint_len(count),
                GlyphPose::WIRE_SIZE,
            )?)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
            if !style.is_plain() {
                len.add(match style.underline_spec() {
                    Some(ul) if ul.color.is_some() => 6,
                    _ => 2,
                })?;
            }
        }
        SceneOp::Line { transform, .. } => {
            len.add(25)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
        }
        SceneOp::Arc { transform, .. } => {
            len.add(29)?;
            if !transform.is_identity() {
                len.add(24)?;
            }
        }
        SceneOp::Blit {
            texture,
            transform,
            quad,
            src_rect,
            opa,
            radius,
            composite,
            ..
        } => {
            len.add(resource_ref_len(texture)?)?;
            len.add(16)?;
            let bits = field_bits(transform, quad, Some(*radius))
                | if *opa != 255 { FIELD_ALPHA } else { 0 }
                | if matches!(composite, crate::scene::CompositeMode::SourceOver) {
                    0
                } else {
                    FIELD_COMPOSITE
                }
                | if src_rect.is_some() {
                    FIELD_SRC_RECT
                } else {
                    0
                };
            len.add(optional_len(bits))?;
            if bits & FIELD_ALPHA != 0 {
                len.add(1)?;
            }
            if bits & FIELD_COMPOSITE != 0 {
                len.add(1)?;
            }
            if bits & FIELD_SRC_RECT != 0 {
                len.add(16)?;
            }
        }
    }
    Ok(len.get())
}

fn path_len(path: &Path) -> Result<usize, VectorEncodeError> {
    let count = checked_wire_len(path.cmds.len())?;
    let mut len = CheckedLen::new(varuint_len(count));
    for command in &path.cmds {
        len.add(match command {
            PathCmd::MoveTo(_) | PathCmd::LineTo(_) => 9,
            PathCmd::QuadTo { .. } => 17,
            PathCmd::CubicTo { .. } => 25,
            PathCmd::Close => 1,
        })?;
    }
    Ok(len.get())
}

fn paint_len(paint: &Paint) -> Result<usize, VectorEncodeError> {
    match paint {
        Paint::Color(_) => Ok(5),
        Paint::LinearGradient(gradient) => {
            if !crate::scene::GradientStop::sequence_is_valid(&gradient.stops) {
                return Err(invalid_scene(CodecError::InvalidGradientStops));
            }
            let mut len = CheckedLen::new(43);
            len.add(wire_collection_len(gradient.stops.len(), 4, 8)?)?;
            Ok(len.get())
        }
        Paint::RadialGradient(gradient) => {
            if !crate::scene::GradientStop::sequence_is_valid(&gradient.stops) {
                return Err(invalid_scene(CodecError::InvalidGradientStops));
            }
            let mut len = CheckedLen::new(51);
            len.add(wire_collection_len(gradient.stops.len(), 4, 8)?)?;
            Ok(len.get())
        }
    }
}

fn resource_ref_len(resource: &ResourceRef) -> Result<usize, VectorEncodeError> {
    match resource {
        ResourceRef::Index(_) => Ok(5),
        ResourceRef::Token(token) => {
            let mut len = CheckedLen::new(1);
            len.add(string_len(token.len())?)?;
            Ok(len.get())
        }
        ResourceRef::Inline(path) => {
            let mut len = CheckedLen::new(1);
            len.add(path_len(path)?)?;
            Ok(len.get())
        }
    }
}

fn string_len(bytes: usize) -> Result<usize, VectorEncodeError> {
    let bytes_u32 = checked_wire_len(bytes)?;
    let mut len = CheckedLen::new(varuint_len(bytes_u32));
    len.add(bytes)?;
    Ok(len.get())
}

fn wire_collection_len(
    count: usize,
    prefix_len: usize,
    item_size: usize,
) -> Result<usize, VectorEncodeError> {
    checked_wire_len(count)?;
    let mut len = CheckedLen::new(prefix_len);
    len.add_product(count, item_size)?;
    Ok(len.get())
}

fn checked_wire_len(len: usize) -> Result<u32, VectorEncodeError> {
    u32::try_from(len).map_err(|_| size_overflow())
}

fn varuint_len(mut value: u32) -> usize {
    let mut len = 1;
    while value >= 0x80 {
        value >>= 7;
        len += 1;
    }
    len
}

fn optional_len(bits: u8) -> usize {
    let mut len = 0;
    if bits & FIELD_TRANSFORM != 0 {
        len += 24;
    }
    if bits & FIELD_QUAD != 0 {
        len += 32;
    }
    if bits & FIELD_RADIUS != 0 {
        len += 4;
    }
    len
}

fn group_bits(
    transform: &Option<crate::types::Transform>,
    projective: &Option<crate::types::Transform3D>,
    opacity: &Option<u8>,
    clip: &Option<ResourceRef>,
    mask: &Option<ResourceRef>,
    filter: &Option<ResourceRef>,
    disjoint_hint: bool,
) -> u32 {
    let mut bits = 0;
    if transform.is_some() {
        bits |= SLOT_TRANSFORM;
    }
    if projective.is_some_and(|value| !value.is_identity()) {
        bits |= SLOT_PROJECTIVE;
    }
    if opacity.is_some() {
        bits |= SLOT_OPACITY;
    }
    if clip.is_some() {
        bits |= SLOT_CLIP;
    }
    if mask.is_some() {
        bits |= SLOT_MASK;
    }
    if filter.is_some() {
        bits |= SLOT_FILTER;
    }
    if disjoint_hint {
        bits |= SLOT_DISJOINT_HINT;
    }
    bits
}

fn invalid_scene(error: CodecError) -> VectorEncodeError {
    VectorReadError::Codec(error).into()
}

fn size_overflow() -> VectorEncodeError {
    VectorReadError::SizeOverflow.into()
}

struct SliceWriter<'a> {
    out: &'a mut [u8],
    pos: usize,
}

impl<'a> SliceWriter<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self { out, pos: 0 }
    }

    const fn position(&self) -> usize {
        self.pos
    }

    fn read_u32(&self, offset: usize) -> u32 {
        let bytes: [u8; 4] = self.out[offset..offset + 4]
            .try_into()
            .expect("validated VECTOR patch range");
        u32::from_le_bytes(bytes)
    }

    fn patch_u32(&mut self, offset: usize, value: u32) {
        self.out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
}

impl ByteSink for SliceWriter<'_> {
    fn push(&mut self, byte: u8) {
        self.out[self.pos] = byte;
        self.pos += 1;
    }

    fn extend_from_slice(&mut self, bytes: &[u8]) {
        let end = self
            .pos
            .checked_add(bytes.len())
            .expect("validated VECTOR output size");
        self.out[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/scene/codec/encoder.rs"]
mod tests;
