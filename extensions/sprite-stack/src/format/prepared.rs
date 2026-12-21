//! Borrowed sparse slices for preprocessed indexed sprite stacks.

use alloc::vec::Vec;

/// Coordinates are in base-level cells, including at coarser resolutions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StackSample {
    pub x: u8,
    pub y: u8,
    pub color: u8,
}

/// Layer boundaries index the shared sample array, including empty layers.
#[derive(Clone, Copy, Debug)]
pub struct SparseLevel<'a> {
    step: u16,
    offsets: &'a [usize],
    samples: &'a [StackSample],
    bounds: Option<&'a [LayerBounds]>,
}

// Inclusive sample-coordinate bounds for the two halves of a sparse layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct LayerBounds([[[u8; 2]; 2]; 2]);

impl<'a> SparseLevel<'a> {
    pub const fn new(step: u16, offsets: &'a [usize], samples: &'a [StackSample]) -> Option<Self> {
        if step == 0
            || offsets.len() < 2
            || offsets[0] != 0
            || offsets[offsets.len() - 1] != samples.len()
        {
            return None;
        }
        let mut i = 1;
        while i < offsets.len() {
            if offsets[i - 1] > offsets[i] {
                return None;
            }
            i += 1;
        }
        Some(Self {
            step,
            offsets,
            samples,
            bounds: None,
        })
    }

    pub const fn step(self) -> u16 {
        self.step
    }

    pub const fn layer_count(self) -> usize {
        self.offsets.len() - 1
    }

    pub fn layer(self, index: usize) -> Option<&'a [StackSample]> {
        let offsets = self.offsets.get(index..)?.first_chunk::<2>()?;
        Some(&self.samples[offsets[0]..offsets[1]])
    }

    const fn measure_bounds(self, layer: usize) -> LayerBounds {
        let mut halves = [[[u8::MAX, 0]; 2]; 2];
        let mut i = self.offsets[layer];
        let end = self.offsets[layer + 1];
        let mid = i + (end - i) / 2;
        while i < end {
            let p = self.samples[i];
            let b = &mut halves[(i >= mid) as usize];
            if p.x < b[0][0] {
                b[0][0] = p.x;
            }
            if p.x > b[0][1] {
                b[0][1] = p.x;
            }
            if p.y < b[1][0] {
                b[1][0] = p.y;
            }
            if p.y > b[1][1] {
                b[1][1] = p.y;
            }
            i += 1;
        }
        LayerBounds(halves)
    }

    /// Computes a read-only spatial index for static assets. N must match the layer count.
    pub const fn indexed<const N: usize>(self) -> IndexedLevel<'a, N> {
        assert!(N == self.offsets.len() - 1, "incorrect layer count");
        let mut bounds = [LayerBounds([[[0; 2]; 2]; 2]); N];
        let mut i = 0;
        while i < N {
            bounds[i] = self.measure_bounds(i);
            i += 1;
        }
        IndexedLevel {
            source: self,
            bounds,
        }
    }

    /// Returns the two sample bounds, using the precomputed index when present. An empty half has its minimum greater than its maximum.
    pub fn layer_bounds(self, layer: usize) -> Option<[[[u8; 2]; 2]; 2]> {
        if layer >= self.offsets.len() - 1 {
            return None;
        }
        Some(
            self.bounds
                .map_or_else(|| self.measure_bounds(layer), |bounds| bounds[layer])
                .0,
        )
    }
}

/// A borrowed sparse level with its spatial index stored inline.
pub struct IndexedLevel<'a, const N: usize> {
    source: SparseLevel<'a>,
    bounds: [LayerBounds; N],
}

impl<const N: usize> IndexedLevel<'_, N> {
    pub const fn level(&self) -> SparseLevel<'_> {
        SparseLevel {
            bounds: Some(&self.bounds),
            ..self.source
        }
    }
}

/// Indexed geometry shared by multiple instances. The pivot is (x, y, layer)
/// in Q24.8 base cells. Layer spacing is positive Q24.8 in the same units.
#[derive(Debug)]
pub struct PreparedSpriteStack<'a> {
    extent: [u16; 3],
    pivot_q8: [i32; 3],
    spacing_q8: i32,
    palette: &'a [[u8; 4]],
    levels: &'a [SparseLevel<'a>],
}

