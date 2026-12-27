//! Deterministic headless TUI surface for tests, golden snapshots, and virtual terminals.
//!
//! Zero terminal/OS dependencies (available under `feature = "tui"`). Provides optional
//! `.input(...)` and `.on_flush(...)` hooks alongside [`crate::surface::framebuf::FramebufSurface`],
//! and pairs automatically with [`crate::render::backends::tui::TuiRendererFactory`] via
//! [`DefaultRenderer`].

use alloc::string::String;
use alloc::vec::Vec;

use crate::render::RenderError;
use crate::render::backends::tui::TuiRendererFactory;
use crate::render::factory::DefaultRenderer;
use crate::render::texture::ColorFormat;
use crate::surface::framebuf::{InputSource, NoInput};
use crate::surface::{
    BackbufferPersistence, DisplayInfo, HostCapabilities, InputEvent, RedrawStrategy, Surface,
};
use crate::types::{Fixed, PhysicalRect};
use crate::ui::clipboard::{
    ClipboardData, ClipboardDispatch, ClipboardError, ClipboardRead, ClipboardWrite,
};
use crate::ui::text_input::{CursorShape, TextInputState};

use super::ansi_diff::{AnsiDiffEncoder, HardwareCursor};
use super::cell_grid::DoubleCellGrid;
use super::{
    CellGrid, ResolvedTuiColor, TuiColor, TuiGridTarget, TuiOptions, TuiSurfaceAccess,
    TuiSurfaceBuilder,
};

/// Zero-sized default flush callback for [`MemoryTuiSurface`] that records ANSI output
/// internally without external side effects.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoTuiFlush;

/// Flush callback invoked by [`MemoryTuiSurface::end_flush`] with the committed grid and
/// newly encoded ANSI byte diff.
pub trait TuiFlushHandler {
    fn on_flush(&mut self, grid: CellGrid<'_>, ansi: &[u8]) -> Result<(), RenderError>;
}

impl TuiFlushHandler for NoTuiFlush {
    #[inline]
    fn on_flush(&mut self, _grid: CellGrid<'_>, _ansi: &[u8]) -> Result<(), RenderError> {
        Ok(())
    }
}

impl<F: FnMut(CellGrid<'_>, &[u8])> TuiFlushHandler for F {
    #[inline]
    fn on_flush(&mut self, grid: CellGrid<'_>, ansi: &[u8]) -> Result<(), RenderError> {
        (self)(grid, ansi);
        Ok(())
    }
}

/// Chainable builder for [`MemoryTuiSurface`].
#[must_use = "call build() to construct the MemoryTuiSurface"]
pub struct MemoryTuiSurfaceBuilder<I = NoInput, F = NoTuiFlush> {
    cols: u16,
    rows: u16,
    options: TuiOptions,
    record_ansi_log: bool,
    input: I,
    flush: F,
}

impl<I, F> MemoryTuiSurfaceBuilder<I, F> {
    /// Attach an input source or closure polled by [`Surface::poll_event`].
    pub fn input<J: InputSource>(self, input: J) -> MemoryTuiSurfaceBuilder<J, F> {
        MemoryTuiSurfaceBuilder {
            cols: self.cols,
            rows: self.rows,
            options: self.options,
            record_ansi_log: self.record_ansi_log,
            input,
            flush: self.flush,
        }
    }

    /// Attach an infallible callback invoked on each frame commit with the read-only
    /// [`CellGrid`] and encoded ANSI diff slice.
    ///
    /// Disables unbounded internal `ansi_log` accumulation by default so long-running
    /// SSH/embedded bridges remain memory-bounded; call [`Self::record_ansi_log`] to opt in.
    pub fn on_flush<G: FnMut(CellGrid<'_>, &[u8])>(
        self,
        flush: G,
    ) -> MemoryTuiSurfaceBuilder<I, G> {
        MemoryTuiSurfaceBuilder {
            cols: self.cols,
            rows: self.rows,
            options: self.options,
            record_ansi_log: false,
            input: self.input,
            flush,
        }
    }

