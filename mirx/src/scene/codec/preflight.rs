use core::{mem::size_of, str};

use super::{
    CheckedDecodeAllocator, CodecError, DEFAULT_SCALE, DecodeAllocator, FIELD_ALPHA,
    FIELD_COMPOSITE, FIELD_QUAD, FIELD_RADIUS, FIELD_SRC_RECT, FIELD_TRANSFORM, PAINT_KIND_COLOR,
    PAINT_KIND_LINEAR, PAINT_KIND_RADIAL, RES_KIND_INDEX, RES_KIND_INLINE, RES_KIND_TOKEN,
    SLOT_CLIP, SLOT_FILTER, SLOT_MASK, SLOT_OPACITY, SLOT_PROJECTIVE, SLOT_TRANSFORM, TAG_ARC,
    TAG_BLIT, TAG_BORDER, TAG_EOF, TAG_FILL_PATH, TAG_FILL_RECT, TAG_GLYPH_RUN, TAG_GROUP_BEGIN,
    TAG_GROUP_END, TAG_LINE, TAG_POP_CLIP, TAG_POSED_GLYPH_RUN, TAG_PUSH_CLIP, TAG_STROKE_PATH,
    VERSION, composite_from_u8, decode_body_with, fill_rule_from_u8, line_cap_from_u8,
    line_join_from_u8, overlay_from_bits, spread_from_u8, units_from_u8,
};
use crate::path::{Path, PathCmd};
use crate::reader::PayloadLimits;
use crate::scene::{
    GlyphPlacement, GlyphPose, GradientStop, Paint, ResourceRef, Scene, SceneOp, VectorChunkHeader,
};
use crate::types::Fixed;

/// Failure while validating or reading a MIRX VECTOR payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum VectorReadError {
    /// The shipped VECTOR codec rejected a wire value or structural relation.
    Codec(CodecError),
    /// The first end marker did not coincide with the end of the payload.
    PayloadLengthMismatch { expected: usize, actual: usize },
    /// VECTOR records exceeded the configured scene-operation scan budget.
    TooManySceneOps { count: u32, limit: u32 },
    /// Path commands exceeded the aggregate per-payload budget.
    TooManyPathCommands { count: u32, limit: u32 },
    /// Gradient stops exceeded the aggregate per-payload budget.
    TooManyGradientStops { count: u32, limit: u32 },
    /// Stroke dash elements exceeded the aggregate per-payload budget.
    TooManyDashElements { count: u32, limit: u32 },
    /// Positioned glyphs exceeded the aggregate per-payload budget.
    TooManyPositionedGlyphs { count: u32, limit: u32 },
    /// Owned token and label bytes exceeded the aggregate per-payload budget.
    StringBytesLimitExceeded { needed: usize, limit: usize },
    /// Owned scene components exceeded the aggregate decoded-byte budget.
    DecodedBytesLimitExceeded { needed: usize, limit: usize },
    /// An owned VECTOR component could not reserve its exact decoded capacity.
    AllocationFailed,
    /// A count, byte length, or decoded-size calculation overflowed.
    SizeOverflow,
}

impl core::fmt::Display for VectorReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Codec(err) => write!(f, "VECTOR codec error: {err}"),
            Self::PayloadLengthMismatch { expected, actual } => write!(
                f,
                "VECTOR payload length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::TooManySceneOps { count, limit } => {
                write!(f, "VECTOR scene op count {count} exceeds limit {limit}")
            }
            Self::TooManyPathCommands { count, limit } => {
                write!(f, "VECTOR path command count {count} exceeds limit {limit}")
            }
            Self::TooManyGradientStops { count, limit } => {
                write!(
                    f,
                    "VECTOR gradient stop count {count} exceeds limit {limit}"
                )
            }
            Self::TooManyDashElements { count, limit } => {
                write!(f, "VECTOR dash element count {count} exceeds limit {limit}")
            }
            Self::TooManyPositionedGlyphs { count, limit } => {
                write!(f, "VECTOR glyph count {count} exceeds limit {limit}")
            }
            Self::StringBytesLimitExceeded { needed, limit } => {
                write!(f, "VECTOR string bytes {needed} exceed limit {limit}")
            }
            Self::DecodedBytesLimitExceeded { needed, limit } => {
                write!(f, "VECTOR decoded bytes {needed} exceed limit {limit}")
            }
            Self::AllocationFailed => f.write_str("VECTOR decode allocation failed"),
            Self::SizeOverflow => f.write_str("VECTOR payload size overflow"),
        }
    }
}

