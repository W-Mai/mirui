//! Fixed-point scene projection and reusable color, coverage and depth tiles.
mod frame;
mod mapping;
pub(crate) mod quads;
mod solid;
pub(crate) use frame::draw_layers_with_objects;
pub use frame::{
    CameraWorkspace, FrameCamera, FrameEffects, FrameOverlay, FramePass, OverlayFrame,
    ParallelWorkspaces, SceneLayers, draw_layers,
};
pub use solid::SolidStack;
pub mod sprites;
pub mod terrain;
mod visibility;
pub use mapping::{RollMapping, sheet_side};
pub use visibility::{DepthQuery, DepthSamples, fully_covered};

use alloc::vec::Vec;
use mirui::render::{
    renderer::RenderError,
    texture::{ColorFormat, Texture},
};
use mirui::types::{Fixed, Fixed64};

/// Pixel compositing mode for depth-tested scene draws.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BlendMode {
    /// Straight-alpha source-over compositing.
    #[default]
    SourceOver,
    /// Saturating additive compositing weighted by source alpha.
    Add,
}

/// Point in camera-aligned coordinates: `+right`, `+up`, and `+depth` forward.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CameraPoint {
    pub right: Fixed,
    pub up: Fixed,
    pub depth: Fixed,
}

#[mirui::native]
impl CameraPoint {
    /// Creates a camera-space point from explicit `(right, up, depth)` coordinates.
    pub const fn new(right: Fixed, up: Fixed, depth: Fixed) -> Self {
        Self { right, up, depth }
    }
}

impl CameraPoint {
    pub(crate) const fn to_internal(self) -> [Fixed; 3] {
        [self.right, self.depth, self.up]
    }

    pub(crate) const fn from_internal([right, depth, up]: [Fixed; 3]) -> Self {
        Self { right, up, depth }
    }
}

/// Camera-space 3D ribbon segment draw parameters for [`SceneCanvas::draw_depth_segment`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DepthSegment {
    /// Segment endpoints in camera coordinates.
    pub endpoints: [CameraPoint; 2],
    /// Screen-space ribbon width in pixels (clamped to at least 1 px).
    pub width_px: Fixed,
    /// Packed RGBA8888 color.
    pub color: u32,
    /// Pixel compositing mode.
    pub mode: BlendMode,
    /// Subtracted from interpolated depth for visibility testing and depth writes.
    pub depth_bias: Fixed,
    /// Whether visible samples overwrite the scene depth buffer.
    pub write_depth: bool,
}

impl DepthSegment {
    /// Creates a `SourceOver`, non-depth-writing segment with zero depth bias.
    pub const fn new(start: CameraPoint, end: CameraPoint, width_px: Fixed, color: u32) -> Self {
        Self {
            endpoints: [start, end],
            width_px,
            color,
            mode: BlendMode::SourceOver,
            depth_bias: Fixed::ZERO,
            write_depth: false,
        }
    }

    /// Sets the pixel compositing mode used for visible samples.
    pub const fn with_mode(mut self, mode: BlendMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the depth bias subtracted from interpolated depth before testing and writes.
    pub const fn with_depth_bias(mut self, depth_bias: Fixed) -> Self {
        self.depth_bias = depth_bias;
        self
    }

    /// Controls whether visible samples overwrite the scene depth buffer.
    pub const fn with_write_depth(mut self, write_depth: bool) -> Self {
        self.write_depth = write_depth;
        self
    }
}

/// Camera-space perspective-correct textured quad parameters for [`SceneCanvas::draw_textured_quad`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TexturedQuad {
    /// Quad corners in camera coordinates, ordered around the perimeter.
    pub corners: [CameraPoint; 4],
    /// Per-corner texture coordinates in Q48.16.
    pub uvs: [[Fixed64; 2]; 4],
    /// Pixel compositing mode.
    pub mode: BlendMode,
    /// Subtracted from interpolated depth for visibility testing and depth writes.
    pub depth_bias: Fixed,
    /// Whether visible samples overwrite the scene depth buffer.
    pub write_depth: bool,
}

impl TexturedQuad {
    /// Creates a `SourceOver`, non-depth-writing textured quad with zero depth bias.
    pub const fn new(corners: [CameraPoint; 4], uvs: [[Fixed64; 2]; 4]) -> Self {
        Self {
            corners,
            uvs,
            mode: BlendMode::SourceOver,
            depth_bias: Fixed::ZERO,
            write_depth: false,
        }
    }

