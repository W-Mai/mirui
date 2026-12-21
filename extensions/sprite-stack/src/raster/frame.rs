use super::{Canvas, DepthQuery, Frame, Projection, RollMapping, SceneCanvas, Workspace};
use alloc::vec::Vec;
use mirui::{
    render::{
        RenderError,
        texture::{ColorFormat, Region, Texture, TexturePixelsMut},
    },
    types::Fixed,
};

/// Output tile edge in the bounded layout.
const TILE_SIDE: usize = 32;
/// Source tile for a rotated output tile and its two-pixel sampling halo.
const SOURCE_SIDE: usize = 50;

/// Storage to borrow while drawing one frame. The scene supplies pixels in global source coordinates.
enum FrameLayout<'a> {
    /// Draw RGBA rows directly into the output using as many rows as fit in the workspace.
    Rows,
    /// Produce an RGBA image, using the supplied sheet when the camera is rolled.
    Mapped {
        mapping: &'a RollMapping,
        sheet: &'a mut Frame,
    },
    /// Produce output from bounded RGBA tiles. The source sheet is SOURCE_SIDE square. The RGBA band spans the output width and up to TILE_SIDE rows.
    Tiled {
        mapping: &'a RollMapping,
        sheet: &'a mut Frame,
        band: &'a mut Frame,
    },
}

/// Camera geometry measured before the output image is rolled.
#[derive(Clone, Copy, Debug)]
pub struct FrameCamera {
    pub projection: Projection,
    /// World position with Y up.
    pub position: [Fixed; 3],
    /// Rotation about the world Y axis, in radians.
    pub yaw: Fixed,
    /// Camera pitch in radians, with positive values facing down.
    pub pitch: Fixed,
    /// Rotation of the output image, in radians.
    pub roll: Fixed,
}

/// Pixel dimensions and optional projection for an in-frame overlay.
#[derive(Clone, Copy, Debug)]
pub struct OverlayFrame {
    pub size: [usize; 2],
    pub camera: Option<FrameCamera>,
}

/// Optional screen-space foreground. Fully covered tiles can omit their scene pass.
pub trait FrameOverlay<T = ()> {
    /// Returns whether the overlay contributes to this frame.
    fn prepare(&mut self, _frame: OverlayFrame, _input: &T) -> Result<bool, RenderError> {
        Ok(true)
    }

    fn covers(&self, _rect: [i32; 4], _scratch: &mut [u8]) -> bool {
        false
    }
    fn paint(&self, canvas: &mut Canvas<'_>);
}

/// Which scene samples a frame region needs.
#[derive(Clone, Copy)]
pub enum FramePass {
    Color,
    Depth { limit: Fixed },
}

/// An effect whose screen-space contribution depends on samples from the scene.
pub trait FrameEffects {
    type Query: DepthQuery;

    fn queries(&mut self) -> &mut [Self::Query];
    fn finish_queries(&mut self, mapping: &RollMapping);
    fn composite(&self, canvas: &mut Canvas<'_>) -> Result<(), RenderError>;
}

/// Prepared scene layers. Terrain, objects and sprites also supply depth for effect queries.
pub trait SceneLayers {
    fn terrain(&self, _tile: &mut SceneCanvas<'_, '_>, _depth_limit: Option<Fixed>) {}
    /// Supplies the remaining color where terrain has not written opaque coverage.
    fn background(&self, tile: &mut SceneCanvas<'_, '_>);
    fn objects(&self, _tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        Ok(())
    }
    fn effects_behind_sprites(&self, _tile: &mut SceneCanvas<'_, '_>) {}
    fn sprites(&self, _tile: &mut SceneCanvas<'_, '_>) {}
    /// Draws depth-tested translucent geometry after opaque scene layers and before `post_tile`.
    /// Runs only during color passes.
    fn translucent(&self, _tile: &mut SceneCanvas<'_, '_>) {}
    /// Runs in-place over finished tile color and depth during color passes.
    fn post_tile(&self, _tile: &mut SceneCanvas<'_, '_>) {}
}

/// Runs the shared scene passes for a single tile.
pub fn draw_layers(
    layers: &impl SceneLayers,
    tile: &mut SceneCanvas<'_, '_>,
    pass: FramePass,
) -> Result<(), RenderError> {
    draw_layers_with_objects(layers, tile, pass, |_, _| Ok(()))
}

pub(crate) fn draw_layers_with_objects(
    layers: &impl SceneLayers,
    tile: &mut SceneCanvas<'_, '_>,
    pass: FramePass,
    mut objects: impl FnMut(&mut SceneCanvas<'_, '_>, bool) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    tile.clear_depth();
    let depth_limit = match pass {
        FramePass::Color => None,
        FramePass::Depth { limit } => Some(limit),
    };
    layers.terrain(tile, depth_limit);
    if depth_limit.is_none() {
        layers.background(tile);
    }
    layers.objects(tile)?;
    objects(tile, false)?;
    if depth_limit.is_none() {
        layers.effects_behind_sprites(tile);
    }
    layers.sprites(tile);
    objects(tile, true)?;
    if depth_limit.is_none() {
        layers.translucent(tile);
        layers.post_tile(tile);
    }
    Ok(())
}

impl DepthQuery for core::convert::Infallible {
    fn next_point(&self) -> Option<[i32; 2]> {
        match *self {}
    }

