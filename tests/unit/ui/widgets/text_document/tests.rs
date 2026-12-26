use super::*;
use crate::app::App;
use crate::core::reactive::{Computed, with_world_scope};
use crate::test_support::tracked_allocations;

#[test]
fn range_edits_validate_before_mutation_and_publish_only_content_changes() {
    let mut document = TextDocument::new();
    document.set_text("A中🙂Z").unwrap();
    let before = document.clone();
    for range in [0..2, 2..8, 1..10, Range { start: 8, end: 1 }] {
        assert!(document.replace(range, "x").is_err());
        assert_eq!(document.len, before.len);
        document.read(|after| before.read(|prev| assert_eq!(after, prev)));
        assert_eq!(document.revision(), before.revision());
    }
    document.replace(1..8, "中🙂").unwrap();
    assert_eq!(document.revision(), 1);
    document.replace(1..8, "é").unwrap();
    document.read(|text| assert_eq!(text, "AéZ"));
    assert_eq!(document.revision(), 2);
    document.replace(1..3, "").unwrap();
    document.read(|text| assert_eq!(text, "AZ"));
}

#[test]
fn document_does_not_impose_an_editor_line_policy() {
    let mut document = TextDocument::new();
    document.set_text("first\nsecond\tcolumn").unwrap();
    document.read(|text| assert_eq!(text, "first\nsecond\tcolumn"));
}

#[test]
fn capacity_and_revision_failures_preserve_document_state() {
    let mut document = TextDocument::new();
    document.set_text("中").unwrap();
    for capacity in [0, 2, usize::MAX] {
        assert!(document.set_capacity(capacity).is_err());
        assert_eq!(document.capacity(), Some(INLINE_CAPACITY));
        assert_eq!(document.revision(), 1);
        document.read(|text| assert_eq!(text, "中"));
    }
    document.set_capacity(3).unwrap();
    assert_eq!(document.revision(), 1);
    assert!(document.replace(3..3, "a").is_err());
    document.revision = u64::MAX;
    assert_eq!(
        document.set_text("a"),
        Err(TextEditError::RevisionExhausted)
    );
    assert_eq!(document.set_text("中"), Ok(()));
    document.read(|text| assert_eq!(text, "中"));
}

#[test]
fn prepared_document_edits_and_capacity_reuse_do_not_allocate() {
    let mut document = TextDocument::new();
    document.set_capacity(512).unwrap();
    let text = "中".repeat(100);
    assert_eq!(
        tracked_allocations(|| {
            for _ in 0..4 {
                document.set_text(&text).unwrap();
                document.replace(0..3, "🙂").unwrap();
                document.set_text("").unwrap();
                document.set_capacity(0).unwrap();
                assert!(document.set_text("a").is_err());
                document.set_capacity(512).unwrap();
            }
        }),
        0
    );
}

#[crate::model]
struct Workspace {
    document: model!(owned TextDocument),
}

#[crate::model]
impl Workspace {
    #[observe]
    fn document_revision(&self) -> u64 {
        self.document.revision()
    }
}

#[test]
fn registered_nested_document_reuses_identity_and_publishes_parent_observations() {
    let mut app = App::headless(32, 32);
    let workspace = app
        .add_model(Workspace {
            document: TextDocument::new().into(),
        })
        .finish();
    let first = workspace.document();
    let second = workspace.document();
    let parent = workspace.clone();
    let revision = with_world_scope(&mut app.world, || {
        Computed::new(move || parent.document_revision())
    });
    assert_eq!(revision.get(), 0);
    first.set_text("hello").unwrap();
    second.read(|text| assert_eq!(text, "hello"));
    assert_eq!(revision.get(), 1);
    assert_eq!(second.replace(0..5, "hello"), Ok(()));
    assert_eq!(revision.get(), 1);
    second.set_capacity(3).unwrap_err();
    assert_eq!(revision.get(), 1);
    assert_eq!(
        tracked_allocations(|| {
            first.replace(0..5, "你好").unwrap();
            second.read(|text| assert_eq!(text, "你好"));
            assert_eq!(revision.get(), 2);
        }),
        0
    );
}

