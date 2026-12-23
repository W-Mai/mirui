use core::ops::Range;

use crate::wire::{read_u16_le, read_u32_le};
#[cfg(test)]
use crate::wire::{write_u16_le, write_u32_le};

/// Borrowed frame-to-group ranges stored as cumulative u16 or u32 endpoints.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameMap<'a> {
    bytes: &'a [u8],
    frame_count: u32,
    group_count: u32,
    width: MapWidth,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FrameMapAsset<'a> {
    ends: &'a [u32],
    group_count: u32,
    width: MapWidth,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MapWidth {
    U16,
    U32,
}

impl MapWidth {
    const fn bytes(self) -> usize {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
}

impl<'a> FrameMap<'a> {
    /// Opens a compact map using the frame count from the SEQUENCE record.
    ///
    /// Equal neighboring endpoints represent a no-op frame. The first frame
    /// must select at least one group so playback always has a recoverable root.
    pub fn open(bytes: &'a [u8], frame_count: u32) -> Result<Self, FrameMapError> {
        if frame_count == 0 {
            return Err(FrameMapError::Empty);
        }
        let narrow_len = table_len(frame_count, MapWidth::U16)?;
        let wide_len = table_len(frame_count, MapWidth::U32)?;
        let width = if bytes.len() == narrow_len {
            MapWidth::U16
        } else if bytes.len() == wide_len {
            MapWidth::U32
        } else {
            return Err(FrameMapError::InvalidLength {
                frame_count,
                actual: bytes.len(),
            });
        };
        let mut previous = 0;
        for frame in 0..frame_count {
            let end = read_end(bytes, frame, width).ok_or(FrameMapError::SizeOverflow)?;
            if frame == 0 && end == 0 {
                return Err(FrameMapError::FirstFrameEmpty);
            }
            if end < previous {
                return Err(FrameMapError::GroupsOutOfOrder {
                    frame,
                    previous,
                    next: end,
                });
            }
            previous = end;
        }
        if width == MapWidth::U32 && previous <= u32::from(u16::MAX) {
            return Err(FrameMapError::NonCanonicalWide {
                group_count: previous,
            });
        }
        Ok(Self {
            bytes,
            frame_count,
            group_count: previous,
            width,
        })
    }

    pub const fn frame_count(self) -> u32 {
        self.frame_count
    }

    pub const fn group_count(self) -> u32 {
        self.group_count
    }

    pub fn get(self, frame: u32) -> Option<Range<u32>> {
        if frame >= self.frame_count {
            return None;
        }
        let end = read_end(self.bytes, frame, self.width)?;
        let start = if frame == 0 {
            0
        } else {
            read_end(self.bytes, frame - 1, self.width)?
        };
        Some(start..end)
    }

    pub fn iter(self) -> FrameMapIter<'a> {
        FrameMapIter {
            map: self,
            front: 0,
            back: self.frame_count,
        }
    }
}

impl<'a> IntoIterator for FrameMap<'a> {
    type Item = Range<u32>;
    type IntoIter = FrameMapIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
impl<'a> FrameMapAsset<'a> {
    pub(super) fn new(ends: &'a [u32]) -> Result<Self, FrameMapError> {
        if ends.is_empty() {
            return Err(FrameMapError::Empty);
        }
        u32::try_from(ends.len()).map_err(|_| FrameMapError::SizeOverflow)?;
        let mut previous = 0;
        for (frame, &end) in ends.iter().enumerate() {
            if frame == 0 && end == 0 {
                return Err(FrameMapError::FirstFrameEmpty);
            }
            if end < previous {
                return Err(FrameMapError::GroupsOutOfOrder {
                    frame: frame as u32,
                    previous,
                    next: end,
                });
            }
            previous = end;
        }
        let width = if previous <= u32::from(u16::MAX) {
            MapWidth::U16
        } else {
            MapWidth::U32
        };
        table_len(ends.len() as u32, width)?;
        Ok(Self {
            ends,
            group_count: previous,
            width,
        })
    }

    pub(super) const fn encoded_len(self) -> usize {
        self.ends.len() * self.width.bytes()
    }