impl core::error::Error for VectorReadError {}

impl From<CodecError> for VectorReadError {
    fn from(value: CodecError) -> Self {
        Self::Codec(value)
    }
}

impl Scene {
    /// Validates one complete VECTOR payload without allocating.
    ///
    /// The scan checks the existing wire contract, internal CRC, group and skip
    /// structure, UTF-8 strings, exact payload end, and every configured
    /// aggregate resource budget.
    pub fn preflight(payload: &[u8], limits: &PayloadLimits) -> Result<(), VectorReadError> {
        decoded_bytes(payload, limits).map(|_| ())
    }

    /// Validates and decodes one complete VECTOR payload under [`PayloadLimits::EMBEDDED`].
    pub fn decode(payload: &[u8]) -> Result<Self, VectorReadError> {
        Self::decode_with_limits(payload, &PayloadLimits::EMBEDDED)
    }

    /// Validates and decodes one complete VECTOR payload with bounded allocation.
    ///
    /// Complete wire and budget validation finishes before any owned scene
    /// component reserves memory.
    pub fn decode_with_limits(
        payload: &[u8],
        limits: &PayloadLimits,
    ) -> Result<Self, VectorReadError> {
        decode_payload(payload, limits)
    }

    /// Opens a complete MIRX container and decodes its primary (or first) VECTOR chunk
    /// using [`PayloadLimits::EMBEDDED`].
    pub fn from_mirx(bytes: &[u8]) -> Result<Self, crate::scene::VectorLoadError> {
        Self::from_mirx_with_limits(bytes, &PayloadLimits::EMBEDDED)
    }

    /// Opens a complete MIRX container and decodes its primary (or first) VECTOR chunk
    /// under explicit resource limits without linking unrelated media validators.
    pub fn from_mirx_with_limits(
        bytes: &[u8],
        limits: &PayloadLimits,
    ) -> Result<Self, crate::scene::VectorLoadError> {
        let reader = crate::Reader::open_for::<crate::scene::VectorView<'_>>(
            bytes,
            &crate::ReadOptions::new().with_payload_limits(limits),
        )?;
        let chunk = reader
            .primary()
            .filter(|chunk| chunk.chunk_type() == crate::ChunkType::VECTOR)
            .or_else(|| {
                reader
                    .chunks()
                    .find(|chunk| chunk.chunk_type() == crate::ChunkType::VECTOR)
            })
            .ok_or(crate::scene::VectorLoadError::MissingVector)?;
        Self::decode_with_limits(chunk.payload(), limits)
            .map_err(crate::scene::VectorLoadError::InvalidVector)
    }

    pub(crate) fn validate_limits(&self, limits: &PayloadLimits) -> Result<(), VectorReadError> {
        validate_scene_limits(self, limits)
    }
}

pub(in crate::scene) fn decoded_bytes(
    payload: &[u8],
    limits: &PayloadLimits,
) -> Result<usize, VectorReadError> {
    validate_payload_layout(payload, limits).map(|layout| layout.decoded_bytes)
}

struct ValidatedVectorPayload<'a> {
    decoded_bytes: usize,
    body: &'a [u8],
    decoded_ops: usize,
}

