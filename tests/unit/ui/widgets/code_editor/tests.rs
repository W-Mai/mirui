use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU16;

use crate::types::Fixed;
use crate::ui::widgets::text::TabSize;
use crate::ui::widgets::text_document::TextDocument;

use super::diagnostics::{
    CodeDiagnostic, DiagnosticSeverity, GutterMark, GutterMarkKind, SearchQuery, find_line_matches,
    find_matching_bracket, find_next_match, find_prev_match, remap_diagnostics, remap_gutter_marks,
};
use super::selection::{
    EditorCursor, SelectionSet, next_word_boundary, prev_word_boundary, word_range_at,
};
use super::syntax::{HighlightKind, HighlightSpan, LexState, SyntaxHighlighter, SyntaxLanguage};
use super::wrap_layout::{CodeWrap, VisualRowMap};
use super::{
    CodeEditor, CodeEditorCommand, EditorInputMode, IndentStyle, LineEnding, LineNumberMode,
};

fn lex_lines(lang: SyntaxLanguage, lines: &[&str]) -> Vec<(Vec<HighlightSpan>, LexState)> {
    let mut state = LexState(0);
    let mut out = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let mut spans = Vec::new();
        state = lang.highlight_line(idx, line, state, &mut spans);
        out.push((spans, state));
    }
    out
}

#[test]
fn syntax_rust_nested_comments_raw_strings_lifetimes_macros() {
    let lines = [
        "#[derive(Debug)]",
        "pub fn greet<'a>(name: &'a str) -> usize {",
        "    /* outer /* nested */",
        "       still in outer */ let raw = r#\"line1",
        "line2\"#;",
        "    println!(\"{name}\"); // trailing",
        "    0xFF_u32 as usize + 42",
        "}",
    ];
    let res = lex_lines(SyntaxLanguage::Rust, &lines);
    // Line 0: attribute
    assert!(
        res[0].0.iter().any(|s| s.kind == HighlightKind::Attribute),
        "expected attribute span: {:?}",
        res[0].0
    );
    // Line 1: keyword, lifetime (Attribute), type
    assert!(res[1].0.iter().any(|s| s.kind == HighlightKind::Keyword));
    assert!(res[1].0.iter().any(|s| s.kind == HighlightKind::Attribute));
    assert!(res[1].0.iter().any(|s| s.kind == HighlightKind::Type));
    // Line 2 opens outer + opens & closes inner -> depth still 1 at EOL!
    assert_ne!(
        res[2].1,
        LexState(0),
        "nested block comment must remain open"
    );
    // Line 3 closes outer comment, then opens r#" raw string -> state non-zero at EOL!
    assert!(res[3].0.iter().any(|s| s.kind == HighlightKind::Comment));
    assert!(res[3].0.iter().any(|s| s.kind == HighlightKind::Keyword));
    assert!(res[3].0.iter().any(|s| s.kind == HighlightKind::String));
    assert_ne!(
        res[3].1,
        LexState(0),
        "multiline raw string must remain open"
    );
    // Line 4 closes raw string -> returns to normal state!
    assert!(res[4].0.iter().any(|s| s.kind == HighlightKind::String));
    assert_eq!(res[4].1, LexState(0), "raw string should close cleanly");
    // Line 5: macro + string + line comment
    assert!(res[5].0.iter().any(|s| s.kind == HighlightKind::Macro));
    assert!(res[5].0.iter().any(|s| s.kind == HighlightKind::Comment));
    // Line 6: numbers
    assert!(res[6].0.iter().any(|s| s.kind == HighlightKind::Number));
}

