//! `style!` expansions, recorded from the native macro: each entry is an
//! input line, its expansion, and a blank line.

use miril::style_expand::expand;

#[test]
fn expansions_match_the_recorded_native_output() {
    let snapshot = include_str!("fixtures/style_expand.snap");
    let mut entries = 0;
    for entry in snapshot.split_terminator("\n\n") {
        let (input, expected) = entry.split_once('\n').expect("input and expansion");
        let tokens = input.parse().expect("input tokens");
        let actual = expand(tokens).expect("expansion").to_string();
        assert_eq!(actual, expected, "style!({input})");
        entries += 1;
    }
    assert_eq!(entries, 21);
}
