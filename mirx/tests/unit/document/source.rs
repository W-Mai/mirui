use alloc::vec;

use super::*;

#[test]
fn checked_ranges_accept_boundaries_and_reject_escape() {
    let source = [10, 20, 30, 40];

    let full = SourceRange::checked(0, source.len(), source.len()).unwrap();
    assert_eq!(full.get(&source), Some(source.as_slice()));

    let middle = SourceRange::checked(1, 2, source.len()).unwrap();
    assert_eq!(middle.get(&source), Some(&source[1..3]));

    let empty_at_end = SourceRange::checked(source.len(), 0, source.len()).unwrap();
    assert_eq!(empty_at_end.get(&source), Some(&source[source.len()..]));

    assert_eq!(
        SourceRange::checked(source.len() + 1, 0, source.len()),
        None
    );
    assert_eq!(SourceRange::checked(3, 2, source.len()), None);
    assert_eq!(SourceRange::checked(usize::MAX, 1, usize::MAX), None);
}

#[test]
fn borrowed_and_owned_origins_resolve_the_same_ranges() {
    let borrowed_bytes = [1, 2, 3, 4, 5];
    let owned_bytes = vec![1, 2, 3, 4, 5];
    let range = SourceRange::checked(1, 3, borrowed_bytes.len()).unwrap();

    let borrowed = Origin::Borrowed(&borrowed_bytes);
    let owned = Origin::Owned(owned_bytes);
    assert_eq!(borrowed.resolve(range), Some(&borrowed_bytes[1..4]));
    assert_eq!(owned.resolve(range), Some(&borrowed_bytes[1..4]));
    assert_eq!(Origin::New.resolve(range), None);
}
