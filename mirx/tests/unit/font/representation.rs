use super::*;

#[test]
fn selected_metadata_outlives_native_storage() {
    let selected = {
        let records = [FontRepresentation::coverage(4, 16, 512).unwrap()];
        FontRepresentations::new(&records)
            .unwrap()
            .select(FontRepresentationRequest::new(16))
            .unwrap()
    };
    assert_eq!(selected.index(), 0);
    assert_eq!(
        selected.representation(),
        FontRepresentation::coverage(4, 16, 512).unwrap()
    );
    assert!(!selected.used_fallback());
}

#[test]
fn record_access_selection_has_two_pass_bound_and_identical_policy() {
    use core::cell::Cell;
    let records = [
        FontRepresentation::coverage(4, 16, 512).unwrap(),
        FontRepresentation::signed_distance(8, 4, 24, 17, 48, 1024).unwrap(),
        FontRepresentation::signed_distance(8, 8, 64, 49, 128, 2048).unwrap(),
        FontRepresentation::application(42, 32, 1, 128, 512).unwrap(),
    ];
    let native = FontRepresentations::new(&records).unwrap();
    for size in [0, 1, 16, 17, 24, 48, 49, 64, 128, 129, u16::MAX] {
        for preference in [
            FontRepresentationPreference::Auto,
            FontRepresentationPreference::Coverage,
            FontRepresentationPreference::SignedDistance,
            FontRepresentationPreference::Application(42),
        ] {
            for fallback in [
                FontRepresentationFallback::Reject,
                FontRepresentationFallback::Nearest,
            ] {
                let request = FontRepresentationRequest::new(size)
                    .with_preference(preference)
                    .with_fallback(fallback);
                let calls = Cell::new(0);
                let selected = request.select_by(records.len(), |index| {
                    calls.set(calls.get() + 1);
                    let value = records[index];
                    FontRepresentation::new(
                        value.kind(),
                        value.design_ppem(),
                        value.min_ppem(),
                        value.max_ppem(),
                        value.decoded_bytes(),
                    )
                    .unwrap()
                });
                assert_eq!(selected, native.select(request));
                assert!(calls.get() <= records.len() * 2);
                if size == 0 {
                    assert_eq!(calls.get(), 0);
                }
            }
        }
    }
}

fn coverage(bits: u8, ppem: u16, bytes: u32) -> FontRepresentation {
    FontRepresentation::coverage(bits, ppem, bytes).unwrap()
}

fn sdf(bits: u8, spread: u16, design: u16, min: u16, max: u16, bytes: u32) -> FontRepresentation {
    FontRepresentation::signed_distance(bits, spread, design, min, max, bytes).unwrap()
}

#[test]
fn constructors_enforce_kind_specific_contracts() {
    assert_eq!(
        FontRepresentation::coverage(3, 12, 64),
        Err(FontRepresentationError::InvalidBits {
            kind: FontRepresentationKind::Coverage { bits: 3 },
            bits: 3,
        })
    );
    assert_eq!(
        FontRepresentation::signed_distance(8, 0, 24, 17, 48, 256),
        Err(FontRepresentationError::InvalidSpread)
    );
    assert_eq!(
        FontRepresentation::signed_distance(8, 4, 16, 17, 48, 256),
        Err(FontRepresentationError::DesignOutsideSizeRange {
            design_ppem: 16,
            min_ppem: 17,
            max_ppem: 48,
        })
    );
    assert_eq!(
        FontRepresentation::new(FontRepresentationKind::Coverage { bits: 4 }, 16, 12, 16, 64,),
        Err(FontRepresentationError::CoverageMustBeFixedSize {
            design_ppem: 16,
            min_ppem: 12,
            max_ppem: 16,
        })
    );
}

#[test]
fn auto_uses_exact_coverage_then_sdf_ranges() {
    let records = [
        coverage(4, 12, 144),
        coverage(4, 16, 256),
        sdf(8, 4, 24, 17, 48, 576),
        sdf(8, 8, 64, 49, 128, 4096),
    ];
    let representations = FontRepresentations::new(&records).unwrap();

    assert_eq!(
        representations
            .select(FontRepresentationRequest::new(16))
            .unwrap()
            .index(),
        1
    );
    assert_eq!(
        representations
            .select(FontRepresentationRequest::new(40))
            .unwrap()
            .index(),
        2
    );
    assert_eq!(
        representations
            .select(FontRepresentationRequest::new(72))
            .unwrap()
            .index(),
        3
    );
}

