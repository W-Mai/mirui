use core::ops::Range;

use super::{
    GroupLayout, GroupPlanes, GroupRules, ReferenceMode, SurfaceDescriptor, UnitGroup,
    UnitGroupError,
};
use crate::ByteAlignment;
#[cfg(test)]
use crate::media::CodingTable;
use crate::media::{
    UnitIndex, UnitIndexEncoding, UnitIndexError, UnitSelection, UnitSelectionEncoding,
    UnitSelectionError,
};
use crate::wire::{read_u32_le, write_u32_le};

pub(crate) const UNIT_GROUP_RECORD_LEN: usize = 36;

/// Selected-cell representation in a group's combined UNIT_INDEX body.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum GroupSelection {
    #[default]
    All,
    /// Number of strictly ordered u32 grid-cell ordinals.
    List(u32),
    Bitmap,
}

/// One fixed-width shared group record, independent of the number of tiles.
///
/// DATA and UNIT_INDEX offsets are relative to their respective section bodies.
/// Selection bytes precede byte-range index bytes; their lengths are derived.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UnitGroupRecord {
    coding_index: u32,
    data_offset: u32,
    data_size: u32,
    index_offset: u32,
    tiles: Option<(u32, u32)>,
    planes: Option<GroupPlanes>,
    index_encoding: Option<UnitIndexEncoding>,
    selection: GroupSelection,
    reference: ReferenceMode,
    input_alignment: ByteAlignment,
}

impl UnitGroupRecord {
    /// Describes a whole-surface, fixed-size, independent group by default.
    pub fn new(coding_index: u32, data: Range<u32>) -> Result<Self, UnitGroupRecordError> {
        let data_size = data
            .end
            .checked_sub(data.start)
            .ok_or(UnitGroupRecordError::InvalidDataRange)?;
        Ok(Self {
            coding_index,
            data_offset: data.start,
            data_size,
            index_offset: 0,
            tiles: None,
            planes: None,
            index_encoding: None,
            selection: GroupSelection::All,
            reference: ReferenceMode::Independent,
            input_alignment: ByteAlignment::ONE,
        })
    }

    pub fn data_range(self) -> Range<u32> {
        self.data_offset..self.data_offset + self.data_size
    }
    #[cfg(test)]
    pub(crate) const fn index_offset(self) -> u32 {
        self.index_offset
    }
    #[cfg(test)]
    pub(crate) const fn index_encoding(self) -> Option<UnitIndexEncoding> {
        self.index_encoding
    }
    #[cfg(test)]
    pub(crate) const fn selection(self) -> GroupSelection {
        self.selection
    }
    pub const fn reference(self) -> ReferenceMode {
        self.reference
    }
    pub const fn input_alignment(self) -> ByteAlignment {
        self.input_alignment
    }

    /// Conservative resolution cost for a validated media payload's index span.
    pub(crate) fn resolution_work(self, index_bytes: usize) -> u64 {
        1 + u64::from(self.data_size) + index_bytes as u64
    }

    pub const fn with_tiles(mut self, width: u32, height: u32) -> Self {
        self.tiles = Some((width, height));
        self
    }
    pub const fn with_planes(mut self, planes: GroupPlanes) -> Self {
        self.planes = Some(planes);
        self
    }
    pub const fn with_index_offset(mut self, offset: u32) -> Self {
        self.index_offset = offset;
        self
    }
    pub const fn with_index_encoding(mut self, encoding: UnitIndexEncoding) -> Self {
        self.index_encoding = Some(encoding);
        self
    }
    pub const fn with_selection(mut self, selection: GroupSelection) -> Self {
        self.selection = selection;
        self
    }
    pub const fn with_reference(mut self, reference: ReferenceMode) -> Self {
        self.reference = reference;
        self
    }
    pub const fn with_input_alignment(mut self, alignment: ByteAlignment) -> Self {
        self.input_alignment = alignment;
        self
    }

