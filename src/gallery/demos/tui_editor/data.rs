//! Static project tree, embedded Rust buffer snippets, diagnostics/search scanners,
//! display formatters, and typed marker components for the TUI Code Studio demo.

use alloc::vec::Vec;
use core::fmt;
use core::ops::Range;

use crate::prelude::*;
use crate::ui::widgets::{ParagraphStyle, TextOverflow};

pub(super) const FILE_COUNT: usize = 5;
pub(super) const TREE_NODE_COUNT: usize = 9;
pub(super) const INITIAL_FILE: usize = 1;
pub(super) const INITIAL_TREE_ROW: u32 = 4;

pub(super) const LABEL_START: ParagraphStyle =
    ParagraphStyle::label_start().with_overflow(TextOverflow::Ellipsis);
pub(super) const LABEL_CENTER: ParagraphStyle =
    ParagraphStyle::label().with_overflow(TextOverflow::Ellipsis);
pub(super) const LABEL_END: ParagraphStyle =
    ParagraphStyle::label_end().with_overflow(TextOverflow::Ellipsis);

#[derive(Clone, Copy)]
pub(super) struct FileSpec {
    pub(super) name: &'static str,
    pub(super) short_name: &'static str,
    pub(super) path: &'static str,
    pub(super) tree_node: TreeNodeId,
    pub(super) source: &'static str,
    pub(super) gutter_marks: &'static [GutterMark],
}

const LIB_SOURCE: &str = "\
#![cfg_attr(not(feature = \"std\"), no_std)]
extern crate alloc;

pub mod surface;
pub mod ui;

use crate::surface::tui::DoubleCellGrid;
use crate::types::Fixed;
use crate::ui::theme::{ColorToken, Theme};

/// Semantic release version shared by GUI and TUI surfaces.
pub const ENGINE_TAG: &str = \"mirui-core\";

/// Compute logical cell aspect from terminal grid metrics.
pub fn cell_aspect(cols: u16, rows: u16) -> Fixed {
    if rows == 0 {
        return Fixed::HALF;
    }
    Fixed::from_ratio(i32::from(cols), i32::from(rows) * 2)
}

/// Verify default dark and light palettes expose surface contrast.
pub fn default_theme_pair() -> (Theme, Theme) {
    let dark = Theme::dark();
    let light = Theme::light();
    debug_assert_ne!(dark.resolve(ColorToken::Surface), light.resolve(ColorToken::Surface));
    let _probe = DoubleCellGrid::new(80, 24);
    (dark, light)
}";

const ANSI_DIFF_SOURCE: &str = "\
//! Zero-allocation ANSI diff encoder for `DoubleCellGrid`.

use alloc::vec::Vec;
use crate::surface::tui::DoubleCellGrid;
use crate::types::Fixed;
use crate::ui::theme::ColorToken;

/// Incremental terminal encoder with 0-byte quiet-frame fast path.
pub struct AnsiDiffEncoder {
    out: Vec<u8>,
    sync_frames: u32,
}

impl AnsiDiffEncoder {
    pub fn new() -> Self {
        Self {
            out: Vec::with_capacity(16 * 1024),
            sync_frames: 0,
        }
    }

    /// Emit minimal CSI SGR and cursor deltas between front and back grids.
    pub fn encode(&mut self, grid: &DoubleCellGrid, ratio: Fixed) -> &[u8] {
        self.out.clear();
        if !grid.has_dirty_cells() {
            return &[];
        }
        // TODO: coalesce adjacent CSI SGR resets on monochrome tiers
        self.out.extend_from_slice(b\"\\x1b[?2026h\");
        let _token = ColorToken::Primary;
        self.sync_frames = self.sync_frames.wrapping_add(1);
        let _span = ratio.round().to_int().max(1);
        self.out.extend_from_slice(b\"\\x1b[?2026l\");
        &self.out
    }
}";

const CELL_GRID_SOURCE: &str = "\
//! Double-buffered terminal cell grid with 20-byte `Copy` cells.

use alloc::vec::Vec;
use crate::ui::theme::ColorToken;

/// Compact terminal cell keeping 1..=4 byte UTF-8 symbols inline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellEntry {
    pub sym: [u8; 4],
    pub fg: ColorToken,
    pub bg: ColorToken,
    pub width: u8,
}

/// Front/back cell grid swapped in O(1) on frame commit.
pub struct DoubleCellGrid {
    cols: u16,
    rows: u16,
    front: Vec<CellEntry>,
    back: Vec<CellEntry>,
}

impl DoubleCellGrid {
    pub fn new(cols: u16, rows: u16) -> Self {
        let len = usize::from(cols) * usize::from(rows);
        // TODO: pool wide grapheme arena spans across resizes
        let blank = CellEntry {
            sym: [0; 4],
            fg: ColorToken::OnSurface,
            bg: ColorToken::Surface,
            width: 1,
        };
        Self { cols, rows, front: alloc::vec![blank; len], back: alloc::vec![blank; len] }
    }

