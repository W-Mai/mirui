use crate::types::fixed::from_textflow;
use crate::types::{Fixed, Rect};
use alloc::vec::Vec;
use core::cell::Cell;
use core::mem::size_of;

use textflow::TextFlow;
use textflow::bidi::{BaseDirection, BidiError};
use textflow::layout::{
    Alignment, LayoutError, LayoutLine, Overflow, TextSpacing, VisualRun, WrapMode,
};
use textflow::shaping::{CaretStop, FlowPoint, FontFeature, PositionedGlyph, Typeface};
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
    Bidi(BidiError),
    Layout(LayoutError),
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
    pub(crate) features: &'a [FontFeature],
    pub(crate) line_widths: Option<&'a dyn textflow::layout::LineWidthProvider>,
}

pub(crate) struct TextLayoutCache {
    limits: TextLayoutLimits,
    bounded_capacity: Option<TextLayoutCapacity>,
    frame: u32,
    next_order: u64,
    entries: Vec<Option<LayoutEntry>>,
    slot_generations: Vec<u32>,
    measurements: Vec<MeasureEntry>,
    workspace: TextWorkspace,
    output_slots: OutputStarts,
    lines: Vec<LayoutLine>,
    runs: Vec<VisualRun>,
    glyphs: Vec<PositionedGlyph>,
    carets: Vec<CaretStop>,
}

