//! Pure TUI surface configuration, read-only cell inspection views, and backends.
//!
//! - With `feature = "tui"` (zero extra dependencies): [`memory::MemoryTuiSurface`],
//!   [`TuiOptions`], [`TuiSurfaceBuilder`], [`CellGrid`], [`Cell`], and
//!   [`crate::render::backends::tui::TuiRendererFactory`].
//! - With `feature = "crossterm"`: live terminal `CrosstermSurface` &
//!   `CrosstermSurfaceBuilder`.

pub(crate) mod ansi_diff;
pub(crate) mod cell_grid;
#[cfg(feature = "crossterm")]
pub(crate) mod crossterm_input;
#[cfg(feature = "crossterm")]
pub mod crossterm_surface;
pub mod memory;

use alloc::string::String;
use core::num::NonZeroU16;

use crate::render::text_style::GlyphStyle;
use crate::surface::Surface;
use crate::types::{Color, Fixed};

pub use textflow::unicode::AmbiguousWidth;

/// Logical coordinate scale for a TUI surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CellMetrics {
    /// `1` logical unit = `1` terminal cell (`1×1`). Default for native TUI apps.
    ///
    /// `Style::border_width` follows CSS `border-box` semantics, so `border_width: 1` automatically
    /// insets the container's `padding-box` by 1 cell on each side. Because terminal cells are ~1:2
    /// tall and box-drawing strokes sit centered in the cell, `padding: (1, 0)` gives visually
    /// balanced ~1:1 inner margins inside a 1-cell border (`padding: (2, 1)` for spacious modals).
    /// Use `Outline` (`outline: (color, width)`) for paint-only emphasis rings (including `Heavy` /
    /// `Double` at widths `2` / `3`) without shifting layout or merging into adjacent borders.
    #[default]
    Native,
    /// Map each terminal cell to `cell_w × cell_h` logical pixels (e.g. `8×16`),
    /// allowing existing GUI pixel layouts to render onto a terminal grid.
    VirtualPx {
        cell_w: NonZeroU16,
        cell_h: NonZeroU16,
    },
}

impl CellMetrics {
    /// Standard `8×16` virtual-pixel cell scale for porting GUI layouts to TUI.
    pub const VIRTUAL_8X16: Self = Self::virtual_px(8, 16);

    /// Construct a virtual-pixel cell scale (`0` is clamped to `1`).
    #[must_use]
    pub const fn virtual_px(cell_w: u16, cell_h: u16) -> Self {
        let w = if cell_w == 0 { 1 } else { cell_w };
        let h = if cell_h == 0 { 1 } else { cell_h };
        // Safety: both `w` and `h` are guaranteed >= 1 above.
        Self::VirtualPx {
            cell_w: NonZeroU16::new(w).unwrap(),
            cell_h: NonZeroU16::new(h).unwrap(),
        }
    }

    /// Logical width of one terminal cell.
    #[inline]
    pub const fn cell_width_px(self) -> u16 {
        match self {
            Self::Native => 1,
            Self::VirtualPx { cell_w, .. } => cell_w.get(),
        }
    }

    /// Logical height of one terminal cell.
    #[inline]
    pub const fn cell_height_px(self) -> u16 {
        match self {
            Self::Native => 1,
            Self::VirtualPx { cell_h, .. } => cell_h.get(),
        }
    }

    /// Compute logical viewport `(width, height)` for a `(cols, rows)` terminal grid.
    #[inline]
    pub const fn logical_size(self, cols: u16, rows: u16) -> (u16, u16) {
        (
            cols.saturating_mul(self.cell_width_px()),
            rows.saturating_mul(self.cell_height_px()),
        )
    }

