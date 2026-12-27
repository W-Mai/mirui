//! Reactive model state for the TUI Code Studio demo (multi-buffer persistence,
//! project explorer projection, diagnostics, inline find, and editor preferences).

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;

use crate::prelude::*;
use crate::ui::widgets::TreeNavAction;

use super::data::{
    DiagBadgeDisplay, FILE_COUNT, FILES, INITIAL_FILE, INITIAL_TREE_ROW, MatchBadgeDisplay,
    ProjectTree, SplitRatioDisplay, TREE_NODE_COUNT, TREE_NODES, TabLabelDisplay, TreeNodeKind,
    analyze_diagnostics, byte_to_line_col_1based, expand_ancestors_for_file, find_all_matches_into,
    tree_node_label,
};

/// One-shot deferred focus request flushed on `PreRender` after reactive visibility settles.
#[derive(Default)]
pub(super) struct PendingFocus(pub(super) Option<Entity>);

#[crate::model]
pub(super) struct StudioState {
    #[observe]
    pub(super) active_file: usize,
    #[observe]
    pub(super) tab_rev: u32,
    #[observe]
    pub(super) tree_count: u32,
    #[observe]
    pub(super) tree_rev: u32,
    #[observe]
    pub(super) active_tree_row: u32,
    #[observe]
    pub(super) explorer_open: bool,
    #[observe]
    pub(super) split_ratio_pct: i32,
    #[observe]
    pub(super) wrap_enabled: bool,
    #[observe]
    pub(super) line_number_mode: LineNumberMode,
    #[observe]
    pub(super) block_cursor: bool,
    #[observe]
    pub(super) find_open: bool,
    #[observe]
    pub(super) find_rev: u32,
    #[observe]
    pub(super) cursor_line: u32,
    #[observe]
    pub(super) cursor_col: u32,
    #[observe]
    pub(super) diag_errors: u16,
    #[observe]
    pub(super) diag_warnings: u16,
    #[observe]
    pub(super) viewport_cols: i32,
    buffers: [String; FILE_COUNT],
    saved_buffers: [String; FILE_COUNT],
    dirty: [bool; FILE_COUNT],
    cursor_bytes: [usize; FILE_COUNT],
    tree_expanded: [bool; TREE_NODE_COUNT],
    projection: TreeProjection,
    last_tap_toggle_ms: Option<u32>,
    search_query: String,
    search_matches: Vec<Range<usize>>,
    active_match: Option<usize>,
}

impl StudioState {
    pub(super) fn new(initial_cols: i32) -> Self {
        let mut expanded = [false; TREE_NODE_COUNT];
        expanded[0] = true; // mirui/
        expanded[1] = true; // src/
        expanded[3] = true; // surface/
        expanded[6] = true; // ui/
        let mut projection = TreeProjection::with_capacity(TREE_NODE_COUNT);
        projection.rebuild(&ProjectTree { expanded });

        let buffers = core::array::from_fn(|i| String::from(FILES[i].source));
        let saved_buffers = core::array::from_fn(|i| String::from(FILES[i].source));
        let (_, diag_errors, diag_warnings) = analyze_diagnostics(FILES[INITIAL_FILE].source);

        Self {
            active_file: INITIAL_FILE,
            tab_rev: 1,
            tree_count: projection.len() as u32,
            tree_rev: 1,
            active_tree_row: INITIAL_TREE_ROW,
            explorer_open: true,
            split_ratio_pct: 24,
            wrap_enabled: false,
            line_number_mode: LineNumberMode::Absolute,
            block_cursor: false,
            find_open: false,
            find_rev: 1,
            cursor_line: 1,
            cursor_col: 1,
            diag_errors,
            diag_warnings,
            viewport_cols: initial_cols.max(80),
            buffers,
            saved_buffers,
            dirty: [false; FILE_COUNT],
            cursor_bytes: [0; FILE_COUNT],
            tree_expanded: expanded,
            projection,
            last_tap_toggle_ms: None,
            search_query: String::new(),
            search_matches: Vec::with_capacity(16),
            active_match: None,
        }
    }

    fn rebuild_tree(&mut self) {
        let tree = ProjectTree {
            expanded: self.tree_expanded,
        };
        self.projection.rebuild(&tree);
        self.tree_count = self.projection.len() as u32;
        if self.active_tree_row >= self.tree_count && self.tree_count > 0 {
            self.active_tree_row = self.tree_count - 1;
        }
        self.tree_rev = self.tree_rev.wrapping_add(1);
    }