impl<'a> PreparedSpriteStack<'a> {
    /// Validates the whole table once. Static definitions may evaluate this at compile time.
    pub const fn new(
        extent: [u16; 3],
        pivot_q8: [i32; 3],
        spacing_q8: i32,
        palette: &'a [[u8; 4]],
        levels: &'a [SparseLevel<'a>],
    ) -> Option<Self> {
        if !valid_header(extent, spacing_q8, palette, levels.len()) {
            return None;
        }
        let mut previous_step = 0;
        let mut index = 0;
        while index < levels.len() {
            let level = levels[index];
            if !valid_level(extent, palette, level, previous_step) {
                return None;
            }
            previous_step = level.step;
            index += 1;
        }
        Some(Self {
            extent,
            pivot_q8,
            spacing_q8,
            palette,
            levels,
        })
    }
    pub const fn extent(&self) -> [u16; 3] {
        self.extent
    }
    pub const fn pivot_q8(&self) -> [i32; 3] {
        self.pivot_q8
    }
    pub const fn spacing_q8(&self) -> i32 {
        self.spacing_q8
    }
    pub const fn palette(&self) -> &'a [[u8; 4]] {
        self.palette
    }
    pub const fn levels(&self) -> &'a [SparseLevel<'a>] {
        self.levels
    }
}

const fn valid_header(
    [width, height, layers]: [u16; 3],
    spacing_q8: i32,
    palette: &[[u8; 4]],
    level_count: usize,
) -> bool {
    width > 0
        && height > 0
        && layers > 0
        && width <= 256
        && height <= 256
        && spacing_q8 > 0
        && !palette.is_empty()
        && palette.len() <= 256
        && level_count > 0
}

const fn valid_level(
    [width, height, layers]: [u16; 3],
    palette: &[[u8; 4]],
    level: SparseLevel<'_>,
    previous_step: u16,
) -> bool {
    if level.layer_count() != layers as usize
        || level.step <= previous_step
        || (previous_step == 0 && level.step != 1)
    {
        return false;
    }
    let mut index = 0;
    while index < level.samples.len() {
        let sample = level.samples[index];
        if sample.x as u16 >= width
            || sample.y as u16 >= height
            || (sample.x as u16).rem_euclid(level.step) != 0
            || (sample.y as u16).rem_euclid(level.step) != 0
            || sample.color as usize >= palette.len()
            || palette[sample.color as usize][3] != 255
        {
            return false;
        }
        index += 1;
    }
    true
}

pub struct GeneratedLevel {
    step: u16,
    offsets: Vec<usize>,
    samples: Vec<StackSample>,
    bounds: Vec<LayerBounds>,
}

impl GeneratedLevel {
    pub fn new(step: u16, offsets: Vec<usize>, samples: Vec<StackSample>) -> Self {
        Self {
            step,
            offsets,
            samples,
            bounds: Vec::new(),
        }
    }

    fn view(&self) -> SparseLevel<'_> {
        SparseLevel {
            step: self.step,
            offsets: &self.offsets,
            samples: &self.samples,
            bounds: Some(&self.bounds),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GeneratedError {
    Invalid,
    Budget,
    Allocation,
}

pub struct GeneratedStack {
    extent: [u16; 3],
    pivot_q8: [i32; 3],
    spacing_q8: i32,
    palette: Vec<[u8; 4]>,
    levels: Vec<GeneratedLevel>,
    storage_bytes: usize,
}

impl GeneratedStack {
    pub fn new(
        extent: [u16; 3],
        pivot_q8: [i32; 3],
        spacing_q8: i32,
        palette: Vec<[u8; 4]>,
        mut levels: Vec<GeneratedLevel>,
        budget: usize,
    ) -> Result<Self, GeneratedError> {
        use GeneratedError::{Allocation, Budget, Invalid};
        if !valid_header(extent, spacing_q8, &palette, levels.len()) {
            return Err(Invalid);
        }
        let mut bytes = 0usize;
        let mut count = |elements: usize, element_bytes: usize| -> Result<(), GeneratedError> {
            bytes = elements
                .checked_mul(element_bytes)
                .and_then(|value| bytes.checked_add(value))
                .filter(|total| *total <= budget)
                .ok_or(Budget)?;
            Ok(())
        };
        count(palette.capacity(), size_of::<[u8; 4]>())?;
        count(levels.capacity(), size_of::<GeneratedLevel>())?;
        let layer_count = usize::from(extent[2]);
        let mut previous_step = 0;
        for level in &levels {
            let input =
                SparseLevel::new(level.step, &level.offsets, &level.samples).ok_or(Invalid)?;
            if !valid_level(extent, &palette, input, previous_step) {
                return Err(Invalid);
            }
            previous_step = input.step;
            count(level.offsets.capacity(), size_of::<usize>())?;
            count(level.samples.capacity(), size_of::<StackSample>())?;
            count(layer_count, size_of::<LayerBounds>())?;
        }
        for level in &mut levels {
            let input =
                SparseLevel::new(level.step, &level.offsets, &level.samples).ok_or(Invalid)?;
            level
                .bounds
                .try_reserve_exact(layer_count)
                .map_err(|_| Allocation)?;
            level
                .bounds
                .extend((0..layer_count).map(|index| input.measure_bounds(index)));
            count(
                level.bounds.capacity() - layer_count,
                size_of::<LayerBounds>(),
            )?;
        }
        Ok(Self {
            extent,
            pivot_q8,
            spacing_q8,
            palette,
            levels,
            storage_bytes: bytes,
        })
    }

    pub fn storage_bytes(&self) -> usize {
        self.storage_bytes
    }
    pub fn extent(&self) -> [u16; 3] {
        self.extent
    }
    pub fn pivot_q8(&self) -> [i32; 3] {
        self.pivot_q8
    }
    pub fn spacing_q8(&self) -> i32 {
        self.spacing_q8
    }
    pub fn palette(&self) -> &[[u8; 4]] {
        &self.palette
    }
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }
    pub fn level(&self, index: usize) -> Option<SparseLevel<'_>> {
        self.levels.get(index).map(GeneratedLevel::view)
    }
}

