use super::descriptor::descriptor_payload;
use super::payload::ResolvedNodePayload;
use super::{ChunkNode, ChunkSet, Document, DocumentState, EditError, PrimaryHintState};
use crate::frames::FramesView;
use crate::{ChunkId, ChunkType, PayloadLimits, PrimaryHints};

const KNOWN_NON_IMAGE_HINTS: PrimaryHints =
    PrimaryHints::new(crate::image::SampleLayout::NONE, 0, 0, 0);

const fn is_known_non_image(chunk_type: ChunkType) -> bool {
    matches!(
        chunk_type,
        ChunkType::FONT
            | ChunkType::MODULE
            | ChunkType::AUDIO
            | ChunkType::VECTOR
            | ChunkType::META
            | ChunkType::PALETTE
    )
}

pub(super) const fn open_primary_hint_state(
    chunk_type: ChunkType,
    known_contract: bool,
    preserve_opaque: bool,
    wire_hints: PrimaryHints,
) -> PrimaryHintState {
    if matches!(chunk_type, ChunkType::IMAGE | ChunkType::FRAMES) && known_contract {
        PrimaryHintState::Derived
    } else if is_known_non_image(chunk_type) {
        known_non_image_hint_state(wire_hints)
    } else if preserve_opaque {
        PrimaryHintState::PreservedOpaque(wire_hints)
    } else {
        PrimaryHintState::Missing
    }
}

const fn valid_known_non_image_hints(hints: PrimaryHints) -> bool {
    hints.sample_layout().raw() == crate::image::SampleLayout::NONE.raw()
        && hints.stride() == 0
        && ((hints.width() == 0 && hints.height() == 0)
            || (hints.width() != 0 && hints.height() != 0))
}

const fn known_non_image_hint_state(hints: PrimaryHints) -> PrimaryHintState {
    if valid_known_non_image_hints(hints) && hints.width() != 0 {
        PrimaryHintState::Explicit(hints)
    } else {
        PrimaryHintState::KnownNonImageDefault
    }
}

pub(super) fn changed_primary_hint_state(
    chunk_type: ChunkType,
    payload: ResolvedNodePayload<'_>,
    limits: PayloadLimits,
) -> PrimaryHintState {
    if derived_primary_hints(chunk_type, payload, limits).is_ok() {
        PrimaryHintState::Derived
    } else if is_known_non_image(chunk_type) {
        PrimaryHintState::KnownNonImageDefault
    } else {
        PrimaryHintState::Missing
    }
}

fn selected_primary_hint_state(
    chunk_type: ChunkType,
    payload: ResolvedNodePayload<'_>,
    limits: PayloadLimits,
) -> Result<PrimaryHintState, EditError> {
    let state = changed_primary_hint_state(chunk_type, payload, limits);
    if matches!(state, PrimaryHintState::Missing) {
        Err(EditError::PrimaryHintsRequired { chunk_type })
    } else {
        Ok(state)
    }
}

fn explicit_primary_hint_state(
    chunk_type: ChunkType,
    payload: ResolvedNodePayload<'_>,
    hints: PrimaryHints,
    limits: PayloadLimits,
) -> Result<PrimaryHintState, EditError> {
    if matches!(chunk_type, ChunkType::IMAGE | ChunkType::FRAMES) {
        return match derived_primary_hints(chunk_type, payload, limits) {
            Ok(actual) if actual == hints => Ok(PrimaryHintState::Derived),
            Ok(_) => Err(EditError::InvalidPrimaryHints { chunk_type }),
            Err(_) => Ok(PrimaryHintState::Explicit(hints)),
        };
    }
    if is_known_non_image(chunk_type) {
        return if valid_known_non_image_hints(hints) {
            Ok(known_non_image_hint_state(hints))
        } else {
            Err(EditError::InvalidPrimaryHints { chunk_type })
        };
    }
    Ok(PrimaryHintState::Explicit(hints))
}

fn derived_primary_hints(
    chunk_type: ChunkType,
    payload: ResolvedNodePayload<'_>,
    limits: PayloadLimits,
) -> Result<PrimaryHints, ()> {
    if chunk_type == ChunkType::IMAGE {
        return payload.validate_image_contract(&limits).map_err(|_| ());
    }
    if chunk_type != ChunkType::FRAMES {
        return Err(());
    }
    let bytes = payload.bytes().ok_or(())?;
    let frames = FramesView::open(bytes, &limits).map_err(|_| ())?;
    let surface = frames.surface();
    let stride = surface
        .plane(0)
        .and_then(|plane| plane.minimum_stride())
        .ok_or(())?;
    Ok(PrimaryHints::new(
        surface.sample_layout(),
        surface.width(),
        surface.height(),
        stride,
    ))
}

