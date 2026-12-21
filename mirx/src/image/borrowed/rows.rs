use core::iter::FusedIterator;

use super::SurfacePlane;

/// Failure while interpreting physical plane storage as logical samples.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PlaneAccessError {
    UnsupportedFlags(u16),
}

impl<'a> SurfacePlane<'a> {
    /// Borrows one logical row, excluding byte-stride padding.
    ///
    /// The index uses this plane's geometry, including chroma subsampling.
    /// Unused low bits in the final byte are retained for sub-byte layouts.
    /// Out-of-range indices return `None`; unknown storage flags are errors.
    pub fn row(self, index: u32) -> Result<Option<&'a [u8]>, PlaneAccessError> {
        Ok(self.rows()?.nth(index as usize))
    }

    /// Iterates over logical rows without allocation or address-alignment claims.
    ///
    /// Allocation-only rows and byte-stride padding are excluded. Zero-width
    /// planes yield empty slices; zero-height planes yield no rows.
    pub fn rows(self) -> Result<PlaneRows<'a>, PlaneAccessError> {
        let flags = self.memory().flags().bits();
        if flags != 0 {
            return Err(PlaneAccessError::UnsupportedFlags(flags));
        }
        Ok(PlaneRows {
            bytes: self.bytes(),
            stride: self.memory().stride() as usize,
            row_len: self
                .geometry()
                .minimum_stride()
                .expect("validated plane geometry") as usize,
            front: 0,
            back: self.geometry().height(),
        })
    }
}

/// Exact-size, double-ended iteration over a RAW plane's logical rows.
///
/// Indexed skips, counting, and selecting the last row take constant time.
#[derive(Clone, Debug)]
pub struct PlaneRows<'a> {
    bytes: &'a [u8],
    stride: usize,
    row_len: usize,
    front: u32,
    back: u32,
}

impl<'a> PlaneRows<'a> {
    fn row_at(&self, index: u32) -> &'a [u8] {
        let start = index as usize * self.stride;
        &self.bytes[start..start + self.row_len]
    }
}

impl<'a> Iterator for PlaneRows<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        let index = self.front;
        self.front += 1;
        Some(self.row_at(index))
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.front += n as u32;
        self.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.len();
        (len, Some(len))
    }

    fn count(self) -> usize {
        self.len()
    }

    fn last(mut self) -> Option<Self::Item> {
        self.next_back()
    }
}

impl DoubleEndedIterator for PlaneRows<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        Some(self.row_at(self.back))
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.back -= n as u32;
        self.next_back()
    }
}

impl ExactSizeIterator for PlaneRows<'_> {
    fn len(&self) -> usize {
        (self.back - self.front) as usize
    }
}

impl FusedIterator for PlaneRows<'_> {}

#[cfg(test)]
#[path = "../../../tests/unit/image/borrowed/rows.rs"]
mod tests;