    fn refresh_search_matches(&mut self) {
        let text = self.buffers[self.active_file].as_str();
        find_all_matches_into(text, &self.search_query, &mut self.search_matches);
        self.active_match = if self.search_matches.is_empty() {
            None
        } else {
            Some(
                self.active_match
                    .map_or(0, |idx| idx.min(self.search_matches.len() - 1)),
            )
        };
        self.find_rev = self.find_rev.wrapping_add(1);
    }
}

#[crate::model]
impl StudioState {
    pub(super) fn set_viewport_cols(&mut self, cols: i32) {
        let next = cols.max(1);
        if self.viewport_cols != next {
            self.viewport_cols = next;
        }
    }

    pub(super) fn compact_tabs(&self) -> bool {
        self.viewport_cols < 100
    }

    pub(super) fn help_bar_width(&self) -> i32 {
        if self.find_open {
            if self.viewport_cols >= 100 { 49 } else { 21 }
        } else if self.viewport_cols >= 100 {
            51
        } else {
            23
        }
    }

    pub(super) fn set_split_ratio(&mut self, ratio: Fixed) {
        let pct = (ratio * Fixed::from_int(100))
            .round()
            .to_int()
            .clamp(10, 90);
        if self.split_ratio_pct != pct {
            self.split_ratio_pct = pct;
        }
    }

    pub(super) fn toggle_explorer(&mut self) {
        self.explorer_open = !self.explorer_open;
    }

    pub(super) fn toggle_wrap(&mut self) {
        self.wrap_enabled = !self.wrap_enabled;
    }

    pub(super) fn current_wrap(&self) -> CodeWrap {
        if self.wrap_enabled {
            CodeWrap::Viewport
        } else {
            CodeWrap::None
        }
    }

    pub(super) fn cycle_line_numbers(&mut self) {
        self.line_number_mode = match self.line_number_mode {
            LineNumberMode::Absolute => LineNumberMode::Relative,
            LineNumberMode::Relative => LineNumberMode::None,
            LineNumberMode::None | LineNumberMode::Hybrid => LineNumberMode::Absolute,
        };
    }

    pub(super) fn current_line_numbers(&self) -> LineNumberMode {
        self.line_number_mode
    }

    pub(super) fn toggle_cursor_shape(&mut self) {
        self.block_cursor = !self.block_cursor;
    }

    pub(super) fn current_cursor_shape(&self) -> CursorShape {
        if self.block_cursor {
            CursorShape::Block
        } else {
            CursorShape::Bar
        }
    }

    pub(super) fn set_active_tree_row(&mut self, row: u32) {
        if row < self.tree_count && self.active_tree_row != row {
            self.active_tree_row = row;
        }
    }

    pub(super) fn tree_row_data(
        &self,
        visible_idx: u32,
    ) -> (TreeRow, Cow<'static, str>, Option<usize>) {
        let row = self
            .projection
            .get(visible_idx as usize)
            .unwrap_or(TreeRow {
                id: TreeNodeId(0),
                parent: None,
                depth: 0,
                has_children: false,
                expanded: false,
                is_last: true,
                guides_mask: 0,
            });
        let file_idx = match TREE_NODES.get(row.id.0 as usize).copied() {
            Some(TreeNodeKind::File(idx)) => Some(idx),
            _ => None,
        };
        (row, Cow::Borrowed(tree_node_label(row.id)), file_idx)
    }

    pub(super) fn handle_tree_nav_right(&mut self, visible_idx: u32) {
        match self.projection.nav_right(visible_idx as usize) {
            TreeNavAction::Expand(id) => {
                let idx = id.0 as usize;
                if idx < self.tree_expanded.len() && !self.tree_expanded[idx] {
                    self.tree_expanded[idx] = true;
                    self.rebuild_tree();
                }
            }
            TreeNavAction::FocusRow(child_row) => {
                self.active_tree_row = child_row;
            }
            TreeNavAction::Collapse(_) | TreeNavAction::None => {}
        }
    }

    pub(super) fn handle_tree_nav_left(&mut self, visible_idx: u32) {
        match self.projection.nav_left(visible_idx as usize) {
            TreeNavAction::Collapse(id) => {
                let idx = id.0 as usize;
                if idx < self.tree_expanded.len() && self.tree_expanded[idx] {
                    self.tree_expanded[idx] = false;
                    self.rebuild_tree();
                }
            }
            TreeNavAction::FocusRow(parent_row) => {
                self.active_tree_row = parent_row;
            }
            TreeNavAction::Expand(_) | TreeNavAction::None => {}
        }
    }

