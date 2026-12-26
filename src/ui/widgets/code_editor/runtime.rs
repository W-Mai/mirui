//! Internal mutable runtime state, syntax highlighter handle, and geometry/scroll metrics for [`super::CodeEditor`].

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ops::Range;

use crate::input::event::scroll::ScrollOffset;
use crate::render::font::Font;
use crate::text::PositionedGlyph;
use crate::types::{Fixed, Point, Rect};
use crate::ui::widgets::text_document::{TextDocument, TextSlice};

use super::config::{CodeEditorConfig, GutterConfig, LineNumberMode};
use super::diagnostics::{
    CodeDiagnostic, GutterMark, SearchQuery, clamp_diagnostics, clamp_gutter_marks,
    remap_diagnostics_raw, remap_gutter_marks_raw, strip_line_ending,
};
use super::selection::SelectionSet;
use super::syntax::{HighlightSpan, LexState, SyntaxHighlighter, SyntaxLanguage};
use super::wrap_layout::{CachedLine, LineCache, VisualRowMap};

#[derive(Clone, Debug, Default)]
pub(crate) struct PreeditState {
    pub(crate) text: String,
}

#[derive(Clone)]
pub(crate) enum EditorHighlighter {
    Builtin(SyntaxLanguage),
    Custom(Rc<RefCell<Box<dyn SyntaxHighlighter>>>),
}

impl EditorHighlighter {
    #[inline]
    pub(crate) fn builtin(lang: SyntaxLanguage) -> Self {
        Self::Builtin(lang)
    }

    #[inline]
    pub(crate) fn custom(highlighter: impl SyntaxHighlighter) -> Self {
        Self::Custom(Rc::new(RefCell::new(Box::new(highlighter))))
    }

    #[inline]
    pub(crate) fn on_edits(
        &mut self,
        doc: TextSlice<'_>,
        deltas: Option<crate::ui::widgets::text_document::TextEditDeltas>,
    ) {
        match self {
            Self::Builtin(lang) => lang.on_edits(doc, deltas),
            Self::Custom(cell) => cell.borrow_mut().on_edits(doc, deltas),
        }
    }

    #[inline]
    pub(crate) fn highlight_line(
        &self,
        line: usize,
        line_text: &str,
        state_in: LexState,
        out: &mut Vec<HighlightSpan>,
    ) -> LexState {
        match self {
            Self::Builtin(lang) => lang.highlight_line(line, line_text, state_in, out),
            Self::Custom(cell) => cell.borrow().highlight_line(line, line_text, state_in, out),
        }
    }

    #[inline]
    pub(crate) fn line_comment_prefix(&self) -> Option<&'static str> {
        match self {
            Self::Builtin(lang) => lang.line_comment_prefix(),
            Self::Custom(cell) => cell.borrow().line_comment_prefix(),
        }
    }
}

/// Store one [`LexState`] checkpoint every 64 logical lines (~12.5 KiB for 100,000 lines instead
/// of 800 KiB), paired with a 1-line rolling cursor so sequential viewport painting does 0 re-lexing.
pub(crate) const LEX_CHECKPOINT_STRIDE: usize = 64;

#[inline]
pub(crate) const fn lex_checkpoint_count(line_count: usize) -> usize {
    let n = if line_count == 0 { 1 } else { line_count };
    n.div_ceil(LEX_CHECKPOINT_STRIDE)
}

#[inline]
pub(crate) fn invalidate_lex_for_edit(
    lex_valid_checkpoint: &mut usize,
    lex_cursor: &mut (usize, LexState),
    edit_start_line: usize,
) {
    let dirty_cp = edit_start_line / LEX_CHECKPOINT_STRIDE;
    *lex_valid_checkpoint = (*lex_valid_checkpoint).min(dirty_cp);
    if lex_cursor.0 > edit_start_line {
        *lex_cursor = (0, LexState(0));
    }
}

#[inline]
pub(crate) fn clamp_lex_after_resize(
    lex_valid_checkpoint: &mut usize,
    lex_cursor: &mut (usize, LexState),
    line_count: usize,
) {
    let effective_lines = line_count.max(1);
    let need = lex_checkpoint_count(effective_lines);
    *lex_valid_checkpoint = (*lex_valid_checkpoint).min(need.saturating_sub(1));
    if lex_cursor.0 >= effective_lines
        || lex_cursor.0 / LEX_CHECKPOINT_STRIDE > *lex_valid_checkpoint
    {
        *lex_cursor = (0, LexState(0));
    }
}

