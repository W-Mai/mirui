//! Camera-space sampling and coverage for sparse indexed sprite layers.
use super::{CameraPoint, Canvas, Projection, SceneCanvas};
use crate::{PreparedSpriteStack, SparseLevel, StackSample};
use alloc::vec::Vec;
use core::mem::size_of;
use core::ops::Range;
use mirui::render::RenderError;
use mirui::types::{Fixed, Fixed64, GridBasis};

/// Near-plane denominator floor (`1 + perspective * depth >= 0.2`) for sampled
/// sprite projection and steep-angle face culling.
const SPRITE_NEAR_DENOMINATOR: Fixed = Fixed::from_ratio(2, 10);

/// Maximum orthographic cell scale (`7/8` px per model cell) where an opt-in
/// [`crate::OrthoShell`] remains watertight without exposing subpixel seams.
pub const ORTHO_SHELL_MAX_CELL_SCALE: Fixed = Fixed::from_ratio(7, 8);

const EMPTY_VOXEL: u8 = u8::MAX;
const SCRATCH_FOOTPRINT_SLOTS: usize = 64;

#[derive(Clone, Copy)]
struct Footprint<const CAP: usize> {
    den_bits: i32,
    gen_tag: u32,
    scale: Fixed,
    /// `[min_dx, min_dy, max_dx, max_dy]` in Q24.8 raw bits.
    /// `bounds[0] > bounds[2]` marks an uncacheable (> ±128 px) footprint.
    bounds: [i16; 4],
    offsets: [[i16; 2]; CAP],
}

impl<const CAP: usize> Footprint<CAP> {
    const EMPTY: Self = Self {
        den_bits: 0,
        gen_tag: 0,
        scale: Fixed::ZERO,
        bounds: [1, 1, 0, 0],
        offsets: [[0; 2]; CAP],
    };

    #[inline]
    fn is_overflowed(&self) -> bool {
        self.bounds[0] > self.bounds[2]
    }

    fn fill(
        &mut self,
        den_bits: i32,
        gen_tag: u32,
        scale: Fixed,
        reference: Fixed,
        offsets: SampleOffsets<'_>,
    ) {
        self.den_bits = den_bits;
        self.gen_tag = gen_tag;
        self.scale = scale;
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut overflow = false;
        let mut write = |index: usize, offset: [Fixed; 2]| {
            let dx = (offset[0] * scale / reference).to_bits();
            let dy = (offset[1] * scale / reference).to_bits();
            if dx < i32::from(i16::MIN)
                || dx > i32::from(i16::MAX)
                || dy < i32::from(i16::MIN)
                || dy > i32::from(i16::MAX)
            {
                overflow = true;
                return;
            }
            self.offsets[index] = [dx as i16, dy as i16];
            min_x = min_x.min(dx);
            min_y = min_y.min(dy);
            max_x = max_x.max(dx);
            max_y = max_y.max(dy);
        };
        match offsets {
            SampleOffsets::Wide(slice) => {
                for (i, &offset) in slice.iter().enumerate() {
                    write(i, offset);
                }
            }
            SampleOffsets::Packed(slice) => {
                for (i, &packed) in slice.iter().enumerate() {
                    write(i, expand_offset(packed));
                }
            }
        }
        if overflow || min_x > max_x {
            self.bounds = [1, 1, 0, 0];
        } else {
            self.bounds = [min_x as i16, min_y as i16, max_x as i16, max_y as i16];
        }
    }
}

/// Budget-gated reusable scratch storage for accelerated perspective footprint
/// caching and steep-angle exposed-face homography rasterization.
///
/// Allocate once per viewport or renderer and reuse across frames for zero
/// steady-state heap allocations, zero `thread_local!` state, and bounded
/// MCU-safe stack frames.
pub struct VoxelScratch {
    footprints: Vec<Footprint<64>>,
    footprint_gen: u32,
    volume: Vec<u8>,
    cells: Vec<u8>,
    max_extent: [u16; 3],
    #[cfg(test)]
    steep_unpacks: usize,
}

impl VoxelScratch {
    /// Minimum byte budget required for the 64-slot perspective footprint cache alone.
    pub const fn perspective_bytes() -> usize {
        SCRATCH_FOOTPRINT_SLOTS * size_of::<Footprint<64>>()
    }

    /// Exact byte budget required for both the 64-slot perspective footprint cache
    /// and steep-angle exposed-face scratch up to `max_extent = [width, height, layers]`.
    ///
    /// Returns `None` when any axis is zero or exceeds `256`. Use
    /// [`Self::perspective_bytes`] for perspective-only scratch.
    pub const fn required_bytes(max_extent: [u16; 3]) -> Option<usize> {
        let w = max_extent[0] as usize;
        let h = max_extent[1] as usize;
        let l = max_extent[2] as usize;
        if w == 0 || h == 0 || l == 0 || w > 256 || h > 256 || l > 256 {
            return None;
        }
        let base = Self::perspective_bytes();
        let Some(vol) = (w + 2).checked_mul(h + 2) else {
            return None;
        };
        let Some(vol) = vol.checked_mul(l + 2) else {
            return None;
        };
        let wh = w * h;
        let hl = h * l;
        let wl = w * l;
        let max_face = if wh >= hl && wh >= wl {
            wh
        } else if hl >= wl {
            hl
        } else {
            wl
        };
        let Some(total) = base.checked_add(vol) else {
            return None;
        };
        total.checked_add(max_face)
    }

    fn alloc_footprints() -> Result<Vec<Footprint<64>>, RenderError> {
        let mut footprints = Vec::new();
        footprints
            .try_reserve_exact(SCRATCH_FOOTPRINT_SLOTS)
            .map_err(|_| RenderError::MissingWorkspace)?;
        footprints.resize(SCRATCH_FOOTPRINT_SLOTS, Footprint::EMPTY);
        Ok(footprints)
    }

    /// Allocates only the 64-slot perspective footprint cache within `budget_bytes`.
    pub fn perspective_only(budget_bytes: usize) -> Result<Self, RenderError> {
        let required_bytes = Self::perspective_bytes();
        if required_bytes > budget_bytes {
            return Err(RenderError::InsufficientWorkspace {
                required_bytes,
                capacity_bytes: budget_bytes,
            });
        }
        Ok(Self {
            footprints: Self::alloc_footprints()?,
            footprint_gen: 0,
            volume: Vec::new(),
            cells: Vec::new(),
            max_extent: [0, 0, 0],
            #[cfg(test)]
            steep_unpacks: 0,
        })
    }

    /// Allocates reusable scratch storage supporting steep-angle face rasterization
    /// up to `max_extent = [width, height, layers]` (each in `1..=256`) and a 64-slot
    /// perspective footprint cache, bounded strictly by `budget_bytes`.
    ///
    /// Rejects any zero or out-of-range axis with [`RenderError::InvalidGeometry`].
    /// Use [`Self::perspective_only`] when steep-angle scratch is not needed.
    pub fn new(max_extent: [u16; 3], budget_bytes: usize) -> Result<Self, RenderError> {
        let Some(required_bytes) = Self::required_bytes(max_extent) else {
            return Err(RenderError::InvalidGeometry);
        };
        if required_bytes > budget_bytes {
            return Err(RenderError::InsufficientWorkspace {
                required_bytes,
                capacity_bytes: budget_bytes,
            });
        }
        let footprints = Self::alloc_footprints()?;
        let [w, h, l] = max_extent.map(usize::from);
        let vol_len = (w + 2) * (h + 2) * (l + 2);
        let face_len = (w * h).max(h * l).max(w * l);
        let mut volume = Vec::new();
        volume
            .try_reserve_exact(vol_len)
            .map_err(|_| RenderError::MissingWorkspace)?;
        volume.resize(vol_len, EMPTY_VOXEL);
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(face_len)
            .map_err(|_| RenderError::MissingWorkspace)?;
        cells.resize(face_len, EMPTY_VOXEL);

        Ok(Self {
            footprints,
            footprint_gen: 0,
            volume,
            cells,
            max_extent,
            #[cfg(test)]
            steep_unpacks: 0,
        })
    }

    /// Total heap bytes retained by this scratch buffer.
    pub fn bytes(&self) -> usize {
        self.footprints.capacity() * size_of::<Footprint<64>>()
            + self.volume.capacity()
            + self.cells.capacity()
    }

    /// Maximum `[width, height, layers]` supported by [`draw_steep_faces`] on this scratch.
    pub const fn max_extent(&self) -> [u16; 3] {
        self.max_extent
    }