fn validate_payload_layout<'a>(
    payload: &'a [u8],
    limits: &PayloadLimits,
) -> Result<ValidatedVectorPayload<'a>, VectorReadError> {
    let mut header = Cursor::new(payload);
    if header.u8()? != VectorChunkHeader::MAGIC {
        return Err(CodecError::BadMagic.into());
    }
    let version = header.u8()?;
    if version != VERSION {
        return Err(CodecError::UnknownVersion(version).into());
    }
    let scale = header.u8()?;
    if scale != DEFAULT_SCALE {
        return Err(CodecError::UnsupportedScale(scale).into());
    }
    let flags = header.u8()?;
    if flags != 0 {
        return Err(CodecError::UnknownFlags(flags).into());
    }
    let stored_crc = header.u32()?;

    let body = &payload[VectorChunkHeader::SIZE..];
    let actual_crc = crate::crc32::compute(body);
    if stored_crc != actual_crc {
        return Err(CodecError::CrcMismatch {
            expected: stored_crc,
            actual: actual_crc,
        }
        .into());
    }

    let budget = Scanner::new(body, *limits).scan(payload.len())?;
    let decoded_ops =
        usize::try_from(budget.decoded_ops).map_err(|_| VectorReadError::SizeOverflow)?;
    Ok(ValidatedVectorPayload {
        body,
        decoded_ops,
        decoded_bytes: budget.decoded_bytes,
    })
}

fn decode_payload(payload: &[u8], limits: &PayloadLimits) -> Result<Scene, VectorReadError> {
    decode_payload_with_allocator(payload, limits, &mut CheckedDecodeAllocator)
}

fn decode_payload_with_allocator<A>(
    payload: &[u8],
    limits: &PayloadLimits,
    allocator: &mut A,
) -> Result<Scene, VectorReadError>
where
    A: DecodeAllocator<Error = VectorReadError>,
{
    let validated = validate_payload_layout(payload, limits)?;
    decode_body_with(validated.body, Some(validated.decoded_ops), allocator)
}

#[derive(Clone, Copy)]
enum ItemKind {
    PathCommand,
    GradientStop,
    DashElement,
    PositionedGlyph,
}

struct Budget {
    limits: PayloadLimits,
    wire_ops: u32,
    decoded_ops: u32,
    path_commands: u32,
    gradient_stops: u32,
    dash_elements: u32,
    positioned_glyphs: u32,
    string_bytes: usize,
    decoded_bytes: usize,
}

impl Budget {
    fn new(limits: PayloadLimits) -> Self {
        Self {
            limits,
            wire_ops: 0,
            decoded_ops: 0,
            path_commands: 0,
            gradient_stops: 0,
            dash_elements: 0,
            positioned_glyphs: 0,
            string_bytes: 0,
            decoded_bytes: 0,
        }
    }

    fn add_wire_op(&mut self) -> Result<(), VectorReadError> {
        let count = self
            .wire_ops
            .checked_add(1)
            .ok_or(VectorReadError::SizeOverflow)?;
        let limit = self.limits.max_scene_ops();
        if count > limit {
            return Err(VectorReadError::TooManySceneOps { count, limit });
        }
        self.wire_ops = count;
        Ok(())
    }

    fn add_decoded_op(&mut self) -> Result<(), VectorReadError> {
        let count = self
            .decoded_ops
            .checked_add(1)
            .ok_or(VectorReadError::SizeOverflow)?;
        self.add_decoded_bytes(size_of::<SceneOp>())?;
        self.decoded_ops = count;
        Ok(())
    }

    fn add_items(
        &mut self,
        kind: ItemKind,
        count: u32,
        item_size: usize,
    ) -> Result<(), VectorReadError> {
        let (current, limit) = match kind {
            ItemKind::PathCommand => (self.path_commands, self.limits.max_path_commands()),
            ItemKind::GradientStop => (self.gradient_stops, self.limits.max_gradient_stops()),
            ItemKind::DashElement => (self.dash_elements, self.limits.max_dash_elements()),
            ItemKind::PositionedGlyph => {
                (self.positioned_glyphs, self.limits.max_positioned_glyphs())
            }
        };
        let aggregate = current
            .checked_add(count)
            .ok_or(VectorReadError::SizeOverflow)?;
        if aggregate > limit {
            return Err(match kind {
                ItemKind::PathCommand => VectorReadError::TooManyPathCommands {
                    count: aggregate,
                    limit,
                },
                ItemKind::GradientStop => VectorReadError::TooManyGradientStops {
                    count: aggregate,
                    limit,
                },
                ItemKind::DashElement => VectorReadError::TooManyDashElements {
                    count: aggregate,
                    limit,
                },
                ItemKind::PositionedGlyph => VectorReadError::TooManyPositionedGlyphs {
                    count: aggregate,
                    limit,
                },
            });
        }
        match kind {
            ItemKind::PathCommand => self.path_commands = aggregate,
            ItemKind::GradientStop => self.gradient_stops = aggregate,
            ItemKind::DashElement => self.dash_elements = aggregate,
            ItemKind::PositionedGlyph => self.positioned_glyphs = aggregate,
        }

        let count = usize::try_from(count).map_err(|_| VectorReadError::SizeOverflow)?;
        let bytes = count
            .checked_mul(item_size)
            .ok_or(VectorReadError::SizeOverflow)?;
        self.add_decoded_bytes(bytes)
    }