    /// Compute the logical unit aspect ratio (`logical_unit_w / logical_unit_h`) given
    /// the physical terminal cell aspect ratio (`cell_w_px / cell_h_px`, typically `~0.5`).
    ///
    /// - Under [`Self::Native`] (`1×1`), returns `cell_aspect` (e.g. `0.5`).
    /// - Under [`Self::VIRTUAL_8X16`] (`8×16`), returns `cell_aspect * 2.0` (e.g. `1.0`).
    #[inline]
    pub fn logical_pixel_aspect(self, cell_aspect: Fixed) -> Fixed {
        let base = if cell_aspect > Fixed::ZERO {
            cell_aspect
        } else {
            Fixed::HALF
        };
        let cw = i64::from(self.cell_width_px());
        let ch = i64::from(self.cell_height_px());
        if cw == ch {
            return base;
        }
        let bits = (i64::from(base.to_bits()) * ch) / cw;
        Fixed::from_bits(bits.clamp(1, i64::from(i32::MAX)) as i32)
    }
}

/// Terminal viewport placement for live terminal surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TuiViewport {
    /// Alternate screen buffer occupying the full terminal window (default).
    #[default]
    Fullscreen,
    /// Inline region of `height` rows preserving shell scrollback above it.
    Inline(NonZeroU16),
}

impl TuiViewport {
    /// Construct an inline terminal viewport (`0` is clamped to `1` row).
    #[must_use]
    pub const fn inline(height: u16) -> Self {
        let h = if height == 0 { 1 } else { height };
        Self::Inline(NonZeroU16::new(h).unwrap())
    }
}

/// Terminal colour capability and quantization profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TuiColor {
    /// Detect from environment (`NO_COLOR`, `COLORTERM`, `TERM`).
    #[default]
    Auto,
    /// 24-bit RGB (`CSI 38;2;r;g;b m` / `CSI 48;2;r;g;b m`).
    TrueColor,
    /// xterm 256-colour palette (`CSI 38;5;idx m`).
    Ansi256,
    /// 16 standard ANSI colours (`30..=37`, `90..=97`).
    Ansi16,
    /// Colourless monochrome mode (`NO_COLOR` compliant; reverse/dim contrast only).
    Monochrome,
}

impl TuiColor {
    /// Resolve `Auto` against standard terminal environment variables.
    pub fn resolve(self) -> ResolvedTuiColor {
        match self {
            Self::TrueColor => ResolvedTuiColor::TrueColor,
            Self::Ansi256 => ResolvedTuiColor::Ansi256,
            Self::Ansi16 => ResolvedTuiColor::Ansi16,
            Self::Monochrome => ResolvedTuiColor::Monochrome,
            Self::Auto => detect_env_color(),
        }
    }
}

/// Concrete colour quantization tier after resolving [`TuiColor::Auto`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedTuiColor {
    TrueColor,
    Ansi256,
    Ansi16,
    Monochrome,
}

fn detect_env_color() -> ResolvedTuiColor {
    #[cfg(feature = "std")]
    {
        if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
            return ResolvedTuiColor::Monochrome;
        }
        if let Ok(ct) = std::env::var("COLORTERM") {
            let lower = ct.to_ascii_lowercase();
            if lower.contains("truecolor") || lower.contains("24bit") {
                return ResolvedTuiColor::TrueColor;
            }
        }
        if let Ok(term) = std::env::var("TERM") {
            let lower = term.to_ascii_lowercase();
            if lower == "dumb" {
                return ResolvedTuiColor::Monochrome;
            }
            if lower.contains("direct") || lower.contains("truecolor") || lower.contains("kitty") {
                return ResolvedTuiColor::TrueColor;
            }
            if lower.contains("256color") {
                return ResolvedTuiColor::Ansi256;
            }
            return ResolvedTuiColor::Ansi16;
        }
    }
    ResolvedTuiColor::TrueColor
}

/// Subcell & inline image graphics mode for vector paths, lines, arcs, and blits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TuiGraphics {
    /// Upper half-block (`▀`, 1×2 TrueColor subpixels per cell, default).
    #[default]
    HalfBlock,
    /// Unicode Braille patterns (`⠀`–`⣿`, 2×4 monochrome dots per cell).
    Braille,
    /// Kitty Graphics Protocol (`ESC _ G ... ESC \`) for full-resolution inline `Blit`/`Image`
    /// and batched high-resolution vector canvases, falling back automatically to
    /// [`Self::HalfBlock`] on unsupported terminals or when the inline image budget is exceeded.
    Kitty,
    /// DEC Sixel (`ESC P q ... ESC \`) for inline `Blit`/`Image` and batched high-resolution
    /// vector canvases, falling back automatically to [`Self::HalfBlock`] on unsupported
    /// terminals or when the inline image budget is exceeded.
    Sixel,
    /// Framed placeholder box with dimensions / label.
    Placeholder,
    /// Skip graphics commands (or fail in [`TuiFallback::Strict`]).
    Off,
}