#[test]
fn syntax_all_other_builtin_languages() {
    // CLike
    let c_res = lex_lines(
        SyntaxLanguage::CLike,
        &[
            "#include <stdio.h>",
            "/* multi",
            "line */ int x = 0x10; return x;",
        ],
    );
    assert!(
        c_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Attribute)
    );
    assert_ne!(c_res[1].1, LexState(0));
    assert_eq!(c_res[2].1, LexState(0));
    assert!(c_res[2].0.iter().any(|s| s.kind == HighlightKind::Type));
    assert!(c_res[2].0.iter().any(|s| s.kind == HighlightKind::Keyword));
    assert!(c_res[2].0.iter().any(|s| s.kind == HighlightKind::Number));

    // Python
    let py_res = lex_lines(
        SyntaxLanguage::Python,
        &[
            "@cache",
            "def foo(x):",
            "    \"\"\"doc",
            "    end\"\"\" # c",
            "    return True",
        ],
    );
    assert!(
        py_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Attribute)
    );
    assert!(py_res[1].0.iter().any(|s| s.kind == HighlightKind::Keyword));
    assert_ne!(py_res[2].1, LexState(0));
    assert_eq!(py_res[3].1, LexState(0));
    assert!(py_res[3].0.iter().any(|s| s.kind == HighlightKind::Comment));
    assert!(
        py_res[4]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Constant)
    );

    // Json
    let json_res = lex_lines(
        SyntaxLanguage::Json,
        &["{ \"key\": \"val\", \"n\": -12.5, \"ok\": true, \"x\": null }"],
    );
    assert!(
        json_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Property)
    );
    assert!(
        json_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::String)
    );
    assert!(
        json_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Number)
    );
    assert!(
        json_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Constant)
    );

    // Toml
    let toml_res = lex_lines(
        SyntaxLanguage::Toml,
        &["[package]", "name = \"mirui\" # comment", "opt = true"],
    );
    assert!(
        toml_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Heading)
    );
    assert!(
        toml_res[1]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Property)
    );
    assert!(
        toml_res[1]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::String)
    );
    assert!(
        toml_res[1]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Comment)
    );
    assert!(
        toml_res[2]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Constant)
    );

    // Markdown
    let md_res = lex_lines(
        SyntaxLanguage::Markdown,
        &[
            "# Title",
            "Use `mirui` here",
            "```rust",
            "let x = 1;",
            "```",
        ],
    );
    assert!(md_res[0].0.iter().any(|s| s.kind == HighlightKind::Heading));
    assert!(md_res[1].0.iter().any(|s| s.kind == HighlightKind::String));
    assert_ne!(md_res[2].1, LexState(0));
    assert_eq!(md_res[4].1, LexState(0));

    // Diff
    let diff_res = lex_lines(
        SyntaxLanguage::Diff,
        &[
            "--- a/file.rs",
            "+++ b/file.rs",
            "@@ -1,2 +1,2 @@",
            "-old",
            "+new",
            " ctx",
        ],
    );
    assert!(
        diff_res[0]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Attribute)
    );
    assert!(
        diff_res[2]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Heading)
    );
    assert!(
        diff_res[3]
            .0
            .iter()
            .any(|s| s.kind == HighlightKind::Removed)
    );
    assert!(diff_res[4].0.iter().any(|s| s.kind == HighlightKind::Added));

    // Plain
    let plain_res = lex_lines(SyntaxLanguage::Plain, &["fn main() {}"]);
    assert!(plain_res[0].0.is_empty());
}

#[test]
fn visual_row_map_none_is_zero_alloc_and_identity() {
    let doc = TextDocument::indexed_from("line 0\nline 1\nline 2\nline 3");
    let mut map = VisualRowMap::default();
    doc.read(|slice| {
        map.sync_config(slice, None, Fixed::ONE, TabSize::spaces(4));
    });
    assert!(!map.is_wrapping());
    assert_eq!(map.total_rows(), 4);
    for l in 0..4 {
        assert_eq!(map.line_to_visual_row(l), l);
        assert_eq!(map.visual_row_to_line(l), (l, 0));
        assert_eq!(map.line_rows(l), 1);
    }
}