    fn next_footprint_gen(&mut self) -> (&mut [Footprint<64>], u32) {
        self.footprint_gen = self.footprint_gen.wrapping_add(1);
        if self.footprint_gen == 0 {
            self.footprints.fill(Footprint::EMPTY);
            self.footprint_gen = 1;
        }
        (&mut self.footprints, self.footprint_gen)
    }
}

pub(crate) trait SampleSource {
    fn extent(&self) -> [u16; 3];
    fn pivot_q8(&self) -> [i32; 3];
    fn spacing_q8(&self) -> i32;
    fn palette(&self) -> &[[u8; 4]];
    fn level_count(&self) -> usize;
    fn level(&self, index: usize) -> SparseLevel<'_>;
}

impl SampleSource for PreparedSpriteStack<'_> {
    fn extent(&self) -> [u16; 3] {
        self.extent()
    }

    fn pivot_q8(&self) -> [i32; 3] {
        self.pivot_q8()
    }

    fn spacing_q8(&self) -> i32 {
        self.spacing_q8()
    }

    fn palette(&self) -> &[[u8; 4]] {
        self.palette()
    }

    fn level_count(&self) -> usize {
        self.levels().len()
    }

    fn level(&self, index: usize) -> SparseLevel<'_> {
        self.levels()[index]
    }
}

impl SampleSource for crate::format::GeneratedStack {
    fn extent(&self) -> [u16; 3] {
        self.extent()
    }

    fn pivot_q8(&self) -> [i32; 3] {
        self.pivot_q8()
    }

    fn spacing_q8(&self) -> i32 {
        self.spacing_q8()
    }

    fn palette(&self) -> &[[u8; 4]] {
        self.palette()
    }

    fn level_count(&self) -> usize {
        self.level_count()
    }

    fn level(&self, index: usize) -> SparseLevel<'_> {
        self.level(index).expect("validated level index")
    }
}

/// Paints the completed sprite coverage once per pixel, allowing palette lighting, a silhouette outline, and opacity over the scene.
#[mirui::native]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SpritePaint {
    /// Subtracted from camera depth for both visibility tests and writes.
    pub depth_bias: Fixed,
    /// Uniform opacity of the filled material. Zero skips the entire sprite.
    pub opacity: Fixed,
    /// Opaque, one-pixel silhouette color.
    pub outline: Option<u32>,
}

/// Camera coordinates use right, depth and up. The three unit model axes point right, forward and up in these coordinates. Scale gives world units per model cell.
#[mirui::native]
#[derive(Clone, Copy)]
pub struct StackTransform {
    pub origin: [Fixed; 3],
    pub axes: [[Fixed; 3]; 3],
    pub scale: Fixed,
    pub layer_spacing: Fixed,
    /// Camera-depth radius used to choose level of detail and raster sampling density, in world units.
    pub depth_radius: Fixed,
}
impl StackTransform {
    /// Rotates the object-to-camera offset and the model's unit axes into camera space. Translation applies only to the origin.
    pub fn from_basis(
        offset: [Fixed; 3],
        model_axes: [[Fixed; 3]; 3],
        into_camera: impl Fn([Fixed; 3]) -> [Fixed; 3],
    ) -> Self {
        Self {
            origin: into_camera(offset),
            axes: model_axes.map(into_camera),
            scale: Fixed::ONE,
            layer_spacing: Fixed::ONE,
            depth_radius: Fixed::ZERO,
        }
    }
}

/// Maps MIRX cells and layer indices into local model coordinates for either coverage method.
#[derive(Clone, Copy)]
pub(crate) struct LayerGrid {
    pub(crate) size: [u16; 2],
    pub(crate) pivot: [Fixed; 2],
    pub(crate) layer_pivot: Fixed,
}
impl LayerGrid {
    pub(crate) fn new(size: [u16; 2], pivot: [i32; 3]) -> Self {
        let [x, z, layer_pivot] = pivot.map(|q8| Fixed::from_ratio(q8, 256));
        Self {
            size,
            pivot: [x, z],
            layer_pivot,
        }
    }
    pub(crate) fn prepared(asset: &(impl SampleSource + ?Sized)) -> Self {
        let [w, h, _] = asset.extent();
        Self::new([w, h], asset.pivot_q8())
    }
    pub(crate) fn at(self, x: Fixed, y: Fixed) -> [Fixed; 2] {
        [x - self.pivot[0], self.pivot[1] - y]
    }
    pub(crate) fn elevation(self, layer: u16, spacing: Fixed) -> Fixed {
        (Fixed::from(layer) - self.layer_pivot) * spacing
    }
}

/// Returns the coarsest model level whose cell fits within the allowed projected width.
pub fn select_level<'a>(
    asset: &PreparedSpriteStack<'a>,
    scale: Fixed,
    max_pixels: Fixed,
) -> SparseLevel<'a> {
    asset.levels()[select_matching_level(asset, scale, max_pixels, |_| true)]
}

fn select_matching_level(
    asset: &(impl SampleSource + ?Sized),
    scale: Fixed,
    max_pixels: Fixed,
    accepts_step: impl Fn(u16) -> bool,
) -> usize {
    (0..asset.level_count())
        .rev()
        .find(|&index| {
            let step = asset.level(index).step();
            fits_level(scale, step, max_pixels) && accepts_step(step)
        })
        .unwrap_or(0)
}

pub(crate) fn fits_level(scale: Fixed, step: u16, max_pixels: Fixed) -> bool {
    scale.is_positive() && scale <= max_pixels / i32::from(step)
}

#[derive(Clone, Copy)]
struct PreparedLayer {
    camera: [Fixed; 3],
    drop: Fixed,
    bounds: Option<[[i16; 4]; 2]>,
}

/// Bounded per-instance work for a sampled sprite. Every tile of a frame borrows the same projection, sample footprint and ordered layers.
pub struct ProjectedStack<'a, const N: usize> {
    core: ProjectionWork,
    level: &'a SparseLevel<'a>,
    layers: [Option<PreparedLayer>; N],
    order: [usize; N],
    offsets: [[Fixed; 2]; 64],
}
impl<'a, const N: usize> ProjectedStack<'a, N> {
    /// Projects a model with up to N layers. A layer offset moves its samples vertically in screen pixels. Returning None hides the layer.
    pub fn new(
        model: &PreparedSpriteStack<'a>,
        transform: StackTransform,
        p: &Projection,
        max_cell_pixels: Fixed,
        layer_offset: impl FnMut(usize, usize) -> Option<Fixed>,
    ) -> Option<Self> {
        let len = usize::from(model.extent()[2]);
        let mut layers = [None; N];
        let mut order = [0; N];
        let mut offsets = [[Fixed::ZERO; 2]; 64];
        let core = ProjectionWork::new(
            model,
            transform,
            p,
            max_cell_pixels,
            ProjectionBuffers {
                layers: layers.get_mut(..len)?,
                order: order.get_mut(..len)?,
                offsets: &mut offsets,
            },
            layer_offset,
        )?;
        Some(Self {
            level: &model.levels()[core.level],
            core,
            layers,
            order,
            offsets,
        })
    }
    pub fn level(&self) -> SparseLevel<'a> {
        *self.level
    }
    /// Screen x, y, reference scale and camera depth of the pivot. A hidden pivot uses the near-plane scale.
    pub fn center(&self) -> [Fixed; 4] {
        self.core.center
    }
    pub fn prepare_regions(&mut self, p: &Projection) {
        self.core
            .prepare_regions(*self.level, &mut self.layers[..self.level.layer_count()], p);
    }
    /// Borrows the prepared instance for drawing any number of tiles.
    pub fn view(&self) -> SpriteView<'_, 'a> {
        let count = self.level.layer_count();
        SpriteView {
            core: &self.core,
            level: self.level,
            layers: &self.layers[..count],
            order: &self.order[..count],
            offsets: SampleOffsets::Wide(&self.offsets[..self.core.samples * self.core.samples]),
        }
    }
}

struct PreparedStack {
    core: Option<ProjectionWork>,
    layers: Range<usize>,
    offsets: Range<usize>,
}