pub(crate) struct EditorRuntime {
    pub(crate) highlighter: EditorHighlighter,
    pub(crate) syntax_gen: u64,
    pub(crate) lex_checkpoints: Vec<LexState>,
    pub(crate) lex_valid_checkpoint: usize,
    pub(crate) lex_cursor: (usize, LexState),
    pub(crate) last_doc_revision: u64,
    pub(crate) doc_initialized: bool,
    pub(crate) visual_rows: VisualRowMap,
    pub(crate) line_cache: LineCache,
    pub(crate) selections: SelectionSet,
    pub(crate) diagnostics: Vec<CodeDiagnostic>,
    pub(crate) gutter_marks: Vec<GutterMark>,
    pub(crate) search: SearchQuery,
    pub(crate) preedit: Option<PreeditState>,
    pub(crate) preedit_gen: u64,
    pub(crate) max_line_width: Fixed,
    pub(crate) last_gutter_w: Fixed,
    pub(crate) last_gutter_step: Fixed,
    pub(crate) last_line_height: Fixed,
    pub(crate) last_space_adv: Fixed,
    pub(crate) last_code_viewport_w: Fixed,
    pub(crate) last_code_viewport_h: Fixed,
    pub(crate) last_caret_rect: Option<Rect>,
    pub(crate) last_code_origin: Point,
    pub(crate) last_padding_origin: Point,
    pub(crate) last_scroll: ScrollOffset,
    pub(crate) dragging: bool,
    pub(crate) last_tap_ms: Option<(usize, u64)>,
    pub(crate) last_tap_count: u8,
    pub(crate) pending_scroll: Option<ScrollOffset>,
    pub(crate) pending_reveal: bool,
    pub(crate) last_published_vrows: usize,
    pub(crate) last_published_max_w: Fixed,
    pub(crate) scroll_extents_dirty: bool,
    pub(crate) undo_sel_scratch: Vec<(usize, usize)>,
    pub(crate) match_scratch: Vec<Range<usize>>,
    pub(crate) folded_query_scratch: Vec<char>,
    pub(crate) line_scratch: String,
    pub(crate) span_scratch: Vec<HighlightSpan>,
    pub(crate) preedit_shape_scratch: Vec<textflow::shaping::ShapedGlyph>,
    pub(crate) preedit_glyph_scratch: Vec<PositionedGlyph>,
    pub(crate) focused: bool,
    pub(crate) line_ending_detected: bool,
}

impl Default for EditorRuntime {
    fn default() -> Self {
        Self::new(EditorHighlighter::builtin(SyntaxLanguage::Plain))
    }
}

impl EditorRuntime {
    pub(crate) fn new(highlighter: EditorHighlighter) -> Self {
        Self {
            highlighter,
            syntax_gen: 1,
            lex_checkpoints: Vec::new(),
            lex_valid_checkpoint: 0,
            lex_cursor: (0, LexState(0)),
            last_doc_revision: 0,
            doc_initialized: false,
            visual_rows: VisualRowMap::default(),
            line_cache: LineCache::default(),
            selections: SelectionSet::default(),
            diagnostics: Vec::new(),
            gutter_marks: Vec::new(),
            search: SearchQuery::default(),
            preedit: None,
            preedit_gen: 0,
            max_line_width: Fixed::ZERO,
            last_gutter_w: Fixed::ZERO,
            last_gutter_step: Fixed::ZERO,
            last_line_height: Fixed::from_int(16),
            last_space_adv: Fixed::ZERO,
            last_code_viewport_w: Fixed::ZERO,
            last_code_viewport_h: Fixed::ZERO,
            last_caret_rect: None,
            last_code_origin: Point::ZERO,
            last_padding_origin: Point::ZERO,
            last_scroll: ScrollOffset::default(),
            dragging: false,
            last_tap_ms: None,
            last_tap_count: 0,
            pending_scroll: None,
            pending_reveal: false,
            last_published_vrows: 0,
            last_published_max_w: Fixed::ZERO,
            scroll_extents_dirty: false,
            undo_sel_scratch: Vec::new(),
            match_scratch: Vec::with_capacity(16),
            folded_query_scratch: Vec::with_capacity(32),
            line_scratch: String::with_capacity(128),
            span_scratch: Vec::with_capacity(32),
            preedit_shape_scratch: Vec::new(),
            preedit_glyph_scratch: Vec::new(),
            focused: false,
            line_ending_detected: false,
        }
    }

