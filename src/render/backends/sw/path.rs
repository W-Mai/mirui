use super::SwRenderer;
use crate::render::canvas::Paint;
use crate::render::paint::{GradientPaint, ProjectiveGradientPaint};
use crate::render::path::{self, Path, PathCmd};
use crate::render::raster::{self, FillRule};
use crate::render::renderer::{ProjectiveDrawError, RenderError, RenderFeature};
use crate::types::{Color, Fixed, Point, Rect, Transform, Transform3D};

fn stroke_cull_margin_bits(
    commands: &[PathCmd],
    phys_width: Fixed,
    cap: crate::render::raster::LineCap,
    miter_limit: Fixed,
) -> Option<i64> {
    use crate::render::raster::LineCap;

    let width_bits = i64::from(phys_width.to_bits());
    let half_bits = (width_bits + 1) >> 1;
    let pad_bits = i64::from(Fixed::from_int(2).to_bits());
    let single_segment = commands.len() == 2 && matches!(commands[1], PathCmd::LineTo(_));
    let extent_bits = if single_segment {
        if cap == LineCap::Square {
            width_bits
        } else {
            half_bits
        }
    } else {
        // Interior flattened curve joins always use miter joins, and round inner
        // joins clamp to `half * miter_limit.max(2)`, so one conservative bound
        // covers every cap, join, and dash variant.
        let limit_bits = i64::from(miter_limit.max(Fixed::from_int(2)).to_bits());
        let miter_bits = ((half_bits.checked_mul(limit_bits)?) + 255) >> 8;
        miter_bits.max(width_bits)
    };
    extent_bits.checked_add(pad_bits)
}

fn inflated_bbox_intersects(raw_bbox: Rect, margin_bits: i64, clip: Rect) -> bool {
    let ax0 = i64::from(raw_bbox.x.to_bits()) - margin_bits;
    let ay0 = i64::from(raw_bbox.y.to_bits()) - margin_bits;
    let ax1 = i64::from(raw_bbox.x.to_bits()) + i64::from(raw_bbox.w.to_bits()) + margin_bits;
    let ay1 = i64::from(raw_bbox.y.to_bits()) + i64::from(raw_bbox.h.to_bits()) + margin_bits;
    let bx0 = i64::from(clip.x.to_bits());
    let by0 = i64::from(clip.y.to_bits());
    let bx1 = bx0 + i64::from(clip.w.to_bits());
    let by1 = by0 + i64::from(clip.h.to_bits());
    ax0.max(bx0) < ax1.min(bx1) && ay0.max(by0) < ay1.min(by1)
}

fn stroked_paint_bbox(outline: &Path, physical: &Transform) -> Option<Rect> {
    let inverse = physical.inverse()?;
    path::bbox_of_cmds_transformed(&outline.cmds, Some(&inverse))
}

fn segment_bounds(segments: &[raster::LineSeg]) -> Option<Rect> {
    let first = segments.first()?;
    let mut min_x = first.p1.x.min(first.p2.x);
    let mut min_y = first.p1.y.min(first.p2.y);
    let mut max_x = first.p1.x.max(first.p2.x);
    let mut max_y = first.p1.y.max(first.p2.y);
    for segment in &segments[1..] {
        min_x = min_x.min(segment.p1.x).min(segment.p2.x);
        min_y = min_y.min(segment.p1.y).min(segment.p2.y);
        max_x = max_x.max(segment.p1.x).max(segment.p2.x);
        max_y = max_y.max(segment.p1.y).max(segment.p2.y);
    }
    Some(Rect {
        x: min_x,
        y: min_y,
        w: max_x - min_x,
        h: max_y - min_y,
    })
}

pub(super) fn validate_gradient(paint: &Paint, draw: Transform, bbox: Rect) -> bool {
    GradientPaint::new(paint, draw, bbox).is_some()
}