    /// Sets the pixel compositing mode used for visible samples.
    pub const fn with_mode(mut self, mode: BlendMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the depth bias subtracted from interpolated depth before testing and writes.
    pub const fn with_depth_bias(mut self, depth_bias: Fixed) -> Self {
        self.depth_bias = depth_bias;
        self
    }

    /// Controls whether visible samples overwrite the scene depth buffer.
    pub const fn with_write_depth(mut self, write_depth: bool) -> Self {
        self.write_depth = write_depth;
        self
    }
}

/// Camera-space projection. A zero reciprocal camera distance gives an orthographic view.
#[mirui::native]
#[derive(Clone, Copy, Debug)]
pub struct Projection {
    pub perspective: Fixed64,
    pub slope: Fixed,
    pub scale: Fixed,
    pub center: [Fixed; 2],
}
#[mirui::native]
impl Projection {
    pub(crate) const NEAR_DENOMINATOR: Fixed = Fixed::from_ratio(12, 100);
    pub(super) fn screen_point(&self, right: Fixed, up: Fixed, scale: Fixed) -> [Fixed; 2] {
        [self.center[0] + scale * right, self.center[1] - scale * up]
    }
    pub fn apply_perspective(&self, value: Fixed) -> Fixed {
        (self.perspective * Fixed64::from_fixed(value)).to_fixed()
    }
    #[native(skip)]
    pub fn divide_perspective(&self, value: Fixed) -> Fixed {
        (Fixed64::from_fixed(value) / self.perspective).to_fixed()
    }
    /// Projects a camera-space point into `[x, y, scale, depth]`.
    #[native(no_panic = "the denominator is at least `NEAR_DENOMINATOR` when it divides")]
    pub fn project_camera(&self, point: CameraPoint) -> Option<[Fixed; 4]> {
        let denominator = Fixed::ONE + self.apply_perspective(point.depth);
        if denominator < Self::NEAR_DENOMINATOR {
            return None;
        }
        let scale = self.scale / denominator;
        let [x, y] = self.screen_point(point.right, point.up + self.slope * point.depth, scale);
        Some([x, y, scale, point.depth])
    }
}
/// Owned output texture. Canvas methods require an RGBA8888 frame.
pub struct Frame {
    pub texture: Texture<'static>,
    pub width: usize,
    pub height: usize,
}
/// Depth, coverage and span limits for the largest tile. Reused across frames.
pub struct Workspace {
    depth: Vec<Fixed>,
    mask: Vec<u8>,
    columns: Vec<i32>,
}
#[doc = " A short mutable borrow. No texture or allocator borrow survives the call."]
pub struct Canvas<'a> {
    pub bytes: &'a mut [u8],
    pub width: usize,
    pub height: usize,
    pub bounds: [i32; 4],
    pub clip: [i32; 4],
    pub pitch: usize,
    pub origin: [i32; 2],
    extent: [usize; 2],
}
impl Canvas<'_> {
    pub(super) fn with_band_bytes<R>(
        bytes: &mut [u8],
        pitch: usize,
        virtual_size: [usize; 2],
        y: usize,
        height: usize,
        bounds: [i32; 4],
        draw: impl FnOnce(&mut Canvas<'_>) -> R,
    ) -> R {
        let mut canvas = Canvas {
            bytes,
            width: virtual_size[0],
            height: virtual_size[1],
            bounds,
            clip: bounds,
            pitch,
            origin: [0, y as i32],
            extent: [pitch, height],
        };
        canvas.set_bounds(bounds);
        draw(&mut canvas)
    }

    /// Borrow the RGBA tile in its local storage coordinates.
    pub fn with_pixels<R>(
        &mut self,
        edit: impl FnOnce(&mut mirui::render::texture::TexturePixelsMut<'_>) -> R,
    ) -> Result<R, RenderError> {
        let [width, height] = self.extent.map(|n| n as u16);
        let mut texture = Texture::new(self.bytes, width, height, ColorFormat::RGBA8888)?;
        Ok(edit(&mut texture.pixels_mut()?))
    }
}
/// Scoped color, depth and coverage for the same region of a virtual viewport.
pub struct SceneCanvas<'a, 'b> {
    pub color: &'a mut Canvas<'b>,
    pub depth: &'a mut [Fixed],
    pub mask: &'a mut [u8],
    pub columns: &'a mut [i32],
}
impl Frame {
    pub fn new(width: usize, height: usize) -> Result<Self, RenderError> {
        Self::with_format(width, height, ColorFormat::RGBA8888)
    }
    pub fn with_format(
        width: usize,
        height: usize,
        format: ColorFormat,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            texture: Texture::owned(
                u16::try_from(width).map_err(|_| RenderError::InvalidGeometry)?,
                u16::try_from(height).map_err(|_| RenderError::InvalidGeometry)?,
                format,
            )?
            .with_cache_revision(0),
            width,
            height,
        })
    }
    pub fn with_canvas<R>(&mut self, f: impl FnOnce(&mut Canvas<'_>) -> R) -> R {
        self.with_region(
            [self.width, self.height],
            [0, 0],
            [0, 0, self.width as i32, self.height as i32],
            f,
        )
    }
    pub fn with_region<R>(
        &mut self,
        virtual_size: [usize; 2],
        origin: [i32; 2],
        bounds: [i32; 4],
        f: impl FnOnce(&mut Canvas<'_>) -> R,
    ) -> R {
        self.with_extent([self.width, self.height], virtual_size, origin, bounds, f)
    }
    /// Reinterprets the packed prefix of the backing storage as a tile at the virtual origin.
    /// The extent must fit the frame and any associated workspace.
    pub fn with_extent<R>(
        &mut self,
        extent: [usize; 2],
        virtual_size: [usize; 2],
        origin: [i32; 2],
        bounds: [i32; 4],
        f: impl FnOnce(&mut Canvas<'_>) -> R,
    ) -> R {
        assert_eq!(self.texture.format(), ColorFormat::RGBA8888);
        assert!(
            extent[0]
                .checked_mul(extent[1])
                .is_some_and(|n| n <= self.width * self.height)
        );
        let mut pixels = self.texture.pixels_mut().expect("owned scene frame");
        let bytes = &mut pixels.bytes_mut()[..extent[0] * extent[1] * 4];
        let mut canvas = Canvas {
            bytes,
            width: virtual_size[0],
            height: virtual_size[1],
            bounds,
            clip: bounds,
            pitch: extent[0],
            origin,
            extent,
        };
        canvas.set_bounds(bounds);
        f(&mut canvas)
    }
    pub fn bytes(&self) -> usize {
        self.width * self.height * self.texture.format().bytes_per_pixel()
    }
}
fn reserved<T: Clone>(len: usize, value: T) -> Result<Vec<T>, RenderError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(len)
        .map_err(|_| RenderError::MissingWorkspace)?;
    values.resize(len, value);
    Ok(values)
}

impl Workspace {
    /// Borrows coverage storage between draws for foreground coverage tests.
    pub fn coverage_scratch(&mut self) -> &mut [u8] {
        &mut self.mask
    }
    pub fn new(width: usize, height: usize) -> Result<Self, RenderError> {
        if width == 0 || height == 0 || width > u16::MAX as usize || height > u16::MAX as usize {
            return Err(RenderError::InvalidGeometry);
        }
        let count = width
            .checked_mul(height)
            .ok_or(RenderError::InvalidGeometry)?;
        Ok(Self {
            depth: reserved(count, Fixed::MAX)?,
            mask: reserved(count, 0)?,
            columns: reserved(width, height as i32)?,
        })
    }
    pub fn bytes(&self) -> usize {
        self.depth.capacity() * 4 + self.mask.capacity() + self.columns.capacity() * 4
    }
    pub fn with_canvas<R>(
        &mut self,
        frame: &mut Frame,
        draw: impl FnOnce(&mut SceneCanvas<'_, '_>) -> R,
    ) -> R {
        self.with_region(
            frame,
            [frame.width, frame.height],
            [0, 0],
            [0, 0, frame.width as i32, frame.height as i32],
            draw,
        )
    }
    pub fn with_region<R>(
        &mut self,
        frame: &mut Frame,
        virtual_size: [usize; 2],
        origin: [i32; 2],
        bounds: [i32; 4],
        draw: impl FnOnce(&mut SceneCanvas<'_, '_>) -> R,
    ) -> R {
        self.with_extent(
            frame,
            [frame.width, frame.height],
            virtual_size,
            origin,
            bounds,
            draw,
        )
    }
    /// Borrows consecutive output rows in place and reuses the depth tile for those rows.
    pub fn with_rows<R>(
        &mut self,
        frame: &mut Frame,
        y: usize,
        height: usize,
        draw: impl FnOnce(&mut SceneCanvas<'_, '_>) -> R,
    ) -> R {
        assert_eq!(frame.texture.format(), ColorFormat::RGBA8888);
        assert!(y <= frame.height && height <= frame.height - y);
        let width = frame.width;
        let count = height * width;
        let start = y * width * 4;
        let mut pixels = frame.texture.pixels_mut().expect("owned scene frame");
        let mut color = Canvas {
            bytes: &mut pixels.bytes_mut()[start..start + count * 4],
            width,
            height: frame.height,
            bounds: [0, 0, width as i32, frame.height as i32],
            clip: [0, y as i32, width as i32, (y + height) as i32],
            pitch: width,
            origin: [0, y as i32],
            extent: [width, height],
        };
        draw(&mut SceneCanvas {
            color: &mut color,
            depth: &mut self.depth[..count],
            mask: &mut self.mask[..count],
            columns: &mut self.columns[..width],
        })
    }

    pub(crate) fn with_rows_rgb565<R>(
        &mut self,
        frame: &mut Frame,
        y: usize,
        height: usize,
        draw: impl FnOnce(&mut SceneCanvas<'_, '_>) -> R,
    ) -> R {
        assert_eq!(frame.texture.format(), ColorFormat::RGB565);
        assert!(y <= frame.height && height <= frame.height - y);
        let width = frame.width;
        let count = height * width;
        let start = y * width * 2;
        let mut pixels = frame.texture.pixels_mut().expect("owned scene frame");
        let mut color = Canvas {
            bytes: &mut pixels.bytes_mut()[start..start + count * 2],
            width,
            height: frame.height,
            bounds: [0, 0, width as i32, frame.height as i32],
            clip: [0, y as i32, width as i32, (y + height) as i32],
            pitch: width,
            origin: [0, y as i32],
            extent: [width, height],
        };
        draw(&mut SceneCanvas {
            color: &mut color,
            depth: &mut self.depth[..count],
            mask: &mut self.mask[..count],
            columns: &mut self.columns[..width],
        })
    }

    /// Borrows a disjoint horizontal RGBA8888 band slice in place using this
    /// workspace's depth, coverage, and column buffers.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn with_band_bytes<R>(
        &mut self,
        bytes: &mut [u8],
        pitch: usize,
        virtual_size: [usize; 2],
        y: usize,
        height: usize,
        bounds: [i32; 4],
        draw: impl FnOnce(&mut SceneCanvas<'_, '_>) -> R,
    ) -> R {
        let count = height * pitch;
        let mut color = Canvas {
            bytes,
            width: virtual_size[0],
            height: virtual_size[1],
            bounds,
            clip: bounds,
            pitch,
            origin: [0, y as i32],
            extent: [pitch, height],
        };
        color.set_bounds(bounds);
        draw(&mut SceneCanvas {
            color: &mut color,
            depth: &mut self.depth[..count],
            mask: &mut self.mask[..count],
            columns: &mut self.columns[..pitch],
        })
    }

    /// Reinterprets the packed prefix of the backing storage as a tile at the virtual origin.
    /// The extent must fit the frame and any associated workspace.
    pub fn with_extent<R>(
        &mut self,
        frame: &mut Frame,
        extent: [usize; 2],
        virtual_size: [usize; 2],
        origin: [i32; 2],
        bounds: [i32; 4],
        draw: impl FnOnce(&mut SceneCanvas<'_, '_>) -> R,
    ) -> R {
        let count = extent[0] * extent[1];
        frame.with_extent(extent, virtual_size, origin, bounds, |color| {
            draw(&mut SceneCanvas {
                color,
                depth: &mut self.depth[..count],
                mask: &mut self.mask[..count],
                columns: &mut self.columns[..extent[0]],
            })
        })
    }
}
impl Canvas<'_> {
    pub fn index(&self, x: i32, y: i32) -> usize {
        (y - self.origin[1]) as usize * self.pitch + (x - self.origin[0]) as usize
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.clip[0] && y >= self.clip[1] && x < self.clip[2] && y < self.clip[3]
    }
    pub fn set_bounds(&mut self, bounds: [i32; 4]) {
        self.bounds = bounds;
        self.clip = [
            bounds[0].max(self.origin[0]).max(0),
            bounds[1].max(self.origin[1]).max(0),
            bounds[2]
                .min(self.origin[0].saturating_add(self.extent[0] as i32))
                .min(self.width as i32),
            bounds[3]
                .min(self.origin[1].saturating_add(self.extent[1] as i32))
                .min(self.height as i32),
        ];
    }
    pub fn get(&self, index: usize) -> u32 {
        u32::from_le_bytes(
            self.bytes[index * 4..index * 4 + 4]
                .try_into()
                .expect("RGBA pixel"),
        )
    }
    pub fn put(&mut self, index: usize, color: u32) {
        self.bytes[index * 4..index * 4 + 4].copy_from_slice(&color.to_le_bytes());
    }
    pub fn point(&mut self, x: i32, y: i32, color: u32) {
        if self.contains(x, y) {
            self.put(self.index(x, y), color);
        }
    }
}
impl SceneCanvas<'_, '_> {
    pub fn get(&self, index: usize) -> u32 {
        self.color.get(index)
    }
    pub fn put(&mut self, index: usize, color: u32) {
        self.color.put(index, color);
    }
    /// Writes a packed RGBA sample when it is closer than the last sample at the same pixel.
    pub fn write_visible(&mut self, x: i32, y: i32, depth: Fixed, color: u32) -> bool {
        if color >> 24 == 0 || !self.color.contains(x, y) {
            return false;
        }
        let index = self.color.index(x, y);
        if depth >= self.depth[index] {
            return false;
        }
        self.depth[index] = depth;
        self.put(index, color);
        true
    }
    /// Composites a packed RGBA8888 sample when it is closer than the stored depth.
    ///
    /// Transparent samples (`alpha == 0`) are ignored and never modify depth.
    pub fn blend_visible(
        &mut self,
        x: i32,
        y: i32,
        depth: Fixed,
        color: u32,
        mode: BlendMode,
        write_depth: bool,
    ) -> bool {
        let src_a = color >> 24;
        if src_a == 0 || !self.color.contains(x, y) {
            return false;
        }
        let index = self.color.index(x, y);
        if depth >= self.depth[index] {
            return false;
        }
        let out = blend_pixel(self.get(index), color, mode);
        self.put(index, out);
        if write_depth {
            self.depth[index] = depth;
        }
        true
    }
    /// Draws a depth-tested 3D camera-space ribbon segment.
    ///
    /// Clips against the near plane, interpolates perspective `1/w` depth minus
    /// `segment.depth_bias`, and rasterizes each pixel at most once using top-left
    /// edge ownership.
    pub fn draw_depth_segment(&mut self, projection: &Projection, segment: DepthSegment) {
        quads::draw_depth_segment(self, projection, segment);
    }
    /// Draws a perspective-correct, depth-tested textured quad from camera-space
    /// corners and Q48.16 UVs.
    ///
    /// Uses top-left edge ownership to prevent shared-diagonal double blending and
    /// performs Early-Z depth rejection before invoking `sampler(u, v, depth)`.
    pub fn draw_textured_quad(
        &mut self,
        projection: &Projection,
        quad: TexturedQuad,
        sampler: impl FnMut(Fixed64, Fixed64, Fixed) -> u32,
    ) {
        quads::draw_textured_quad(self, projection, quad, sampler);
    }
    /// Returns None while another tile owns the sample. Outside the virtual bounds the depth is unoccupied.
    pub fn sample_depth(&self, x: i32, y: i32) -> Option<Fixed> {
        let [left, top, right, bottom] = self.color.bounds;
        if x < left || y < top || x >= right || y >= bottom {
            Some(Fixed::MAX)
        } else if !self.color.contains(x, y) {
            None
        } else {
            Some(self.depth[self.color.index(x, y)])
        }
    }
    /// Fills the sky behind the scene without claiming depth. Preparation runs
    /// only when the tile contains rows above its opaque column boundaries.
    pub fn paint_background<T, R>(
        &mut self,
        prepare: impl FnOnce(i32, usize) -> T,
        mut prepare_row: impl FnMut(&T, i32) -> R,
        mut shade: impl FnMut(&T, &R, i32, i32) -> u32,
    ) {
        let [left, top, right, bottom] = self.color.clip;
        if left >= right || top >= bottom {
            return;
        }
        let x0 = self.color.origin[0];
        let bottom = self.columns[(left - x0) as usize..(right - x0) as usize]
            .iter()
            .copied()
            .max()
            .unwrap_or(top)
            .min(bottom);
        if bottom <= top {
            return;
        }
        let sky = prepare(top, self.color.width);
        for y in top..bottom {
            let row = prepare_row(&sky, y);
            for x in left..right {
                let index = self.color.index(x, y);
                if self.depth[index] == Fixed::MAX {
                    self.put(index, shade(&sky, &row, x, y));
                }
            }
        }
    }
    #[inline]
    pub fn fill_depth(&mut self, x: usize, y0: i32, y1: i32, color: u32, depth: Fixed) {
        self.fill_span(x, y0, y1, color, depth, false);
    }
    /// Fills unoccupied samples in a vertical span, optionally alternating pixels in a checker pattern.
    #[inline]
    pub fn fill_span(&mut self, x: usize, y0: i32, y1: i32, color: u32, depth: Fixed, thin: bool) {
        self.write_span::<false>(x, y0, y1, color, depth, thin);
    }
    #[inline]
    fn write_span<const TEST_DEPTH: bool>(
        &mut self,
        x: usize,
        y0: i32,
        y1: i32,
        color: u32,
        depth: Fixed,
        thin: bool,
    ) {
        let [left, top, right, bottom] = self.color.clip;
        let mut first = y0.max(top);
        let end = y1.min(bottom);
        if x >= right.max(0) as usize || x < left.max(0) as usize || first >= end {
            return;
        }
        if thin && (x ^ first as usize) & 1 == 0 {
            first += 1;
            if first == end {
                return;
            }
        }
        let mut at = self.color.index(x as i32, first);
        let pixels = self.color.bytes.as_chunks_mut::<4>().0;
        let mut remaining = (end - first - 1) as usize >> usize::from(thin);
        loop {
            let visible = if TEST_DEPTH {
                depth < self.depth[at]
            } else {
                self.depth[at] == Fixed::MAX
            };
            if visible {
                pixels[at] = color.to_le_bytes();
                self.depth[at] = depth;
            }
            if remaining == 0 {
                break;
            }
            remaining -= 1;
            at += self.color.pitch << usize::from(thin);
        }
    }
    pub fn clear_depth(&mut self) {
        if self.color.clip[0] >= self.color.clip[2] || self.color.clip[1] >= self.color.clip[3] {
            return;
        }
        for y in self.color.clip[1]..self.color.clip[3] {
            let start = self.color.index(self.color.clip[0], y);
            let end = start + (self.color.clip[2] - self.color.clip[0]) as usize;
            self.depth[start..end].fill(Fixed::MAX);
        }
        self.columns.fill(self.color.clip[3]);
    }
}

