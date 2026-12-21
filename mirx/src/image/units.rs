use core::{iter::FusedIterator, ops::Range};

use super::{AccessCapabilities, Region, RegionError, SurfaceDescriptor, TileGrid, TileGridError};
use crate::ByteAlignment;
use crate::media::{CodingRecord, UnitIndex, UnitIndexError, UnitSelection, UnitSelectionError};

mod decode;
mod output;
mod plan;
mod region;
mod transfer;
mod wire;
pub(crate) use decode::ScalarProfile;
pub use decode::{DecodedUnit, UnitDecodeError, UnitDecodePlan};
pub use plan::{UnitMemoryPlan, UnitPlane, UnitPlanes};
pub(crate) use region::RegionCells;
pub use region::RegionUnits;
pub use wire::EncodedGroupError;
pub(crate) use wire::{GroupSelection, UNIT_GROUP_RECORD_LEN, UnitGroupRecord};

/// Included planes and the coordinate space of a group's regions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupPlanes {
    /// A nonzero plane bitmask; regions use logical surface coordinates.
    Joint(u8),
    /// One plane index; regions use that plane's element coordinates.
    Plane(u8),
}

impl GroupPlanes {
    fn plane_region(self, surface: SurfaceDescriptor, region: Region, index: u8) -> Option<Region> {
        if !self.contains(index) {
            return None;
        }
        match self {
            Self::Joint(_) => region.for_plane(surface, index).ok(),
            Self::Plane(_) => Some(region),
        }
    }

    pub fn contains(self, index: u8) -> bool {
        match self {
            Self::Joint(mask) => index < 8 && mask & (1 << index) != 0,
            Self::Plane(plane) => plane == index,
        }
    }

    fn dimensions(self, surface: SurfaceDescriptor) -> Result<(u32, u32), UnitGroupError> {
        match self {
            Self::Joint(mask) => {
                let valid = (1u8 << surface.plane_count()) - 1;
                if mask == 0 || mask & !valid != 0 {
                    return Err(UnitGroupError::InvalidPlanes(self));
                }
                Ok((surface.width(), surface.height()))
            }
            Self::Plane(index) => {
                let plane = surface
                    .plane(index)
                    .ok_or(UnitGroupError::InvalidPlanes(self))?;
                Ok((plane.width(), plane.height()))
            }
        }
    }
}

/// Shared reference rule; a frame session resolves the actual reference state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReferenceMode {
    #[default]
    Independent,
    Previous,
}

/// One synthesized unit; no corresponding per-unit struct is stored on disk.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DecodeUnitRef<'a> {
    surface: SurfaceDescriptor,
    region: Region,
    cell: u32,
    planes: GroupPlanes,
    coding: CodingRecord<'a>,
    data: &'a [u8],
    offset: u32,
    reference: ReferenceMode,
    input_alignment: ByteAlignment,
}

impl<'a> DecodeUnitRef<'a> {
    pub const fn cell(self) -> u32 {
        self.cell
    }
    /// Uses surface or plane coordinates as specified by `planes()`.
    pub const fn region(self) -> Region {
        self.region
    }
    pub const fn planes(self) -> GroupPlanes {
        self.planes
    }
    pub const fn coding(self) -> CodingRecord<'a> {
        self.coding
    }
    pub const fn data(self) -> &'a [u8] {
        self.data
    }
    /// Encoded input range relative to the group's DATA slice.
    pub fn data_range(self) -> Range<u32> {
        self.offset..self.offset + self.data.len() as u32
    }
    pub const fn reference(self) -> ReferenceMode {
        self.reference
    }
    pub const fn input_alignment(self) -> ByteAlignment {
        self.input_alignment
    }
    pub fn data_address_is_aligned(self) -> bool {
        self.data.as_ptr() as usize
            % usize::try_from(self.input_alignment.get()).expect("u32 fits usize")
            == 0
    }
    /// Returns element coordinates for an included plane; absent planes return None.
    pub fn plane_region(self, index: u8) -> Option<Region> {
        self.planes.plane_region(self.surface, self.region, index)
    }
}

/// Shared rules that resolve selected image units without allocating a table.
///
/// Construction validates geometry and input storage, not profile syntax,
/// checksums, supported acceleration, or availability of reference frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitGroup<'a> {
    surface: SurfaceDescriptor,
    grid: TileGrid,
    planes: GroupPlanes,
    coding: CodingRecord<'a>,
    data: &'a [u8],
    selection: UnitSelection<'a>,
    index: UnitIndex<'a>,
    reference: ReferenceMode,
    input_alignment: ByteAlignment,
}

