use crate::render::font::ResolvedFontStack;
use crate::types::fixed::from_textflow;
use crate::types::{Fixed, Rect};
use crate::ui::widgets::ShapingPolicy;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::any::Any;
use core::cell::Cell;
use core::mem::size_of;

use textflow::TextFlow;
use textflow::bidi::{BaseDirection, BidiError};
use textflow::layout::{
    Alignment, LayoutError, LayoutLine, Overflow, TextSpacing, VisualRun, WrapMode,
};
use textflow::shaping::{CaretStop, FlowPoint, FontFeature, PositionedGlyph, Typeface};
use textflow::simple::{SimpleLayoutError, SimpleLayoutOptions};
use textflow::workspace::{
    LayoutLimits as FlowLayoutLimits, LayoutOutput as FlowLayoutOutput, TextWorkspace,
    WorkspaceCapacity, WorkspaceError,
};

/// Mirror describing `textflow::workspace::WorkspaceCapacity` in the `mirui`
/// namespace at `mirui::text::WorkspaceCapacity`.
#[doc(hidden)]
#[mirui::native(name = "WorkspaceCapacity", path = "text")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WorkspaceCapacityMirror {
    pub runs: usize,
    pub glyphs: usize,
    pub scratch_glyphs: usize,
    pub lines: usize,
}

impl From<WorkspaceCapacity> for WorkspaceCapacityMirror {
    #[inline]
    fn from(value: WorkspaceCapacity) -> Self {
        let WorkspaceCapacity {
            runs,
            glyphs,
            scratch_glyphs,
            lines,
        } = value;
        Self {
            runs,
            glyphs,
            scratch_glyphs,
            lines,
        }
    }
}

impl From<WorkspaceCapacityMirror> for WorkspaceCapacity {
    #[inline]
    fn from(value: WorkspaceCapacityMirror) -> Self {
        let WorkspaceCapacityMirror {
            runs,
            glyphs,
            scratch_glyphs,
            lines,
        } = value;
        Self {
            runs,
            glyphs,
            scratch_glyphs,
            lines,
        }
    }
}

impl crate::api::ApiType for WorkspaceCapacity {
    const TY: crate::api::TyRef = <WorkspaceCapacityMirror as crate::api::ApiType>::TY;
    const SLOTS: usize = <WorkspaceCapacityMirror as crate::api::ApiType>::SLOTS;
}

impl crate::api::ApiValue for WorkspaceCapacity {
    #[inline]
    fn read<A: crate::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        <WorkspaceCapacityMirror as crate::api::ApiValue>::read::<A>(cx, slots, base)
            .map(Into::into)
    }

    #[inline]
    fn write<A: crate::api::NativeAbi>(
        self,
        cx: &mut A::Cx<'_>,
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        <WorkspaceCapacityMirror as crate::api::ApiValue>::write::<A>(self.into(), cx, out)
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextLayoutLimits {
    pub text_bytes: usize,
    pub clusters: usize,
    pub glyphs: usize,
    pub lines: usize,
    pub fallback_faces: usize,
    pub cache_bytes: usize,
}

#[mirui::native]
impl TextLayoutLimits {
    pub const EMBEDDED: Self = Self {
        text_bytes: 2_048,
        clusters: 1_024,
        glyphs: 2_048,
        lines: 128,
        fallback_faces: 8,
        cache_bytes: 32 * 1_024,
    };

    pub const HOST: Self = Self {
        text_bytes: 4 * 1_024 * 1_024,
        clusters: 2_000_000,
        glyphs: 4_000_000,
        lines: 65_535,
        fallback_faces: 64,
        cache_bytes: 128 * 1_024 * 1_024,
    };

    pub const fn with_cache_bytes(mut self, cache_bytes: usize) -> Self {
        self.cache_bytes = cache_bytes;
        self
    }
}

#[mirui::native]
impl Default for TextLayoutLimits {
    fn default() -> Self {
        if cfg!(feature = "std") {
            Self::HOST
        } else {
            Self::EMBEDDED
        }
    }
}

/// Storage reserved for text layouts before the first layout pass.
///
/// Output capacities include retained layouts and the temporary output for the
/// next paragraph. A bounded cache rejects requests that exceed these counts.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TextLayoutCapacity {
    pub layout_slots: usize,
    pub measurements: usize,
    pub lines: usize,
    pub runs: usize,
    pub glyphs: usize,
    pub carets: usize,
    pub workspace: WorkspaceCapacity,
}

impl TextLayoutCapacity {
    pub(crate) fn checked_add(self, other: Self) -> Option<Self> {
        Some(Self {
            layout_slots: self.layout_slots.checked_add(other.layout_slots)?,
            measurements: self.measurements.checked_add(other.measurements)?,
            lines: self.lines.checked_add(other.lines)?,
            runs: self.runs.checked_add(other.runs)?,
            glyphs: self.glyphs.checked_add(other.glyphs)?,
            carets: self.carets.checked_add(other.carets)?,
            workspace: WorkspaceCapacity {
                runs: self.workspace.runs.max(other.workspace.runs),
                glyphs: self.workspace.glyphs.max(other.workspace.glyphs),
                scratch_glyphs: self
                    .workspace
                    .scratch_glyphs
                    .max(other.workspace.scratch_glyphs),
                lines: self.workspace.lines.max(other.workspace.lines),
            },
        })
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextLayoutBuffer {
    LayoutSlots,
    Measurements,
    Lines,
    Runs,
    Glyphs,
    Carets,
    WorkspaceRuns,
    WorkspaceGlyphs,
    WorkspaceScratchGlyphs,
    WorkspaceLines,
}

#[crate::component]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TextLayoutHandle {
    slot: u32,
    generation: u32,
}

/// Logical size of a laid-out paragraph before padding or transforms.
/// Glyphs may paint beyond this box.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TextMeasure {
    /// Largest line advance in logical pixels.
    pub width: Fixed,
    /// Sum of the line heights in logical pixels.
    pub height: Fixed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextLayoutError {
    Capacity {
        buffer: TextLayoutBuffer,
        required: usize,
        capacity: usize,
    },
    InUse,
    ConfigurationConflict,
    TextLimit {
        required: usize,
        limit: usize,
    },
    ClusterLimit {
        required: usize,
        limit: usize,
    },
    TypefaceLimit {
        required: usize,
        limit: usize,
    },
    CacheBudget {
        required: usize,
        budget: usize,
    },
    DimensionOverflow,
    Allocation,
    /// The active [`TextEngine`] does not support the requested paragraph option,
    /// shaping policy, text path, or Unicode sequence.
    UnsupportedCapability,
    Bidi(BidiError),
    Layout(LayoutError),
}

type WorkspaceSlot = Option<Box<dyn Any>>;

pub(crate) struct FullTextOps {
    reserve_bounded: fn(
        workspace: &mut WorkspaceSlot,
        limits: TextLayoutLimits,
        capacity: WorkspaceCapacity,
        non_workspace_bytes: usize,
    ) -> Result<(), TextLayoutError>,
    resident_bytes: fn(workspace: &WorkspaceSlot) -> usize,
    try_layout: fn(
        cache: &mut TextLayoutCache,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<LayoutOutput, AttemptError>,
}

static FULL_TEXT_OPS: FullTextOps = FullTextOps {
    reserve_bounded: full_reserve_bounded,
    resident_bytes: full_resident_bytes,
    try_layout: full_try_layout,
};

/// Paragraph layout engine selected for an [`crate::app::App`].
///
/// [`Self::FULL`] enables the complete Unicode bidirectional, line-breaking,
/// grapheme-segmentation, and shaping pipeline. [`Self::SIMPLE`] selects the
/// zero-table, zero-scratch left-to-right engine so embedded firmware that
/// only lays out single-scalar LTR text can dead-code-eliminate the full
/// Unicode tables and shaping workspace under link-time optimization.
#[derive(Clone, Copy)]
pub struct TextEngine {
    pub(crate) full: Option<&'static FullTextOps>,
}

impl TextEngine {
    /// Full Unicode bidirectional, line-breaking, and shaping engine.
    pub const FULL: Self = Self {
        full: Some(&FULL_TEXT_OPS),
    };

    /// Lightweight left-to-right engine with zero Unicode lookup tables and
    /// zero shaping workspace storage. Unsupported scripts, marks, bidi
    /// controls, `TextPath`, `Justify`, font features, and
    /// `ShapingPolicy::Required` fail closed with
    /// [`TextLayoutError::UnsupportedCapability`].
    pub const SIMPLE: Self = Self { full: None };

    /// Returns `true` when the full Unicode and complex-shaping engine is active.
    #[inline]
    pub const fn is_full(self) -> bool {
        self.full.is_some()
    }
}

impl Default for TextEngine {
    #[inline]
    fn default() -> Self {
        Self::FULL
    }
}

impl PartialEq for TextEngine {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.full.is_some() == other.full.is_some()
    }
}

impl Eq for TextEngine {}

impl core::fmt::Debug for TextEngine {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.full.is_some() {
            f.write_str("TextEngine::FULL")
        } else {
            f.write_str("TextEngine::SIMPLE")
        }
    }
}

/// Borrowed lines, runs, glyphs and caret stops for a prepared paragraph.
pub struct TextLayout<'a> {
    lines: &'a [LayoutLine],
    runs: &'a [VisualRun],
    glyphs: &'a [PositionedGlyph],
    carets: &'a [CaretStop],
    measure: TextMeasure,
}

impl TextLayout<'_> {
    pub const fn lines(&self) -> &[LayoutLine] {
        self.lines
    }

    pub(crate) const fn runs(&self) -> &[VisualRun] {
        self.runs
    }

    pub(crate) const fn glyphs(&self) -> &[PositionedGlyph] {
        self.glyphs
    }

    pub(crate) fn paragraph(&self) -> Result<textflow::layout::ParagraphLayout<'_>, LayoutError> {
        textflow::layout::ParagraphLayout::from_slices(
            self.lines,
            self.runs,
            self.glyphs,
            self.carets,
        )
    }

    pub const fn carets(&self) -> &[CaretStop] {
        self.carets
    }

    /// Logical paragraph size, independent of the selected raster strike.
    ///
    /// ```
    /// use mirui::text::{TextGeometryRead, TextMeasure};
    /// use mirui::types::Fixed;
    ///
    /// fn fits(text: &TextGeometryRead<'_>, width: Fixed) -> bool {
    ///     let size: TextMeasure = text.layout().measure();
    ///     size.width <= width
    /// }
    /// ```
    pub const fn measure(&self) -> TextMeasure {
        self.measure
    }

    pub fn runs_for(&self, line: LayoutLine) -> Option<&[VisualRun]> {
        let range = line.runs();
        self.runs.get(range.start as usize..range.end as usize)
    }

    pub fn glyphs_for(&self, run: VisualRun) -> Option<&[PositionedGlyph]> {
        let range = run.glyphs();
        self.glyphs.get(range.start as usize..range.end as usize)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct TextLayoutRequest<'a> {
    pub(crate) text: &'a str,
    pub(crate) max_width: i32,
    pub(crate) width: Option<i32>,
    pub(crate) max_lines: usize,
    pub(crate) line_height: i32,
    pub(crate) baseline: i32,
    pub(crate) direction: BaseDirection,
    pub(crate) wrap: WrapMode,
    pub(crate) alignment: Alignment,
    pub(crate) overflow: Overflow,
    pub(crate) spacing: TextSpacing,
    pub(crate) tab_stops: textflow::TabStops,
    pub(crate) features: &'a [FontFeature],
    pub(crate) line_widths: Option<&'a dyn textflow::layout::LineWidthProvider>,
    pub(crate) shaping: ShapingPolicy,
    pub(crate) language: Option<&'a str>,
    pub(crate) needs_carets: bool,
}

