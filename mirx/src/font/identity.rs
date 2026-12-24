use core::{iter::FusedIterator, slice::ChunksExact};

use crate::wire::{read_u16_le, read_u32_le};

pub(in crate::font) const CMAP_INDEX_RECORD_LEN: usize = 6;
pub(in crate::font) const GLYPH_ID_RECORD_LEN: usize = 2;

#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct GlyphId(u16);

impl GlyphId {
    pub const NOTDEF: Self = Self(0);

    pub const fn new(value: u16) -> Self {
        Self(value)
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CmapEntry {
    scalar: char,
    glyph_id: GlyphId,
}

impl CmapEntry {
    pub const fn new(scalar: char, glyph_id: GlyphId) -> Self {
        Self { scalar, glyph_id }
    }

    pub const fn scalar(self) -> char {
        self.scalar
    }

    pub const fn glyph_id(self) -> GlyphId {
        self.glyph_id
    }

    pub(in crate::font) fn encode_record(self) -> [u8; CMAP_INDEX_RECORD_LEN] {
        let mut record = [0; CMAP_INDEX_RECORD_LEN];
        record[..4].copy_from_slice(&(self.scalar as u32).to_le_bytes());
        record[4..].copy_from_slice(&self.glyph_id.get().to_le_bytes());
        record
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CmapIndex<'a> {
    bytes: &'a [u8],
}

impl<'a> CmapIndex<'a> {
    pub(in crate::font) const fn from_validated_bytes(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn open(bytes: &'a [u8]) -> Result<Self, CmapIndexError> {
        if bytes.len() % CMAP_INDEX_RECORD_LEN != 0 {
            return Err(CmapIndexError::PartialRecord {
                byte_len: bytes.len(),
            });
        }
        let mut previous = None;
        for (index, record) in bytes.chunks_exact(CMAP_INDEX_RECORD_LEN).enumerate() {
            let value = read_u32_le(record, 0).expect("complete cmap record");
            let scalar =
                char::from_u32(value).ok_or(CmapIndexError::InvalidScalar { index, value })?;
            if let Some(previous) = previous
                && scalar <= previous
            {
                return Err(CmapIndexError::NotSorted {
                    index,
                    previous,
                    current: scalar,
                });
            }
            previous = Some(scalar);
        }
        Ok(Self { bytes })
    }

    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub const fn len(self) -> usize {
        self.bytes.len() / CMAP_INDEX_RECORD_LEN
    }

    pub const fn is_empty(self) -> bool {
        self.bytes.is_empty()
    }

    pub fn get(self, index: usize) -> Option<CmapEntry> {
        let offset = index.checked_mul(CMAP_INDEX_RECORD_LEN)?;
        let record = crate::wire::slice(self.bytes, offset, CMAP_INDEX_RECORD_LEN)?;
        Some(CmapEntry {
            scalar: char::from_u32(read_u32_le(record, 0)?).expect("validated cmap scalar"),
            glyph_id: GlyphId::new(read_u16_le(record, 4)?),
        })
    }

    #[inline]
    fn scalar_raw_at(self, index: usize) -> u32 {
        let offset = index * CMAP_INDEX_RECORD_LEN;
        u32::from_le_bytes([
            self.bytes[offset],
            self.bytes[offset + 1],
            self.bytes[offset + 2],
            self.bytes[offset + 3],
        ])
    }

    #[inline]
    fn glyph_id_at(self, index: usize) -> GlyphId {
        let offset = index * CMAP_INDEX_RECORD_LEN + 4;
        GlyphId::new(u16::from_le_bytes([
            self.bytes[offset],
            self.bytes[offset + 1],
        ]))
    }

    pub fn lookup(self, scalar: char) -> Option<GlyphId> {
        let count = self.len();
        if count == 0 {
            return None;
        }
        let target = scalar as u32;
        let first = self.scalar_raw_at(0);
        if target <= first {
            return (target == first).then(|| self.glyph_id_at(0));
        }
        if count == 1 {
            return None;
        }
        let last_index = count - 1;
        let last = self.scalar_raw_at(last_index);
        if target >= last {
            return (target == last).then(|| self.glyph_id_at(last_index));
        }
        let mut start = 1;
        let mut end = last_index;
        while start < end {
            let middle = start + (end - start) / 2;
            let current = self.scalar_raw_at(middle);
            match current.cmp(&target) {
                core::cmp::Ordering::Less => start = middle + 1,
                core::cmp::Ordering::Greater => end = middle,
                core::cmp::Ordering::Equal => return Some(self.glyph_id_at(middle)),
            }
        }
        None
    }

    pub fn iter(self) -> CmapIter<'a> {
        CmapIter {
            records: self.bytes.chunks_exact(CMAP_INDEX_RECORD_LEN),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CmapIndexError {
    PartialRecord {
        byte_len: usize,
    },
    InvalidScalar {
        index: usize,
        value: u32,
    },
    NotSorted {
        index: usize,
        previous: char,
        current: char,
    },
}

#[derive(Clone, Debug)]
pub struct CmapIter<'a> {
    records: ChunksExact<'a, u8>,
}

impl Iterator for CmapIter<'_> {
    type Item = CmapEntry;

    fn next(&mut self) -> Option<Self::Item> {
        self.records.next().map(cmap_entry)
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.records.nth(n).map(cmap_entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.records.size_hint()
    }

    fn count(self) -> usize {
        self.records.len()
    }
}

impl DoubleEndedIterator for CmapIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.records.next_back().map(cmap_entry)
    }
}

impl ExactSizeIterator for CmapIter<'_> {
    fn len(&self) -> usize {
        self.records.len()
    }
}

impl FusedIterator for CmapIter<'_> {}

fn cmap_entry(record: &[u8]) -> CmapEntry {
    CmapEntry {
        scalar: char::from_u32(read_u32_le(record, 0).expect("complete cmap record"))
            .expect("validated cmap scalar"),
        glyph_id: GlyphId::new(read_u16_le(record, 4).expect("complete cmap record")),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlyphIds<'a> {
    bytes: &'a [u8],
}

impl<'a> GlyphIds<'a> {
    pub(in crate::font) const fn from_validated_bytes(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    pub fn open(bytes: &'a [u8]) -> Result<Self, GlyphIdsError> {
        if bytes.len() % GLYPH_ID_RECORD_LEN != 0 {
            return Err(GlyphIdsError::PartialRecord {
                byte_len: bytes.len(),
            });
        }
        let mut previous = None;
        for (index, record) in bytes.chunks_exact(GLYPH_ID_RECORD_LEN).enumerate() {
            let current = read_u16_le(record, 0).expect("complete glyph ID record");
            if let Some(previous) = previous
                && current <= previous
            {
                return Err(GlyphIdsError::NotSorted {
                    index,
                    previous: GlyphId::new(previous),
                    current: GlyphId::new(current),
                });
            }
            previous = Some(current);
        }
        Ok(Self { bytes })
    }

    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub const fn len(self) -> usize {
        self.bytes.len() / GLYPH_ID_RECORD_LEN
    }

    pub const fn is_empty(self) -> bool {
        self.bytes.is_empty()
    }

    pub fn get(self, ordinal: usize) -> Option<GlyphId> {
        let offset = ordinal.checked_mul(GLYPH_ID_RECORD_LEN)?;
        read_u16_le(self.bytes, offset).map(GlyphId::new)
    }

    pub fn ordinal(self, glyph_id: GlyphId) -> Result<usize, usize> {
        let mut start = 0;
        let mut end = self.len();
        while start < end {
            let middle = start + (end - start) / 2;
            match self
                .get(middle)
                .expect("validated glyph ID index")
                .cmp(&glyph_id)
            {
                core::cmp::Ordering::Less => start = middle + 1,
                core::cmp::Ordering::Greater => end = middle,
                core::cmp::Ordering::Equal => return Ok(middle),
            }
        }
        Err(start)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum GlyphIdsError {
    PartialRecord {
        byte_len: usize,
    },
    NotSorted {
        index: usize,
        previous: GlyphId,
        current: GlyphId,
    },
}

#[cfg(test)]
#[path = "../../tests/unit/font/identity.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/font/identity.rs"]
mod kani_proofs;