    pub fn commit(&mut self) {
        self.front.copy_from_slice(&self.back);
    }
}";

const LAYOUT_SOURCE: &str = "\
//! Deterministic 24.8 fixed-point flexbox and split-pane layout solver.

use crate::types::{Dimension, Fixed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    Column,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxisSpan {
    pub start: Fixed,
    pub length: Fixed,
}

/// Resolve a clamped split-pane division without overflow on small grids.
pub fn split_axis(total: Fixed, ratio: Fixed, min_first: Fixed, min_second: Fixed) -> (AxisSpan, AxisSpan) {
    let avail = (total - Fixed::ONE).max(Fixed::ZERO);
    let clamped = ratio.clamp(Fixed::ZERO, Fixed::ONE);
    let first_len = if min_first + min_second <= avail {
        (avail * clamped).clamp(min_first, avail - min_second)
    } else {
        avail / Fixed::from_int(2)
    };
    let second_len = (avail - first_len).max(Fixed::ZERO);
    let _dim = Dimension::Px(first_len);
    (
        AxisSpan { start: Fixed::ZERO, length: first_len },
        AxisSpan { start: first_len + Fixed::ONE, length: second_len },
    )
}";

const THEME_SOURCE: &str = "\
//! Semantic token palette shared by dark, light, and ANSI terminal skins.

use crate::ui::theme::{ColorToken, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkinKind {
    Dark,
    Light,
    HighContrast,
}

/// Resolve semantic token colors without hardcoding RGB values in views.
pub fn resolve_token(skin: SkinKind, token: ColorToken) -> ColorToken {
    // TODO: cache resolved contrast pair per theme revision
    let _dark = Theme::dark();
    let _light = Theme::light();
    match (skin, token) {
        (SkinKind::Dark, ColorToken::Surface) => ColorToken::Surface,
        (SkinKind::Dark, ColorToken::Primary) => ColorToken::Primary,
        (SkinKind::Light, ColorToken::Surface) => ColorToken::SurfaceVariant,
        (SkinKind::Light, ColorToken::Primary) => ColorToken::Primary,
        (_, ColorToken::Success) => ColorToken::Success,
        (_, ColorToken::Error) => ColorToken::Error,
        (SkinKind::HighContrast, _) => todo!(\"high-contrast token map\"),
        _ => ColorToken::OnSurface,
    }
}";

const LIB_GUTTER: &[GutterMark] = &[
    GutterMark::new(14, GutterMarkKind::Added),
    GutterMark::new(15, GutterMarkKind::Added),
];

const ANSI_DIFF_GUTTER: &[GutterMark] = &[
    GutterMark::new(22, GutterMarkKind::Added),
    GutterMark::new(23, GutterMarkKind::Added),
    GutterMark::new(26, GutterMarkKind::Modified),
    GutterMark::new(27, GutterMarkKind::Modified),
];

const CELL_GRID_GUTTER: &[GutterMark] = &[
    GutterMark::new(24, GutterMarkKind::Modified),
    GutterMark::new(33, GutterMarkKind::Added),
];

const LAYOUT_GUTTER: &[GutterMark] = &[
    GutterMark::new(17, GutterMarkKind::Added),
    GutterMark::new(20, GutterMarkKind::Modified),
];

const THEME_GUTTER: &[GutterMark] = &[
    GutterMark::new(16, GutterMarkKind::Modified),
    GutterMark::new(24, GutterMarkKind::Deleted),
];

pub(super) const FILES: [FileSpec; FILE_COUNT] = [
    FileSpec {
        name: "lib.rs",
        short_name: "lib",
        path: "src/lib.rs",
        tree_node: TreeNodeId(2),
        source: LIB_SOURCE,
        gutter_marks: LIB_GUTTER,
    },
    FileSpec {
        name: "ansi_diff.rs",
        short_name: "diff",
        path: "src/surface/ansi_diff.rs",
        tree_node: TreeNodeId(4),
        source: ANSI_DIFF_SOURCE,
        gutter_marks: ANSI_DIFF_GUTTER,
    },
    FileSpec {
        name: "cell_grid.rs",
        short_name: "grid",
        path: "src/surface/cell_grid.rs",
        tree_node: TreeNodeId(5),
        source: CELL_GRID_SOURCE,
        gutter_marks: CELL_GRID_GUTTER,
    },
    FileSpec {
        name: "layout.rs",
        short_name: "lay",
        path: "src/ui/layout.rs",
        tree_node: TreeNodeId(7),
        source: LAYOUT_SOURCE,
        gutter_marks: LAYOUT_GUTTER,
    },
    FileSpec {
        name: "theme.rs",
        short_name: "thm",
        path: "src/ui/theme.rs",
        tree_node: TreeNodeId(8),
        source: THEME_SOURCE,
        gutter_marks: THEME_GUTTER,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TreeNodeKind {
    Folder(&'static str),
    File(usize),
}

pub(super) const TREE_NODES: [TreeNodeKind; TREE_NODE_COUNT] = [
    TreeNodeKind::Folder("mirui/"),   // 0
    TreeNodeKind::Folder("src/"),     // 1
    TreeNodeKind::File(0),            // 2: lib.rs
    TreeNodeKind::Folder("surface/"), // 3
    TreeNodeKind::File(1),            // 4: ansi_diff.rs
    TreeNodeKind::File(2),            // 5: cell_grid.rs
    TreeNodeKind::Folder("ui/"),      // 6
    TreeNodeKind::File(3),            // 7: layout.rs
    TreeNodeKind::File(4),            // 8: theme.rs
];

pub(super) fn tree_node_label(id: TreeNodeId) -> &'static str {
    match TREE_NODES.get(id.0 as usize).copied() {
        Some(TreeNodeKind::Folder(label)) => label,
        Some(TreeNodeKind::File(idx)) => FILES[idx].name,
        None => "",
    }
}

pub(super) struct ProjectTree {
    pub(super) expanded: [bool; TREE_NODE_COUNT],
}

impl TreeSource for ProjectTree {
    fn root_count(&self) -> usize {
        1
    }

    fn root_at(&self, _index: usize) -> TreeNodeId {
        TreeNodeId(0)
    }

    fn child_count(&self, id: TreeNodeId) -> usize {
        match id.0 {
            0 => 1, // mirui/ -> src/
            1 => 3, // src/ -> lib.rs, surface/, ui/
            3 => 2, // surface/ -> ansi_diff.rs, cell_grid.rs
            6 => 2, // ui/ -> layout.rs, theme.rs
            _ => 0,
        }
    }

    fn child_at(&self, id: TreeNodeId, index: usize) -> TreeNodeId {
        match (id.0, index) {
            (0, 0) => TreeNodeId(1),
            (1, 0) => TreeNodeId(2),
            (1, 1) => TreeNodeId(3),
            (1, 2) => TreeNodeId(6),
            (3, 0) => TreeNodeId(4),
            (3, 1) => TreeNodeId(5),
            (6, 0) => TreeNodeId(7),
            (6, 1) => TreeNodeId(8),
            _ => TreeNodeId(0),
        }
    }

    fn is_expanded(&self, id: TreeNodeId) -> bool {
        self.expanded.get(id.0 as usize).copied().unwrap_or(false)
    }
}

/// Ancestor folders that must be expanded to reveal a file's tree node.
pub(super) fn expand_ancestors_for_file(file_idx: usize, expanded: &mut [bool; TREE_NODE_COUNT]) {
    expanded[0] = true; // mirui/
    expanded[1] = true; // src/
    match file_idx {
        1 | 2 => expanded[3] = true, // surface/
        3 | 4 => expanded[6] = true, // ui/
        _ => {}
    }
}

/// Scan Rust source for inline diagnostics (`todo!(` -> Error, `TODO:` / `FIXME:` -> Warning)
/// using guaranteed UTF-8 char-boundary byte ranges.
pub(super) fn analyze_diagnostics(text: &str) -> (Vec<CodeDiagnostic>, u16, u16) {
    let mut diagnostics = Vec::new();
    let mut errors = 0u16;
    let mut warnings = 0u16;
    let mut line_start = 0usize;

    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if let Some(rel) = line.find("todo!(") {
            let start = line_start + rel;
            let end = line[rel..]
                .find(')')
                .map_or(line_start + line.len(), |close| start + close + 1);
            diagnostics.push(CodeDiagnostic::error(
                start..end,
                "unimplemented placeholder",
            ));
            errors = errors.saturating_add(1);
        }
        if let Some(rel) = line.find("TODO:").or_else(|| line.find("FIXME:")) {
            let start = line_start + rel;
            let end = line_start + line.len();
            diagnostics.push(CodeDiagnostic::warning(start..end, "deferred follow-up"));
            warnings = warnings.saturating_add(1);
        }
        line_start = line_start.saturating_add(raw_line.len() + 1);
    }

    (diagnostics, errors, warnings)
}

/// Case-insensitive substring matcher populating `out` in-place (reuses capacity across edits).
pub(super) fn find_all_matches_into(text: &str, pattern: &str, out: &mut Vec<Range<usize>>) {
    out.clear();
    if pattern.is_empty() || text.is_empty() {
        return;
    }
    if pattern.is_ascii() {
        let hb = text.as_bytes();
        let pb = pattern.as_bytes();
        let mut i = 0usize;
        while i + pb.len() <= hb.len() {
            if hb[i..i + pb.len()].eq_ignore_ascii_case(pb)
                && text.is_char_boundary(i)
                && text.is_char_boundary(i + pb.len())
            {
                let end = i + pb.len();
                out.push(i..end);
                i = end;
            } else {
                i += 1;
            }
        }
        return;
    }

    let folded: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    if folded.is_empty() {
        return;
    }
    let mut idx = 0usize;
    while idx < text.len() {
        let mut matched = true;
        let mut cur = idx;
        let mut pi = 0usize;
        while pi < folded.len() {
            let Some(ch) = text[cur..].chars().next() else {
                matched = false;
                break;
            };
            for lc in ch.to_lowercase() {
                if pi >= folded.len() || folded[pi] != lc {
                    matched = false;
                    break;
                }
                pi += 1;
            }
            if !matched {
                break;
            }
            cur += ch.len_utf8();
        }
        if matched && pi == folded.len() {
            out.push(idx..cur);
            idx = cur;
        } else {
            idx += text[idx..].chars().next().map_or(1, char::len_utf8);
        }
    }
}

/// Convert a UTF-8 byte offset in `text` to 1-based `(line, char_col)`.
pub(super) fn byte_to_line_col_1based(text: &str, byte_offset: usize) -> (u32, u32) {
    let mut clamped = byte_offset.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let prefix = &text[..clamped];
    let mut line = 1u32;
    let mut last_nl = 0usize;
    for (idx, b) in prefix.bytes().enumerate() {
        if b == b'\n' {
            line = line.saturating_add(1);
            last_nl = idx + 1;
        }
    }
    let col = prefix[last_nl..].chars().count() as u32 + 1;
    (line, col)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DiagBadgeDisplay {
    pub(super) errors: u16,
    pub(super) warnings: u16,
}

impl fmt::Display for DiagBadgeDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.errors == 0 && self.warnings == 0 {
            f.write_str("clean")
        } else {
            write!(f, "{}E {}W", self.errors, self.warnings)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MatchBadgeDisplay {
    pub(super) has_query: bool,
    pub(super) active: usize,
    pub(super) total: usize,
}

impl fmt::Display for MatchBadgeDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.has_query {
            f.write_str("--")
        } else if self.total == 0 {
            f.write_str("0 matches")
        } else {
            write!(f, "{}/{}", self.active + 1, self.total)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SplitRatioDisplay {
    pub(super) explorer_open: bool,
    pub(super) pct: i32,
}

impl fmt::Display for SplitRatioDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.explorer_open {
            write!(f, "{}/{}", self.pct, 100 - self.pct)
        } else {
            f.write_str("FULL")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TabLabelDisplay {
    pub(super) name: &'static str,
    pub(super) dirty: bool,
}

impl fmt::Display for TabLabelDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.dirty {
            write!(f, "{}*", self.name)
        } else {
            f.write_str(self.name)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ExplorerCountDisplay {
    pub(super) dirty: usize,
    pub(super) total: usize,
}

impl fmt::Display for ExplorerCountDisplay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.dirty > 0 {
            write!(f, "{} mod", self.dirty)
        } else {
            write!(f, "{} rs", self.total)
        }
    }
}

// Marker components for zero-World typed queries inside `#[crate::event]` callbacks.
#[crate::component]
pub(super) struct ExplorerTreeMarker;

#[crate::component]
pub(super) struct CodeEditorMarker;

#[crate::component]
pub(super) struct FindInputMarker;

#[crate::component]
pub(super) struct StudioCaretMarker;
