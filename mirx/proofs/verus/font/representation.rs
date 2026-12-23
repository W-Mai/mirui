use vstd::prelude::*;

use super::{
    FontRepresentation, FontRepresentationKind, FontRepresentationPreference,
    FontRepresentationRequest,
};

verus! {

pub open(super) spec fn spec_min_ppem(r: FontRepresentation) -> u16 {
    r.min_ppem
}

pub open(super) spec fn spec_max_ppem(r: FontRepresentation) -> u16 {
    r.max_ppem
}

pub open(super) spec fn spec_decoded_bytes(r: FontRepresentation) -> u32 {
    r.decoded_bytes
}

pub open(super) spec fn spec_valid_representation(r: FontRepresentation) -> bool {
    let kind_ok = match r.kind {
        FontRepresentationKind::Coverage { bits } => bits == 1 || bits == 2 || bits == 4 || bits == 8,
        FontRepresentationKind::SignedDistance { bits, spread } => (bits == 4 || bits == 8) && spread != 0,
        FontRepresentationKind::Application(_) => true,
    };
    let cov_fixed = match r.kind {
        FontRepresentationKind::Coverage { .. } => r.min_ppem == r.design_ppem && r.max_ppem == r.design_ppem,
        _ => true,
    };
    kind_ok
        && r.design_ppem != 0
        && r.min_ppem != 0
        && r.min_ppem <= r.max_ppem
        && r.design_ppem >= r.min_ppem
        && r.design_ppem <= r.max_ppem
        && cov_fixed
}

pub open(super) spec fn spec_selection_identity(r: FontRepresentation) -> (u8, u16, u16, u16, u16, u16) {
    let (class, detail, spread) = match r.kind {
        FontRepresentationKind::Coverage { bits } => (0u8, bits as u16, 0u16),
        FontRepresentationKind::SignedDistance { bits, spread } => (1u8, bits as u16, spread),
        FontRepresentationKind::Application(kind) => (2u8, kind, 0u16),
    };
    (class, detail, spread, r.design_ppem, r.min_ppem, r.max_ppem)
}

pub open(super) spec fn spec_distance_to_design(r: FontRepresentation, ppem: u16) -> u16 {
    if r.design_ppem >= ppem {
        sub(r.design_ppem, ppem)
    } else {
        sub(ppem, r.design_ppem)
    }
}

pub open(super) spec fn spec_distance_to_range(r: FontRepresentation, ppem: u16) -> u16 {
    if ppem < r.min_ppem {
        sub(r.min_ppem, ppem)
    } else if ppem > r.max_ppem {
        sub(ppem, r.max_ppem)
    } else {
        0u16
    }
}

pub open(super) spec fn spec_rank(
    req: FontRepresentationRequest,
    r: FontRepresentation,
    outside_range: bool,
) -> (u16, u8, u16, u32, (u8, u16, u16, u16, u16, u16)) {
    let is_auto_sdf = !outside_range
        && matches!(req.preference, FontRepresentationPreference::Auto)
        && matches!(r.kind, FontRepresentationKind::SignedDistance { .. });
    (
        if outside_range { spec_distance_to_range(r, req.ppem) } else { 0u16 },
        if is_auto_sdf { 1u8 } else { 0u8 },
        spec_distance_to_design(r, req.ppem),
        r.decoded_bytes,
        spec_selection_identity(r),
    )
}

/// `selection_identity` uniquely determines every non-`decoded_bytes` field of
/// `FontRepresentation`.
pub proof fn lemma_selection_identity_injective(a: FontRepresentation, b: FontRepresentation)
    requires
        spec_selection_identity(a) == spec_selection_identity(b),
        spec_decoded_bytes(a) == spec_decoded_bytes(b),
    ensures
        a == b,
{
    match (a.kind, b.kind) {
        (FontRepresentationKind::Coverage { bits: ba }, FontRepresentationKind::Coverage { bits: bb }) => {
            assert(ba as u16 == bb as u16);
            assert(ba == bb);
        }
        (
            FontRepresentationKind::SignedDistance { bits: ba, spread: sa },
            FontRepresentationKind::SignedDistance { bits: bb, spread: sb },
        ) => {
            assert(ba as u16 == bb as u16);
            assert(ba == bb && sa == sb);
        }
        (FontRepresentationKind::Application(ka), FontRepresentationKind::Application(kb)) => {
            assert(ka == kb);
        }
        _ => {
        }
    }
}

/// `rank` is strictly injective on ALL `FontRepresentation` values, so tie-breaking
/// defines a strict total order and selection is 100% permutation-invariant.
pub proof fn lemma_rank_injective(
    req: FontRepresentationRequest,
    outside_range: bool,
    a: FontRepresentation,
    b: FontRepresentation,
)
    requires
        spec_rank(req, a, outside_range) == spec_rank(req, b, outside_range),
    ensures
        a == b,
{
    assert(a.decoded_bytes == b.decoded_bytes);
    assert(spec_selection_identity(a) == spec_selection_identity(b));
    lemma_selection_identity_injective(a, b);
}

} // verus!
