use super::{
    StageFrame,
    projection::{InstancePose, ObjectProjection, V3, ViewProjection},
};
use crate::{
    Geometry, HeightField, Pose, PreparedSpriteStack, SampledStyle, SpriteStackAsset,
    raster::{
        CameraPoint, Projection, SceneCanvas, SolidStack,
        sprites::{LayerGrid, SampleSource, SpritePaint, SpriteView, StackTransform, ViewStacks},
    },
    visual::Material,
};
use core::cell::RefCell;
use mirui::{
    render::RenderError,
    types::{Fixed, Fixed64},
};

pub(super) trait ObjectSource<I> {
    fn visit(&self, read: impl FnMut(I, &Geometry, Pose, Option<&SampledStyle>));
    fn with_geometry<R>(
        &self,
        id: I,
        read: impl FnOnce(&Geometry, Material, Option<&SampledStyle>) -> R,
    ) -> Option<R>;
}

pub(in crate::viewport) struct ObjectWork<I> {
    objects: alloc::vec::Vec<(I, InstancePose, Fixed, Option<usize>)>,
    styled: alloc::vec::Vec<(I, usize, Fixed)>,
    sampled: ViewStacks,
    wide_mask: RefCell<alloc::vec::Vec<u8>>,
}

impl<I> Default for ObjectWork<I> {
    fn default() -> Self {
        Self {
            objects: alloc::vec::Vec::new(),
            styled: alloc::vec::Vec::new(),
            sampled: ViewStacks::default(),
            wide_mask: RefCell::default(),
        }
    }
}

impl<I: Copy> ObjectWork<I> {
    pub(in crate::viewport) fn storage_bytes(&self) -> usize {
        self.objects.capacity() * core::mem::size_of::<(I, InstancePose, Fixed, Option<usize>)>()
            + self.styled.capacity() * core::mem::size_of::<(I, usize, Fixed)>()
            + self.sampled.storage_bytes()
            + self.wide_mask.borrow().capacity()
    }

    pub(super) fn prepare<'a, S: ObjectSource<I>>(
        &'a mut self,
        scene: &'a S,
        camera: ViewProjection,
        frame: Option<StageFrame>,
    ) -> Result<Projected<'a, I, S>, RenderError> {
        self.objects.clear();
        self.styled.clear();
        self.sampled.reset();
        let mut result: Result<(), RenderError> = Ok(());
        scene.visit(|id, geometry, pose, style| {
            if result.is_err() {
                return;
            }
            result = (|| {
                if !pose.scale[0].is_positive()
                    || !pose.scale[1].is_positive()
                    || !pose.scale[2].is_positive()
                {
                    return Ok(());
                }
                if let (Some(frame), Some(style)) = (frame, style) {
                    match geometry {
                        Geometry::Sampled(asset) => {
                            return self.prepare_styled(
                                id,
                                *asset,
                                pose,
                                &camera.projection,
                                style,
                                frame,
                            );
                        }
                        Geometry::Generated(asset) => {
                            return self.prepare_styled(
                                id,
                                asset.data(),
                                pose,
                                &camera.projection,
                                style,
                                frame,
                            );
                        }
                        _ => {}
                    }
                }
                let instance = InstancePose::new(pose);
                let transform = ObjectProjection {
                    camera: &camera,
                    instance,
                };
                let mut scale = camera.projection.scale;
                let mut sample = None;
                match geometry {
                    Geometry::Sampled(asset) => {
                        sample = Some(self.prepare_sampled(*asset, &transform)?);
                    }
                    Geometry::Generated(asset) => {
                        sample = Some(self.prepare_sampled(asset.data(), &transform)?);
                    }
                    Geometry::Prepared(asset) if !camera.projection.perspective.is_zero() => {
                        scale = LayerGrid::prepared(*asset).nearest_scale(
                            &transform,
                            asset.extent()[2],
                            Fixed::from_ratio(asset.spacing_q8(), 256),
                        );
                    }
                    Geometry::Sprite(asset) if !camera.projection.perspective.is_zero() => {
                        let d = asset.get().descriptor();
                        let [x, z] = d.pivot_q8();
                        let (w, h) = d.canvas();
                        scale = LayerGrid::new([w, h], [x, z, 0]).nearest_scale(
                            &transform,
                            d.layers().len() as u16,
                            Fixed::from_ratio(d.spacing_q8(), 256),
                        );
                    }
                    _ => {}
                }
                self.objects
                    .try_reserve(1)
                    .map_err(|_| RenderError::MissingWorkspace)?;
                self.objects.push((id, instance, scale, sample));
                Ok(())
            })();
        });
        result?;
        self.styled
            .sort_unstable_by(|a, b| b.2.cmp(&a.2).then(a.1.cmp(&b.1)));
        Ok(Projected {
            scene,
            camera,
            pass: self,
        })
    }

    fn prepare_styled(
        &mut self,
        id: I,
        asset: &dyn SampleSource,
        pose: Pose,
        projection: &Projection,
        style: &SampledStyle,
        frame: StageFrame,
    ) -> Result<(), RenderError> {
        let Some((transform, depth)) = styled_transform(pose, asset.extent()[1], style, frame)
        else {
            return Ok(());
        };
        if narrow_palette_offset(asset.palette()).is_none() {
            let mask = self.wide_mask.get_mut();
            let count = frame.mask_pixels.div_ceil(4);
            if mask.len() < count {
                mask.try_reserve_exact(count - mask.len())
                    .map_err(|_| RenderError::MissingWorkspace)?;
                mask.resize(count, 0);
            }
        }
        let sample = self.sampled.push_with(
            asset,
            transform,
            projection,
            style.max_cell_pixels,
            frame.bounded,
            |layer, first| style.entrance.offset(layer, first, frame.size[1]),
        )?;
        self.styled
            .try_reserve_exact(1)
            .map_err(|_| RenderError::MissingWorkspace)?;
        self.styled.push((id, sample, depth));
        Ok(())
    }

    fn prepare_sampled(
        &mut self,
        asset: &impl SampleSource,
        transform: &ObjectProjection<'_>,
    ) -> Result<usize, RenderError> {
        let stack = transform.stack(Fixed::from_ratio(asset.spacing_q8(), 256));
        let stack = LayerGrid::prepared(asset).with_depth_extent(
            stack,
            asset.extent()[2],
            transform.camera,
        );
        self.sampled.push_with(
            asset,
            stack,
            &transform.camera.projection,
            Fixed::ONE,
            true,
            |_, _| Some(Fixed::ZERO),
        )
    }
}

pub(super) struct Projected<'a, I, S> {
    scene: &'a S,
    camera: ViewProjection,
    pass: &'a ObjectWork<I>,
}

