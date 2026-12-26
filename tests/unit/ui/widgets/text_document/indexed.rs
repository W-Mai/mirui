use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::core::history::HistoryLimits;
use crate::ui::widgets::text_document::{TextDocument, TextEditKind};

fn collect_all(buf: &IndexedTextBuffer) -> String {
    let mut out = String::with_capacity(buf.len());
    let mut pos = 0usize;
    while pos < buf.len() {
        let chunk = buf.chunk_at(pos);
        assert!(!chunk.is_empty());
        out.push_str(chunk);
        pos += chunk.len();
    }
    out
}

#[test]
fn indexed_buffer_scales_to_ten_thousand_lines_and_matches_reference_string() {
    let mut reference = String::new();
    for i in 0..10_000 {
        reference.push_str(&format!("line {i:05}: 你好 👍🏽 fn main() {{}}\n"));
    }
    let mut buf = IndexedTextBuffer::from_text(&reference);
    buf.verify_invariants();
    assert_eq!(buf.len(), reference.len());
    assert_eq!(buf.line_count(), 10_001);
    assert_eq!(collect_all(&buf), reference);

    // Spot-check O(log N) line_range & byte_to_line parity across the whole document.
    for line in [0, 1, 17, 512, 4_999, 9_999, 10_000] {
        let range = buf.line_range(line).expect("valid line");
        let expected_line = if line == 10_000 {
            ""
        } else {
            reference.lines().nth(line).unwrap()
        };
        if line < 10_000 {
            assert_eq!(&reference[range.start..range.end - 1], expected_line);
            assert_eq!(reference.as_bytes()[range.end - 1], b'\n');
        } else {
            assert!(range.is_empty());
            assert_eq!(range.start, reference.len());
        }
        assert_eq!(buf.byte_to_line(range.start), line);
    }
    assert_eq!(buf.line_range(10_001), None);

    // Fast-path single-leaf insert + multi-leaf cross-chunk delete + large multi-line paste.
    let mid_range = buf.line_range(5_000).unwrap();
    let mid_edit = (mid_range.start + 6)..(mid_range.start + 11);
    buf.replace(mid_edit.clone(), "EDITED").unwrap();
    reference.replace_range(mid_edit, "EDITED");
    buf.verify_invariants();
    assert_eq!(collect_all(&buf), reference);

    let span_start = buf.line_range(2_000).unwrap().start;
    let span_end = buf.line_range(2_150).unwrap().end;
    let replacement = "alpha\nbeta\ngamma\n";
    let change = buf
        .replace(span_start..span_end, replacement)
        .unwrap()
        .expect("mutating edit returns change");
    reference.replace_range(span_start..span_end, replacement);
    buf.verify_invariants();
    assert_eq!(change.old_line_start, 2_000);
    assert_eq!(change.old_line_end, 2_152);
    assert_eq!(change.new_line_count, 4);
    assert_eq!(collect_all(&buf), reference);
    assert_eq!(buf.line_count(), 10_001 - 151 + 3);

    // O(1) structural clone must be completely isolated on subsequent writes.
    let cloned = buf.clone();
    buf.replace(0..4, "HEAD").unwrap();
    buf.verify_invariants();
    cloned.verify_invariants();
    assert!(collect_all(&buf).starts_with("HEAD"));
    assert!(collect_all(&cloned).starts_with("line"));
}

#[test]
fn indexed_buffer_preserves_utf8_boundaries_and_reverse_chunks() {
    let mut buf = IndexedTextBuffer::new();
    let mut reference = String::new();
    let samples = [
        "pub fn main() {\n",
        "    let emoji = \"👍🏽👨‍👩‍👧‍👦🇨🇳\";\n",
        "    let cjk = \"你好世界，代码编辑器\";\n",
        "}\n",
    ];
    for i in 0..80 {
        let s = samples[i % samples.len()];
        let at = buf.len() / 2;
        let at = buf.floor_char_boundary(at);
        buf.replace(at..at, s).unwrap();
        reference.insert_str(at, s);
        buf.verify_invariants();
    }
    assert_eq!(collect_all(&buf), reference);

    // Walk backward via chunk_before across entire multi-leaf tree.
    let mut pos = buf.len();
    let mut rev_chunks: Vec<String> = Vec::new();
    while pos > 0 {
        let chunk = buf.chunk_before(pos);
        assert!(!chunk.is_empty());
        rev_chunks.push(String::from(chunk));
        pos -= chunk.len();
    }
    rev_chunks.reverse();
    let reconstructed: String = rev_chunks.into_iter().collect();
    assert_eq!(reconstructed, reference);
}