    fn add_string_bytes(&mut self, bytes: usize) -> Result<(), VectorReadError> {
        let needed = self
            .string_bytes
            .checked_add(bytes)
            .ok_or(VectorReadError::SizeOverflow)?;
        let limit = self.limits.max_string_bytes();
        if needed > limit {
            return Err(VectorReadError::StringBytesLimitExceeded { needed, limit });
        }
        self.string_bytes = needed;
        self.add_decoded_bytes(bytes)
    }

    fn add_decoded_bytes(&mut self, bytes: usize) -> Result<(), VectorReadError> {
        let needed = self
            .decoded_bytes
            .checked_add(bytes)
            .ok_or(VectorReadError::SizeOverflow)?;
        let limit = self.limits.max_decoded_bytes();
        if needed > limit {
            return Err(VectorReadError::DecodedBytesLimitExceeded { needed, limit });
        }
        self.decoded_bytes = needed;
        Ok(())
    }
}

fn validate_scene_limits(scene: &Scene, limits: &PayloadLimits) -> Result<(), VectorReadError> {
    let mut budget = Budget::new(*limits);
    for op in &scene.ops {
        budget.add_wire_op()?;
        budget.add_decoded_op()?;
        match op {
            SceneOp::GroupBegin {
                clip, mask, filter, ..
            } => {
                if let Some(resource) = clip {
                    add_resource_ref(&mut budget, resource)?;
                }
                if let Some(resource) = mask {
                    add_resource_ref(&mut budget, resource)?;
                }
                if let Some(resource) = filter {
                    add_resource_ref(&mut budget, resource)?;
                }
            }
            SceneOp::FillPath { path, paint, .. } => {
                add_path(&mut budget, path)?;
                add_paint(&mut budget, paint)?;
            }
            SceneOp::StrokePath {
                path, paint, dash, ..
            } => {
                add_path(&mut budget, path)?;
                add_paint(&mut budget, paint)?;
                add_items(
                    &mut budget,
                    ItemKind::DashElement,
                    dash.len(),
                    size_of::<Fixed>(),
                )?;
            }
            SceneOp::PushClip { path, .. } => add_path(&mut budget, path)?,
            SceneOp::GlyphRun {
                font, ppem, glyphs, ..
            } => {
                if *ppem == 0 {
                    return Err(CodecError::InvalidPpem.into());
                }
                add_resource_ref(&mut budget, font)?;
                add_items(
                    &mut budget,
                    ItemKind::PositionedGlyph,
                    glyphs.len(),
                    size_of::<GlyphPlacement>(),
                )?;
            }
            SceneOp::PosedGlyphRun {
                font, ppem, glyphs, ..
            } => {
                if *ppem == 0 {
                    return Err(CodecError::InvalidPpem.into());
                }
                if glyphs.iter().any(|glyph| !glyph.has_unit_tangent()) {
                    return Err(CodecError::InvalidGlyphDirection.into());
                }
                add_resource_ref(&mut budget, font)?;
                add_items(
                    &mut budget,
                    ItemKind::PositionedGlyph,
                    glyphs.len(),
                    size_of::<GlyphPose>(),
                )?;
            }
            SceneOp::Blit { texture, .. } => add_resource_ref(&mut budget, texture)?,
            SceneOp::GroupEnd
            | SceneOp::PopClip
            | SceneOp::FillRect { .. }
            | SceneOp::Border { .. }
            | SceneOp::Line { .. }
            | SceneOp::Arc { .. } => {}
        }
    }
    Ok(())
}

