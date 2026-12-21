use super::*;
use quote::quote;

#[test]
fn shorthands_normalize_into_distinct_builtin_slots() {
    let expression = syn::parse2(quote!((
        translate = A,
        scale = B,
        gap = C,
        frame = D,
        rotate = E
    )))
    .unwrap();
    let transitions = parse_transitions(&expression, false).unwrap();
    assert_eq!(
        transitions[0].slots,
        [AnimSlot::TranslateX, AnimSlot::TranslateY]
    );
    assert_eq!(transitions[1].slots, [AnimSlot::ScaleX, AnimSlot::ScaleY]);
    assert_eq!(
        transitions[2].slots,
        [AnimSlot::RowGap, AnimSlot::ColumnGap]
    );
    assert_eq!(transitions[3].slots, [AnimSlot::Width, AnimSlot::Height]);
    assert_eq!(transitions[4].slots, [AnimSlot::RotateDeg]);

    let expression = syn::parse2(quote!((scale = A, scale_x = B))).unwrap();
    assert!(parse_transitions(&expression, false).is_err());
    let expression = syn::parse2(quote!((yaw = A))).unwrap();
    assert!(parse_transitions(&expression, false).is_err());
    assert!(
        parse_transitions(&expression, true).unwrap()[0]
            .slots
            .is_empty()
    );
}
