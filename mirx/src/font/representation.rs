#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

type RepresentationIdentity = (u8, u16, u16, u16, u16, u16);
type SelectionRank = (u16, u8, u16, u32, RepresentationIdentity);

/// Raster semantics carried by one representation of a font face.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[non_exhaustive]
pub enum FontRepresentationKind {
    /// Fixed-size grayscale coverage samples.
    Coverage { bits: u8 },
    /// Scalable signed-distance samples generated with the declared spread.
    SignedDistance { bits: u8, spread: u16 },
    /// Application-defined glyph sample semantics.
    Application(u16),
}

/// Failure while constructing or validating a font representation.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FontRepresentationError {
    InvalidBits {
        kind: FontRepresentationKind,
        bits: u8,
    },
    InvalidSpread,
    InvalidDesignPpem,
    InvalidSizeRange {
        min_ppem: u16,
        max_ppem: u16,
    },
    DesignOutsideSizeRange {
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
    },
    CoverageMustBeFixedSize {
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
    },
}

/// Size and sample contract for one raster representation of a font face.
///
/// `decoded_bytes` participates only in deterministic selection between
/// overlapping representations. It describes the decoded glyph surface group,
/// not the size of this metadata record.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FontRepresentation {
    kind: FontRepresentationKind,
    design_ppem: u16,
    min_ppem: u16,
    max_ppem: u16,
    decoded_bytes: u32,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl FontRepresentation {
    /// Creates a fixed-size grayscale coverage representation.
    pub const fn coverage(
        bits: u8,
        ppem: u16,
        decoded_bytes: u32,
    ) -> Result<Self, FontRepresentationError> {
        Self::new(
            FontRepresentationKind::Coverage { bits },
            ppem,
            ppem,
            ppem,
            decoded_bytes,
        )
    }

    /// Creates a signed-distance representation with an inclusive size range.
    pub const fn signed_distance(
        bits: u8,
        spread: u16,
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
        decoded_bytes: u32,
    ) -> Result<Self, FontRepresentationError> {
        Self::new(
            FontRepresentationKind::SignedDistance { bits, spread },
            design_ppem,
            min_ppem,
            max_ppem,
            decoded_bytes,
        )
    }

    /// Creates an application-defined representation.
    pub const fn application(
        kind: u16,
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
        decoded_bytes: u32,
    ) -> Result<Self, FontRepresentationError> {
        Self::new(
            FontRepresentationKind::Application(kind),
            design_ppem,
            min_ppem,
            max_ppem,
            decoded_bytes,
        )
    }

    /// Creates and validates one representation contract.
    pub const fn new(
        kind: FontRepresentationKind,
        design_ppem: u16,
        min_ppem: u16,
        max_ppem: u16,
        decoded_bytes: u32,
    ) -> Result<Self, FontRepresentationError> {
        let representation = Self {
            kind,
            design_ppem,
            min_ppem,
            max_ppem,
            decoded_bytes,
        };
        match representation.validate() {
            Ok(()) => Ok(representation),
            Err(error) => Err(error),
        }
    }

    /// Validates the kind-specific size and sample invariants.
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret.is_ok() <==> verus_proofs::spec_valid_representation(self),
    ))]
    pub const fn validate(self) -> Result<(), FontRepresentationError> {
        match self.kind {
            FontRepresentationKind::Coverage { bits } => {
                if !matches!(bits, 1 | 2 | 4 | 8) {
                    return Err(FontRepresentationError::InvalidBits {
                        kind: self.kind,
                        bits,
                    });
                }
            }
            FontRepresentationKind::SignedDistance { bits, spread } => {
                if !matches!(bits, 4 | 8) {
                    return Err(FontRepresentationError::InvalidBits {
                        kind: self.kind,
                        bits,
                    });
                }
                if spread == 0 {
                    return Err(FontRepresentationError::InvalidSpread);
                }
            }
            FontRepresentationKind::Application(_) => {}
        }

        if self.design_ppem == 0 {
            return Err(FontRepresentationError::InvalidDesignPpem);
        }
        if self.min_ppem == 0 || self.min_ppem > self.max_ppem {
            return Err(FontRepresentationError::InvalidSizeRange {
                min_ppem: self.min_ppem,
                max_ppem: self.max_ppem,
            });
        }
        if self.design_ppem < self.min_ppem || self.design_ppem > self.max_ppem {
            return Err(FontRepresentationError::DesignOutsideSizeRange {
                design_ppem: self.design_ppem,
                min_ppem: self.min_ppem,
                max_ppem: self.max_ppem,
            });
        }
        if matches!(self.kind, FontRepresentationKind::Coverage { .. })
            && (self.min_ppem != self.design_ppem || self.max_ppem != self.design_ppem)
        {
            return Err(FontRepresentationError::CoverageMustBeFixedSize {
                design_ppem: self.design_ppem,
                min_ppem: self.min_ppem,
                max_ppem: self.max_ppem,
            });
        }
        Ok(())
    }

    pub const fn kind(self) -> FontRepresentationKind {
        self.kind
    }

    pub const fn design_ppem(self) -> u16 {
        self.design_ppem
    }

    pub const fn min_ppem(self) -> u16 {
        self.min_ppem
    }

    pub const fn max_ppem(self) -> u16 {
        self.max_ppem
    }

    pub const fn decoded_bytes(self) -> u32 {
        self.decoded_bytes
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == (ppem >= verus_proofs::spec_min_ppem(self) && ppem <= verus_proofs::spec_max_ppem(self)),
    ))]
    pub const fn supports(self, ppem: u16) -> bool {
        ppem >= self.min_ppem && ppem <= self.max_ppem
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == verus_proofs::spec_selection_identity(self),
    ))]
    const fn selection_identity(self) -> RepresentationIdentity {
        let (class, detail, spread) = match self.kind {
            FontRepresentationKind::Coverage { bits } => (0, bits as u16, 0),
            FontRepresentationKind::SignedDistance { bits, spread } => (1, bits as u16, spread),
            FontRepresentationKind::Application(kind) => (2, kind, 0),
        };
        (
            class,
            detail,
            spread,
            self.design_ppem,
            self.min_ppem,
            self.max_ppem,
        )
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret as int == if self.design_ppem >= ppem {
                    (self.design_ppem as int) - (ppem as int)
                } else {
                    (ppem as int) - (self.design_ppem as int)
                },
    ))]
    #[allow(clippy::manual_abs_diff)]
    fn distance_to_design(self, ppem: u16) -> u16 {
        if self.design_ppem >= ppem {
            self.design_ppem - ppem
        } else {
            ppem - self.design_ppem
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                self.min_ppem <= self.max_ppem,
            ensures
                (ret == 0) <==> (ppem >= self.min_ppem && ppem <= self.max_ppem),
                ppem < self.min_ppem ==> ret as int == (self.min_ppem as int) - (ppem as int),
                ppem > self.max_ppem ==> ret as int == (ppem as int) - (self.max_ppem as int),
    ))]
    #[allow(clippy::implicit_saturating_sub)]
    fn distance_to_range(self, ppem: u16) -> u16 {
        if ppem < self.min_ppem {
            self.min_ppem - ppem
        } else if ppem > self.max_ppem {
            ppem - self.max_ppem
        } else {
            0
        }
    }
}