    /// Reads the first complete record without aligned casts or DATA access.
    pub fn open(bytes: &[u8]) -> Result<Self, UnitGroupRecordError> {
        let bytes = bytes
            .get(..UNIT_GROUP_RECORD_LEN)
            .ok_or(UnitGroupRecordError::Truncated)?;
        let mut record = Self::new(read_u32_le(bytes, 0).unwrap(), {
            let offset = read_u32_le(bytes, 4).unwrap();
            offset
                ..offset
                    .checked_add(read_u32_le(bytes, 8).unwrap())
                    .ok_or(UnitGroupRecordError::SizeOverflow)?
        })?;
        record.index_offset = read_u32_le(bytes, 12).unwrap();
        let width = read_u32_le(bytes, 16).unwrap();
        let height = read_u32_le(bytes, 20).unwrap();
        record.tiles = match bytes[28] {
            0 if width == 0 && height == 0 => None,
            0 => return Err(UnitGroupRecordError::NonCanonical { offset: 16 }),
            1 => Some((width, height)),
            value => return Err(UnitGroupRecordError::UnknownValue { offset: 28, value }),
        };
        record.planes = match bytes[34] {
            0 if bytes[29] == 0 => None,
            0 => Some(GroupPlanes::Joint(bytes[29])),
            1 => Some(GroupPlanes::Plane(bytes[29])),
            value => return Err(UnitGroupRecordError::UnknownValue { offset: 34, value }),
        };
        record.index_encoding = match bytes[30] {
            0 => None,
            1 => Some(UnitIndexEncoding::Offsets),
            2 => Some(UnitIndexEncoding::Lengths16),
            3 => Some(UnitIndexEncoding::Lengths32),
            value => return Err(UnitGroupRecordError::UnknownValue { offset: 30, value }),
        };
        let listed_count = read_u32_le(bytes, 24).unwrap();
        if bytes[31] != 1 && listed_count != 0 {
            return Err(UnitGroupRecordError::NonCanonical { offset: 24 });
        }
        record.selection = match bytes[31] {
            0 => GroupSelection::All,
            1 => GroupSelection::List(listed_count),
            2 => GroupSelection::Bitmap,
            value => return Err(UnitGroupRecordError::UnknownValue { offset: 31, value }),
        };
        record.reference = match bytes[32] {
            0 => ReferenceMode::Independent,
            1 => ReferenceMode::Previous,
            value => return Err(UnitGroupRecordError::UnknownValue { offset: 32, value }),
        };
        if bytes[33] > 31 {
            return Err(UnitGroupRecordError::UnknownValue {
                offset: 33,
                value: bytes[33],
            });
        }
        record.input_alignment =
            ByteAlignment::new(1 << bytes[33]).expect("validated unit alignment exponent");
        if bytes[35] != 0 {
            return Err(UnitGroupRecordError::NonCanonical { offset: 35 });
        }
        record.validate()?;
        Ok(record)
    }

    pub fn encode_record(self) -> Result<[u8; UNIT_GROUP_RECORD_LEN], UnitGroupRecordError> {
        self.validate()?;
        let mut bytes = [0; UNIT_GROUP_RECORD_LEN];
        write_u32_le(&mut bytes, 0, self.coding_index);
        write_u32_le(&mut bytes, 4, self.data_offset);
        write_u32_le(&mut bytes, 8, self.data_size);
        write_u32_le(&mut bytes, 12, self.index_offset);
        if let Some((width, height)) = self.tiles {
            write_u32_le(&mut bytes, 16, width);
            write_u32_le(&mut bytes, 20, height);
            bytes[28] = 1;
        }
        if let Some(planes) = self.planes {
            match planes {
                GroupPlanes::Joint(mask) => bytes[29] = mask,
                GroupPlanes::Plane(index) => {
                    bytes[29] = index;
                    bytes[34] = 1;
                }
            }
        }
        bytes[30] = match self.index_encoding {
            None => 0,
            Some(UnitIndexEncoding::Offsets) => 1,
            Some(UnitIndexEncoding::Lengths16) => 2,
            Some(UnitIndexEncoding::Lengths32) => 3,
        };
        match self.selection {
            GroupSelection::All => {}
            GroupSelection::List(count) => {
                bytes[31] = 1;
                write_u32_le(&mut bytes, 24, count);
            }
            GroupSelection::Bitmap => bytes[31] = 2,
        }
        bytes[32] = match self.reference {
            ReferenceMode::Independent => 0,
            ReferenceMode::Previous => 1,
        };
        bytes[33] = self.input_alignment.log2();
        Ok(bytes)
    }