/// Opt-in orthographic surface shell built by culling interior voxels enclosed
/// by a complete 3×3×3 (26-neighbor) solid block in base level 0.
///
/// [`OrthoShell::level`] returns a distinct [`OrthoShellLevel`] view rather
/// than a [`SparseLevel`], making it a compile-time error to feed a shelled
/// level into [`PreparedSpriteStack::new`] or `SolidStack::new`.
///
/// # Limitations
/// - Valid **only** for orthographic projections at cell scale `<= 7/8` px/cell
///   with unit layer spacing (`spacing_q8 == 256`). Perspective projections or
///   magnified views can expose interior seams through culled cells.
/// - Never replaces [`PreparedSpriteStack`] level 0 by default; callers opt in
///   explicitly when orthographic cell scale qualifies.
#[derive(Debug)]
pub struct OrthoShell {
    offsets: Vec<usize>,
    samples: Vec<StackSample>,
    bounds: Vec<LayerBounds>,
    storage_bytes: usize,
}

/// Borrowed read-only surface-shell view of an [`OrthoShell`] for orthographic
/// renderers.
///
/// Distinct from [`SparseLevel`] so a shelled level with culled interior cells
/// cannot accidentally be used where a solid volume is required (such as
/// perspective [`PreparedSpriteStack::new`] or `SolidStack::new`):
///
/// ```compile_fail,E0308
/// use mirui_sprite_stack::{OrthoShell, PreparedSpriteStack, SparseLevel, StackSample};
///
/// let sample = [StackSample { x: 0, y: 0, color: 0 }];
/// let palette = [[255; 4]];
/// let base = SparseLevel::new(1, &[0, 1], &sample).unwrap();
/// let levels = [base];
/// let stack = PreparedSpriteStack::new([1, 1, 1], [0; 3], 256, &palette, &levels).unwrap();
/// let shell = OrthoShell::from_prepared(&stack, 4096).unwrap();
/// let bad_levels = [shell.level()];
/// let _ = PreparedSpriteStack::new([1, 1, 1], [0; 3], 256, &palette, &bad_levels);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct OrthoShellLevel<'a>(SparseLevel<'a>);

impl<'a> OrthoShellLevel<'a> {
    /// Cell stride in base-level pixels (always `1` for an orthographic shell).
    pub const fn step(self) -> u16 {
        self.0.step()
    }

    /// Number of layers in the shelled stack, including empty layers.
    pub const fn layer_count(self) -> usize {
        self.0.layer_count()
    }

    /// Returns the retained surface samples for `index`, or `None` if out of range.
    pub fn layer(self, index: usize) -> Option<&'a [StackSample]> {
        self.0.layer(index)
    }

    /// Returns the two sample bounds, using the precomputed index.
    /// An empty half has its minimum greater than its maximum.
    pub fn layer_bounds(self, layer: usize) -> Option<[[[u8; 2]; 2]; 2]> {
        self.0.layer_bounds(layer)
    }

    #[cfg(test)]
    fn measure_bounds(self, layer: usize) -> LayerBounds {
        self.0.measure_bounds(layer)
    }
}