/// Representation kinds considered by a size request.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum FontRepresentationPreference {
    #[default]
    Auto,
    Coverage,
    SignedDistance,
    Application(u16),
}

/// Behavior when no representation covers the requested size.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum FontRepresentationFallback {
    #[default]
    Reject,
    Nearest,
}

/// Selection policy for one requested font size.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontRepresentationRequest {
    ppem: u16,
    preference: FontRepresentationPreference,
    fallback: FontRepresentationFallback,
}

impl FontRepresentationRequest {
    pub const fn new(ppem: u16) -> Self {
        Self {
            ppem,
            preference: FontRepresentationPreference::Auto,
            fallback: FontRepresentationFallback::Reject,
        }
    }

    pub const fn with_preference(mut self, preference: FontRepresentationPreference) -> Self {
        self.preference = preference;
        self
    }

    pub const fn with_fallback(mut self, fallback: FontRepresentationFallback) -> Self {
        self.fallback = fallback;
        self
    }

    pub const fn ppem(self) -> u16 {
        self.ppem
    }

    pub const fn preference(self) -> FontRepresentationPreference {
        self.preference
    }

    pub const fn fallback(self) -> FontRepresentationFallback {
        self.fallback
    }
}

/// Failure while validating or selecting from a representation collection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FontSelectionError {
    Empty,
    InvalidRequestSize,
    InvalidRepresentation {
        index: usize,
        error: FontRepresentationError,
    },
    DuplicateRepresentation {
        first: usize,
        duplicate: usize,
    },
    NoMatch,
}

/// Result of deterministic selection, independent of record storage lifetimes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FontRepresentationMatch {
    index: usize,
    representation: FontRepresentation,
    used_fallback: bool,
}

impl FontRepresentationMatch {
    pub const fn index(self) -> usize {
        self.index
    }

    pub const fn representation(self) -> FontRepresentation {
        self.representation
    }

    pub const fn used_fallback(self) -> bool {
        self.used_fallback
    }
}

/// Validated, allocation-free view over a font face's representations.
#[derive(Clone, Copy, Debug)]
pub struct FontRepresentations<'a> {
    records: &'a [FontRepresentation],
}