/// Policy when a draw command cannot be represented natively on a text cell grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TuiFallback {
    /// Approximate unsupported primitives (`ApplyBlur`, paths, textures) gracefully.
    #[default]
    BestEffort,
    /// Return [`crate::render::RenderError::Unsupported`] for non-cell primitives.
    Strict,
}

/// Reusable TUI rendering options shared between live and headless TUI surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct TuiOptions {
    pub metrics: CellMetrics,
    pub color: TuiColor,
    pub graphics: TuiGraphics,
    pub fallback: TuiFallback,
    pub ambiguous_width: AmbiguousWidth,
    pub merge_borders: bool,
    /// When `true`, cells whose background matches the frame's base surface colour emit
    /// terminal default background (`SGR 49`) so native terminal transparency or theme
    /// backgrounds show through, while explicit card/button/selection fills keep their colour.
    pub transparent_bg: bool,
    /// Optional explicit physical cell aspect ratio (`cell_w / cell_h`).
    /// `None` auto-probes the terminal via `TIOCGWINSZ` on live surfaces (falling back to `0.5`)
    /// and uses deterministic `0.5` on [`memory::MemoryTuiSurface`].
    pub cell_aspect: Option<Fixed>,
}

impl TuiOptions {
    /// Default TUI options (`Native` 1×1 cells, `Auto` colour, `HalfBlock` graphics,
    /// `BestEffort` fallback, `AmbiguousWidth::Narrow`, border junction merging on,
    /// opaque surface background, automatic cell aspect detection).
    pub const fn new() -> Self {
        Self {
            metrics: CellMetrics::Native,
            color: TuiColor::Auto,
            graphics: TuiGraphics::HalfBlock,
            fallback: TuiFallback::BestEffort,
            ambiguous_width: AmbiguousWidth::Narrow,
            merge_borders: true,
            transparent_bg: false,
            cell_aspect: None,
        }
    }
}

impl Default for TuiOptions {
    fn default() -> Self {
        Self::new()
    }
}

/// Shared chainable configuration for TUI surfaces and [`TuiOptions`].
pub trait TuiSurfaceBuilder: Sized {
    fn tui_options_mut(&mut self) -> &mut TuiOptions;

    fn metrics(mut self, metrics: CellMetrics) -> Self {
        self.tui_options_mut().metrics = metrics;
        self
    }

    fn color(mut self, color: TuiColor) -> Self {
        self.tui_options_mut().color = color;
        self
    }

    fn graphics(mut self, mode: TuiGraphics) -> Self {
        self.tui_options_mut().graphics = mode;
        self
    }

    fn fallback(mut self, mode: TuiFallback) -> Self {
        self.tui_options_mut().fallback = mode;
        self
    }

    fn ambiguous_width(mut self, policy: AmbiguousWidth) -> Self {
        self.tui_options_mut().ambiguous_width = policy;
        self
    }

    fn merge_borders(mut self, merge: bool) -> Self {
        self.tui_options_mut().merge_borders = merge;
        self
    }

    /// Emit terminal default background (`SGR 49`) for cells matching the frame's base surface
    /// background so terminal transparency/blur shows through (default: `false`).
    fn transparent_bg(mut self, enabled: bool) -> Self {
        self.tui_options_mut().transparent_bg = enabled;
        self
    }

    /// Override the physical terminal cell aspect ratio (`cell_w / cell_h`, e.g. `0.5`).
    fn cell_aspect(mut self, aspect: Fixed) -> Self {
        self.tui_options_mut().cell_aspect = Some(aspect);
        self
    }