#[test]
fn visual_row_map_wrapped_block_sums_bijection_and_delta() {
    // 150 lines (> 2 blocks of 64) with varying lengths so several lines wrap to 2..4 rows.
    let mut src = String::new();
    for i in 0..150 {
        if i % 7 == 0 {
            src.push_str("01234567890123456789012345678901234567890123456789"); // 50 chars -> wraps at 20 -> 3 rows
        } else if i % 5 == 0 {
            src.push_str("abcdefghijklmnopqrstuvwxyz012345"); // 32 chars -> 2 rows
        } else {
            src.push_str("short");
        }
        if i + 1 < 150 {
            src.push('\n');
        }
    }
    let mut doc = TextDocument::indexed_from(&src);
    let mut map = VisualRowMap::default();
    let wrap_w = Some(Fixed::from_int(20));
    doc.read(|slice| {
        map.sync_config(slice, wrap_w, Fixed::ONE, TabSize::spaces(4));
    });
    assert!(map.is_wrapping());
    assert!(map.total_rows() > 150);

    // Verify exact bijection across every visual row!
    let mut expected_vrow = 0usize;
    for line in 0..150 {
        assert_eq!(map.line_to_visual_row(line), expected_vrow);
        let rows = map.line_rows(line);
        assert!(rows >= 1);
        for sub in 0..rows {
            assert_eq!(map.visual_row_to_line(expected_vrow + sub), (line, sub));
        }
        expected_vrow += rows;
    }
    assert_eq!(expected_vrow, map.total_rows());

    // Mutate line 70 (cross-block) by inserting 3 lines and check apply_delta preserves exact bijection.
    let rev0 = doc.revision();
    let line70_start = doc.read(|s| s.line_range(70).unwrap().start);
    doc.replace(
        line70_start..line70_start,
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\nbb\nccccccccccccccccccccccccccccccccccc\n",
    )
    .unwrap();
    let deltas = doc.edits_since(rev0).unwrap();
    doc.read(|slice| {
        for d in deltas {
            map.apply_delta(slice, d, wrap_w, Fixed::ONE, TabSize::spaces(4));
        }
    });
    assert_eq!(map.line_count(), 153);
    let mut v = 0usize;
    for line in 0..153 {
        assert_eq!(map.line_to_visual_row(line), v);
        let rows = map.line_rows(line);
        for sub in 0..rows {
            assert_eq!(map.visual_row_to_line(v + sub), (line, sub));
        }
        v += rows;
    }
    assert_eq!(v, map.total_rows());

    // Exact write-back update via set_line_rows
    let before_total = map.total_rows();
    let before_l10 = map.line_rows(10);
    map.set_line_rows(10, before_l10 + 3);
    assert_eq!(map.total_rows(), before_total + 3);
    assert_eq!(map.line_rows(10), before_l10 + 3);
}

#[test]
fn selection_set_merge_sorting_word_boundaries() {
    let mut set = SelectionSet::single(EditorCursor::caret(10));
    set.add(EditorCursor::new(2, 6));
    set.add(EditorCursor::new(4, 8)); // overlaps 2..6 -> merges to 2..8
    assert_eq!(set.len(), 2);
    assert_eq!(set.as_slice()[0].range(), 2..8);
    assert_eq!(set.as_slice()[1].range(), 10..10);

    let word_doc = TextDocument::indexed_from("  hello_world(foo + 123)");
    word_doc.read(|line| {
        assert_eq!(word_range_at(line, 4), 2..13); // "hello_world"
        assert_eq!(prev_word_boundary(line, 13), 2);
        assert_eq!(next_word_boundary(line, 2), 13);
        assert_eq!(next_word_boundary(line, 13), 14); // '('
    });
}

#[test]
fn diagnostics_gutter_marks_search_and_brackets() {
    let mut doc = TextDocument::indexed_from("fn foo(a: [usize; 2]) {\n    let foo = a[0];\n}\n");
    // Bracket matching
    doc.read(|s| {
        assert_eq!(find_matching_bracket(s, 6), Some((6, 20))); // '(' -> ')'
        assert_eq!(find_matching_bracket(s, 20), Some((6, 20))); // ')' -> '(' (canonical sorted)
        assert_eq!(find_matching_bracket(s, 10), Some((10, 19))); // '[' -> ']'
        assert_eq!(find_matching_bracket(s, 22), Some((22, 44))); // '{' -> '}'
        assert_eq!(find_matching_bracket(s, 0), None);
    });

    // Search matches: case-insensitive & whole-word
    let q = SearchQuery::new("FOO").with_whole_word(true);
    let mut matches = Vec::new();
    find_line_matches("foo foobar FOO_1 foo", &q, &mut matches);
    assert_eq!(matches, vec![0..3, 17..20]);

    doc.read(|s| {
        let q2 = SearchQuery::new("foo");
        assert_eq!(find_next_match(s, &q2, 0), Some(3..6));
        assert_eq!(find_next_match(s, &q2, 6), Some(32..35));
        assert_eq!(find_next_match(s, &q2, 35), Some(3..6)); // wraparound
        assert_eq!(find_prev_match(s, &q2, 32), Some(3..6));
        assert_eq!(find_prev_match(s, &q2, 3), Some(32..35)); // wraparound
    });

    // Remap diagnostics and gutter marks across a multi-line insertion
    let mut diags = vec![CodeDiagnostic::new(
        32..35,
        DiagnosticSeverity::Error,
        "shadow",
    )];
    let mut marks = vec![GutterMark::new(1, GutterMarkKind::Modified)];
    let rev0 = doc.revision();
    doc.replace(0..0, "// header\n").unwrap();
    let delta = doc.edits_since(rev0).unwrap().next().unwrap();
    remap_diagnostics(&mut diags, delta, doc.read(|s| s.len()));
    remap_gutter_marks(&mut marks, delta, doc.read(|s| s.line_count()));
    assert_eq!(diags[0].range, 42..45);
    assert_eq!(marks[0].line, 2);
}