/// A structural edit projected onto table order without changing storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PrimaryProjection {
    Insert { index: usize, chunk_type: ChunkType },
    Move { source: usize, destination: usize },
    SetType { index: usize, chunk_type: ChunkType },
}

#[derive(Clone, Copy)]
struct ProjectedNode {
    id: Option<ChunkId>,
    chunk_type: ChunkType,
}

impl PrimaryProjection {
    fn output_len(self, input_len: usize) -> usize {
        match self {
            Self::Insert { .. } => input_len
                .checked_add(1)
                .expect("a live Vec cannot contain usize::MAX nodes"),
            Self::Move { .. } | Self::SetType { .. } => input_len,
        }
    }

    fn node_at(self, nodes: &[ChunkNode<'_>], output: usize) -> ProjectedNode {
        match self {
            Self::Insert { index, chunk_type } if output == index => ProjectedNode {
                id: None,
                chunk_type,
            },
            Self::Insert { index, .. } => {
                projected_node(&nodes[if output < index { output } else { output - 1 }])
            }
            Self::Move {
                source,
                destination,
            } if output == destination => projected_node(&nodes[source]),
            Self::Move {
                source,
                destination,
            } if source < destination && (source..destination).contains(&output) => {
                projected_node(&nodes[output + 1])
            }
            Self::Move {
                source,
                destination,
            } if destination < source && (destination + 1..=source).contains(&output) => {
                projected_node(&nodes[output - 1])
            }
            Self::Move { .. } => projected_node(&nodes[output]),
            Self::SetType { index, chunk_type } if output == index => ProjectedNode {
                id: Some(nodes[output].id),
                chunk_type,
            },
            Self::SetType { .. } => projected_node(&nodes[output]),
        }
    }
}

fn projected_node(node: &ChunkNode<'_>) -> ProjectedNode {
    ProjectedNode {
        id: Some(node.id),
        chunk_type: node.chunk_type,
    }
}

/// Rejects a projection whose first node of the primary type is not primary.
pub(super) fn ensure_primary_projection(
    chunks: &ChunkSet<'_>,
    projection: PrimaryProjection,
) -> Result<(), EditError> {
    let Some(primary) = chunks.primary else {
        return Ok(());
    };
    let primary_index = chunks
        .chunks
        .iter()
        .position(|node| node.id == primary)
        .expect("document primary must identify a live node");
    let primary_type = match projection {
        PrimaryProjection::SetType { index, chunk_type } if index == primary_index => chunk_type,
        _ => chunks.chunks[primary_index].chunk_type,
    };

    for output in 0..projection.output_len(chunks.chunks.len()) {
        let node = projection.node_at(&chunks.chunks, output);
        if node.chunk_type == primary_type {
            return if node.id == Some(primary) {
                Ok(())
            } else {
                Err(EditError::WouldShadowPrimary)
            };
        }
    }
    unreachable!("a structural projection cannot remove the primary node")
}

impl Document<'_> {
    /// Returns the effective primary display hints.
    ///
    /// Valid IMAGE and FRAMES hints are derived from the validated payload. Known
    /// non-image primaries use [`crate::image::SampleLayout::NONE`], zero stride, and either
    /// explicit suggested dimensions or zero geometry. Documents without a
    /// primary and primaries whose hints are missing return [`PrimaryHints::ZERO`].
    pub fn primary_hints(&self) -> PrimaryHints {
        let DocumentState::Chunk(chunks) = &self.state else {
            return match &self.state {
                DocumentState::Flat(record) => PrimaryHints::new(
                    crate::image::SampleLayout::from_color_format(record.image.format),
                    record.image.width,
                    record.image.height,
                    record.image.stride,
                ),
                DocumentState::Chunk(_) => unreachable!("CHUNK handled before FLAT hints"),
            };
        };
        let Some(primary) = chunks.primary else {
            return PrimaryHints::ZERO;
        };
        match chunks.primary_hints {
            PrimaryHintState::Derived => {
                let node = chunks
                    .chunks
                    .iter()
                    .find(|node| node.id == primary)
                    .expect("document primary must identify a live node");
                derived_primary_hints(
                    node.chunk_type,
                    descriptor_payload(self, node)
                        .expect("derived primary payload must remain resolvable"),
                    self.payload_limits,
                )
                .expect("derived primary hints require a validated typed payload")
            }
            PrimaryHintState::Explicit(hints) | PrimaryHintState::PreservedOpaque(hints) => hints,
            PrimaryHintState::KnownNonImageDefault => KNOWN_NON_IMAGE_HINTS,
            PrimaryHintState::Missing => PrimaryHints::ZERO,
        }
    }

