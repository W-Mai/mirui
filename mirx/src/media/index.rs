use core::{iter::FusedIterator, ops::Range};

use crate::ByteAlignment;
use crate::wire::{read_u16_le, read_u32_le, write_u16_le, write_u32_le};

#[cfg(test)]
#[path = "../../tests/unit/media/index/aligned_tests.rs"]
mod aligned_tests;

#[cfg(test)]
fn alignment(bytes: u32) -> ByteAlignment {
    ByteAlignment::new(bytes).unwrap()
}

/// Number of units between stored length-table checkpoints.
pub const UNIT_CHECKPOINT_INTERVAL: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Storage<'a> {
    Fixed {
        size: u32,
        step: u32,
    },
    Ranges(&'a [Range<u32>]),
    Offsets(&'a [u8]),
    Lengths {
        checkpoints: &'a [u8],
        lengths: &'a [u8],
        width: LengthWidth,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LengthWidth {
    U16,
    U32,
}
impl LengthWidth {
    fn bytes(self) -> usize {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
    fn read(self, bytes: &[u8], index: usize) -> u32 {
        match self {
            Self::U16 => u32::from(read_u16_le(bytes, index * 2).expect("complete unit length")),
            Self::U32 => read_u32_le(bytes, index * 4).expect("complete unit length"),
        }
    }
}

/// Validated DATA-relative byte ranges without per-unit geometry or allocation.
///
/// This index describes storage, not decoder independence. Groups and profiles
/// validate count, total coverage, geometry, references, and empty-unit policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnitIndex<'a> {
    storage: Storage<'a>,
    count: usize,
    byte_len: u32,
    alignment: ByteAlignment,
}

impl<'a> UnitIndex<'a> {
    /// Derives equal-size ranges without storing any index bytes.
    /// Alignment pads starts between units, never the final unit's end.
    pub fn fixed(
        count: u32,
        unit_bytes: u32,
        alignment: ByteAlignment,
    ) -> Result<Self, UnitIndexError> {
        let step = if count > 1 {
            Self::aligned(unit_bytes, alignment)?
        } else {
            unit_bytes
        };
        let byte_len = if count == 0 {
            0
        } else {
            (count - 1)
                .checked_mul(step)
                .and_then(|n| n.checked_add(unit_bytes))
                .ok_or(UnitIndexError::SizeOverflow)?
        };
        let count = usize::try_from(count).map_err(|_| UnitIndexError::SizeOverflow)?;
        Ok(Self {
            storage: Storage::Fixed {
                size: unit_bytes,
                step,
            },
            count,
            byte_len,
            alignment,
        })
    }

    /// Borrows canonical DATA-relative ranges.
    pub fn ranges(
        ranges: &'a [Range<u32>],
        alignment: ByteAlignment,
    ) -> Result<Self, UnitIndexError> {
        u32::try_from(ranges.len()).map_err(|_| UnitIndexError::SizeOverflow)?;
        let mut previous_end = 0;
        for (index, range) in ranges.iter().enumerate() {
            if range.end < range.start {
                return Err(UnitIndexError::InvalidRange {
                    index: index as u32,
                    start: range.start,
                    end: range.end,
                });
            }
            let expected = Self::aligned(previous_end, alignment)?;
            if range.start != expected {
                return Err(UnitIndexError::RangeStartMismatch {
                    index: index as u32,
                    expected,
                    actual: range.start,
                });
            }
            previous_end = range.end;
        }
        Ok(Self {
            storage: Storage::Ranges(ranges),
            count: ranges.len(),
            byte_len: previous_end,
            alignment,
        })
    }

    /// Borrows little-endian u32 offsets, including the final range end.
    /// The first offset must be zero; subsequent offsets must be monotone.
    pub(crate) fn offsets(bytes: &'a [u8]) -> Result<Self, UnitIndexError> {
        u32::try_from(bytes.len()).map_err(|_| UnitIndexError::SizeOverflow)?;
        if bytes.len() < 4 || bytes.len() % 4 != 0 {
            return Err(UnitIndexError::InvalidOffsetTableLength(bytes.len()));
        }
        let first = read_u32_le(bytes, 0).expect("complete first offset");
        if first != 0 {
            return Err(UnitIndexError::FirstOffsetNonZero(first));
        }
        let count = bytes.len() / 4 - 1;
        let mut previous = 0;
        for index in 0..count {
            let next = read_u32_le(bytes, (index + 1) * 4).expect("complete offset");
            if next < previous {
                return Err(UnitIndexError::OffsetsOutOfOrder {
                    index: index as u32,
                    previous,
                    next,
                });
            }
            previous = next;
        }
        Ok(Self {
            storage: Storage::Offsets(bytes),
            count,
            byte_len: previous,
            alignment: ByteAlignment::ONE,
        })
    }

    /// Borrows u32 checkpoints followed by u16 lengths; count comes from the group.
    ///
    /// One checkpoint precedes each block of 64 units. Opening validates every
    /// checkpoint and the total byte length; random access sums at most 63
    /// preceding lengths. Sequential iteration reads each length only once.
    /// Checkpoints are aligned physical starts; lengths exclude all padding.
    pub(crate) fn lengths16(
        count: u32,
        bytes: &'a [u8],
        alignment: ByteAlignment,
    ) -> Result<Self, UnitIndexError> {
        Self::lengths(count, bytes, alignment, LengthWidth::U16)
    }

    /// Borrows u32 checkpoints and u32 lengths with the same 64-unit access bound.
    pub(crate) fn lengths32(
        count: u32,
        bytes: &'a [u8],
        alignment: ByteAlignment,
    ) -> Result<Self, UnitIndexError> {
        Self::lengths(count, bytes, alignment, LengthWidth::U32)
    }

    fn lengths(
        count: u32,
        bytes: &'a [u8],
        alignment: ByteAlignment,
        width: LengthWidth,
    ) -> Result<Self, UnitIndexError> {
        let count = usize::try_from(count).map_err(|_| UnitIndexError::SizeOverflow)?;
        let encoding = match width {
            LengthWidth::U16 => UnitIndexEncoding::Lengths16,
            LengthWidth::U32 => UnitIndexEncoding::Lengths32,
        };
        let needed = encoding.table_len(count)?;
        if bytes.len() != needed {
            return Err(UnitIndexError::LengthMismatch {
                expected: needed,
                actual: bytes.len(),
            });
        }
        let checkpoint_count = count.div_ceil(UNIT_CHECKPOINT_INTERVAL);
        let (checkpoints, lengths) = bytes.split_at(checkpoint_count * 4);
        let mut byte_len = 0u32;
        for index in 0..count {
            let start = Self::aligned(byte_len, alignment)?;
            if index % UNIT_CHECKPOINT_INTERVAL == 0 {
                let actual = read_u32_le(checkpoints, index / UNIT_CHECKPOINT_INTERVAL * 4)
                    .expect("complete checkpoint");
                if actual != start {
                    return Err(UnitIndexError::CheckpointMismatch {
                        index: index as u32,
                        expected: start,
                        actual,
                    });
                }
            }
            byte_len = start
                .checked_add(width.read(lengths, index))
                .ok_or(UnitIndexError::SizeOverflow)?;
        }
        Ok(Self {
            storage: Storage::Lengths {
                checkpoints,
                lengths,
                width,
            },
            count,
            byte_len,
            alignment,
        })
    }

    pub const fn len(self) -> usize {
        self.count
    }
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }
    pub const fn byte_len(self) -> u32 {
        self.byte_len
    }

    /// Resolves one ordinal into a DATA-relative range with bounded work.
    pub fn get(self, index: usize) -> Option<Range<u32>> {
        if index >= self.count {
            return None;
        }
        let start = match self.storage {
            Storage::Fixed { step, .. } => index as u32 * step,
            Storage::Ranges(ranges) => ranges.get(index)?.start,
            Storage::Offsets(bytes) => read_u32_le(bytes, index * 4)?,
            Storage::Lengths {
                checkpoints,
                lengths,
                width,
            } => {
                let block = index / UNIT_CHECKPOINT_INTERVAL;
                let mut offset = read_u32_le(checkpoints, block * 4)?;
                for preceding in block * UNIT_CHECKPOINT_INTERVAL..index {
                    offset = Self::aligned(offset + width.read(lengths, preceding), self.alignment)
                        .expect("validated unit start");
                }
                offset
            }
        };
        Some(start..start + self.unit_len(index))
    }

    pub fn iter(self) -> UnitRanges<'a> {
        UnitRanges {
            index: self,
            front: 0,
            back: self.count,
            front_offset: 0,
            back_offset: self.byte_len,
        }
    }

    fn unit_len(self, index: usize) -> u32 {
        match self.storage {
            Storage::Fixed { size, .. } => size,
            Storage::Ranges(ranges) => {
                let range = &ranges[index];
                range.end - range.start
            }
            Storage::Offsets(bytes) => {
                read_u32_le(bytes, (index + 1) * 4).unwrap()
                    - read_u32_le(bytes, index * 4).unwrap()
            }
            Storage::Lengths { lengths, width, .. } => width.read(lengths, index),
        }
    }

    pub(crate) fn aligned(offset: u32, alignment: ByteAlignment) -> Result<u32, UnitIndexError> {
        let alignment = alignment.get();
        offset
            .checked_add(offset.wrapping_neg() & (alignment - 1))
            .ok_or(UnitIndexError::SizeOverflow)
    }
}

/// Exact-size, double-ended iteration with O(1) work per adjacent range.
#[derive(Clone, Debug)]
pub struct UnitRanges<'a> {
    index: UnitIndex<'a>,
    front: usize,
    back: usize,
    front_offset: u32,
    back_offset: u32,
}