#[test]
fn code_editor_commands_editing_multicursor_search_replace_undo_readonly() {
    let mut ed = CodeEditor::from_text("let alpha = 1;\nlet beta = 2;\nlet alpha = 3;\n")
        .with_syntax_language(SyntaxLanguage::Rust)
        .with_indent(IndentStyle::spaces(4));

    // Jump to line 1 (0-based)
    ed.execute_command(CodeEditorCommand::JumpToLine(1))
        .unwrap();
    assert_eq!(ed.primary_line_col(), (1, 0));

    // Indent line 1 & Outdent back
    ed.execute_command(CodeEditorCommand::Indent).unwrap();
    assert!(ed.read_str(|s| s.contains("\n    let beta = 2;\n")));
    ed.execute_command(CodeEditorCommand::Outdent).unwrap();
    assert!(ed.read_str(|s| s.contains("\nlet beta = 2;\n")));

    // ToggleLineComment (Rust -> "// ") and toggle back
    ed.execute_command(CodeEditorCommand::ToggleLineComment)
        .unwrap();
    assert!(ed.read_str(|s| s.contains("\n// let beta = 2;\n")));
    ed.execute_command(CodeEditorCommand::ToggleLineComment)
        .unwrap();
    assert!(ed.read_str(|s| s.contains("\nlet beta = 2;\n")));

    // MoveLinesUp / MoveLinesDown
    ed.execute_command(CodeEditorCommand::MoveLinesUp).unwrap();
    assert!(ed.read_str(|s| s.starts_with("let beta = 2;\nlet alpha = 1;\n")));
    ed.execute_command(CodeEditorCommand::MoveLinesDown)
        .unwrap();
    assert!(ed.read_str(|s| s.starts_with("let alpha = 1;\nlet beta = 2;\n")));

    // DuplicateLines
    ed.execute_command(CodeEditorCommand::DuplicateLines)
        .unwrap();
    assert_eq!(ed.read(|s| s.line_count()), 5);
    ed.execute_command(CodeEditorCommand::Undo).unwrap();
    assert_eq!(ed.read(|s| s.line_count()), 4);

    // Search + ReplaceAll in a single atomic Undo transaction!
    ed.execute_command(CodeEditorCommand::SetSearch(SearchQuery::new("alpha")))
        .unwrap();
    ed.execute_command(CodeEditorCommand::ReplaceAll(String::from("gamma")))
        .unwrap();
    assert!(ed.read_str(|s| !s.contains("alpha") && s.matches("gamma").count() == 2));
    ed.execute_command(CodeEditorCommand::Undo).unwrap();
    assert!(ed.read_str(|s| s.matches("alpha").count() == 2 && !s.contains("gamma")));
    ed.execute_command(CodeEditorCommand::Redo).unwrap();
    assert!(ed.read_str(|s| s.matches("gamma").count() == 2));
    ed.execute_command(CodeEditorCommand::Undo).unwrap();

    // Multi-cursor: JumpToLine(0), AddCursorBelow -> 2 cursors -> InsertText("/*hi*/ ") atomically
    ed.execute_command(CodeEditorCommand::JumpToLine(0))
        .unwrap();
    ed.execute_command(CodeEditorCommand::AddCursorBelow)
        .unwrap();
    assert_eq!(ed.selections().len(), 2);
    ed.execute_command(CodeEditorCommand::InsertText(String::from("/*hi*/ ")))
        .unwrap();
    assert!(ed.read_str(|s| s.starts_with("/*hi*/ let alpha = 1;\n/*hi*/ let beta = 2;\n")));
    // Single Undo reverses BOTH cursor edits!
    ed.execute_command(CodeEditorCommand::Undo).unwrap();
    assert!(ed.read_str(|s| s.starts_with("let alpha = 1;\nlet beta = 2;\n")));

    // SelectNextOccurrence on "alpha"
    ed.execute_command(CodeEditorCommand::CollapseCursors)
        .unwrap();
    ed.set_selections(SelectionSet::single(EditorCursor::new(4, 9))); // "alpha"
    ed.execute_command(CodeEditorCommand::SelectNextOccurrence)
        .unwrap();
    assert_eq!(ed.selections().len(), 2);

    // ReadOnly blocks mutations!
    ed.execute_command(CodeEditorCommand::SetInputMode(EditorInputMode::ReadOnly))
        .unwrap();
    let changed = ed
        .execute_command(CodeEditorCommand::InsertText(String::from("NOPE")))
        .unwrap();
    assert!(!changed);
    assert!(ed.read_str(|s| !s.contains("NOPE")));

    // Line numbers & wrap commands
    ed.execute_command(CodeEditorCommand::SetLineNumbers(LineNumberMode::Hybrid))
        .unwrap();
    assert_eq!(ed.config.gutter.line_numbers, LineNumberMode::Hybrid);
    ed.execute_command(CodeEditorCommand::SetWrap(CodeWrap::Column(
        NonZeroU16::new(8).unwrap(),
    )))
    .unwrap();
    assert_eq!(ed.config.wrap, CodeWrap::column(8));
}