impl<I: Copy, S: ObjectSource<I>> Projected<'_, I, S> {
    pub(super) fn draw(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        self.draw_with_wbuf(tile, false)
    }

    pub(super) fn can_use_wbuf(&self, size: [usize; 2]) -> bool {
        let fp = crate::raster::quads::FastProj::from_projection(&self.camera.projection);
        let bounds = [0, 0, size[0] as i32, size[1] as i32];
        fp.persp >= crate::raster::quads::MIN_WBUF_PERSP
            && self.pass.styled.is_empty()
            && !self.pass.objects.is_empty()
            && self.pass.objects.iter().all(|&(id, instance, _, _)| {
                let transform = ObjectProjection {
                    camera: &self.camera,
                    instance,
                };
                self.scene
                    .with_geometry(id, |geometry, material, _| match geometry {
                        Geometry::Sprite(sprite) => {
                            material.is_default()
                                && sprite.get().levels().is_none()
                                && SliceProjection::new(&transform).edge.is_none()
                        }
                        Geometry::Field(field) => {
                            field_uses_f32_path_bounds(bounds, &transform, field.get())
                        }
                        Geometry::LiveField(field) => {
                            use mirui::core::model::ModelHandle;
                            field.read(|f| field_uses_f32_path_bounds(bounds, &transform, f))
                        }
                        _ => false,
                    })
                    .unwrap_or(false)
            })
    }

    pub(super) fn draw_wbuf_rgb565(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
    ) -> Result<(), RenderError> {
        // Draw foreground sprites first so they populate Early-Z before terrain!
        for &(id, instance, scale, _) in &self.pass.objects {
            let transform = ObjectProjection {
                camera: &self.camera,
                instance,
            };
            self.scene
                .with_geometry(id, |geometry, material, _| -> Result<(), RenderError> {
                    if let Geometry::Sprite(sprite) = geometry {
                        draw_atlas::<false, true, true>(
                            tile,
                            &transform,
                            sprite.get(),
                            scale,
                            material,
                        )?;
                    }
                    Ok(())
                })
                .expect("borrowed scene retains its instances")?;
        }
        for &(id, instance, _, _) in &self.pass.objects {
            let transform = ObjectProjection {
                camera: &self.camera,
                instance,
            };
            self.scene
                .with_geometry(id, |geometry, _, _| -> Result<(), RenderError> {
                    match geometry {
                        Geometry::Field(field) => {
                            draw_field_impl::<true, true>(tile, &transform, field.get())
                        }
                        Geometry::LiveField(field) => {
                            use mirui::core::model::ModelHandle;
                            field.read(|field| {
                                draw_field_impl::<true, true>(tile, &transform, field)
                            })
                        }
                        _ => {}
                    }
                    Ok(())
                })
                .expect("borrowed scene retains its instances")?;
        }
        Ok(())
    }

    pub(super) fn draw_with_wbuf(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        allow_wbuf: bool,
    ) -> Result<(), RenderError> {
        let use_wbuf = allow_wbuf
            && self.can_use_wbuf([
                (tile.color.bounds[2] - tile.color.bounds[0]).max(0) as usize,
                (tile.color.bounds[3] - tile.color.bounds[1]).max(0) as usize,
            ]);

        if use_wbuf {
            // Draw foreground sprites first so they populate Early-Z before terrain!
            for &(id, instance, scale, _) in &self.pass.objects {
                let transform = ObjectProjection {
                    camera: &self.camera,
                    instance,
                };
                self.scene
                    .with_geometry(id, |geometry, material, _| -> Result<(), RenderError> {
                        if let Geometry::Sprite(sprite) = geometry {
                            draw_atlas::<false, true, false>(
                                tile,
                                &transform,
                                sprite.get(),
                                scale,
                                material,
                            )?;
                        }
                        Ok(())
                    })
                    .expect("borrowed scene retains its instances")?;
            }
            for &(id, instance, _, _) in &self.pass.objects {
                let transform = ObjectProjection {
                    camera: &self.camera,
                    instance,
                };
                self.scene
                    .with_geometry(id, |geometry, _, _| -> Result<(), RenderError> {
                        match geometry {
                            Geometry::Field(field) => {
                                draw_field_impl::<true, false>(tile, &transform, field.get())
                            }
                            Geometry::LiveField(field) => {
                                use mirui::core::model::ModelHandle;
                                field.read(|field| {
                                    draw_field_impl::<true, false>(tile, &transform, field)
                                })
                            }
                            _ => {}
                        }
                        Ok(())
                    })
                    .expect("borrowed scene retains its instances")?;
            }
            return Ok(());
        }

        for &(id, instance, scale, sample) in &self.pass.objects {
            let transform = ObjectProjection {
                camera: &self.camera,
                instance,
            };
            self.scene
                .with_geometry(id, |geometry, material, _| -> Result<(), RenderError> {
                    match geometry {
                        Geometry::Sprite(sprite) if material.is_default() => {
                            draw_atlas::<false, false, false>(
                                tile,
                                &transform,
                                sprite.get(),
                                scale,
                                material,
                            )?
                        }
                        Geometry::Sprite(sprite) => draw_atlas::<true, false, false>(
                            tile,
                            &transform,
                            sprite.get(),
                            scale,
                            material,
                        )?,
                        Geometry::Prepared(sprite) if material.is_default() => {
                            draw_sparse::<false>(tile, &transform, sprite, scale, material)
                        }
                        Geometry::Prepared(sprite) => {
                            draw_sparse::<true>(tile, &transform, sprite, scale, material)
                        }
                        Geometry::Sampled(sprite) => {
                            let view = self
                                .pass
                                .sampled
                                .view(sample.expect("prepared sampled instance"), sprite);
                            if let Some(view) = view {
                                self.draw_sampled(tile, view, sprite.palette(), material);
                            }
                        }
                        Geometry::Generated(sprite) => self.pass.sampled.with_generated_view(
                            sample.expect("prepared generated instance"),
                            sprite.data(),
                            |view| self.draw_sampled(tile, view, sprite.data().palette(), material),
                        ),
                        Geometry::Solid(stack) => {
                            let stack = stack.get();
                            let transform =
                                transform.stack(Fixed::from_ratio(stack.spacing_q8(), 256));
                            if material.is_default() {
                                stack.draw(tile, &self.camera.projection, &transform, |rgba, _| {
                                    u32::from_le_bytes(rgba)
                                });
                            } else {
                                draw_solid_styled(
                                    tile,
                                    &self.camera.projection,
                                    stack,
                                    &transform,
                                    material,
                                );
                            }
                        }
                        Geometry::Field(field) => draw_field(tile, &transform, field.get()),
                        Geometry::LiveField(field) => {
                            use mirui::core::model::ModelHandle;
                            field.read(|field| draw_field(tile, &transform, field))
                        }
                    }
                    Ok(())
                })
                .expect("borrowed scene retains its instances")?;
        }
        Ok(())
    }

    fn draw_sampled(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        view: SpriteView<'_, '_>,
        palette: &[[u8; 4]],
        material: Material,
    ) {
        if material.is_default() {
            view.draw(tile, &self.camera.projection, |s| {
                u32::from_le_bytes(palette[usize::from(s.color)])
            });
        } else {
            draw_sampled_styled(tile, &self.camera.projection, view, palette, material);
        }
    }
    pub(super) fn draw_styled(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        for &(id, sample, _) in &self.pass.styled {
            self.scene
                .with_geometry(id, |geometry, material, style| {
                    let Some(style) = style else {
                        return;
                    };
                    let mut draw = |view: SpriteView<'_, '_>, pivot, palette: &[[u8; 4]]| {
                        self.draw_styled_view(tile, view, pivot, palette, style, material)
                    };
                    match geometry {
                        Geometry::Sampled(sprite) => {
                            if let Some(view) = self.pass.sampled.view(sample, sprite) {
                                draw(view, sprite.pivot_q8()[0], sprite.palette());
                            }
                        }
                        Geometry::Generated(sprite) => {
                            let sprite = sprite.data();
                            self.pass
                                .sampled
                                .with_generated_view(sample, sprite, |view| {
                                    draw(view, sprite.pivot_q8()[0], sprite.palette());
                                });
                        }
                        _ => {}
                    }
                })
                .expect("borrowed scene retains its instances");
        }
        Ok(())
    }

    fn draw_styled_view(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        view: SpriteView<'_, '_>,
        pivot_q8: i32,
        palette: &[[u8; 4]],
        style: &SampledStyle,
        material: Material,
    ) {
        let pivot = Fixed::from_ratio(pivot_q8, 256);
        let split = (pivot - (Fixed::from(view.step()) - Fixed::ONE) / 2)
            .ceil()
            .to_int();
        let offset = narrow_palette_offset(palette);
        if material.is_default() {
            self.draw_styled_cells(tile, view, split, offset, style.paint, |bank, index| {
                style.palettes[bank][index]
            });
        } else {
            self.draw_styled_cells(tile, view, split, offset, style.paint, |bank, index| {
                material.shade(style.palettes[bank][index].to_le_bytes(), Some(index))
            });
        }
    }

    fn draw_styled_cells(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        view: SpriteView<'_, '_>,
        split: i32,
        offset: Option<u8>,
        paint: SpritePaint,
        shade: impl Fn(usize, usize) -> u32,
    ) {
        if let Some(offset) = offset {
            view.draw_masked(
                tile,
                &self.camera.projection,
                paint,
                |voxel| (voxel.color + offset) | (u8::from(i32::from(voxel.x) >= split) << 7),
                |tag| shade(usize::from(tag >> 7), usize::from((tag & 0x7f) - offset)),
            );
        } else {
            view.draw_masked_wide(
                tile,
                &mut self.pass.wide_mask.borrow_mut(),
                &self.camera.projection,
                paint,
                |voxel| 1 + u16::from(voxel.color) + (u16::from(i32::from(voxel.x) >= split) << 8),
                |tag| {
                    let index = usize::from(tag - 1);
                    shade(index >> 8, index & 255)
                },
            );
        }
    }
}

fn narrow_palette_offset(palette: &[[u8; 4]]) -> Option<u8> {
    match palette.len() {
        1..=127 => Some(u8::from(palette[0][3] != 0)),
        128 if palette[0][3] == 0 => Some(0),
        _ => None,
    }
}