struct ProjectivePathSpec<'a> {
    geometry: &'a Transform3D,
    paint_projection: Transform3D,
    paint_bbox: Rect,
    clip: Rect,
    paint: &'a Paint,
    opacity: u8,
    fill_rule: FillRule,
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/path/clip_tests.rs"]
mod clip_tests;

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/path/linear_transform_tests.rs"]
mod linear_transform_tests;

impl SwRenderer<'_> {
    pub(super) fn push_clip_inner(
        &mut self,
        path: &Path,
        phys_tf: &Transform,
        fill_rule: FillRule,
    ) {
        let w = self.target.width as usize;
        let h = self.target.height as usize;
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let screen = self.global_target_rect();
        let (path_scratch, clip_scratch) = self.scratch.path_and_clip_mut();
        let needed = w * h;
        let reserve_cap = clip_scratch.clip_mask_reserve_hint.max(needed);
        if clip_scratch.clip_mask_buf.capacity() < needed {
            if let Some(index) = clip_scratch
                .clip_recycled
                .iter()
                .position(|mask| mask.alpha.capacity() >= needed)
            {
                let mut mask = clip_scratch.clip_recycled.swap_remove(index);
                core::mem::swap(&mut clip_scratch.clip_mask_buf, &mut mask.alpha);
                if mask.alpha.capacity() > 0 {
                    clip_scratch.clip_recycled.push(mask);
                }
            } else if reserve_cap > needed {
                clip_scratch.clip_mask_buf.reserve(reserve_cap);
            }
        }
        clip_scratch.clip_mask_buf.clear();
        clip_scratch.clip_mask_buf.resize(needed, 0);

        if let Some(bbox) = path::bbox_of_cmds_transformed(&path.cmds, Some(phys_tf))
            && let Some(draw_area) = bbox.intersect(&screen)
        {
            raster::flatten_into(&path.cmds, Some(phys_tf), &mut path_scratch.flatten_buf);
            if !path_scratch.flatten_buf.is_empty() {
                let (px_x0, px_y0, px_x1, py_y1) = draw_area.pixel_bounds();
                let segs = &path_scratch.flatten_buf;
                let acc = &mut path_scratch.scanline_acc;
                let crossings = &mut path_scratch.scanline_crossings;
                let edges = &mut path_scratch.scanline_edges;
                let mask = &mut clip_scratch.clip_mask_buf;
                raster::scanline_fill_aet(
                    segs,
                    px_x0,
                    px_y0,
                    px_x1,
                    py_y1,
                    fill_rule,
                    acc,
                    crossings,
                    edges,
                    |px, py, cov| {
                        let idx = (py - oy) as usize * w + (px - ox) as usize;
                        mask[idx] = cov.map01(255).to_int() as u8;
                    },
                );
            }
        }

        if let Some(prev) = clip_scratch.clip_stack.last() {
            for (dst, prev) in clip_scratch.clip_mask_buf.iter_mut().zip(prev.alpha.iter()) {
                *dst = (*dst).min(*prev);
            }
        }

        let alpha = core::mem::take(&mut clip_scratch.clip_mask_buf);
        clip_scratch.clip_stack.push(super::ClipMask { alpha });
    }

    pub(super) fn push_clip_projective(
        &mut self,
        path: &Path,
        physical: &Transform3D,
        fill_rule: FillRule,
    ) -> Result<(), ProjectiveDrawError> {
        let w = self.target.width as usize;
        let h = self.target.height as usize;
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let screen = self.global_target_rect();
        let (path_scratch, clip_scratch) = self.scratch.path_and_clip_mut();
        let needed = w * h;
        let reserve_cap = clip_scratch.clip_mask_reserve_hint.max(needed);
        if clip_scratch.clip_mask_buf.capacity() < needed {
            if let Some(index) = clip_scratch
                .clip_recycled
                .iter()
                .position(|mask| mask.alpha.capacity() >= needed)
            {
                let mut mask = clip_scratch.clip_recycled.swap_remove(index);
                core::mem::swap(&mut clip_scratch.clip_mask_buf, &mut mask.alpha);
                if mask.alpha.capacity() > 0 {
                    clip_scratch.clip_recycled.push(mask);
                }
            } else if reserve_cap > needed {
                clip_scratch.clip_mask_buf.reserve(reserve_cap);
            }
        }
        clip_scratch.clip_mask_buf.clear();
        clip_scratch.clip_mask_buf.resize(needed, 0);
        raster::flatten_projective_into(&path.cmds, physical, &mut path_scratch.flatten_buf)
            .map_err(|()| ProjectiveDrawError::InvalidProjection)?;
        if let Some(bounds) = segment_bounds(&path_scratch.flatten_buf) {
            if let Some(draw_area) = bounds.inflate(Fixed::ONE).intersect(&screen) {
                let (px_x0, px_y0, px_x1, py_y1) = draw_area.pixel_bounds();
                let segments = &path_scratch.flatten_buf;
                let acc = &mut path_scratch.scanline_acc;
                let crossings = &mut path_scratch.scanline_crossings;
                let edges = &mut path_scratch.scanline_edges;
                let mask = &mut clip_scratch.clip_mask_buf;
                raster::scanline_fill_aet(
                    segments,
                    px_x0,
                    px_y0,
                    px_x1,
                    py_y1,
                    fill_rule,
                    acc,
                    crossings,
                    edges,
                    |px, py, coverage| {
                        mask[(py - oy) as usize * w + (px - ox) as usize] =
                            coverage.map01(255).to_int() as u8;
                    },
                );
            }
        }
        if let Some(previous) = clip_scratch.clip_stack.last() {
            for (next, previous) in clip_scratch
                .clip_mask_buf
                .iter_mut()
                .zip(previous.alpha.iter())
            {
                *next = (*next).min(*previous);
            }
        }
        let alpha = core::mem::take(&mut clip_scratch.clip_mask_buf);
        clip_scratch.clip_stack.push(super::ClipMask { alpha });
        Ok(())
    }

    pub(super) fn fill_path_projective(
        &mut self,
        path: &Path,
        physical: &Transform3D,
        clip: Rect,
        paint: &Paint,
        opa: u8,
        fill_rule: FillRule,
    ) -> Result<(), ProjectiveDrawError> {
        self.fill_commands_projective(
            path.commands(),
            ProjectivePathSpec {
                geometry: physical,
                paint_projection: *physical,
                paint_bbox: path.bbox().unwrap_or(Rect::ZERO),
                clip,
                paint,
                opacity: opa,
                fill_rule,
            },
        )
    }

    fn fill_commands_projective(
        &mut self,
        commands: &[PathCmd],
        spec: ProjectivePathSpec<'_>,
    ) -> Result<(), ProjectiveDrawError> {
        if spec.opacity == 0 {
            return Ok(());
        }
        let gradient = match spec.paint {
            Paint::LinearGradient(_) | Paint::RadialGradient(_) => Some(
                ProjectiveGradientPaint::new(spec.paint, spec.paint_projection, spec.paint_bbox)
                    .ok_or(ProjectiveDrawError::InvalidProjection)?,
            ),
            Paint::Color(_) => None,
        };
        let solid_color = match spec.paint {
            Paint::Color(color) => *color,
            _ => Color::rgba(255, 255, 255, 255),
        };
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let screen = self.global_target_rect();
        let (path_scratch, clip_mask) = self.scratch.path_mut_and_clip_mask();
        raster::flatten_projective_into(commands, spec.geometry, &mut path_scratch.flatten_buf)
            .map_err(|()| ProjectiveDrawError::InvalidProjection)?;
        let Some(bounds) = segment_bounds(&path_scratch.flatten_buf) else {
            return Ok(());
        };
        let Some(draw_area) = bounds
            .inflate(Fixed::ONE)
            .intersect(&spec.clip)
            .and_then(|bounds| bounds.intersect(&screen))
        else {
            return Ok(());
        };
        let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
        let opacity =
            Fixed::from_int(spec.opacity as i32).map_range((0, 255), (Fixed::ZERO, Fixed::ONE));
        let segments = &path_scratch.flatten_buf;
        let target_width = self.target.width as usize;
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return Ok(());
        };
        let format = target.format();
        let target_stride = target.stride();
        let pixel_size = format.bytes_per_pixel();
        let alpha_mode = target.alpha_mode();
        let target_bytes = target.bytes_mut();
        let acc = &mut path_scratch.scanline_acc;
        let crossings = &mut path_scratch.scanline_crossings;
        let edges = &mut path_scratch.scanline_edges;
        raster::scanline_fill_aet(
            segments,
            px_x0,
            px_y0,
            px_x1,
            px_y1,
            spec.fill_rule,
            acc,
            crossings,
            edges,
            |px, py, coverage| {
                let coverage = (coverage * opacity).map01(255).to_int() as u8;
                let local_x = (px - ox) as usize;
                let local_y = (py - oy) as usize;
                let clip_alpha = clip_mask
                    .map(|mask| mask[local_y * target_width + local_x])
                    .unwrap_or(255);
                let color = gradient
                    .as_ref()
                    .map(|gradient| gradient.sample(px, py))
                    .unwrap_or(solid_color);
                let final_alpha =
                    ((u32::from(coverage) * u32::from(clip_alpha) * u32::from(color.a) + 32_512)
                        / 65_025) as u8;
                if final_alpha != 0 {
                    format.blend_pixel(
                        target_bytes,
                        local_y * target_stride + local_x * pixel_size,
                        &color,
                        final_alpha,
                        alpha_mode,
                    );
                }
            },
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_commands_projective(
        &mut self,
        commands: &[PathCmd],
        geometry_transform: &Transform,
        physical_projective: &Transform3D,
        clip: Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: crate::render::raster::LineCap,
        join: crate::render::raster::LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) -> Result<(), ProjectiveDrawError> {
        if opa == 0 || width <= Fixed::ZERO {
            return Ok(());
        }
        {
            let path_scratch = self.scratch.path_mut();
            raster::offset_polygon_into(
                commands,
                Some(geometry_transform),
                width,
                cap,
                join,
                miter_limit,
                if dash.is_empty() { None } else { Some(dash) },
                &mut path_scratch.stroke_outline,
                &mut path_scratch.flatten_buf,
                &mut path_scratch.subpath_scratch,
                &mut path_scratch.semantic_joins,
                &mut path_scratch.stroke_normals,
                &mut path_scratch.stroke_rail,
                &mut path_scratch.stroke_left_rail,
                &mut path_scratch.stroke_arc,
                &mut path_scratch.dash_segments,
                &mut path_scratch.dash_scratch,
                &mut path_scratch.dashed_semantic_joins,
            );
        }
        let outline = core::mem::take(&mut self.scratch.path_mut().stroke_outline);
        let paint_bbox = if !matches!(paint, Paint::Color(_)) {
            stroked_paint_bbox(&outline, geometry_transform).unwrap_or(Rect::ZERO)
        } else {
            Rect::ZERO
        };
        let paint_projection =
            physical_projective.compose(&Transform3D::from_affine(*geometry_transform));
        let result = self.fill_commands_projective(
            outline.commands(),
            ProjectivePathSpec {
                geometry: physical_projective,
                paint_projection,
                paint_bbox,
                clip,
                paint,
                opacity: opa,
                fill_rule: FillRule::NonZero,
            },
        );
        self.scratch.path_mut().stroke_outline = outline;
        result
    }

    fn fill_flattened_solid(
        &mut self,
        draw_area: Rect,
        solid_color: Color,
        opa: u8,
        fill_rule: FillRule,
    ) {
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
        let combined_alpha = super::solid_alpha(opa, solid_color.a);
        let target_w = self.target.width as usize;
        let path_aa = self.rasterizer.quality().path_aa;
        let (path_scratch, clip_mask) = self.scratch.path_mut_and_clip_mask();
        let segs = &path_scratch.flatten_buf;
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        let format = target.format();
        let target_stride = target.stride();
        let pixel_size = format.bytes_per_pixel();
        let alpha_mode = target.alpha_mode();
        let target_bytes = target.bytes_mut();
        let acc = &mut path_scratch.scanline_acc;
        let crossings = &mut path_scratch.scanline_crossings;
        let edges = &mut path_scratch.scanline_edges;
        if format.can_batch_solid(alpha_mode) && clip_mask.is_none() {
            if !path_aa {
                let alpha = combined_alpha.map01(255).to_int() as u8;
                let fast_565 = self.rasterizer.quality().fast_blend_565
                    && alpha_mode == crate::render::texture::AlphaMode::Opaque
                    && matches!(
                        format,
                        crate::render::texture::ColorFormat::RGB565
                            | crate::render::texture::ColorFormat::RGB565Swapped
                    );
                let swapped = format == crate::render::texture::ColorFormat::RGB565Swapped;
                raster::scanline_fill_spans_aet_hard(
                    segs,
                    px_x0,
                    px_y0,
                    px_x1,
                    px_y1,
                    fill_rule,
                    crossings,
                    edges,
                    |sx0, sx1, py| {
                        let local_y = (py - oy) as usize;
                        let begin = local_y * target_stride + (sx0 - ox) as usize * pixel_size;
                        let end = local_y * target_stride + (sx1 - ox) as usize * pixel_size;
                        if fast_565 {
                            crate::render::texture::pixels::blend_565_span_fast(
                                &mut target_bytes[begin..end],
                                &solid_color,
                                alpha,
                                swapped,
                            );
                        } else {
                            format.blend_solid_span(
                                &mut target_bytes[begin..end],
                                &solid_color,
                                alpha,
                                alpha_mode,
                            );
                        }
                    },
                );
                return;
            }
            raster::scanline_fill_rows_aet(
                segs,
                px_x0,
                px_y0,
                px_x1,
                px_y1,
                fill_rule,
                acc,
                crossings,
                edges,
                |x, py, differences| {
                    let begin = (py - oy) as usize * target_stride + (x - ox) as usize * pixel_size;
                    let end = begin + differences.len() * pixel_size;
                    let target_row = &mut target_bytes[begin..end];
                    raster::coverage_spans(differences, |start, end, cov| {
                        let alpha = (cov * combined_alpha).map01(255).to_int() as u8;
                        format.blend_solid_span(
                            &mut target_row[start * pixel_size..end * pixel_size],
                            &solid_color,
                            alpha,
                            alpha_mode,
                        );
                    });
                },
            );
            return;
        }
        raster::scanline_fill_aet(
            segs,
            px_x0,
            px_y0,
            px_x1,
            px_y1,
            fill_rule,
            acc,
            crossings,
            edges,
            |px, py, cov| {
                let base_alpha = (cov * combined_alpha).map01(255).to_int() as u8;
                let local_x = (px - ox) as usize;
                let local_y = (py - oy) as usize;
                let clip_alpha = clip_mask
                    .map(|m| m[local_y * target_w + local_x])
                    .unwrap_or(255);
                let final_alpha = ((base_alpha as u16 * clip_alpha as u16 + 127) / 255) as u8;
                if final_alpha > 0 {
                    format.blend_pixel(
                        target_bytes,
                        local_y * target_stride + local_x * pixel_size,
                        &solid_color,
                        final_alpha,
                        alpha_mode,
                    );
                }
            },
        );
    }

    pub(super) fn fill_flattened_gradient(
        &mut self,
        paint: &Paint,
        paint_tf: Transform,
        paint_bbox: Rect,
        draw_area: Rect,
        opa: u8,
        fill_rule: FillRule,
    ) {
        let Some(mut gradient) = GradientPaint::new(paint, paint_tf, paint_bbox) else {
            return;
        };
        let (ox, oy) = (
            i32::from(self.target_origin.0),
            i32::from(self.target_origin.1),
        );
        let (px_x0, px_y0, px_x1, px_y1) = draw_area.pixel_bounds();
        let combined_alpha = super::solid_alpha(opa, 255);
        let target_w = self.target.width as usize;
        let path_aa = self.rasterizer.quality().path_aa;
        let (path_scratch, clip_mask) = self.scratch.path_mut_and_clip_mask();
        let segs = &path_scratch.flatten_buf;
        let Some(mut target) =
            super::write_pixels(&mut self.target, &mut self.failure, &mut self.blitter_state)
        else {
            return;
        };
        let format = target.format();
        let target_stride = target.stride();
        let pixel_size = format.bytes_per_pixel();
        let alpha_mode = target.alpha_mode();
        let target_bytes = target.bytes_mut();
        let acc = &mut path_scratch.scanline_acc;
        let crossings = &mut path_scratch.scanline_crossings;
        let edges = &mut path_scratch.scanline_edges;
        if format.can_batch_solid(alpha_mode) && clip_mask.is_none() && gradient.has_constant_rows()
        {
            if !path_aa {
                let base_alpha = combined_alpha.map01(255).to_int() as u8;
                raster::scanline_fill_spans_aet_hard(
                    segs,
                    px_x0,
                    px_y0,
                    px_x1,
                    px_y1,
                    fill_rule,
                    crossings,
                    edges,
                    |sx0, sx1, py| {
                        let color = gradient.sample(sx0, py);
                        let alpha =
                            ((u16::from(base_alpha) * u16::from(color.a) + 127) / 255) as u8;
                        let local_y = (py - oy) as usize;
                        let begin = local_y * target_stride + (sx0 - ox) as usize * pixel_size;
                        let end = local_y * target_stride + (sx1 - ox) as usize * pixel_size;
                        format.blend_solid_span(
                            &mut target_bytes[begin..end],
                            &color,
                            alpha,
                            alpha_mode,
                        );
                    },
                );
                return;
            }
            raster::scanline_fill_rows_aet(
                segs,
                px_x0,
                px_y0,
                px_x1,
                px_y1,
                fill_rule,
                acc,
                crossings,
                edges,
                |x, py, differences| {
                    let begin = (py - oy) as usize * target_stride + (x - ox) as usize * pixel_size;
                    let end = begin + differences.len() * pixel_size;
                    let target_row = &mut target_bytes[begin..end];
                    let color = gradient.sample(x, py);
                    raster::coverage_spans(differences, |start, end, cov| {
                        let base_alpha = (cov * combined_alpha).map01(255).to_int() as u8;
                        let alpha =
                            ((u16::from(base_alpha) * u16::from(color.a) + 127) / 255) as u8;
                        format.blend_solid_span(
                            &mut target_row[start * pixel_size..end * pixel_size],
                            &color,
                            alpha,
                            alpha_mode,
                        );
                    });
                },
            );
            return;
        }
        raster::scanline_fill_aet(
            segs,
            px_x0,
            px_y0,
            px_x1,
            px_y1,
            fill_rule,
            acc,
            crossings,
            edges,
            |px, py, cov| {
                let base_alpha = (cov * combined_alpha).map01(255).to_int() as u8;
                let local_x = (px - ox) as usize;
                let local_y = (py - oy) as usize;
                let clip_alpha = clip_mask
                    .map(|m| m[local_y * target_w + local_x])
                    .unwrap_or(255);
                let final_alpha = ((base_alpha as u16 * clip_alpha as u16 + 127) / 255) as u8;
                if final_alpha > 0 {
                    let c = gradient.sample(px, py);
                    let paint_alpha = ((u16::from(final_alpha) * u16::from(c.a) + 127) / 255) as u8;
                    if paint_alpha != 0 {
                        format.blend_pixel(
                            target_bytes,
                            local_y * target_stride + local_x * pixel_size,
                            &c,
                            paint_alpha,
                            alpha_mode,
                        );
                    }
                }
            },
        );
    }

    pub(super) fn fill_path_transformed(
        &mut self,
        path: &Path,
        phys_clip: Rect,
        phys_tf: &Transform,
        paint: &Paint,
        opa: u8,
        fill_rule: FillRule,
    ) {
        self.fill_commands_transformed(&path.cmds, phys_clip, phys_tf, paint, opa, fill_rule);
    }

    pub(super) fn fill_commands_transformed(
        &mut self,
        cmds: &[PathCmd],
        phys_clip: Rect,
        phys_tf: &Transform,
        paint: &Paint,
        opa: u8,
        fill_rule: FillRule,
    ) {
        let is_gradient = matches!(paint, Paint::LinearGradient(_) | Paint::RadialGradient(_));
        if is_gradient && self.rasterizer.gradient.is_none() {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::GradientPaint));
            return;
        }
        if opa == 0 {
            return;
        }
        let screen = self.global_target_rect();
        let Some(visible_clip) = phys_clip.intersect(&screen) else {
            return;
        };
        // Cull against clip and active band before flattening Bezier segments.
        // PathCmd bbox keeps the AA edge pixels at curve extrema that a tight
        // LineSeg hull would clip.
        let Some(bbox) = path::bbox_of_cmds_transformed(cmds, Some(phys_tf)) else {
            return;
        };
        let Some(draw_area) = bbox.intersect(&visible_clip) else {
            return;
        };
        let paint_bbox = if is_gradient {
            let Some(bbox) = path::bbox_of_cmds(cmds) else {
                return;
            };
            bbox
        } else {
            Rect::ZERO
        };
        let path_scratch = self.scratch.path_mut();
        raster::flatten_into(cmds, Some(phys_tf), &mut path_scratch.flatten_buf);
        if path_scratch.flatten_buf.is_empty() {
            return;
        }
        match paint {
            Paint::Color(color) => self.fill_flattened_solid(draw_area, *color, opa, fill_rule),
            Paint::LinearGradient(_) | Paint::RadialGradient(_) => {
                if let Some(grad) = self.rasterizer.gradient {
                    (grad.fill_flattened)(
                        self, paint, *phys_tf, paint_bbox, draw_area, opa, fill_rule,
                    );
                }
            }
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_commands_inner(
        &mut self,
        commands: &[PathCmd],
        clip: &Rect,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: crate::render::raster::LineCap,
        join: crate::render::raster::LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        self.stroke_commands_transformed(
            commands,
            self.global_target_clip(*clip),
            &self.viewport.as_transform(),
            width,
            paint,
            opa,
            cap,
            join,
            miter_limit,
            dash,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_commands_transformed(
        &mut self,
        commands: &[PathCmd],
        phys_clip: Rect,
        phys_tf: &Transform,
        width: Fixed,
        paint: &Paint,
        opa: u8,
        cap: crate::render::raster::LineCap,
        join: crate::render::raster::LineJoin,
        miter_limit: Fixed,
        dash: &[Fixed],
    ) {
        if matches!(paint, Paint::LinearGradient(_) | Paint::RadialGradient(_))
            && self.rasterizer.gradient.is_none()
        {
            self.failure
                .get_or_insert(RenderError::Unsupported(RenderFeature::GradientPaint));
            return;
        }
        if opa == 0 || width <= Fixed::ZERO {
            return;
        }
        let screen = self.global_target_rect();
        let Some(visible_clip) = phys_clip.intersect(&screen) else {
            return;
        };
        let phys_width = width * self.viewport.scale();
        if matches!(commands.first(), Some(PathCmd::MoveTo(_)))
            && let Some(margin_bits) =
                stroke_cull_margin_bits(commands, phys_width, cap, miter_limit)
        {
            let Some(raw_bbox) = path::bbox_of_cmds_transformed(commands, Some(phys_tf)) else {
                return;
            };
            if !inflated_bbox_intersects(raw_bbox, margin_bits, visible_clip) {
                return;
            }
        }
        {
            let path_scratch = self.scratch.path_mut();
            raster::offset_polygon_into(
                commands,
                Some(phys_tf),
                phys_width,
                cap,
                join,
                miter_limit,
                if dash.is_empty() { None } else { Some(dash) },
                &mut path_scratch.stroke_outline,
                &mut path_scratch.flatten_buf,
                &mut path_scratch.subpath_scratch,
                &mut path_scratch.semantic_joins,
                &mut path_scratch.stroke_normals,
                &mut path_scratch.stroke_rail,
                &mut path_scratch.stroke_left_rail,
                &mut path_scratch.stroke_arc,
                &mut path_scratch.dash_segments,
                &mut path_scratch.dash_scratch,
                &mut path_scratch.dashed_semantic_joins,
            );
        }
        let outline_cmds = core::mem::take(&mut self.scratch.path_mut().stroke_outline);
        let paint_bbox = if !matches!(paint, Paint::Color(_)) {
            stroked_paint_bbox(&outline_cmds, phys_tf).unwrap_or(Rect::new(0, 0, 0, 0))
        } else {
            Rect::new(0, 0, 0, 0)
        };
        self.fill_physical_path(&outline_cmds, &phys_clip, paint, opa, phys_tf, paint_bbox);
        self.scratch.path_mut().stroke_outline = outline_cmds;
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_border_transformed(
        &mut self,
        area: &Rect,
        color: &Color,
        width: Fixed,
        radius: Fixed,
        opa: u8,
        phys_clip: Rect,
        phys_tf: &Transform,
    ) {
        if let Some(ring) = crate::render::path::inward_border_ring_commands(*area, width, radius) {
            let paint = Paint::Color(*color);
            self.fill_commands_transformed(
                ring.commands(),
                phys_clip,
                phys_tf,
                &paint,
                opa,
                FillRule::EvenOdd,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn stroke_arc_fallback(
        &mut self,
        center: Point,
        radius: Fixed,
        start_angle: Fixed,
        end_angle: Fixed,
        phys_clip: Rect,
        phys_tf: &Transform,
        width: Fixed,
        color: &Color,
        opa: u8,
    ) {
        let mut path = core::mem::take(&mut self.scratch.path_mut().primitive_path);
        path.set_arc(center, radius, start_angle, end_angle);
        let paint = Paint::Color(*color);
        self.stroke_commands_transformed(
            path.commands(),
            phys_clip,
            phys_tf,
            width,
            &paint,
            opa,
            crate::render::raster::LineCap::Butt,
            crate::render::raster::LineJoin::Miter,
            Fixed::from_int(4),
            &[],
        );
        self.scratch.path_mut().primitive_path = path;
    }

    fn fill_physical_path(
        &mut self,
        phys_path: &Path,
        phys_clip: &Rect,
        paint: &Paint,
        opa: u8,
        paint_tf: &Transform,
        paint_bbox: Rect,
    ) {
        if opa == 0 {
            return;
        }
        let screen = self.global_target_rect();
        let Some(visible_clip) = phys_clip.intersect(&screen) else {
            return;
        };
        let Some(bbox) = phys_path.bbox() else { return };
        let Some(draw_area) = bbox.intersect(&visible_clip) else {
            return;
        };
        let path_scratch = self.scratch.path_mut();
        raster::flatten_into(&phys_path.cmds, None, &mut path_scratch.flatten_buf);
        if path_scratch.flatten_buf.is_empty() {
            return;
        }
        match paint {
            Paint::Color(color) => {
                self.fill_flattened_solid(draw_area, *color, opa, FillRule::NonZero)
            }
            Paint::LinearGradient(_) | Paint::RadialGradient(_) => {
                let Some(grad) = self.rasterizer.gradient else {
                    self.failure
                        .get_or_insert(RenderError::Unsupported(RenderFeature::GradientPaint));
                    return;
                };
                (grad.fill_flattened)(
                    self,
                    paint,
                    *paint_tf,
                    paint_bbox,
                    draw_area,
                    opa,
                    FillRule::NonZero,
                );
            }
        }
    }
}

#[cfg(all(test, feature = "std"))]
#[path = "../../../../tests/unit/render/backends/sw/path/gradient_tests.rs"]
mod gradient_tests;

#[cfg(kani)]
#[path = "../../../../proofs/kani/render/backends/sw/path.rs"]
mod kani_proofs;
