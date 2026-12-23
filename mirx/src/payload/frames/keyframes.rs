use super::FrameSequence;
use crate::wire::{read_u16_le, read_u32_le};
#[cfg(test)]
use crate::wire::{write_u16_le, write_u32_le};

/// Borrowed sorted recovery points for bounded random access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyframeIndex<'a> {
    bytes: &'a [u8],
    sequence: FrameSequence,
    width: IndexWidth,
}

/// Validated native recovery points before canonical wire emission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct KeyframeIndexAsset<'a> {
    frames: &'a [u32],
    sequence: FrameSequence,
    width: IndexWidth,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum IndexWidth {
    U16,
    U32,
}

impl IndexWidth {
    const fn for_sequence(sequence: FrameSequence) -> Self {
        if sequence.frame_count() <= u16::MAX as u32 + 1 {
            Self::U16
        } else {
            Self::U32
        }
    }

    const fn bytes(self) -> usize {
        match self {
            Self::U16 => 2,
            Self::U32 => 4,
        }
    }
}

impl<'a> KeyframeIndex<'a> {
    pub fn open(bytes: &'a [u8], sequence: FrameSequence) -> Result<Self, KeyframeIndexError> {
        let width = IndexWidth::for_sequence(sequence);
        if bytes.is_empty() || bytes.len() % width.bytes() != 0 {
            return Err(KeyframeIndexError::InvalidLength(bytes.len()));
        }
        let index = Self {
            bytes,
            sequence,
            width,
        };
        validate(index.iter(), sequence)?;
        Ok(index)
    }

    pub const fn len(self) -> usize {
        self.bytes.len() / self.width.bytes()
    }

    pub const fn is_empty(self) -> bool {
        false
    }

    pub fn get(self, index: usize) -> Option<u32> {
        read_frame(self.bytes, index, self.width)
    }

    pub fn iter(self) -> KeyframeIter<'a> {
        KeyframeIter {
            bytes: self.bytes,
            width: self.width,
            front: 0,
            back: self.len(),
        }
    }

    /// Finds the closest indexed recovery point at or before `frame`.
    pub fn previous(self, frame: u32) -> Option<u32> {
        if frame >= self.sequence.frame_count() {
            return None;
        }
        let mut left = 0usize;
        let mut right = self.len();
        while left < right {
            let middle = left + (right - left) / 2;
            if self.get(middle)? <= frame {
                left = middle + 1;
            } else {
                right = middle;
            }
        }
        self.get(left.checked_sub(1)?)
    }
}

impl<'a> IntoIterator for KeyframeIndex<'a> {
    type Item = u32;
    type IntoIter = KeyframeIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> KeyframeIndexAsset<'a> {
    pub(super) fn new(
        frames: &'a [u32],
        sequence: FrameSequence,
    ) -> Result<Self, KeyframeIndexError> {
        let width = IndexWidth::for_sequence(sequence);
        validate(frames.iter().copied(), sequence)?;
        frames
            .len()
            .checked_mul(width.bytes())
            .ok_or(KeyframeIndexError::SizeOverflow)?;
        Ok(Self {
            frames,
            sequence,
            width,
        })
    }

    pub(super) const fn encoded_len(self) -> usize {
        self.frames.len() * self.width.bytes()
    }

    pub(crate) const fn frames(self) -> &'a [u32] {
        self.frames
    }

    pub(crate) const fn entry_bytes(self) -> usize {
        self.width.bytes()
    }

    #[cfg(test)]
    pub(super) fn encode_into(self, output: &mut [u8]) -> usize {
        let needed = self.encoded_len();
        assert!(output.len() >= needed);
        for (index, &frame) in self.frames.iter().enumerate() {
            let offset = index * self.width.bytes();
            match self.width {
                IndexWidth::U16 => write_u16_le(&mut output[..needed], offset, frame as u16),
                IndexWidth::U32 => write_u32_le(&mut output[..needed], offset, frame),
            }
        }
        needed
    }
}

#[derive(Clone, Debug)]
pub struct KeyframeIter<'a> {
    bytes: &'a [u8],
    width: IndexWidth,
    front: usize,
    back: usize,
}

impl Iterator for KeyframeIter<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        let frame = read_frame(self.bytes, self.front, self.width)?;
        self.front += 1;
        Some(frame)
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.front = self.front.saturating_add(n).min(self.back);
        self.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.back - self.front;
        (len, Some(len))
    }
}

impl DoubleEndedIterator for KeyframeIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front >= self.back {
            return None;
        }
        self.back -= 1;
        read_frame(self.bytes, self.back, self.width)
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        self.back = self.back.saturating_sub(n).max(self.front);
        self.next_back()
    }
}

impl ExactSizeIterator for KeyframeIter<'_> {}
impl core::iter::FusedIterator for KeyframeIter<'_> {}

fn read_frame(bytes: &[u8], index: usize, width: IndexWidth) -> Option<u32> {
    let offset = index.checked_mul(width.bytes())?;
    match width {
        IndexWidth::U16 => read_u16_le(bytes, offset).map(u32::from),
        IndexWidth::U32 => read_u32_le(bytes, offset),
    }
}

fn validate(
    frames: impl IntoIterator<Item = u32>,
    sequence: FrameSequence,
) -> Result<(), KeyframeIndexError> {
    let mut frames = frames.into_iter();
    let Some(first) = frames.next() else {
        return Err(KeyframeIndexError::Empty);
    };
    if first != 0 {
        return Err(KeyframeIndexError::FirstFrameNotIndexed(first));
    }
    let mut previous = first;
    for frame in frames {
        if frame >= sequence.frame_count() {
            return Err(KeyframeIndexError::FrameOutOfBounds {
                frame,
                frame_count: sequence.frame_count(),
            });
        }
        if frame <= previous {
            return Err(KeyframeIndexError::FramesOutOfOrder {
                previous,
                next: frame,
            });
        }
        let delta_frames = frame - previous - 1;
        if delta_frames > u32::from(sequence.max_delta_frames()) {
            return Err(KeyframeIndexError::DeltaBoundExceeded {
                previous,
                next: frame,
                delta_frames,
                limit: sequence.max_delta_frames(),
            });
        }
        previous = frame;
    }
    let tail_frames = sequence.frame_count() - previous - 1;
    if tail_frames > u32::from(sequence.max_delta_frames()) {
        return Err(KeyframeIndexError::TailBoundExceeded {
            previous,
            tail_frames,
            limit: sequence.max_delta_frames(),
        });
    }
    Ok(())
}

/// Failure while reading or emitting a bounded keyframe index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum KeyframeIndexError {
    Empty,
    InvalidLength(usize),
    FirstFrameNotIndexed(u32),
    FrameOutOfBounds {
        frame: u32,
        frame_count: u32,
    },
    FramesOutOfOrder {
        previous: u32,
        next: u32,
    },
    DeltaBoundExceeded {
        previous: u32,
        next: u32,
        delta_frames: u32,
        limit: u16,
    },
    TailBoundExceeded {
        previous: u32,
        tail_frames: u32,
        limit: u16,
    },
    SizeOverflow,
}

#[cfg(test)]
#[path = "../../../tests/unit/payload/frames/keyframes.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/frames/keyframes.rs"]
mod kani_proofs;