fn add_resource_ref(budget: &mut Budget, resource: &ResourceRef) -> Result<(), VectorReadError> {
    match resource {
        ResourceRef::Token(token) => budget.add_string_bytes(token.len()),
        ResourceRef::Index(_) => Ok(()),
        ResourceRef::Inline(path) => add_path(budget, path),
    }
}

fn add_path(budget: &mut Budget, path: &Path) -> Result<(), VectorReadError> {
    add_items(
        budget,
        ItemKind::PathCommand,
        path.cmds.len(),
        size_of::<PathCmd>(),
    )
}

fn add_paint(budget: &mut Budget, paint: &Paint) -> Result<(), VectorReadError> {
    let stops = match paint {
        Paint::Color(_) => return Ok(()),
        Paint::LinearGradient(gradient) => &gradient.stops,
        Paint::RadialGradient(gradient) => &gradient.stops,
    };
    if !GradientStop::sequence_is_valid(stops) {
        return Err(CodecError::InvalidGradientStops.into());
    }
    add_items(
        budget,
        ItemKind::GradientStop,
        stops.len(),
        size_of::<GradientStop>(),
    )
}

fn add_items(
    budget: &mut Budget,
    kind: ItemKind,
    count: usize,
    item_size: usize,
) -> Result<(), VectorReadError> {
    let count = u32::try_from(count).map_err(|_| VectorReadError::SizeOverflow)?;
    budget.add_items(kind, count, item_size)
}

struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], VectorReadError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(VectorReadError::SizeOverflow)?;
        if end > self.buf.len() {
            return Err(CodecError::UnexpectedEof.into());
        }
        let bytes = &self.buf[self.pos..end];
        self.pos = end;
        Ok(bytes)
    }

    fn ensure_remaining(&self, len: usize) -> Result<(), VectorReadError> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or(VectorReadError::SizeOverflow)?;
        if end > self.buf.len() {
            return Err(CodecError::UnexpectedEof.into());
        }
        Ok(())
    }

    fn u8(&mut self) -> Result<u8, VectorReadError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, VectorReadError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, VectorReadError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn varuint(&mut self) -> Result<u32, VectorReadError> {
        let mut value = 0u32;
        let mut shift = 0;
        loop {
            let byte = self.u8()?;
            if shift == 28 && byte & 0xf0 != 0 {
                return Err(VectorReadError::SizeOverflow);
            }
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
            if shift >= 32 {
                return Err(CodecError::UnexpectedEof.into());
            }
        }
    }

    fn byte_at(&self, index: usize) -> Option<u8> {
        self.buf.get(index).copied()
    }
}

struct Scanner<'a> {
    cursor: Cursor<'a>,
    budget: Budget,
    depth: u32,
    group_targets: [usize; super::GROUP_TARGET_STACK],
}

impl<'a> Scanner<'a> {
    fn new(body: &'a [u8], limits: PayloadLimits) -> Self {
        Self {
            cursor: Cursor::new(body),
            budget: Budget::new(limits),
            depth: 0,
            group_targets: [0; super::GROUP_TARGET_STACK],
        }
    }

    fn scan(mut self, payload_len: usize) -> Result<Budget, VectorReadError> {
        loop {
            let tag = self.cursor.u8()?;
            match tag {
                TAG_EOF => {
                    if self.depth != 0 {
                        return Err(CodecError::UnbalancedGroup.into());
                    }
                    let expected = VectorChunkHeader::SIZE
                        .checked_add(self.cursor.pos)
                        .ok_or(VectorReadError::SizeOverflow)?;
                    if expected != payload_len {
                        return Err(VectorReadError::PayloadLengthMismatch {
                            expected,
                            actual: payload_len,
                        });
                    }
                    return Ok(self.budget);
                }
                TAG_GROUP_BEGIN => {
                    self.begin_decoded_op()?;
                    self.scan_group_begin()?;
                }
                TAG_GROUP_END => {
                    if self.depth == 0 {
                        return Err(CodecError::UnbalancedGroup.into());
                    }
                    self.begin_decoded_op()?;
                    self.depth -= 1;
                    if (self.depth as usize) < self.group_targets.len()
                        && self.cursor.pos != self.group_targets[self.depth as usize]
                    {
                        return Err(CodecError::BadSkipOffset.into());
                    }
                }
                TAG_FILL_PATH | TAG_STROKE_PATH | TAG_PUSH_CLIP | TAG_POP_CLIP | TAG_FILL_RECT
                | TAG_BORDER | TAG_GLYPH_RUN | TAG_POSED_GLYPH_RUN | TAG_LINE | TAG_ARC
                | TAG_BLIT => {
                    self.begin_decoded_op()?;
                    self.scan_op(tag)?;
                }
                0x40..=0x7f => {
                    self.budget.add_wire_op()?;
                    let len = self.cursor.varuint()?;
                    let len = usize::try_from(len).map_err(|_| VectorReadError::SizeOverflow)?;
                    let _ = self.cursor.take(len)?;
                }
                other => return Err(CodecError::UnknownTag(other).into()),
            }
        }
    }