impl TextLayoutRequest<'_> {
    #[inline]
    pub(crate) const fn with_needs_carets(mut self, needs_carets: bool) -> Self {
        self.needs_carets = needs_carets;
        self
    }
}

#[derive(Clone, Copy)]
enum LayoutFonts<'a> {
    Stack(&'a ResolvedFontStack),
    #[cfg(test)]
    Typefaces(&'a [&'a dyn Typeface]),
    #[cfg(test)]
    GlyphSources(&'a [&'a dyn textflow::shaping::GlyphSource]),
}

impl LayoutFonts<'_> {
    #[inline]
    const fn len(self) -> usize {
        match self {
            Self::Stack(stack) => stack.len(),
            #[cfg(test)]
            Self::Typefaces(typefaces) => typefaces.len(),
            #[cfg(test)]
            Self::GlyphSources(sources) => sources.len(),
        }
    }
}

pub(crate) struct TextLayoutCache {
    engine: TextEngine,
    limits: TextLayoutLimits,
    bounded_capacity: Option<TextLayoutCapacity>,
    frame: u32,
    next_order: u64,
    entries: Vec<Option<LayoutEntry>>,
    slot_generations: Vec<u32>,
    measurements: Vec<MeasureEntry>,
    workspace: WorkspaceSlot,
    output_slots: OutputStarts,
    lines: Vec<LayoutLine>,
    runs: Vec<VisualRun>,
    glyphs: Vec<PositionedGlyph>,
    carets: Vec<CaretStop>,
}

impl TextLayoutCache {
    #[cfg_attr(target_os = "none", inline(always))]
    pub(crate) const fn new(limits: TextLayoutLimits, engine: TextEngine) -> Self {
        Self {
            engine,
            limits,
            bounded_capacity: None,
            frame: 0,
            next_order: 0,
            entries: Vec::new(),
            slot_generations: Vec::new(),
            measurements: Vec::new(),
            workspace: None,
            output_slots: OutputStarts::ZERO,
            lines: Vec::new(),
            runs: Vec::new(),
            glyphs: Vec::new(),
            carets: Vec::new(),
        }
    }

    /// Reserve all text-layout storage up front, then enforce the declared
    /// logical capacities. Failed construction drops the partial reservation.
    pub(crate) fn try_new_bounded(
        limits: TextLayoutLimits,
        capacity: TextLayoutCapacity,
        engine: TextEngine,
    ) -> Result<Self, TextLayoutError> {
        if capacity.layout_slots > u32::MAX as usize
            || capacity.lines > u32::MAX as usize
            || capacity.runs > u32::MAX as usize
            || capacity.glyphs > u32::MAX as usize
            || capacity.carets > u32::MAX as usize
        {
            return Err(TextLayoutError::DimensionOverflow);
        }
        let mut cache = Self::new(limits, engine);
        for (buffer, required) in [
            (CacheStorage::LayoutSlots, capacity.layout_slots),
            (CacheStorage::Measurements, capacity.measurements),
            (CacheStorage::Lines, capacity.lines),
            (CacheStorage::Runs, capacity.runs),
            (CacheStorage::Glyphs, capacity.glyphs),
            (CacheStorage::Carets, capacity.carets),
        ] {
            cache.reserve_buffer(buffer, required)?;
        }
        if let Some(full) = engine.full {
            let non_workspace = cache.non_workspace_bytes();
            (full.reserve_bounded)(
                &mut cache.workspace,
                limits,
                capacity.workspace,
                non_workspace,
            )?;
        }
        let required = cache.resident_bytes();
        if required > limits.cache_bytes {
            return Err(TextLayoutError::CacheBudget {
                required,
                budget: limits.cache_bytes,
            });
        }
        cache.bounded_capacity = Some(capacity);
        Ok(cache)
    }

    #[inline]
    pub(crate) const fn engine(&self) -> TextEngine {
        self.engine
    }

    #[inline]
    const fn emit_carets(&self, request: TextLayoutRequest<'_>) -> bool {
        self.engine.full.is_some() || request.needs_carets
    }

    pub(crate) fn is_in_use(&self) -> bool {
        self.frame != 0
            || !self.entries.is_empty()
            || !self.measurements.is_empty()
            || !self.lines.is_empty()
            || !self.runs.is_empty()
            || !self.glyphs.is_empty()
            || !self.carets.is_empty()
    }

    pub(super) fn trim_memory(&mut self) {
        if self.bounded_capacity.is_none() {
            *self = Self::new(self.limits(), self.engine);
        }
    }

    fn reserve_buffer(
        &mut self,
        buffer: CacheStorage,
        required: usize,
    ) -> Result<(), TextLayoutError> {
        let resident = self.resident_bytes();
        let budget = self.limits.cache_bytes;
        match buffer {
            CacheStorage::LayoutSlots => {
                reserve_capacity(&mut self.entries, required, resident, budget)?;
                let resident = self.resident_bytes();
                reserve_capacity(&mut self.slot_generations, required, resident, budget)
            }
            CacheStorage::Measurements => {
                reserve_capacity(&mut self.measurements, required, resident, budget)
            }
            CacheStorage::Lines => reserve_capacity(&mut self.lines, required, resident, budget),
            CacheStorage::Runs => reserve_capacity(&mut self.runs, required, resident, budget),
            CacheStorage::Glyphs => reserve_capacity(&mut self.glyphs, required, resident, budget),
            CacheStorage::Carets => reserve_capacity(&mut self.carets, required, resident, budget),
        }
    }

    fn check_bounded_capacity(
        &self,
        buffer: TextLayoutBuffer,
        required: usize,
    ) -> Result<(), TextLayoutError> {
        let Some(capacity) = self.bounded_capacity else {
            return Ok(());
        };
        let available = match buffer {
            TextLayoutBuffer::LayoutSlots => capacity.layout_slots,
            TextLayoutBuffer::Measurements => capacity.measurements,
            TextLayoutBuffer::Lines => capacity.lines,
            TextLayoutBuffer::Runs => capacity.runs,
            TextLayoutBuffer::Glyphs => capacity.glyphs,
            TextLayoutBuffer::Carets => capacity.carets,
            TextLayoutBuffer::WorkspaceRuns => capacity.workspace.runs,
            TextLayoutBuffer::WorkspaceGlyphs => capacity.workspace.glyphs,
            TextLayoutBuffer::WorkspaceScratchGlyphs => capacity.workspace.scratch_glyphs,
            TextLayoutBuffer::WorkspaceLines => capacity.workspace.lines,
        };
        if required > available {
            return Err(TextLayoutError::Capacity {
                buffer,
                required,
                capacity: available,
            });
        }
        Ok(())
    }

    pub(crate) const fn limits(&self) -> TextLayoutLimits {
        self.limits
    }

    pub(crate) const fn bounded_capacity(&self) -> Option<TextLayoutCapacity> {
        self.bounded_capacity
    }

    pub(crate) fn resident_bytes(&self) -> usize {
        let workspace_bytes = self
            .engine
            .full
            .map_or(0, |full| (full.resident_bytes)(&self.workspace));
        self.non_workspace_bytes().saturating_add(workspace_bytes)
    }

    fn non_workspace_bytes(&self) -> usize {
        vec_bytes(&self.entries)
            .saturating_add(vec_bytes(&self.slot_generations))
            .saturating_add(vec_bytes(&self.measurements))
            .saturating_add(vec_bytes(&self.lines))
            .saturating_add(vec_bytes(&self.runs))
            .saturating_add(vec_bytes(&self.glyphs))
            .saturating_add(vec_bytes(&self.carets))
    }

    #[cfg(test)]
    fn begin_frame(&mut self) {
        self.begin_frame_with_owner_filter(|_| true);
    }

    pub(crate) fn begin_frame_with_owner_filter(
        &mut self,
        mut keep_owner: impl FnMut(u64) -> bool,
    ) {
        if self.frame != 0 {
            let frame = self.frame;
            self.retain_cached(|owner, last_used| last_used == frame && keep_owner(owner));
        } else {
            self.retain_cached(|owner, _| keep_owner(owner));
        }
        self.frame = self.frame.wrapping_add(1).max(1);
    }

    fn entry(&self, handle: TextLayoutHandle) -> Option<&LayoutEntry> {
        let slot = handle.slot as usize;
        if self.slot_generations.get(slot).copied()? != handle.generation {
            return None;
        }
        self.entries.get(slot)?.as_ref()
    }

