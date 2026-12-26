use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::mem::ManuallyDrop;

use super::{Node, count_newlines, replace_leaf_bytes};

fn verify_leaf_line_table(root: &Node, expected_len: usize, expected_nl: usize) {
    assert_eq!(root.bytes(), expected_len);
    assert_eq!(root.newlines(), expected_nl);
    assert!(root.is_char_boundary(0));
    assert!(root.is_char_boundary(expected_len));
    assert!(!root.is_char_boundary(expected_len + 1));
    assert_eq!(root.line_start_offset(0), Some(0));
    assert_eq!(root.byte_to_line(0), 0);

    let lines = expected_nl + 1;
    if lines > 1 {
        let line: usize = kani::any();
        kani::assume(line >= 1 && line < lines);
        let prev = root.line_start_offset(line - 1).expect("prev line start");
        let cur = root.line_start_offset(line).expect("cur line start");
        assert!(prev < cur && cur <= expected_len);
        assert!(root.is_char_boundary(cur));
        assert_eq!(root.byte_to_line(cur), line);
    }
    assert!(root.line_start_offset(lines).is_none());
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_indexed_text_buffer_insert_utf8_and_monotonic_line_starts() {
    // 3-byte multi-line UTF-8 buffer: "é\n" (valid boundaries: 0, 2, 3; invalid: 1).
    let init = "é\n";
    let mut text = String::with_capacity(8);
    text.push_str(init);
    let old_len = text.len();
    let old_nl = count_newlines(text.as_bytes());
    let mut nl = old_nl;

    let pos: usize = kani::any();
    kani::assume(pos <= old_len);

    let valid = init.is_char_boundary(pos);
    let (expected_len, expected_nl) = match pos {
        0 => {
            assert!(valid);
            assert!(replace_leaf_bytes(&mut text, &mut nl, 0..0, "\n"));
            (old_len + 1, old_nl + 1)
        }
        1 => {
            // Offset 1 splits the 2-byte 'é' scalar and must never be accepted as a char boundary.
            assert!(!valid);
            (old_len, old_nl)
        }
        2 => {
            assert!(valid);
            assert!(replace_leaf_bytes(&mut text, &mut nl, 2..2, "\n"));
            (old_len + 1, old_nl + 1)
        }
        _ => {
            assert!(valid);
            assert!(replace_leaf_bytes(&mut text, &mut nl, 3..3, "\n"));
            (old_len + 1, old_nl + 1)
        }
    };

    let root = ManuallyDrop::new(Node::Leaf { text, newlines: nl });
    if valid {
        assert!(root.is_char_boundary(pos));
        assert!(root.is_char_boundary(pos + 1));
    }
    verify_leaf_line_table(&root, expected_len, expected_nl);
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_indexed_text_buffer_delete_utf8_and_monotonic_line_starts() {
    // 4-byte multi-line UTF-8 buffer: "a\né" (valid boundaries: 0, 1, 2, 4; invalid: 3).
    let init = "a\né";
    let mut text = String::with_capacity(8);
    text.push_str(init);
    let old_len = text.len();
    let old_nl = count_newlines(text.as_bytes());
    let mut nl = old_nl;

    let start: usize = kani::any();
    let end: usize = kani::any();
    kani::assume(start <= end && end <= old_len);

    let valid = init.is_char_boundary(start) && init.is_char_boundary(end);
    let (expected_len, expected_nl) = if valid {
        let deleted_nl = count_newlines(&init.as_bytes()[start..end]);
        assert!(replace_leaf_bytes(&mut text, &mut nl, start..end, ""));
        (old_len - (end - start), old_nl - deleted_nl)
    } else {
        (old_len, old_nl)
    };

    let root = ManuallyDrop::new(Node::Leaf { text, newlines: nl });
    if valid {
        assert!(root.is_char_boundary(start));
    }
    verify_leaf_line_table(&root, expected_len, expected_nl);
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_indexed_text_buffer_multi_leaf_seam_and_line_starts() {
    // Height-1 two-leaf internal B-tree node: ["a\n", "é\n"] (total 5 bytes, 2 newlines, 3 lines).
    let mut children = Vec::with_capacity(2);
    children.push(Rc::new(Node::Leaf {
        text: String::from("a\n"),
        newlines: 1,
    }));
    children.push(Rc::new(Node::Leaf {
        text: String::from("é\n"),
        newlines: 1,
    }));
    let root = ManuallyDrop::new(Node::Internal {
        children,
        bytes: 5,
        newlines: 2,
        height: 1,
    });

    // Check UTF-8 char boundary classification across every byte offset (0..=6), including
    // the leaf seam at offset 2 and the mid-UTF-8 byte at offset 3.
    let byte: usize = kani::any();
    kani::assume(byte <= 6);
    assert_eq!(root.is_char_boundary(byte), byte != 3 && byte <= 5);

    // Check strictly monotonic line-start offsets and byte-to-line inverse across all 3 lines.
    let l0 = root.line_start_offset(0).expect("line 0");
    let l1 = root.line_start_offset(1).expect("line 1");
    let l2 = root.line_start_offset(2).expect("line 2");
    assert_eq!((l0, l1, l2), (0, 2, 5));
    assert!(l0 < l1 && l1 < l2);
    assert!(root.line_start_offset(3).is_none());
    assert_eq!(root.byte_to_line(l0), 0);
    assert_eq!(root.byte_to_line(l1), 1);
    assert_eq!(root.byte_to_line(l2), 2);
}
