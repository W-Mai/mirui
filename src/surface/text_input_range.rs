use core::ops::Range;

pub(super) fn utf8_selection(text: &str, range: Range<usize>, utf16: bool) -> Option<Range<usize>> {
    let mut units = 0;
    let mut first = None;
    for (byte, character) in text.char_indices() {
        if units == range.start {
            first = Some(byte);
        }
        if units == range.end {
            return Some(first?..byte);
        }
        units += if utf16 { character.len_utf16() } else { 1 };
    }
    if units == range.start {
        first = Some(text.len());
    }
    (units == range.end)
        .then(|| first.map(|first| first..text.len()))
        .flatten()
}

#[cfg(test)]
#[path = "../../tests/unit/surface/text_input_range.rs"]
mod tests;