#[derive(Clone, Copy)]
enum SampleOffsets<'a> {
    Wide(&'a [[Fixed; 2]]),
    Packed(&'a [[i16; 2]]),
}

enum OffsetPool {
    Packed(Vec<[i16; 2]>),
    Wide(Vec<[Fixed; 2]>),
}

impl Default for OffsetPool {
    fn default() -> Self {
        Self::Packed(Vec::new())
    }
}

impl OffsetPool {
    fn append(
        &mut self,
        offsets: &[[Fixed; 2]],
        [min, max]: [[Fixed; 2]; 2],
    ) -> Result<Range<usize>, RenderError> {
        const MIN: Fixed = Fixed::from_int(-128);
        const END: Fixed = Fixed::from_int(128);
        if let Self::Packed(pool) = self {
            if min.iter().all(|&v| v >= MIN) && max.iter().all(|&v| v < END) {
                let start = pool.len();
                pool.try_reserve_exact(offsets.len())
                    .map_err(|_| RenderError::MissingWorkspace)?;
                pool.extend(
                    offsets
                        .iter()
                        .map(|offset| offset.map(|v| (v * 256).to_int() as i16)),
                );
                return Ok(start..pool.len());
            }
            let mut wide = Vec::new();
            let capacity = pool
                .capacity()
                .max(pool.len().saturating_add(offsets.len()));
            wide.try_reserve_exact(capacity)
                .map_err(|_| RenderError::MissingWorkspace)?;
            wide.extend(pool.iter().copied().map(expand_offset));
            *self = Self::Wide(wide);
        }
        let Self::Wide(pool) = self else {
            unreachable!()
        };
        let start = pool.len();
        pool.try_reserve_exact(offsets.len())
            .map_err(|_| RenderError::MissingWorkspace)?;
        pool.extend_from_slice(offsets);
        Ok(start..pool.len())
    }

    fn clear(&mut self) {
        match self {
            Self::Packed(pool) => pool.clear(),
            Self::Wide(pool) => pool.clear(),
        }
    }

    fn offsets(&self, range: Range<usize>) -> SampleOffsets<'_> {
        match self {
            Self::Packed(pool) => SampleOffsets::Packed(&pool[range]),
            Self::Wide(pool) => SampleOffsets::Wide(&pool[range]),
        }
    }

    fn storage_bytes(&self) -> usize {
        match self {
            Self::Packed(pool) => pool.capacity() * size_of::<[i16; 2]>(),
            Self::Wide(pool) => pool.capacity() * size_of::<[Fixed; 2]>(),
        }
    }
}

fn expand_offset(offset: [i16; 2]) -> [Fixed; 2] {
    offset.map(|v| Fixed::from_ratio(i32::from(v), 256))
}

/// Per-viewport projection storage shared by all sampled instances.
#[derive(Default)]
pub(crate) struct ViewStacks {
    stacks: Vec<PreparedStack>,
    layers: Vec<Option<PreparedLayer>>,
    order: Vec<usize>,
    offsets: OffsetPool,
}
impl ViewStacks {
    pub(crate) fn storage_bytes(&self) -> usize {
        self.stacks.capacity() * size_of::<PreparedStack>()
            + self.layers.capacity() * size_of::<Option<PreparedLayer>>()
            + self.order.capacity() * size_of::<usize>()
            + self.offsets.storage_bytes()
    }

    pub(crate) fn reset(&mut self) {
        self.stacks.clear();
        self.offsets.clear();
    }

    pub(crate) fn push_with(
        &mut self,
        asset: &(impl SampleSource + ?Sized),
        transform: StackTransform,
        p: &Projection,
        max_cell_pixels: Fixed,
        prepare_regions: bool,
        layer_offset: impl FnMut(usize, usize) -> Option<Fixed>,
    ) -> Result<usize, RenderError> {
        let count = usize::from(asset.extent()[2]);
        self.stacks
            .try_reserve_exact(1)
            .map_err(|_| RenderError::MissingWorkspace)?;
        let start = self.stacks.last().map_or(0, |stack| stack.layers.end);
        let end = start
            .checked_add(count)
            .ok_or(RenderError::MissingWorkspace)?;
        if end > self.layers.len() {
            let missing = end - self.layers.len();
            self.layers
                .try_reserve_exact(missing)
                .map_err(|_| RenderError::MissingWorkspace)?;
            self.order
                .try_reserve_exact(missing)
                .map_err(|_| RenderError::MissingWorkspace)?;
            self.layers.resize(end, None);
            self.order.resize(end, 0);
        }
        let range = start..end;
        let layers = &mut self.layers[range.clone()];
        let mut offsets = [[Fixed::ZERO; 2]; 64];
        let core = ProjectionWork::new(
            asset,
            transform,
            p,
            max_cell_pixels,
            ProjectionBuffers {
                layers,
                order: &mut self.order[range.clone()],
                offsets: &mut offsets,
            },
            layer_offset,
        );
        let offsets = if let Some(core) = core.as_ref() {
            if prepare_regions {
                core.prepare_regions(asset.level(core.level), layers, p);
            }
            self.offsets
                .append(&offsets[..core.samples * core.samples], core.sample_bounds)?
        } else {
            0..0
        };
        let index = self.stacks.len();
        self.stacks.push(PreparedStack {
            core,
            layers: range,
            offsets,
        });
        Ok(index)
    }

    pub(crate) fn view<'a>(
        &self,
        index: usize,
        asset: &'a PreparedSpriteStack<'a>,
    ) -> Option<SpriteView<'_, 'a>> {
        let stack = &self.stacks[index];
        let core = stack.core.as_ref()?;
        Some(self.view_level(stack, core, &asset.levels()[core.level]))
    }

    pub(crate) fn with_generated_view(
        &self,
        index: usize,
        asset: &crate::format::GeneratedStack,
        draw: impl FnOnce(SpriteView<'_, '_>),
    ) {
        let stack = &self.stacks[index];
        if let Some(core) = &stack.core {
            let level = SampleSource::level(asset, core.level);
            draw(self.view_level(stack, core, &level));
        }
    }

    fn view_level<'s, 'a>(
        &'s self,
        stack: &PreparedStack,
        core: &'s ProjectionWork,
        level: &'s SparseLevel<'a>,
    ) -> SpriteView<'s, 'a> {
        SpriteView {
            core,
            level,
            layers: &self.layers[stack.layers.clone()],
            order: &self.order[stack.layers.clone()],
            offsets: self.offsets.offsets(stack.offsets.clone()),
        }
    }
}

/// Borrows the prepared sample positions, layer order and visibility for one instance.
pub struct SpriteView<'s, 'a> {
    core: &'s ProjectionWork,
    level: &'s SparseLevel<'a>,
    layers: &'s [Option<PreparedLayer>],
    order: &'s [usize],
    offsets: SampleOffsets<'s>,
}
impl SpriteView<'_, '_> {
    pub(crate) fn step(&self) -> u16 {
        self.level.step()
    }
    /// Visits each covered sample that passes the scene depth test, in layer order. The callback can shade the fragment directly or record coverage for a subsequent pass.
    pub fn rasterize(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        p: &Projection,
        depth_bias: Fixed,
        fragment: impl FnMut(&mut SceneCanvas<'_, '_>, usize, &StackSample, Fixed),
    ) -> [i32; 4] {
        self.rasterize_impl(canvas, p, depth_bias, None, fragment)
    }

    /// Same as [`Self::rasterize`], reusing the 64-slot perspective footprint cache
    /// inside `scratch` for higher hit rates on large perspective stacks with zero
    /// stack growth and zero allocations.
    pub fn rasterize_with_scratch(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        p: &Projection,
        depth_bias: Fixed,
        scratch: &mut VoxelScratch,
        fragment: impl FnMut(&mut SceneCanvas<'_, '_>, usize, &StackSample, Fixed),
    ) -> [i32; 4] {
        self.rasterize_impl(canvas, p, depth_bias, Some(scratch), fragment)
    }

    fn rasterize_impl(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        p: &Projection,
        depth_bias: Fixed,
        scratch: Option<&mut VoxelScratch>,
        mut fragment: impl FnMut(&mut SceneCanvas<'_, '_>, usize, &StackSample, Fixed),
    ) -> [i32; 4] {
        let clip = canvas.color.clip;
        let mut bounds = [clip[2], clip[3], clip[0] - 1, clip[1] - 1];
        self.visit_with_scratch(clip, p, scratch, |x, y, sample, depth| {
            let at = canvas.color.index(x, y);
            if canvas.depth[at] >= depth - depth_bias {
                fragment(canvas, at, sample, depth);
                bounds = [
                    bounds[0].min(x),
                    bounds[1].min(y),
                    bounds[2].max(x),
                    bounds[3].max(y),
                ];
            }
        });
        bounds
    }