#[test]
fn code_editor_preserves_crlf_line_ending() {
    let mut ed = CodeEditor::from_text("first\r\nsecond\r\n");
    assert_eq!(ed.config.line_ending, LineEnding::CrLf);
    ed.execute_command(CodeEditorCommand::JumpToLine(0))
        .unwrap();
    ed.execute_command(CodeEditorCommand::DuplicateLines)
        .unwrap();
    assert!(ed.read_str(|s| s.starts_with("first\r\nfirst\r\nsecond\r\n")));
}

#[test]
fn unicode_emoji_bracket_scan_and_all_lexers_never_panic() {
    // Emoji right before cursor (`cursor - 1` lands mid-codepoint) and >32 KiB scan boundary
    // landing mid-emoji must never panic.
    let mut big = String::from("(");
    big.push_str(&"🚀".repeat(9000)); // 36,000 bytes > 32 KiB BRACKET_SCAN_LIMIT
    big.push_str(")👍🏽👨‍👩‍👧‍👦你好");
    let doc = TextDocument::indexed_from(&big);
    doc.read(|s| {
        assert_eq!(find_matching_bracket(s, 0), None);
        let close_pos = big.find(')').unwrap();
        assert_eq!(find_matching_bracket(s, close_pos), None);
        for (idx, _) in big.char_indices().skip(8998) {
            let _ = find_matching_bracket(s, idx);
        }
        let _ = find_matching_bracket(s, big.len());
    });

    // Simple bracket surrounded by emojis still matches cleanly.
    let small = TextDocument::indexed_from("🚀(你好👍🏽)👨‍👩‍👧‍👦");
    small.read(|s| {
        let open = "🚀".len();
        let close = "🚀(你好👍🏽".len();
        assert_eq!(find_matching_bracket(s, open), Some((open, close)));
        assert_eq!(find_matching_bracket(s, close + 1), Some((open, close)));
        assert_eq!(find_matching_bracket(s, s.len()), None);
    });

    // Feed tricky emoji/escape sequences through every built-in SyntaxLanguage lexer.
    let tricky = [
        "let e = \"\\🚀\"; // 👍🏽 👨‍👩‍👧‍👦",
        "let c = '🚀'; /* 你好 /* 👍🏽 */ */",
        "r#\"🚀\"# + \"\\你",
        "+🚀 -👍🏽 @@ 你好 @@",
        "# 你好 `🚀` **👍🏽**",
        "key = \"🚀\" # 你好",
    ];
    for lang in [
        SyntaxLanguage::Plain,
        SyntaxLanguage::Rust,
        SyntaxLanguage::CLike,
        SyntaxLanguage::Python,
        SyntaxLanguage::Json,
        SyntaxLanguage::Toml,
        SyntaxLanguage::Markdown,
        SyntaxLanguage::Diff,
    ] {
        let _ = lex_lines(lang, &tricky);
    }
}