impl<'a> UnitGroup<'a> {
    pub fn builder(
        surface: SurfaceDescriptor,
        coding: CodingRecord<'a>,
        data: &'a [u8],
    ) -> UnitGroupBuilder<'a> {
        UnitGroupBuilder {
            rules: GroupRules::new(surface, coding),
            data,
        }
    }
    pub const fn surface(self) -> SurfaceDescriptor {
        self.surface
    }
    pub const fn grid(self) -> TileGrid {
        self.grid
    }
    pub const fn planes(self) -> GroupPlanes {
        self.planes
    }
    pub const fn coding(self) -> CodingRecord<'a> {
        self.coding
    }
    pub const fn data(self) -> &'a [u8] {
        self.data
    }
    pub const fn selection(self) -> UnitSelection<'a> {
        self.selection
    }
    pub const fn index(self) -> UnitIndex<'a> {
        self.index
    }
    pub const fn reference(self) -> ReferenceMode {
        self.reference
    }
    pub const fn input_alignment(self) -> ByteAlignment {
        self.input_alignment
    }
    pub const fn len(self) -> usize {
        self.selection.len()
    }
    pub const fn is_empty(self) -> bool {
        self.selection.is_empty()
    }

    /// Reports access implemented by the built-in scalar profile for this group.
    ///
    /// Unsupported coding identifiers, revisions, parameters, or sample layouts
    /// are rejected before a capability is advertised.
    pub fn access_capabilities(self) -> Result<AccessCapabilities, UnitDecodeError> {
        ScalarProfile::new(self.coding, self.surface.sample_layout())?;
        Ok(AccessCapabilities::encoded_group(self.grid.len() > 1))
    }

    /// Checks the actual group address; relative unit starts were checked at build time.
    pub fn data_addresses_are_aligned(self) -> bool {
        self.is_empty()
            || self.data.as_ptr() as usize
                % usize::try_from(self.input_alignment.get()).expect("u32 fits usize")
                == 0
    }

    pub fn get(self, ordinal: usize) -> Option<DecodeUnitRef<'a>> {
        let cell = self.selection.get(ordinal)?;
        let range = self.index.get(ordinal)?;
        Some(DecodeUnitRef {
            surface: self.surface,
            region: self.grid.get(cell as usize)?,
            cell,
            planes: self.planes,
            coding: self.coding,
            data: &self.data[range.start as usize..range.end as usize],
            offset: range.start,
            reference: self.reference,
            input_alignment: self.input_alignment,
        })
    }

    /// Resolves a grid cell only when it is present in the group's selection.
    pub fn cell(self, cell: u32) -> Option<DecodeUnitRef<'a>> {
        self.get(self.selection.position(cell)?)
    }

    pub(crate) const fn layout(self) -> GroupLayout<'a> {
        GroupLayout {
            surface: self.surface,
            grid: self.grid,
            planes: self.planes,
            coding: self.coding,
            selection: self.selection,
            index: self.index,
            reference: self.reference,
            input_alignment: self.input_alignment,
        }
    }

    pub fn iter(self) -> DecodeUnits<'a> {
        DecodeUnits {
            group: self,
            front: 0,
            back: self.len(),
        }
    }
}

/// Checked group construction from borrowed coding, selection, ranges and DATA.
#[derive(Clone, Copy, Debug)]
pub struct UnitGroupBuilder<'a> {
    rules: GroupRules<'a>,
    data: &'a [u8],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GroupRules<'a> {
    surface: SurfaceDescriptor,
    coding: CodingRecord<'a>,
    pub(super) tiles: Option<(u32, u32)>,
    pub(super) planes: GroupPlanes,
    pub(super) selection: Option<UnitSelection<'a>>,
    pub(super) index: Option<UnitIndex<'a>>,
    pub(super) reference: ReferenceMode,
    pub(super) input_alignment: ByteAlignment,
}

impl<'a> GroupRules<'a> {
    pub(super) const fn new(surface: SurfaceDescriptor, coding: CodingRecord<'a>) -> Self {
        Self {
            surface,
            coding,
            tiles: None,
            planes: GroupPlanes::Joint((1 << surface.plane_count()) - 1),
            selection: None,
            index: None,
            reference: ReferenceMode::Independent,
            input_alignment: ByteAlignment::ONE,
        }
    }