    pub(super) fn encode_into(self, output: &mut [u8]) -> usize {
        let needed = self.encoded_len();
        assert!(output.len() >= needed);
        for (index, &end) in self.ends.iter().enumerate() {
            let offset = index * self.width.bytes();
            match self.width {
                MapWidth::U16 => write_u16_le(&mut output[..needed], offset, end as u16),
                MapWidth::U32 => write_u32_le(&mut output[..needed], offset, end),
            }
        }
        needed
    }
}

/// Validated per-frame group counts that can be accumulated into a map stream.
///
/// This form avoids requiring callers to build another endpoint array.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameCounts<'a> {
    counts: &'a [u32],
    group_count: u32,
    width: MapWidth,
}

impl<'a> FrameCounts<'a> {
    pub fn new(counts: &'a [u32]) -> Result<Self, FrameMapError> {
        if counts.is_empty() {
            return Err(FrameMapError::Empty);
        }
        u32::try_from(counts.len()).map_err(|_| FrameMapError::SizeOverflow)?;
        if counts[0] == 0 {
            return Err(FrameMapError::FirstFrameEmpty);
        }
        let mut group_count = 0u32;
        for &count in counts {
            group_count = group_count
                .checked_add(count)
                .ok_or(FrameMapError::SizeOverflow)?;
        }
        let width = if group_count <= u32::from(u16::MAX) {
            MapWidth::U16
        } else {
            MapWidth::U32
        };
        table_len(counts.len() as u32, width)?;
        Ok(Self {
            counts,
            group_count,
            width,
        })
    }

    pub const fn frame_count(self) -> usize {
        self.counts.len()
    }

    pub const fn group_count(self) -> u32 {
        self.group_count
    }

    pub(super) const fn encoded_len(self) -> usize {
        self.counts.len() * self.width.bytes()
    }

    pub(crate) const fn counts(self) -> &'a [u32] {
        self.counts
    }

    #[cfg(test)]
    pub(super) fn encode_into(self, output: &mut [u8]) -> usize {
        let needed = self.encoded_len();
        assert!(output.len() >= needed);
        let mut end = 0u32;
        for (index, &count) in self.counts.iter().enumerate() {
            end = end.checked_add(count).expect("validated frame counts");
            let offset = index * self.width.bytes();
            match self.width {
                MapWidth::U16 => write_u16_le(&mut output[..needed], offset, end as u16),
                MapWidth::U32 => write_u32_le(&mut output[..needed], offset, end),
            }
        }
        needed
    }
}

#[derive(Clone, Debug)]
pub struct FrameMapIter<'a> {
    map: FrameMap<'a>,
    front: u32,
    back: u32,
}

impl Iterator for FrameMapIter<'_> {
    type Item = Range<u32>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        let frame = self.front;
        let range = self.map.get(frame)?;
        self.front += 1;
        Some(range)
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        let Ok(skip) = u32::try_from(n) else {
            self.front = self.back;
            return None;
        };
        self.front = self.front.saturating_add(skip).min(self.back);
        self.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = (self.back - self.front) as usize;
        (len, Some(len))
    }
}

impl DoubleEndedIterator for FrameMapIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        self.map.get(self.back)
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        let Ok(skip) = u32::try_from(n) else {
            self.back = self.front;
            return None;
        };
        self.back = self.back.saturating_sub(skip).max(self.front);
        self.next_back()
    }
}

impl ExactSizeIterator for FrameMapIter<'_> {}
impl core::iter::FusedIterator for FrameMapIter<'_> {}

fn table_len(frame_count: u32, width: MapWidth) -> Result<usize, FrameMapError> {
    usize::try_from(frame_count)
        .ok()
        .and_then(|count| count.checked_mul(width.bytes()))
        .ok_or(FrameMapError::SizeOverflow)
}

fn read_end(bytes: &[u8], frame: u32, width: MapWidth) -> Option<u32> {
    let offset = usize::try_from(frame).ok()?.checked_mul(width.bytes())?;
    match width {
        MapWidth::U16 => read_u16_le(bytes, offset).map(u32::from),
        MapWidth::U32 => read_u32_le(bytes, offset),
    }
}

/// Failure while reading or emitting a compact frame-to-group map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FrameMapError {
    Empty,
    InvalidLength {
        frame_count: u32,
        actual: usize,
    },
    FirstFrameEmpty,
    GroupsOutOfOrder {
        frame: u32,
        previous: u32,
        next: u32,
    },
    NonCanonicalWide {
        group_count: u32,
    },
    SizeOverflow,
}

#[cfg(test)]
#[path = "../../../tests/unit/payload/frames/frame_map.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/frames/frame_map.rs"]
mod kani_proofs;