    fn tui(mut self, options: TuiOptions) -> Self {
        *self.tui_options_mut() = options;
        self
    }
}

impl TuiSurfaceBuilder for TuiOptions {
    fn tui_options_mut(&mut self) -> &mut TuiOptions {
        self
    }
}

/// Read-only view of one terminal cell inside a [`CellGrid`].
#[derive(Clone, Copy, Debug)]
pub struct Cell<'a> {
    symbol: &'a str,
    fg: Color,
    bg: Color,
    style: GlyphStyle,
    width: u8,
    hyperlink: Option<&'a str>,
}

impl<'a> Cell<'a> {
    #[inline]
    pub(crate) const fn new(
        symbol: &'a str,
        fg: Color,
        bg: Color,
        style: GlyphStyle,
        width: u8,
        hyperlink: Option<&'a str>,
    ) -> Self {
        Self {
            symbol,
            fg,
            bg,
            style,
            width,
            hyperlink,
        }
    }

    /// Grapheme cluster rendered in this cell (`" "` for blank, `""` for wide continuation).
    #[inline]
    pub const fn symbol(&self) -> &'a str {
        self.symbol
    }

    /// Foreground colour.
    #[inline]
    pub const fn fg(&self) -> Color {
        self.fg
    }

    /// Background colour.
    #[inline]
    pub const fn bg(&self) -> Color {
        self.bg
    }

    /// Resolved text emphasis & underline decoration.
    #[inline]
    pub const fn style(&self) -> GlyphStyle {
        self.style
    }

    /// Display column width (`0` = wide continuation, `1` = narrow/blank, `2` = wide lead).
    #[inline]
    pub const fn width(&self) -> u8 {
        self.width
    }

    /// Optional OSC 8 hyperlink target URL attached to this cell.
    #[inline]
    pub const fn hyperlink(&self) -> Option<&'a str> {
        self.hyperlink
    }
}

/// Read-only view of a committed terminal cell grid.
#[derive(Clone, Copy, Debug)]
pub struct CellGrid<'a> {
    inner: &'a cell_grid::DoubleCellGrid,
    use_front: bool,
}

impl<'a> CellGrid<'a> {
    pub(crate) const fn from_front(inner: &'a cell_grid::DoubleCellGrid) -> Self {
        Self {
            inner,
            use_front: true,
        }
    }

    #[allow(dead_code)]
    pub(crate) const fn from_back(inner: &'a cell_grid::DoubleCellGrid) -> Self {
        Self {
            inner,
            use_front: false,
        }
    }

    #[inline]
    pub const fn cols(&self) -> u16 {
        self.inner.cols()
    }

    #[inline]
    pub const fn rows(&self) -> u16 {
        self.inner.rows()
    }

    /// Inspect the cell at `(col, row)`, returning `None` if out of bounds.
    pub fn get(&self, col: u16, row: u16) -> Option<Cell<'a>> {
        self.inner.inspect_cell(col, row, self.use_front)
    }

    /// Extract visible text of `row` with trailing spaces trimmed.
    pub fn row_text(&self, row: u16) -> String {
        self.inner.row_text(row, self.use_front)
    }

    /// Extract all rows joined with `'\n'`, each row right-trimmed of trailing spaces.
    pub fn to_plain_text(&self) -> String {
        self.inner.to_plain_text(self.use_front)
    }
}

mod sealed {
    pub trait Sealed {}
}

/// Opaque mutable grid handle bridging sealed TUI surfaces to [`crate::render::backends::tui::TuiRenderer`].
#[doc(hidden)]
pub struct TuiGridTarget<'a>(pub(crate) &'a mut cell_grid::DoubleCellGrid);

/// Sealed capability trait pairing any TUI surface with
/// [`crate::render::backends::tui::TuiRendererFactory`].
#[doc(hidden)]
pub trait TuiSurfaceAccess: sealed::Sealed + Surface {
    fn tui_options(&self) -> TuiOptions;
    fn cell_grid_target(&mut self) -> TuiGridTarget<'_>;
}
