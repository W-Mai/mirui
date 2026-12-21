use core::iter::FusedIterator;

use super::{ChunkRef, ContainerHeader, EntryIter, Reader};
use crate::{ChunkType, PrimaryHints};

/// A non-fatal MIRX container compliance issue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ComplianceFinding {
    /// Primary hints remain set even though no primary type is selected.
    StalePrimaryHints { hints: PrimaryHints },
    /// The selected primary type has no matching table entry.
    StalePrimaryType {
        chunk_type: ChunkType,
        hints: PrimaryHints,
    },
    /// A matching primary uses the legacy all-zero hint representation.
    LegacyZeroPrimaryHints { index: u16, chunk_type: ChunkType },
    /// Two non-empty payload ranges overlap in the source file.
    OverlappingPayloads {
        first_index: u16,
        second_index: u16,
        overlap_offset: u32,
        overlap_size: u32,
    },
}

impl core::fmt::Display for ComplianceFinding {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::StalePrimaryHints { hints } => write!(
                f,
                "stale primary hints ({}x{}, stride {}) set without a primary chunk type",
                hints.width(),
                hints.height(),
                hints.stride(),
            ),
            Self::StalePrimaryType { chunk_type, .. } => {
                write!(
                    f,
                    "primary chunk type {chunk_type} has no matching chunk entry"
                )
            }
            Self::LegacyZeroPrimaryHints { index, chunk_type } => write!(
                f,
                "primary chunk #{index} ({chunk_type}) uses legacy all-zero primary hints"
            ),
            Self::OverlappingPayloads {
                first_index,
                second_index,
                overlap_offset,
                overlap_size,
            } => write!(
                f,
                "chunks #{first_index} and #{second_index} overlap by {overlap_size} bytes at offset {overlap_offset}"
            ),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum PrimaryCheck {
    Skip,
    Inspect {
        chunk_type: Option<ChunkType>,
        hints: PrimaryHints,
    },
}

/// Lazy, zero-allocation iterator over non-fatal container findings.
#[derive(Clone, Debug)]
pub struct FindingIter<'a> {
    primary_pending: bool,
    primary_check: PrimaryCheck,
    primary_entries: EntryIter<'a>,
    overlap_outer: EntryIter<'a>,
    overlap_inner: EntryIter<'a>,
    overlap_first: Option<ChunkRef<'a>>,
}

impl<'a> FindingIter<'a> {
    fn new(entries: EntryIter<'a>, primary_check: PrimaryCheck) -> Self {
        let primary_entries = entries.clone();
        let mut overlap_outer = entries;
        let overlap_first = overlap_outer.next();
        let overlap_inner = overlap_outer.clone();
        Self {
            primary_pending: true,
            primary_check,
            primary_entries,
            overlap_outer,
            overlap_inner,
            overlap_first,
        }
    }

    fn next_primary(&mut self) -> Option<ComplianceFinding> {
        if !self.primary_pending {
            return None;
        }
        self.primary_pending = false;

        let PrimaryCheck::Inspect { chunk_type, hints } = self.primary_check else {
            return None;
        };
        let Some(chunk_type) = chunk_type else {
            return (!hints.is_zero()).then_some(ComplianceFinding::StalePrimaryHints { hints });
        };

        match self
            .primary_entries
            .find(|entry| entry.chunk_type() == chunk_type)
        {
            None => Some(ComplianceFinding::StalePrimaryType { chunk_type, hints }),
            Some(entry) if hints.is_zero() => Some(ComplianceFinding::LegacyZeroPrimaryHints {
                index: u16::try_from(entry.index()).expect("validated MIRX chunk count"),
                chunk_type,
            }),
            Some(_) => None,
        }
    }

    fn next_overlap(&mut self) -> Option<ComplianceFinding> {
        loop {
            let first = self.overlap_first?;
            for second in self.overlap_inner.by_ref() {
                if let Some((overlap_offset, overlap_size)) = payload_overlap(first, second) {
                    return Some(ComplianceFinding::OverlappingPayloads {
                        first_index: u16::try_from(first.index())
                            .expect("validated MIRX chunk count"),
                        second_index: u16::try_from(second.index())
                            .expect("validated MIRX chunk count"),
                        overlap_offset,
                        overlap_size,
                    });
                }
            }

            self.overlap_first = self.overlap_outer.next();
            self.overlap_inner = self.overlap_outer.clone();
        }
    }
}

impl<'a> Iterator for FindingIter<'a> {
    type Item = ComplianceFinding;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_primary().or_else(|| self.next_overlap())
    }
}

impl FusedIterator for FindingIter<'_> {}

impl<'a> Reader<'a> {
    /// Streams non-fatal container compliance issues without allocating.
    pub fn compliance_findings(&self) -> FindingIter<'a> {
        let primary_check = match self.header {
            ContainerHeader::Chunk(header) => PrimaryCheck::Inspect {
                chunk_type: ChunkType::new(header.primary_chunk_type),
                hints: self.primary_hints(),
            },
            ContainerHeader::Flat(_) => PrimaryCheck::Skip,
        };
        FindingIter::new(self.chunks(), primary_check)
    }
}

fn payload_overlap(first: ChunkRef<'_>, second: ChunkRef<'_>) -> Option<(u32, u32)> {
    let first_size = u32::try_from(first.payload().len()).expect("validated MIRX payload size");
    let second_size = u32::try_from(second.payload().len()).expect("validated MIRX payload size");
    if first_size == 0 || second_size == 0 {
        return None;
    }

    let first_end = first
        .payload_offset()
        .checked_add(first_size)
        .expect("validated MIRX payload range");
    let second_end = second
        .payload_offset()
        .checked_add(second_size)
        .expect("validated MIRX payload range");
    let overlap_offset = first.payload_offset().max(second.payload_offset());
    let overlap_end = first_end.min(second_end);
    if overlap_offset < overlap_end {
        Some((overlap_offset, overlap_end - overlap_offset))
    } else {
        None
    }
}

#[cfg(test)]
#[path = "../../tests/unit/reader/finding.rs"]
mod tests;