#[test]
fn text_document_lazy_history_coalescing_batches_savepoint_and_zero_cost_default() {
    // 1. Default TextDocument::new() keeps history disabled (0 overhead for TextInput).
    let plain = TextDocument::new();
    assert!(!plain.has_history());
    assert!(plain.is_clean());
    assert!(!plain.history_summary().can_undo);

    // 2. Indexed document with history: typing burst coalesces, word transition splits,
    //    save-point stays clean across undo/redo, and batch edits undo atomically.
    let mut doc = TextDocument::indexed_from("fn main() {}");
    doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    assert!(doc.is_clean());

    // Type "foo" character by character within 500ms -> coalesces into 1 undo entry.
    doc.replace_with_history(
        11..11,
        "f",
        TextEditKind::Insert,
        vec![(11, 11)],
        vec![(12, 12)],
        Some(100),
    )
    .unwrap();
    doc.replace_with_history(
        12..12,
        "o",
        TextEditKind::Insert,
        vec![(12, 12)],
        vec![(13, 13)],
        Some(200),
    )
    .unwrap();
    doc.replace_with_history(
        13..13,
        "o",
        TextEditKind::Insert,
        vec![(13, 13)],
        vec![(14, 14)],
        Some(300),
    )
    .unwrap();
    assert_eq!(doc.history_summary().undo_len, 1);
    assert!(!doc.is_clean());
    doc.read_str(|s| assert_eq!(s, "fn main() {foo}"));

    // Save -> marks clean & seals coalescing!
    doc.mark_saved();
    assert!(doc.is_clean());

    // Typing after save starts a distinct entry even within 50ms.
    doc.replace_with_history(
        14..14,
        "()",
        TextEditKind::Insert,
        vec![(14, 14)],
        vec![(16, 16)],
        Some(350),
    )
    .unwrap();
    assert_eq!(doc.history_summary().undo_len, 2);
    assert!(!doc.is_clean());

    // Undo once returns to saved "fn main() {foo}" with restored cursor (14, 14) and is_clean == true!
    let mut restored = Vec::new();
    doc.undo_into(&mut restored).unwrap();
    assert_eq!(restored, vec![(14, 14)]);
    assert!(doc.is_clean());
    doc.read_str(|s| assert_eq!(s, "fn main() {foo}"));

    // Redo restores "fn main() {foo()}" and cursor (16, 16).
    doc.redo_into(&mut restored).unwrap();
    assert_eq!(restored, vec![(16, 16)]);
    assert!(!doc.is_clean());
    doc.read_str(|s| assert_eq!(s, "fn main() {foo()}"));

    // Atomic multi-cursor batch edit (applied in reverse offset order).
    doc.apply_batch(
        &[(14..16, "[]"), (3..7, "demo")],
        vec![(3, 7), (14, 16)],
        vec![(7, 7), (16, 16)],
        Some(900),
    )
    .unwrap();
    doc.read_str(|s| assert_eq!(s, "fn demo() {foo[]}"));
    doc.undo_into(&mut restored).unwrap();
    assert_eq!(restored, vec![(3, 7), (14, 16)]);
    doc.read_str(|s| assert_eq!(s, "fn main() {foo()}"));
}

#[test]
fn indexed_buffer_invalid_boundary_and_unary_root_unwrap() {
    let mut buf = IndexedTextBuffer::from_text("hello world");
    // Out-of-bounds range.end must report range.end, not range.start.
    assert_eq!(
        buf.replace(0..999, "x"),
        Err(TextEditError::InvalidBoundary { offset: 999 })
    );
    // CoW shared clone + failed replace must leave both clones intact.
    let shared = buf.clone();
    assert!(buf.replace(0..999, "x").is_err());
    assert_eq!(collect_all(&buf), "hello world");
    assert_eq!(collect_all(&shared), "hello world");

    // Build a multi-leaf tree then delete most of it to verify unary-root unwrapping.
    let big = "abcdefghij\n".repeat(400);
    let mut tree = IndexedTextBuffer::from_text(&big);
    tree.verify_invariants();
    let keep = 20;
    tree.replace(keep..tree.len(), "").unwrap();
    tree.verify_invariants();
    assert_eq!(collect_all(&tree), &big[..keep]);
}

#[test]
fn text_document_atomic_rollback_on_batch_and_undo_capacity_failure() {
    let mut doc = TextDocument::indexed_from("aa bb cc");
    doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    doc.set_capacity(12).unwrap();

    // Multi-patch batch whose second patch exceeds capacity (12B) must roll back patch 1 cleanly.
    let rev_before = doc.revision();
    let err = doc.apply_batch(
        &[(6..8, "DDDD"), (0..2, "EEEEEEE")],
        vec![(0, 2), (6, 8)],
        vec![(7, 7), (15, 15)],
        None,
    );
    assert!(matches!(err, Err(TextEditError::Capacity { .. })));
    assert_eq!(doc.revision(), rev_before);
    doc.read_str(|s| assert_eq!(s, "aa bb cc"));
    assert_eq!(doc.history_summary().undo_len, 0);

    // Apply a shrinking 2-patch batch, tighten capacity, then attempt undo_into -> must roll back!
    doc.apply_batch(
        &[(6..8, "x"), (0..2, "y")],
        vec![(0, 2), (6, 8)],
        vec![(1, 1), (5, 5)],
        None,
    )
    .unwrap();
    doc.read_str(|s| assert_eq!(s, "y bb x"));
    doc.set_capacity(7).unwrap(); // 6 bytes now; restoring patch 1 brings it to 7, patch 2 needs 8!
    let rev_shrunk = doc.revision();
    let mut restored = Vec::new();
    let undo_err = doc.undo_into(&mut restored);
    assert!(matches!(undo_err, Err(TextEditError::Capacity { .. })));
    assert_eq!(doc.revision(), rev_shrunk);
    doc.read_str(|s| assert_eq!(s, "y bb x"));
    assert_eq!(doc.history_summary().undo_len, 1);
}
