use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ops::Range;

use super::{INLINE_CAPACITY, TextBufferBackend, TextChange, TextEditError};

pub(crate) enum Storage {
    Inline([u8; INLINE_CAPACITY]),
    Owned(Vec<u8>),
    Custom(Box<dyn TextBufferBackend>),
}

impl Clone for Storage {
    fn clone(&self) -> Self {
        match self {
            Self::Inline(bytes) => Self::Inline(*bytes),
            Self::Owned(bytes) => Self::Owned(bytes.clone()),
            Self::Custom(backend) => Self::Custom(backend.clone_box()),
        }
    }
}

impl core::fmt::Debug for Storage {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Inline(bytes) => f.debug_tuple("Inline").field(bytes).finish(),
            Self::Owned(bytes) => f.debug_tuple("Owned").field(bytes).finish(),
            Self::Custom(backend) => f
                .debug_struct("Custom")
                .field("len", &backend.len())
                .field("capacity", &backend.capacity())
                .finish(),
        }
    }
}

#[inline]
pub(crate) fn count_newlines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

pub(crate) fn flat_byte_to_line(bytes: &[u8], byte: usize) -> usize {
    let clamped = byte.min(bytes.len());
    count_newlines(&bytes[..clamped])
}

pub(crate) fn flat_line_range(bytes: &[u8], line: usize) -> Option<Range<usize>> {
    let mut cur_line = 0usize;
    if line == 0 {
        let end = bytes
            .iter()
            .position(|&b| b == b'\n')
            .map_or(bytes.len(), |i| i + 1);
        return Some(0..end);
    }
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'\n' {
            cur_line += 1;
            if cur_line == line {
                let start = idx + 1;
                let rest = &bytes[start..];
                let end = rest
                    .iter()
                    .position(|&nb| nb == b'\n')
                    .map_or(bytes.len(), |rel| start + rel + 1);
                return Some(start..end);
            }
        }
    }
    None
}

impl Storage {
    #[inline]
    pub(crate) fn flat_bytes(&self, len: usize) -> Option<&[u8]> {
        match self {
            Self::Inline(bytes) => Some(&bytes[..len]),
            Self::Owned(bytes) => Some(&bytes[..len]),
            Self::Custom(_) => None,
        }
    }

    #[inline]
    pub(crate) fn flat_str(&self, len: usize) -> Option<&str> {
        self.flat_bytes(len)
            .map(|b| core::str::from_utf8(b).expect("validated text edits preserve UTF-8"))
    }

    #[inline]
    pub(crate) fn len(&self, flat_len: usize) -> usize {
        match self {
            Self::Inline(_) | Self::Owned(_) => flat_len,
            Self::Custom(backend) => backend.len(),
        }
    }

    #[inline]
    pub(crate) fn capacity(&self, flat_cap: usize) -> Option<usize> {
        match self {
            Self::Inline(_) | Self::Owned(_) => Some(flat_cap),
            Self::Custom(backend) => backend.capacity(),
        }
    }

    #[inline]
    pub(crate) fn is_char_boundary(&self, flat_len: usize, byte: usize) -> bool {
        match self {
            Self::Inline(_) | Self::Owned(_) => self
                .flat_str(flat_len)
                .is_some_and(|s| s.is_char_boundary(byte)),
            Self::Custom(backend) => backend.is_char_boundary(byte),
        }
    }