fn styled_transform(
    pose: Pose,
    length: u16,
    style: &SampledStyle,
    frame: StageFrame,
) -> Option<(StackTransform, Fixed)> {
    if !style.paint.opacity.is_positive() {
        return None;
    }
    let yaw = -frame.camera.yaw_rad;
    let (sin, cos) = (Fixed::sin_rad(yaw), Fixed::cos_rad(yaw));
    let into_camera = |[x, y, z]: V3| {
        let horizontal = -z;
        [x * cos - horizontal * sin, -(x * sin + horizontal * cos), y]
    };
    let offset = core::array::from_fn(|i| pose.position[i] - frame.camera.position[i]);
    let [x, depth, up] = into_camera(offset);
    let center = frame
        .camera
        .projection
        .project_camera(CameraPoint::new(x, up, depth))?;
    if !center[2].is_positive() {
        return None;
    }
    let axis_scales = [pose.scale[0], pose.scale[2], pose.scale[1]];
    let scaled_axes = core::array::from_fn(|axis| style.axes[axis].map(|v| v * axis_scales[axis]));
    let max_axis_scale = pose.scale[0].max(pose.scale[1]).max(pose.scale[2]);
    let reach = Fixed::from(length) * style.scale * max_axis_scale * center[2] + style.cull_margin;
    let [w, h] = frame.size.map(|v| Fixed::from_int(v as i32));
    if center[0] < -reach
        || center[1] < -reach - h
        || center[0] > w + reach
        || center[1] > h + reach
    {
        return None;
    }
    Some((
        StackTransform {
            scale: style.scale,
            layer_spacing: style.layer_spacing,
            depth_radius: style.depth_radius * max_axis_scale,
            ..StackTransform::from_basis(offset, scaled_axes, into_camera)
        },
        depth,
    ))
}

fn top(
    t: &ObjectProjection<'_>,
    tile: &mut SceneCanvas<'_, '_>,
    [x, y, z]: V3,
    dx: Fixed,
    dz: Fixed,
    color: u32,
) {
    t.quad(
        tile,
        [
            [x, y, z],
            [x + dx, y, z],
            [x + dx, y, z + dz],
            [x, y, z + dz],
        ],
        color,
    );
}
/// At zero elevation a layer has one model pixel of thickness. Pick its visible side faces once per instance.
struct SliceProjection<'a, 'b> {
    object: &'a ObjectProjection<'b>,
    edge: Option<[Fixed; 2]>,
}

impl<'a, 'b> SliceProjection<'a, 'b> {
    fn new(object: &'a ObjectProjection<'b>) -> Self {
        let [right, forward, up] = object.stack(Fixed::ONE).axes;
        Self {
            object,
            edge: up[1].is_zero().then_some([right[1], forward[1]]),
        }
    }

    fn cell(&self, tile: &mut SceneCanvas<'_, '_>, at: V3, dx: Fixed, dz: Fixed, color: u32) {
        let Some([depth_x, depth_z]) = self.edge else {
            return top(self.object, tile, at, dx, dz, color);
        };
        if !self.object.camera.projection.slope.is_zero()
            || self.object.camera.projection.perspective != Fixed64::ZERO
        {
            top(self.object, tile, at, dx, dz, color);
        }
        let [x, y, z] = at;
        let mut side = |a: [Fixed; 2], b: [Fixed; 2]| {
            self.object.quad(
                tile,
                [
                    [a[0], y - Fixed::HALF, a[1]],
                    [b[0], y - Fixed::HALF, b[1]],
                    [b[0], y + Fixed::HALF, b[1]],
                    [a[0], y + Fixed::HALF, a[1]],
                ],
                color,
            );
        };
        if !depth_x.is_zero() {
            let near = if depth_x.is_negative() { x + dx } else { x };
            side([near, z], [near, z + dz]);
        }
        if !depth_z.is_zero() {
            let near = if depth_z.is_positive() { z + dz } else { z };
            side([x, near], [x + dx, near]);
        }
    }
}

impl LayerGrid {
    fn with_depth_extent(
        self,
        mut stack: StackTransform,
        layers: u16,
        view: &ViewProjection,
    ) -> StackTransform {
        if !view.projection.perspective.is_zero() {
            let radius = |pivot: Fixed, length: Fixed| pivot.abs().max((length - pivot).abs());
            let extent = [
                radius(self.pivot[0], self.size[0].into()),
                radius(self.pivot[1], self.size[1].into()),
                radius(self.layer_pivot, Fixed::from(layers.saturating_sub(1)))
                    * stack.layer_spacing
                    + Fixed::HALF,
            ];
            stack.depth_radius = stack
                .axes
                .into_iter()
                .zip(extent)
                .map(|(axis, r)| axis[1].abs() * r)
                .fold(Fixed::ZERO, |a, b| a + b);
        }
        stack
    }
    fn nearest_scale(self, object: &ObjectProjection<'_>, layers: u16, spacing: Fixed) -> Fixed {
        let stack = self.with_depth_extent(object.stack(spacing), layers, object.camera);
        let projection = &object.camera.projection;
        let denominator = Fixed::ONE + projection.apply_perspective(stack.origin[1])
            - projection.apply_perspective(stack.depth_radius).abs();
        let horiz_scale = object.scale[0].max(object.scale[2]);
        projection.scale * horiz_scale
            / denominator.max(crate::raster::Projection::NEAR_DENOMINATOR)
    }

    /// Upright quarter turns map each local axis to one world axis. The orthographic
    /// projection is monotone along each of those axes, including fixed-point rounding.
    fn intersects_band(
        self,
        slice: &SliceProjection<'_, '_>,
        mut elevations: [Fixed; 2],
        clip: [i32; 4],
    ) -> bool {
        let t = slice.object;
        if t.camera.projection.perspective != Fixed64::ZERO
            || t.camera.roll != (Fixed::ZERO, Fixed::ONE)
            || t.pitch != (Fixed::ZERO, Fixed::ONE)
            || t.roll != (Fixed::ZERO, Fixed::ONE)
            || (!t.yaw.0.is_zero() && !t.yaw.1.is_zero())
        {
            return true;
        }
        // Empty parts of a sparse canvas can reach farther than any occupied cell.
        // Only project its corners when every intermediate fits the raster coordinates.
        let local_scale = t
            .scale
            .into_iter()
            .map(|v| i64::from(v.to_int()).abs() + 1)
            .max()
            .unwrap();
        let extent = self
            .pivot
            .into_iter()
            .chain(t.position)
            .chain(t.camera.origin)
            .map(|v| i64::from(v.to_int()).abs() + 1)
            .sum::<i64>()
            .saturating_mul(local_scale)
            + (i64::from(self.size[0])
                + i64::from(self.size[1])
                + elevations
                    .into_iter()
                    .map(|v| i64::from(v.to_int()).abs())
                    .max()
                    .unwrap()
                + 4)
            .saturating_mul(local_scale);
        let scale = i64::from(t.camera.projection.scale.to_int()) + 1;
        let [cx, cy] = t.camera.projection.center;
        let center = cx.max(cy).to_int();
        if extent * scale + i64::from(center) >= i64::from(Fixed::MAX.to_int()) {
            return true;
        }
        if slice.edge.is_some() {
            elevations[0] -= Fixed::HALF;
            elevations[1] += Fixed::HALF;
        }
        let mut low = [Fixed::MAX; 2];
        let mut high = [Fixed::MIN; 2];
        for y in elevations {
            for x in [-self.pivot[0], Fixed::from(self.size[0]) - self.pivot[0]] {
                for z in [self.pivot[1], self.pivot[1] - Fixed::from(self.size[1])] {
                    let p = t.point([x, y, z]);
                    for axis in 0..2 {
                        low[axis] = low[axis].min(p[axis]);
                        high[axis] = high[axis].max(p[axis]);
                    }
                }
            }
        }
        high[0] > Fixed::from_int(clip[0])
            && low[0] < Fixed::from_int(clip[2])
            && high[1] > Fixed::from_int(clip[1])
            && low[1] < Fixed::from_int(clip[3])
    }

    fn cell(
        self,
        slice: &SliceProjection<'_, '_>,
        tile: &mut SceneCanvas<'_, '_>,
        at: [u16; 2],
        elevation: Fixed,
        step: u16,
        color: u32,
    ) {
        let [x, z] = at;
        let [right, forward] = self.at(Fixed::from(x), Fixed::from(z));
        slice.cell(
            tile,
            [right, elevation, forward],
            Fixed::from(step.min(self.size[0] - x)),
            -Fixed::from(step.min(self.size[1] - z)),
            color,
        );
    }
}
#[inline(never)]
fn draw_solid_styled(
    tile: &mut SceneCanvas<'_, '_>,
    projection: &Projection,
    stack: &SolidStack<'_>,
    transform: &StackTransform,
    material: Material,
) {
    if stack.palette().len() <= 256 {
        let mut baked = [0u32; 256];
        material.bake_palette(stack.palette(), &mut baked);
        stack.draw(tile, projection, transform, |_, index| baked[index]);
    } else {
        stack.draw(tile, projection, transform, |rgba, index| {
            material.shade(rgba, Some(index))
        });
    }
}

#[inline(never)]
fn draw_sampled_styled(
    tile: &mut SceneCanvas<'_, '_>,
    projection: &Projection,
    view: SpriteView<'_, '_>,
    palette: &[[u8; 4]],
    material: Material,
) {
    if palette.len() <= 256 {
        let mut baked = [0u32; 256];
        material.bake_palette(palette, &mut baked);
        view.draw(tile, projection, |s| baked[usize::from(s.color)]);
    } else {
        view.draw(tile, projection, |s| {
            let index = usize::from(s.color);
            material.shade(palette[index], Some(index))
        });
    }
}