    #[cfg(test)]
    pub(crate) fn resolve<'a>(
        self,
        surface: SurfaceDescriptor,
        codings: CodingTable<'a>,
        data: &'a [u8],
        indexes: &'a [u8],
    ) -> Result<UnitGroup<'a>, UnitGroupRecordError> {
        self.resolve_with_index_range(surface, codings, data, indexes)
            .map(|(group, _)| group)
    }

    #[cfg(test)]
    pub(crate) fn resolve_with_index_range<'a>(
        self,
        surface: SurfaceDescriptor,
        codings: CodingTable<'a>,
        data: &'a [u8],
        indexes: &'a [u8],
    ) -> Result<(UnitGroup<'a>, Range<u32>), UnitGroupRecordError> {
        self.resolve_with(surface, data, indexes, |index| codings.get(index as usize))
    }

    pub(crate) fn resolve_with<'a>(
        self,
        surface: SurfaceDescriptor,
        data: &'a [u8],
        indexes: &'a [u8],
        coding_at: impl FnOnce(u32) -> Option<crate::media::CodingRecord<'a>>,
    ) -> Result<(UnitGroup<'a>, Range<u32>), UnitGroupRecordError> {
        let (layout, indexes) = self.layout_with(
            surface,
            u32::try_from(data.len()).map_err(|_| UnitGroupRecordError::SizeOverflow)?,
            indexes,
            coding_at,
        )?;
        let range = self.data_range();
        Ok((
            layout
                .bind(&data[range.start as usize..range.end as usize])
                .map_err(UnitGroupRecordError::Group)?,
            indexes,
        ))
    }

    pub(crate) fn layout_with<'a>(
        self,
        surface: SurfaceDescriptor,
        data_len: u32,
        indexes: &'a [u8],
        coding_at: impl FnOnce(u32) -> Option<crate::media::CodingRecord<'a>>,
    ) -> Result<(GroupLayout<'a>, Range<u32>), UnitGroupRecordError> {
        self.validate()?;
        u32::try_from(indexes.len()).map_err(|_| UnitGroupRecordError::SizeOverflow)?;
        let coding = coding_at(self.coding_index)
            .ok_or(UnitGroupRecordError::MissingCoding(self.coding_index))?;
        let range = self.data_range();
        if range.end > data_len {
            return Err(UnitGroupRecordError::DataOutOfBounds);
        }
        let mut builder = GroupRules::new(surface, coding);
        builder.reference = self.reference;
        builder.input_alignment = self.input_alignment;
        builder.tiles = self.tiles;
        if let Some(planes) = self.planes {
            builder.planes = planes;
        }
        let cell_count = builder.grid().map_err(UnitGroupRecordError::Group)?.len() as u32;
        let selection_len = match self.selection {
            GroupSelection::All => 0,
            GroupSelection::List(count) => UnitSelectionEncoding::List
                .table_len(cell_count, count as usize)
                .map_err(UnitGroupRecordError::Selection)?,
            GroupSelection::Bitmap => UnitSelectionEncoding::Bitmap
                .table_len(cell_count, 0)
                .map_err(UnitGroupRecordError::Selection)?,
        };
        let selection_end = (self.index_offset as usize)
            .checked_add(selection_len)
            .ok_or(UnitGroupRecordError::SizeOverflow)?;
        let selected_bytes = indexes
            .get(self.index_offset as usize..selection_end)
            .ok_or(UnitGroupRecordError::IndexOutOfBounds)?;
        let selection = match self.selection {
            GroupSelection::All => UnitSelection::all(cell_count),
            GroupSelection::List(_) => UnitSelection::list(cell_count, selected_bytes),
            GroupSelection::Bitmap => UnitSelection::bitmap(cell_count, selected_bytes),
        }
        .map_err(UnitGroupRecordError::Selection)?;
        let range_len = match self.index_encoding {
            None => 0,
            Some(encoding) => encoding
                .table_len(selection.len())
                .map_err(UnitGroupRecordError::Index)?,
        };
        let index_end = selection_end
            .checked_add(range_len)
            .ok_or(UnitGroupRecordError::SizeOverflow)?;
        let encoded_ranges = indexes
            .get(selection_end..index_end)
            .ok_or(UnitGroupRecordError::IndexOutOfBounds)?;
        builder.selection = Some(selection);
        if let Some(encoding) = self.index_encoding {
            let ranges = match encoding {
                UnitIndexEncoding::Offsets => UnitIndex::offsets(encoded_ranges),
                UnitIndexEncoding::Lengths16 => UnitIndex::lengths16(
                    selection.len() as u32,
                    encoded_ranges,
                    self.input_alignment,
                ),
                UnitIndexEncoding::Lengths32 => UnitIndex::lengths32(
                    selection.len() as u32,
                    encoded_ranges,
                    self.input_alignment,
                ),
            }
            .map_err(UnitGroupRecordError::Index)?;
            builder.index = Some(ranges);
        }
        if index_end == self.index_offset as usize && self.index_offset != 0 {
            return Err(UnitGroupRecordError::NonCanonical { offset: 12 });
        }
        Ok((
            builder
                .build(self.data_size)
                .map_err(UnitGroupRecordError::Group)?,
            self.index_offset..index_end as u32,
        ))
    }

    pub(crate) fn validate(self) -> Result<(), UnitGroupRecordError> {
        if self
            .tiles
            .is_some_and(|(width, height)| width == 0 || height == 0)
        {
            return Err(UnitGroupRecordError::NonCanonical { offset: 16 });
        }
        if self.planes == Some(GroupPlanes::Joint(0)) {
            return Err(UnitGroupRecordError::NonCanonical { offset: 29 });
        }
        if self.data_offset % self.input_alignment.get() != 0 {
            return Err(UnitGroupRecordError::UnalignedData {
                offset: self.data_offset,
                alignment: self.input_alignment,
            });
        }
        if self.index_encoding.is_none()
            && matches!(
                self.selection,
                GroupSelection::All | GroupSelection::List(0)
            )
            && self.index_offset != 0
        {
            return Err(UnitGroupRecordError::NonCanonical { offset: 12 });
        }
        Ok(())
    }
}

/// Failure while validating stored encoded-group metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum EncodedGroupError {
    Truncated,
    InvalidDataRange,
    SizeOverflow,
    UnknownValue {
        offset: usize,
        value: u8,
    },
    NonCanonical {
        offset: usize,
    },
    UnalignedData {
        offset: u32,
        alignment: ByteAlignment,
    },
    MissingCoding(u32),
    DataOutOfBounds,
    IndexOutOfBounds,
    Selection(UnitSelectionError),
    Index(UnitIndexError),
    Group(UnitGroupError),
}

pub(crate) type UnitGroupRecordError = EncodedGroupError;

#[cfg(test)]
#[path = "../../../tests/unit/image/units/wire.rs"]
mod tests;
