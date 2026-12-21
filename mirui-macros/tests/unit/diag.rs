use super::*;

#[test]
fn levenshtein_identity() {
    assert_eq!(levenshtein("abc", "abc"), 0);
}

#[test]
fn levenshtein_one_substitute() {
    assert_eq!(levenshtein("abc", "axc"), 1);
}

#[test]
fn levenshtein_insert_and_delete() {
    assert_eq!(levenshtein("kitten", "sitting"), 3);
}

#[test]
fn closest_returns_within_threshold() {
    let pool = ["text", "text_color", "bg_color"];
    assert_eq!(closest("txt", pool.iter().copied(), 2), Some("text"));
}

#[test]
fn closest_returns_none_when_too_far() {
    let pool = ["text", "bg_color"];
    assert_eq!(closest("zzzz", pool.iter().copied(), 2), None);
}

#[test]
fn closest_picks_smallest_distance() {
    // "bgcolor" → "bg_color" (1 insert) vs "color" (2 deletes)
    let pool = ["bg_color", "color", "text"];
    assert_eq!(
        closest("bgcolor", pool.iter().copied(), 2),
        Some("bg_color")
    );
}