fn draw_atlas_lod_with(
    tile: &mut SceneCanvas<'_, '_>,
    slice: &SliceProjection<'_, '_>,
    grid: LayerGrid,
    asset: &SpriteStackAsset,
    level: crate::format::lod::LodLevel<'_>,
    mut shade: impl FnMut(crate::format::lod::LodColor) -> u32,
) {
    let d = asset.descriptor();
    let spacing = Fixed::from_ratio(d.spacing_q8(), 256);
    for i in 0..d.layers().len() {
        let elevation = grid.elevation(i as u16, spacing);
        if !grid.intersects_band(slice, [elevation; 2], tile.color.clip) {
            continue;
        }
        for sample in level.layer(i).expect("validated layer") {
            let color = shade(sample.color);
            grid.cell(
                slice,
                tile,
                [sample.x, sample.y],
                elevation,
                level.step(),
                color,
            );
        }
    }
}

#[inline(never)]
fn draw_atlas_lod_styled(
    tile: &mut SceneCanvas<'_, '_>,
    slice: &SliceProjection<'_, '_>,
    grid: LayerGrid,
    asset: &SpriteStackAsset,
    level: crate::format::lod::LodLevel<'_>,
    palette: &[u8],
    material: Material,
) {
    let mut baked = [0u32; 256];
    let baked_len = if palette.len() / 4 <= 256 && !palette.is_empty() {
        let count = palette.len() / 4;
        for (index, (dst, chunk)) in baked
            .iter_mut()
            .zip(palette.chunks_exact(4))
            .enumerate()
            .take(count)
        {
            let rgba: [u8; 4] = chunk.try_into().expect("validated palette index");
            *dst = material.shade(rgba, Some(index));
        }
        count
    } else {
        0
    };
    draw_atlas_lod_with(tile, slice, grid, asset, level, |color| match color {
        crate::format::lod::LodColor::Rgba(rgba) => material.shade(rgba, None),
        crate::format::lod::LodColor::Indexed(index) => {
            let index = usize::from(index);
            if index < baked_len {
                baked[index]
            } else {
                let start = index * 4;
                let rgba = palette[start..start + 4]
                    .try_into()
                    .expect("validated palette index");
                material.shade(rgba, Some(index))
            }
        }
    });
}

fn draw_atlas<const STYLED: bool, const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    t: &ObjectProjection<'_>,
    asset: &SpriteStackAsset,
    scale: Fixed,
    material: Material,
) -> Result<(), RenderError> {
    let slice = SliceProjection::new(t);
    let d = asset.descriptor();
    let [px, pz] = d.pivot_q8();
    let spacing = Fixed::from_ratio(d.spacing_q8(), 256);
    let (w, h) = d.canvas();
    let grid = LayerGrid::new([w, h], [px, pz, 0]);
    let top = spacing * (d.layers().len() - 1) as i32;
    if !grid.intersects_band(&slice, [Fixed::ZERO, top], tile.color.clip) {
        return Ok(());
    }
    if let Some((levels, palette)) = asset.levels()
        && let Some(level) = (0..levels.len())
            .rev()
            .filter_map(|i| levels.level(i))
            .find(|l| crate::raster::sprites::fits_level(scale, l.step(), Fixed::ONE))
    {
        if STYLED {
            draw_atlas_lod_styled(tile, &slice, grid, asset, level, palette, material);
        } else {
            draw_atlas_lod_with(tile, &slice, grid, asset, level, |color| match color {
                crate::format::lod::LodColor::Rgba(rgba) => u32::from_le_bytes(rgba),
                crate::format::lod::LodColor::Indexed(index) => {
                    let start = usize::from(index) * 4;
                    let rgba = palette[start..start + 4]
                        .try_into()
                        .expect("validated palette index");
                    u32::from_le_bytes(rgba)
                }
            });
        }
        return Ok(());
    }
    let fp = crate::raster::quads::FastProj::from_projection(&t.camera.projection);
    if fp.persp > 0.0 && slice.edge.is_none() {
        let (origin, ax, ay, az) = t.camera_basis_f32();
        let px_f = px as f32 * (1.0 / 256.0);
        let pz_f = pz as f32 * (1.0 / 256.0);
        let spacing_f = spacing.to_f32();
        let base = [
            origin[0] - px_f * ax[0] + pz_f * az[0],
            origin[1] - px_f * ax[1] + pz_f * az[1],
            origin[2] - px_f * ax[2] + pz_f * az[2],
        ];
        let step_y = [-az[0], -az[1], -az[2]];
        let step_l = [ay[0] * spacing_f, ay[1] * spacing_f, ay[2] * spacing_f];

        // Screen AABB early-exit for the whole sprite stack.
        let (cw, ch, cl) = (f32::from(w), f32::from(h), d.layers().len() as f32);
        let mut any_in_front = false;
        let mut min_sx = f32::MAX;
        let mut max_sx = f32::MIN;
        let mut min_sy = f32::MAX;
        let mut max_sy = f32::MIN;
        for lx in [0.0f32, cw] {
            for ly in [0.0f32, ch] {
                for ll in [0.0f32, cl] {
                    let c = [
                        base[0] + lx * ax[0] + ly * step_y[0] + ll * step_l[0],
                        base[1] + lx * ax[1] + ly * step_y[1] + ll * step_l[1],
                        base[2] + lx * ax[2] + ly * step_y[2] + ll * step_l[2],
                    ];
                    let den = 1.0 + fp.persp * c[1];
                    if den > 0.05 {
                        any_in_front = true;
                        let s = fp.scale / den;
                        let sx = fp.cx + s * c[0];
                        let sy = fp.cy - s * (c[2] + fp.slope * c[1]);
                        min_sx = min_sx.min(sx);
                        max_sx = max_sx.max(sx);
                        min_sy = min_sy.min(sy);
                        max_sy = max_sy.max(sy);
                    }
                }
            }
        }
        let [cx0, cy0, cx1, cy1] = tile.color.clip;
        if !any_in_front
            || max_sx < cx0 as f32
            || min_sx >= cx1 as f32
            || max_sy < cy0 as f32
            || min_sy >= cy1 as f32
        {
            return Ok(());
        }

        let rev_layers = step_l[1] < 0.0;
        if !STYLED {
            // Per-layer textured quad fast path: one textured quad per slice
            // instead of thousands of individual voxel quads. Falls back cleanly
            // to direct uncached voxel emission if tight SRAM prevents caching.
            let drew_baked = asset.with_baked_layers(RGB565, |baked| {
                let Some(layers) = baked else {
                    return false;
                };
                let draw_layer = |tile: &mut SceneCanvas<'_, '_>, l: &crate::asset::BakedLayer| {
                    let lf = f32::from(l.layer);
                    let x0f = f32::from(l.x0);
                    let y0f = f32::from(l.y0);
                    let wf = f32::from(l.w);
                    let hf = f32::from(l.h);
                    let p0 = [
                        base[0] + lf * step_l[0] + x0f * ax[0] + y0f * step_y[0],
                        base[1] + lf * step_l[1] + x0f * ax[1] + y0f * step_y[1],
                        base[2] + lf * step_l[2] + x0f * ax[2] + y0f * step_y[2],
                    ];
                    let p1 = [p0[0] + wf * ax[0], p0[1] + wf * ax[1], p0[2] + wf * ax[2]];
                    let p2 = [
                        p1[0] + hf * step_y[0],
                        p1[1] + hf * step_y[1],
                        p1[2] + hf * step_y[2],
                    ];
                    let p3 = [
                        p0[0] + hf * step_y[0],
                        p0[1] + hf * step_y[1],
                        p0[2] + hf * step_y[2],
                    ];
                    crate::raster::quads::draw_textured_quad_f32::<WBUF, RGB565>(
                        tile,
                        &fp,
                        [p0, p1, p2, p3],
                        [[0.0, 0.0], [wf, 0.0], [wf, hf], [0.0, hf]],
                        &l.pixels,
                        usize::from(l.w),
                        usize::from(l.h),
                    );
                };
                if rev_layers {
                    for l in layers.iter().rev() {
                        draw_layer(tile, l);
                    }
                } else {
                    for l in layers {
                        draw_layer(tile, l);
                    }
                }
                true
            })?;
            if drew_baked {
                return Ok(());
            }
        }

        if let Some(voxels) = asset.sparse_opaque()? {
            if voxels.is_empty() {
                return Ok(());
            }
            let mut cur_layer = u16::MAX;
            let mut layer_base = [0.0f32; 3];
            let emit_voxel = |tile: &mut SceneCanvas<'_, '_>,
                              vox: &crate::asset::OpaqueVoxel,
                              cur_layer: &mut u16,
                              layer_base: &mut [f32; 3]| {
                if vox.layer != *cur_layer {
                    *cur_layer = vox.layer;
                    let lf = f32::from(vox.layer);
                    *layer_base = [
                        base[0] + lf * step_l[0],
                        base[1] + lf * step_l[1],
                        base[2] + lf * step_l[2],
                    ];
                }
                let xf = f32::from(vox.x);
                let yf = f32::from(vox.y);
                let c0 = [
                    layer_base[0] + xf * ax[0] + yf * step_y[0],
                    layer_base[1] + xf * ax[1] + yf * step_y[1],
                    layer_base[2] + xf * ax[2] + yf * step_y[2],
                ];
                let c1 = [c0[0] + ax[0], c0[1] + ax[1], c0[2] + ax[2]];
                let c2 = [c1[0] + step_y[0], c1[1] + step_y[1], c1[2] + step_y[2]];
                let c3 = [c0[0] + step_y[0], c0[1] + step_y[1], c0[2] + step_y[2]];
                let color = if STYLED {
                    let idx = material
                        .palette
                        .is_some()
                        .then_some(usize::from(vox.pal_idx));
                    material.shade(vox.rgba.to_le_bytes(), idx)
                } else {
                    vox.rgba
                };
                crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                    tile,
                    &fp,
                    [c0, c1, c2, c3],
                    color,
                );
            };
            if rev_layers {
                for vox in voxels.iter().rev() {
                    emit_voxel(tile, vox, &mut cur_layer, &mut layer_base);
                }
            } else {
                for vox in voxels {
                    emit_voxel(tile, vox, &mut cur_layer, &mut layer_base);
                }
            }
            return Ok(());
        }

        // Uncached zero-allocation fallback (preserves `WBUF` and `RGB565` invariants).
        let image = asset.atlas().read_pixels()?;
        let table = image.indexed_palette();
        let layer_count = d.layers().len();
        for step_idx in 0..layer_count {
            let layer = if rev_layers {
                layer_count - 1 - step_idx
            } else {
                step_idx
            };
            let region = d.layers().get(layer).expect("validated layer");
            let lf = layer as f32;
            let layer_base = [
                base[0] + lf * step_l[0],
                base[1] + lf * step_l[1],
                base[2] + lf * step_l[2],
            ];
            for y in 0..region.height() as i32 {
                let ay = region.y() as i32 + y;
                let yf = y as f32;
                for x in 0..region.width() as i32 {
                    let ax_px = region.x() as i32 + x;
                    let (c, pal_idx) = if let Some(table) = table {
                        let idx = usize::from(image.get_index(ax_px, ay).expect("atlas sample"));
                        (table.get(idx).expect("validated palette"), Some(idx))
                    } else {
                        (image.get_pixel(ax_px, ay), None)
                    };
                    if c.a == 0 {
                        continue;
                    }
                    let xf = x as f32;
                    let c0 = [
                        layer_base[0] + xf * ax[0] + yf * step_y[0],
                        layer_base[1] + xf * ax[1] + yf * step_y[1],
                        layer_base[2] + xf * ax[2] + yf * step_y[2],
                    ];
                    let c1 = [c0[0] + ax[0], c0[1] + ax[1], c0[2] + ax[2]];
                    let c2 = [c1[0] + step_y[0], c1[1] + step_y[1], c1[2] + step_y[2]];
                    let c3 = [c0[0] + step_y[0], c0[1] + step_y[1], c0[2] + step_y[2]];
                    let rgba = [c.r, c.g, c.b, c.a];
                    let color = if STYLED {
                        material.shade(
                            rgba,
                            material.palette.is_some().then_some(pal_idx).flatten(),
                        )
                    } else {
                        u32::from_le_bytes(rgba)
                    };
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        &fp,
                        [c0, c1, c2, c3],
                        color,
                    );
                }
            }
        }
        return Ok(());
    }
    let image = asset.atlas().read_pixels()?;
    let table = (STYLED && material.palette.is_some())
        .then(|| image.indexed_palette().expect("validated indexed atlas"));
    for i in 0..d.layers().len() {
        let region = d.layers().get(i).expect("validated layer");
        let elevation = grid.elevation(i as u16, spacing);
        if !grid.intersects_band(&slice, [elevation; 2], tile.color.clip) {
            continue;
        }
        for y in 0..region.height() as i32 {
            for x in 0..region.width() as i32 {
                let atlas_x = region.x() as i32 + x;
                let atlas_y = region.y() as i32 + y;
                let (c, index) = if let Some(table) = table {
                    let index =
                        usize::from(image.get_index(atlas_x, atlas_y).expect("atlas sample"));
                    let c = table.get(index).expect("validated palette index");
                    (c, Some(index))
                } else {
                    (image.get_pixel(atlas_x, atlas_y), None)
                };
                if c.a == 0 {
                    continue;
                }
                let rgba = [c.r, c.g, c.b, c.a];
                let color = if STYLED {
                    material.shade(rgba, index)
                } else {
                    u32::from_le_bytes(rgba)
                };
                grid.cell(&slice, tile, [x as u16, y as u16], elevation, 1, color);
            }
        }
    }
    Ok(())
}