#[test]
fn registered_capacity_is_observable_without_changing_content_revision() {
    let mut app = App::headless(32, 32);
    let document = app.add_model(TextDocument::new()).finish();
    let source = document.clone();
    let capacity = with_world_scope(&mut app.world, || Computed::new(move || source.capacity()));
    assert_eq!(capacity.get(), Some(INLINE_CAPACITY));
    document.set_capacity(12).unwrap();
    assert_eq!(capacity.get(), Some(12));
    assert_eq!(document.revision(), 0);
    document.set_text("12345").unwrap();
    assert!(document.set_capacity(4).is_err());
    assert_eq!(capacity.get(), Some(12));
    assert_eq!(document.revision(), 1);
}

#[derive(Clone)]
struct ChunkedRopeBackend {
    chunks: alloc::vec::Vec<alloc::string::String>,
    chunk_size: usize,
    limit: Option<usize>,
}

impl ChunkedRopeBackend {
    fn from_str(text: &str, chunk_size: usize) -> Self {
        let mut backend = Self {
            chunks: alloc::vec::Vec::new(),
            chunk_size: chunk_size.max(1),
            limit: None,
        };
        backend.rebuild(text);
        backend
    }

    fn rebuild(&mut self, text: &str) {
        self.chunks.clear();
        let mut start = 0;
        let mut chars = 0;
        for (idx, ch) in text.char_indices() {
            if chars == self.chunk_size {
                self.chunks
                    .push(alloc::string::String::from(&text[start..idx]));
                start = idx;
                chars = 0;
            }
            chars += 1;
            let _ = ch;
        }
        if start < text.len() {
            self.chunks
                .push(alloc::string::String::from(&text[start..]));
        }
    }

    fn flatten(&self) -> alloc::string::String {
        let mut out = alloc::string::String::with_capacity(self.len());
        for c in &self.chunks {
            out.push_str(c);
        }
        out
    }
}

impl TextBufferBackend for ChunkedRopeBackend {
    fn len(&self) -> usize {
        self.chunks.iter().map(|c| c.len()).sum()
    }

    fn capacity(&self) -> Option<usize> {
        self.limit
    }

    fn set_capacity(&mut self, capacity: usize) -> Result<(), TextEditError> {
        if capacity < self.len() {
            return Err(TextEditError::Capacity {
                required: self.len(),
                capacity,
            });
        }
        self.limit = Some(capacity);
        Ok(())
    }

    fn is_char_boundary(&self, byte: usize) -> bool {
        let mut acc = 0usize;
        for c in &self.chunks {
            if byte <= acc + c.len() {
                return c.is_char_boundary(byte - acc);
            }
            acc += c.len();
        }
        byte == acc
    }

    fn line_count(&self) -> usize {
        self.chunks
            .iter()
            .map(|c| c.bytes().filter(|&b| b == b'\n').count())
            .sum::<usize>()
            + 1
    }

    fn byte_to_line(&self, byte: usize) -> usize {
        let mut remaining = byte;
        let mut lines = 0usize;
        for c in &self.chunks {
            if remaining <= c.len() {
                lines += c.as_bytes()[..remaining]
                    .iter()
                    .filter(|&&b| b == b'\n')
                    .count();
                return lines;
            }
            lines += c.bytes().filter(|&b| b == b'\n').count();
            remaining -= c.len();
        }
        lines
    }

    fn line_range(&self, line: usize) -> Option<Range<usize>> {
        let flat = self.flatten();
        storage::flat_line_range(flat.as_bytes(), line)
    }