#[inline]
fn blend_pixel(dst: u32, src: u32, mode: BlendMode) -> u32 {
    let src_a = src >> 24;
    let sr = src & 0xff;
    let sg = (src >> 8) & 0xff;
    let sb = (src >> 16) & 0xff;
    match mode {
        BlendMode::SourceOver => {
            if src_a == 255 {
                return src;
            }
            let dst_a = dst >> 24;
            if dst_a == 0 {
                return src;
            }
            let dr = dst & 0xff;
            let dg = (dst >> 8) & 0xff;
            let db = (dst >> 16) & 0xff;
            if dst_a == 255 {
                let inv = 255 - src_a;
                let r = (sr * src_a + dr * inv + 127) / 255;
                let g = (sg * src_a + dg * inv + 127) / 255;
                let b = (sb * src_a + db * inv + 127) / 255;
                r | (g << 8) | (b << 16) | 0xff00_0000
            } else {
                // Straight-alpha Porter-Duff Source-Over over partially transparent destination.
                let sa_255 = src_a * 255;
                let da_inv = dst_a * (255 - src_a);
                let denom = sa_255 + da_inv;
                let out_a = (denom + 127) / 255;
                let half = denom / 2;
                let r = (sr * sa_255 + dr * da_inv + half) / denom;
                let g = (sg * sa_255 + dg * da_inv + half) / denom;
                let b = (sb * sa_255 + db * da_inv + half) / denom;
                r | (g << 8) | (b << 16) | (out_a << 24)
            }
        }
        BlendMode::Add => {
            let dst_a = dst >> 24;
            if dst_a == 0 {
                return src;
            }
            let dr = dst & 0xff;
            let dg = (dst >> 8) & 0xff;
            let db = (dst >> 16) & 0xff;
            let r = (dr + (sr * src_a + 127) / 255).min(255);
            let g = (dg + (sg * src_a + 127) / 255).min(255);
            let b = (db + (sb * src_a + 127) / 255).min(255);
            let a = (dst_a + src_a).min(255);
            r | (g << 8) | (b << 16) | (a << 24)
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/raster.rs"]
mod tests;