    fn begin_decoded_op(&mut self) -> Result<(), VectorReadError> {
        self.budget.add_wire_op()?;
        self.budget.add_decoded_op()
    }

    fn scan_group_begin(&mut self) -> Result<(), VectorReadError> {
        let bits = self.cursor.varuint()?;
        let target =
            usize::try_from(self.cursor.u32()?).map_err(|_| VectorReadError::SizeOverflow)?;
        if bits & SLOT_TRANSFORM != 0 {
            self.skip_transform()?;
        }
        if bits & SLOT_PROJECTIVE != 0 {
            self.cursor.take(crate::types::Transform3D::WIRE_SIZE)?;
        }
        if bits & SLOT_OPACITY != 0 {
            let _ = self.cursor.u8()?;
        }
        if bits & SLOT_CLIP != 0 {
            self.scan_resource_ref()?;
        }
        if bits & SLOT_MASK != 0 {
            self.scan_resource_ref()?;
        }
        if bits & SLOT_FILTER != 0 {
            self.scan_resource_ref()?;
        }
        if target <= self.cursor.pos
            || target > self.cursor.buf.len()
            || self.cursor.byte_at(target - 1) != Some(TAG_GROUP_END)
        {
            return Err(CodecError::BadSkipOffset.into());
        }
        if self.depth > 0
            && (self.depth as usize) <= self.group_targets.len()
            && target >= self.group_targets[self.depth as usize - 1]
        {
            return Err(CodecError::BadSkipOffset.into());
        }
        if (self.depth as usize) < self.group_targets.len() {
            self.group_targets[self.depth as usize] = target;
        }
        self.depth = self
            .depth
            .checked_add(1)
            .ok_or(VectorReadError::SizeOverflow)?;
        Ok(())
    }