    fn chunk_at(&self, byte: usize) -> &str {
        let mut acc = 0usize;
        for c in &self.chunks {
            let end = acc + c.len();
            if byte < end {
                return &c[byte - acc..];
            }
            acc = end;
        }
        ""
    }

    fn chunk_before(&self, byte: usize) -> &str {
        if byte == 0 {
            return "";
        }
        let mut acc = 0usize;
        for c in &self.chunks {
            let end = acc + c.len();
            if byte <= end {
                return &c[..byte - acc];
            }
            acc = end;
        }
        ""
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
    ) -> Result<Option<TextChange>, TextEditError> {
        let flat = self.flatten();
        if range.start > range.end {
            return Err(TextEditError::InvalidRange {
                start: range.start,
                end: range.end,
            });
        }
        for offset in [range.start, range.end] {
            if !flat.is_char_boundary(offset) {
                return Err(TextEditError::InvalidBoundary { offset });
            }
        }
        let required = (flat.len() - range.len()).saturating_add(text.len());
        if let Some(cap) = self.limit
            && required > cap
        {
            return Err(TextEditError::Capacity {
                required,
                capacity: cap,
            });
        }
        if &flat[range.clone()] == text {
            return Ok(None);
        }
        let old_line_start = storage::flat_byte_to_line(flat.as_bytes(), range.start);
        let old_line_end =
            old_line_start + storage::count_newlines(&flat.as_bytes()[range.clone()]) + 1;
        let new_line_count = storage::count_newlines(text.as_bytes()) + 1;
        let mut next = alloc::string::String::with_capacity(required);
        next.push_str(&flat[..range.start]);
        next.push_str(text);
        next.push_str(&flat[range.end..]);
        self.rebuild(&next);
        Ok(Some(TextChange {
            old_start: range.start,
            old_end: range.end,
            new_len: text.len(),
            old_line_start,
            old_line_end,
            new_line_count,
        }))
    }

    fn clone_box(&self) -> alloc::boxed::Box<dyn TextBufferBackend> {
        alloc::boxed::Box::new(self.clone())
    }
}

#[test]
fn pluggable_chunked_backend_supports_bidirectional_iterators_and_cross_chunk_graphemes() {
    let sample = "  line0\nA中👍🏽👨‍👩‍👧‍👦🇨🇳🇺🇸\nline2\nline3  ";
    for split in 1..=5 {
        let doc = TextDocument::with_backend(ChunkedRopeBackend::from_str(sample, split));
        assert_eq!(doc.capacity(), None);
        assert_eq!(doc.len(), sample.len());

        doc.read(|text| {
            assert_eq!(text, sample);
            assert_eq!(alloc::string::String::from(text), sample);
            assert_eq!(text.trim(), sample.trim());

            // Forward & reverse chars / bytes match `str`.
            let fwd_chars: alloc::vec::Vec<char> = text.chars().collect();
            let mut rev_chars: alloc::vec::Vec<char> = text.chars().rev().collect();
            rev_chars.reverse();
            assert_eq!(fwd_chars, sample.chars().collect::<alloc::vec::Vec<_>>());
            assert_eq!(rev_chars, fwd_chars);

            let fwd_bytes: alloc::vec::Vec<u8> = text.bytes().collect();
            let mut rev_bytes: alloc::vec::Vec<u8> = text.bytes().rev().collect();
            rev_bytes.reverse();
            assert_eq!(fwd_bytes, sample.as_bytes());
            assert_eq!(rev_bytes, fwd_bytes);

            // Lines exact-size, O(1) skip(n), reverse parity.
            assert_eq!(text.line_count(), 4);
            assert_eq!(text.lines().len(), 4);
            assert_eq!(text.lines().nth(2).unwrap(), "line2\n");
            let rev_lines: alloc::vec::Vec<alloc::string::String> = text
                .lines()
                .rev()
                .map(alloc::string::String::from)
                .collect();
            assert_eq!(
                rev_lines,
                ["line3  ", "line2\n", "A中👍🏽👨‍👩‍👧‍👦🇨🇳🇺🇸\n", "  line0\n"]
            );

            // Cross-chunk grapheme boundaries match flat textflow identically!
            let expected_bounds: alloc::vec::Vec<usize> = core::iter::once(0)
                .chain(textflow::unicode::graphemes(sample).map(|g| g.range.end))
                .collect();
            let mut fwd_bounds = alloc::vec![0];
            let mut pos = 0;
            while let Some(next) = text.next_grapheme_boundary(pos) {
                fwd_bounds.push(next);
                pos = next;
            }
            assert_eq!(fwd_bounds, expected_bounds, "fwd bounds split={split}");

            let mut rev_bounds = alloc::vec![text.len()];
            let mut pos = text.len();
            while let Some(prev) = text.prev_grapheme_boundary(pos) {
                rev_bounds.push(prev);
                pos = prev;
            }
            rev_bounds.reverse();
            assert_eq!(rev_bounds, expected_bounds, "rev bounds split={split}");

            // `with_str` reuses caller scratch cleanly.
            let mut scratch = alloc::string::String::with_capacity(64);
            text.line(1)
                .unwrap()
                .with_str(&mut scratch, |s| assert_eq!(s, "A中👍🏽👨‍👩‍👧‍👦🇨🇳🇺🇸\n"));
        });
    }
}