    /// Attach a custom [`TuiFlushHandler`] (including fallible handlers).
    ///
    /// Disables unbounded internal `ansi_log` accumulation by default; call
    /// [`Self::record_ansi_log`] to record full ANSI history alongside flushing.
    pub fn flush_handler<G: TuiFlushHandler>(self, flush: G) -> MemoryTuiSurfaceBuilder<I, G> {
        MemoryTuiSurfaceBuilder {
            cols: self.cols,
            rows: self.rows,
            options: self.options,
            record_ansi_log: false,
            input: self.input,
            flush,
        }
    }

    /// Control whether [`MemoryTuiSurface::ansi_output`] accumulates every committed ANSI frame.
    ///
    /// Defaults to `true` for [`NoTuiFlush`] (test/snapshot recording) and `false` when a
    /// custom `.on_flush(...)` or `.flush_handler(...)` callback is installed.
    pub const fn record_ansi_log(mut self, enabled: bool) -> Self {
        self.record_ansi_log = enabled;
        self
    }

    /// Build the [`MemoryTuiSurface`].
    #[must_use]
    pub fn build(self) -> MemoryTuiSurface<I, F> {
        let cols = self.cols.max(1);
        let rows = self.rows.max(1);
        MemoryTuiSurface {
            grid: DoubleCellGrid::new(cols, rows),
            options: self.options,
            encoder: AnsiDiffEncoder::new(),
            ansi_log: Vec::new(),
            record_ansi_log: self.record_ansi_log,
            scrollback: Vec::new(),
            last_frame_start: 0,
            cursor: None,
            cursor_dirty: false,
            local_clipboard: None,
            dirty_resize: false,
            suspended: false,
            input: self.input,
            flush: self.flush,
        }
    }
}

impl<I, F> TuiSurfaceBuilder for MemoryTuiSurfaceBuilder<I, F> {
    fn tui_options_mut(&mut self) -> &mut TuiOptions {
        &mut self.options
    }
}

/// Headless in-memory TUI surface for deterministic tests, golden snapshots, and
/// embedded/SSH virtual terminal bridges.
pub struct MemoryTuiSurface<I = NoInput, F = NoTuiFlush> {
    grid: DoubleCellGrid,
    options: TuiOptions,
    encoder: AnsiDiffEncoder,
    ansi_log: Vec<u8>,
    record_ansi_log: bool,
    scrollback: Vec<String>,
    last_frame_start: usize,
    cursor: Option<HardwareCursor>,
    cursor_dirty: bool,
    local_clipboard: Option<String>,
    dirty_resize: bool,
    suspended: bool,
    input: I,
    flush: F,
}

impl MemoryTuiSurface<NoInput, NoTuiFlush> {
    /// Create a headless TUI surface with default [`TuiOptions`] (`Native` 1×1 cells,
    /// deterministic `TrueColor` ANSI output).
    #[must_use]
    pub fn new(cols: u16, rows: u16) -> Self {
        Self::builder(cols, rows).build()
    }

    /// Start configuring a [`MemoryTuiSurface`] via [`TuiSurfaceBuilder`].
    pub const fn builder(cols: u16, rows: u16) -> MemoryTuiSurfaceBuilder<NoInput, NoTuiFlush> {
        MemoryTuiSurfaceBuilder {
            cols,
            rows,
            options: TuiOptions::new(),
            record_ansi_log: true,
            input: NoInput,
            flush: NoTuiFlush,
        }
    }
}

impl<I, F> MemoryTuiSurface<I, F> {
    /// Active TUI configuration options.
    #[inline]
    pub const fn options(&self) -> TuiOptions {
        self.options
    }

    /// Switch subcell or inline image graphics mode (`HalfBlock` / `Braille` / `Kitty` / `Sixel` /
    /// `Placeholder` / `Off`) and invalidate the front buffer so the next render emits a full redraw.
    pub fn set_graphics(&mut self, mode: super::TuiGraphics) {
        if self.options.graphics != mode {
            self.options.graphics = mode;
            self.grid.invalidate_front();
        }
    }

    /// Switch terminal colour quantization tier (`Auto` / `TrueColor` / `Ansi256` / `Ansi16` /
    /// `Monochrome`) and invalidate the front buffer so the next render emits a full redraw.
    pub fn set_color(&mut self, color: TuiColor) {
        if self.options.color != color {
            self.options.color = color;
            self.grid.invalidate_front();
        }
    }