    fn scan_op(&mut self, tag: u8) -> Result<(), VectorReadError> {
        match tag {
            TAG_FILL_PATH => {
                let bits = self.cursor.u8()?;
                self.scan_path()?;
                self.scan_paint()?;
                let _ = self.cursor.u8()?;
                let _ = fill_rule_from_u8(self.cursor.u8()?)?;
                self.skip_transform_if(bits)
            }
            TAG_STROKE_PATH => {
                let bits = self.cursor.u8()?;
                self.scan_path()?;
                self.scan_paint()?;
                let _ = self.cursor.take(4)?;
                let _ = self.cursor.u8()?;
                let _ = line_cap_from_u8(self.cursor.u8()?)?;
                let _ = line_join_from_u8(self.cursor.u8()?)?;
                let _ = self.cursor.take(4)?;
                self.scan_dash_elements()?;
                self.skip_transform_if(bits)
            }
            TAG_PUSH_CLIP => {
                let bits = self.cursor.u8()?;
                self.scan_path()?;
                let _ = fill_rule_from_u8(self.cursor.u8()?)?;
                self.skip_transform_if(bits)
            }
            TAG_POP_CLIP => Ok(()),
            TAG_FILL_RECT => {
                let bits = self.cursor.u8()?;
                let _ = self.cursor.take(16 + 4 + 1)?;
                self.skip_optional(bits)
            }
            TAG_BORDER => {
                let bits = self.cursor.u8()?;
                let _ = overlay_from_bits(bits)?;
                let _ = self.cursor.take(16 + 4 + 4 + 1)?;
                self.skip_optional(bits)
            }
            TAG_GLYPH_RUN | TAG_POSED_GLYPH_RUN => {
                let bits = self.cursor.u8()?;
                self.scan_resource_ref()?;
                let ppem = self.cursor.u16()?;
                if ppem == 0 {
                    return Err(CodecError::InvalidPpem.into());
                }
                let _ = self.cursor.take(8 + 4 + 1)?;
                let count = self.cursor.varuint()?;
                let count_usize =
                    usize::try_from(count).map_err(|_| VectorReadError::SizeOverflow)?;
                if tag == TAG_POSED_GLYPH_RUN {
                    self.cursor.ensure_remaining(
                        count_usize
                            .checked_mul(GlyphPose::WIRE_SIZE)
                            .ok_or(VectorReadError::SizeOverflow)?,
                    )?;
                    for _ in 0..count_usize {
                        let record = self.cursor.take(GlyphPose::WIRE_SIZE)?;
                        let tangent = GlyphPose::new(
                            0,
                            crate::types::Point::ZERO,
                            crate::types::Point::new(
                                Fixed::from_le_bytes(record[10..14].try_into().unwrap()),
                                Fixed::from_le_bytes(record[14..18].try_into().unwrap()),
                            ),
                        );
                        if !tangent.has_unit_tangent() {
                            return Err(CodecError::InvalidGlyphDirection.into());
                        }
                    }
                } else {
                    let bytes = count_usize
                        .checked_mul(GlyphPlacement::WIRE_SIZE)
                        .ok_or(VectorReadError::SizeOverflow)?;
                    let _ = self.cursor.take(bytes)?;
                }
                self.budget.add_items(
                    ItemKind::PositionedGlyph,
                    count,
                    if tag == TAG_GLYPH_RUN {
                        size_of::<GlyphPlacement>()
                    } else {
                        size_of::<GlyphPose>()
                    },
                )?;
                self.skip_transform_if(bits)?;
                if bits & super::FIELD_STYLE != 0 {
                    let flags = self.cursor.u8()?;
                    if flags & !0x0F != 0 {
                        return Err(CodecError::BadGlyphStyle(flags).into());
                    }
                    let ul_tag = self.cursor.u8()?;
                    match ul_tag & 0x7F {
                        0 if ul_tag == 0 => {}
                        1..=5 => {
                            if ul_tag & 0x80 != 0 {
                                let _ = self.cursor.take(4)?;
                            }
                        }
                        _ => return Err(CodecError::BadGlyphStyle(ul_tag).into()),
                    }
                }
                Ok(())
            }
            TAG_LINE => {
                let bits = self.cursor.u8()?;
                let _ = self.cursor.take(8 + 8 + 4 + 4 + 1)?;
                self.skip_transform_if(bits)
            }
            TAG_ARC => {
                let bits = self.cursor.u8()?;
                let _ = self.cursor.take(8 + 4 + 4 + 4 + 4 + 4 + 1)?;
                self.skip_transform_if(bits)
            }
            TAG_BLIT => {
                let bits = self.cursor.u8()?;
                self.scan_resource_ref()?;
                let _ = self.cursor.take(8 + 8)?;
                self.skip_optional(bits)?;
                if bits & FIELD_ALPHA != 0 {
                    let _ = self.cursor.u8()?;
                }
                if bits & FIELD_COMPOSITE != 0 {
                    let _ = composite_from_u8(self.cursor.u8()?)?;
                }
                if bits & FIELD_SRC_RECT != 0 {
                    let _ = self.cursor.take(16)?;
                }
                Ok(())
            }
            _ => Err(CodecError::UnknownTag(tag).into()),
        }
    }

    fn scan_resource_ref(&mut self) -> Result<(), VectorReadError> {
        match self.cursor.u8()? {
            RES_KIND_INDEX => {
                let _ = self.cursor.take(4)?;
                Ok(())
            }
            RES_KIND_TOKEN => self.scan_string(),
            RES_KIND_INLINE => self.scan_path(),
            other => Err(CodecError::BadResourceKind(other).into()),
        }
    }