    pub(crate) fn set_highlighter(&mut self, highlighter: EditorHighlighter) {
        self.highlighter = highlighter;
        self.syntax_gen = self.syntax_gen.saturating_add(1);
        self.lex_valid_checkpoint = 0;
        self.lex_cursor = (0, LexState(0));
        self.line_cache.invalidate_all();
    }

    /// Reconcile document revisions (`edits_since`), updating `VisualRowMap`, `LineCache`,
    /// `LexState` table, `SelectionSet`, diagnostics, and gutter marks incrementally.
    pub(crate) fn sync_document(
        &mut self,
        doc: &TextDocument,
        config: &CodeEditorConfig,
        own_mutation: bool,
    ) {
        let rev = doc.revision();
        let line_count = doc.read(|s| s.line_count().max(1));
        let space_adv = self.effective_space_adv();

        if !self.doc_initialized {
            self.doc_initialized = true;
            self.last_doc_revision = rev;
            self.lex_checkpoints.clear();
            self.lex_checkpoints
                .resize(lex_checkpoint_count(line_count), LexState(0));
            self.lex_valid_checkpoint = 0;
            self.lex_cursor = (0, LexState(0));
            doc.read(|slice| {
                self.highlighter.on_edits(slice, None);
                self.selections.clamp_to_doc(slice);
                clamp_diagnostics(&mut self.diagnostics, slice.len());
                clamp_gutter_marks(&mut self.gutter_marks, line_count);
                let wrap_w = config
                    .wrap
                    .resolve_width(self.last_code_viewport_w, space_adv);
                self.visual_rows
                    .sync_config(slice, wrap_w, space_adv, config.tab_size);
            });
            self.scroll_extents_dirty = true;
            return;
        }

        if rev == self.last_doc_revision {
            let need = lex_checkpoint_count(line_count);
            if self.lex_checkpoints.len() != need {
                self.lex_checkpoints.resize(need, LexState(0));
                self.lex_valid_checkpoint = self.lex_valid_checkpoint.min(need.saturating_sub(1));
                self.lex_cursor = (0, LexState(0));
            }
            return;
        }

        let deltas = doc.edits_since(self.last_doc_revision);
        self.last_doc_revision = rev;
        let wrap_w = config
            .wrap
            .resolve_width(self.last_code_viewport_w, space_adv);

        doc.read(|slice| {
            self.highlighter.on_edits(slice, deltas.clone());
            if let Some(deltas_iter) = deltas {
                let mut dirty_lines: Option<Range<usize>> = None;
                let mut wrap_structural = false;
                let mut had_shrink = false;
                for delta in deltas_iter {
                    if !own_mutation {
                        self.selections.remap_delta_raw(delta);
                    }
                    remap_diagnostics_raw(&mut self.diagnostics, delta);
                    remap_gutter_marks_raw(&mut self.gutter_marks, delta);
                    self.line_cache.apply_delta(delta);
                    let old_l = delta.old_lines();
                    let new_l = delta.new_lines();
                    if !delta.old_bytes().is_empty() || new_l.len() < old_l.len() {
                        had_shrink = true;
                    }
                    // Remap accumulated dirty wrap range across this delta, then union.
                    if let Some(prev) = dirty_lines.take() {
                        let old_span = old_l.len();
                        let new_span = new_l.len();
                        let rs = if prev.start >= old_l.end {
                            prev.start.saturating_sub(old_span).saturating_add(new_span)
                        } else if prev.start >= old_l.start {
                            new_l.start
                        } else {
                            prev.start
                        };
                        let re = if prev.end >= old_l.end {
                            prev.end.saturating_sub(old_span).saturating_add(new_span)
                        } else if prev.end > old_l.start {
                            new_l.end
                        } else {
                            prev.end
                        };
                        dirty_lines = if !new_l.is_empty() {
                            Some(rs.min(new_l.start)..re.max(new_l.end))
                        } else if rs < re {
                            Some(rs..re)
                        } else {
                            None
                        };
                    } else if !new_l.is_empty() {
                        dirty_lines = Some(new_l.clone());
                    }
                    wrap_structural |= self.visual_rows.apply_delta_structural(delta);

                    invalidate_lex_for_edit(
                        &mut self.lex_valid_checkpoint,
                        &mut self.lex_cursor,
                        old_l.start,
                    );
                }
                let need = lex_checkpoint_count(line_count);
                if self.lex_checkpoints.len() != need {
                    self.lex_checkpoints.resize(need, LexState(0));
                }
                clamp_lex_after_resize(
                    &mut self.lex_valid_checkpoint,
                    &mut self.lex_cursor,
                    line_count,
                );
                self.selections.clamp_to_doc(slice);
                clamp_diagnostics(&mut self.diagnostics, slice.len());
                clamp_gutter_marks(&mut self.gutter_marks, line_count);
                self.visual_rows.finish_deltas(
                    slice,
                    wrap_w,
                    space_adv,
                    config.tab_size,
                    dirty_lines,
                    wrap_structural,
                );
                if had_shrink {
                    self.max_line_width = self.line_cache.max_valid_width();
                }
                self.scroll_extents_dirty = true;
            } else {
                self.selections.clamp_to_doc(slice);
                clamp_diagnostics(&mut self.diagnostics, slice.len());
                clamp_gutter_marks(&mut self.gutter_marks, line_count);
                self.line_cache.invalidate_all();
                self.lex_checkpoints.clear();
                self.lex_checkpoints
                    .resize(lex_checkpoint_count(line_count), LexState(0));
                self.lex_valid_checkpoint = 0;
                self.lex_cursor = (0, LexState(0));
                self.max_line_width = Fixed::ZERO;
                self.visual_rows
                    .sync_config(slice, wrap_w, space_adv, config.tab_size);
                self.scroll_extents_dirty = true;
            }
        });
    }