    fn visit_with_scratch(
        &self,
        clip: [i32; 4],
        p: &Projection,
        scratch: Option<&mut VoxelScratch>,
        sample: impl FnMut(i32, i32, &StackSample, Fixed),
    ) {
        mirui::trace_span!("sprite_stack.samples");
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            return;
        }
        if p.perspective.is_zero() {
            self.visit_ortho(clip, p, sample);
            return;
        }
        if let Some(scratch) = scratch {
            let (cache, gen_tag) = scratch.next_footprint_gen();
            self.visit_perspective_cached::<64>(clip, p, cache, gen_tag, sample);
            return;
        }
        if self.core.samples <= 4 {
            // 8 * 84 B = 672 B on stack: safe for constrained MCU task stacks.
            let mut cache = [Footprint::<16>::EMPTY; 8];
            self.visit_perspective_cached::<16>(clip, p, &mut cache, 1, sample);
        } else {
            // 2 * 276 B = 552 B on stack: keeps stack usage bounded for zoomed views.
            let mut cache = [Footprint::<64>::EMPTY; 2];
            self.visit_perspective_cached::<64>(clip, p, &mut cache, 1, sample);
        }
    }

    #[inline]
    fn visible_layer_voxels(
        &self,
        index: usize,
        layer: &PreparedLayer,
        clip: [i32; 4],
    ) -> &[StackSample] {
        let voxels = self.level.layer(index).unwrap_or_default();
        let Some(bands) = layer.bounds else {
            return voxels;
        };
        let [left, top, right, bottom] = clip;
        let visible = bands.map(|[x0, y0, x1, y1]| {
            i32::from(x0) < right
                && (x1 == i16::MAX || i32::from(x1) > left)
                && i32::from(y0) < bottom
                && (y1 == i16::MAX || i32::from(y1) > top)
        });
        let mid = voxels.len() / 2;
        match visible {
            [false, false] => &[],
            [true, false] => &voxels[..mid],
            [false, true] => &voxels[mid..],
            [true, true] => voxels,
        }
    }

    fn visit_ortho(
        &self,
        clip: [i32; 4],
        p: &Projection,
        mut sample: impl FnMut(i32, i32, &StackSample, Fixed),
    ) {
        let count = self.core.samples * self.core.samples;
        let mut footprint = Footprint::<64>::EMPTY;
        footprint.fill(1, 1, p.scale, self.core.center[2], self.offsets);
        if footprint.is_overflowed() {
            self.visit_uncached(clip, p, sample);
            return;
        }
        let m = p.scale;
        for &index in self.order {
            let Some(layer) = &self.layers[index] else {
                continue;
            };
            let voxels = self.visible_layer_voxels(index, layer, clip);
            if voxels.is_empty() {
                continue;
            }
            let [bu, bv, bw] = layer.camera;
            for voxel in voxels {
                let vx = i32::from(voxel.x);
                let vy = i32::from(voxel.y);
                let depth = self.core.grid.axis(bv, 1, vx, vy);
                let x = p.center[0] + m * self.core.grid.axis(bu, 0, vx, vy);
                let y = p.center[1] - m * (self.core.grid.axis(bw, 2, vx, vy) + p.slope * depth)
                    + layer.drop;
                emit_cached_footprint(&footprint, count, x, y, clip, |xx, yy| {
                    if xx >= clip[0] && yy >= clip[1] && xx < clip[2] && yy < clip[3] {
                        sample(xx, yy, voxel, depth);
                    }
                });
            }
        }
    }

    fn visit_perspective_cached<const CAP: usize>(
        &self,
        clip: [i32; 4],
        p: &Projection,
        cache: &mut [Footprint<CAP>],
        gen_tag: u32,
        mut sample: impl FnMut(i32, i32, &StackSample, Fixed),
    ) {
        debug_assert!(cache.len().is_power_of_two());
        let mask = cache.len() - 1;
        let count = self.core.samples * self.core.samples;
        let reference = self.core.center[2];
        for &index in self.order {
            let Some(layer) = &self.layers[index] else {
                continue;
            };
            let voxels = self.visible_layer_voxels(index, layer, clip);
            if voxels.is_empty() {
                continue;
            }
            let [bu, bv, bw] = layer.camera;
            for voxel in voxels {
                let vx = i32::from(voxel.x);
                let vy = i32::from(voxel.y);
                let depth = self.core.grid.axis(bv, 1, vx, vy);
                let den = Fixed::ONE + p.apply_perspective(depth);
                if den < SPRITE_NEAR_DENOMINATOR {
                    continue;
                }
                let den_bits = den.to_bits();
                let slot = &mut cache[(den_bits as usize) & mask];
                if slot.gen_tag != gen_tag || slot.den_bits != den_bits {
                    slot.fill(den_bits, gen_tag, p.scale / den, reference, self.offsets);
                }
                let m = slot.scale;
                let x = p.center[0] + m * self.core.grid.axis(bu, 0, vx, vy);
                let y = p.center[1] - m * (self.core.grid.axis(bw, 2, vx, vy) + p.slope * depth)
                    + layer.drop;
                if slot.is_overflowed() {
                    self.emit_voxel_uncached([x, y, m, depth], voxel, clip, &mut sample);
                } else {
                    emit_cached_footprint(slot, count, x, y, clip, |xx, yy| {
                        if xx >= clip[0] && yy >= clip[1] && xx < clip[2] && yy < clip[3] {
                            sample(xx, yy, voxel, depth);
                        }
                    });
                }
            }
        }
    }

    fn visit_uncached(
        &self,
        clip: [i32; 4],
        p: &Projection,
        mut sample: impl FnMut(i32, i32, &StackSample, Fixed),
    ) {
        for &index in self.order {
            let Some(layer) = &self.layers[index] else {
                continue;
            };
            let voxels = self.visible_layer_voxels(index, layer, clip);
            for voxel in voxels {
                let Some(projected) = self.core.project(layer, voxel, p) else {
                    continue;
                };
                self.emit_voxel_uncached(projected, voxel, clip, &mut sample);
            }
        }
    }

    fn emit_voxel_uncached(
        &self,
        [x, y, m, depth]: [Fixed; 4],
        voxel: &StackSample,
        clip: [i32; 4],
        sample: &mut impl FnMut(i32, i32, &StackSample, Fixed),
    ) {
        let center = self.core.center;
        let xs = self.core.sample_ends(x, 0, m);
        if xs[0].max(xs[1]) < clip[0] || xs[0].min(xs[1]) >= clip[2] {
            return;
        }
        let ys = self.core.sample_ends(y, 1, m);
        if ys[0].max(ys[1]) < clip[1] || ys[0].min(ys[1]) >= clip[3] {
            return;
        }
        let fixed_x = xs[0] == xs[1];
        let fixed_y = ys[0] == ys[1];
        let mut mark = |xx, yy| {
            if xx >= clip[0] && yy >= clip[1] && xx < clip[2] && yy < clip[3] {
                sample(xx, yy, voxel, depth);
            }
        };
        if (fixed_x && ys[0].abs_diff(ys[1]) <= 1) || (fixed_y && xs[0].abs_diff(xs[1]) <= 1) {
            mark(xs[0], ys[0]);
            if !(fixed_x && fixed_y) {
                mark(xs[1], ys[1]);
            }
            return;
        }
        let mut emit_offset = |offset: [Fixed; 2]| {
            let xx = if fixed_x {
                xs[0]
            } else {
                ((x + offset[0] * m / center[2]).round()).trunc_to_int()
            };
            if xx < clip[0] || xx >= clip[2] {
                return;
            }
            let yy = if fixed_y {
                ys[0]
            } else {
                ((y + offset[1] * m / center[2]).round()).trunc_to_int()
            };
            mark(xx, yy);
        };
        match self.offsets {
            SampleOffsets::Wide(offsets) => {
                for &offset in offsets {
                    emit_offset(offset);
                }
            }
            SampleOffsets::Packed(offsets) => {
                for &offset in offsets {
                    emit_offset(expand_offset(offset));
                }
            }
        }
    }

    /// Draws opaque fragments in a caller-supplied material, updating shared depth.
    pub fn draw(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        projection: &Projection,
        mut shade: impl FnMut(&StackSample) -> u32,
    ) {
        self.rasterize(
            canvas,
            projection,
            Fixed::ZERO,
            |tile, at, sample, depth| {
                tile.depth[at] = depth;
                tile.put(at, shade(sample));
            },
        );
    }

    /// Same as [`Self::draw`], reusing the 64-slot perspective footprint cache in `scratch`.
    pub fn draw_with_scratch(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        projection: &Projection,
        scratch: &mut VoxelScratch,
        mut shade: impl FnMut(&StackSample) -> u32,
    ) {
        self.rasterize_with_scratch(
            canvas,
            projection,
            Fixed::ZERO,
            scratch,
            |tile, at, sample, depth| {
                tile.depth[at] = depth;
                tile.put(at, shade(sample));
            },
        );
    }

    /// Shades the nearest nonzero material tag per pixel. Zero tags are holes. Material and outline colors are opaque. Opacity fades the material over the existing scene; submit fading surfaces after opaque geometry in back-to-front order.
    pub fn draw_masked(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        projection: &Projection,
        paint: SpritePaint,
        tag: impl Fn(&StackSample) -> u8,
        shade: impl FnMut(u8) -> u32,
    ) {
        self.draw_masked_impl(
            (canvas.color, canvas.depth),
            NarrowMask(canvas.mask),
            projection,
            paint,
            None,
            tag,
            shade,
        );
    }

    /// Same as [`Self::draw_masked`], reusing the 64-slot perspective footprint cache in `scratch`.
    pub fn draw_masked_with_scratch(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        projection: &Projection,
        paint: SpritePaint,
        scratch: &mut VoxelScratch,
        tag: impl Fn(&StackSample) -> u8,
        shade: impl FnMut(u8) -> u32,
    ) {
        self.draw_masked_impl(
            (canvas.color, canvas.depth),
            NarrowMask(canvas.mask),
            projection,
            paint,
            Some(scratch),
            tag,
            shade,
        );
    }

    pub(crate) fn draw_masked_wide(
        &self,
        canvas: &mut SceneCanvas<'_, '_>,
        upper: &mut [u8],
        projection: &Projection,
        paint: SpritePaint,
        tag: impl Fn(&StackSample) -> u16,
        shade: impl FnMut(u16) -> u32,
    ) {
        let size = canvas.mask.len().div_ceil(4);
        self.draw_masked_impl(
            (canvas.color, canvas.depth),
            WideMask {
                bytes: canvas.mask,
                upper: &mut upper[..size],
            },
            projection,
            paint,
            None,
            tag,
            shade,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_masked_impl<T: Mask>(
        &self,
        (color, depths): (&mut Canvas<'_>, &mut [Fixed]),
        mut mask: T,
        projection: &Projection,
        paint: SpritePaint,
        mut scratch: Option<&mut VoxelScratch>,
        tag: impl Fn(&StackSample) -> T::Tag,
        mut shade: impl FnMut(T::Tag) -> u32,
    ) {
        let SpritePaint {
            opacity,
            outline,
            depth_bias,
        } = paint;
        if !opacity.is_positive() {
            return;
        }
        mask.clear();
        let [l, t, r, b] = color.clip;
        let halo = i32::from(outline.is_some());
        let clip = [l - halo, t - halo, r + halo, b + halo];
        let mut bounds = [r, b, l - 1, t - 1];
        let mut missing = [clip[2], clip[3], clip[0], clip[1]];
        self.visit_with_scratch(
            clip,
            projection,
            scratch.as_deref_mut(),
            |x, y, sample, depth| {
                let material = tag(sample);
                if material == T::Tag::default() {
                    return;
                }
                if color.contains(x, y) {
                    let at = color.index(x, y);
                    let z = depth - depth_bias;
                    if z <= depths[at] {
                        depths[at] = z;
                        mask.set(at, material);
                        bounds = [
                            bounds[0].min(x),
                            bounds[1].min(y),
                            bounds[2].max(x),
                            bounds[3].max(y),
                        ];
                        return;
                    }
                    if mask.get(at) != T::Tag::default() {
                        return;
                    }
                }
                if outline.is_some() {
                    missing = [
                        missing[0].min(x),
                        missing[1].min(y),
                        missing[2].max(x + 1),
                        missing[3].max(y + 1),
                    ];
                }
            },
        );
        for y in (bounds[1] - halo).max(t)..=(bounds[3] + halo).min(b - 1) {
            for x in (bounds[0] - halo).max(l)..=(bounds[2] + halo).min(r - 1) {
                let at = color.index(x, y);
                let material = mask.get(at);
                if material == T::Tag::default() {
                    if let Some(outline) = outline {
                        let pitch = color.pitch;
                        let mut nearest = Fixed::MAX;
                        let mut neighbor = |n: usize| {
                            if mask.get(n) != T::Tag::default() {
                                nearest = nearest.min(depths[n]);
                            }
                        };
                        if x > l {
                            neighbor(at - 1);
                        }
                        if x + 1 < r {
                            neighbor(at + 1);
                        }
                        if y > t {
                            neighbor(at - pitch);
                        }
                        if y + 1 < b {
                            neighbor(at + pitch);
                        }
                        if nearest < depths[at] {
                            depths[at] = nearest;
                            color.put(at, outline);
                        }
                    }
                    continue;
                }
                let mut shaded = shade(material);
                if opacity < Fixed::ONE {
                    let [r, g, b, a] = color.get(at).to_le_bytes();
                    let background = mirui::types::Color::rgba(r, g, b, a);
                    let [r, g, b, _] = shaded.to_le_bytes();
                    let material = mirui::types::Color::rgb(r, g, b);
                    let mixed = if a == 255 {
                        mirui::types::Color::lerp(background, material, opacity)
                    } else {
                        let alpha = (opacity * 255).round().to_int() as u8;
                        mirui::render::texture::blend_straight_source_over(
                            &material,
                            &background,
                            alpha,
                        )
                    };
                    shaded = u32::from_le_bytes([mixed.r, mixed.g, mixed.b, mixed.a]);
                }
                color.put(at, shaded);
            }
        }
        let Some(outline) = outline.filter(|_| missing[0] < missing[2]) else {
            return;
        };
        mirui::trace_span!("sprite_stack.outline");
        // A clipped or occluded center can still contribute a visible contour on
        // its neighbor. Fully visible sprites already resolved all four neighbors.
        self.visit_with_scratch(missing, projection, scratch, |x, y, sample, depth| {
            if color.contains(x, y) && mask.get(color.index(x, y)) != T::Tag::default() {
                return;
            }
            if tag(sample) == T::Tag::default() {
                return;
            }
            let z = depth - depth_bias;
            for (x, y) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if !color.contains(x, y) {
                    continue;
                }
                let at = color.index(x, y);
                if mask.get(at) == T::Tag::default() && z < depths[at] {
                    depths[at] = z;
                    color.put(at, outline);
                }
            }
        });
    }
}

#[inline]
fn emit_cached_footprint<const CAP: usize>(
    footprint: &Footprint<CAP>,
    count: usize,
    x: Fixed,
    y: Fixed,
    clip: [i32; 4],
    mut mark: impl FnMut(i32, i32),
) {
    let x_round = x.to_bits() + 128;
    let y_round = y.to_bits() + 128;
    let x0 = (x_round + i32::from(footprint.bounds[0])) >> 8;
    let x1 = (x_round + i32::from(footprint.bounds[2])) >> 8;
    if x1 < clip[0] || x0 >= clip[2] {
        return;
    }
    let y0 = (y_round + i32::from(footprint.bounds[1])) >> 8;
    let y1 = (y_round + i32::from(footprint.bounds[3])) >> 8;
    if y1 < clip[1] || y0 >= clip[3] {
        return;
    }
    let span_x = x1 - x0;
    let span_y = y1 - y0;
    if span_x + span_y <= 1 {
        mark(x0, y0);
        if span_x + span_y != 0 {
            mark(x1, y1);
        }
        return;
    }
    let bx = x_round - (x0 << 8);
    let by = y_round - (y0 << 8);
    if span_x < 8 && span_y < 8 {
        let mut covered = 0u64;
        for &[ox, oy] in &footprint.offsets[..count] {
            let col = ((bx + i32::from(ox)) >> 8) as u32;
            let row = ((by + i32::from(oy)) >> 8) as u32;
            covered |= 1u64 << (row * 8 + col);
        }
        while covered != 0 {
            let bit = covered.trailing_zeros() as i32;
            mark(x0 + (bit & 7), y0 + (bit >> 3));
            covered &= covered - 1;
        }
    } else {
        for &[ox, oy] in &footprint.offsets[..count] {
            let col = (bx + i32::from(ox)) >> 8;
            let row = (by + i32::from(oy)) >> 8;
            mark(x0 + col, y0 + row);
        }
    }
}

/// Returns whether a perspective stack is viewed steeply enough that exposed-face
/// homography ([`draw_steep_faces`]) avoids inter-layer point-sampling gaps.
pub fn should_use_steep(transform: &StackTransform, projection: &Projection) -> bool {
    if !projection.perspective.is_positive()
        || !projection.scale.is_positive()
        || !transform.scale.is_positive()
        || !transform.layer_spacing.is_positive()
    {
        return false;
    }
    let [_, d, v] = transform.origin;
    let den = Fixed::ONE + projection.apply_perspective(d);
    if den < SPRITE_NEAR_DENOMINATOR {
        return false;
    }
    let near = den - projection.apply_perspective(transform.depth_radius);
    if near < SPRITE_NEAR_DENOMINATOR {
        return false;
    }
    let reference = projection.scale / den;
    let below = projection.apply_perspective(-(v + projection.slope * d));
    below >= den * Fixed::from_ratio(1, 5) && below * reference >= den * Fixed::HALF
}

/// Steep-angle perspective exposed-face homography rasterizer backed by reusable
/// [`VoxelScratch`] buffers (zero `thread_local!`, zero steady-state allocations,
/// `< 512 B` stack frame).
///
/// Reparameterizes homogeneous Z with `focal = 1 / perspective` (preserving
/// precision and supporting non-zero `projection.slope` and anisotropic axes),
/// projects the 8-corner model AABB against `canvas.color.clip` **before**
/// unpacking the voxel volume, and skips per-slice cell extraction whenever a
/// slice lies outside the active tile clip.
///
/// Returns `true` when the stack was handled (including early clip rejection),
/// or `false` when the caller should fall back to [`SpriteView::draw_with_scratch`]
/// (e.g. near-plane crossing, extent exceeding `scratch.max_extent()`, or > 255 colors).
pub fn draw_steep_faces(
    model: &PreparedSpriteStack<'_>,
    transform: StackTransform,
    projection: &Projection,
    canvas: &mut SceneCanvas<'_, '_>,
    scratch: &mut VoxelScratch,
    mut shade: impl FnMut(u8) -> u32,
) -> bool {
    let dims = model.extent().map(usize::from);
    let [w, h, layers] = dims;
    let Some(&level) = model.levels().first() else {
        return false;
    };
    if w == 0
        || h == 0
        || layers == 0
        || w > usize::from(scratch.max_extent[0])
        || h > usize::from(scratch.max_extent[1])
        || layers > usize::from(scratch.max_extent[2])
        || model.palette().len() > usize::from(EMPTY_VOXEL)
        || level.step() != 1
        || !projection.perspective.is_positive()
        || !projection.scale.is_positive()
        || !transform.scale.is_positive()
        || !transform.layer_spacing.is_positive()
    {
        return false;
    }
    let clip = canvas.color.clip;
    if clip[0] >= clip[2] || clip[1] >= clip[3] {
        return true;
    }

    // Reparameterize homogeneous coordinates by multiplying by `focal = 1 / perspective`:
    //   H' = [scale * focal * right, -scale * focal * (up + slope * depth), depth + focal]
    // Screen coordinates remain exact (`cx + H'.x / H'.z`), precision stays O(1),
    // and depth recovers with one subtraction (`depth = H'.z - focal`).
    let perspective = projection.perspective.to_bits() as f64 / 65536.0;
    if !perspective.is_finite() || perspective <= 0.0 {
        return false;
    }
    let focal = 1.0 / perspective;
    let scale = f64::from(projection.scale.to_f32());
    let sf = scale * focal;
    let slope = f64::from(projection.slope.to_f32());
    let center = [
        f64::from(projection.center[0].to_f32()),
        f64::from(projection.center[1].to_f32()),
    ];
    let project_vec = |[a, b, c]: [f64; 3]| [sf * a, -sf * (c + slope * b), b];

    let t_scale = f64::from(transform.scale.to_f32());
    let spacing = f64::from(transform.layer_spacing.to_f32());
    let right = transform.axes[0].map(|v| f64::from(v.to_f32()) * t_scale);
    let forward = transform.axes[1].map(|v| f64::from(v.to_f32()) * t_scale);
    let up = transform.axes[2].map(|v| f64::from(v.to_f32()) * t_scale * spacing);
    let axes = [
        project_vec(right),
        project_vec([-forward[0], -forward[1], -forward[2]]),
        project_vec(up),
    ];
    let mut base = project_vec(transform.origin.map(|v| f64::from(v.to_f32())));
    base[2] += focal;
    for (axis, q) in axes.into_iter().zip(model.pivot_q8()) {
        let pivot = f64::from(q) / 256.0;
        for j in 0..3 {
            base[j] -= pivot * axis[j];
        }
    }

    // Early 8-corner near-plane and clip rejection BEFORE touching scratch.volume.
    let min_hz = focal * 0.2;
    let mut bbox_x0 = f64::INFINITY;
    let mut bbox_y0 = f64::INFINITY;
    let mut bbox_x1 = f64::NEG_INFINITY;
    let mut bbox_y1 = f64::NEG_INFINITY;
    for cx_end in [-0.5, w as f64 - 0.5] {
        for cy_end in [-0.5, h as f64 - 0.5] {
            for cz_end in [-0.5, layers as f64 - 0.5] {
                let hx = base[0] + cx_end * axes[0][0] + cy_end * axes[1][0] + cz_end * axes[2][0];
                let hy = base[1] + cx_end * axes[0][1] + cy_end * axes[1][1] + cz_end * axes[2][1];
                let hz = base[2] + cx_end * axes[0][2] + cy_end * axes[1][2] + cz_end * axes[2][2];
                if !hz.is_finite() || hz < min_hz {
                    return false;
                }
                let sx = center[0] + hx / hz;
                let sy = center[1] + hy / hz;
                bbox_x0 = bbox_x0.min(sx);
                bbox_y0 = bbox_y0.min(sy);
                bbox_x1 = bbox_x1.max(sx);
                bbox_y1 = bbox_y1.max(sy);
            }
        }
    }
    if ceil_i32_f64(bbox_x1) < clip[0]
        || floor_i32_f64(bbox_x0) >= clip[2]
        || ceil_i32_f64(bbox_y1) < clip[1]
        || floor_i32_f64(bbox_y0) >= clip[3]
    {
        return true;
    }

    // Unpack only the exact padded `(w + 2) * (h + 2) * (layers + 2)` sub-volume.
    #[cfg(test)]
    {
        scratch.steep_unpacks += 1;
    }
    let stride = [1, w + 2, (w + 2) * (h + 2)];
    let vol_len = stride[2] * (layers + 2);
    let offset = stride[0] + stride[1] + stride[2];
    let volume = &mut scratch.volume[..vol_len];
    volume.fill(EMPTY_VOXEL);
    for z in 0..layers {
        for s in level.layer(z).unwrap_or_default() {
            volume[offset + z * stride[2] + usize::from(s.y) * stride[1] + usize::from(s.x)] =
                s.color;
        }
    }

    let focal_f32 = focal as f32;
    let center_f32 = [center[0] as f32, center[1] as f32];
    let cells_buf = &mut scratch.cells;

    for [a, b, d] in [[0, 1, 2], [1, 2, 0], [0, 2, 1]] {
        let [x, y, z] = [axes[a], axes[b], axes[d]];
        let [nx, ny, nz] = [dims[a], dims[b], dims[d]];
        let [ix, iy, iz] = [stride[a], stride[b], stride[d]];
        let normal = cross64(x, y);
        let sign = dot64(normal, z);
        let face_len = nx * ny;
        for k in 0..=nz {
            let kf = k as f64 - 0.5;
            let o = [
                base[0] + kf * z[0],
                base[1] + kf * z[1],
                base[2] + kf * z[2],
            ];
            let det = dot64(normal, o);
            let side = usize::from(det * sign > 0.0);
            if side + k == 0 || side + k > nz || det.abs() <= 1e-9 {
                continue;
            }
            // Early per-slice clip check before scanning `volume` into `cells`.
            if !slice_intersects_clip([x, y, o], [0, 0, nx - 1, ny - 1], center, clip) {
                continue;
            }
            let occupied = offset + (side + k - 1) * iz;
            let vacant = offset + k * iz - side * iz;
            let cells = &mut cells_buf[..face_len];
            cells.fill(EMPTY_VOXEL);
            let (mut minx, mut miny, mut maxx, mut maxy) = (nx, ny, 0usize, 0usize);
            for row in 0..ny {
                let row_off = row * iy;
                let cell_row = row * nx;
                for col in 0..nx {
                    let index = row_off + col * ix;
                    let color = volume[occupied + index];
                    if color != EMPTY_VOXEL && volume[vacant + index] == EMPTY_VOXEL {
                        minx = minx.min(col);
                        miny = miny.min(row);
                        maxx = maxx.max(col);
                        maxy = maxy.max(row);
                        cells[cell_row + col] = color;
                    }
                }
            }
            if minx < nx {
                raster_steep_slice(
                    [x, y, o],
                    [minx, miny, maxx, maxy],
                    nx,
                    ny,
                    cells,
                    center,
                    center_f32,
                    focal_f32,
                    clip,
                    canvas,
                    &mut shade,
                );
            }
        }
    }
    true
}

#[inline]
fn cross64(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn dot64(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn floor_i32_f32(v: f32) -> i32 {
    let i = v as i32;
    i.saturating_sub(i32::from(v < i as f32))
}

#[inline]
fn floor_i32_f64(v: f64) -> i32 {
    let i = v as i32;
    i.saturating_sub(i32::from(v < i as f64))
}

#[inline]
fn ceil_i32_f64(v: f64) -> i32 {
    let i = v as i32;
    i.saturating_add(i32::from(v > i as f64))
}

fn slice_screen_bounds(
    [x, y, o]: [[f64; 3]; 3],
    [minx, miny, maxx, maxy]: [usize; 4],
    [cx, cy]: [f64; 2],
    [left, top, right, bottom]: [i32; 4],
) -> [i32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (right, bottom, left, top);
    for col in [minx as f64 - 0.5, maxx as f64 + 0.5] {
        for row in [miny as f64 - 0.5, maxy as f64 + 0.5] {
            let hx = o[0] + col * x[0] + row * y[0];
            let hy = o[1] + col * x[1] + row * y[1];
            let hz = o[2] + col * x[2] + row * y[2];
            let sx = cx + hx / hz;
            let sy = cy + hy / hz;
            x0 = x0.min(floor_i32_f64(sx));
            y0 = y0.min(floor_i32_f64(sy));
            x1 = x1.max(ceil_i32_f64(sx));
            y1 = y1.max(ceil_i32_f64(sy));
        }
    }
    [x0.max(left), y0.max(top), x1.min(right), y1.min(bottom)]
}

#[inline]
fn slice_intersects_clip(
    basis: [[f64; 3]; 3],
    range: [usize; 4],
    center: [f64; 2],
    clip: [i32; 4],
) -> bool {
    let [x0, y0, x1, y1] = slice_screen_bounds(basis, range, center, clip);
    x0 < x1 && y0 < y1
}

#[allow(clippy::too_many_arguments)]
fn raster_steep_slice(
    [x, y, o]: [[f64; 3]; 3],
    range: [usize; 4],
    nx: usize,
    ny: usize,
    cells: &[u8],
    center64: [f64; 2],
    [cx, cy]: [f32; 2],
    focal: f32,
    clip: [i32; 4],
    canvas: &mut SceneCanvas<'_, '_>,
    shade: &mut impl FnMut(u8) -> u32,
) {
    let [x0, y0, x1, y1] = slice_screen_bounds([x, y, o], range, center64, clip);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let normal64 = cross64(x, y);
    let det64 = dot64(normal64, o);
    let cols64 = cross64(y, o);
    let rows64 = cross64(o, x);
    let norm = normal64[0]
        .abs()
        .max(normal64[1].abs())
        .max(normal64[2].abs());
    if !norm.is_finite() || norm <= 0.0 {
        return;
    }
    let inv_norm = 1.0 / norm;
    let normal = normal64.map(|v| (v * inv_norm) as f32);
    let cols = cols64.map(|v| (v * inv_norm) as f32);
    let rows = rows64.map(|v| (v * inv_norm) as f32);
    let det = (det64 * inv_norm) as f32;

    for j in y0..y1 {
        let dy = j as f32 - cy;
        let a = dy * cols[1] + cols[2];
        let b = dy * rows[1] + rows[2];
        let c = dy * normal[1] + normal[2];
        for i in x0..x1 {
            let dx = i as f32 - cx;
            let denom = dx * normal[0] + c;
            if denom == 0.0 {
                continue;
            }
            let inv = 1.0 / denom;
            if !inv.is_finite() {
                continue;
            }
            let col = floor_i32_f32((dx * cols[0] + a) * inv + 0.5);
            let row = floor_i32_f32((dx * rows[0] + b) * inv + 0.5);
            if col < 0 || row < 0 || col as usize >= nx || row as usize >= ny {
                continue;
            }
            let slot = cells[row as usize * nx + col as usize];
            if slot == EMPTY_VOXEL {
                continue;
            }
            let hz = det * inv;
            if !hz.is_finite() {
                continue;
            }
            let depth = Fixed::from_f32(hz - focal);
            let at = canvas.color.index(i, j);
            if canvas.depth[at] >= depth {
                canvas.depth[at] = depth;
                canvas.put(at, shade(slot));
            }
        }
    }
}

trait Mask {
    type Tag: Copy + Default + Eq;
    fn clear(&mut self);
    fn get(&self, index: usize) -> Self::Tag;
    fn set(&mut self, index: usize, tag: Self::Tag);
}

struct NarrowMask<'a>(&'a mut [u8]);

impl Mask for NarrowMask<'_> {
    type Tag = u8;
    fn clear(&mut self) {
        self.0.fill(0);
    }
    fn get(&self, index: usize) -> u8 {
        self.0[index]
    }
    fn set(&mut self, index: usize, tag: u8) {
        self.0[index] = tag;
    }
}

struct WideMask<'a> {
    bytes: &'a mut [u8],
    upper: &'a mut [u8],
}