    pub(super) fn grid(&self) -> Result<TileGrid, UnitGroupError> {
        let (width, height) = self.planes.dimensions(self.surface)?;
        let (tile_width, tile_height) = self.tiles.unwrap_or((width.max(1), height.max(1)));
        TileGrid::new(width, height, tile_width, tile_height).map_err(UnitGroupError::Grid)
    }
}

impl<'a> UnitGroupBuilder<'a> {
    pub const fn with_tiles(mut self, width: u32, height: u32) -> Self {
        self.rules.tiles = Some((width, height));
        self
    }
    pub const fn with_planes(mut self, planes: GroupPlanes) -> Self {
        self.rules.planes = planes;
        self
    }
    pub const fn with_selection(mut self, selection: UnitSelection<'a>) -> Self {
        self.rules.selection = Some(selection);
        self
    }
    pub const fn with_index(mut self, index: UnitIndex<'a>) -> Self {
        self.rules.index = Some(index);
        self
    }
    pub const fn with_reference(mut self, reference: ReferenceMode) -> Self {
        self.rules.reference = reference;
        self
    }
    /// Requires every unit start offset to align; actual pointer alignment remains separate.
    pub const fn with_input_alignment(mut self, alignment: ByteAlignment) -> Self {
        self.rules.input_alignment = alignment;
        self
    }

    pub fn build(self) -> Result<UnitGroup<'a>, UnitGroupError> {
        let data_len = u32::try_from(self.data.len()).map_err(|_| UnitGroupError::SizeOverflow)?;
        self.rules.build(data_len)?.bind(self.data)
    }
}

impl<'a> GroupRules<'a> {
    pub(crate) fn build(self, data_len: u32) -> Result<GroupLayout<'a>, UnitGroupError> {
        let grid = self.grid()?;
        if let (GroupPlanes::Joint(_), Some(first)) = (self.planes, grid.get(0)) {
            for plane in 0..self.surface.plane_count() {
                if self.planes.contains(plane) {
                    first
                        .for_plane(self.surface, plane)
                        .map_err(UnitGroupError::Region)?;
                }
            }
        }
        let selection = match self.selection {
            Some(selection) => selection,
            None => UnitSelection::all(grid.len() as u32).map_err(UnitGroupError::Selection)?,
        };
        if selection.cell_count() as usize != grid.len() {
            return Err(UnitGroupError::CellCountMismatch {
                expected: grid.len(),
                actual: selection.cell_count(),
            });
        }
        let count = selection.len() as u32;
        let index = match self.index {
            Some(index) => index,
            None => {
                let unit_bytes = if count == 0 {
                    if data_len != 0 {
                        return Err(UnitGroupError::UnreferencedData);
                    }
                    0
                } else if count == 1 {
                    data_len
                } else {
                    let average = data_len.div_ceil(count);
                    let step = UnitIndex::aligned(average, self.input_alignment)
                        .map_err(UnitGroupError::Index)?;
                    let prefix = (count - 1)
                        .checked_mul(step)
                        .ok_or(UnitGroupError::SizeOverflow)?;
                    let size = data_len
                        .checked_sub(prefix)
                        .ok_or(UnitGroupError::UnequalFixedUnits)?;
                    let rounded = UnitIndex::aligned(size, self.input_alignment)
                        .map_err(UnitGroupError::Index)?;
                    if rounded != step {
                        return Err(UnitGroupError::UnequalFixedUnits);
                    }
                    size
                };
                UnitIndex::fixed(count, unit_bytes, self.input_alignment)
                    .map_err(UnitGroupError::Index)?
            }
        };
        if index.len() != selection.len() {
            return Err(UnitGroupError::UnitCountMismatch {
                expected: selection.len(),
                actual: index.len(),
            });
        }
        if index.byte_len() != data_len {
            return Err(UnitGroupError::DataLengthMismatch {
                expected: index.byte_len(),
                actual: data_len,
            });
        }
        let mut previous_end = 0;
        for (ordinal, range) in index.iter().enumerate() {
            if range.is_empty() {
                return Err(UnitGroupError::EmptyUnit {
                    ordinal: ordinal as u32,
                });
            }
            if range.start % self.input_alignment.get() != 0 {
                return Err(UnitGroupError::UnalignedUnit {
                    ordinal: ordinal as u32,
                    offset: range.start,
                    alignment: self.input_alignment,
                });
            }
            let expected = UnitIndex::aligned(previous_end, self.input_alignment)
                .map_err(UnitGroupError::Index)?;
            if range.start != expected {
                return Err(UnitGroupError::NonCanonicalUnitStart {
                    ordinal: ordinal as u32,
                    expected,
                    actual: range.start,
                });
            }
            previous_end = range.end;
        }
        Ok(GroupLayout {
            surface: self.surface,
            grid,
            planes: self.planes,
            coding: self.coding,
            selection,
            index,
            reference: self.reference,
            input_alignment: self.input_alignment,
        })
    }
}

