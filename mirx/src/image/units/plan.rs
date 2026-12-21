use core::iter::FusedIterator;

use super::{DecodeUnitRef, GroupPlanes, Region, SurfaceDescriptor};
use crate::image::{
    BufferRequirements, PlaneGeometry, PlaneMemoryLayout, SurfacePlanError, SurfaceRequirements,
};

/// Local decoded storage and the source-plane region represented by one unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitPlane {
    index: u8,
    source_region: Region,
    geometry: PlaneGeometry,
    memory: PlaneMemoryLayout,
}

impl UnitPlane {
    pub const fn index(self) -> u8 {
        self.index
    }
    pub const fn source_region(self) -> Region {
        self.source_region
    }
    pub const fn geometry(self) -> PlaneGeometry {
        self.geometry
    }
    pub const fn memory(self) -> PlaneMemoryLayout {
        self.memory
    }
}

/// Caller-owned decoded-unit allocation, independent of encoded input storage.
///
/// Only selected planes are allocated. Source origins are retained for later
/// placement; this is not an in-place writeback plan for a full-surface buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitMemoryPlan {
    surface: SurfaceDescriptor,
    region: Region,
    planes: GroupPlanes,
    requirements: SurfaceRequirements,
    buffer: BufferRequirements,
}

impl DecodeUnitRef<'_> {
    pub fn memory_plan(
        self,
        requirements: SurfaceRequirements,
    ) -> Result<UnitMemoryPlan, SurfacePlanError> {
        UnitMemoryPlan::for_unit_spec(self.surface, self.region, self.planes, requirements)
    }
}

impl UnitMemoryPlan {
    pub(crate) fn for_unit_spec(
        surface: SurfaceDescriptor,
        region: Region,
        planes: GroupPlanes,
        requirements: SurfaceRequirements,
    ) -> Result<Self, SurfacePlanError> {
        requirements.validate()?;
        let alignment = requirements
            .base_alignment()
            .max(requirements.plane_alignment());
        let mut plan = Self {
            surface,
            region,
            planes,
            requirements,
            buffer: BufferRequirements::new(0, alignment)?,
        };
        let mut end = 0;
        for index in 0..surface.plane_count() {
            if let Some(plane) = plan.planned_plane(index, end)? {
                end = plane.memory.data_end();
            }
        }
        plan.buffer = BufferRequirements::new(end, alignment)?;
        Ok(plan)
    }

    /// Original logical surface; output planes have their own local extents.
    pub const fn source_surface(self) -> SurfaceDescriptor {
        self.surface
    }

    /// Tight byte length of all selected planes' logical rows without stride padding.
    pub fn sample_byte_len(self) -> usize {
        self.planes().fold(0usize, |total, plane| {
            let geometry = plane.geometry();
            (geometry.minimum_stride().expect("planned sample row") as usize)
                .checked_mul(geometry.height() as usize)
                .and_then(|bytes| total.checked_add(bytes))
                .expect("logical rows fit the checked unit allocation")
        })
    }

    /// Expands tightly packed selected-plane sample bytes (`tight[..self.sample_byte_len()]`)
    /// into `output[..self.byte_len()]`, zeroing all stride/alignment padding and masking
    /// unused sub-byte row tail bits.
    ///
    /// Intended for custom [`crate::coding::UnitCodec`] implementations whose decoder
    /// writes tight pixels into a staging workspace.
    pub fn expand_tight_into(
        self,
        tight: &[u8],
        output: &mut [u8],
    ) -> Result<(), crate::coding::UnitCodecError> {
        let sample_len = self.sample_byte_len();
        let out_len = self.byte_len() as usize;
        if tight.len() < sample_len {
            return Err(crate::coding::UnitCodecError::WorkspaceTooSmall);
        }
        if output.len() < out_len {
            return Err(crate::coding::UnitCodecError::OutputTooSmall);
        }
        let dst = &mut output[..out_len];
        dst[..sample_len].copy_from_slice(&tight[..sample_len]);
        super::output::UnitOutput::expand_tight(self, dst);
        super::output::UnitOutput::mask_row_tails(self, dst);
        Ok(())
    }

    pub const fn requirements(self) -> SurfaceRequirements {
        self.requirements
    }
    pub const fn buffer_requirements(self) -> BufferRequirements {
        self.buffer
    }
    pub const fn byte_len(self) -> u32 {
        self.buffer.byte_len() as u32
    }
    pub const fn base_alignment(self) -> crate::ByteAlignment {
        self.buffer.base_alignment()
    }
    pub fn plane_count(self) -> u8 {
        match self.planes {
            GroupPlanes::Joint(mask) => mask.count_ones() as u8,
            GroupPlanes::Plane(_) => 1,
        }
    }
    /// Looks up the original surface plane index, not a renumbered output slot.
    pub fn plane(self, index: u8) -> Option<UnitPlane> {
        if index >= self.surface.plane_count() || !self.planes.contains(index) {
            return None;
        }
        let mut end = 0;
        for current in 0..=index {
            if let Some(plane) = self
                .planned_plane(current, end)
                .expect("validated unit memory plan")
            {
                if current == index {
                    return Some(plane);
                }
                end = plane.memory.data_end();
            }
        }
        None
    }

    pub fn planes(self) -> UnitPlanes {
        UnitPlanes {
            plan: self,
            front: 0,
            back: self.surface.plane_count(),
            remaining: self.plane_count(),
        }
    }

    fn planned_plane(
        self,
        index: u8,
        previous_end: u32,
    ) -> Result<Option<UnitPlane>, SurfacePlanError> {
        let Some(source_region) = self.planes.plane_region(self.surface, self.region, index) else {
            return Ok(None);
        };
        let geometry = self
            .surface
            .plane(index)
            .expect("selected surface plane")
            .with_extent(source_region.width(), source_region.height());
        let memory = self
            .requirements
            .plan_plane(geometry, index, previous_end)?;
        Ok(Some(UnitPlane {
            index,
            source_region,
            geometry,
            memory,
        }))
    }
}

/// Iterates selected output planes, retaining their original surface indices.
#[derive(Clone, Debug)]
pub struct UnitPlanes {
    plan: UnitMemoryPlan,
    front: u8,
    back: u8,
    remaining: u8,
}
impl Iterator for UnitPlanes {
    type Item = UnitPlane;
    fn next(&mut self) -> Option<Self::Item> {
        while self.front < self.back {
            let index = self.front;
            self.front += 1;
            if let Some(plane) = self.plan.plane(index) {
                self.remaining -= 1;
                return Some(plane);
            }
        }
        None
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.remaining as usize;
        (len, Some(len))
    }
}
impl DoubleEndedIterator for UnitPlanes {
    fn next_back(&mut self) -> Option<Self::Item> {
        while self.front < self.back {
            self.back -= 1;
            if let Some(plane) = self.plan.plane(self.back) {
                self.remaining -= 1;
                return Some(plane);
            }
        }
        None
    }
}
impl ExactSizeIterator for UnitPlanes {
    fn len(&self) -> usize {
        self.remaining as usize
    }
}
impl FusedIterator for UnitPlanes {}

#[cfg(test)]
#[path = "../../../tests/unit/image/units/plan.rs"]
mod tests;