impl Mask for WideMask<'_> {
    type Tag = u16;
    fn clear(&mut self) {
        self.bytes.fill(0);
        self.upper.fill(0);
    }
    fn get(&self, index: usize) -> u16 {
        let shift = (index & 3) * 2;
        let upper = (self.upper[index >> 2] >> shift) & 3;
        u16::from(self.bytes[index]) | (u16::from(upper) << 8)
    }
    fn set(&mut self, index: usize, tag: u16) {
        debug_assert!(tag <= 512);
        self.bytes[index] = tag as u8;
        let shift = (index & 3) * 2;
        let byte = &mut self.upper[index >> 2];
        *byte = (*byte & !(3 << shift)) | ((tag >> 8) as u8) << shift;
    }
}

struct ProjectionWork {
    center: [Fixed; 4],
    grid: GridBasis,
    samples: usize,
    sample_bounds: [[Fixed; 2]; 2],
    level: usize,
}

struct ProjectionBuffers<'a> {
    layers: &'a mut [Option<PreparedLayer>],
    order: &'a mut [usize],
    offsets: &'a mut [[Fixed; 2]; 64],
}
impl ProjectionWork {
    fn new(
        model: &(impl SampleSource + ?Sized),
        transform: StackTransform,
        projection: &Projection,
        max_cell_pixels: Fixed,
        ProjectionBuffers {
            layers,
            order,
            offsets,
        }: ProjectionBuffers<'_>,
        mut layer_offset: impl FnMut(usize, usize) -> Option<Fixed>,
    ) -> Option<Self> {
        let [cu, cv, cw] = transform.origin;
        let sc = transform.scale;
        let p = projection;
        let [width, length, layer_count] = model.extent();
        let count = usize::from(layer_count);
        if count != layers.len() || count != order.len() || !sc.is_positive() {
            return None;
        }
        let [right, forward, up] = transform.axes.map(|axis| axis.map(|v| sc * v));
        // A model can cross the near plane even when its pivot is behind it.
        // The pivot scale normalizes the footprint; each cell still clips at its own depth.
        let center = p
            .project_camera(CameraPoint::new(cu, cw, cv))
            .unwrap_or_else(|| {
                let m = p.scale / Fixed::from_ratio(2, 10);
                let [x, y] = p.screen_point(cu, cw + p.slope * cv, m);
                [x, y, m, cv]
            });
        if !center[2].is_positive() {
            return None;
        }
        let geometry = LayerGrid::prepared(model);
        let spacing = transform.layer_spacing;
        for (i, entry) in order.iter_mut().enumerate() {
            *entry = i;
        }
        if p.perspective.is_zero() {
            if p.slope * up[2] - up[1] < Fixed::ZERO {
                order.reverse();
            }
        } else {
            let distance = -cu * up[0]
                + (-p.divide_perspective(Fixed::ONE) - cv) * up[1]
                + (p.divide_perspective(p.slope) - cw) * up[2];
            let up_len_sq = Fixed64::from(up[0]).mul_wide(Fixed64::from(up[0]))
                + Fixed64::from(up[1]).mul_wide(Fixed64::from(up[1]))
                + Fixed64::from(up[2]).mul_wide(Fixed64::from(up[2]));
            let plane = if up_len_sq.is_positive() {
                Fixed64::from(distance).div_wide(up_len_sq)
            } else {
                Fixed64::ZERO
            };
            order.sort_unstable_by_key(|&i| {
                core::cmp::Reverse(
                    (Fixed64::from(geometry.elevation(i as u16, spacing)) - plane).abs(),
                )
            });
        }
        let axis_len = |axis: [Fixed; 3]| {
            (Fixed64::from(axis[0]).mul_wide(Fixed64::from(axis[0]))
                + Fixed64::from(axis[1]).mul_wide(Fixed64::from(axis[1]))
                + Fixed64::from(axis[2]).mul_wide(Fixed64::from(axis[2])))
            .sqrt()
            .to_fixed()
        };
        let horiz_scale = axis_len(right).max(axis_len(forward));
        let big = horiz_scale * p.scale
            / (Fixed::ONE + p.apply_perspective(cv) - p.apply_perspective(transform.depth_radius))
                .max(Fixed::from_ratio(2, 10));
        // One sample footprint is shared by every cell. Choose a level that tiles
        // the entire model so an unpadded edge keeps its true width and height.
        let level_index = select_matching_level(model, big, max_cell_pixels, |step| {
            width.is_multiple_of(step) && length.is_multiple_of(step)
        });
        let level = model.level(level_index);
        let cell_scale = Fixed::from(level.step());
        let cell_center = (cell_scale - Fixed::ONE) / 2;
        // Coarse cells reuse the existing grid over a larger footprint at lower density.
        let samples = ((big * Fixed::from_int(2) - Fixed::from_ratio(24, 100))
            .ceil()
            .clamp(Fixed::from_int(2), Fixed::from_int(8)))
        .trunc_to_int() as usize;
        let mut centers = [Fixed::ZERO; 8];
        for (i, center) in centers[..samples].iter_mut().enumerate() {
            *center = ((Fixed::from_int(i as i32) + Fixed::HALF) / samples as i32 - Fixed::HALF)
                * cell_scale;
        }
        for (i, &a) in centers[..samples].iter().enumerate() {
            for (k, &b) in centers[..samples].iter().enumerate() {
                offsets[i * samples + k] = [
                    center[2] * (a * right[0] + b * forward[0]),
                    -center[2]
                        * (a * (right[2] + p.slope * right[1])
                            + b * (forward[2] + p.slope * forward[1])),
                ];
            }
        }
        let mut sample_bounds = [offsets[0]; 2];
        for offset in &offsets[1..samples * samples] {
            for axis in 0..2 {
                sample_bounds[0][axis] = sample_bounds[0][axis].min(offset[axis]);
                sample_bounds[1][axis] = sample_bounds[1][axis].max(offset[axis]);
            }
        }
        let first_slice = (0..count)
            .find(|i| level.layer(*i).is_some_and(|cells| !cells.is_empty()))
            .unwrap_or(count);
        let [grid_x, grid_y] = geometry.at(cell_center, cell_center);
        let grid: [Fixed; 3] = core::array::from_fn(|i| grid_x * right[i] + grid_y * forward[i]);
        for (layer, prepared) in layers.iter_mut().enumerate() {
            let Some(drop) = layer_offset(layer, first_slice) else {
                *prepared = None;
                continue;
            };
            let height = geometry.elevation(layer as u16, spacing);
            let bu = cu + height * up[0];
            let bv = cv + height * up[1];
            let bw = cw + height * up[2];
            *prepared = Some(PreparedLayer {
                camera: [bu + grid[0], bv + grid[1], bw + grid[2]],
                drop,
                bounds: None,
            });
        }
        Some(Self {
            center,
            grid: GridBasis::new(right, forward.map(|step| -step)),
            samples,
            sample_bounds,
            level: level_index,
        })
    }