#[test]
fn syntax_regression_markdown_fences_utf8_rust_char_macro_and_toml_multiline() {
    // Markdown: unclosed `**` before multi-byte UTF-8 must never panic; ``` and ~~~ fences stay distinct.
    let md = lex_lines(
        SyntaxLanguage::Markdown,
        &[
            "**🚀",
            "**你好",
            "```rust",
            "~~~",
            "still fenced",
            "```",
            "~~~",
            "```",
            "~~~",
        ],
    );
    assert_ne!(md[2].1, LexState(0));
    assert_eq!(md[3].1, md[2].1, "~~~ must not close ``` fence");
    assert_eq!(md[5].1, LexState(0), "``` closes ``` fence");
    assert_ne!(md[6].1, LexState(0), "~~~ opens tilde fence");
    assert_eq!(md[7].1, md[6].1, "``` must not close ~~~ fence");
    assert_eq!(md[8].1, LexState(0), "~~~ closes ~~~ fence");

    // Rust: escaped char literal `'\''` and `!=` operator (not a Macro).
    let rs = lex_lines(
        SyntaxLanguage::Rust,
        &["let q = '\\''; if x!=0 { println!(\"ok\"); }"],
    );
    assert!(
        rs[0].0.iter().any(|s| s.kind == HighlightKind::Keyword),
        "`if` after `'\\''` must still be highlighted as Keyword: {:?}",
        rs[0].0
    );
    let macro_spans: Vec<_> = rs[0]
        .0
        .iter()
        .filter(|s| s.kind == HighlightKind::Macro)
        .collect();
    assert_eq!(
        macro_spans.len(),
        1,
        "only `println!` should be Macro, not `x!=0`: {:?}",
        rs[0].0
    );

    // TOML: escaped quotes in `"""` and multiline literal `'''`.
    let toml = lex_lines(
        SyntaxLanguage::Toml,
        &[
            "a = \"\"\"hello \\\"\"\" still",
            "end\"\"\"",
            "b = '''raw",
            "literal'''",
        ],
    );
    assert_ne!(toml[0].1, LexState(0));
    assert_eq!(toml[1].1, LexState(0));
    assert_ne!(toml[2].1, LexState(0));
    assert_eq!(toml[3].1, LexState(0));
}

#[test]
fn diagnostics_unicode_search_whole_word_and_delete_pruning() {
    // Multi-char Unicode case-folding (`'İ'` -> `"i\u{0307}"`) and 1-char whole-word advance.
    let mut matches = Vec::new();
    let q_uni = SearchQuery::new("İ");
    find_line_matches("a İ b i\u{0307} c", &q_uni, &mut matches);
    assert_eq!(
        matches.len(),
        2,
        "expected both İ and i+combining dot matches: {matches:?}"
    );

    let q_ww = SearchQuery::new("aa").with_whole_word(true);
    find_line_matches("aaa aa", &q_ww, &mut matches);
    assert_eq!(matches, vec![4..6]);

    // Deleting the entire span of a non-empty diagnostic must prune it cleanly.
    let mut doc = TextDocument::indexed_from("let bad = 1;");
    let mut diags = vec![CodeDiagnostic::error(4..7, "bad")];
    let rev0 = doc.revision();
    doc.replace(4..7, "").unwrap();
    let delta = doc.edits_since(rev0).unwrap().next().unwrap();
    remap_diagnostics(&mut diags, delta, doc.read(|s| s.len()));
    assert!(
        diags.is_empty(),
        "diagnostic collapsed to empty on full deletion must be pruned"
    );
}

#[test]
fn selection_symmetric_merge_grapheme_words_and_eof_trailing_newline() {
    // Symmetric merge of empty caret touching start of non-empty selection (`0..0` + `0..5`).
    let mut set = SelectionSet::single(EditorCursor::caret(0));
    set.add(EditorCursor::new(0, 5));
    assert_eq!(set.len(), 1);
    assert_eq!(set.primary().range(), 0..5);

    // Double-click at EOF after trailing `\n` stays on empty trailing line.
    let eof_doc = TextDocument::indexed_from("hello\n");
    eof_doc.read(|s| assert_eq!(word_range_at(s, s.len()), 6..6));

    // NFD combining marks and ZWJ emoji stay intact on word boundaries.
    let uni_doc = TextDocument::indexed_from("cafe\u{0301} 👍🏽👨‍👩‍👧‍👦 ok");
    uni_doc.read(|s| {
        let first_word = word_range_at(s, 2);
        assert_eq!(first_word, 0.."cafe\u{0301}".len());
        let next = next_word_boundary(s, 0);
        assert_eq!(next, "cafe\u{0301}".len());
        let after_emoji = next_word_boundary(s, next);
        assert_eq!(after_emoji, "cafe\u{0301} 👍🏽👨‍👩‍👧‍👦".len());
        let back = prev_word_boundary(s, after_emoji);
        assert_eq!(back, "cafe\u{0301} ".len());
    });
}