impl Iterator for UnitRanges<'_> {
    type Item = Range<u32>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        let start = self.front_offset;
        let end = start + self.index.unit_len(self.front);
        self.front += 1;
        self.front_offset = if self.front < self.index.count {
            UnitIndex::aligned(end, self.index.alignment).expect("validated unit start")
        } else {
            end
        };
        Some(start..end)
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.front += n;
        self.front_offset = self.index.get(self.front)?.start;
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

impl DoubleEndedIterator for UnitRanges<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        let len = self.index.unit_len(self.back);
        let step = if self.back + 1 == self.index.count {
            len
        } else {
            UnitIndex::aligned(len, self.index.alignment).expect("validated unit step")
        };
        self.back_offset -= step;
        Some(self.back_offset..self.back_offset + len)
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.back -= n + 1;
        let range = self.index.get(self.back)?;
        self.back_offset = range.start;
        Some(range)
    }
}

impl ExactSizeIterator for UnitRanges<'_> {
    fn len(&self) -> usize {
        self.back - self.front
    }
}
impl FusedIterator for UnitRanges<'_> {}

/// Explicit wire representation for a variable-size unit index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UnitIndexEncoding {
    /// Adjacent u32 offsets, including the final end; no inter-unit gaps.
    Offsets,
    /// A physical-start checkpoint per 64 units, followed by u16 coded lengths.
    Lengths16,
    /// A physical-start checkpoint per 64 units, followed by u32 coded lengths.
    Lengths32,
}