    fn resolve(&mut self, _: &SceneCanvas<'_, '_>) {
        match *self {}
    }
}

impl FrameEffects for () {
    type Query = core::convert::Infallible;

    fn queries(&mut self) -> &mut [Self::Query] {
        &mut []
    }
    fn finish_queries(&mut self, _: &RollMapping) {}
    fn composite(&self, _: &mut Canvas<'_>) -> Result<(), RenderError> {
        Ok(())
    }
}

/// Reusable depth and color storage for a camera that can roll.
pub struct CameraWorkspace {
    workspace: Workspace,
    sheet: Frame,
    band: Option<Frame>,
}

impl CameraWorkspace {
    pub(crate) fn coverage_pixels(&self) -> usize {
        self.workspace.mask.len()
    }

    /// Bounded rendering reuses small source tiles and an output band.
    pub fn new(
        [width, height]: [usize; 2],
        pivot: Fixed,
        bounded: bool,
    ) -> Result<Self, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidGeometry);
        }
        let (side, band) = if bounded {
            (SOURCE_SIDE, Some(Frame::new(width, height.min(TILE_SIDE))?))
        } else {
            (super::sheet_side(width, height, pivot), None)
        };
        Ok(Self {
            workspace: Workspace::new(side, side)?,
            sheet: Frame::new(side, side)?,
            band,
        })
    }

    /// Number of bytes in the source color, depth, coverage and output-band buffers.
    pub fn bytes(&self) -> usize {
        self.workspace.bytes() + self.sheet.bytes() + self.band.as_ref().map_or(0, Frame::bytes)
    }

    /// Renders a camera into an owned frame. The finish callback receives each
    /// non-overlapping output region after the foreground and before format conversion.
    pub fn render(
        &mut self,
        output: &mut Frame,
        mapping: &RollMapping,
        overlay: Option<&dyn FrameOverlay>,
        scene: impl FnMut(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError>,
        finish: impl FnMut(&mut Canvas<'_>) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        if mapping.output != [output.width, output.height] {
            return Err(RenderError::InvalidGeometry);
        }
        if mapping.rolled {
            let [width, height] = mapping.output.map(|v| v as i32);
            source_bounds(mapping, [0, 0, width, height])?;
        }
        let layout = match self.band.as_mut() {
            Some(band) => FrameLayout::Tiled {
                mapping,
                sheet: &mut self.sheet,
                band,
            },
            None if !mapping.rolled => FrameLayout::Rows,
            None => FrameLayout::Mapped {
                mapping,
                sheet: &mut self.sheet,
            },
        };
        self.workspace
            .render_frame(output, layout, overlay, scene, finish)
    }

    /// Draws prepared layers using the same order for every color and depth tile.
    pub fn render_layers(
        &mut self,
        output: &mut Frame,
        mapping: &RollMapping,
        overlay: Option<&dyn FrameOverlay>,
        layers: &impl SceneLayers,
        effects: &mut impl FrameEffects,
    ) -> Result<(), RenderError> {
        self.render_with_effects(output, mapping, overlay, effects, |tile, pass| {
            draw_layers(layers, tile, pass)
        })
    }

    /// Renders an effect at the target resolution for bounded output. Full
    /// workspace layouts resolve samples during scene rendering and leave
    /// composition at presentation resolution to the caller.
    pub fn render_with_effects(
        &mut self,
        output: &mut Frame,
        mapping: &RollMapping,
        overlay: Option<&dyn FrameOverlay>,
        effects: &mut impl FrameEffects,
        mut scene: impl FnMut(&mut SceneCanvas<'_, '_>, FramePass) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        if effects.queries().is_empty() {
            return self.render(
                output,
                mapping,
                overlay,
                |tile| scene(tile, FramePass::Color),
                |_| Ok(()),
            );
        }
        if self.band.is_some() {
            self.finish_depth_queries(mapping, effects.queries(), |tile, limit| {
                scene(tile, FramePass::Depth { limit })
            })?;
            effects.finish_queries(mapping);
            return self.render(
                output,
                mapping,
                overlay,
                |tile| scene(tile, FramePass::Color),
                |canvas| effects.composite(canvas),
            );
        }
        self.render(
            output,
            mapping,
            overlay,
            |tile| {
                scene(tile, FramePass::Color)?;
                for query in effects.queries() {
                    query.resolve(tile);
                }
                Ok(())
            },
            |_| Ok(()),
        )?;
        self.finish_depth_queries(mapping, effects.queries(), |tile, limit| {
            scene(tile, FramePass::Depth { limit })
        })?;
        effects.finish_queries(mapping);
        Ok(())
    }

    /// Samples outstanding effect depths when an overlay or roll excluded them from the rendered tiles. Reuses the existing source tile for each group of nearby points.
    pub fn finish_depth_queries(
        &mut self,
        mapping: &RollMapping,
        queries: &mut [impl DepthQuery],
        mut depth: impl FnMut(&mut SceneCanvas<'_, '_>, Fixed) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        const HALO: i32 = 2;
        while let Some((index, anchor)) = queries
            .iter()
            .enumerate()
            .find_map(|(i, q)| Some((i, q.next_point()?)))
        {
            let [left, top, right, bottom] = mapping.bounds;
            let available = [self.sheet.width as i32, self.sheet.height as i32];
            let [x, y] = [
                anchor[0].clamp(left, right.saturating_sub(1).max(left)),
                anchor[1].clamp(top, bottom.saturating_sub(1).max(top)),
            ];
            let mut low = [x, y];
            let mut high = [x + 1, y + 1];
            let mut far: Option<Fixed> = None;
            for query in &*queries {
                query.visit_pending(&mut |point, limit| {
                    if point[0] < left || point[0] >= right || point[1] < top || point[1] >= bottom
                    {
                        return;
                    }
                    let next_low = [low[0].min(point[0]), low[1].min(point[1])];
                    let next_high = [high[0].max(point[0] + 1), high[1].max(point[1] + 1)];
                    if (0..2).all(|i| next_high[i] - next_low[i] <= available[i] - 2 * HALO) {
                        low = next_low;
                        high = next_high;
                        far = Some(far.map_or(limit, |prior| prior.max(limit)));
                    }
                });
            }
            let origin = low.map(|n| n - HALO);
            let extent = [
                (high[0] - low[0] + 2 * HALO).min(available[0]) as usize,
                (high[1] - low[1] + 2 * HALO).min(available[1]) as usize,
            ];
            self.workspace.with_extent(
                &mut self.sheet,
                extent,
                mapping.size,
                origin,
                mapping.bounds,
                |tile| {
                    if let Some(far) = far
                        && tile.color.clip[0] < tile.color.clip[2]
                        && tile.color.clip[1] < tile.color.clip[3]
                    {
                        depth(tile, far)?;
                    }
                    let clip = &mut tile.color.clip;
                    clip[0] = clip[0].max(low[0]);
                    clip[1] = clip[1].max(low[1]);
                    clip[2] = clip[2].min(high[0]);
                    clip[3] = clip[3].min(high[1]);
                    for query in &mut *queries {
                        query.resolve(tile);
                    }
                    Ok::<(), RenderError>(())
                },
            )?;
            if queries[index].next_point() == Some(anchor) {
                return Err(RenderError::InvalidGeometry);
            }
        }
        Ok(())
    }
}

