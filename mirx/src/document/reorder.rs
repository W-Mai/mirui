use super::primary::{PrimaryProjection, ensure_primary_projection};
use super::{Document, DocumentState, EditError};
use crate::ChunkId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RelativePosition {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReorderPlan {
    Noop,
    RotateLeft { start: usize, end: usize },
    RotateRight { start: usize, end: usize },
}

impl ReorderPlan {
    fn new(
        state: &DocumentState<'_>,
        id: ChunkId,
        anchor: ChunkId,
        position: RelativePosition,
    ) -> Result<Self, EditError> {
        let DocumentState::Chunk(chunks) = state else {
            return Err(EditError::ChunkLayoutRequired);
        };

        // Resolve both identities before accepting a self move as a no-op.
        let source_index = chunks
            .chunks
            .iter()
            .position(|node| node.id == id)
            .ok_or(EditError::InvalidChunkId)?;
        let anchor_index = chunks
            .chunks
            .iter()
            .position(|node| node.id == anchor)
            .ok_or(EditError::InvalidChunkId)?;

        if source_index == anchor_index {
            return Ok(Self::Noop);
        }

        Ok(match position {
            RelativePosition::Before if source_index + 1 == anchor_index => Self::Noop,
            RelativePosition::Before if source_index < anchor_index => Self::RotateLeft {
                start: source_index,
                end: anchor_index,
            },
            RelativePosition::Before => Self::RotateRight {
                start: anchor_index,
                end: source_index + 1,
            },
            RelativePosition::After if anchor_index + 1 == source_index => Self::Noop,
            RelativePosition::After if source_index < anchor_index => Self::RotateLeft {
                start: source_index,
                end: anchor_index + 1,
            },
            RelativePosition::After => Self::RotateRight {
                start: anchor_index + 1,
                end: source_index + 1,
            },
        })
    }

    const fn moved_indices(self) -> Option<(usize, usize)> {
        match self {
            Self::Noop => None,
            Self::RotateLeft { start, end } => Some((start, end - 1)),
            Self::RotateRight { start, end } => Some((end - 1, start)),
        }
    }

    fn apply(self, state: &mut DocumentState<'_>) -> bool {
        let Self::Noop = self else {
            let DocumentState::Chunk(chunks) = state else {
                unreachable!("layout was checked while planning chunk reorder");
            };
            match self {
                Self::RotateLeft { start, end } => chunks.chunks[start..end].rotate_left(1),
                Self::RotateRight { start, end } => chunks.chunks[start..end].rotate_right(1),
                Self::Noop => unreachable!("no-op handled before borrowing chunk storage"),
            }
            return true;
        };
        false
    }
}

impl Document<'_> {
    /// Moves `id` immediately before `anchor` without changing either identity.
    pub fn move_before(&mut self, id: ChunkId, anchor: ChunkId) -> Result<(), EditError> {
        self.reorder(id, anchor, RelativePosition::Before)
    }

    /// Moves `id` immediately after `anchor` without changing either identity.
    pub fn move_after(&mut self, id: ChunkId, anchor: ChunkId) -> Result<(), EditError> {
        self.reorder(id, anchor, RelativePosition::After)
    }

    fn reorder(
        &mut self,
        id: ChunkId,
        anchor: ChunkId,
        position: RelativePosition,
    ) -> Result<(), EditError> {
        self.ensure_mutable()?;
        let plan = ReorderPlan::new(&self.state, id, anchor, position)?;
        if let Some((source, destination)) = plan.moved_indices() {
            let DocumentState::Chunk(chunks) = &self.state else {
                unreachable!("layout checked before projecting chunk reorder");
            };
            ensure_primary_projection(
                chunks,
                PrimaryProjection::Move {
                    source,
                    destination,
                },
            )?;
        }
        if plan.apply(&mut self.state) {
            self.dirty = true;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/document/reorder.rs"]
mod tests;