    /// Computes conservative screen bounds for each half of a layer. Assets can supply baked cell bounds or scan the borrowed samples.
    fn prepare_regions(
        &self,
        level: SparseLevel<'_>,
        layers: &mut [Option<PreparedLayer>],
        p: &Projection,
    ) {
        mirui::trace_span!("sprite_stack.regions");
        for (index, work) in layers.iter_mut().enumerate() {
            let Some(layer) = *work else {
                continue;
            };
            let bounds = level
                .layer_bounds(index)
                .expect("validated layer")
                .map(|coords| {
                    if coords[0][0] > coords[0][1] {
                        Self::EMPTY_BAND
                    } else {
                        self.project_band(&layer, p, coords)
                    }
                });
            *work = Some(PreparedLayer {
                bounds: Some(bounds),
                ..layer
            });
        }
    }
    const EMPTY_BAND: [i16; 4] = [i16::MAX, i16::MAX, i16::MIN, i16::MIN];

    fn project_band(
        &self,
        layer: &PreparedLayer,
        p: &Projection,
        [x, y]: [[u8; 2]; 2],
    ) -> [i16; 4] {
        let axis_range = |axis: usize| {
            self.grid
                .axis_range(layer.camera[axis], axis, x.map(i32::from), y.map(i32::from))
        };
        let depth = axis_range(1);
        let den = depth.map(|d| Fixed::ONE + p.apply_perspective(d));
        let near = Fixed::from_ratio(2, 10);
        if den[1] < near {
            return Self::EMPTY_BAND;
        }
        // A layer crossing the near plane keeps per-voxel clipping.
        if den[0] < near {
            return [i16::MIN, i16::MIN, i16::MAX, i16::MAX];
        }
        let scale = [p.scale / den[1], p.scale / den[0]];
        // Scale stays positive; signs select which endpoint gives each extreme.
        let scaled = |[lo, hi]: [Fixed; 2]| {
            [
                lo * scale[usize::from(lo < Fixed::ZERO)],
                hi * scale[usize::from(hi >= Fixed::ZERO)],
            ]
        };
        let u = scaled(axis_range(0));
        let z = axis_range(2);
        let [s0, s1] = depth.map(|d| p.slope * d);
        let v = scaled([z[0] + s0.min(s1), z[1] + s0.max(s1)]);
        let position = [
            [p.center[0] + u[0], p.center[0] + u[1]],
            [
                p.center[1] - v[1] + layer.drop,
                p.center[1] - v[0] + layer.drop,
            ],
        ];
        let mut bounds = [0; 4];
        for axis in 0..2 {
            let offset = scaled(self.sample_bounds.map(|bound| bound[axis]));
            let ends = core::array::from_fn::<_, 2, _>(|i| {
                (position[axis][i] + offset[i] / self.center[2])
                    .round()
                    .trunc_to_int()
            });
            bounds[axis] = ends[0];
            bounds[axis + 2] = ends[1].saturating_add(1);
        }
        // A saturated upper endpoint stays open when testing a wide viewport.
        bounds.map(|x| x.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16)
    }

    fn project(
        &self,
        layer: &PreparedLayer,
        voxel: &StackSample,
        p: &Projection,
    ) -> Option<[Fixed; 4]> {
        let [bu, bv, bw] = layer.camera;
        let x = i32::from(voxel.x);
        let y = i32::from(voxel.y);
        let depth = self.grid.axis(bv, 1, x, y);
        let den = Fixed::ONE + p.apply_perspective(depth);
        if den < Fixed::from_ratio(2, 10) {
            return None;
        }
        let m = p.scale / den;
        Some([
            p.center[0] + m * self.grid.axis(bu, 0, x, y),
            p.center[1] - m * (self.grid.axis(bw, 2, x, y) + p.slope * depth) + layer.drop,
            m,
            depth,
        ])
    }

    fn sample_ends(&self, position: Fixed, axis: usize, scale: Fixed) -> [i32; 2] {
        self.sample_bounds.map(|bound| {
            (position + bound[axis] * scale / self.center[2])
                .round()
                .trunc_to_int()
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/raster/sprites.rs"]
mod tests;