impl<'a> FontRepresentations<'a> {
    pub fn new(records: &'a [FontRepresentation]) -> Result<Self, FontSelectionError> {
        Self::validate_by(records.len(), |index| records[index])?;
        Ok(Self { records })
    }

    pub(crate) fn validate_by(
        count: usize,
        record: impl Fn(usize) -> FontRepresentation,
    ) -> Result<(), FontSelectionError> {
        if count == 0 {
            return Err(FontSelectionError::Empty);
        }
        for index in 0..count {
            let representation = record(index);
            representation
                .validate()
                .map_err(|error| FontSelectionError::InvalidRepresentation { index, error })?;
            for first in 0..index {
                let earlier = record(first);
                if earlier.selection_identity() == representation.selection_identity() {
                    return Err(FontSelectionError::DuplicateRepresentation {
                        first,
                        duplicate: index,
                    });
                }
            }
        }
        Ok(())
    }

    pub const fn as_slice(self) -> &'a [FontRepresentation] {
        self.records
    }

    pub const fn len(self) -> usize {
        self.records.len()
    }

    pub const fn is_empty(self) -> bool {
        self.records.is_empty()
    }

    pub fn select(
        self,
        request: FontRepresentationRequest,
    ) -> Result<FontRepresentationMatch, FontSelectionError> {
        request.select_by(self.len(), |index| self.records[index])
    }
}

impl FontRepresentationRequest {
    pub(crate) fn select_by(
        self,
        count: usize,
        record: impl Fn(usize) -> FontRepresentation,
    ) -> Result<FontRepresentationMatch, FontSelectionError> {
        if self.ppem == 0 {
            return Err(FontSelectionError::InvalidRequestSize);
        }

        let covered = self.best_match_by(count, &record, false);
        if let Some((index, representation)) = covered {
            return Ok(FontRepresentationMatch {
                index,
                representation,
                used_fallback: false,
            });
        }
        if self.fallback == FontRepresentationFallback::Nearest {
            if let Some((index, representation)) = self.best_match_by(count, &record, true) {
                return Ok(FontRepresentationMatch {
                    index,
                    representation,
                    used_fallback: true,
                });
            }
        }
        Err(FontSelectionError::NoMatch)
    }

    fn best_match_by(
        self,
        count: usize,
        record: &impl Fn(usize) -> FontRepresentation,
        allow_outside_range: bool,
    ) -> Option<(usize, FontRepresentation)> {
        (0..count)
            .map(|index| (index, record(index)))
            .filter(|(_, representation)| self.accepts(*representation, allow_outside_range))
            .filter(|(_, representation)| allow_outside_range || representation.supports(self.ppem))
            .min_by_key(|(_, representation)| self.rank(*representation, allow_outside_range))
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl FontRepresentationRequest {
    fn accepts(self, representation: FontRepresentation, allow_outside_range: bool) -> bool {
        match (self.preference, representation.kind) {
            (FontRepresentationPreference::Auto, FontRepresentationKind::Coverage { .. }) => {
                allow_outside_range || representation.design_ppem == self.ppem
            }
            (FontRepresentationPreference::Auto, FontRepresentationKind::SignedDistance { .. }) => {
                true
            }
            (FontRepresentationPreference::Auto, FontRepresentationKind::Application(_)) => false,
            (FontRepresentationPreference::Coverage, FontRepresentationKind::Coverage { .. }) => {
                true
            }
            (
                FontRepresentationPreference::SignedDistance,
                FontRepresentationKind::SignedDistance { .. },
            ) => true,
            (
                FontRepresentationPreference::Application(expected),
                FontRepresentationKind::Application(actual),
            ) => expected == actual,
            _ => false,
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                representation.min_ppem <= representation.max_ppem,
            ensures
                ret == verus_proofs::spec_rank(self, representation, outside_range),
    ))]
    fn rank(self, representation: FontRepresentation, outside_range: bool) -> SelectionRank {
        let is_auto_sdf = !outside_range
            && matches!(self.preference, FontRepresentationPreference::Auto)
            && matches!(
                representation.kind,
                FontRepresentationKind::SignedDistance { .. }
            );
        (
            if outside_range {
                representation.distance_to_range(self.ppem)
            } else {
                0
            },
            if is_auto_sdf { 1 } else { 0 },
            representation.distance_to_design(self.ppem),
            representation.decoded_bytes,
            representation.selection_identity(),
        )
    }
}

#[cfg(test)]
#[path = "../../tests/unit/font/representation.rs"]
mod tests;

#[cfg(verus_keep_ghost)]
#[path = "../../proofs/verus/font/representation.rs"]
mod verus_proofs;

#[cfg(kani)]
#[path = "../../proofs/kani/font/representation.rs"]
mod kani_proofs;