    #[inline]
    pub(crate) fn effective_space_adv(&self) -> Fixed {
        if self.last_space_adv > Fixed::ZERO {
            self.last_space_adv
        } else if self.last_line_height <= Fixed::ONE {
            Fixed::ONE
        } else {
            (self.last_line_height / Fixed::from_int(2)).max(Fixed::from_int(6))
        }
    }

    /// Advance lexer state across `from_line..to_line`, updating any 64-line checkpoints crossed.
    fn advance_lex_range(
        &mut self,
        doc: TextSlice<'_>,
        from_line: usize,
        to_line: usize,
        mut state: LexState,
    ) -> LexState {
        let mut l = from_line;
        while l < to_line {
            self.line_scratch.clear();
            if let Some(range) = doc.line_range(l) {
                for ch in doc.slice(range).chunks() {
                    self.line_scratch.push_str(ch);
                }
            }
            let text = strip_line_ending(&self.line_scratch);
            self.span_scratch.clear();
            state = self
                .highlighter
                .highlight_line(l, text, state, &mut self.span_scratch);
            l += 1;
            if l % LEX_CHECKPOINT_STRIDE == 0 {
                let cp = l / LEX_CHECKPOINT_STRIDE;
                if cp < self.lex_checkpoints.len() {
                    let changed = self.lex_checkpoints[cp] != state;
                    self.lex_checkpoints[cp] = state;
                    if changed {
                        self.line_cache.invalidate_from_line(l);
                    }
                    if cp == self.lex_valid_checkpoint + 1 {
                        self.lex_valid_checkpoint = cp;
                    }
                }
            }
        }
        state
    }

    /// Resolve exact lexer entry [`LexState`] for `line_index` using 64-line checkpoints and
    /// the 1-line rolling cursor (0 extra re-lexing during sequential viewport painting).
    pub(crate) fn lex_state_for_line(&mut self, doc: TextSlice<'_>, line_index: usize) -> LexState {
        if line_index == 0 {
            return LexState(0);
        }
        let line_count = doc.line_count().max(1);
        let need = lex_checkpoint_count(line_count);
        if self.lex_checkpoints.len() != need {
            self.lex_checkpoints.resize(need, LexState(0));
            self.lex_valid_checkpoint = self.lex_valid_checkpoint.min(need.saturating_sub(1));
            self.lex_cursor = (0, LexState(0));
        }
        let target = line_index.min(line_count.saturating_sub(1));
        let target_cp = target / LEX_CHECKPOINT_STRIDE;

        // Fast path: sequential viewport painting or repeated edit on the same line.
        if self.lex_cursor.0 == target && self.lex_valid_checkpoint >= target_cp {
            return self.lex_cursor.1;
        }

        // Advance checkpoints up to `target_cp` if needed.
        if self.lex_valid_checkpoint < target_cp {
            let start_cp = self.lex_valid_checkpoint;
            let start_line = start_cp * LEX_CHECKPOINT_STRIDE;
            let start_state = self.lex_checkpoints[start_cp];
            let end_line = target_cp * LEX_CHECKPOINT_STRIDE;
            let end_state = self.advance_lex_range(doc, start_line, end_line, start_state);
            self.lex_valid_checkpoint = target_cp;
            self.lex_cursor = (end_line, end_state);
        }

        // Step at most `0..63` lines inside `target_cp`'s block (reusing rolling cursor if closer).
        let block_start = target_cp * LEX_CHECKPOINT_STRIDE;
        let (from_line, from_state) =
            if self.lex_cursor.0 >= block_start && self.lex_cursor.0 <= target {
                self.lex_cursor
            } else {
                (block_start, self.lex_checkpoints[target_cp])
            };
        let state = self.advance_lex_range(doc, from_line, target, from_state);
        self.lex_cursor = (target, state);
        state
    }