#[test]
fn delta_ring_tracks_edits_affinity_and_signals_overflow() {
    let mut doc = TextDocument::with_backend(ChunkedRopeBackend::from_str("hello\nworld", 3));
    assert_eq!(doc.edits_since(0).unwrap().len(), 0);
    assert!(doc.edits_since(1).is_none());

    // Pure insertion at byte 5 ("hello" -> "hello!").
    doc.replace(5..5, "!").unwrap();
    let deltas: alloc::vec::Vec<_> = doc.edits_since(0).unwrap().collect();
    assert_eq!(deltas.len(), 1);
    let d = deltas[0];
    assert_eq!(d.revision(), 1);
    assert_eq!(d.old_bytes(), 5..5);
    assert_eq!(d.new_bytes(), 5..6);
    assert_eq!(d.map_offset(5, EditAffinity::Before), 5);
    assert_eq!(d.map_offset(5, EditAffinity::After), 6);
    assert_eq!(d.map_offset(8, EditAffinity::Before), 9);

    // Push 16 more edits -> revision 17; asking from 0 overflows 16-slot ring -> None.
    for _ in 0..16 {
        let end = doc.len();
        doc.replace(end..end, "x").unwrap();
    }
    assert_eq!(doc.revision(), 17);
    assert!(doc.edits_since(0).is_none());
    assert_eq!(doc.edits_since(1).unwrap().len(), 16);
    assert_eq!(doc.edits_since(16).unwrap().len(), 1);
}

#[test]
fn read_str_and_try_read_str_handle_small_chunked_zero_alloc_and_large_chunked() {
    let small = TextDocument::with_backend(ChunkedRopeBackend::from_str("hello 你好 world", 4));
    let mut observed = alloc::string::String::new();
    let allocs = crate::test_support::tracked_allocations(|| {
        let len = small.try_read_str(|s| s.len()).unwrap();
        assert_eq!(len, "hello 你好 world".len());
        small.read_str(|s| {
            assert_eq!(s, "hello 你好 world");
        });
    });
    assert_eq!(
        allocs, 0,
        "chunked document <= 256 bytes must use stack scratch with 0 heap allocations"
    );

    let big_src: alloc::string::String = "mirui-chunked-".repeat(32); // 448 bytes > 256
    let large = TextDocument::with_backend(ChunkedRopeBackend::from_str(&big_src, 13));
    large
        .try_read_str(|s| {
            observed.push_str(s);
        })
        .unwrap();
    assert_eq!(observed, big_src);
}