#[test]
fn code_editor_eager_vrows_disjoint_duplicate_move_eof_and_blank_comment() {
    let mut ed =
        CodeEditor::from_text("alpha\nbeta\ngamma\n").with_syntax_language(SyntaxLanguage::Rust);
    // Eager visual row count is valid before Frame 1.
    assert_eq!(ed.visual_row_count(), 4);

    // MoveLinesDown on last real line before trailing `\n` is a clean no-op.
    ed.execute_command(CodeEditorCommand::JumpToLine(2))
        .unwrap();
    assert!(
        !ed.execute_command(CodeEditorCommand::MoveLinesDown)
            .unwrap()
    );
    ed.read_str(|s| assert_eq!(s, "alpha\nbeta\ngamma\n"));

    // Disjoint multi-cursor DuplicateLines duplicates both line 0 and line 2 atomically.
    let mut sel = SelectionSet::single(EditorCursor::caret(0));
    sel.add(EditorCursor::caret("alpha\nbeta\n".len()));
    ed.set_selections(sel);
    assert!(
        ed.execute_command(CodeEditorCommand::DuplicateLines)
            .unwrap()
    );
    ed.read_str(|s| assert_eq!(s, "alpha\nalpha\nbeta\ngamma\ngamma\n"));

    // Blank-line ToggleLineComment comments the blank line cleanly.
    let mut blank = CodeEditor::from_text("\n").with_syntax_language(SyntaxLanguage::Rust);
    assert!(
        blank
            .execute_command(CodeEditorCommand::ToggleLineComment)
            .unwrap()
    );
    blank.read_str(|s| assert_eq!(s, "// \n"));
}

#[test]
fn lex_checkpoints_match_full_relex_across_64_line_boundaries_and_edits() {
    use super::diagnostics::strip_line_ending;
    use super::runtime::{EditorHighlighter, EditorRuntime, LEX_CHECKPOINT_STRIDE};

    fn full_relex_entry_states(doc: &TextDocument, lang: SyntaxLanguage) -> Vec<LexState> {
        doc.read(|slice| {
            let count = slice.line_count().max(1);
            let mut out = Vec::with_capacity(count);
            let mut state = LexState(0);
            let mut spans = Vec::new();
            let mut buf = String::new();
            for l in 0..count {
                out.push(state);
                buf.clear();
                if let Some(r) = slice.line_range(l) {
                    for c in slice.slice(r).chunks() {
                        buf.push_str(c);
                    }
                }
                spans.clear();
                state = lang.highlight_line(l, strip_line_ending(&buf), state, &mut spans);
            }
            out
        })
    }

    // Build a 195-line Rust document with multi-line block comments and raw strings crossing
    // both the line 64 and line 128 checkpoint boundaries.
    let mut src = String::new();
    for i in 0..195 {
        match i {
            10 => src.push_str("/* open before cp 1"),
            66 => src.push_str("close after cp 1 */ let a = 1;"),
            120 => src.push_str("let s = r#\"open raw before cp 2"),
            132 => src.push_str("close raw after cp 2\"#;"),
            _ => {
                src.push_str("let v = 42;");
            }
        }
        if i + 1 < 195 {
            src.push('\n');
        }
    }

    let mut doc = TextDocument::indexed_from(&src);
    let config = super::CodeEditorConfig::new();
    let mut rt = EditorRuntime::new(EditorHighlighter::builtin(SyntaxLanguage::Rust));
    rt.sync_document(&doc, &config, false);

    let assert_all_lines_match =
        |rt: &mut EditorRuntime, doc: &TextDocument, lang: SyntaxLanguage| {
            let expected = full_relex_entry_states(doc, lang);
            doc.read(|slice| {
                // Probe in adversarial jump order (far -> near -> boundary -> sequential).
                for &probe in &[
                    expected.len() - 1,
                    LEX_CHECKPOINT_STRIDE * 2,
                    LEX_CHECKPOINT_STRIDE - 1,
                    LEX_CHECKPOINT_STRIDE,
                    0,
                    11,
                    65,
                    129,
                ] {
                    if probe < expected.len() {
                        assert_eq!(
                            rt.lex_state_for_line(slice, probe),
                            expected[probe],
                            "random-jump mismatch at line {probe}"
                        );
                    }
                }
                for (line, &exp) in expected.iter().enumerate() {
                    assert_eq!(
                        rt.lex_state_for_line(slice, line),
                        exp,
                        "sequential mismatch at line {line}"
                    );
                }
            });
        };

    assert_all_lines_match(&mut rt, &doc, SyntaxLanguage::Rust);

    // Edit 1: remove `/*` on line 10 (invalidates cp 1 & cp 2 downstream).
    let l10 = doc.read(|s| s.line_range(10).unwrap());
    doc.replace(l10.start..l10.start + 2, "//").unwrap();
    rt.sync_document(&doc, &config, false);
    assert_all_lines_match(&mut rt, &doc, SyntaxLanguage::Rust);

    // Edit 2: open a nested block comment right on checkpoint line 63 and insert lines across boundary.
    let l63 = doc.read(|s| s.line_range(63).unwrap());
    doc.replace(l63.start..l63.start, "/* nested /*\nline_a\nline_b\n")
        .unwrap();
    rt.sync_document(&doc, &config, false);
    assert_all_lines_match(&mut rt, &doc, SyntaxLanguage::Rust);

    // Edit 3: shrink document across checkpoint boundary (delete lines 60..140).
    let del_start = doc.read(|s| s.line_range(60).unwrap().start);
    let del_end = doc.read(|s| s.line_range(140).unwrap().start);
    doc.replace(del_start..del_end, "*/ */ let done = true;\n")
        .unwrap();
    rt.sync_document(&doc, &config, false);
    assert_all_lines_match(&mut rt, &doc, SyntaxLanguage::Rust);

    // Edit 4: switch highlighter language at runtime.
    rt.set_highlighter(EditorHighlighter::builtin(SyntaxLanguage::CLike));
    assert_all_lines_match(&mut rt, &doc, SyntaxLanguage::CLike);
}