/// Validated geometry and byte ranges, independent of DATA residency.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct GroupLayout<'a> {
    pub(crate) surface: SurfaceDescriptor,
    pub(crate) grid: TileGrid,
    pub(crate) planes: GroupPlanes,
    pub(crate) coding: CodingRecord<'a>,
    pub(crate) selection: UnitSelection<'a>,
    pub(crate) index: UnitIndex<'a>,
    pub(crate) reference: ReferenceMode,
    pub(crate) input_alignment: ByteAlignment,
}

impl<'a> GroupLayout<'a> {
    pub(crate) fn bind_unit(
        self,
        ordinal: usize,
        data: &'a [u8],
    ) -> Option<Result<DecodeUnitRef<'a>, UnitGroupError>> {
        let range = self.index.get(ordinal)?;
        let cell = self.selection.get(ordinal)?;
        Some(
            self.check_length(range.end - range.start, data)
                .map(|()| DecodeUnitRef {
                    surface: self.surface,
                    region: self.grid.get(cell as usize).expect("selected cell"),
                    cell,
                    planes: self.planes,
                    coding: self.coding,
                    data,
                    offset: range.start,
                    reference: self.reference,
                    input_alignment: self.input_alignment,
                }),
        )
    }

    pub(crate) fn bind(self, data: &'a [u8]) -> Result<UnitGroup<'a>, UnitGroupError> {
        self.check_length(self.index.byte_len(), data)?;
        Ok(UnitGroup {
            surface: self.surface,
            grid: self.grid,
            planes: self.planes,
            coding: self.coding,
            data,
            selection: self.selection,
            index: self.index,
            reference: self.reference,
            input_alignment: self.input_alignment,
        })
    }

    fn check_length(self, expected: u32, data: &[u8]) -> Result<(), UnitGroupError> {
        let actual = u32::try_from(data.len()).map_err(|_| UnitGroupError::SizeOverflow)?;
        if expected != actual {
            return Err(UnitGroupError::DataLengthMismatch { expected, actual });
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct DecodeUnits<'a> {
    group: UnitGroup<'a>,
    front: usize,
    back: usize,
}
impl<'a> Iterator for DecodeUnits<'a> {
    type Item = DecodeUnitRef<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        let index = self.front;
        self.front += 1;
        self.group.get(index)
    }
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.front += n;
        self.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len(), Some(self.len()))
    }
    fn count(self) -> usize {
        self.len()
    }
    fn last(mut self) -> Option<Self::Item> {
        self.next_back()
    }
}
impl DoubleEndedIterator for DecodeUnits<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        self.group.get(self.back)
    }
    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.back -= n;
        self.next_back()
    }
}
impl ExactSizeIterator for DecodeUnits<'_> {
    fn len(&self) -> usize {
        self.back - self.front
    }
}
impl FusedIterator for DecodeUnits<'_> {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum UnitGroupError {
    Grid(TileGridError),
    Region(RegionError),
    Selection(UnitSelectionError),
    Index(UnitIndexError),
    InvalidPlanes(GroupPlanes),
    SizeOverflow,
    CellCountMismatch {
        expected: usize,
        actual: u32,
    },
    UnitCountMismatch {
        expected: usize,
        actual: usize,
    },
    DataLengthMismatch {
        expected: u32,
        actual: u32,
    },
    UnequalFixedUnits,
    UnreferencedData,
    EmptyUnit {
        ordinal: u32,
    },
    UnalignedUnit {
        ordinal: u32,
        offset: u32,
        alignment: ByteAlignment,
    },
    NonCanonicalUnitStart {
        ordinal: u32,
        expected: u32,
        actual: u32,
    },
}

#[cfg(test)]
#[path = "../../tests/unit/image/units/tests.rs"]
mod tests;