fn draw_sparse_with(
    tile: &mut SceneCanvas<'_, '_>,
    slice: &SliceProjection<'_, '_>,
    grid: LayerGrid,
    asset: &PreparedSpriteStack<'_>,
    level: crate::SparseLevel<'_>,
    mut shade: impl FnMut(usize) -> u32,
) {
    let [_, _, layers] = asset.extent();
    let spacing = Fixed::from_ratio(asset.spacing_q8(), 256);
    for i in 0..layers {
        let samples = level.layer(usize::from(i)).expect("validated layer");
        if samples.is_empty() {
            continue;
        }
        let elevation = grid.elevation(i, spacing);
        if !grid.intersects_band(slice, [elevation; 2], tile.color.clip) {
            continue;
        }
        for s in samples {
            let (x, y) = (u16::from(s.x), u16::from(s.y));
            let color = shade(usize::from(s.color));
            grid.cell(slice, tile, [x, y], elevation, level.step(), color);
        }
    }
}

#[inline(never)]
fn draw_sparse_styled(
    tile: &mut SceneCanvas<'_, '_>,
    slice: &SliceProjection<'_, '_>,
    grid: LayerGrid,
    asset: &PreparedSpriteStack<'_>,
    level: crate::SparseLevel<'_>,
    material: Material,
) {
    let palette = asset.palette();
    if palette.len() <= 256 {
        let mut baked = [0u32; 256];
        material.bake_palette(palette, &mut baked);
        draw_sparse_with(tile, slice, grid, asset, level, |index| baked[index]);
    } else {
        draw_sparse_with(tile, slice, grid, asset, level, |index| {
            material.shade(palette[index], Some(index))
        });
    }
}

fn draw_sparse<const STYLED: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    t: &ObjectProjection<'_>,
    asset: &PreparedSpriteStack<'_>,
    scale: Fixed,
    material: Material,
) {
    let slice = SliceProjection::new(t);
    let grid = LayerGrid::prepared(asset);
    let level = crate::raster::sprites::select_level(asset, scale, Fixed::ONE);
    if STYLED {
        draw_sparse_styled(tile, &slice, grid, asset, level, material);
    } else {
        let palette = asset.palette();
        draw_sparse_with(tile, &slice, grid, asset, level, |index| {
            u32::from_le_bytes(palette[index])
        });
    }
}
fn field_uses_f32_path_bounds(
    bounds: [i32; 4],
    t: &ObjectProjection<'_>,
    field: &HeightField,
) -> bool {
    if field.has_coordinate_map() {
        return false;
    }
    let fp = crate::raster::quads::FastProj::from_projection(&t.camera.projection);
    if fp.persp < crate::raster::quads::MIN_WBUF_PERSP {
        return false;
    }
    let upright = t.pitch == (Fixed::ZERO, Fixed::ONE) && t.roll == (Fixed::ZERO, Fixed::ONE);
    let unit_scale = t.scale == [Fixed::ONE; 3];
    if !field.has_finite_local_bounds()
        && t.camera.pitch == (Fixed::ZERO, Fixed::ONE)
        && t.camera.roll == (Fixed::ZERO, Fixed::ONE)
        && upright
        && unit_scale
    {
        return false;
    }
    if !field.has_finite_local_bounds() {
        let g = field.grid();
        let cell = g.cell_size();
        let (sy, cy) = t.yaw;
        let x = t.camera.origin[0] - t.position[0];
        let z = t.camera.origin[2] - t.position[2];
        let mut center = [x * cy - z * sy, x * sy + z * cy];
        if !upright {
            let y = t.camera.origin[1] - t.position[1];
            let (sr, cr) = t.roll;
            let (sp, cp) = t.pitch;
            let right = center[0];
            center = [
                right * cr + y * sr,
                (y * cr - right * sr) * sp + center[1] * cp,
            ];
        }
        let radius = t.camera.radius;
        let scale = [t.scale[0], t.scale[2]];
        let span = |i: usize| {
            let to_cell = |v: Fixed64| {
                ((v * 256).to_int()).div_euclid((Fixed64::from(cell) * 256).to_int()) as i32
            };
            let local_center = Fixed64::from(center[i]) / Fixed64::from(scale[i]);
            let local_radius = Fixed64::from(radius) / Fixed64::from(scale[i]);
            let low = to_cell(local_center - local_radius);
            let high = to_cell(local_center + local_radius);
            (i64::from(high) - i64::from(low) + 1).max(0)
        };
        let [x0, y0, x1, y1] = bounds;
        if span(0).saturating_mul(span(1)) > i64::from(x1 - x0) * i64::from(y1 - y0) {
            return false;
        }
    }
    true
}