impl OrthoShell {
    /// Builds an opt-in 3×3×3 surface shell from `stack`'s full-resolution level 0
    /// within `budget_bytes` (strictly bounding peak heap allocation across both
    /// temporary occupancy bitsets and retained shell storage).
    ///
    /// Rejects stacks whose layer spacing is not unit (`256`) or whose base level
    /// has `step != 1`.
    pub fn from_prepared(
        stack: &PreparedSpriteStack<'_>,
        budget_bytes: usize,
    ) -> Result<Self, GeneratedError> {
        if stack.spacing_q8() != 256 {
            return Err(GeneratedError::Invalid);
        }
        let Some(&base) = stack.levels().first() else {
            return Err(GeneratedError::Invalid);
        };
        Self::from_level(stack.extent(), base, budget_bytes)
    }

    /// Builds an opt-in 3×3×3 surface shell from a unit-step [`SparseLevel`]
    /// whose coordinates lie inside `extent = [width, height, layers]`
    /// (`width`/`height` in `1..=256`, `layers` in `1..=u16::MAX`).
    ///
    /// Peak live heap usage across temporary occupancy storage and output buffers
    /// never exceeds `budget_bytes`.
    pub fn from_level(
        extent: [u16; 3],
        source: SparseLevel<'_>,
        budget_bytes: usize,
    ) -> Result<Self, GeneratedError> {
        use GeneratedError::{Allocation, Budget, Invalid};

        let [width, height, layers] = extent.map(usize::from);
        if width == 0
            || height == 0
            || layers == 0
            || width > 256
            || height > 256
            || source.step() != 1
            || source.layer_count() != layers
        {
            return Err(Invalid);
        }

        // One empty halo cell on all 6 sides keeps outer faces, roof, and feet intact.
        let row_words = width.div_ceil(64);
        let row_stride = height + 2;
        let layer_stride = row_stride.checked_mul(row_words).ok_or(Budget)?;
        let total_words = (layers + 2).checked_mul(layer_stride).ok_or(Budget)?;
        let scratch_bytes = total_words.checked_mul(size_of::<u64>()).ok_or(Budget)?;
        if scratch_bytes > budget_bytes {
            return Err(Budget);
        }

        let mut rows = Vec::new();
        rows.try_reserve_exact(total_words)
            .map_err(|_| Allocation)?;
        rows.resize(total_words, 0u64);
        let rows_bytes = rows
            .capacity()
            .checked_mul(size_of::<u64>())
            .ok_or(Budget)?;
        if rows_bytes > budget_bytes {
            return Err(Budget);
        }

        let mut total_samples = 0usize;
        for z in 0..layers {
            let layer = source.layer(z).ok_or(Invalid)?;
            total_samples = total_samples.checked_add(layer.len()).ok_or(Budget)?;
            for s in layer {
                let x = usize::from(s.x);
                let y = usize::from(s.y);
                if x >= width || y >= height {
                    return Err(Invalid);
                }
                let word_idx = (z + 1) * layer_stride + (y + 1) * row_words + (x >> 6);
                rows[word_idx] |= 1u64 << (x & 63);
            }
        }

        // Intersect horizontal (x - 1, x, x + 1) neighbors per row with cross-word carry.
        for z in 0..layers {
            for y in 0..height {
                let base = (z + 1) * layer_stride + (y + 1) * row_words;
                let mut prev = [0u64; 4];
                prev[..row_words].copy_from_slice(&rows[base..base + row_words]);
                for w in 0..row_words {
                    let word = prev[w];
                    let left = (word << 1) | if w > 0 { prev[w - 1] >> 63 } else { 0 };
                    let right = (word >> 1)
                        | if w + 1 < row_words {
                            prev[w + 1] << 63
                        } else {
                            0
                        };
                    rows[base + w] = word & left & right;
                }
            }
        }

        // Count retained surface samples first so exact-capacity output fits tightly in budget.
        let retained_count = visit_surface_samples(
            source,
            &rows,
            layers,
            row_words,
            layer_stride,
            |_| {},
            |_| {},
        )?;
        debug_assert!(retained_count <= total_samples);

        let offsets_bytes = (layers + 1).checked_mul(size_of::<usize>()).ok_or(Budget)?;
        let samples_bytes = retained_count
            .checked_mul(size_of::<StackSample>())
            .ok_or(Budget)?;
        let bounds_bytes = layers.checked_mul(size_of::<LayerBounds>()).ok_or(Budget)?;
        // Peak heap while populating `offsets` and `samples` includes `rows`.
        // `rows` is dropped before allocating `bounds`, so final peak is `final_bytes`.
        let fill_peak_bytes = rows_bytes
            .checked_add(offsets_bytes)
            .and_then(|v| v.checked_add(samples_bytes))
            .ok_or(Budget)?;
        let final_bytes = offsets_bytes
            .checked_add(samples_bytes)
            .and_then(|v| v.checked_add(bounds_bytes))
            .ok_or(Budget)?;
        if fill_peak_bytes > budget_bytes || final_bytes > budget_bytes {
            return Err(Budget);
        }

        let mut offsets = Vec::new();
        offsets
            .try_reserve_exact(layers + 1)
            .map_err(|_| Allocation)?;
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(retained_count)
            .map_err(|_| Allocation)?;
        let actual_offsets_bytes = offsets
            .capacity()
            .checked_mul(size_of::<usize>())
            .ok_or(Budget)?;
        let actual_samples_bytes = samples
            .capacity()
            .checked_mul(size_of::<StackSample>())
            .ok_or(Budget)?;
        let actual_fill_peak = rows_bytes
            .checked_add(actual_offsets_bytes)
            .and_then(|v| v.checked_add(actual_samples_bytes))
            .ok_or(Budget)?;
        if actual_fill_peak > budget_bytes {
            return Err(Budget);
        }
        offsets.push(0);

        visit_surface_samples(
            source,
            &rows,
            layers,
            row_words,
            layer_stride,
            |s| samples.push(s),
            |end| offsets.push(end),
        )?;

        // Release temporary occupancy bitset before allocating spatial layer bounds.
        drop(rows);

        if actual_offsets_bytes
            .checked_add(actual_samples_bytes)
            .and_then(|v| v.checked_add(bounds_bytes))
            .is_none_or(|n| n > budget_bytes)
        {
            return Err(Budget);
        }

        let unindexed = SparseLevel::new(1, &offsets, &samples).ok_or(Invalid)?;
        let mut bounds = Vec::new();
        bounds.try_reserve_exact(layers).map_err(|_| Allocation)?;
        bounds.extend((0..layers).map(|layer| unindexed.measure_bounds(layer)));

        let actual_bounds_bytes = bounds
            .capacity()
            .checked_mul(size_of::<LayerBounds>())
            .ok_or(Budget)?;
        let storage_bytes = actual_offsets_bytes
            .checked_add(actual_samples_bytes)
            .and_then(|v| v.checked_add(actual_bounds_bytes))
            .ok_or(Budget)?;
        if storage_bytes > budget_bytes {
            return Err(Budget);
        }

        Ok(Self {
            offsets,
            samples,
            bounds,
            storage_bytes,
        })
    }