    /// Read-only view of the last committed frame's cell grid.
    #[inline]
    pub const fn grid(&self) -> CellGrid<'_> {
        CellGrid::from_front(&self.grid)
    }

    /// Extract visible text of `row` from the committed frame (right-trimmed of spaces).
    pub fn row_text(&self, row: u16) -> String {
        self.grid().row_text(row)
    }

    /// Extract all rows from the committed frame joined with `'\n'`.
    pub fn to_plain_text(&self) -> String {
        self.grid().to_plain_text()
    }

    /// All ANSI bytes accumulated since construction or the last [`Self::clear_ansi_output`].
    #[inline]
    pub fn ansi_output(&self) -> &[u8] {
        &self.ansi_log
    }

    /// ANSI bytes emitted by the most recent frame commit (`&[]` on idle frames).
    #[inline]
    pub fn last_ansi_frame(&self) -> &[u8] {
        if self.record_ansi_log {
            &self.ansi_log[self.last_frame_start..]
        } else {
            self.encoder.last_bytes()
        }
    }

    /// Clear accumulated ANSI output while keeping the retained capacity.
    pub fn clear_ansi_output(&mut self) {
        self.ansi_log.clear();
        self.last_frame_start = 0;
    }

    /// Resize the headless terminal grid (triggers full redraw on next frame).
    pub fn set_size(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        if self.grid.cols() != cols || self.grid.rows() != rows {
            self.grid.resize(cols, rows);
            self.encoder.invalidate_cursor();
            self.dirty_resize = true;
        }
    }

    /// Dynamically adjust the inline viewport height (headless equivalent of
    /// `CrosstermSurface::resize_inline`).
    pub fn resize_inline(&mut self, rows: u16) {
        let cols = self.grid.cols();
        self.set_size(cols, rows.max(1));
    }

    /// Flush permanent scrollback lines above the live inline viewport
    /// (headless equivalent of `CrosstermSurface::insert_before`).
    pub fn insert_before(&mut self, lines: &[&str]) {
        if lines.is_empty() {
            return;
        }
        for &line in lines {
            self.scrollback.push(String::from(line));
        }
        self.grid.invalidate_front();
        self.encoder.invalidate_cursor();
        self.dirty_resize = true;
    }

    /// Inspect permanent lines flushed via [`Self::insert_before`].
    #[inline]
    pub fn scrollback(&self) -> &[String] {
        &self.scrollback
    }

    /// Current hardware cursor position `(col, row)` requested via `set_text_input`.
    pub fn cursor_position(&self) -> Option<(u16, u16)> {
        self.cursor
            .filter(|c| c.shape != CursorShape::Hidden)
            .map(|c| (c.col, c.row))
    }

    /// Current hardware cursor shape requested via `set_text_input`.
    pub fn cursor_shape(&self) -> Option<CursorShape> {
        self.cursor.map(|c| c.shape)
    }

    /// Whether [`Surface::on_suspend`] is currently active.
    pub const fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// Plain-text content currently stored in this surface's local clipboard buffer.
    pub fn clipboard_text(&self) -> Option<&str> {
        self.local_clipboard.as_deref()
    }

    /// Pre-populate this surface's local clipboard buffer (for deterministic paste tests).
    pub fn set_clipboard_text(&mut self, text: impl Into<String>) {
        self.local_clipboard = Some(text.into());
    }

    /// Deterministic colour tier: `Auto` resolves to `TrueColor` on headless surfaces so
    /// tests never depend on ambient terminal environment variables.
    fn resolved_color(&self) -> ResolvedTuiColor {
        match self.options.color {
            TuiColor::Auto | TuiColor::TrueColor => ResolvedTuiColor::TrueColor,
            TuiColor::Ansi256 => ResolvedTuiColor::Ansi256,
            TuiColor::Ansi16 => ResolvedTuiColor::Ansi16,
            TuiColor::Monochrome => ResolvedTuiColor::Monochrome,
        }
    }
}

impl<I: InputSource, F: TuiFlushHandler> Surface for MemoryTuiSurface<I, F> {
    fn display_info(&self) -> DisplayInfo {
        let (w, h) = self
            .options
            .metrics
            .logical_size(self.grid.cols(), self.grid.rows());
        let cell_aspect = self.options.cell_aspect.unwrap_or(Fixed::HALF);
        DisplayInfo::new(w, h, Fixed::ONE, ColorFormat::RGBA8888)
            .with_pixel_aspect(self.options.metrics.logical_pixel_aspect(cell_aspect))
    }