    pub(super) fn tree_file_at(&self, visible_idx: u32) -> Option<usize> {
        let row = self.projection.get(visible_idx as usize)?;
        if row.has_children {
            return None;
        }
        match TREE_NODES.get(row.id.0 as usize).copied() {
            Some(TreeNodeKind::File(file_idx)) => Some(file_idx),
            _ => None,
        }
    }

    pub(super) fn handle_tree_tap(&mut self, visible_idx: u32, now_ms: Option<u32>) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        self.active_tree_row = visible_idx;
        if row.has_children {
            let id = row.id.0 as usize;
            self.tree_expanded[id] = !self.tree_expanded[id];
            self.last_tap_toggle_ms = now_ms;
            self.rebuild_tree();
        }
    }

    pub(super) fn handle_tree_activate(&mut self, visible_idx: u32, now_ms: Option<u32>) {
        let Some(row) = self.projection.get(visible_idx as usize) else {
            return;
        };
        if row.has_children {
            let skip_double_tap = matches!(
                (now_ms, self.last_tap_toggle_ms),
                (Some(now), Some(prev)) if now.wrapping_sub(prev) <= 360
            );
            if !skip_double_tap {
                let id = row.id.0 as usize;
                self.tree_expanded[id] = !self.tree_expanded[id];
                self.rebuild_tree();
            }
        }
    }

    pub(super) fn save_current_buffer(&mut self, text: &str, cursor_byte: usize) {
        let idx = self.active_file;
        self.buffers[idx].clear();
        self.buffers[idx].push_str(text);
        self.cursor_bytes[idx] = cursor_byte.min(text.len());
        let is_dirty = self.buffers[idx] != self.saved_buffers[idx];
        if self.dirty[idx] != is_dirty {
            self.dirty[idx] = is_dirty;
            self.tab_rev = self.tab_rev.wrapping_add(1);
        }
    }

    pub(super) fn switch_to_file(&mut self, target_file: usize) {
        let next = target_file.min(FILE_COUNT - 1);
        self.active_file = next;
        expand_ancestors_for_file(next, &mut self.tree_expanded);
        self.rebuild_tree();
        let tree_row = self
            .projection
            .index_of(FILES[next].tree_node)
            .map(|r| r as u32);
        if let Some(row) = tree_row {
            self.active_tree_row = row;
        }
        let cursor = self.cursor_bytes[next].min(self.buffers[next].len());
        let (line, col) = byte_to_line_col_1based(&self.buffers[next], cursor);
        self.cursor_line = line;
        self.cursor_col = col;
        let (_diags, errs, warns) = analyze_diagnostics(&self.buffers[next]);
        self.diag_errors = errs;
        self.diag_warnings = warns;
        if self.find_open {
            self.active_match = None;
            self.refresh_search_matches();
        }
        self.tab_rev = self.tab_rev.wrapping_add(1);
    }

    pub(super) fn active_buffer_snapshot(
        &self,
    ) -> (
        String,
        usize,
        Vec<CodeDiagnostic>,
        Vec<GutterMark>,
        Option<u32>,
    ) {
        let idx = self.active_file;
        let text = self.buffers[idx].clone();
        let cursor = self.cursor_bytes[idx].min(text.len());
        let (diags, _, _) = analyze_diagnostics(&text);
        let marks = Vec::from(FILES[idx].gutter_marks);
        let tree_row = self
            .projection
            .index_of(FILES[idx].tree_node)
            .map(|r| r as u32);
        (text, cursor, diags, marks, tree_row)
    }

    pub(super) fn active_diagnostics(&self) -> Vec<CodeDiagnostic> {
        analyze_diagnostics(&self.buffers[self.active_file]).0
    }

    pub(super) fn on_buffer_edited(&mut self, text: &str, cursor_byte: usize) {
        let idx = self.active_file;
        self.buffers[idx].clear();
        self.buffers[idx].push_str(text);
        self.cursor_bytes[idx] = cursor_byte.min(text.len());
        let is_dirty = self.buffers[idx] != self.saved_buffers[idx];
        if self.dirty[idx] != is_dirty {
            self.dirty[idx] = is_dirty;
            self.tab_rev = self.tab_rev.wrapping_add(1);
        }
        let (line, col) = byte_to_line_col_1based(text, self.cursor_bytes[idx]);
        self.cursor_line = line;
        self.cursor_col = col;
        let (_diags, errs, warns) = analyze_diagnostics(text);
        self.diag_errors = errs;
        self.diag_warnings = warns;
        if self.find_open {
            self.refresh_search_matches();
        }
    }

    pub(super) fn update_cursor(&mut self, text: &str, cursor_byte: usize) {
        let idx = self.active_file;
        let clamped = cursor_byte.min(text.len());
        self.cursor_bytes[idx] = clamped;
        let (line, col) = byte_to_line_col_1based(text, clamped);
        self.cursor_line = line;
        self.cursor_col = col;
    }

    pub(super) fn mark_active_saved(&mut self) {
        let idx = self.active_file;
        self.saved_buffers[idx].clear();
        self.saved_buffers[idx].push_str(&self.buffers[idx]);
        if self.dirty[idx] {
            self.dirty[idx] = false;
            self.tab_rev = self.tab_rev.wrapping_add(1);
        }
    }

    pub(super) fn open_find(&mut self) {
        self.find_open = true;
        self.refresh_search_matches();
    }

    pub(super) fn close_find(&mut self) {
        self.find_open = false;
    }

    pub(super) fn update_search(&mut self, query: &str) {
        self.search_query.clear();
        self.search_query.push_str(query);
        self.active_match = None;
        self.refresh_search_matches();
    }

    pub(super) fn step_search(&mut self, delta: i32) {
        let len = self.search_matches.len();
        if len == 0 {
            return;
        }
        let next = match self.active_match {
            Some(cur) if delta >= 0 => (cur + 1) % len,
            Some(cur) => (cur + len - 1) % len,
            None if delta >= 0 => 0,
            None => len - 1,
        };
        self.active_match = Some(next);
        self.find_rev = self.find_rev.wrapping_add(1);
    }

    pub(super) fn current_match_range(&self) -> Option<Range<usize>> {
        self.active_match
            .and_then(|i| self.search_matches.get(i).cloned())
    }

    pub(super) fn current_search_query(&self) -> String {
        self.search_query.clone()
    }

    pub(super) fn tab_label(&self, idx: usize) -> TabLabelDisplay {
        let spec = FILES[idx];
        TabLabelDisplay {
            name: if self.compact_tabs() {
                spec.short_name
            } else {
                spec.name
            },
            dirty: self.dirty[idx],
        }
    }

    pub(super) fn is_file_dirty(&self, idx: usize) -> bool {
        self.dirty.get(idx).copied().unwrap_or(false)
    }

    pub(super) fn dirty_file_count(&self) -> usize {
        self.dirty.iter().filter(|&&d| d).count()
    }

    pub(super) fn active_file_path(&self) -> Cow<'static, str> {
        Cow::Borrowed(FILES[self.active_file].path)
    }

    pub(super) fn active_file_name(&self) -> Cow<'static, str> {
        Cow::Borrowed(FILES[self.active_file].name)
    }

    pub(super) fn active_dirty_label(&self) -> Cow<'static, str> {
        if self.dirty[self.active_file] {
            Cow::Borrowed("modified*")
        } else {
            Cow::Borrowed("saved")
        }
    }

    pub(super) fn diag_badge(&self) -> DiagBadgeDisplay {
        DiagBadgeDisplay {
            errors: self.diag_errors,
            warnings: self.diag_warnings,
        }
    }

    pub(super) fn diag_color(&self) -> ColorToken {
        if self.diag_errors > 0 {
            ColorToken::Error
        } else if self.diag_warnings > 0 {
            ColorToken::Tertiary
        } else {
            ColorToken::Success
        }
    }

    pub(super) fn match_badge(&self) -> MatchBadgeDisplay {
        MatchBadgeDisplay {
            has_query: !self.search_query.is_empty(),
            active: self.active_match.unwrap_or(0),
            total: self.search_matches.len(),
        }
    }

    pub(super) fn match_color(&self) -> ColorToken {
        if self.search_query.is_empty() {
            ColorToken::OnSurfaceVariant
        } else if self.search_matches.is_empty() {
            ColorToken::Error
        } else {
            ColorToken::Success
        }
    }

    pub(super) fn split_ratio_display(&self) -> SplitRatioDisplay {
        SplitRatioDisplay {
            explorer_open: self.explorer_open,
            pct: self.split_ratio_pct,
        }
    }
}