    /// Borrow the pre-indexed orthographic surface shell level.
    pub fn level(&self) -> OrthoShellLevel<'_> {
        OrthoShellLevel(SparseLevel {
            step: 1,
            offsets: &self.offsets,
            samples: &self.samples,
            bounds: Some(&self.bounds),
        })
    }

    /// Number of retained surface voxels in this shell.
    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    /// Heap bytes retained by this shell (offsets, samples, and spatial layer bounds).
    pub fn storage_bytes(&self) -> usize {
        self.storage_bytes
    }
}

fn visit_surface_samples(
    source: SparseLevel<'_>,
    rows: &[u64],
    layers: usize,
    row_words: usize,
    layer_stride: usize,
    mut on_sample: impl FnMut(StackSample),
    mut on_layer_end: impl FnMut(usize),
) -> Result<usize, GeneratedError> {
    let mut emitted = 0usize;
    for z in 0..layers {
        let mut cached_key = usize::MAX;
        let mut interior = 0u64;
        for &s in source.layer(z).ok_or(GeneratedError::Invalid)? {
            let x = usize::from(s.x);
            let y = usize::from(s.y);
            let w = x >> 6;
            let key = (y << 2) | w;
            if cached_key != key {
                cached_key = key;
                interior = interior_word(rows, z, y, w, row_words, layer_stride);
            }
            if interior & (1u64 << (x & 63)) == 0 {
                on_sample(s);
                emitted += 1;
            }
        }
        on_layer_end(emitted);
    }
    Ok(emitted)
}

#[inline]
fn interior_word(
    rows: &[u64],
    z: usize,
    y: usize,
    word: usize,
    row_words: usize,
    layer_stride: usize,
) -> u64 {
    let strip = |base: usize| rows[base - row_words] & rows[base] & rows[base + row_words];
    let center = (z + 1) * layer_stride + (y + 1) * row_words + word;
    strip(center - layer_stride) & strip(center) & strip(center + layer_stride)
}

#[cfg(test)]
#[path = "../../tests/unit/format/prepared.rs"]
mod tests;