    pub(crate) fn get(&self, handle: TextLayoutHandle) -> Option<TextLayout<'_>> {
        self.read(self.entry(handle)?)
    }

    fn read(&self, entry: &LayoutEntry) -> Option<TextLayout<'_>> {
        Some(TextLayout {
            lines: self.lines.get(entry.lines.range())?,
            runs: self.runs.get(entry.runs.range())?,
            glyphs: self.glyphs.get(entry.glyphs.range())?,
            carets: self.carets.get(entry.carets.range())?,
            measure: entry.measure,
        })
    }

    /// Memoize relative physical ink for a layout and target scale. A new
    /// handle generation always starts empty, even when a slot is reused.
    pub(crate) fn raster_ink(
        &self,
        handle: TextLayoutHandle,
        scale: Fixed,
        measure: impl FnOnce(&TextLayout<'_>) -> Option<Rect>,
    ) -> Option<(TextMeasure, Rect)> {
        if scale <= Fixed::ZERO {
            return None;
        }
        let entry = self.entry(handle)?;
        let (previous, mut ink) = entry.ink.get();
        if previous != scale {
            ink = measure(&self.read(entry)?)?;
            entry.ink.set((scale, ink));
        }
        Some((entry.measure, ink))
    }

    pub(crate) fn get_matching(
        &self,
        handle: TextLayoutHandle,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
    ) -> Option<TextLayout<'_>> {
        let entry = self.entry(handle)?;
        if !entry.matches_key(LayoutKey::new(owner, font_fingerprint, request)) {
            return None;
        }
        self.read(entry)
    }

    pub(crate) fn entry_measure(&self, handle: TextLayoutHandle) -> Option<TextMeasure> {
        Some(self.entry(handle)?.measure)
    }

    pub(crate) fn entry_has_carets(&self, handle: TextLayoutHandle) -> bool {
        self.entry(handle).is_some_and(|entry| entry.has_carets)
    }

    pub(crate) fn unique_measurement(&self, owner: u64) -> Option<TextMeasure> {
        let frame = self.frame;
        let mut candidates = self
            .measurements
            .iter()
            .filter(|entry| entry.key.owner == owner && entry.last_used == frame);
        let entry = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        Some(entry.measure)
    }

    pub(crate) fn retire_owners(&mut self, mut should_retire: impl FnMut(u64) -> bool) {
        let mut removed_entry = false;
        for (slot, entry) in self.entries.iter_mut().enumerate() {
            let retire = entry
                .as_ref()
                .and_then(|entry| entry.key_owner())
                .is_some_and(&mut should_retire);
            if retire && entry.take().is_some() {
                self.slot_generations[slot] = self.slot_generations[slot].saturating_add(1);
                removed_entry = true;
            }
        }
        self.measurements
            .retain(|entry| !should_retire(entry.key.owner));
        if removed_entry {
            self.compact_outputs();
        }
    }

    // The caller certifies unchanged authored inputs and font resources. Width,
    // caret availability, and arena lifetime remain local cache checks,
    // including frame pinning.
    pub(crate) fn reuse_layout(
        &mut self,
        handle: TextLayoutHandle,
        owner: u64,
        width: i32,
        needs_carets: bool,
    ) -> Option<TextMeasure> {
        let slot = handle.slot as usize;
        if self.slot_generations.get(slot).copied()? != handle.generation {
            return None;
        }
        let entry = self.entries.get_mut(slot)?.as_mut()?;
        if entry.key_owner() != Some(owner) {
            return None;
        }
        if entry.width() == LayoutWidth::Constrained(width) {
            if needs_carets && !entry.has_carets {
                return None;
            }
            entry.last_used = self.frame;
            return Some(entry.measure);
        }
        // Single-line unwrapped width-reflow fast path: when container width
        // changes (for example contour-following scroll cards) while the text
        // still fits on one line without wrapping or clipping, shift positioned
        // glyph X origins in place by the exact horizontal alignment delta.
        // Callers requesting carets / `TextGeometry` fall back to full layout so
        // `LayoutLine::origin().x` and `CaretStop` positions stay exact.
        if !needs_carets
            && let Some(mut reflow) = entry.single_line_reflow()
            && width >= reflow.min_width
            && let Some(line_advance) = self
                .lines
                .get(entry.lines.start_usize())
                .copied()
                .map(LayoutLine::advance)
            && let Some(new_offset) = reflow.mode.offset(width, line_advance)
            && let Some(delta) = new_offset.checked_sub(reflow.offset_x)
        {
            if delta != 0 {
                let glyphs = self.glyphs.get_mut(entry.glyphs.range())?;
                for glyph in glyphs.iter() {
                    glyph.origin.x.checked_add(delta)?;
                }
                for glyph in glyphs.iter_mut() {
                    glyph.origin.x += delta;
                }
                reflow.offset_x = new_offset;
                entry.set_single_line_reflow(Some(reflow));
                entry.ink.set((Fixed::ZERO, Rect::ZERO));
                entry.has_carets = false;
            }
            entry.set_width(LayoutWidth::Constrained(width));
            entry.strip_key_to_owner();
            entry.last_used = self.frame;
            return Some(entry.measure);
        }
        None
    }

    pub(crate) fn reuse_measurement(&mut self, owner: u64) -> Option<TextMeasure> {
        // Multiple requests can coexist during reflow. Without an exact key,
        // only an unambiguous retained measurement can be reused.
        let mut candidates = self
            .measurements
            .iter_mut()
            .filter(|entry| entry.key.owner == owner);
        let entry = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        entry.last_used = self.frame;
        Some(entry.measure)
    }

    #[cfg(test)]
    pub(crate) fn measure(
        &mut self,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextMeasure, TextLayoutError> {
        let starts = self.output_starts();
        let result = self.run(request, LayoutFonts::Typefaces(typefaces));
        self.truncate_outputs(starts);
        result.map(|output| output.measure)
    }

    #[cfg(test)]
    pub(crate) fn measure_with_sources(
        &mut self,
        request: TextLayoutRequest<'_>,
        sources: &[&dyn textflow::shaping::GlyphSource],
    ) -> Result<TextMeasure, TextLayoutError> {
        let starts = self.output_starts();
        let result = self.run(request, LayoutFonts::GlyphSources(sources));
        self.truncate_outputs(starts);
        result.map(|output| output.measure)
    }

    pub(crate) fn measure_cached(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: &ResolvedFontStack,
    ) -> Result<TextMeasure, TextLayoutError> {
        self.measure_cached_with_slot(owner, font_fingerprint, request, fonts)
            .map(|(measure, _)| measure)
    }

    #[cfg(test)]
    pub(crate) fn measure_cached_typefaces(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextMeasure, TextLayoutError> {
        self.measure_cached_with_slot_inner(
            owner,
            font_fingerprint,
            request,
            LayoutFonts::Typefaces(typefaces),
        )
        .map(|(measure, _)| measure)
    }

    #[cfg(test)]
    pub(crate) fn measure_cached_with_slot_typefaces(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<(TextMeasure, Option<usize>), TextLayoutError> {
        self.measure_cached_with_slot_inner(
            owner,
            font_fingerprint,
            request,
            LayoutFonts::Typefaces(typefaces),
        )
    }

    pub(crate) fn measure_cached_with_slot(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: &ResolvedFontStack,
    ) -> Result<(TextMeasure, Option<usize>), TextLayoutError> {
        self.measure_cached_with_slot_inner(
            owner,
            font_fingerprint,
            request,
            LayoutFonts::Stack(fonts),
        )
    }

    fn measure_cached_with_slot_inner(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<(TextMeasure, Option<usize>), TextLayoutError> {
        let key = LayoutKey::new(owner, font_fingerprint, request);
        if let Some(entry) = self.measurements.iter_mut().find(|entry| entry.key == key) {
            entry.last_used = self.frame;
            return Ok((entry.measure, None));
        }
        let starts = self.output_starts();
        let output = match self.run(request, fonts) {
            Ok(output) => output,
            Err(error) => {
                self.truncate_outputs(starts);
                return Err(error);
            }
        };
        let measure = output.measure;
        let required = self.measurements.len().saturating_add(1);
        if let Err(error) = self
            .check_bounded_capacity(TextLayoutBuffer::Measurements, required)
            .and_then(|()| self.reserve_measurements(required))
        {
            self.truncate_outputs(starts);
            return Err(error);
        }
        self.measurements.push(MeasureEntry {
            key,
            measure,
            last_used: self.frame,
        });
        let staged_slot = self.try_stage_unconstrained(key, request, starts, measure);
        if staged_slot.is_none() {
            self.truncate_outputs(starts);
        }
        Ok((measure, staged_slot))
    }

    fn try_stage_unconstrained(
        &mut self,
        key: LayoutKey,
        request: TextLayoutRequest<'_>,
        starts: OutputStarts,
        measure: TextMeasure,
    ) -> Option<usize> {
        if self.frame == 0
            || request.width.is_some()
            || request.max_width != i32::MAX
            || request.line_widths.is_some()
            || request.spacing.letter != 0
            || request.spacing.word != 0
            || self.lines.len().saturating_sub(starts.lines) > 1
        {
            return None;
        }
        if !self.glyphs[starts.glyphs..]
            .iter()
            .all(|glyph| glyph.advance.x >= 0)
        {
            return None;
        }
        if self
            .entries
            .iter()
            .any(|entry| entry.as_ref().is_some_and(|e| e.matches_key(key)))
        {
            return None;
        }
        let vacant =
            self.entries.iter().enumerate().position(|(slot, entry)| {
                entry.is_none() && self.slot_generations[slot] < u32::MAX
            });
        if vacant.is_none() {
            let required = self.entries.len().saturating_add(1);
            if self
                .check_bounded_capacity(TextLayoutBuffer::LayoutSlots, required)
                .is_err()
                || self.reserve_entries(required).is_err()
                || self.reserve_slot_generations(required).is_err()
            {
                return None;
            }
        }
        let slot = vacant.unwrap_or(self.entries.len());
        let entry = LayoutEntry::new(
            Some(key),
            LayoutWidth::Staged,
            None,
            self.emit_carets(request),
            self.frame,
            self.next_order,
            SliceSpan::from_range(starts.lines..self.lines.len()),
            SliceSpan::from_range(starts.runs..self.runs.len()),
            SliceSpan::from_range(starts.glyphs..self.glyphs.len()),
            SliceSpan::from_range(starts.carets..self.carets.len()),
            measure,
        );
        self.next_order = self.next_order.wrapping_add(1);
        if slot == self.entries.len() {
            self.entries.push(Some(entry));
            self.slot_generations.push(0);
        } else {
            self.entries[slot] = Some(entry);
        }
        Some(slot)
    }

    pub(crate) fn discard_staged_slot(&mut self, slot: usize) {
        let Some(entry) = self.entries[slot].take() else {
            return;
        };
        self.slot_generations[slot] = self.slot_generations[slot].saturating_add(1);
        if entry.lines.end_usize() == self.lines.len()
            && entry.runs.end_usize() == self.runs.len()
            && entry.glyphs.end_usize() == self.glyphs.len()
            && entry.carets.end_usize() == self.carets.len()
        {
            self.lines.truncate(entry.lines.start_usize());
            self.runs.truncate(entry.runs.start_usize());
            self.glyphs.truncate(entry.glyphs.start_usize());
            self.carets.truncate(entry.carets.start_usize());
        } else {
            self.compact_outputs();
        }
    }

    fn can_promote_staged(
        &self,
        entry: &LayoutEntry,
        request: TextLayoutRequest<'_>,
        target_width: i32,
    ) -> bool {
        if (request.needs_carets && !entry.has_carets)
            || (!self.engine.is_full() && request.alignment == Alignment::Justify)
        {
            return false;
        }
        let line_count = entry.lines.len();
        if line_count > 1 || line_count > request.max_lines {
            return false;
        }
        if line_count == 0 {
            return true;
        }
        let advance = self.lines[entry.lines.start_usize()].advance();
        if advance > request.max_width || advance > target_width {
            return false;
        }
        // Ensure cumulative non-negative glyph advances cannot have crossed
        // `max_width` before any trailing-space adjustment.
        let mut sum_advance = 0i32;
        let mut all_ltr = true;
        for glyph in &self.glyphs[entry.glyphs.range()] {
            if glyph.advance.x < 0 {
                return false;
            }
            let Some(next) = sum_advance.checked_add(glyph.advance.x) else {
                return false;
            };
            sum_advance = next;
            if glyph.bidi_level != 0 {
                all_ltr = false;
            }
        }
        if sum_advance > request.max_width {
            return false;
        }
        if target_width == advance {
            return true;
        }
        match request.alignment {
            Alignment::Start | Alignment::Justify => {
                request.direction == BaseDirection::LeftToRight
                    || (request.direction == BaseDirection::Auto
                        && all_ltr
                        && !entry.glyphs.is_empty())
            }
            Alignment::End => request.direction == BaseDirection::RightToLeft,
            Alignment::Center => false,
        }
    }

    #[cfg(test)]
    pub(crate) fn layout(
        &mut self,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.layout_new(None, request, LayoutFonts::Typefaces(typefaces))
    }

    #[cfg(test)]
    pub(crate) fn layout_with_sources(
        &mut self,
        request: TextLayoutRequest<'_>,
        sources: &[&dyn textflow::shaping::GlyphSource],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.layout_new(None, request, LayoutFonts::GlyphSources(sources))
    }

    #[cfg(test)]
    pub(crate) fn layout_cached_typefaces(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.layout_cached_inner(
            owner,
            font_fingerprint,
            request,
            LayoutFonts::Typefaces(typefaces),
        )
    }

    #[cfg(test)]
    pub(crate) fn layout_cached_sources(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        sources: &[&dyn textflow::shaping::GlyphSource],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.layout_cached_inner(
            owner,
            font_fingerprint,
            request,
            LayoutFonts::GlyphSources(sources),
        )
    }

    #[cfg(test)]
    pub(crate) fn promote_staged_or_layout_cached_typefaces(
        &mut self,
        staged_slot: Option<usize>,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.promote_staged_or_layout_cached_inner(
            staged_slot,
            owner,
            font_fingerprint,
            request,
            LayoutFonts::Typefaces(typefaces),
        )
    }

    pub(crate) fn promote_staged_or_layout_cached(
        &mut self,
        staged_slot: Option<usize>,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: &ResolvedFontStack,
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.promote_staged_or_layout_cached_inner(
            staged_slot,
            owner,
            font_fingerprint,
            request,
            LayoutFonts::Stack(fonts),
        )
    }

    fn promote_staged_or_layout_cached_inner(
        &mut self,
        staged_slot: Option<usize>,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        if let Some(slot) = staged_slot
            && let Some(target_width) = request.width
            && request.line_widths.is_none()
            && request.spacing.letter == 0
            && request.spacing.word == 0
            && self
                .entries
                .get(slot)
                .and_then(Option::as_ref)
                .is_some_and(|entry| entry.width().is_staged())
        {
            let key = LayoutKey::new(owner, font_fingerprint, request);
            if let Some((existing_slot, entry)) =
                self.entries.iter_mut().enumerate().find_map(|(s, entry)| {
                    entry
                        .as_mut()
                        .filter(|entry| entry.matches_key(key))
                        .map(|entry| (s, entry))
                })
            {
                if entry.width().is_staged() {
                    entry.set_width(LayoutWidth::Unconstrained);
                }
                entry.last_used = self.frame;
                return Ok(TextLayoutHandle {
                    slot: existing_slot as u32,
                    generation: self.slot_generations[existing_slot],
                });
            }
            let promotable = self.entries[slot]
                .as_ref()
                .is_some_and(|entry| self.can_promote_staged(entry, request, target_width));
            if promotable {
                return Ok(self.promote_staged_slot(slot, key, request));
            }
            self.discard_staged_slot(slot);
            return self.layout_new(Some(key), request, fonts);
        }
        self.layout_cached_inner(owner, font_fingerprint, request, fonts)
    }

    fn promote_staged_slot(
        &mut self,
        slot: usize,
        key: LayoutKey,
        request: TextLayoutRequest<'_>,
    ) -> TextLayoutHandle {
        let reflow = self.entries[slot].as_ref().and_then(|entry| {
            compute_single_line_reflow(
                request,
                &self.lines[entry.lines.range()],
                &self.glyphs[entry.glyphs.range()],
            )
        });
        let entry = self.entries[slot].as_mut().unwrap();
        entry.set_key(Some(key));
        entry.set_width(LayoutWidth::from_option(request.width));
        entry.set_single_line_reflow(reflow);
        entry.last_used = self.frame;
        TextLayoutHandle {
            slot: slot as u32,
            generation: self.slot_generations[slot],
        }
    }

    pub(crate) fn layout_cached(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: &ResolvedFontStack,
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.layout_cached_inner(owner, font_fingerprint, request, LayoutFonts::Stack(fonts))
    }

    fn layout_cached_inner(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        let key = LayoutKey::new(owner, font_fingerprint, request);
        if let Some((slot, entry)) =
            self.entries
                .iter_mut()
                .enumerate()
                .find_map(|(slot, entry)| {
                    entry
                        .as_mut()
                        .filter(|entry| entry.matches_key(key))
                        .map(|entry| (slot, entry))
                })
        {
            if entry.width().is_staged() {
                entry.set_width(LayoutWidth::Unconstrained);
            }
            entry.last_used = self.frame;
            return Ok(TextLayoutHandle {
                slot: slot as u32,
                generation: self.slot_generations[slot],
            });
        }
        if let Some(target_width) = request.width
            && request.line_widths.is_none()
            && request.spacing.letter == 0
            && request.spacing.word == 0
        {
            let mut unconstrained = request;
            unconstrained.max_width = i32::MAX;
            unconstrained.width = None;
            let staged_key = LayoutKey::new(owner, font_fingerprint, unconstrained);
            if let Some(slot) = self.entries.iter().position(|entry| {
                entry
                    .as_ref()
                    .is_some_and(|entry| entry.width().is_staged() && entry.matches_key(staged_key))
            }) {
                let promotable = self.entries[slot]
                    .as_ref()
                    .is_some_and(|entry| self.can_promote_staged(entry, request, target_width));
                if promotable {
                    return Ok(self.promote_staged_slot(slot, key, request));
                }
                self.discard_staged_slot(slot);
            }
        }
        self.layout_new(Some(key), request, fonts)
    }

    fn layout_new(
        &mut self,
        key: Option<LayoutKey>,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.validate_request(request, fonts.len())?;
        let vacant =
            self.entries.iter().enumerate().position(|(slot, entry)| {
                entry.is_none() && self.slot_generations[slot] < u32::MAX
            });
        if vacant.is_none() {
            let required = self.entries.len().saturating_add(1);
            self.check_bounded_capacity(TextLayoutBuffer::LayoutSlots, required)?;
            self.reserve_entries(required)?;
            self.reserve_slot_generations(required)?;
        }
        let starts = self.output_starts();
        let output = match self.run(request, fonts) {
            Ok(output) => output,
            Err(error) => {
                self.truncate_outputs(starts);
                return Err(error);
            }
        };
        let slot = vacant.unwrap_or(self.entries.len());
        let single_line_reflow = compute_single_line_reflow(
            request,
            &self.lines[starts.lines..],
            &self.glyphs[starts.glyphs..],
        );
        let entry = LayoutEntry::new(
            key,
            LayoutWidth::from_option(request.width),
            single_line_reflow,
            self.emit_carets(request),
            self.frame,
            self.next_order,
            SliceSpan::from_range(starts.lines..self.lines.len()),
            SliceSpan::from_range(starts.runs..self.runs.len()),
            SliceSpan::from_range(starts.glyphs..self.glyphs.len()),
            SliceSpan::from_range(starts.carets..self.carets.len()),
            output.measure,
        );
        self.next_order = self.next_order.wrapping_add(1);
        if slot == self.entries.len() {
            self.entries.push(Some(entry));
            self.slot_generations.push(0);
        } else {
            self.entries[slot] = Some(entry);
        }
        Ok(TextLayoutHandle {
            slot: slot as u32,
            generation: self.slot_generations[slot],
        })
    }

    #[inline(never)]
    fn run(
        &mut self,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<LayoutOutput, TextLayoutError> {
        self.validate_request(request, fonts.len())?;
        self.prepare_output_slots(request);
        let starts = self.output_starts();
        match self.try_layout(request, fonts) {
            Ok(output) => Ok(output),
            Err(error) => self.run_retry_or_fail(request, fonts, starts, error),
        }
    }

    #[cold]
    #[inline(never)]
    fn run_retry_or_fail(
        &mut self,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
        mut starts: OutputStarts,
        mut error: AttemptError,
    ) -> Result<LayoutOutput, TextLayoutError> {
        let emit_carets = self.emit_carets(request);
        for _ in 0..16 {
            match error {
                AttemptError::Grow(kind, required) => {
                    self.truncate_outputs(starts);
                    self.grow(kind, required, emit_carets)?;
                }
                AttemptError::Public(public) => {
                    self.truncate_outputs(starts);
                    return Err(public);
                }
            }
            starts = self.output_starts();
            match self.try_layout(request, fonts) {
                Ok(output) => return Ok(output),
                Err(next) => error = next,
            }
        }
        match error {
            AttemptError::Grow(kind, required) => {
                self.truncate_outputs(starts);
                self.grow(kind, required, emit_carets)?;
                Err(TextLayoutError::DimensionOverflow)
            }
            AttemptError::Public(public) => {
                self.truncate_outputs(starts);
                Err(public)
            }
        }
    }

    fn try_layout(
        &mut self,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<LayoutOutput, AttemptError> {
        if let Some(full) = self.engine.full {
            (full.try_layout)(self, request, fonts)
        } else {
            self.try_layout_simple(request, fonts)
        }
    }

    fn try_layout_simple(
        &mut self,
        request: TextLayoutRequest<'_>,
        fonts: LayoutFonts<'_>,
    ) -> Result<LayoutOutput, AttemptError> {
        if request.shaping == ShapingPolicy::Required {
            return Err(AttemptError::Public(TextLayoutError::UnsupportedCapability));
        }
        match fonts {
            LayoutFonts::Stack(stack) => stack.with_glyph_sources(request.shaping, |sources| {
                self.try_layout_simple_sources(request, sources)
            }),
            #[cfg(test)]
            LayoutFonts::GlyphSources(sources) => self.try_layout_simple_sources(request, sources),
            #[cfg(test)]
            LayoutFonts::Typefaces(_) => {
                Err(AttemptError::Public(TextLayoutError::UnsupportedCapability))
            }
        }
    }

    fn try_layout_simple_sources(
        &mut self,
        request: TextLayoutRequest<'_>,
        sources: &[&dyn textflow::shaping::GlyphSource],
    ) -> Result<LayoutOutput, AttemptError> {
        let starts = self.output_starts();
        self.prepare_output_storage(starts)?;
        let mut options = SimpleLayoutOptions::new(request.max_width, request.line_height)
            .with_optional_width(request.width)
            .with_origin(FlowPoint {
                x: 0,
                y: request.baseline,
            })
            .with_wrap(request.wrap)
            .with_alignment(request.alignment)
            .with_overflow(request.overflow)
            .with_spacing(request.spacing)
            .with_tab_stops(request.tab_stops)
            .with_max_lines(request.max_lines)
            .with_direction(request.direction)
            .with_features(request.features);
        if let Some(widths) = request.line_widths {
            options = options.with_line_widths(widths);
        }
        let carets_out = if request.needs_carets {
            Some(&mut self.carets[starts.carets..])
        } else {
            None
        };
        let (counts, measure) = {
            let paragraph = textflow::simple::layout_into(
                request.text,
                sources,
                &options,
                &mut self.glyphs[starts.glyphs..],
                &mut self.runs[starts.runs..],
                &mut self.lines[starts.lines..],
                carets_out,
            )
            .map_err(map_simple_error)?;
            let visible = paragraph.lines();
            (
                visible_counts(visible),
                measure(visible, request.line_height)?,
            )
        };
        self.truncate_outputs(starts.add(counts));
        Ok(LayoutOutput { measure })
    }

    fn try_layout_full_typefaces(
        &mut self,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<LayoutOutput, AttemptError> {
        let starts = self.output_starts();
        self.prepare_output_storage(starts)?;
        let non_workspace = self.non_workspace_bytes();
        let workspace_budget =
            self.limits
                .cache_bytes
                .checked_sub(non_workspace)
                .ok_or(AttemptError::Public(TextLayoutError::CacheBudget {
                    required: self.resident_bytes(),
                    budget: self.limits.cache_bytes,
                }))?;

        let max_width = usize::try_from(request.max_width)
            .map_err(|_| AttemptError::Public(TextLayoutError::DimensionOverflow))?;
        let line_height = usize::try_from(request.line_height)
            .map_err(|_| AttemptError::Public(TextLayoutError::DimensionOverflow))?;
        let width = match request.width {
            Some(width) => Some(
                usize::try_from(width)
                    .map_err(|_| AttemptError::Public(TextLayoutError::DimensionOverflow))?,
            ),
            None => None,
        };
        if request.text.is_empty() || request.max_lines == 0 {
            if let Some(workspace) = self
                .workspace
                .as_deref_mut()
                .and_then(|any| any.downcast_mut::<TextWorkspace>())
            {
                workspace
                    .set_memory_limit(workspace_budget)
                    .map_err(|error| {
                        map_workspace(
                            error,
                            non_workspace,
                            self.limits.cache_bytes,
                            self.bounded_capacity.is_some(),
                        )
                    })?;
            }
            self.truncate_outputs(starts);
            return Ok(LayoutOutput {
                measure: TextMeasure::default(),
            });
        }
        let limits = self.limits;
        let workspace = self
            .workspace
            .get_or_insert_with(|| Box::new(TextWorkspace::new(flow_limits(limits))))
            .downcast_mut::<TextWorkspace>()
            .ok_or(AttemptError::Public(TextLayoutError::Allocation))?;
        workspace
            .set_memory_limit(workspace_budget)
            .map_err(|error| {
                map_workspace(
                    error,
                    non_workspace,
                    self.limits.cache_bytes,
                    self.bounded_capacity.is_some(),
                )
            })?;

        let mut flow = TextFlow::new(request.text, max_width)
            .with_line_height(line_height)
            .with_direction(request.direction)
            .with_features(request.features)
            .with_origin(FlowPoint {
                x: 0,
                y: request.baseline,
            })
            .with_wrap(request.wrap)
            .with_letter_spacing(request.spacing.letter)
            .with_word_spacing(request.spacing.word)
            .with_tab_stops(request.tab_stops)
            .with_alignment(request.alignment)
            .with_max_lines(request.max_lines)
            .with_overflow(request.overflow);
        if let Some(widths) = request.line_widths {
            flow = flow.with_line_widths(widths);
        }
        if let Some(width) = width {
            flow = flow.with_width(width);
        } else {
            flow = flow.without_width();
        }
        let (counts, measure) = {
            let mut output = FlowLayoutOutput::new(
                &mut self.glyphs[starts.glyphs..],
                &mut self.runs[starts.runs..],
                &mut self.lines[starts.lines..],
                &mut self.carets[starts.carets..],
            );
            let paragraph = flow
                .layout_into(typefaces, workspace, &mut output)
                .map_err(|error| {
                    map_workspace(
                        error,
                        non_workspace,
                        self.limits.cache_bytes,
                        self.bounded_capacity.is_some(),
                    )
                })?;
            let visible = paragraph.lines();
            (
                visible_counts(visible),
                measure(visible, request.line_height)?,
            )
        };
        self.truncate_outputs(starts.add(counts));
        Ok(LayoutOutput { measure })
    }

    fn validate_request(
        &self,
        request: TextLayoutRequest<'_>,
        typeface_count: usize,
    ) -> Result<(), TextLayoutError> {
        if request.text.len() > self.limits.text_bytes {
            return Err(TextLayoutError::TextLimit {
                required: request.text.len(),
                limit: self.limits.text_bytes,
            });
        }
        let clusters = request.text.chars().count();
        if clusters > self.limits.clusters {
            return Err(TextLayoutError::ClusterLimit {
                required: clusters,
                limit: self.limits.clusters,
            });
        }
        if typeface_count == 0 || typeface_count > self.limits.fallback_faces {
            return Err(TextLayoutError::TypefaceLimit {
                required: typeface_count,
                limit: self.limits.fallback_faces,
            });
        }
        if request.max_width < 0 || request.line_height < 0 {
            return Err(TextLayoutError::DimensionOverflow);
        }
        Ok(())
    }

    fn prepare_output_storage(&mut self, starts: OutputStarts) -> Result<(), AttemptError> {
        if self.bounded_capacity.is_none() {
            let req_glyphs = starts.glyphs.checked_add(self.output_slots.glyphs);
            let req_runs = starts.runs.checked_add(self.output_slots.runs);
            let req_lines = starts.lines.checked_add(self.output_slots.lines);
            let req_carets = starts.carets.checked_add(self.output_slots.carets);
            if let (Some(g), Some(r), Some(l), Some(c)) =
                (req_glyphs, req_runs, req_lines, req_carets)
                && g <= self.glyphs.capacity()
                && r <= self.runs.capacity()
                && l <= self.lines.capacity()
                && c <= self.carets.capacity()
            {
                self.glyphs.resize(g, PositionedGlyph::default());
                self.runs.resize(r, VisualRun::empty());
                self.lines.resize(l, LayoutLine::empty());
                self.carets.resize(c, CaretStop::default());
                return Ok(());
            }
        }
        self.prepare_output_storage_slow(starts)
    }

    #[cold]
    #[inline(never)]
    fn prepare_output_storage_slow(&mut self, starts: OutputStarts) -> Result<(), AttemptError> {
        self.resize_output(BufferKind::PositionedGlyphs, starts.glyphs)?;
        self.resize_output(BufferKind::VisualRuns, starts.runs)?;
        self.resize_output(BufferKind::LayoutLines, starts.lines)?;
        self.resize_output(BufferKind::Carets, starts.carets)?;
        Ok(())
    }

    fn resize_output(&mut self, kind: BufferKind, start: usize) -> Result<(), AttemptError> {
        let slots = self.output_slots.get(kind);
        let required = start
            .checked_add(slots)
            .ok_or(AttemptError::Public(TextLayoutError::DimensionOverflow))?;
        self.ensure(kind, required).map_err(AttemptError::Public)
    }

    #[cold]
    #[inline(never)]
    fn grow(
        &mut self,
        kind: BufferKind,
        required: usize,
        emit_carets: bool,
    ) -> Result<(), TextLayoutError> {
        let limit = kind.limit(self.limits);
        if required > limit {
            return Err(kind.limit_error(required, limit));
        }
        let next = if self.bounded_capacity.is_some() {
            required
        } else {
            let current = self.output_slots.get(kind);
            required.max(current.saturating_mul(2)).min(limit)
        };
        self.output_slots.set(kind, next);
        if self.bounded_capacity.is_none() {
            if matches!(kind, BufferKind::LayoutLines) {
                let runs_limit = BufferKind::VisualRuns.limit(self.limits);
                if self.output_slots.runs < next {
                    self.output_slots.runs = next.min(runs_limit);
                }
            }
            if emit_carets && matches!(kind, BufferKind::LayoutLines | BufferKind::PositionedGlyphs)
            {
                let carets_limit = BufferKind::Carets.limit(self.limits);
                let needed_carets = self
                    .output_slots
                    .glyphs
                    .saturating_add(self.output_slots.lines)
                    .min(carets_limit);
                if self.output_slots.carets < needed_carets {
                    self.output_slots.carets = needed_carets;
                }
            }
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn ensure(&mut self, kind: BufferKind, required: usize) -> Result<(), TextLayoutError> {
        self.check_bounded_capacity(kind.into(), required)?;
        let resident = self.resident_bytes();
        match kind {
            BufferKind::PositionedGlyphs => reserve_slots(
                &mut self.glyphs,
                required,
                PositionedGlyph::default(),
                resident,
                self.limits.cache_bytes,
            ),
            BufferKind::VisualRuns => reserve_slots(
                &mut self.runs,
                required,
                VisualRun::empty(),
                resident,
                self.limits.cache_bytes,
            ),
            BufferKind::LayoutLines => reserve_slots(
                &mut self.lines,
                required,
                LayoutLine::empty(),
                resident,
                self.limits.cache_bytes,
            ),
            BufferKind::Carets => reserve_slots(
                &mut self.carets,
                required,
                CaretStop::default(),
                resident,
                self.limits.cache_bytes,
            ),
        }
    }

    fn prepare_output_slots(&mut self, request: TextLayoutRequest<'_>) {
        let text = request.text;
        let is_ascii = text.is_ascii();
        let clusters = if is_ascii {
            text.len()
        } else {
            text.chars().count()
        };
        let single_line = (request.wrap == WrapMode::NoWrap || request.max_lines == 1)
            && !text.as_bytes().contains(&b'\n');
        let ellipsis_slack = usize::from(request.overflow == Overflow::Ellipsis) * 3;
        let glyphs = if is_ascii {
            clusters
                .saturating_add(ellipsis_slack)
                .min(self.limits.glyphs)
        } else {
            clusters
                .saturating_add(clusters / 4)
                .saturating_add(ellipsis_slack)
                .min(self.limits.glyphs)
        };
        let lines = if clusters == 0 {
            0
        } else if single_line {
            1.min(self.limits.lines)
        } else {
            let newlines = text
                .as_bytes()
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                .saturating_add(1);
            request
                .max_lines
                .min(clusters)
                .min(newlines.max(4))
                .max(1)
                .min(self.limits.lines)
        };
        let runs = if clusters == 0 {
            0
        } else if is_ascii {
            lines.min(self.limits.glyphs)
        } else {
            lines
                .saturating_mul(2)
                .min(clusters.max(1))
                .min(self.limits.glyphs)
        };
        let carets = if self.emit_carets(request) {
            glyphs
                .saturating_add(lines)
                .min(self.limits.glyphs.saturating_add(self.limits.lines))
        } else {
            0
        };
        self.output_slots = OutputStarts {
            lines,
            runs,
            glyphs,
            carets,
        };
        if let Some(capacity) = self.bounded_capacity {
            let starts = self.output_starts();
            self.output_slots.lines = self
                .output_slots
                .lines
                .min(capacity.lines.saturating_sub(starts.lines));
            self.output_slots.runs = self
                .output_slots
                .runs
                .min(capacity.runs.saturating_sub(starts.runs));
            self.output_slots.glyphs = self
                .output_slots
                .glyphs
                .min(capacity.glyphs.saturating_sub(starts.glyphs));
            self.output_slots.carets = self
                .output_slots
                .carets
                .min(capacity.carets.saturating_sub(starts.carets));
        }
    }

    fn reserve_entries(&mut self, required: usize) -> Result<(), TextLayoutError> {
        let resident = self.resident_bytes();
        reserve_capacity(
            &mut self.entries,
            required,
            resident,
            self.limits.cache_bytes,
        )
    }

    fn reserve_slot_generations(&mut self, required: usize) -> Result<(), TextLayoutError> {
        let resident = self.resident_bytes();
        reserve_capacity(
            &mut self.slot_generations,
            required,
            resident,
            self.limits.cache_bytes,
        )
    }

    fn reserve_measurements(&mut self, required: usize) -> Result<(), TextLayoutError> {
        let resident = self.resident_bytes();
        reserve_capacity(
            &mut self.measurements,
            required,
            resident,
            self.limits.cache_bytes,
        )
    }

    fn retain_cached(&mut self, mut keep_owner: impl FnMut(u64, u32) -> bool) {
        let mut removed_entry = false;
        for (slot, entry) in self.entries.iter_mut().enumerate() {
            let keep = entry
                .as_ref()
                .filter(|entry| !entry.width().is_staged())
                .and_then(|entry| entry.key_owner().map(|owner| (owner, entry.last_used)))
                .is_some_and(|(owner, last_used)| keep_owner(owner, last_used));
            if !keep && entry.take().is_some() {
                self.slot_generations[slot] = self.slot_generations[slot].saturating_add(1);
                removed_entry = true;
            }
        }
        self.measurements
            .retain(|entry| keep_owner(entry.key.owner, entry.last_used));
        if removed_entry {
            self.compact_outputs();
        }
    }

    fn compact_outputs(&mut self) {
        if self.next_order < u64::MAX / 2 {
            let (mut live_l, mut live_r, mut live_g, mut live_c) = (0usize, 0usize, 0usize, 0usize);
            let (mut max_l, mut max_r, mut max_g, mut max_c) = (0usize, 0usize, 0usize, 0usize);
            for entry in self.entries.iter().flatten() {
                live_l += entry.lines.len();
                live_r += entry.runs.len();
                live_g += entry.glyphs.len();
                live_c += entry.carets.len();
                max_l = max_l.max(entry.lines.end_usize());
                max_r = max_r.max(entry.runs.end_usize());
                max_g = max_g.max(entry.glyphs.end_usize());
                max_c = max_c.max(entry.carets.end_usize());
            }
            if live_l == max_l && live_r == max_r && live_g == max_g && live_c == max_c {
                self.lines.truncate(max_l);
                self.runs.truncate(max_r);
                self.glyphs.truncate(max_g);
                self.carets.truncate(max_c);
                return;
            }
        }
        let mut lines = 0;
        let mut runs = 0;
        let mut glyphs = 0;
        let mut carets = 0;
        let mut compacted_order = 0;
        let mut last_source_order = None;
        loop {
            let next = self
                .entries
                .iter()
                .enumerate()
                .filter_map(|(slot, entry)| {
                    let entry = entry.as_ref()?;
                    if last_source_order.is_some_and(|last| entry.order <= last) {
                        return None;
                    }
                    Some((slot, entry.order))
                })
                .min_by_key(|(_, order)| *order);
            let Some((slot, source_order)) = next else {
                break;
            };
            let entry = self.entries[slot].as_ref().unwrap();
            let old_lines = entry.lines.range();
            let old_runs = entry.runs.range();
            let old_glyphs = entry.glyphs.range();
            let old_carets = entry.carets.range();
            let line_count = old_lines.len();
            let run_count = old_runs.len();
            let glyph_count = old_glyphs.len();
            let caret_count = old_carets.len();
            if old_lines.start != lines {
                self.lines.copy_within(old_lines, lines);
            }
            if old_runs.start != runs {
                self.runs.copy_within(old_runs, runs);
            }
            if old_glyphs.start != glyphs {
                self.glyphs.copy_within(old_glyphs, glyphs);
            }
            if old_carets.start != carets {
                self.carets.copy_within(old_carets, carets);
            }
            let entry = self.entries[slot].as_mut().unwrap();
            entry.lines = SliceSpan::from_range(lines..lines + line_count);
            entry.runs = SliceSpan::from_range(runs..runs + run_count);
            entry.glyphs = SliceSpan::from_range(glyphs..glyphs + glyph_count);
            entry.carets = SliceSpan::from_range(carets..carets + caret_count);
            entry.order = compacted_order;
            lines += line_count;
            runs += run_count;
            glyphs += glyph_count;
            carets += caret_count;
            compacted_order += 1;
            last_source_order = Some(source_order);
        }
        self.lines.truncate(lines);
        self.runs.truncate(runs);
        self.glyphs.truncate(glyphs);
        self.carets.truncate(carets);
        self.next_order = compacted_order;
    }

    fn output_starts(&self) -> OutputStarts {
        OutputStarts {
            lines: self.lines.len(),
            runs: self.runs.len(),
            glyphs: self.glyphs.len(),
            carets: self.carets.len(),
        }
    }

    fn truncate_outputs(&mut self, starts: OutputStarts) {
        self.lines.truncate(starts.lines);
        self.runs.truncate(starts.runs);
        self.glyphs.truncate(starts.glyphs);
        self.carets.truncate(starts.carets);
    }
}

#[cfg(test)]
impl Default for TextLayoutCache {
    fn default() -> Self {
        Self::new(TextLayoutLimits::default(), TextEngine::FULL)
    }
}

const fn flow_limits(limits: TextLayoutLimits) -> FlowLayoutLimits {
    FlowLayoutLimits {
        text_bytes: limits.text_bytes,
        runs: limits.clusters,
        glyphs: limits.glyphs,
        scratch_glyphs: limits.glyphs,
        lines: limits.lines,
        memory_bytes: limits.cache_bytes,
    }
}

fn full_reserve_bounded(
    workspace: &mut WorkspaceSlot,
    limits: TextLayoutLimits,
    capacity: WorkspaceCapacity,
    non_workspace_bytes: usize,
) -> Result<(), TextLayoutError> {
    let remaining = limits.cache_bytes.checked_sub(non_workspace_bytes).ok_or(
        TextLayoutError::CacheBudget {
            required: non_workspace_bytes,
            budget: limits.cache_bytes,
        },
    )?;
    let mut ws = Box::new(TextWorkspace::new(flow_limits(limits)));
    ws.set_memory_limit(remaining)
        .map_err(|error| map_workspace_error(error, non_workspace_bytes, limits.cache_bytes))?;
    ws.reserve_bounded(capacity)
        .map_err(|error| map_workspace_error(error, non_workspace_bytes, limits.cache_bytes))?;
    *workspace = Some(ws);
    Ok(())
}

fn full_resident_bytes(workspace: &WorkspaceSlot) -> usize {
    workspace
        .as_deref()
        .and_then(|any| any.downcast_ref::<TextWorkspace>())
        .map_or(0, TextWorkspace::resident_bytes)
}

fn full_try_layout(
    cache: &mut TextLayoutCache,
    request: TextLayoutRequest<'_>,
    fonts: LayoutFonts<'_>,
) -> Result<LayoutOutput, AttemptError> {
    match fonts {
        LayoutFonts::Stack(stack) => {
            stack.with_typefaces(request.language, request.shaping, |typefaces| {
                cache.try_layout_full_typefaces(request, typefaces)
            })
        }
        #[cfg(test)]
        LayoutFonts::Typefaces(typefaces) => cache.try_layout_full_typefaces(request, typefaces),
        #[cfg(test)]
        LayoutFonts::GlyphSources(_) => {
            Err(AttemptError::Public(TextLayoutError::UnsupportedCapability))
        }
    }
}

#[derive(Clone, Copy)]
struct OutputStarts {
    lines: usize,
    runs: usize,
    glyphs: usize,
    carets: usize,
}

impl OutputStarts {
    const ZERO: Self = Self {
        lines: 0,
        runs: 0,
        glyphs: 0,
        carets: 0,
    };

    fn add(self, counts: Self) -> Self {
        Self {
            lines: self.lines + counts.lines,
            runs: self.runs + counts.runs,
            glyphs: self.glyphs + counts.glyphs,
            carets: self.carets + counts.carets,
        }
    }

    const fn get(self, kind: BufferKind) -> usize {
        match kind {
            BufferKind::PositionedGlyphs => self.glyphs,
            BufferKind::VisualRuns => self.runs,
            BufferKind::LayoutLines => self.lines,
            BufferKind::Carets => self.carets,
        }
    }

    fn set(&mut self, kind: BufferKind, required: usize) {
        match kind {
            BufferKind::PositionedGlyphs => self.glyphs = required,
            BufferKind::VisualRuns => self.runs = required,
            BufferKind::LayoutLines => self.lines = required,
            BufferKind::Carets => self.carets = required,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LayoutWidth {
    Unconstrained,
    Staged,
    Constrained(i32),
}

impl LayoutWidth {
    const fn from_option(width: Option<i32>) -> Self {
        match width {
            Some(width) => Self::Constrained(width),
            None => Self::Unconstrained,
        }
    }

    const fn is_staged(self) -> bool {
        matches!(self, Self::Staged)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ReflowAlign {
    Zero,
    Center,
    End,
}

impl ReflowAlign {
    #[inline]
    const fn offset(self, width: i32, line_advance: i32) -> Option<i32> {
        let Some(remaining) = width.checked_sub(line_advance) else {
            return None;
        };
        Some(match self {
            Self::Zero => 0,
            Self::Center => remaining / 2,
            Self::End => remaining,
        })
    }
}

#[derive(Clone, Copy)]
struct SingleLineReflow {
    mode: ReflowAlign,
    min_width: i32,
    offset_x: i32,
}

fn compute_single_line_reflow(
    request: TextLayoutRequest<'_>,
    lines: &[LayoutLine],
    glyphs: &[PositionedGlyph],
) -> Option<SingleLineReflow> {
    let old_width = request.width?;
    if request.line_widths.is_some()
        || request.overflow != Overflow::Clip
        || request.alignment == Alignment::Justify
        || request.max_lines == 0
        || request.spacing.letter != 0
        || request.spacing.word != 0
        || lines.len() != 1
        || glyphs.is_empty()
    {
        return None;
    }
    let line = lines[0];
    if line.text().start != 0 || line.text().end as usize != request.text.len() {
        return None;
    }
    if request
        .text
        .as_bytes()
        .iter()
        .any(|&b| matches!(b, b'\n' | b'\r' | b'\t'))
        || request
            .text
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace)
    {
        return None;
    }
    let mut sum_advance = 0i32;
    for glyph in glyphs {
        if glyph.advance.x < 0 || glyph.bidi_level != 0 {
            return None;
        }
        sum_advance = sum_advance.checked_add(glyph.advance.x)?;
    }
    let line_advance = line.advance();
    let min_width = line_advance.max(sum_advance);
    if min_width < 0 || min_width > old_width || min_width > request.max_width {
        return None;
    }
    let rtl = request.direction == BaseDirection::RightToLeft;
    let mode = match (request.alignment, rtl) {
        (Alignment::Start, false) | (Alignment::End, true) => ReflowAlign::Zero,
        (Alignment::Center, _) => ReflowAlign::Center,
        (Alignment::End, false) | (Alignment::Start, true) => ReflowAlign::End,
        (Alignment::Justify, _) => return None,
    };
    let expected_offset = mode.offset(old_width, line_advance)?;
    if expected_offset != line.origin().x {
        return None;
    }
    Some(SingleLineReflow {
        mode,
        min_width,
        offset_x: expected_offset,
    })
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct SliceSpan {
    start: u32,
    end: u32,
}

impl SliceSpan {
    #[inline]
    fn from_range(range: core::ops::Range<usize>) -> Self {
        let start = u32::try_from(range.start).expect("text layout span start fits u32");
        let end = u32::try_from(range.end).expect("text layout span end fits u32");
        Self { start, end }
    }

    #[inline]
    const fn start_usize(self) -> usize {
        self.start as usize
    }

    #[inline]
    const fn end_usize(self) -> usize {
        self.end as usize
    }

    #[inline]
    const fn range(self) -> core::ops::Range<usize> {
        self.start as usize..self.end as usize
    }

    #[inline]
    const fn len(self) -> usize {
        self.end.saturating_sub(self.start) as usize
    }

    #[inline]
    const fn is_empty(self) -> bool {
        self.start == self.end
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum EntryKeyKind {
    None,
    OwnerOnly,
    Full,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum WidthKind {
    Unconstrained,
    Staged,
    Constrained,
}

struct LayoutEntry {
    // Zero is never a target scale. The layout key already covers the font
    // identities, revisions, text and paragraph geometry.
    ink: Cell<(Fixed, Rect)>,
    key_owner: u64,
    key_first: u64,
    key_second: u64,
    order: u64,
    lines: SliceSpan,
    runs: SliceSpan,
    glyphs: SliceSpan,
    carets: SliceSpan,
    measure: TextMeasure,
    last_used: u32,
    width_px: i32,
    reflow_min_width: i32,
    reflow_offset_x: i32,
    key_kind: EntryKeyKind,
    width_kind: WidthKind,
    reflow_mode: Option<ReflowAlign>,
    has_carets: bool,
}

// Keep each cache slot within the 120-byte budget on both 32-bit MCUs and 64-bit hosts.
const _: () = assert!(core::mem::size_of::<Option<LayoutEntry>>() <= 120);

impl LayoutEntry {
    #[allow(clippy::too_many_arguments)]
    fn new(
        key: Option<LayoutKey>,
        width: LayoutWidth,
        reflow: Option<SingleLineReflow>,
        has_carets: bool,
        last_used: u32,
        order: u64,
        lines: SliceSpan,
        runs: SliceSpan,
        glyphs: SliceSpan,
        carets: SliceSpan,
        measure: TextMeasure,
    ) -> Self {
        let (key_kind, key_owner, key_first, key_second) = match key {
            Some(key) => (EntryKeyKind::Full, key.owner, key.first, key.second),
            None => (EntryKeyKind::None, 0, 0, 0),
        };
        let (width_kind, width_px) = match width {
            LayoutWidth::Unconstrained => (WidthKind::Unconstrained, 0),
            LayoutWidth::Staged => (WidthKind::Staged, 0),
            LayoutWidth::Constrained(px) => (WidthKind::Constrained, px),
        };
        let (reflow_mode, reflow_min_width, reflow_offset_x) = match reflow {
            Some(r) => (Some(r.mode), r.min_width, r.offset_x),
            None => (None, 0, 0),
        };
        Self {
            ink: Cell::new((Fixed::ZERO, Rect::ZERO)),
            key_owner,
            key_first,
            key_second,
            order,
            lines,
            runs,
            glyphs,
            carets,
            measure,
            last_used,
            width_px,
            reflow_min_width,
            reflow_offset_x,
            key_kind,
            width_kind,
            reflow_mode,
            has_carets,
        }
    }

    #[inline]
    const fn key_owner(&self) -> Option<u64> {
        match self.key_kind {
            EntryKeyKind::None => None,
            EntryKeyKind::OwnerOnly | EntryKeyKind::Full => Some(self.key_owner),
        }
    }

    #[inline]
    fn matches_key(&self, expected: LayoutKey) -> bool {
        self.key_kind == EntryKeyKind::Full
            && self.key_owner == expected.owner
            && self.key_first == expected.first
            && self.key_second == expected.second
    }

    #[inline]
    fn set_key(&mut self, key: Option<LayoutKey>) {
        match key {
            Some(key) => {
                self.key_kind = EntryKeyKind::Full;
                self.key_owner = key.owner;
                self.key_first = key.first;
                self.key_second = key.second;
            }
            None => {
                self.key_kind = EntryKeyKind::None;
            }
        }
    }

    #[inline]
    fn strip_key_to_owner(&mut self) {
        if self.key_kind == EntryKeyKind::Full {
            self.key_kind = EntryKeyKind::OwnerOnly;
        }
    }

    #[inline]
    const fn width(&self) -> LayoutWidth {
        match self.width_kind {
            WidthKind::Unconstrained => LayoutWidth::Unconstrained,
            WidthKind::Staged => LayoutWidth::Staged,
            WidthKind::Constrained => LayoutWidth::Constrained(self.width_px),
        }
    }

    #[inline]
    fn set_width(&mut self, width: LayoutWidth) {
        match width {
            LayoutWidth::Unconstrained => self.width_kind = WidthKind::Unconstrained,
            LayoutWidth::Staged => self.width_kind = WidthKind::Staged,
            LayoutWidth::Constrained(px) => {
                self.width_kind = WidthKind::Constrained;
                self.width_px = px;
            }
        }
    }

    #[inline]
    const fn single_line_reflow(&self) -> Option<SingleLineReflow> {
        match self.reflow_mode {
            Some(mode) => Some(SingleLineReflow {
                mode,
                min_width: self.reflow_min_width,
                offset_x: self.reflow_offset_x,
            }),
            None => None,
        }
    }

    #[inline]
    fn set_single_line_reflow(&mut self, reflow: Option<SingleLineReflow>) {
        match reflow {
            Some(r) => {
                self.reflow_mode = Some(r.mode);
                self.reflow_min_width = r.min_width;
                self.reflow_offset_x = r.offset_x;
            }
            None => {
                self.reflow_mode = None;
            }
        }
    }
}

struct MeasureEntry {
    key: LayoutKey,
    measure: TextMeasure,
    last_used: u32,
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct LayoutKey {
    owner: u64,
    first: u64,
    second: u64,
}

impl LayoutKey {
    fn new(owner: u64, font_fingerprint: u64, request: TextLayoutRequest<'_>) -> Self {
        let mut hash = Fingerprint::new();
        hash.write(request.text.as_bytes());
        hash.write_i32(request.max_width);
        hash.write_i32(request.width.unwrap_or(i32::MIN));
        hash.write_usize(request.max_lines);
        hash.write_i32(request.line_height);
        hash.write_i32(request.baseline);
        hash.write_u8(match request.direction {
            BaseDirection::Auto => 0,
            BaseDirection::LeftToRight => 1,
            BaseDirection::RightToLeft => 2,
        });
        hash.write_u8(match request.wrap {
            WrapMode::NoWrap => 0,
            WrapMode::Word => 1,
            WrapMode::Grapheme => 2,
            WrapMode::WordOrGrapheme => 3,
        });
        hash.write_u8(match request.alignment {
            Alignment::Start => 0,
            Alignment::Center => 1,
            Alignment::End => 2,
            Alignment::Justify => 3,
        });
        hash.write_u8(match request.overflow {
            Overflow::Clip => 0,
            Overflow::Ellipsis => 1,
        });
        hash.write_i32(request.spacing.letter);
        hash.write_i32(request.spacing.word);
        hash.write_usize(
            request
                .tab_stops
                .step()
                .map_or(0, core::num::NonZeroUsize::get),
        );
        hash.write_usize(request.features.len());
        for feature in request.features {
            hash.write(&feature.tag);
            hash.write_u32(feature.value);
            hash.write_u32(feature.range.start);
            hash.write_u32(feature.range.end);
        }
        if let Some(widths) = request.line_widths {
            hash.write_u8(1);
            let line_count = widths.line_count().min(request.max_lines);
            hash.write_usize(line_count);
            for line in 0..line_count {
                hash.write_usize(widths.width(line).unwrap_or(usize::MAX));
            }
        } else {
            hash.write_u8(0);
            hash.write_usize(0);
        }
        hash.write_u8(match request.shaping {
            ShapingPolicy::Auto => 0,
            ShapingPolicy::Simple => 1,
            ShapingPolicy::Required => 2,
        });
        if let Some(language) = request.language {
            hash.write_u8(1);
            hash.write_usize(language.len());
            hash.write(language.as_bytes());
        } else {
            hash.write_u8(0);
        }
        hash.write_u8(u8::from(request.needs_carets));
        hash.write_u64(font_fingerprint);
        Self {
            owner,
            first: hash.first,
            second: hash.second,
        }
    }
}

struct Fingerprint {
    first: u64,
    second: u64,
}

impl Fingerprint {
    const fn new() -> Self {
        Self {
            first: 0xcbf2_9ce4_8422_2325,
            second: 0x8422_2325_cbf2_9ce4,
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.first ^= u64::from(*byte);
            self.first = self.first.wrapping_mul(0x100_0000_01b3);
            self.second ^= u64::from(*byte);
            self.second = self.second.wrapping_mul(0x9e37_79b1_85eb_ca87);
        }
    }

    fn write_u8(&mut self, value: u8) {
        self.write(&[value]);
    }

    fn write_u32(&mut self, value: u32) {
        self.write(&value.to_le_bytes());
    }

    fn write_u64(&mut self, value: u64) {
        self.write(&value.to_le_bytes());
    }

    fn write_i32(&mut self, value: i32) {
        self.write(&value.to_le_bytes());
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
}

struct LayoutOutput {
    measure: TextMeasure,
}

enum AttemptError {
    Grow(BufferKind, usize),
    Public(TextLayoutError),
}

#[derive(Clone, Copy)]
enum BufferKind {
    PositionedGlyphs,
    VisualRuns,
    LayoutLines,
    Carets,
}

#[derive(Clone, Copy)]
enum CacheStorage {
    LayoutSlots,
    Measurements,
    Lines,
    Runs,
    Glyphs,
    Carets,
}

impl BufferKind {
    const fn limit(self, limits: TextLayoutLimits) -> usize {
        match self {
            Self::PositionedGlyphs | Self::VisualRuns => limits.glyphs,
            Self::LayoutLines => limits.lines,
            Self::Carets => limits.glyphs + limits.lines,
        }
    }

    const fn limit_error(self, required: usize, _limit: usize) -> TextLayoutError {
        match self {
            Self::LayoutLines => {
                TextLayoutError::Layout(LayoutError::InsufficientLineCapacity { required })
            }
            Self::PositionedGlyphs | Self::VisualRuns | Self::Carets => {
                TextLayoutError::Layout(LayoutError::InsufficientGlyphCapacity {
                    minimum: required,
                })
            }
        }
    }
}

impl From<BufferKind> for TextLayoutBuffer {
    fn from(value: BufferKind) -> Self {
        match value {
            BufferKind::PositionedGlyphs => Self::Glyphs,
            BufferKind::VisualRuns => Self::Runs,
            BufferKind::LayoutLines => Self::Lines,
            BufferKind::Carets => Self::Carets,
        }
    }
}

#[cold]
#[inline(never)]
fn map_simple_error(error: SimpleLayoutError) -> AttemptError {
    match error {
        SimpleLayoutError::InsufficientGlyphCapacity { required } => {
            AttemptError::Grow(BufferKind::PositionedGlyphs, required)
        }
        SimpleLayoutError::InsufficientRunCapacity { required } => {
            AttemptError::Grow(BufferKind::VisualRuns, required)
        }
        SimpleLayoutError::InsufficientLineCapacity { required } => {
            AttemptError::Grow(BufferKind::LayoutLines, required)
        }
        SimpleLayoutError::InsufficientCaretCapacity { required } => {
            AttemptError::Grow(BufferKind::Carets, required)
        }
        SimpleLayoutError::UnsupportedCapability => {
            AttemptError::Public(TextLayoutError::UnsupportedCapability)
        }
        SimpleLayoutError::CoordinateOverflow => {
            AttemptError::Public(TextLayoutError::Layout(LayoutError::CoordinateOverflow))
        }
        SimpleLayoutError::InvalidWidth | SimpleLayoutError::InvalidLineHeight => {
            AttemptError::Public(TextLayoutError::DimensionOverflow)
        }
        SimpleLayoutError::Font(error) => {
            AttemptError::Public(TextLayoutError::Layout(LayoutError::Font(error)))
        }
        SimpleLayoutError::NoGlyphSource => {
            AttemptError::Public(TextLayoutError::Layout(LayoutError::NoTypeface))
        }
        SimpleLayoutError::MissingGlyph { offset } => {
            AttemptError::Public(TextLayoutError::Layout(LayoutError::Shape {
                run: 0,
                error: textflow::shaping::ShapeError::MissingGlyph { offset },
            }))
        }
    }
}

#[cold]
#[inline(never)]
fn map_workspace_error(
    error: WorkspaceError,
    non_workspace: usize,
    budget: usize,
) -> TextLayoutError {
    match error {
        WorkspaceError::Allocation => TextLayoutError::Allocation,
        WorkspaceError::MemoryLimit { required, .. } => TextLayoutError::CacheBudget {
            required: non_workspace.saturating_add(required),
            budget,
        },
        WorkspaceError::TextLimit { required, limit } => {
            TextLayoutError::TextLimit { required, limit }
        }
        WorkspaceError::RunLimit { required, limit } => TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::WorkspaceRuns,
            required,
            capacity: limit,
        },
        WorkspaceError::GlyphLimit { required, limit } => TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::WorkspaceGlyphs,
            required,
            capacity: limit,
        },
        WorkspaceError::ScratchLimit { required, limit } => TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::WorkspaceScratchGlyphs,
            required,
            capacity: limit,
        },
        WorkspaceError::LineLimit { required, limit } => TextLayoutError::Capacity {
            buffer: TextLayoutBuffer::WorkspaceLines,
            required,
            capacity: limit,
        },
        WorkspaceError::DimensionOverflow => TextLayoutError::DimensionOverflow,
        WorkspaceError::Bidi(error) => TextLayoutError::Bidi(error),
        WorkspaceError::Layout(error) => TextLayoutError::Layout(error),
    }
}

#[cold]
#[inline(never)]
fn map_workspace(
    error: WorkspaceError,
    non_workspace: usize,
    budget: usize,
    bounded: bool,
) -> AttemptError {
    match error {
        WorkspaceError::Allocation => AttemptError::Public(TextLayoutError::Allocation),
        WorkspaceError::MemoryLimit { required, .. } => {
            AttemptError::Public(TextLayoutError::CacheBudget {
                required: non_workspace.saturating_add(required),
                budget,
            })
        }
        WorkspaceError::TextLimit { required, limit } => {
            AttemptError::Public(TextLayoutError::TextLimit { required, limit })
        }
        WorkspaceError::RunLimit { required, limit } => {
            if bounded {
                AttemptError::Public(TextLayoutError::Capacity {
                    buffer: TextLayoutBuffer::WorkspaceRuns,
                    required,
                    capacity: limit,
                })
            } else {
                AttemptError::Public(TextLayoutError::ClusterLimit { required, limit })
            }
        }
        WorkspaceError::GlyphLimit { required, limit } => {
            if bounded {
                AttemptError::Public(TextLayoutError::Capacity {
                    buffer: TextLayoutBuffer::WorkspaceGlyphs,
                    required,
                    capacity: limit,
                })
            } else {
                AttemptError::Public(TextLayoutError::Layout(
                    LayoutError::InsufficientGlyphCapacity { minimum: required },
                ))
            }
        }
        WorkspaceError::ScratchLimit { required, limit } => {
            if bounded {
                AttemptError::Public(TextLayoutError::Capacity {
                    buffer: TextLayoutBuffer::WorkspaceScratchGlyphs,
                    required,
                    capacity: limit,
                })
            } else {
                AttemptError::Public(TextLayoutError::Layout(
                    LayoutError::InsufficientScratchCapacity { minimum: required },
                ))
            }
        }
        WorkspaceError::LineLimit { required, limit } => {
            if bounded {
                AttemptError::Public(TextLayoutError::Capacity {
                    buffer: TextLayoutBuffer::WorkspaceLines,
                    required,
                    capacity: limit,
                })
            } else {
                AttemptError::Public(TextLayoutError::Layout(
                    LayoutError::InsufficientLineCapacity { required },
                ))
            }
        }
        WorkspaceError::DimensionOverflow => {
            AttemptError::Public(TextLayoutError::DimensionOverflow)
        }
        WorkspaceError::Bidi(error) => AttemptError::Public(TextLayoutError::Bidi(error)),
        WorkspaceError::Layout(error) => match error {
            LayoutError::InsufficientPositionedCapacity { minimum } => {
                AttemptError::Grow(BufferKind::PositionedGlyphs, minimum)
            }
            LayoutError::InsufficientCaretCapacity { minimum } => {
                AttemptError::Grow(BufferKind::Carets, minimum)
            }
            LayoutError::InsufficientRunCapacity { required } => {
                AttemptError::Grow(BufferKind::VisualRuns, required)
            }
            LayoutError::InsufficientLineCapacity { required } => {
                AttemptError::Grow(BufferKind::LayoutLines, required)
            }
            error => AttemptError::Public(TextLayoutError::Layout(error)),
        },
    }
}

fn measure(lines: &[LayoutLine], line_height: i32) -> Result<TextMeasure, AttemptError> {
    let width = lines.iter().map(|line| line.advance()).max().unwrap_or(0);
    let height = if lines.is_empty() {
        0
    } else {
        i32::try_from(lines.len())
            .ok()
            .and_then(|count| count.checked_mul(line_height))
            .ok_or(AttemptError::Public(TextLayoutError::DimensionOverflow))?
    };
    Ok(TextMeasure {
        width: from_textflow(width),
        height: from_textflow(height),
    })
}

fn visible_counts(lines: &[LayoutLine]) -> OutputStarts {
    let Some(last) = lines.last().copied() else {
        return OutputStarts::ZERO;
    };
    OutputStarts {
        lines: lines.len(),
        runs: last.runs().end as usize,
        glyphs: last.glyphs().end as usize,
        carets: last.carets().end as usize,
    }
}

#[cold]
#[inline(never)]
fn reserve_slots<T: Clone>(
    slots: &mut Vec<T>,
    required: usize,
    value: T,
    resident: usize,
    budget: usize,
) -> Result<(), TextLayoutError> {
    reserve_capacity(slots, required, resident, budget)?;
    slots.resize(required, value);
    Ok(())
}

fn reserve_capacity<T>(
    slots: &mut Vec<T>,
    required: usize,
    resident: usize,
    budget: usize,
) -> Result<(), TextLayoutError> {
    if required <= slots.capacity() {
        return Ok(());
    }
    let added = required
        .checked_sub(slots.capacity())
        .and_then(|count| count.checked_mul(size_of::<T>()))
        .ok_or(TextLayoutError::DimensionOverflow)?;
    let projected = resident
        .checked_add(added)
        .ok_or(TextLayoutError::DimensionOverflow)?;
    if projected > budget {
        return Err(TextLayoutError::CacheBudget {
            required: projected,
            budget,
        });
    }
    slots
        .try_reserve_exact(required - slots.len())
        .map_err(|_| TextLayoutError::Allocation)
}

fn vec_bytes<T>(values: &Vec<T>) -> usize {
    values.capacity().saturating_mul(size_of::<T>())
}

#[cfg(test)]
#[path = "../../tests/unit/text/layout.rs"]
mod tests;
