use core::iter::FusedIterator;

use crate::types::Color;

/// Borrowed view over ordered straight-alpha RGBA colors.
///
/// Each color occupies four bytes in `[r, g, b, a]` order. Iteration decodes
/// colors by value without allocating or changing the color channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColorTableView<'a> {
    rgba: &'a [u8],
}

impl<'a> ColorTableView<'a> {
    /// Borrows whole RGBA entries, including an empty table. A partial entry returns `None`.
    pub fn from_rgba_bytes(rgba: &'a [u8]) -> Option<Self> {
        rgba.chunks_exact(4)
            .remainder()
            .is_empty()
            .then_some(Self { rgba })
    }

    /// Returns the number of colors in the table.
    pub const fn len(&self) -> usize {
        self.rgba.len() / 4
    }

    /// Returns whether the table contains no colors.
    pub const fn is_empty(&self) -> bool {
        self.rgba.is_empty()
    }

    /// Returns the exact ordered straight-alpha RGBA bytes.
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.rgba
    }

    /// Decodes the color at `index` without allocating.
    pub fn get(&self, index: usize) -> Option<Color> {
        let start = index.checked_mul(4)?;
        let end = start.checked_add(4)?;
        self.rgba.get(start..end).map(decode_rgba)
    }

    /// Iterates over the colors in wire order without allocating.
    pub fn iter(&self) -> ColorTableIter<'a> {
        ColorTableIter {
            remaining: self.rgba,
        }
    }
}

impl<'a> IntoIterator for ColorTableView<'a> {
    type Item = Color;
    type IntoIter = ColorTableIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over a borrowed straight-alpha RGBA color table.
#[derive(Clone, Debug)]
pub struct ColorTableIter<'a> {
    remaining: &'a [u8],
}

impl Iterator for ColorTableIter<'_> {
    type Item = Color;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining.is_empty() {
            return None;
        }
        let (rgba, remaining) = self.remaining.split_at(4);
        self.remaining = remaining;
        Some(decode_rgba(rgba))
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        let Some(offset) = n.checked_mul(4) else {
            self.remaining = &[];
            return None;
        };
        if offset >= self.remaining.len() {
            self.remaining = &[];
            return None;
        }
        self.remaining = &self.remaining[offset..];
        self.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.remaining.len() / 4;
        (len, Some(len))
    }
}

impl DoubleEndedIterator for ColorTableIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.remaining.is_empty() {
            return None;
        }
        let split = self.remaining.len() - 4;
        let (remaining, rgba) = self.remaining.split_at(split);
        self.remaining = remaining;
        Some(decode_rgba(rgba))
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.remaining = &[];
            return None;
        }
        let retained = self.remaining.len() - n * 4;
        self.remaining = &self.remaining[..retained];
        self.next_back()
    }
}

impl ExactSizeIterator for ColorTableIter<'_> {}
impl FusedIterator for ColorTableIter<'_> {}

fn decode_rgba(rgba: &[u8]) -> Color {
    debug_assert_eq!(rgba.len(), 4);
    Color::rgba(rgba[0], rgba[1], rgba[2], rgba[3])
}

#[cfg(test)]
#[path = "../../tests/unit/payload/color_table.rs"]
mod tests;