impl UnitIndexEncoding {
    pub(crate) fn table_len(self, count: usize) -> Result<usize, UnitIndexError> {
        let size = match self {
            Self::Offsets => count.checked_add(1).and_then(|count| count.checked_mul(4)),
            Self::Lengths16 | Self::Lengths32 => count
                .div_ceil(UNIT_CHECKPOINT_INTERVAL)
                .checked_mul(4)
                .and_then(|checkpoints| {
                    count
                        .checked_mul(if self == Self::Lengths16 { 2 } else { 4 })
                        .and_then(|lengths| lengths.checked_add(checkpoints))
                }),
        }
        .ok_or(UnitIndexError::SizeOverflow)?;
        u32::try_from(size).map_err(|_| UnitIndexError::SizeOverflow)?;
        Ok(size)
    }

    pub(crate) fn encoded_len(
        self,
        lengths: &[u32],
        alignment: ByteAlignment,
    ) -> Result<usize, UnitIndexError> {
        let needed = self.table_len(lengths.len())?;
        let mut total = 0u32;
        for (index, &length) in lengths.iter().enumerate() {
            if self == Self::Lengths16 && length > u32::from(u16::MAX) {
                return Err(UnitIndexError::LengthTooLarge {
                    index: index as u32,
                    bytes: length,
                });
            }
            if self == Self::Offsets {
                if total % alignment.get() != 0 {
                    return Err(UnitIndexError::UnalignedOffset {
                        index: index as u32,
                        offset: total,
                        alignment,
                    });
                }
            } else {
                total = UnitIndex::aligned(total, alignment)?;
            }
            total = total
                .checked_add(length)
                .ok_or(UnitIndexError::SizeOverflow)?;
        }
        Ok(needed)
    }

