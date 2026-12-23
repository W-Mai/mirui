use super::{
    FontRepresentation, FontRepresentationFallback, FontRepresentationKind,
    FontRepresentationPreference, FontRepresentationRequest, FontRepresentations,
};

fn any_representation() -> FontRepresentation {
    let kind_tag: u8 = kani::any();
    kani::assume(kind_tag < 3);
    let kind = match kind_tag {
        0 => FontRepresentationKind::Coverage { bits: 8 },
        1 => FontRepresentationKind::SignedDistance { bits: 8, spread: 4 },
        _ => FontRepresentationKind::Application(1),
    };
    let design_ppem: u16 = kani::any();
    let min_ppem: u16 = kani::any();
    let max_ppem: u16 = kani::any();
    kani::assume(design_ppem <= 64 && min_ppem <= 64 && max_ppem <= 64);
    let decoded_bytes: u32 = kani::any();
    let Ok(rep) = FontRepresentation::new(kind, design_ppem, min_ppem, max_ppem, decoded_bytes)
    else {
        kani::assume(false);
        unreachable!()
    };
    rep
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_font_representation_select_permutation_invariant() {
    let a = any_representation();
    let b = any_representation();
    let pair_ab = [a, b];
    let Ok(ab) = FontRepresentations::new(&pair_ab) else {
        return;
    };
    let pair_ba = [b, a];
    let ba = FontRepresentations::new(&pair_ba).unwrap();

    let pref = if kani::any() {
        FontRepresentationPreference::Auto
    } else {
        FontRepresentationPreference::SignedDistance
    };
    let fallback = if kani::any() {
        FontRepresentationFallback::Reject
    } else {
        FontRepresentationFallback::Nearest
    };
    let ppem: u16 = kani::any();
    kani::assume(ppem <= 64);
    let req = FontRepresentationRequest::new(ppem)
        .with_preference(pref)
        .with_fallback(fallback);

    let r1 = ab.select(req);
    let r2 = ba.select(req);
    assert_eq!(r1.is_ok(), r2.is_ok());
    if let (Ok(m1), Ok(m2)) = (r1, r2) {
        assert_eq!(m1.representation(), m2.representation());
        assert_eq!(m1.used_fallback(), m2.used_fallback());
    }
}