    #[inline]
    pub(crate) fn floor_char_boundary(&self, flat_len: usize, byte: usize) -> usize {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                let s = self.flat_str(flat_len).unwrap();
                let mut b = byte.min(s.len());
                while b > 0 && !s.is_char_boundary(b) {
                    b -= 1;
                }
                b
            }
            Self::Custom(backend) => backend.floor_char_boundary(byte),
        }
    }

    #[inline]
    pub(crate) fn line_count(&self, flat_len: usize) -> usize {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                count_newlines(self.flat_bytes(flat_len).unwrap()) + 1
            }
            Self::Custom(backend) => backend.line_count().max(1),
        }
    }

    #[inline]
    pub(crate) fn byte_to_line(&self, flat_len: usize, byte: usize) -> usize {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                flat_byte_to_line(self.flat_bytes(flat_len).unwrap(), byte)
            }
            Self::Custom(backend) => backend.byte_to_line(byte),
        }
    }

    #[inline]
    pub(crate) fn line_range(&self, flat_len: usize, line: usize) -> Option<Range<usize>> {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                flat_line_range(self.flat_bytes(flat_len).unwrap(), line)
            }
            Self::Custom(backend) => backend.line_range(line),
        }
    }

    #[inline]
    pub(crate) fn chunk_at(&self, flat_len: usize, byte: usize) -> &str {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                let s = self.flat_str(flat_len).unwrap();
                &s[byte.min(s.len())..]
            }
            Self::Custom(backend) => backend.chunk_at(byte),
        }
    }

    #[inline]
    pub(crate) fn chunk_before(&self, flat_len: usize, byte: usize) -> &str {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                let s = self.flat_str(flat_len).unwrap();
                &s[..byte.min(s.len())]
            }
            Self::Custom(backend) => backend.chunk_before(byte),
        }
    }

    #[inline]
    pub(crate) fn slice_contiguous(&self, flat_len: usize, range: Range<usize>) -> Option<&str> {
        match self {
            Self::Inline(_) | Self::Owned(_) => self.flat_str(flat_len).and_then(|s| s.get(range)),
            Self::Custom(backend) => backend.slice_contiguous(range),
        }
    }

    #[inline]
    pub(crate) fn is_grapheme_boundary(&self, flat_len: usize, byte: usize) -> bool {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                textflow::unicode::is_grapheme_boundary(self.flat_str(flat_len).unwrap(), byte)
            }
            Self::Custom(backend) => backend.is_grapheme_boundary(byte),
        }
    }

    #[inline]
    pub(crate) fn floor_grapheme_boundary(&self, flat_len: usize, byte: usize) -> usize {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                textflow::unicode::floor_grapheme_boundary(self.flat_str(flat_len).unwrap(), byte)
            }
            Self::Custom(backend) => backend.floor_grapheme_boundary(byte),
        }
    }

    #[inline]
    pub(crate) fn prev_grapheme_boundary(&self, flat_len: usize, byte: usize) -> Option<usize> {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                textflow::unicode::prev_grapheme_boundary(self.flat_str(flat_len).unwrap(), byte)
            }
            Self::Custom(backend) => backend.prev_grapheme_boundary(byte),
        }
    }

    #[inline]
    pub(crate) fn next_grapheme_boundary(&self, flat_len: usize, byte: usize) -> Option<usize> {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                textflow::unicode::next_grapheme_boundary(self.flat_str(flat_len).unwrap(), byte)
            }
            Self::Custom(backend) => backend.next_grapheme_boundary(byte),
        }
    }

    pub(crate) fn prepare(&mut self, capacity: usize) -> Result<(), TextEditError> {
        let maximum = (u32::MAX as usize).min(isize::MAX as usize);
        if capacity > maximum {
            return Err(TextEditError::CapacityLimit { capacity, maximum });
        }
        match self {
            Self::Inline(bytes) => {
                if capacity <= bytes.len() {
                    return Ok(());
                }
                let mut owned = Vec::new();
                owned
                    .try_reserve_exact(capacity)
                    .map_err(|_| TextEditError::ReserveFailed { capacity })?;
                owned.extend_from_slice(bytes);
                owned.resize(capacity, 0);
                *self = Self::Owned(owned);
                Ok(())
            }
            Self::Owned(bytes) => {
                if capacity <= bytes.len() {
                    return Ok(());
                }
                bytes
                    .try_reserve_exact(capacity - bytes.len())
                    .map_err(|_| TextEditError::ReserveFailed { capacity })?;
                bytes.resize(capacity, 0);
                Ok(())
            }
            Self::Custom(backend) => backend.set_capacity(capacity),
        }
    }

    pub(crate) fn flat_replacement_len(
        &self,
        len: usize,
        capacity: usize,
        range: &Range<usize>,
        text: &str,
    ) -> Result<usize, TextEditError> {
        if range.start > range.end {
            return Err(TextEditError::InvalidRange {
                start: range.start,
                end: range.end,
            });
        }
        let current = self.flat_str(len).expect("flat storage");
        for offset in [range.start, range.end] {
            if !current.is_char_boundary(offset) {
                return Err(TextEditError::InvalidBoundary { offset });
            }
        }
        let required = (len - range.len()).saturating_add(text.len());
        if required > capacity {
            return Err(TextEditError::Capacity { required, capacity });
        }
        Ok(required)
    }

    pub(crate) fn replace(
        &mut self,
        len: &mut u32,
        capacity: usize,
        range: Range<usize>,
        text: &str,
    ) -> Result<Option<TextChange>, TextEditError> {
        match self {
            Self::Inline(_) | Self::Owned(_) => {
                let current_len = *len as usize;
                let required = self.flat_replacement_len(current_len, capacity, &range, text)?;
                let current_bytes = self.flat_bytes(current_len).unwrap();
                if &current_bytes[range.clone()] == text.as_bytes() {
                    return Ok(None);
                }
                let old_line_start = flat_byte_to_line(current_bytes, range.start);
                let old_line_end =
                    old_line_start + count_newlines(&current_bytes[range.clone()]) + 1;
                let new_line_count = count_newlines(text.as_bytes()) + 1;
                let cursor = range.start + text.len();
                let buf: &mut [u8] = match self {
                    Self::Inline(b) => b,
                    Self::Owned(b) => b,
                    Self::Custom(_) => unreachable!(),
                };
                buf.copy_within(range.end..current_len, cursor);
                buf[range.start..cursor].copy_from_slice(text.as_bytes());
                *len = required as u32;
                Ok(Some(TextChange {
                    old_start: range.start,
                    old_end: range.end,
                    new_len: text.len(),
                    old_line_start,
                    old_line_end,
                    new_line_count,
                }))
            }
            Self::Custom(backend) => {
                if range.start > range.end {
                    return Err(TextEditError::InvalidRange {
                        start: range.start,
                        end: range.end,
                    });
                }
                let change = backend.replace(range, text)?;
                if change.is_some() {
                    *len = u32::try_from(backend.len()).unwrap_or(u32::MAX);
                }
                Ok(change)
            }
        }
    }
}