    pub(crate) fn encode_into(
        self,
        lengths: &[u32],
        alignment: ByteAlignment,
        out: &mut [u8],
    ) -> Result<usize, UnitIndexError> {
        let needed = self.encoded_len(lengths, alignment)?;
        let out = out
            .get_mut(..needed)
            .expect("precomputed unit index capacity");
        let mut offset = 0u32;
        match self {
            Self::Offsets => {
                write_u32_le(out, 0, 0);
                for (index, &length) in lengths.iter().enumerate() {
                    offset += length;
                    write_u32_le(out, (index + 1) * 4, offset);
                }
            }
            Self::Lengths16 | Self::Lengths32 => {
                let width = if self == Self::Lengths16 {
                    LengthWidth::U16
                } else {
                    LengthWidth::U32
                };
                let lengths_start = lengths.len().div_ceil(UNIT_CHECKPOINT_INTERVAL) * 4;
                for (index, &length) in lengths.iter().enumerate() {
                    offset = UnitIndex::aligned(offset, alignment).expect("validated unit start");
                    if index % UNIT_CHECKPOINT_INTERVAL == 0 {
                        write_u32_le(out, index / UNIT_CHECKPOINT_INTERVAL * 4, offset);
                    }
                    let position = lengths_start + index * width.bytes();
                    match width {
                        LengthWidth::U16 => {
                            write_u16_le(out, position, length as u16);
                        }
                        LengthWidth::U32 => {
                            write_u32_le(out, position, length);
                        }
                    }
                    offset += length;
                }
            }
        }
        Ok(needed)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum UnitIndexError {
    InvalidRange {
        index: u32,
        start: u32,
        end: u32,
    },
    RangeStartMismatch {
        index: u32,
        expected: u32,
        actual: u32,
    },
    UnalignedOffset {
        index: u32,
        offset: u32,
        alignment: ByteAlignment,
    },
    InvalidOffsetTableLength(usize),
    FirstOffsetNonZero(u32),
    OffsetsOutOfOrder {
        index: u32,
        previous: u32,
        next: u32,
    },
    CheckpointMismatch {
        index: u32,
        expected: u32,
        actual: u32,
    },
    LengthMismatch {
        expected: usize,
        actual: usize,
    },
    LengthTooLarge {
        index: u32,
        bytes: u32,
    },
    SizeOverflow,
}

#[cfg(test)]
#[path = "../../tests/unit/media/index/tests.rs"]
mod tests;
