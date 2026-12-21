use core::mem::{needs_drop, size_of};

use super::*;

#[test]
fn view_preserves_bytes_order_duplicates_and_straight_alpha() {
    let rgba = [
        0x10, 0x20, 0x30, 0x40, 0xaa, 0xbb, 0xcc, 0xdd, 0x10, 0x20, 0x30, 0x40,
    ];
    let view = ColorTableView::from_rgba_bytes(&rgba).unwrap();

    assert_eq!(view.len(), 3);
    assert!(!view.is_empty());
    assert_eq!(view.as_bytes(), rgba);
    assert_eq!(view.as_bytes().as_ptr(), rgba.as_ptr());
    assert_eq!(view.get(0), Some(Color::rgba(0x10, 0x20, 0x30, 0x40)));
    assert_eq!(view.get(1), Some(Color::rgba(0xaa, 0xbb, 0xcc, 0xdd)));
    assert_eq!(view.get(2), view.get(0));
    assert_eq!(view.get(usize::MAX), None);
    assert_eq!(view.get(3), None);

    let mut colors = view.iter();
    assert_eq!(colors.len(), 3);
    assert_eq!(colors.next(), view.get(0));
    assert_eq!(colors.next_back(), view.get(2));
    assert_eq!(colors.next(), view.get(1));
    assert_eq!(colors.next(), None);
    assert_eq!(colors.next_back(), None);
    assert_eq!(colors.next(), None);

    let mut first = view.iter();
    let mut second = first.clone();
    assert_eq!(first.next(), view.get(0));
    assert_eq!(first.nth_back(1), view.get(1));
    assert_eq!(second.nth(1), view.get(1));
    assert_eq!(second.next_back(), view.get(2));

    assert!(!needs_drop::<ColorTableView<'_>>());
    assert!(size_of::<ColorTableView<'_>>() <= 16);
    assert!(!needs_drop::<ColorTableIter<'_>>());
    assert!(size_of::<ColorTableIter<'_>>() <= 16);
}

#[test]
fn constructor_rejects_partial_colors_and_accepts_empty_tables() {
    assert_eq!(ColorTableView::from_rgba_bytes(&[1, 2, 3]), None);
    let empty = ColorTableView::from_rgba_bytes(&[]).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.iter().len(), 0);
}