fn draw_field(tile: &mut SceneCanvas<'_, '_>, t: &ObjectProjection<'_>, field: &HeightField) {
    draw_field_impl::<false, false>(tile, t, field);
}

fn draw_field_impl<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    t: &ObjectProjection<'_>,
    field: &HeightField,
) {
    let g = field.grid();
    let cell = g.cell_size();
    let (sy, cy) = t.yaw;
    let x = t.camera.origin[0] - t.position[0];
    let z = t.camera.origin[2] - t.position[2];
    let mut center = [x * cy - z * sy, x * sy + z * cy];
    let upright = t.pitch == (Fixed::ZERO, Fixed::ONE) && t.roll == (Fixed::ZERO, Fixed::ONE);
    if !upright {
        let y = t.camera.origin[1] - t.position[1];
        let (sr, cr) = t.roll;
        let (sp, cp) = t.pitch;
        let right = center[0];
        center = [
            right * cr + y * sr,
            (y * cr - right * sr) * sp + center[1] * cp,
        ];
    }
    let radius = t.camera.radius;
    let unit_scale = t.scale == [Fixed::ONE; 3];
    if !field.has_finite_local_bounds()
        && t.camera.pitch == (Fixed::ZERO, Fixed::ONE)
        && t.camera.roll == (Fixed::ZERO, Fixed::ONE)
        && upright
        && unit_scale
    {
        use crate::raster::terrain::{TerrainSurface, TerrainView};
        // Ray sampling increases depth toward negative Z. Scene-space forward points toward positive Z.
        struct FieldPlane<'a>(&'a HeightField);
        impl TerrainSurface for FieldPlane<'_> {
            type Sample = usize;
            fn height_at(&self, [x, z]: [Fixed; 2]) -> Option<(Fixed, usize)> {
                TerrainSurface::height_at(&self.0, [x, -z])
            }
            fn colors(&self, [x, z]: [Fixed; 2], height: Fixed, sample: usize) -> [u32; 2] {
                self.0.colors([x, -z], height, sample)
            }
        }
        let (s, c) = t.camera.yaw;
        TerrainView {
            projection: t.camera.projection,
            origin: [center[0], -center[1]],
            altitude: t.camera.origin[1] - t.position[1],
            yaw: (c * sy - s * cy, c * cy + s * sy),
            heights: field.height_bounds(),
            depth: [-radius, radius],
        }
        .draw_layer(tile, &mut FieldPlane(field));
        return;
    }
    let scale = [t.scale[0], t.scale[2]];
    let span = |i: usize| {
        let to_cell = |v: Fixed64| {
            ((v * 256).to_int()).div_euclid((Fixed64::from(cell) * 256).to_int()) as i32
        };
        let local_center = Fixed64::from(center[i]) / Fixed64::from(scale[i]);
        let local_radius = Fixed64::from(radius) / Fixed64::from(scale[i]);
        let mut low = to_cell(local_center - local_radius);
        let mut high = to_cell(local_center + local_radius);
        if field.has_finite_local_bounds() {
            low = low.max(0);
            high = high.min(i32::from(g.size()[i]) - 1);
        }
        low..=high
    };
    let cols = span(0);
    let rows = span(1);
    if !field.has_finite_local_bounds() {
        let [x, y, r, b] = tile.color.bounds;
        let area = |span: &core::ops::RangeInclusive<i32>| {
            (i64::from(*span.end()) - i64::from(*span.start()) + 1).max(0)
        };
        // A large repeated field has many cells per pixel. Intersect its visible
        // rays instead of projecting every cell in the entire camera range per tile.
        if area(&cols).saturating_mul(area(&rows)) > i64::from(r - x) * i64::from(b - y) {
            draw_field_rays(tile, t, field, [cols, rows]);
            return;
        }
    }
    if !field.has_coordinate_map() {
        let fp = crate::raster::quads::FastProj::from_projection(&t.camera.projection);
        if fp.persp > 0.0 {
            draw_field_fast_f32::<WBUF, RGB565>(tile, t, field, &fp, cols, rows);
            return;
        }
    }
    for row in rows {
        for col in cols.clone() {
            let (x, z) = (cell * col, cell * row);
            let Some(index) = field.address_at(x + cell / 2, z + cell / 2) else {
                continue;
            };
            let y = g.elevation(field.levels()[index]);
            let c = field.color(field.materials()[index]);
            let color = u32::from_le_bytes([c.r, c.g, c.b, c.a]);
            top(t, tile, [x, y, z], cell, cell, color);
            let base = g.elevation(0);
            if y != base {
                for (a, b) in [
                    ([x, z], [x + cell, z]),
                    ([x + cell, z], [x + cell, z + cell]),
                    ([x + cell, z + cell], [x, z + cell]),
                    ([x, z + cell], [x, z]),
                ] {
                    t.quad(
                        tile,
                        [
                            [a[0], base, a[1]],
                            [b[0], base, b[1]],
                            [b[0], y, b[1]],
                            [a[0], y, a[1]],
                        ],
                        color,
                    );
                }
            }
        }
    }
}