impl TextLayoutCache {
    pub(crate) const fn new(limits: TextLayoutLimits) -> Self {
        Self {
            limits,
            bounded_capacity: None,
            frame: 0,
            next_order: 0,
            entries: Vec::new(),
            slot_generations: Vec::new(),
            measurements: Vec::new(),
            workspace: TextWorkspace::new(FlowLayoutLimits {
                text_bytes: limits.text_bytes,
                runs: limits.clusters,
                glyphs: limits.glyphs,
                scratch_glyphs: limits.glyphs,
                lines: limits.lines,
                memory_bytes: limits.cache_bytes,
            }),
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
    ) -> Result<Self, TextLayoutError> {
        if capacity.layout_slots > u32::MAX as usize {
            return Err(TextLayoutError::DimensionOverflow);
        }
        let mut cache = Self::new(limits);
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
        let remaining = limits
            .cache_bytes
            .checked_sub(cache.non_workspace_bytes())
            .ok_or(TextLayoutError::CacheBudget {
                required: cache.non_workspace_bytes(),
                budget: limits.cache_bytes,
            })?;
        cache
            .workspace
            .set_memory_limit(remaining)
            .map_err(|error| {
                map_workspace_error(error, cache.non_workspace_bytes(), limits.cache_bytes)
            })?;
        cache
            .workspace
            .reserve_bounded(capacity.workspace)
            .map_err(|error| {
                map_workspace_error(error, cache.non_workspace_bytes(), limits.cache_bytes)
            })?;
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
            *self = Self::new(self.limits());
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
        self.non_workspace_bytes()
            .saturating_add(self.workspace.resident_bytes())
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
            lines: self.lines.get(entry.lines.clone())?,
            runs: self.runs.get(entry.runs.clone())?,
            glyphs: self.glyphs.get(entry.glyphs.clone())?,
            carets: self.carets.get(entry.carets.clone())?,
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
        if entry.key != Some(LayoutKey::new(owner, font_fingerprint, request)) {
            return None;
        }
        self.read(entry)
    }

    pub(crate) fn entry_measure(&self, handle: TextLayoutHandle) -> Option<TextMeasure> {
        Some(self.entry(handle)?.measure)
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
                .and_then(|entry| entry.key.map(|key| key.owner))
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

    // The caller certifies unchanged authored inputs and font resources. Width
    // and arena lifetime remain local cache checks, including frame pinning.
    pub(crate) fn reuse_layout(
        &mut self,
        handle: TextLayoutHandle,
        owner: u64,
        width: i32,
    ) -> Option<TextMeasure> {
        let slot = handle.slot as usize;
        if self.slot_generations.get(slot).copied()? != handle.generation {
            return None;
        }
        let entry = self.entries.get_mut(slot)?.as_mut()?;
        if entry.key?.owner != owner || entry.width != LayoutWidth::Constrained(width) {
            return None;
        }
        entry.last_used = self.frame;
        Some(entry.measure)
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
        let result = self.run(request, typefaces);
        self.truncate_outputs(starts);
        result.map(|output| output.measure)
    }

    pub(crate) fn measure_cached(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextMeasure, TextLayoutError> {
        let key = LayoutKey::new(owner, font_fingerprint, request);
        if let Some(entry) = self.measurements.iter_mut().find(|entry| entry.key == key) {
            entry.last_used = self.frame;
            return Ok(entry.measure);
        }
        let starts = self.output_starts();
        let output = match self.run(request, typefaces) {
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
        if !self.try_stage_unconstrained(key, request, starts, measure) {
            self.truncate_outputs(starts);
        }
        Ok(measure)
    }

    fn try_stage_unconstrained(
        &mut self,
        key: LayoutKey,
        request: TextLayoutRequest<'_>,
        starts: OutputStarts,
        measure: TextMeasure,
    ) -> bool {
        if self.frame == 0
            || request.width.is_some()
            || request.max_width != i32::MAX
            || request.line_widths.is_some()
            || request.spacing.letter != 0
            || request.spacing.word != 0
            || self.lines.len().saturating_sub(starts.lines) > 1
        {
            return false;
        }
        if !self.glyphs[starts.glyphs..]
            .iter()
            .all(|glyph| glyph.advance.x >= 0)
        {
            return false;
        }
        if self
            .entries
            .iter()
            .any(|entry| entry.as_ref().is_some_and(|e| e.key == Some(key)))
        {
            return false;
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
                return false;
            }
        }
        let slot = vacant.unwrap_or(self.entries.len());
        let entry = LayoutEntry {
            ink: Cell::new((Fixed::ZERO, Rect::ZERO)),
            key: Some(key),
            width: LayoutWidth::Staged,
            last_used: self.frame,
            order: self.next_order,
            lines: starts.lines..self.lines.len(),
            runs: starts.runs..self.runs.len(),
            glyphs: starts.glyphs..self.glyphs.len(),
            carets: starts.carets..self.carets.len(),
            measure,
        };
        self.next_order = self.next_order.wrapping_add(1);
        if slot == self.entries.len() {
            self.entries.push(Some(entry));
            self.slot_generations.push(0);
        } else {
            self.entries[slot] = Some(entry);
        }
        true
    }

    fn discard_staged_slot(&mut self, slot: usize) {
        let Some(entry) = self.entries[slot].take() else {
            return;
        };
        self.slot_generations[slot] = self.slot_generations[slot].saturating_add(1);
        if entry.lines.end == self.lines.len()
            && entry.runs.end == self.runs.len()
            && entry.glyphs.end == self.glyphs.len()
            && entry.carets.end == self.carets.len()
        {
            self.lines.truncate(entry.lines.start);
            self.runs.truncate(entry.runs.start);
            self.glyphs.truncate(entry.glyphs.start);
            self.carets.truncate(entry.carets.start);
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
        let line_count = entry.lines.len();
        if line_count > 1 || line_count > request.max_lines {
            return false;
        }
        if line_count == 0 {
            return true;
        }
        let advance = self.lines[entry.lines.start].advance();
        if advance > request.max_width || advance > target_width {
            return false;
        }
        // Ensure cumulative non-negative glyph advances cannot have crossed
        // `max_width` before any trailing-space adjustment.
        let mut sum_advance = 0i32;
        let mut all_ltr = true;
        for glyph in &self.glyphs[entry.glyphs.clone()] {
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
        self.layout_new(None, request, typefaces)
    }

    pub(crate) fn layout_cached(
        &mut self,
        owner: u64,
        font_fingerprint: u64,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        let key = LayoutKey::new(owner, font_fingerprint, request);
        if let Some((slot, entry)) =
            self.entries
                .iter_mut()
                .enumerate()
                .find_map(|(slot, entry)| {
                    entry
                        .as_mut()
                        .filter(|entry| entry.key == Some(key))
                        .map(|entry| (slot, entry))
                })
        {
            if entry.width.is_staged() {
                entry.width = LayoutWidth::Unconstrained;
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
                    .is_some_and(|entry| entry.width.is_staged() && entry.key == Some(staged_key))
            }) {
                let promotable = self.entries[slot]
                    .as_ref()
                    .is_some_and(|entry| self.can_promote_staged(entry, request, target_width));
                if promotable {
                    let entry = self.entries[slot].as_mut().unwrap();
                    entry.key = Some(key);
                    entry.width = LayoutWidth::from_option(request.width);
                    entry.last_used = self.frame;
                    return Ok(TextLayoutHandle {
                        slot: slot as u32,
                        generation: self.slot_generations[slot],
                    });
                }
                self.discard_staged_slot(slot);
            }
        }
        self.layout_new(Some(key), request, typefaces)
    }

    fn layout_new(
        &mut self,
        key: Option<LayoutKey>,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
    ) -> Result<TextLayoutHandle, TextLayoutError> {
        self.validate_request(request, typefaces.len())?;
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
        let output = match self.run(request, typefaces) {
            Ok(output) => output,
            Err(error) => {
                self.truncate_outputs(starts);
                return Err(error);
            }
        };
        let slot = vacant.unwrap_or(self.entries.len());
        let entry = LayoutEntry {
            ink: Cell::new((Fixed::ZERO, Rect::ZERO)),
            key,
            width: LayoutWidth::from_option(request.width),
            last_used: self.frame,
            order: self.next_order,
            lines: starts.lines..self.lines.len(),
            runs: starts.runs..self.runs.len(),
            glyphs: starts.glyphs..self.glyphs.len(),
            carets: starts.carets..self.carets.len(),
            measure: output.measure,
        };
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
        typefaces: &[&dyn Typeface],
    ) -> Result<LayoutOutput, TextLayoutError> {
        self.validate_request(request, typefaces.len())?;
        self.prepare_output_slots(request);
        let starts = self.output_starts();
        match self.try_layout(request, typefaces) {
            Ok(output) => Ok(output),
            Err(error) => self.run_retry_or_fail(request, typefaces, starts, error),
        }
    }

    #[cold]
    #[inline(never)]
    fn run_retry_or_fail(
        &mut self,
        request: TextLayoutRequest<'_>,
        typefaces: &[&dyn Typeface],
        mut starts: OutputStarts,
        mut error: AttemptError,
    ) -> Result<LayoutOutput, TextLayoutError> {
        for _ in 0..16 {
            match error {
                AttemptError::Grow(kind, required) => {
                    self.truncate_outputs(starts);
                    self.grow(kind, required)?;
                }
                AttemptError::Public(public) => {
                    self.truncate_outputs(starts);
                    return Err(public);
                }
            }
            starts = self.output_starts();
            match self.try_layout(request, typefaces) {
                Ok(output) => return Ok(output),
                Err(next) => error = next,
            }
        }
        match error {
            AttemptError::Grow(kind, required) => {
                self.truncate_outputs(starts);
                self.grow(kind, required)?;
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
        self.workspace
            .set_memory_limit(workspace_budget)
            .map_err(|error| {
                map_workspace(
                    error,
                    non_workspace,
                    self.limits.cache_bytes,
                    self.bounded_capacity.is_some(),
                )
            })?;

        let max_width = usize::try_from(request.max_width)
            .map_err(|_| AttemptError::Public(TextLayoutError::DimensionOverflow))?;
        let line_height = usize::try_from(request.line_height)
            .map_err(|_| AttemptError::Public(TextLayoutError::DimensionOverflow))?;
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
            .with_alignment(request.alignment)
            .with_max_lines(request.max_lines)
            .with_overflow(request.overflow);
        if let Some(widths) = request.line_widths {
            flow = flow.with_line_widths(widths);
        }
        if let Some(width) = request.width {
            flow = flow.with_width(
                usize::try_from(width)
                    .map_err(|_| AttemptError::Public(TextLayoutError::DimensionOverflow))?,
            );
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
                .layout_into(typefaces, &mut self.workspace, &mut output)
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
    fn grow(&mut self, kind: BufferKind, required: usize) -> Result<(), TextLayoutError> {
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
            if matches!(kind, BufferKind::LayoutLines | BufferKind::PositionedGlyphs) {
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
        self.output_slots = OutputStarts {
            lines,
            runs,
            glyphs,
            carets: glyphs
                .saturating_add(lines)
                .min(self.limits.glyphs.saturating_add(self.limits.lines)),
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
        for (slot, entry) in self.entries.iter_mut().enumerate() {
            let keep = entry
                .as_ref()
                .filter(|entry| !entry.width.is_staged())
                .and_then(|entry| entry.key.map(|key| (key.owner, entry.last_used)))
                .is_some_and(|(owner, last_used)| keep_owner(owner, last_used));
            if !keep && entry.take().is_some() {
                self.slot_generations[slot] = self.slot_generations[slot].saturating_add(1);
            }
        }
        self.measurements
            .retain(|entry| keep_owner(entry.key.owner, entry.last_used));
        self.compact_outputs();
    }

    fn compact_outputs(&mut self) {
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
            let old_lines = entry.lines.clone();
            let old_runs = entry.runs.clone();
            let old_glyphs = entry.glyphs.clone();
            let old_carets = entry.carets.clone();
            let line_count = old_lines.len();
            let run_count = old_runs.len();
            let glyph_count = old_glyphs.len();
            let caret_count = old_carets.len();
            self.lines.copy_within(old_lines, lines);
            self.runs.copy_within(old_runs, runs);
            self.glyphs.copy_within(old_glyphs, glyphs);
            self.carets.copy_within(old_carets, carets);
            let entry = self.entries[slot].as_mut().unwrap();
            entry.lines = lines..lines + line_count;
            entry.runs = runs..runs + run_count;
            entry.glyphs = glyphs..glyphs + glyph_count;
            entry.carets = carets..carets + caret_count;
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

impl Default for TextLayoutCache {
    fn default() -> Self {
        Self::new(TextLayoutLimits::default())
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

struct LayoutEntry {
    // Zero is never a target scale. The layout key already covers the font
    // identities, revisions, text and paragraph geometry.
    ink: Cell<(Fixed, Rect)>,
    key: Option<LayoutKey>,
    width: LayoutWidth,
    last_used: u32,
    order: u64,
    lines: core::ops::Range<usize>,
    runs: core::ops::Range<usize>,
    glyphs: core::ops::Range<usize>,
    carets: core::ops::Range<usize>,
    measure: TextMeasure,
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
mod tests {
    use super::*;
    use core::cell::Cell;
    use textflow::shaping::{FontAccessError, FontId, FontMetrics, GlyphId, GlyphSource};

    struct Source;

    impl GlyphSource for Source {
        fn id(&self) -> FontId {
            FontId::new(1)
        }

        fn metrics(&self) -> Result<FontMetrics, FontAccessError> {
            Ok(FontMetrics::default())
        }

        fn glyph_for(&self, character: char) -> Result<Option<GlyphId>, FontAccessError> {
            Ok(Some(GlyphId::new(character as u16)))
        }

        fn glyph_advance(&self, _glyph: GlyphId) -> Result<FlowPoint, FontAccessError> {
            Ok(FlowPoint { x: 256, y: 0 })
        }
    }

    struct CountingSource {
        glyph_queries: Cell<usize>,
    }

    impl GlyphSource for CountingSource {
        fn id(&self) -> FontId {
            FontId::new(2)
        }

        fn metrics(&self) -> Result<FontMetrics, FontAccessError> {
            Ok(FontMetrics::default())
        }

        fn glyph_for(&self, character: char) -> Result<Option<GlyphId>, FontAccessError> {
            self.glyph_queries.set(self.glyph_queries.get() + 1);
            Ok(Some(GlyphId::new(character as u16)))
        }

        fn glyph_advance(&self, _glyph: GlyphId) -> Result<FlowPoint, FontAccessError> {
            Ok(FlowPoint { x: 256, y: 0 })
        }
    }

    fn request<'a>(text: &'a str, width: i32) -> TextLayoutRequest<'a> {
        TextLayoutRequest {
            text,
            max_width: width,
            width: (width != i32::MAX).then_some(width),
            max_lines: usize::MAX,
            line_height: 256,
            baseline: 192,
            direction: BaseDirection::Auto,
            wrap: WrapMode::WordOrGrapheme,
            alignment: Alignment::Start,
            overflow: Overflow::Clip,
            spacing: TextSpacing::default(),
            features: &[],
            line_widths: None,
        }
    }

    #[test]
    fn frame_arena_reuses_capacity_and_invalidates_handles() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let handle = cache.layout(request("ab cd", 3 * 256), &typefaces).unwrap();
        let resident = cache.resident_bytes();
        let layout = cache.get(handle).unwrap();
        assert_eq!(layout.lines().len(), 2);
        assert_eq!(layout.measure().height, Fixed::from_int(2));
        cache.begin_frame();
        assert!(cache.get(handle).is_none());
        assert_eq!(cache.resident_bytes(), resident);
    }

    #[test]
    fn cached_layout_keeps_its_stable_handle_across_frames() {
        let source = CountingSource {
            glyph_queries: Cell::new(0),
        };
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let first = cache
            .layout_cached(7, 11, request("persistent", i32::MAX), &typefaces)
            .unwrap();
        let resident = cache.resident_bytes();
        let glyph_queries = source.glyph_queries.get();

        cache.begin_frame();
        let second = cache
            .layout_cached(7, 11, request("persistent", i32::MAX), &typefaces)
            .unwrap();

        assert_eq!(second, first);
        assert_eq!(cache.get(second).unwrap().glyphs().len(), 10);
        assert_eq!(cache.resident_bytes(), resident);
        assert_eq!(source.glyph_queries.get(), glyph_queries);
    }

    #[test]
    fn raster_ink_follows_layout_lifetime_and_physical_scale() {
        let source = CountingSource {
            glyph_queries: Cell::new(0),
        };
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let handle = cache
            .layout_cached(7, 11, request("old", i32::MAX), &typefaces)
            .unwrap();
        let resident = cache.resident_bytes();
        let first = Rect::new(-1, -2, 8, 9);
        let other = Rect::new(-2, -3, 17, 19);
        let lookup = |cache: &TextLayoutCache, handle, scale, value| {
            cache
                .raster_ink(handle, scale, |_| value)
                .map(|(_, ink)| ink)
        };
        assert_eq!(lookup(&cache, handle, Fixed::ZERO, Some(first)), None);
        assert_eq!(lookup(&cache, handle, Fixed::ONE, Some(first)), Some(first));
        cache.begin_frame();
        assert_eq!(lookup(&cache, handle, Fixed::ONE, None), Some(first));
        assert_eq!(lookup(&cache, handle, Fixed::HALF, None), None);
        assert_eq!(lookup(&cache, handle, Fixed::ONE, None), Some(first));
        assert_eq!(
            lookup(&cache, handle, Fixed::HALF, Some(other)),
            Some(other)
        );
        assert_eq!(cache.resident_bytes(), resident);

        cache.begin_frame();
        let new = cache
            .layout_cached(7, 12, request("new", i32::MAX), &typefaces)
            .unwrap();
        assert_eq!(handle.slot, new.slot);
        assert_ne!(handle.generation, new.generation);
        assert_eq!(lookup(&cache, handle, Fixed::HALF, Some(other)), None);
        assert_eq!(
            lookup(&cache, new, Fixed::HALF, Some(Rect::ZERO)),
            Some(Rect::ZERO)
        );
        assert_eq!(lookup(&cache, new, Fixed::HALF, None), Some(Rect::ZERO));
    }

    #[test]
    fn exhausted_layout_slot_is_not_reused() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        cache
            .layout_cached(7, 11, request("old", i32::MAX), &typefaces)
            .unwrap();
        cache.slot_generations[0] = u32::MAX - 1;
        let exhausted = cache
            .layout_cached(7, 11, request("old", i32::MAX), &typefaces)
            .unwrap();

        cache.begin_frame();
        cache.begin_frame();
        let replacement = cache
            .layout_cached(7, 11, request("new", i32::MAX), &typefaces)
            .unwrap();

        assert_eq!(cache.slot_generations[0], u32::MAX);
        assert_eq!(replacement.slot, 1);
        assert!(cache.get(exhausted).is_none());
        assert!(cache.get(replacement).is_some());
    }

    #[test]
    fn cached_layout_invalidates_on_font_revision_changes() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let first = cache
            .layout_cached(7, 11, request("revision", i32::MAX), &typefaces)
            .unwrap();
        let changed = cache
            .layout_cached(7, 12, request("revision", i32::MAX), &typefaces)
            .unwrap();

        assert_ne!(changed, first);
        assert_eq!(cache.entries.iter().flatten().count(), 2);
    }

    #[test]
    fn cached_layout_includes_per_line_widths_in_its_key() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let first_widths = [2 * 256, 256];
        let second_widths = [256, 2 * 256];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut first_request = request("abc", i32::MAX);
        first_request.line_widths = Some(&first_widths);
        let first = cache
            .layout_cached(7, 11, first_request, &typefaces)
            .unwrap();
        let mut second_request = request("abc", i32::MAX);
        second_request.line_widths = Some(&second_widths);
        let second = cache
            .layout_cached(7, 11, second_request, &typefaces)
            .unwrap();

        assert_ne!(second, first);
        assert_eq!(cache.get(first).unwrap().lines()[0].advance(), 2 * 256);
        assert_eq!(cache.get(second).unwrap().lines()[0].advance(), 256);
    }

    #[test]
    fn stale_layouts_compact_without_invalidating_live_slots() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let first = cache
            .layout_cached(1, 1, request("a", i32::MAX), &typefaces)
            .unwrap();
        let stale = cache
            .layout_cached(2, 1, request("bb", i32::MAX), &typefaces)
            .unwrap();
        let third = cache
            .layout_cached(3, 1, request("ccc", i32::MAX), &typefaces)
            .unwrap();

        cache.begin_frame();
        assert_eq!(
            cache
                .layout_cached(1, 1, request("a", i32::MAX), &typefaces)
                .unwrap(),
            first
        );
        assert_eq!(
            cache
                .layout_cached(3, 1, request("ccc", i32::MAX), &typefaces)
                .unwrap(),
            third
        );
        cache.begin_frame();

        assert!(cache.get(stale).is_none());
        assert_eq!(cache.get(first).unwrap().glyphs().len(), 1);
        assert_eq!(cache.get(third).unwrap().glyphs().len(), 3);
        let reused = cache
            .layout_cached(4, 1, request("dddd", i32::MAX), &typefaces)
            .unwrap();
        assert_eq!(reused.slot, stale.slot);
        assert_ne!(reused.generation, stale.generation);
        assert_eq!(cache.get(reused).unwrap().glyphs().len(), 4);
    }

    #[test]
    fn owner_filter_retires_layouts_and_measurements_together() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame_with_owner_filter(|_| true);
        let kept = cache
            .layout_cached(1, 1, request("keep", i32::MAX), &typefaces)
            .unwrap();
        let retired = cache
            .layout_cached(2, 1, request("retire", i32::MAX), &typefaces)
            .unwrap();
        cache
            .measure_cached(1, 1, request("keep", i32::MAX), &typefaces)
            .unwrap();
        cache
            .measure_cached(2, 1, request("retire", i32::MAX), &typefaces)
            .unwrap();
        let resident = cache.resident_bytes();

        cache.begin_frame_with_owner_filter(|owner| owner == 1);

        assert!(cache.get(kept).is_some());
        assert!(cache.get(retired).is_none());
        assert_eq!(cache.measurements.len(), 1);
        assert_eq!(cache.measurements[0].key.owner, 1);
        assert_eq!(cache.resident_bytes(), resident);
    }

    #[test]
    fn measurement_cache_invalidates_on_constraint_changes() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let first = cache
            .measure_cached(5, 9, request("ab cd", 3 * 256), &typefaces)
            .unwrap();
        assert_eq!(cache.measurements.len(), 1);

        let repeated = cache
            .measure_cached(5, 9, request("ab cd", 3 * 256), &typefaces)
            .unwrap();
        let changed = cache
            .measure_cached(5, 9, request("ab cd", 5 * 256), &typefaces)
            .unwrap();

        assert_eq!(repeated, first);
        assert_ne!(changed, first);
        assert_eq!(cache.measurements.len(), 2);
    }

    #[test]
    fn measurement_does_not_commit_output_ranges() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        let measure = cache.measure(request("abc", i32::MAX), &typefaces).unwrap();
        assert_eq!(measure.width, Fixed::from_int(3));
        assert!(cache.entries.is_empty());
        assert!(cache.lines.is_empty());
        assert!(cache.glyphs.is_empty());
    }

    #[test]
    fn empty_measurement_keeps_pipeline_storage_empty() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();

        assert_eq!(
            cache.measure(request("", i32::MAX), &typefaces).unwrap(),
            TextMeasure::default()
        );
        assert_eq!(cache.resident_bytes(), 0);
    }

    #[test]
    fn budget_failure_precedes_unbounded_growth() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::new(TextLayoutLimits::EMBEDDED.with_cache_bytes(64));
        cache.begin_frame();
        assert!(matches!(
            cache.layout(request("a paragraph that cannot fit", 4 * 256), &typefaces,),
            Err(TextLayoutError::CacheBudget { .. })
        ));
        assert!(cache.resident_bytes() <= cache.limits().cache_bytes);
    }

    #[test]
    fn max_lines_limits_retained_output_and_measurement() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut limited = request("ab cd ef", 2 * 256);
        limited.max_lines = 2;
        let handle = cache.layout(limited, &typefaces).unwrap();
        let layout = cache.get(handle).unwrap();
        assert_eq!(layout.lines().len(), 2);
        assert_eq!(layout.measure().height, Fixed::from_int(2));
        assert_eq!(layout.runs().len(), 2);
        assert_eq!(layout.glyphs().len(), 3);
    }

    #[test]
    fn ellipsis_is_part_of_the_retained_glyph_layout() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut limited = request("ab cd", 3 * 256);
        limited.max_lines = 1;
        limited.overflow = Overflow::Ellipsis;
        let handle = cache.layout(limited, &typefaces).unwrap();
        let layout = cache.get(handle).unwrap();

        assert_eq!(layout.lines().len(), 1);
        assert_eq!(layout.lines()[0].text().end, 2);
        assert_eq!(layout.glyphs().len(), 3);
        assert_eq!(
            layout.glyphs()[2].glyph_id(),
            GlyphId::new('\u{2026}' as u16)
        );
        assert_eq!(layout.carets().len(), 3);
        assert_eq!(layout.measure().width, Fixed::from_int(3));
    }

    #[test]
    fn wrap_mode_changes_the_selected_line_boundary() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];