    fn scan_string(&mut self) -> Result<(), VectorReadError> {
        let len = self.cursor.varuint()?;
        let len = usize::try_from(len).map_err(|_| VectorReadError::SizeOverflow)?;
        let bytes = self.cursor.take(len)?;
        self.budget.add_string_bytes(len)?;
        str::from_utf8(bytes)
            .map(|_| ())
            .map_err(|_| CodecError::BadUtf8.into())
    }

    fn scan_path(&mut self) -> Result<(), VectorReadError> {
        let count = self.cursor.varuint()?;
        let minimum = usize::try_from(count).map_err(|_| VectorReadError::SizeOverflow)?;
        self.cursor.ensure_remaining(minimum)?;
        self.budget
            .add_items(ItemKind::PathCommand, count, size_of::<PathCmd>())?;
        for _ in 0..count {
            let bytes = match self.cursor.u8()? {
                0 | 1 => 8,
                2 => 16,
                3 => 24,
                4 => 0,
                other => return Err(CodecError::UnknownTag(other).into()),
            };
            let _ = self.cursor.take(bytes)?;
        }
        Ok(())
    }

    fn scan_paint(&mut self) -> Result<(), VectorReadError> {
        match self.cursor.u8()? {
            PAINT_KIND_COLOR => {
                let _ = self.cursor.take(4)?;
                Ok(())
            }
            PAINT_KIND_LINEAR => {
                let _ = self.cursor.take(8 + 8)?;
                self.scan_gradient_stops()?;
                let _ = spread_from_u8(self.cursor.u8()?)?;
                let _ = units_from_u8(self.cursor.u8()?)?;
                self.skip_transform()
            }
            PAINT_KIND_RADIAL => {
                let _ = self.cursor.take(8 + 4 + 8 + 4)?;
                self.scan_gradient_stops()?;
                let _ = spread_from_u8(self.cursor.u8()?)?;
                let _ = units_from_u8(self.cursor.u8()?)?;
                self.skip_transform()
            }
            other => Err(CodecError::UnknownTag(other).into()),
        }
    }

    fn scan_gradient_stops(&mut self) -> Result<(), VectorReadError> {
        let count = self.cursor.u32()?;
        let count_usize = usize::try_from(count).map_err(|_| VectorReadError::SizeOverflow)?;
        let bytes = count_usize
            .checked_mul(8)
            .ok_or(VectorReadError::SizeOverflow)?;
        let encoded = self.cursor.take(bytes)?;
        if count == 0 {
            return Err(CodecError::InvalidGradientStops.into());
        }
        let mut previous = Fixed::ZERO;
        for stop in encoded.chunks_exact(8) {
            let offset = Fixed::from_le_bytes([stop[0], stop[1], stop[2], stop[3]]);
            if !GradientStop::offset_follows(previous, offset) {
                return Err(CodecError::InvalidGradientStops.into());
            }
            previous = offset;
        }
        self.budget
            .add_items(ItemKind::GradientStop, count, size_of::<GradientStop>())
    }

    fn scan_dash_elements(&mut self) -> Result<(), VectorReadError> {
        let count = self.cursor.u32()?;
        let count_usize = usize::try_from(count).map_err(|_| VectorReadError::SizeOverflow)?;
        let bytes = count_usize
            .checked_mul(4)
            .ok_or(VectorReadError::SizeOverflow)?;
        let _ = self.cursor.take(bytes)?;
        self.budget
            .add_items(ItemKind::DashElement, count, size_of::<Fixed>())
    }

    fn skip_transform_if(&mut self, bits: u8) -> Result<(), VectorReadError> {
        if bits & FIELD_TRANSFORM != 0 {
            self.skip_transform()?;
        }
        Ok(())
    }

    fn skip_transform(&mut self) -> Result<(), VectorReadError> {
        let _ = self.cursor.take(24)?;
        Ok(())
    }

    fn skip_optional(&mut self, bits: u8) -> Result<(), VectorReadError> {
        if bits & FIELD_TRANSFORM != 0 {
            self.skip_transform()?;
        }
        if bits & FIELD_QUAD != 0 {
            let _ = self.cursor.take(32)?;
        }
        if bits & FIELD_RADIUS != 0 {
            let _ = self.cursor.take(4)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/scene/codec/preflight.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/scene/preflight.rs"]
mod kani_proofs;