#[inline(never)]
fn draw_field_fast_f32<const WBUF: bool, const RGB565: bool>(
    tile: &mut SceneCanvas<'_, '_>,
    t: &ObjectProjection<'_>,
    field: &HeightField,
    fp: &crate::raster::quads::FastProj,
    cols: core::ops::RangeInclusive<i32>,
    rows: core::ops::RangeInclusive<i32>,
) {
    let g = field.grid();
    let [gw_u16, gh_u16] = g.size();
    let gw = i32::from(gw_u16);
    let gh = i32::from(gh_u16);
    let gw_usize = usize::from(gw_u16);
    let repeats = !field.has_finite_local_bounds();
    let levels = field.levels();
    let materials = field.materials();
    let cell_f = g.cell_size().to_f32();
    let base_y = g.elevation(0).to_f32();
    let step_y = (g.elevation(1) - g.elevation(0)).to_f32();

    let (origin, ax, ay, az) = t.camera_basis_f32();
    let step_col = [ax[0] * cell_f, ax[1] * cell_f, ax[2] * cell_f];
    let step_row = [az[0] * cell_f, az[1] * cell_f, az[2] * cell_f];
    let eye_depth = -1.0 / fp.persp;

    let mut mat_rgba = [0u32; 256];
    let mut mat_seen = [false; 256];
    let mut resolve_color = |mat: u8| -> u32 {
        let m = usize::from(mat);
        if mat_seen[m] {
            mat_rgba[m]
        } else {
            let c = field.color(mat);
            let packed = u32::from_le_bytes([c.r, c.g, c.b, c.a]);
            mat_rgba[m] = packed;
            mat_seen[m] = true;
            packed
        }
    };

    let col_start = *cols.start();
    let col_end = *cols.end();
    let row_start = *rows.start();
    let row_end = *rows.end();
    let c_count_i = col_end - col_start + 1;
    let r_count_i = row_end - row_start + 1;
    if r_count_i <= 0 || c_count_i <= 0 {
        return;
    }

    let row_step_dir: i32 = if step_row[1] < 0.0 { -1 } else { 1 };
    let col_step_dir: i32 = if step_col[1] < 0.0 { -1 } else { 1 };
    let r0 = if row_step_dir > 0 { row_start } else { row_end };
    let c0 = if col_step_dir > 0 { col_start } else { col_end };
    let c_count = c_count_i as usize;
    let r_count = r_count_i as usize;

    let lookup_lvl = |col: i32, row: i32| -> u8 {
        let ci = if repeats {
            col.rem_euclid(gw) as usize
        } else if (0..gw).contains(&col) {
            col as usize
        } else {
            return 0;
        };
        let ri = if repeats {
            row.rem_euclid(gh) as usize
        } else if (0..gh).contains(&row) {
            row as usize
        } else {
            return 0;
        };
        levels[ri * gw_usize + ci]
    };

    let n_neg_z = [-az[0], -az[1], -az[2]];
    let n_pos_z = az;
    let n_neg_x = [-ax[0], -ax[1], -ax[2]];
    let n_pos_x = ax;
    let front_facing = |n: [f32; 3], p: [f32; 3]| -> bool {
        n[0] * p[0] + n[1] * (p[1] - eye_depth) + n[2] * p[2] < 0.0
    };

    let corner_at = |col_f: f32, row_f: f32, y_f: f32| -> [f32; 3] {
        [
            origin[0] + col_f * step_col[0] + row_f * step_row[0] + y_f * ay[0],
            origin[1] + col_f * step_col[1] + row_f * step_row[1] + y_f * ay[1],
            origin[2] + col_f * step_col[2] + row_f * step_row[2] + y_f * ay[2],
        ]
    };

    // Fast path: 2D greedy top-rect merging + 1D greedy cliff-wall merging (zero heap alloc!).
    if c_count <= 64 && r_count <= 64 && c_count * r_count <= 2048 {
        let mut col_idx = [u16::MAX; 64];
        let mut row_idx = [u16::MAX; 64];
        for (cs, slot) in col_idx.iter_mut().enumerate().take(c_count) {
            let col = c0 + (cs as i32) * col_step_dir;
            if repeats {
                *slot = col.rem_euclid(gw) as u16;
            } else if (0..gw).contains(&col) {
                *slot = col as u16;
            }
        }
        for (rs, slot) in row_idx.iter_mut().enumerate().take(r_count) {
            let row = r0 + (rs as i32) * row_step_dir;
            if repeats {
                *slot = row.rem_euclid(gh) as u16;
            } else if (0..gh).contains(&row) {
                *slot = row as u16;
            }
        }

        // Phase A: Front-to-back 2D greedy rectangle merging of flat same-(level, material) terraces.
        let mut visited = [0u64; 32];
        let is_vis =
            |vis: &[u64; 32], idx: usize| -> bool { (vis[idx >> 6] & (1u64 << (idx & 63))) != 0 };
        let set_vis = |vis: &mut [u64; 32], idx: usize| {
            vis[idx >> 6] |= 1u64 << (idx & 63);
        };

        for rs in 0..r_count {
            let ri = row_idx[rs];
            if ri == u16::MAX {
                continue;
            }
            let r_base = usize::from(ri) * gw_usize;
            for cs in 0..c_count {
                let bit_idx = rs * c_count + cs;
                if is_vis(&visited, bit_idx) {
                    continue;
                }
                let ci = col_idx[cs];
                if ci == u16::MAX {
                    continue;
                }
                let idx = r_base + usize::from(ci);
                let lvl = levels[idx];
                let mat = materials[idx];

                // Extend width along cs..c_count.
                let mut w = 1usize;
                while cs + w < c_count {
                    let b2 = rs * c_count + (cs + w);
                    if is_vis(&visited, b2) {
                        break;
                    }
                    let ci2 = col_idx[cs + w];
                    if ci2 == u16::MAX {
                        break;
                    }
                    let idx2 = r_base + usize::from(ci2);
                    if levels[idx2] != lvl || materials[idx2] != mat {
                        break;
                    }
                    w += 1;
                }

                // Extend height along rs..r_count while entire w-wide row matches.
                let mut h = 1usize;
                'grow_h: while rs + h < r_count {
                    let ri2 = row_idx[rs + h];
                    if ri2 == u16::MAX {
                        break;
                    }
                    let r_base2 = usize::from(ri2) * gw_usize;
                    let row_bit = (rs + h) * c_count;
                    for dc in 0..w {
                        if is_vis(&visited, row_bit + cs + dc) {
                            break 'grow_h;
                        }
                        let ci2 = col_idx[cs + dc];
                        if ci2 == u16::MAX {
                            break 'grow_h;
                        }
                        let idx2 = r_base2 + usize::from(ci2);
                        if levels[idx2] != lvl || materials[idx2] != mat {
                            break 'grow_h;
                        }
                    }
                    h += 1;
                }

                for dr in 0..h {
                    let row_bit = (rs + dr) * c_count + cs;
                    for dc in 0..w {
                        set_vis(&mut visited, row_bit + dc);
                    }
                }

                let col = c0 + (cs as i32) * col_step_dir;
                let row = r0 + (rs as i32) * row_step_dir;
                let (col_lo, col_hi) = if col_step_dir > 0 {
                    (col as f32, (col + w as i32) as f32)
                } else {
                    ((col - w as i32 + 1) as f32, (col + 1) as f32)
                };
                let (row_lo, row_hi) = if row_step_dir > 0 {
                    (row as f32, (row + h as i32) as f32)
                } else {
                    ((row - h as i32 + 1) as f32, (row + 1) as f32)
                };
                let y_f = base_y + f32::from(lvl) * step_y;
                let t00 = corner_at(col_lo, row_lo, y_f);
                let t10 = corner_at(col_hi, row_lo, y_f);
                let t11 = corner_at(col_hi, row_hi, y_f);
                let t01 = corner_at(col_lo, row_hi, y_f);
                let color = resolve_color(mat);
                crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                    tile,
                    fp,
                    [t00, t10, t11, t01],
                    color,
                );
            }
        }

        // Phase B1: 1D merged horizontal cliff walls (-Z and +Z), backface-culled ONCE per row!
        for (rs, &ri) in row_idx.iter().enumerate().take(r_count) {
            if ri == u16::MAX {
                continue;
            }
            let row = r0 + (rs as i32) * row_step_dir;
            let r_base = usize::from(ri) * gw_usize;
            for (dz, z_edge, normal) in [
                (-1i32, row as f32, n_neg_z),
                (1i32, (row + 1) as f32, n_pos_z),
            ] {
                if !front_facing(normal, corner_at(0.0, z_edge, base_y)) {
                    continue;
                }
                let mut cs = 0usize;
                while cs < c_count {
                    let ci = col_idx[cs];
                    if ci == u16::MAX {
                        cs += 1;
                        continue;
                    }
                    let idx = r_base + usize::from(ci);
                    let lvl = levels[idx];
                    if lvl == 0 {
                        cs += 1;
                        continue;
                    }
                    let col = c0 + (cs as i32) * col_step_dir;
                    let nl = lookup_lvl(col, row + dz);
                    if lvl <= nl {
                        cs += 1;
                        continue;
                    }
                    let mat = materials[idx];
                    let mut run = 1usize;
                    while cs + run < c_count {
                        let ci2 = col_idx[cs + run];
                        if ci2 == u16::MAX {
                            break;
                        }
                        let idx2 = r_base + usize::from(ci2);
                        if levels[idx2] != lvl || materials[idx2] != mat {
                            break;
                        }
                        let col2 = c0 + ((cs + run) as i32) * col_step_dir;
                        if lookup_lvl(col2, row + dz) != nl {
                            break;
                        }
                        run += 1;
                    }
                    let (col_lo, col_hi) = if col_step_dir > 0 {
                        (col as f32, (col + run as i32) as f32)
                    } else {
                        ((col - run as i32 + 1) as f32, (col + 1) as f32)
                    };
                    let y_top = base_y + f32::from(lvl) * step_y;
                    let y_bot = base_y + f32::from(nl) * step_y;
                    let b0 = corner_at(col_lo, z_edge, y_bot);
                    let b1 = corner_at(col_hi, z_edge, y_bot);
                    let t1 = corner_at(col_hi, z_edge, y_top);
                    let t0 = corner_at(col_lo, z_edge, y_top);
                    let color = resolve_color(mat);
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        fp,
                        [b0, b1, t1, t0],
                        color,
                    );
                    cs += run;
                }
            }
        }

        // Phase B2: 1D merged vertical cliff walls (-X and +X), backface-culled ONCE per column!
        for (cs, &ci) in col_idx.iter().enumerate().take(c_count) {
            if ci == u16::MAX {
                continue;
            }
            let col = c0 + (cs as i32) * col_step_dir;
            let ci_u = usize::from(ci);
            for (dx, x_edge, normal) in [
                (-1i32, col as f32, n_neg_x),
                (1i32, (col + 1) as f32, n_pos_x),
            ] {
                if !front_facing(normal, corner_at(x_edge, 0.0, base_y)) {
                    continue;
                }
                let mut rs = 0usize;
                while rs < r_count {
                    let ri = row_idx[rs];
                    if ri == u16::MAX {
                        rs += 1;
                        continue;
                    }
                    let idx = usize::from(ri) * gw_usize + ci_u;
                    let lvl = levels[idx];
                    if lvl == 0 {
                        rs += 1;
                        continue;
                    }
                    let row = r0 + (rs as i32) * row_step_dir;
                    let nl = lookup_lvl(col + dx, row);
                    if lvl <= nl {
                        rs += 1;
                        continue;
                    }
                    let mat = materials[idx];
                    let mut run = 1usize;
                    while rs + run < r_count {
                        let ri2 = row_idx[rs + run];
                        if ri2 == u16::MAX {
                            break;
                        }
                        let idx2 = usize::from(ri2) * gw_usize + ci_u;
                        if levels[idx2] != lvl || materials[idx2] != mat {
                            break;
                        }
                        let row2 = r0 + ((rs + run) as i32) * row_step_dir;
                        if lookup_lvl(col + dx, row2) != nl {
                            break;
                        }
                        run += 1;
                    }
                    let (row_lo, row_hi) = if row_step_dir > 0 {
                        (row as f32, (row + run as i32) as f32)
                    } else {
                        ((row - run as i32 + 1) as f32, (row + 1) as f32)
                    };
                    let y_top = base_y + f32::from(lvl) * step_y;
                    let y_bot = base_y + f32::from(nl) * step_y;
                    let b0 = corner_at(x_edge, row_lo, y_bot);
                    let b1 = corner_at(x_edge, row_hi, y_bot);
                    let t1 = corner_at(x_edge, row_hi, y_top);
                    let t0 = corner_at(x_edge, row_lo, y_top);
                    let color = resolve_color(mat);
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        fp,
                        [b0, b1, t1, t0],
                        color,
                    );
                    rs += run;
                }
            }
        }

        return;
    }

    // Fallback for oversized slices (> 64x64).
    for ri_step in 0..r_count_i {
        let row = r0 + ri_step * row_step_dir;
        let r_idx = if repeats {
            row.rem_euclid(gh) as usize
        } else if (0..gh).contains(&row) {
            row as usize
        } else {
            continue;
        };
        let row_f = row as f32;
        let row_base_idx = r_idx * gw_usize;
        for ci_step in 0..c_count_i {
            let col = c0 + ci_step * col_step_dir;
            let c_idx = if repeats {
                col.rem_euclid(gw) as usize
            } else if (0..gw).contains(&col) {
                col as usize
            } else {
                continue;
            };
            let idx = row_base_idx + c_idx;
            let lvl = levels[idx];
            let col_f = col as f32;
            let y_f = base_y + f32::from(lvl) * step_y;
            let t00 = corner_at(col_f, row_f, y_f);
            let t10 = corner_at(col_f + 1.0, row_f, y_f);
            let t11 = corner_at(col_f + 1.0, row_f + 1.0, y_f);
            let t01 = corner_at(col_f, row_f + 1.0, y_f);
            let color = resolve_color(materials[idx]);
            crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                tile,
                fp,
                [t00, t10, t11, t01],
                color,
            );
            if lvl > 0 {
                let nl = lookup_lvl(col, row - 1);
                if lvl > nl && front_facing(n_neg_z, t00) {
                    let y_b = base_y + f32::from(nl) * step_y;
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        fp,
                        [
                            corner_at(col_f, row_f, y_b),
                            corner_at(col_f + 1.0, row_f, y_b),
                            t10,
                            t00,
                        ],
                        color,
                    );
                }
                let nl = lookup_lvl(col + 1, row);
                if lvl > nl && front_facing(n_pos_x, t10) {
                    let y_b = base_y + f32::from(nl) * step_y;
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        fp,
                        [
                            corner_at(col_f + 1.0, row_f, y_b),
                            corner_at(col_f + 1.0, row_f + 1.0, y_b),
                            t11,
                            t10,
                        ],
                        color,
                    );
                }
                let nl = lookup_lvl(col, row + 1);
                if lvl > nl && front_facing(n_pos_z, t11) {
                    let y_b = base_y + f32::from(nl) * step_y;
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        fp,
                        [
                            corner_at(col_f + 1.0, row_f + 1.0, y_b),
                            corner_at(col_f, row_f + 1.0, y_b),
                            t01,
                            t11,
                        ],
                        color,
                    );
                }
                let nl = lookup_lvl(col - 1, row);
                if lvl > nl && front_facing(n_neg_x, t01) {
                    let y_b = base_y + f32::from(nl) * step_y;
                    crate::raster::quads::draw_quad_f32::<WBUF, RGB565>(
                        tile,
                        fp,
                        [
                            corner_at(col_f, row_f + 1.0, y_b),
                            corner_at(col_f, row_f, y_b),
                            t00,
                            t01,
                        ],
                        color,
                    );
                }
            }
        }
    }
}