#[test]
fn auto_exact_coverage_precedes_an_exact_sdf_design_size() {
    let exact_sdf = sdf(4, 4, 16, 12, 32, 64);
    let exact_coverage = coverage(8, 16, 256);
    let records = [exact_sdf, exact_coverage];
    let selected = FontRepresentations::new(&records)
        .unwrap()
        .select(FontRepresentationRequest::new(16))
        .unwrap();
    assert_eq!(selected.representation(), exact_coverage);
}

#[test]
fn selection_is_independent_of_record_order() {
    let a = sdf(8, 4, 24, 17, 64, 900);
    let b = sdf(8, 4, 48, 32, 96, 500);
    let first = [a, b];
    let second = [b, a];
    let request = FontRepresentationRequest::new(40);

    let selected_a = FontRepresentations::new(&first)
        .unwrap()
        .select(request)
        .unwrap()
        .representation();
    let selected_b = FontRepresentations::new(&second)
        .unwrap()
        .select(request)
        .unwrap()
        .representation();
    assert_eq!(selected_a, selected_b);
    assert_eq!(selected_a, b);
}

#[test]
fn overlapping_ranges_use_cost_after_design_distance() {
    let expensive = sdf(8, 4, 24, 17, 48, 900);
    let compact = sdf(4, 4, 24, 17, 48, 400);
    let records = [expensive, compact];
    let selected = FontRepresentations::new(&records)
        .unwrap()
        .select(FontRepresentationRequest::new(30))
        .unwrap();
    assert_eq!(selected.representation(), compact);
}

#[test]
fn explicit_kind_never_crosses_to_another_kind() {
    let records = [coverage(4, 16, 256), sdf(8, 4, 24, 17, 48, 576)];
    let representations = FontRepresentations::new(&records).unwrap();
    let coverage_request =
        FontRepresentationRequest::new(24).with_preference(FontRepresentationPreference::Coverage);
    assert_eq!(
        representations.select(coverage_request),
        Err(FontSelectionError::NoMatch)
    );
    let nearest = coverage_request.with_fallback(FontRepresentationFallback::Nearest);
    let selected = representations.select(nearest).unwrap();
    assert_eq!(selected.index(), 0);
    assert!(selected.used_fallback());
}

#[test]
fn auto_rejects_or_marks_out_of_contract_fallback() {
    let records = [sdf(8, 4, 24, 17, 48, 576)];
    let representations = FontRepresentations::new(&records).unwrap();
    assert_eq!(
        representations.select(FontRepresentationRequest::new(96)),
        Err(FontSelectionError::NoMatch)
    );

    let selected = representations
        .select(
            FontRepresentationRequest::new(96).with_fallback(FontRepresentationFallback::Nearest),
        )
        .unwrap();
    assert_eq!(selected.index(), 0);
    assert!(selected.used_fallback());
}

#[test]
fn auto_nearest_can_fall_back_to_a_fixed_coverage_size() {
    let records = [coverage(4, 12, 144), coverage(4, 16, 256)];
    let selected = FontRepresentations::new(&records)
        .unwrap()
        .select(
            FontRepresentationRequest::new(15).with_fallback(FontRepresentationFallback::Nearest),
        )
        .unwrap();
    assert_eq!(selected.index(), 1);
    assert!(selected.used_fallback());
}

#[test]
fn collection_rejects_duplicate_selection_contracts() {
    let records = [sdf(8, 4, 24, 17, 48, 576), sdf(8, 4, 24, 17, 48, 512)];
    assert!(matches!(
        FontRepresentations::new(&records),
        Err(FontSelectionError::DuplicateRepresentation {
            first: 0,
            duplicate: 1,
        })
    ));
}

#[test]
fn zero_request_is_rejected() {
    let records = [coverage(4, 16, 256)];
    assert_eq!(
        FontRepresentations::new(&records)
            .unwrap()
            .select(FontRepresentationRequest::new(0)),
        Err(FontSelectionError::InvalidRequestSize)
    );
}