    /// Compute pinned left gutter width in logical units from `line_count` and gutter cell step.
    pub(crate) fn compute_gutter_width(
        config: &GutterConfig,
        line_count: usize,
        gutter_step: Fixed,
        is_tui: bool,
    ) -> Fixed {
        if !config.is_visible() {
            return Fixed::ZERO;
        }
        let mut cols = 0i32;
        if config.diff_markers {
            cols += 1;
        }
        if config.diagnostics {
            cols += 1;
        }
        if !matches!(config.line_numbers, LineNumberMode::None) {
            let digits =
                decimal_digits(line_count.max(1)).max(usize::from(config.min_digits.max(1)));
            cols += digits as i32;
        }
        // Divider column + 1-cell breathing gap before code column 0.
        cols += 2;
        let step = if is_tui {
            Fixed::ONE
        } else {
            gutter_step.max(Fixed::from_int(6))
        };
        step * Fixed::from_int(cols)
    }

    /// Shape or fetch line `line_index` and write back its exact wrapped row count into
    /// `VisualRowMap`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_line(
        &mut self,
        doc: TextSlice<'_>,
        line_index: usize,
        font: &Font,
        font_key: u64,
        space_adv: Fixed,
        config: &CodeEditorConfig,
        wrap_width: Option<Fixed>,
    ) -> &CachedLine {
        let state_in = self.lex_state_for_line(doc, line_index);
        let line = match &self.highlighter {
            EditorHighlighter::Builtin(lang) => self.line_cache.get_or_shape(
                doc,
                line_index,
                state_in,
                lang,
                self.syntax_gen,
                font,
                font_key,
                space_adv,
                config.tab_size,
                wrap_width,
            ),
            EditorHighlighter::Custom(cell) => {
                let borrowed = cell.borrow();
                self.line_cache.get_or_shape(
                    doc,
                    line_index,
                    state_in,
                    borrowed.as_ref(),
                    self.syntax_gen,
                    font,
                    font_key,
                    space_adv,
                    config.tab_size,
                    wrap_width,
                )
            }
        };
        let lex_out = line.lex_state_out;
        let max_w = line.max_width;
        let vis_rows = line.visual_lines.len().max(1);
        if max_w > self.max_line_width {
            self.max_line_width = max_w;
            if max_w > self.last_published_max_w {
                self.scroll_extents_dirty = true;
            }
        }
        let line_count = doc.line_count().max(1);
        let next_line = line_index + 1;
        if next_line < line_count {
            self.lex_cursor = (next_line, lex_out);
            if next_line % LEX_CHECKPOINT_STRIDE == 0 {
                let next_cp = next_line / LEX_CHECKPOINT_STRIDE;
                if next_cp < self.lex_checkpoints.len() {
                    if self.lex_checkpoints[next_cp] != lex_out {
                        self.lex_checkpoints[next_cp] = lex_out;
                        self.lex_valid_checkpoint = self.lex_valid_checkpoint.min(next_cp);
                        self.line_cache.invalidate_from_line(next_line);
                    }
                    if self.lex_valid_checkpoint + 1 == next_cp {
                        self.lex_valid_checkpoint = next_cp;
                    }
                }
            }
        }
        if self.visual_rows.set_line_rows(line_index, vis_rows)
            && self.visual_rows.total_rows() != self.last_published_vrows
        {
            self.scroll_extents_dirty = true;
        }
        self.line_cache
            .find_valid(line_index)
            .expect("just shaped line is cached")
    }
}

#[inline]
pub(crate) const fn decimal_digits(mut n: usize) -> usize {
    let mut d = 1usize;
    while n >= 10 {
        n /= 10;
        d += 1;
    }

    d
}

#[cfg(kani)]
#[path = "../../../../proofs/kani/ui/widgets/code_editor.rs"]
mod kani_proofs;