    /// Selects a primary chunk by stable identity.
    ///
    /// When an earlier same-typed node exists, the selected node is moved to
    /// that type's first table position without allocating. Other nodes retain
    /// their relative order. Opaque IMAGE, FRAMES, and custom payloads require
    /// [`Document::set_primary_with_hints`].
    pub fn set_primary(&mut self, id: ChunkId) -> Result<(), EditError> {
        self.ensure_mutable()?;
        let (selected, first_of_type, primary_hints) = {
            let DocumentState::Chunk(chunks) = &self.state else {
                return Err(EditError::ChunkLayoutRequired);
            };
            let selected = chunks
                .chunks
                .iter()
                .position(|node| node.id == id)
                .ok_or(EditError::InvalidChunkId)?;
            if chunks.primary == Some(id)
                && !matches!(chunks.primary_hints, PrimaryHintState::Missing)
            {
                return Ok(());
            }
            let chunk_type = chunks.chunks[selected].chunk_type;
            let payload = descriptor_payload(self, &chunks.chunks[selected])?;
            let primary_hints =
                selected_primary_hint_state(chunk_type, payload, self.payload_limits)?;
            let first_of_type = chunks
                .chunks
                .iter()
                .position(|node| node.chunk_type == chunk_type)
                .expect("the selected node is a matching type occurrence");
            (selected, first_of_type, primary_hints)
        };

        let DocumentState::Chunk(chunks) = &mut self.state else {
            unreachable!("layout was checked before selecting primary");
        };
        if first_of_type != selected {
            chunks.chunks[first_of_type..=selected].rotate_right(1);
        }
        chunks.primary = Some(id);
        chunks.primary_hints = primary_hints;
        self.dirty = true;
        Ok(())
    }

    /// Selects a primary chunk with caller-supplied display hints.
    ///
    /// This is the explicit path for payload contracts whose hints cannot be
    /// derived by this crate. Valid IMAGE and FRAMES payloads accept only their
    /// derived hints. Known non-image payloads require [`crate::image::SampleLayout::NONE`],
    /// zero stride, and either zero geometry or nonzero suggested dimensions.
    /// The selected node is moved to the first table position of its type
    /// without allocating.
    pub fn set_primary_with_hints(
        &mut self,
        id: ChunkId,
        hints: PrimaryHints,
    ) -> Result<(), EditError> {
        self.ensure_mutable()?;
        let (selected, first_of_type, primary_hints) = {
            let DocumentState::Chunk(chunks) = &self.state else {
                return Err(EditError::ChunkLayoutRequired);
            };
            let selected = chunks
                .chunks
                .iter()
                .position(|node| node.id == id)
                .ok_or(EditError::InvalidChunkId)?;
            let node = &chunks.chunks[selected];
            let payload = descriptor_payload(self, node)?;
            let primary_hints =
                explicit_primary_hint_state(node.chunk_type, payload, hints, self.payload_limits)?;
            let exact_preserved = matches!(
                chunks.primary_hints,
                PrimaryHintState::PreservedOpaque(preserved) if preserved == hints
            );
            if chunks.primary == Some(id)
                && (chunks.primary_hints == primary_hints || exact_preserved)
            {
                return Ok(());
            }
            let chunk_type = node.chunk_type;
            let first_of_type = chunks
                .chunks
                .iter()
                .position(|node| node.chunk_type == chunk_type)
                .expect("the selected node is a matching type occurrence");
            (selected, first_of_type, primary_hints)
        };

        let DocumentState::Chunk(chunks) = &mut self.state else {
            unreachable!("layout was checked before selecting explicit primary hints");
        };
        if first_of_type != selected {
            chunks.chunks[first_of_type..=selected].rotate_right(1);
        }
        chunks.primary = Some(id);
        chunks.primary_hints = primary_hints;
        self.dirty = true;
        Ok(())
    }

    /// Clears the selected primary chunk without changing table order.
    pub fn clear_primary(&mut self) -> Result<(), EditError> {
        self.ensure_mutable()?;
        let DocumentState::Chunk(chunks) = &mut self.state else {
            return Err(EditError::ChunkLayoutRequired);
        };
        if chunks.primary.take().is_some() {
            chunks.primary_hints = PrimaryHintState::Missing;
            self.dirty = true;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/primary.rs"]
mod tests;
