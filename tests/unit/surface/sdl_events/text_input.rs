use super::*;

#[test]
fn native_ranges_convert_to_utf8_without_splitting_characters() {
    assert_eq!(selection("a🙂你z", 1, 2, true), Some(1..5));
    assert_eq!(selection("a🙂你z", 1, 2, false), Some(1..8));
    assert_eq!(selection("a🙂你z", 2, 0, true), None);
    assert_eq!(selection("a🙂你z", 5, 0, true), Some(9..9));
    assert_eq!(selection("a🙂你z", 4, 0, false), Some(9..9));
    assert_eq!(selection("", 0, 0, false), Some(0..0));
    assert_eq!(selection("ni", -1, 0, false), None);
    assert_eq!(selection("ni", 0, 3, false), None);
}