impl Workspace {
    /// Produces the entire RGBA frame in bands using the available depth storage.
    pub fn render_rows(
        &mut self,
        output: &mut Frame,
        scene: impl FnMut(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        self.render_rows_with_overlay(output, None, scene)
    }

    pub(crate) fn render_rows_with_overlay(
        &mut self,
        output: &mut Frame,
        overlay: Option<&dyn FrameOverlay>,
        scene: impl FnMut(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        self.render_frame(output, FrameLayout::Rows, overlay, scene, |_| Ok(()))
    }

    /// Renders the complete output with the existing depth and coverage storage. The callback receives one clipped region at a time. A failed scene pass aborts the frame before later regions run.
    fn render_frame(
        &mut self,
        output: &mut Frame,
        layout: FrameLayout<'_>,
        overlay: Option<&dyn FrameOverlay>,
        mut scene: impl FnMut(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError>,
        mut finish: impl FnMut(&mut Canvas<'_>) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        let size = [output.width, output.height];
        if size.contains(&0) {
            return Err(RenderError::InvalidGeometry);
        }
        match layout {
            FrameLayout::Rows => {
                if output.texture.format() != ColorFormat::RGBA8888 {
                    return Err(RenderError::InvalidGeometry);
                }
                let rows = self.depth.len() / output.width;
                if rows == 0 || self.columns.len() < output.width {
                    return Err(RenderError::MissingWorkspace);
                }
                for y in (0..output.height).step_by(rows) {
                    self.with_rows(
                        output,
                        y,
                        rows.min(output.height - y),
                        |tile| -> Result<(), RenderError> {
                            scene(tile)?;
                            if let Some(overlay) = overlay {
                                overlay.paint(tile.color);
                            }
                            finish(tile.color)
                        },
                    )?;
                }
            }
            FrameLayout::Mapped { mapping, sheet } => {
                if output.texture.format() != ColorFormat::RGBA8888 {
                    return Err(RenderError::InvalidGeometry);
                }
                if sheet.texture.format() != ColorFormat::RGBA8888
                    || sheet.width < mapping.size[0]
                    || sheet.height < mapping.size[1]
                    || self.depth.len() < sheet.width * sheet.height
                    || self.columns.len() < sheet.width
                {
                    return Err(RenderError::MissingWorkspace);
                }
                self.with_region(sheet, mapping.size, [0, 0], mapping.bounds, scene)?;
                let pixels = sheet.texture.read_pixels()?;
                output.with_canvas(|canvas| {
                    sample_sheet(canvas, pixels.bytes(), [0, 0], sheet.width, mapping);
                    if let Some(overlay) = overlay {
                        overlay.paint(canvas);
                    }
                    finish(canvas)
                })?;
            }
            FrameLayout::Tiled {
                mapping,
                sheet,
                band,
            } => {
                if sheet.texture.format() != ColorFormat::RGBA8888
                    || band.texture.format() != ColorFormat::RGBA8888
                    || [sheet.width, sheet.height] != [SOURCE_SIDE; 2]
                    || band.width != size[0]
                    || band.height < TILE_SIDE.min(size[1])
                    || self.depth.len() < SOURCE_SIDE * SOURCE_SIDE
                    || self.columns.len() < SOURCE_SIDE
                {
                    return Err(RenderError::MissingWorkspace);
                }
                self.render_tiles(output, [sheet, band], mapping, overlay, scene, finish)?;
            }
        }
        Ok(())
    }

    fn render_tiles(
        &mut self,
        output: &mut Frame,
        [sheet, band]: [&mut Frame; 2],
        mapping: &RollMapping,
        overlay: Option<&dyn FrameOverlay>,
        mut scene: impl FnMut(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError>,
        mut finish: impl FnMut(&mut Canvas<'_>) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        let size = [output.width, output.height];
        let [width, height] = size;
        let mut target = output.texture.pixels_mut()?;
        // Unrotated, unobstructed columns can span the entire height in the same tile memory.
        let pitch = (SOURCE_SIDE * SOURCE_SIDE / height).min(SOURCE_SIDE);
        let strips = !mapping.rolled && overlay.is_none() && pitch > 4;
        let (tile_width, tile_height) = if strips {
            (pitch - 4, height)
        } else {
            (TILE_SIDE, TILE_SIDE)
        };
        for y in (0..height).step_by(tile_height) {
            let bottom = (y + tile_height).min(height) as i32;
            for x in (0..width).step_by(tile_width) {
                let rect = [
                    x as i32,
                    y as i32,
                    (x + tile_width).min(width) as i32,
                    bottom,
                ];
                if strips {
                    self.with_extent(
                        sheet,
                        [pitch, height],
                        mapping.size,
                        [rect[0] - 2, 0],
                        mapping.bounds,
                        |tile| -> Result<(), RenderError> {
                            scene(tile)?;
                            tile.color.clip = rect;
                            finish(tile.color)?;
                            write_region(tile.color, &mut target, rect)
                        },
                    )?;
                    continue;
                }
                if overlay.is_some_and(|o| o.covers(rect, self.coverage_scratch())) {
                    band.with_region(size, [0, rect[1]], rect, |canvas| {
                        for row in rect[1]..rect[3] {
                            for col in rect[0]..rect[2] {
                                canvas.put(canvas.index(col, row), 0xff00_0000);
                            }
                        }
                    });
                    continue;
                }
                let [sx, sy, right, bottom] = source_bounds(mapping, rect)?;
                let origin = [sx - 2, sy - 2];
                let end = [right + 2, bottom + 2];
                if end[0] - origin[0] > SOURCE_SIDE as i32
                    || end[1] - origin[1] > SOURCE_SIDE as i32
                {
                    return Err(RenderError::MissingWorkspace);
                }
                self.with_region(sheet, mapping.size, origin, mapping.bounds, |tile| {
                    tile.color.clip[2] = tile.color.clip[2].min(end[0]);
                    tile.color.clip[3] = tile.color.clip[3].min(end[1]);
                    scene(tile)
                })?;
                let pixels = sheet.texture.read_pixels()?;
                band.with_region(size, [0, rect[1]], rect, |canvas| {
                    sample_sheet(canvas, pixels.bytes(), origin, SOURCE_SIDE, mapping);
                });
            }
            if !strips {
                let rect = [0, y as i32, width as i32, bottom];
                band.with_region(size, [0, y as i32], rect, |canvas| {
                    if let Some(overlay) = overlay {
                        overlay.paint(canvas);
                    }
                    finish(canvas)?;
                    write_region(canvas, &mut target, rect)
                })?;
            }
        }
        Ok(())
    }
}

fn source_bounds(
    mapping: &RollMapping,
    [left, top, right, bottom]: [i32; 4],
) -> Result<[i32; 4], RenderError> {
    let corners = [
        [left, top],
        [right - 1, top],
        [left, bottom - 1],
        [right - 1, bottom - 1],
    ]
    .map(|[x, y]| mapping.source_at(x, y));
    let [x0, y0] = core::array::from_fn(|axis| corners.iter().map(|p| p[axis]).min().unwrap());
    let [x1, y1] = core::array::from_fn(|axis| corners.iter().map(|p| p[axis]).max().unwrap() + 1);
    if x0 < mapping.bounds[0].max(0)
        || y0 < mapping.bounds[1].max(0)
        || x1 > mapping.bounds[2].min(mapping.size[0] as i32)
        || y1 > mapping.bounds[3].min(mapping.size[1] as i32)
    {
        return Err(RenderError::InvalidGeometry);
    }
    Ok([x0, y0, x1, y1])
}

/// Reusable per-worker depth, coverage, and column workspaces for explicit `Sync`
/// parallel horizontal band rendering of desktop `Rows` and rolled `Mapped` frames.
///
/// Allocates per-worker [`Workspace`] storage once at construction and reuses it
/// across frames with zero `unsafe`. On `no_std`, `wasm32`, or builds without the
/// `parallel` feature, retains one workspace and executes serially on the caller
/// thread so call sites need no `#[cfg]` guards.
///
/// Bounded MCU `Tiled` layouts and `!Sync` scenes continue using [`Workspace`] /
/// [`CameraWorkspace`] with zero overhead.
pub struct ParallelWorkspaces {
    workers: Vec<Workspace>,
    results: Vec<Result<(), RenderError>>,
    width: usize,
    band_rows: usize,
}

impl ParallelWorkspaces {
    /// Allocates reusable band workspaces up to `width` pixels wide and `band_rows`
    /// tall for up to `worker_count` concurrent workers.
    ///
    /// On `no_std`, `wasm32`, or builds without the `parallel` feature, clamps the
    /// retained pool to 1 worker so no RAM is wasted on unused thread buffers.
    pub fn new(width: usize, band_rows: usize, worker_count: usize) -> Result<Self, RenderError> {
        if width == 0
            || band_rows == 0
            || worker_count == 0
            || width > u16::MAX as usize
            || band_rows > u16::MAX as usize
        {
            return Err(RenderError::InvalidGeometry);
        }
        #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
        let active = worker_count;
        #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
        let active = 1usize;

        let mut workers = Vec::new();
        workers
            .try_reserve_exact(active)
            .map_err(|_| RenderError::MissingWorkspace)?;
        for _ in 0..active {
            workers.push(Workspace::new(width, band_rows)?);
        }
        let mut results = Vec::new();
        results
            .try_reserve_exact(active)
            .map_err(|_| RenderError::MissingWorkspace)?;
        results.resize_with(active, || Ok(()));

        Ok(Self {
            workers,
            results,
            width,
            band_rows,
        })
    }

    /// Total heap bytes retained across all worker workspaces.
    pub fn bytes(&self) -> usize {
        self.workers.iter().map(Workspace::bytes).sum()
    }

    /// Active worker count (`1` when `parallel` is disabled or targeting `wasm32`).
    pub fn worker_count(&self) -> usize {
        self.workers.len()
    }

    /// Maximum supported output or sheet row width in pixels.
    pub const fn max_width(&self) -> usize {
        self.width
    }

    /// Rows per depth/coverage band per worker.
    pub const fn band_rows(&self) -> usize {
        self.band_rows
    }

    /// Renders an RGBA8888 frame in disjoint horizontal bands across workers.
    ///
    /// Produces bit-for-bit identical pixels to [`Workspace::render_rows`] and
    /// reports the first error in top-to-bottom stripe order if any band fails.
    pub fn render_rows(
        &mut self,
        output: &mut Frame,
        scene: &(impl Fn(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError> + Sync),
    ) -> Result<(), RenderError> {
        self.render_rows_with_overlay(output, None, scene, &|_| Ok(()))
    }

    /// Renders an RGBA8888 frame in disjoint horizontal bands with optional `Sync`
    /// foreground overlay and finish pass.
    pub fn render_rows_with_overlay(
        &mut self,
        output: &mut Frame,
        overlay: Option<&(dyn FrameOverlay + Sync)>,
        scene: &(impl Fn(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError> + Sync),
        finish: &(impl Fn(&mut Canvas<'_>) -> Result<(), RenderError> + Sync),
    ) -> Result<(), RenderError> {
        if output.width == 0
            || output.height == 0
            || output.texture.format() != ColorFormat::RGBA8888
        {
            return Err(RenderError::InvalidGeometry);
        }
        let width = output.width;
        let height = output.height;
        if width > self.width {
            return Err(RenderError::MissingWorkspace);
        }
        let bounds = [0, 0, width as i32, height as i32];
        let mut pixels = output.texture.pixels_mut()?;
        let bytes = pixels.bytes_mut();
        render_stripes_parallel(
            &mut self.workers,
            &mut self.results,
            bytes,
            width,
            [width, height],
            height,
            bounds,
            &|tile| {
                scene(tile)?;
                if let Some(overlay) = overlay {
                    overlay.paint(tile.color);
                }
                finish(tile.color)
            },
        )
    }

    /// Renders a rolled or unrolled RGBA8888 desktop camera frame using `Rows`
    /// (unrolled) or `Mapped` (rolled source sheet + parallel resample).
    ///
    /// Produces bit-for-bit identical output to [`CameraWorkspace::render`] in
    /// unbounded mode.
    pub fn render_mapped(
        &mut self,
        output: &mut Frame,
        sheet: &mut Frame,
        mapping: &RollMapping,
        overlay: Option<&(dyn FrameOverlay + Sync)>,
        scene: &(impl Fn(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError> + Sync),
        finish: &(impl Fn(&mut Canvas<'_>) -> Result<(), RenderError> + Sync),
    ) -> Result<(), RenderError> {
        if mapping.output != [output.width, output.height]
            || output.width == 0
            || output.height == 0
            || output.texture.format() != ColorFormat::RGBA8888
        {
            return Err(RenderError::InvalidGeometry);
        }
        if !mapping.rolled {
            return self.render_rows_with_overlay(output, overlay, scene, finish);
        }
        source_bounds(mapping, [0, 0, output.width as i32, output.height as i32])?;
        if sheet.texture.format() != ColorFormat::RGBA8888
            || sheet.width < mapping.size[0]
            || sheet.height < mapping.size[1]
            || sheet.width > self.width
            || output.width > self.width
        {
            return Err(RenderError::MissingWorkspace);
        }

        // Phase 1: render the rolled source sheet in disjoint horizontal bands.
        {
            let sheet_pitch = sheet.width;
            let active_rows = mapping.size[1];
            let mut sheet_pixels = sheet.texture.pixels_mut()?;
            let active_bytes = &mut sheet_pixels.bytes_mut()[..active_rows * sheet_pitch * 4];
            render_stripes_parallel(
                &mut self.workers,
                &mut self.results,
                active_bytes,
                sheet_pitch,
                mapping.size,
                active_rows,
                mapping.bounds,
                scene,
            )?;
        }

        // Phase 2: resample from the completed source sheet into output stripes in parallel.
        let sheet_pixels = sheet.texture.read_pixels()?;
        let source_bytes = sheet_pixels.bytes();
        let sheet_pitch = sheet.width;
        let out_width = output.width;
        let out_height = output.height;
        let mut out_pixels = output.texture.pixels_mut()?;
        let out_bytes = out_pixels.bytes_mut();
        resample_stripes_parallel(
            self.workers.len(),
            &mut self.results,
            out_bytes,
            out_width,
            out_height,
            source_bytes,
            sheet_pitch,
            mapping,
            overlay,
            finish,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn render_worker_stripe(
    worker: &mut Workspace,
    stripe_bytes: &mut [u8],
    pitch: usize,
    virtual_size: [usize; 2],
    y_start: usize,
    y_end: usize,
    bounds: [i32; 4],
    pass: &(impl Fn(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError> + Sync),
) -> Result<(), RenderError> {
    let rows_per_band = (worker.depth.len() / pitch).max(1);
    let row_bytes = pitch * 4;
    let stripe_rows = y_end - y_start;
    let mut local_y = 0usize;
    while local_y < stripe_rows {
        let band_h = rows_per_band.min(stripe_rows - local_y);
        let byte_start = local_y * row_bytes;
        let byte_end = (local_y + band_h) * row_bytes;
        worker.with_band_bytes(
            &mut stripe_bytes[byte_start..byte_end],
            pitch,
            virtual_size,
            y_start + local_y,
            band_h,
            bounds,
            |tile| pass(tile),
        )?;
        local_y += band_h;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn render_stripes_parallel(
    workers: &mut [Workspace],
    results: &mut [Result<(), RenderError>],
    bytes: &mut [u8],
    pitch: usize,
    virtual_size: [usize; 2],
    active_rows: usize,
    bounds: [i32; 4],
    pass: &(impl Fn(&mut SceneCanvas<'_, '_>) -> Result<(), RenderError> + Sync),
) -> Result<(), RenderError> {
    if active_rows == 0 {
        return Ok(());
    }
    let stripe_count = workers.len().min(active_rows).max(1);
    if stripe_count == 1 {
        return render_worker_stripe(
            &mut workers[0],
            bytes,
            pitch,
            virtual_size,
            0,
            active_rows,
            bounds,
            pass,
        );
    }

    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let row_bytes = pitch * 4;
        for slot in &mut results[..stripe_count] {
            *slot = Ok(());
        }
        std::thread::scope(|scope| {
            let (first_worker, rest_workers) = workers[..stripe_count].split_first_mut().unwrap();
            let (first_result, rest_results) = results[..stripe_count].split_first_mut().unwrap();
            let first_end = active_rows / stripe_count;
            let (first_bytes, mut remaining) = bytes.split_at_mut(first_end * row_bytes);

            for (index, (worker, result)) in rest_workers
                .iter_mut()
                .zip(rest_results.iter_mut())
                .enumerate()
            {
                let stripe_index = index + 1;
                let y_start = active_rows * stripe_index / stripe_count;
                let y_end = active_rows * (stripe_index + 1) / stripe_count;
                let take = (y_end - y_start) * row_bytes;
                let (stripe_bytes, tail) = remaining.split_at_mut(take);
                remaining = tail;
                scope.spawn(move || {
                    *result = render_worker_stripe(
                        worker,
                        stripe_bytes,
                        pitch,
                        virtual_size,
                        y_start,
                        y_end,
                        bounds,
                        pass,
                    );
                });
            }

            *first_result = render_worker_stripe(
                first_worker,
                first_bytes,
                pitch,
                virtual_size,
                0,
                first_end,
                bounds,
                pass,
            );
        });
        for result in &results[..stripe_count] {
            if let Err(err) = result {
                return Err(*err);
            }
        }
        Ok(())
    }

    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        let _ = results;
        render_worker_stripe(
            &mut workers[0],
            bytes,
            pitch,
            virtual_size,
            0,
            active_rows,
            bounds,
            pass,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn resample_worker_stripe(
    stripe_bytes: &mut [u8],
    out_width: usize,
    out_height: usize,
    y_start: usize,
    y_end: usize,
    source_bytes: &[u8],
    sheet_pitch: usize,
    mapping: &RollMapping,
    overlay: Option<&(dyn FrameOverlay + Sync)>,
    finish: &(impl Fn(&mut Canvas<'_>) -> Result<(), RenderError> + Sync),
) -> Result<(), RenderError> {
    let bounds = [0, 0, out_width as i32, out_height as i32];
    Canvas::with_band_bytes(
        stripe_bytes,
        out_width,
        [out_width, out_height],
        y_start,
        y_end - y_start,
        bounds,
        |canvas| {
            sample_sheet(canvas, source_bytes, [0, 0], sheet_pitch, mapping);
            if let Some(overlay) = overlay {
                overlay.paint(canvas);
            }
            finish(canvas)
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn resample_stripes_parallel(
    worker_count: usize,
    results: &mut [Result<(), RenderError>],
    out_bytes: &mut [u8],
    out_width: usize,
    out_height: usize,
    source_bytes: &[u8],
    sheet_pitch: usize,
    mapping: &RollMapping,
    overlay: Option<&(dyn FrameOverlay + Sync)>,
    finish: &(impl Fn(&mut Canvas<'_>) -> Result<(), RenderError> + Sync),
) -> Result<(), RenderError> {
    let stripe_count = worker_count.min(out_height).max(1);
    if stripe_count == 1 {
        return resample_worker_stripe(
            out_bytes,
            out_width,
            out_height,
            0,
            out_height,
            source_bytes,
            sheet_pitch,
            mapping,
            overlay,
            finish,
        );
    }

    #[cfg(all(feature = "parallel", not(target_arch = "wasm32")))]
    {
        let row_bytes = out_width * 4;
        for slot in &mut results[..stripe_count] {
            *slot = Ok(());
        }
        std::thread::scope(|scope| {
            let (first_result, rest_results) = results[..stripe_count].split_first_mut().unwrap();
            let first_end = out_height / stripe_count;
            let (first_bytes, mut remaining) = out_bytes.split_at_mut(first_end * row_bytes);

            for (index, result) in rest_results.iter_mut().enumerate() {
                let stripe_index = index + 1;
                let y_start = out_height * stripe_index / stripe_count;
                let y_end = out_height * (stripe_index + 1) / stripe_count;
                let take = (y_end - y_start) * row_bytes;
                let (stripe_bytes, tail) = remaining.split_at_mut(take);
                remaining = tail;
                scope.spawn(move || {
                    *result = resample_worker_stripe(
                        stripe_bytes,
                        out_width,
                        out_height,
                        y_start,
                        y_end,
                        source_bytes,
                        sheet_pitch,
                        mapping,
                        overlay,
                        finish,
                    );
                });
            }

            *first_result = resample_worker_stripe(
                first_bytes,
                out_width,
                out_height,
                0,
                first_end,
                source_bytes,
                sheet_pitch,
                mapping,
                overlay,
                finish,
            );
        });
        for result in &results[..stripe_count] {
            if let Err(err) = result {
                return Err(*err);
            }
        }
        Ok(())
    }

    #[cfg(not(all(feature = "parallel", not(target_arch = "wasm32"))))]
    {
        let _ = results;
        resample_worker_stripe(
            out_bytes,
            out_width,
            out_height,
            0,
            out_height,
            source_bytes,
            sheet_pitch,
            mapping,
            overlay,
            finish,
        )
    }
}

fn sample_sheet(
    canvas: &mut Canvas<'_>,
    pixels: &[u8],
    origin: [i32; 2],
    pitch: usize,
    mapping: &RollMapping,
) {
    let [left, top, right, bottom] = canvas.clip;
    for y in top..bottom {
        for x in left..right {
            let [sx, sy] = mapping.source_at(x, y);
            let at = ((sy - origin[1]) as usize * pitch + (sx - origin[0]) as usize) * 4;
            let dst = canvas.index(x, y) * 4;
            canvas.bytes[dst..dst + 4].copy_from_slice(&pixels[at..at + 4]);
        }
    }
}

fn write_region(
    canvas: &Canvas<'_>,
    target: &mut TexturePixelsMut<'_>,
    [left, top, right, bottom]: [i32; 4],
) -> Result<(), RenderError> {
    let [width, height] = canvas.extent.map(|n| n as u16);
    let source = Texture::from_ref(canvas.bytes, width, height, ColorFormat::RGBA8888)?;
    let region = Region::new(
        (left - canvas.origin[0]) as u32,
        (top - canvas.origin[1]) as u32,
        (right - left) as u32,
        (bottom - top) as u32,
    )
    .map_err(|_| RenderError::InvalidGeometry)?;
    target.copy_region_from(&source.read_pixels()?, region, [left as u16, top as u16])
}

#[cfg(test)]
#[path = "../../tests/unit/raster/frame.rs"]
mod tests;