        let first_line_end = |wrap| {
            let mut cache = TextLayoutCache::default();
            cache.begin_frame();
            let mut request = request("ab cd", 4 * 256);
            request.wrap = wrap;
            let handle = cache.layout(request, &typefaces).unwrap();
            cache.get(handle).unwrap().lines()[0].text().end
        };

        assert_eq!(first_line_end(WrapMode::Word), 3);
        assert_eq!(first_line_end(WrapMode::Grapheme), 4);

        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut request = request("ab cd", 4 * 256);
        request.wrap = WrapMode::NoWrap;
        let handle = cache.layout(request, &typefaces).unwrap();
        assert_eq!(cache.get(handle).unwrap().lines().len(), 1);
    }

    #[test]
    fn spacing_participates_in_measurement_and_glyph_positions() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut request = request("ab c", i32::MAX);
        request.wrap = WrapMode::NoWrap;
        request.spacing = TextSpacing {
            letter: 256,
            word: 2 * 256,
        };
        let handle = cache.layout(request, &typefaces).unwrap();
        let layout = cache.get(handle).unwrap();

        assert_eq!(layout.measure().width, Fixed::from_int(9));
        assert_eq!(layout.glyphs()[1].origin.x, 2 * 256);
        assert_eq!(layout.glyphs()[2].origin.x, 4 * 256);
        assert_eq!(layout.glyphs()[3].origin.x, 8 * 256);
    }

    #[test]
    fn alignment_is_retained_in_authoritative_positions() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        let mut request = request("ab", 10 * 256);
        request.wrap = WrapMode::NoWrap;
        request.alignment = Alignment::Center;
        let handle = cache.layout(request, &typefaces).unwrap();
        let layout = cache.get(handle).unwrap();

        assert_eq!(layout.lines()[0].origin().x, 4 * 256);
        assert_eq!(layout.glyphs()[0].origin.x, 4 * 256);
        assert_eq!(layout.carets()[0].position.x, 4 * 256);
        assert_eq!(layout.measure().width, Fixed::from_int(2));
    }

    #[test]
    fn bounded_cache_keeps_same_frame_layouts_and_memory_warning_capacity() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let capacity = TextLayoutCapacity {
            layout_slots: 2,
            measurements: 2,
            lines: 8,
            runs: 8,
            glyphs: 32,
            carets: 32,
            workspace: WorkspaceCapacity {
                runs: 8,
                glyphs: 16,
                scratch_glyphs: 16,
                lines: 8,
            },
        };
        let mut cache = TextLayoutCache::try_new_bounded(
            TextLayoutLimits::HOST.with_cache_bytes(64 * 1024),
            capacity,
        )
        .unwrap();
        let resident = cache.resident_bytes();
        let (first, second) = {
            cache.begin_frame();
            let first = cache
                .layout_cached(1, 0, request("AB", 16 * 256), &typefaces)
                .unwrap();
            let second = cache
                .layout_cached(2, 0, request("CD", 16 * 256), &typefaces)
                .unwrap();
            assert_eq!(cache.get(first).unwrap().glyphs().len(), 2);
            assert_eq!(cache.get(second).unwrap().glyphs().len(), 2);
            assert_eq!(
                cache.layout_cached(3, 0, request("EF", 16 * 256), &typefaces),
                Err(TextLayoutError::Capacity {
                    buffer: TextLayoutBuffer::LayoutSlots,
                    required: 3,
                    capacity: 2,
                })
            );
            assert_eq!(cache.resident_bytes(), resident);
            (first, second)
        };
        cache.trim_memory();
        assert_eq!(cache.bounded_capacity, Some(capacity));
        assert_eq!(cache.resident_bytes(), resident);
        assert!(cache.get(first).is_some());
        assert!(cache.get(second).is_some());
    }

    #[test]
    fn unbounded_cache_trim_releases_storage_and_preserves_limits() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let limits = TextLayoutLimits::HOST.with_cache_bytes(64 * 1024);
        let mut cache = TextLayoutCache::new(limits);
        cache.begin_frame();
        let handle = cache
            .layout_cached(1, 0, request("AB", 16 * 256), &typefaces)
            .unwrap();
        assert!(cache.resident_bytes() > 0);

        cache.trim_memory();

        assert_eq!(cache.limits(), limits);
        assert_eq!(cache.bounded_capacity(), None);
        assert_eq!(cache.resident_bytes(), 0);
        assert!(cache.get(handle).is_none());
    }

    #[test]
    fn bounded_output_uses_actual_visible_line_count() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::try_new_bounded(
            TextLayoutLimits::HOST.with_cache_bytes(16 * 1024),
            TextLayoutCapacity {
                layout_slots: 1,
                measurements: 1,
                lines: 1,
                runs: 1,
                glyphs: 1,
                carets: 2,
                workspace: WorkspaceCapacity {
                    runs: 4,
                    glyphs: 4,
                    scratch_glyphs: 4,
                    lines: 4,
                },
            },
        )
        .unwrap();
        cache.begin_frame();
        let handle = cache
            .layout_cached(1, 0, request("A", 16 * 256), &typefaces)
            .unwrap();
        assert_eq!(cache.get(handle).unwrap().lines().len(), 1);
        assert_eq!(cache.get(handle).unwrap().glyphs().len(), 1);
    }

    #[test]
    fn bounded_output_reports_actual_glyph_overflow_after_clamped_estimate() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::try_new_bounded(
            TextLayoutLimits::HOST.with_cache_bytes(16 * 1024),
            TextLayoutCapacity {
                layout_slots: 1,
                measurements: 1,
                lines: 2,
                runs: 2,
                glyphs: 1,
                carets: 4,
                workspace: WorkspaceCapacity {
                    runs: 4,
                    glyphs: 4,
                    scratch_glyphs: 4,
                    lines: 4,
                },
            },
        )
        .unwrap();
        cache.begin_frame();
        assert_eq!(
            cache.layout_cached(1, 0, request("AB", 16 * 256), &typefaces),
            Err(TextLayoutError::Capacity {
                buffer: TextLayoutBuffer::Glyphs,
                required: 2,
                capacity: 1,
            })
        );
        let handle = cache
            .layout_cached(1, 0, request("A", 16 * 256), &typefaces)
            .unwrap();
        assert_eq!(cache.get(handle).unwrap().glyphs().len(), 1);
    }

    #[test]
    fn bounded_workspace_overflow_identifies_its_declared_buffer() {
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::try_new_bounded(
            TextLayoutLimits::HOST.with_cache_bytes(16 * 1024),
            TextLayoutCapacity {
                layout_slots: 1,
                measurements: 1,
                lines: 4,
                runs: 4,
                glyphs: 8,
                carets: 8,
                workspace: WorkspaceCapacity {
                    runs: 4,
                    glyphs: 1,
                    scratch_glyphs: 4,
                    lines: 4,
                },
            },
        )
        .unwrap();
        cache.begin_frame();
        assert_eq!(
            cache.layout_cached(1, 0, request("AB", 16 * 256), &typefaces),
            Err(TextLayoutError::Capacity {
                buffer: TextLayoutBuffer::WorkspaceGlyphs,
                required: 2,
                capacity: 1,
            })
        );
    }

    #[test]
    fn staged_unconstrained_measure_promotes_bit_exact_and_reclaims_unpromotable() {
        let cases: &[(&str, Alignment, BaseDirection, Overflow, i32, bool)] = &[
            (
                "46",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Clip,
                2 * 256,
                true,
            ),
            (
                "46",
                Alignment::Center,
                BaseDirection::Auto,
                Overflow::Clip,
                2 * 256,
                true,
            ),
            (
                "46",
                Alignment::End,
                BaseDirection::Auto,
                Overflow::Clip,
                2 * 256,
                true,
            ),
            (
                "46",
                Alignment::Justify,
                BaseDirection::Auto,
                Overflow::Clip,
                2 * 256,
                true,
            ),
            (
                "46",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Clip,
                6 * 256,
                true,
            ),
            (
                "46",
                Alignment::Center,
                BaseDirection::Auto,
                Overflow::Clip,
                6 * 256,
                false,
            ),
            (
                "46",
                Alignment::End,
                BaseDirection::Auto,
                Overflow::Clip,
                6 * 256,
                false,
            ),
            (
                "ab cd",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Clip,
                3 * 256,
                false,
            ),
            (
                "abcd",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Ellipsis,
                2 * 256,
                false,
            ),
            (
                "",
                Alignment::Center,
                BaseDirection::Auto,
                Overflow::Clip,
                4 * 256,
                true,
            ),
            (
                "a\nb",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Clip,
                4 * 256,
                false,
            ),
            (
                "\u{05d0}\u{05d1}",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Clip,
                2 * 256,
                true,
            ),
            (
                "\u{05d0}\u{05d1}",
                Alignment::Start,
                BaseDirection::Auto,
                Overflow::Clip,
                6 * 256,
                false,
            ),
            (
                "\u{05d0}\u{05d1}",
                Alignment::End,
                BaseDirection::RightToLeft,
                Overflow::Clip,
                6 * 256,
                true,
            ),
        ];

        for &(text, alignment, direction, overflow, target_w, expect_promoted) in cases {
            let counting = CountingSource {
                glyph_queries: Cell::new(0),
            };
            let face = textflow::shaping::SimpleTypeface::new(&counting);
            let typefaces: [&dyn Typeface; 1] = [&face];

            let mut staged = TextLayoutCache::default();
            staged.begin_frame();
            let mut unconst = request(text, i32::MAX);
            unconst.width = None;
            unconst.alignment = alignment;
            unconst.direction = direction;
            unconst.overflow = overflow;
            staged.measure_cached(1, 7, unconst, &typefaces).unwrap();
            let queries_after_measure = counting.glyph_queries.get();

            let mut constrained = unconst;
            constrained.max_width = target_w;
            constrained.width = Some(target_w);
            let handle = staged.layout_cached(1, 7, constrained, &typefaces).unwrap();
            let queries_after_layout = counting.glyph_queries.get();
            if expect_promoted {
                assert_eq!(
                    queries_after_layout, queries_after_measure,
                    "expected single-pass promotion for ({text:?}, {alignment:?}, {direction:?}, w={target_w})"
                );
            } else if !text.is_empty() {
                assert!(
                    queries_after_layout > queries_after_measure,
                    "expected second layout when unpromotable for ({text:?}, {alignment:?}, {direction:?}, w={target_w})"
                );
            }

            let ref_source = CountingSource {
                glyph_queries: Cell::new(0),
            };
            let ref_face = textflow::shaping::SimpleTypeface::new(&ref_source);
            let ref_typefaces: [&dyn Typeface; 1] = [&ref_face];
            let mut reference = TextLayoutCache::default();
            reference.begin_frame();
            let ref_handle = reference
                .layout_cached(1, 7, constrained, &ref_typefaces)
                .unwrap();

            let got = staged.get(handle).unwrap();
            let want = reference.get(ref_handle).unwrap();
            assert_eq!(
                got.measure(),
                want.measure(),
                "measure mismatch on {text:?}"
            );
            assert_eq!(got.lines(), want.lines(), "lines mismatch on {text:?}");
            assert_eq!(got.runs(), want.runs(), "runs mismatch on {text:?}");
            assert_eq!(got.glyphs(), want.glyphs(), "glyphs mismatch on {text:?}");
            assert_eq!(got.carets(), want.carets(), "carets mismatch on {text:?}");
            // Verify unpromotable staged slots were reclaimed without leaking arena space.
            assert_eq!(
                staged.glyphs.len(),
                reference.glyphs.len(),
                "arena glyphs leaked on {text:?}"
            );
            assert_eq!(
                staged.entries.iter().filter(|e| e.is_some()).count(),
                1,
                "live layout slot count mismatch on {text:?}"
            );
        }

        // Verify `retire_owners` drops only targeted owners while keeping others intact.
        let source = Source;
        let face = textflow::shaping::SimpleTypeface::new(&source);
        let typefaces: [&dyn Typeface; 1] = [&face];
        let mut cache = TextLayoutCache::default();
        cache.begin_frame();
        cache
            .measure_cached(1, 1, request("keep", i32::MAX), &typefaces)
            .unwrap();
        let kept = cache
            .layout_cached(1, 1, request("keep", 4 * 256), &typefaces)
            .unwrap();
        cache
            .measure_cached(2, 1, request("drop", i32::MAX), &typefaces)
            .unwrap();
        let dropped = cache
            .layout_cached(2, 1, request("drop", 4 * 256), &typefaces)
            .unwrap();
        cache.retire_owners(|owner| owner == 2);
        assert!(cache.get(kept).is_some());
        assert!(cache.get(dropped).is_none());
        assert!(cache.unique_measurement(1).is_some());
        assert!(cache.unique_measurement(2).is_none());
    }
}