    fn physical_size(&self) -> (u32, u32) {
        let (w, h) = self
            .options
            .metrics
            .logical_size(self.grid.cols(), self.grid.rows());
        (u32::from(w), u32::from(h))
    }

    fn host_capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            headless: true,
            touch_capable: false,
            coarse_pointer: false,
            ..HostCapabilities::default()
        }
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        RedrawStrategy::Adaptive
    }

    fn needs_redraw(&self) -> bool {
        self.dirty_resize || self.grid.force_full_redraw
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        let color = self.resolved_color();
        let bytes = self.encoder.encode(
            &self.grid,
            color,
            self.options.transparent_bg,
            0,
            self.cursor,
        );
        let view = CellGrid::from_back(&self.grid);
        if let Err(err) = self.flush.on_flush(view, bytes) {
            self.encoder.rollback_last_encode();
            return Err(err);
        }
        if self.record_ansi_log {
            self.last_frame_start = self.ansi_log.len();
            self.ansi_log.extend_from_slice(bytes);
        }
        self.grid.commit();
        self.dirty_resize = false;
        self.cursor_dirty = false;
        Ok(())
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        if !self.cursor_dirty {
            return Ok(());
        }
        let bytes = self.encoder.encode_cursor_only(0, self.cursor);
        if !bytes.is_empty() {
            let view = CellGrid::from_front(&self.grid);
            if let Err(err) = self.flush.on_flush(view, bytes) {
                self.encoder.rollback_last_encode();
                return Err(err);
            }
            if self.record_ansi_log {
                self.last_frame_start = self.ansi_log.len();
                self.ansi_log.extend_from_slice(bytes);
            }
        }
        self.cursor_dirty = false;
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        self.input.poll()
    }

    fn set_text_input(&mut self, state: Option<TextInputState>) {
        let next = state.and_then(|s| {
            let rect = s.caret?;
            let cw = i32::from(self.options.metrics.cell_width_px());
            let ch = i32::from(self.options.metrics.cell_height_px());
            let col = (rect.x.to_int().max(0) / cw)
                .min(i32::from(self.grid.cols().saturating_sub(1))) as u16;
            let row = (rect.y.to_int().max(0) / ch)
                .min(i32::from(self.grid.rows().saturating_sub(1))) as u16;
            Some(HardwareCursor {
                col,
                row,
                shape: s.cursor_shape,
                blinking: s.blinking,
            })
        });
        if next != self.cursor {
            self.cursor = next;
            self.cursor_dirty = true;
        }
    }

    fn write_clipboard(&mut self, request: ClipboardWrite) -> ClipboardDispatch {
        let result = match request.data().plain_text() {
            Ok(text) => {
                self.local_clipboard = Some(String::from(text));
                Ok(())
            }
            Err(err) => Err(err),
        };
        ClipboardDispatch::Complete(request.complete(result))
    }

    fn read_clipboard(&mut self, request: ClipboardRead) -> ClipboardDispatch {
        let result = match self.local_clipboard.as_deref() {
            Some(text) => ClipboardData::text(text),
            None => Err(ClipboardError::Unsupported),
        };
        ClipboardDispatch::Complete(request.complete(result))
    }

    fn on_suspend(&mut self) {
        self.suspended = true;
    }

    fn on_resume(&mut self) {
        self.suspended = false;
        self.grid.invalidate_front();
        self.encoder.invalidate_cursor();
    }
}

impl<I: InputSource, F: TuiFlushHandler> super::sealed::Sealed for MemoryTuiSurface<I, F> {}

impl<I: InputSource, F: TuiFlushHandler> TuiSurfaceAccess for MemoryTuiSurface<I, F> {
    #[inline]
    fn tui_options(&self) -> TuiOptions {
        self.options
    }

    #[inline]
    fn cell_grid_target(&mut self) -> TuiGridTarget<'_> {
        TuiGridTarget(&mut self.grid)
    }
}

impl<I: InputSource, F: TuiFlushHandler> DefaultRenderer for MemoryTuiSurface<I, F> {
    type Factory = TuiRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        TuiRendererFactory::new(self.options)
    }
}