fn draw_field_rays(
    tile: &mut SceneCanvas<'_, '_>,
    t: &ObjectProjection<'_>,
    field: &HeightField,
    cells: [core::ops::RangeInclusive<i32>; 2],
) {
    let grid = field.grid();
    let cell = Fixed64::from(grid.cell_size());
    let rays = t.field_rays();
    let [xs, zs] = cells.map(|r| {
        [
            cell * i64::from(*r.start()),
            cell * (i64::from(*r.end()) + 1),
        ]
    });
    let bounds = [xs, field.height_bounds().map(Fixed64::from), zs];
    let [l, top, r, bottom] = tile.color.clip;
    for y in top..bottom {
        for x in l..r {
            let (origin, direction) = rays.through(x, y);
            let depth = [
                rays.depth[0],
                rays.depth[1].min(tile.depth[tile.color.index(x, y)].into()),
            ];
            let Some((z, i)) = field_hit(field, cell, bounds, origin, direction, depth) else {
                continue;
            };
            let c = field.color(field.materials()[i]);
            tile.write_visible(x, y, z, u32::from_le_bytes([c.r, c.g, c.b, c.a]));
        }
    }
}

/// Traverse the columns in front-to-back order. Each cell has a top and four
/// walls down to the grid base. Its underside is open.
fn field_hit(
    field: &HeightField,
    cell: Fixed64,
    bounds: [[Fixed64; 2]; 3],
    origin: [Fixed64; 3],
    direction: [Fixed64; 3],
    [mut near, mut far]: [Fixed64; 2],
) -> Option<(Fixed, usize)> {
    let mut wall_at_entry = false;
    for i in 0..3 {
        let d = direction[i];
        let [low, high] = bounds[i];
        if d.is_zero() {
            if origin[i] < low || origin[i] > high {
                return None;
            }
            continue;
        }
        let a = (low - origin[i]) / d;
        let b = (high - origin[i]) / d;
        let entry = a.min(b);
        if entry > near {
            near = entry;
            wall_at_entry = i != 1;
        } else if entry == near && i != 1 {
            wall_at_entry = true;
        }
        far = far.min(a.max(b));
        if near > far {
            return None;
        }
    }
    // At a boundary the entering cell depends on the direction of travel.
    let mut cells = [0_i64; 2];
    let mut steps = [0_i64; 2];
    let mut next = [far; 2];
    for (j, i) in [0, 2].into_iter().enumerate() {
        let d = direction[i];
        let v = origin[i] + near.mul_wide(d);
        let mut index = (v / cell).to_int();
        let edge = cell * index;
        if edge > v || (d.is_negative() && edge == v) {
            index -= 1;
        }
        let lo = (bounds[i][0] / cell).to_int();
        let hi = (bounds[i][1] / cell).to_int() - 1;
        cells[j] = index.clamp(lo, hi);
        if !d.is_zero() {
            steps[j] = if d.is_positive() { 1 } else { -1 };
            let edge = cells[j] + i64::from(d.is_positive());
            next[j] = ((cell * edge - origin[i]) / d).max(near);
        }
    }
    let base = bounds[1][0];
    let mut at = near;
    loop {
        let end = far.min(next[0].min(next[1]));
        let sample = |j: usize| (cell * cells[j] + cell / 2).to_fixed();
        if let Some(i) = field.address_at(sample(0), sample(1)) {
            let height = Fixed64::from(field.grid().elevation(field.levels()[i]));
            let y = origin[1] + at.mul_wide(direction[1]);
            if wall_at_entry && y >= base && y <= height && height > base {
                return Some((at.to_fixed(), i));
            }
            if !direction[1].is_zero() {
                let top = (height - origin[1]) / direction[1];
                if (at..=end).contains(&top) {
                    return Some((top.to_fixed(), i));
                }
            }
            let crosses_wall =
                (steps[0] != 0 && end == next[0]) || (steps[1] != 0 && end == next[1]);
            if crosses_wall && height > base {
                let y = origin[1] + end.mul_wide(direction[1]);
                if y >= base && y <= height {
                    return Some((end.to_fixed(), i));
                }
            }
        }
        if end >= far {
            return None;
        }
        for j in 0..2 {
            if next[j] == end {
                cells[j] += steps[j];
                let i = j * 2;
                let edge = cells[j] + i64::from(steps[j] > 0);
                next[j] = ((cell * edge - origin[i]) / direction[i]).max(end);
            }
        }
        at = end;
        wall_at_entry = true;
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/viewport/draw/objects.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/unit/viewport/draw/objects/workspace.rs"]
mod workspace_tests;