#[test]
fn line_cache_warm_reserve_and_slot_cap_stay_bounded() {
    use super::wrap_layout::cache::{line_cache_slot_cap, warm_reserve_additional};

    assert_eq!(
        line_cache_slot_cap(0),
        if cfg!(feature = "std") { 8 } else { 4 }
    );
    assert_eq!(
        line_cache_slot_cap(10_000),
        if cfg!(feature = "std") { 256 } else { 32 }
    );

    // Regression test: when `len == 0` and `0 < cap < target`, `Vec::reserve` needs
    // `target - len` (not `target - cap`) so capacity actually reaches `target`.
    let mut v: Vec<u32> = Vec::with_capacity(32);
    let add = warm_reserve_additional(v.len(), v.capacity(), 64);
    v.reserve(add);
    assert!(v.capacity() >= 64);
    assert_eq!(warm_reserve_additional(v.len(), v.capacity(), 64), 0);
}

#[test]
fn lex_checkpoint_invalidation_and_cursor_invariants() {
    use super::runtime::{
        LEX_CHECKPOINT_STRIDE, clamp_lex_after_resize, invalidate_lex_for_edit,
        lex_checkpoint_count,
    };

    assert_eq!(lex_checkpoint_count(0), 1);
    assert_eq!(lex_checkpoint_count(1), 1);
    assert_eq!(lex_checkpoint_count(LEX_CHECKPOINT_STRIDE), 1);
    assert_eq!(lex_checkpoint_count(LEX_CHECKPOINT_STRIDE + 1), 2);
    assert_eq!(lex_checkpoint_count(100_000), 1_563);

    // Editing line 70 invalidates checkpoints past block 1 and resets a cursor past line 70.
    let mut valid_cp = 3usize;
    let mut cursor = (140usize, LexState(7));
    invalidate_lex_for_edit(&mut valid_cp, &mut cursor, 70);
    assert_eq!(valid_cp, 1);
    assert_eq!(cursor, (0, LexState(0)));

    // Editing at or after the cursor preserves the cursor's entry state and valid checkpoint floor.
    valid_cp = 2;
    cursor = (65, LexState(3));
    invalidate_lex_for_edit(&mut valid_cp, &mut cursor, 65);
    assert_eq!(valid_cp, 1);
    assert_eq!(cursor, (65, LexState(3)));

    // Shrinking the document below the cursor resets both cursor and valid checkpoint in-bounds.
    clamp_lex_after_resize(&mut valid_cp, &mut cursor, 64);
    assert_eq!(valid_cp, 0);
    assert_eq!(cursor, (0, LexState(0)));
}
