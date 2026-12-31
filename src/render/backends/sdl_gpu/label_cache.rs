//! Positioned-glyph texture cache for the SDL GPU backend.
//!
//! Coverage runs retain geometry and share uploaded font surfaces. Other representations retain rasterized run textures.
//!
//! Cached SDL textures are private. Both pools drop before their shared device owner, which retains the renderer and texture creator.

use alloc::{rc::Rc, vec::Vec};
use core::cell::Cell;

use sdl2::pixels::PixelFormatEnum;
use sdl2::render::Texture as SdlTexture;
use sdl2_sys::{SDL_Color, SDL_FPoint, SDL_ScaleMode, SDL_Vertex};

use super::device::Device;
use super::sdl_pixel_rect;

use crate::core::cache::{Handle, HasSize, LruCache, MaxSize, WithFactory};
use crate::render::SwRenderer;
use crate::render::canvas::Canvas as _;
use crate::render::font::scalar::ScalarSurfaceKey;
use crate::render::font::{Font, GlyphSurface, RasterRunBounds, RasterRunKey};
use crate::render::renderer::RenderError;
use crate::render::texture::{AlphaMode, ColorFormat, Texture as MiruiTexture};
use crate::types::{Color, Fixed, Point, Rect, Transform, Viewport};

mod coverage;
use coverage::CoverageRun;

/// SdlTexture wrapper carrying the rasterised byte count so the cache
/// framework can read its size. Newtype-only because `SdlTexture` is
/// from `sdl2` and orphan rules block a direct `HasSize` impl. Bytes
/// are recorded once at rasterise time; the GPU-side allocation isn't
/// observable from here.
struct SizedSdlTexture {
    tex: SdlTexture<'static>,
    byte_len: usize,
    content_revision: Cell<u64>,
}

impl HasSize for SizedSdlTexture {
    fn cache_size(&self) -> usize {
        self.byte_len
    }
}

/// Per-call inputs the rasteriser needs but that aren't part of the cache key.
struct RasterCtx<'a> {
    content: RasterContent<'a>,
    font: &'a Font,
    color: &'a Color,
    bounds: RasterRunBounds,
    scale: Fixed,
    device: &'a Device,
    raster_buf: &'a mut Vec<u8>,
}

#[derive(Clone, Copy)]
enum RasterContent<'a> {
    Positioned {
        glyphs: &'a [textflow::shaping::PositionedGlyph],
        origin: Point,
    },
}

struct ScalarRasterCtx<'a> {
    surface: GlyphSurface<'a>,
    device: &'a Device,
    raster_buf: &'a mut Vec<u8>,
}

const RUN_BUDGET: usize = 4 * 1024 * 1024;
const SURFACE_BUDGET: usize = 4 * 1024 * 1024;
const MAX_BATCH_INDICES: usize = 12_288;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum RunKey {
    Raster(RasterRunKey),
    Coverage(RasterRunKey),
}

enum CachedRun {
    Raster(SizedSdlTexture),
    Coverage(CoverageRun),
}

impl HasSize for CachedRun {
    fn cache_size(&self) -> usize {
        match self {
            Self::Raster(texture) => texture.cache_size(),
            Self::Coverage(run) => run.cache_size() + COVERAGE_ENTRY_OVERHEAD,
        }
    }
}

const COVERAGE_ENTRY_OVERHEAD: usize =
    core::mem::size_of::<CachedRun>() - core::mem::size_of::<CoverageRun>();

type ScalarCtor =
    fn(&ScalarSurfaceKey, ScalarRasterCtx<'_>) -> Result<SizedSdlTexture, RenderError>;

pub struct LabelCache {
    cache: LruCache<RunKey, CachedRun>,
    scalar_cache: WithFactory<LruCache<ScalarSurfaceKey, SizedSdlTexture>, ScalarCtor>,
    device: Rc<Device>,
    generation: u64,
    raster_buf: Vec<u8>,
    scalar_buf: Vec<u8>,
    glyph_vertices: Vec<SDL_Vertex>,
    glyph_indices: Vec<i32>,
}

impl LabelCache {
    pub(super) fn new(device: Rc<Device>) -> Self {
        let cache = LruCache::builder()
            .max_size(MaxSize::Bytes(RUN_BUDGET))
            .name("sdl_gpu/label")
            .build();
        let scalar_cache = LruCache::builder()
            .max_size(MaxSize::Bytes(SURFACE_BUDGET))
            .name("sdl_gpu/glyph_surface")
            .build();
        Self {
            cache,
            scalar_cache: WithFactory::new(scalar_cache, rasterize_scalar_surface as ScalarCtor),
            generation: device.generation(),
            device,
            raster_buf: Vec::new(),
            scalar_buf: Vec::new(),
            glyph_vertices: Vec::new(),
            glyph_indices: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_raster_run(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        transform: &Transform,
        clip: &Rect,
        color: &Color,
        opa: u8,
        viewport: Viewport,
    ) -> Result<(), RenderError> {
        let raster_scale = viewport.scale() * transform.raster_scale();
        let output_ppem = crate::render::font::output_ppem(font.size, raster_scale);
        let Some(bounds) = font.raster_run_bounds(glyphs, output_ppem, raster_scale) else {
            return Ok(());
        };
        let key = font.raster_run_key(glyphs, color, raster_scale);
        let rect = Rect {
            x: pos.x + bounds.offset.x,
            y: pos.y + bounds.offset.y,
            w: bounds.size.x,
            h: bounds.size.y,
        };
        let logical_quad = transform.apply_rect(rect);
        let quad = logical_quad.map(|point| viewport.point_to_physical(point));
        self.draw_cached(
            &quad,
            RasterContent::Positioned {
                glyphs,
                origin: Point {
                    x: -bounds.offset.x,
                    y: -bounds.offset.y,
                },
            },
            bounds,
            raster_scale,
            key,
            font,
            clip,
            color,
            opa,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_glyph_run(
        &mut self,
        pos: &Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        transform: &Transform,
        clip: &Rect,
        color: &Color,
        opa: u8,
        viewport: Viewport,
    ) -> Result<(), RenderError> {
        if glyphs.is_empty() {
            return Ok(());
        }
        if !self.draw_coverage_run(*pos, glyphs, font, *transform, *clip, *color, opa, viewport)? {
            self.draw_raster_run(pos, glyphs, font, transform, clip, color, opa, viewport)?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_coverage_run(
        &mut self,
        pos: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        font: &Font,
        transform: Transform,
        clip: Rect,
        color: Color,
        opa: u8,
        viewport: Viewport,
    ) -> Result<bool, RenderError> {
        let scale = viewport.scale() * transform.raster_scale();
        if scale <= Fixed::ZERO {
            return Ok(true);
        }
        let key = RunKey::Coverage(font.raster_run_key(glyphs, &Color::rgb(255, 255, 255), scale));
        let cached = self
            .cache
            .acquire(&key)
            .filter(|entry| matches!(&**entry, CachedRun::Coverage(run) if run.matches(glyphs)));
        let handle = match cached {
            Some(handle) => handle,
            None => {
                self.cache.drop(&key);
                let Some(run) =
                    CoverageRun::prepare(glyphs, font, scale, self.device.max_texture_size)?
                else {
                    return Ok(false);
                };
                self.cache
                    .entry(key)
                    .or_insert_with(|| CachedRun::Coverage(run))
            }
        };
        let CachedRun::Coverage(run) = &*handle else {
            unreachable!("coverage cache key");
        };
        let output = crate::render::font::output_ppem(font.size, scale);
        let logical = Point {
            x: pos.x + run.offset.x,
            y: pos.y + run.offset.y,
        };
        let origin = viewport.point_to_physical(transform.apply_point(logical));
        let factor = viewport.scale().to_f32() / scale.to_f32();
        let (xx, xy, yx, yy) = (
            transform.m00.to_f32() * factor,
            transform.m01.to_f32() * factor,
            transform.m10.to_f32() * factor,
            transform.m11.to_f32() * factor,
        );
        let tint = SDL_Color {
            r: color.r,
            g: color.g,
            b: color.b,
            a: glyph_opacity(color.a, opa),
        };
        let mut stale = false;
        for batch in &run.batches {
            let matches = font
                .with_raster_for_output(batch.glyph, font.size.max(1), output, |raster| {
                    batch.key
                        == ScalarSurfaceKey::new(font.face_id(), font.revision(), raster.surface)
                })
                .unwrap_or(false);
            if !matches {
                stale = true;
                break;
            }
        }
        if stale {
            drop(handle);
            self.cache.drop(&key);
            return Ok(false);
        }
        for batch in &run.batches {
            let mut result = Ok(());
            let found =
                font.with_raster_for_output(batch.glyph, font.size.max(1), output, |raster| {
                    self.glyph_vertices.clear();
                    self.glyph_vertices
                        .extend(run.vertices[batch.vertices.clone()].iter().map(|vertex| {
                            SDL_Vertex {
                                position: SDL_FPoint {
                                    x: origin.x.to_f32()
                                        + vertex.position.x * xx
                                        + vertex.position.y * xy,
                                    y: origin.y.to_f32()
                                        + vertex.position.x * yx
                                        + vertex.position.y * yy,
                                },
                                color: tint,
                                tex_coord: vertex.tex_coord,
                            }
                        }));
                    result = self.draw_scalar_batch(
                        batch.key,
                        raster.surface,
                        &run.indices[batch.indices.clone()],
                        clip,
                    );
                });
            if found.is_none() {
                drop(handle);
                self.cache.drop(&key);
                return Ok(false);
            }
            result?;
        }
        self.glyph_vertices.clear();
        Ok(true)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_posed_glyph_run(
        &mut self,
        pos: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        frames: &[textflow::placement::GlyphFrame],
        font: &Font,
        transform: Transform,
        clip: Rect,
        color: Color,
        opa: u8,
        viewport: Viewport,
    ) -> Result<(), RenderError> {
        let requested_size = font.size.max(1);
        let raster_scale = viewport.scale() * transform.raster_scale();
        let output_ppem = crate::render::font::output_ppem(requested_size, raster_scale);
        let mut active: Option<(ScalarSurfaceKey, Handle<SizedSdlTexture>)> = None;
        self.glyph_vertices.clear();
        self.glyph_indices.clear();

        for (positioned, frame) in glyphs.iter().zip(frames) {
            let mut result = Ok(());
            font.with_raster_for_output(
                positioned.glyph_id(),
                requested_size,
                output_ppem,
                |raster| {
                    let Some(region) = raster
                        .region
                        .filter(|region| region.width() > 0 && region.height() > 0)
                    else {
                        return;
                    };
                    if !scalar_admitted(raster, self.device.max_texture_size) {
                        if let Some((_, tex)) = active.take()
                            && let Err(error) = self.flush_scalar_handle(&tex, clip)
                        {
                            result = Err(error);
                            return;
                        }
                        let tangent = Point {
                            x: crate::types::fixed::from_textflow(frame.unit_tangent.x),
                            y: crate::types::fixed::from_textflow(frame.unit_tangent.y),
                        };
                        let pose = Transform {
                            m00: tangent.x,
                            m01: Fixed::ZERO - tangent.y,
                            tx: pos.x + crate::types::fixed::from_textflow(frame.local_origin.x),
                            m10: tangent.y,
                            m11: tangent.x,
                            ty: pos.y + crate::types::fixed::from_textflow(frame.local_origin.y),
                        };
                        let glyph = [textflow::shaping::PositionedGlyph::new(
                            positioned.glyph_id(),
                            textflow::shaping::FlowPoint { x: 0, y: 0 },
                        )];
                        result = self.draw_raster_run(
                            &font.line_origin_for_baseline(Point::ZERO),
                            &glyph,
                            font,
                            &transform.compose(&pose),
                            &clip,
                            &color,
                            opa,
                            viewport,
                        );
                        return;
                    }

                    let key =
                        ScalarSurfaceKey::new(font.face_id(), font.revision(), raster.surface);
                    if active.as_ref().map(|(k, _)| *k) != Some(key)
                        || self.glyph_indices.len() + 54 > MAX_BATCH_INDICES
                    {
                        if let Some((_, tex)) = active.take()
                            && let Err(error) = self.flush_scalar_handle(&tex, clip)
                        {
                            result = Err(error);
                            return;
                        }
                        match self.ensure_scalar_surface(key, raster.surface) {
                            Ok(tex) => active = Some((key, tex)),
                            Err(error) => {
                                result = Err(error);
                                return;
                            }
                        }
                    } else if let Some((_, tex)) = active.as_ref()
                        && tex.content_revision.get() != raster.surface.content_revision()
                        && let Err(error) = self.refresh_scalar_handle(tex, raster.surface)
                    {
                        result = Err(error);
                        return;
                    }
                    let Some(quad) = raster.posed_quad(pos, *frame, requested_size, transform)
                    else {
                        return;
                    };
                    self.push_scalar_glyph(quad, region, raster.surface, color, opa, viewport);
                },
            );
            result?;
        }
        if let Some((_, tex)) = active {
            self.flush_scalar_handle(&tex, clip)
        } else {
            Ok(())
        }
    }

    fn push_scalar_glyph(
        &mut self,
        quad: crate::render::font::RasterQuad,
        region: mirx::image::Region,
        surface: GlyphSurface<'_>,
        color: Color,
        opa: u8,
        viewport: Viewport,
    ) {
        let Ok(base) = i32::try_from(self.glyph_vertices.len()) else {
            return;
        };
        let Some((vertices, indices)) =
            Self::scalar_glyph_geometry(base, quad, region, surface, color, opa, viewport)
        else {
            return;
        };
        self.glyph_vertices.extend_from_slice(&vertices);
        self.glyph_indices.extend_from_slice(&indices);
    }

    fn scalar_glyph_geometry(
        base: i32,
        quad: crate::render::font::RasterQuad,
        region: mirx::image::Region,
        surface: GlyphSurface<'_>,
        color: Color,
        opa: u8,
        viewport: Viewport,
    ) -> Option<([SDL_Vertex; 16], [i32; 54])> {
        let points = quad
            .transform
            .apply_rect(quad.rect)
            .map(|point| viewport.point_to_physical(point));
        let width = surface.width() as f32;
        let height = surface.height() as f32;
        if width <= 0.0 || height <= 0.0 || region.width() == 0 || region.height() == 0 {
            return None;
        }
        let x0 = (region.x() as f32 + 0.5) / width;
        let y0 = (region.y() as f32 + 0.5) / height;
        let x1 = (region.x().saturating_add(region.width()) as f32 - 0.5) / width;
        let y1 = (region.y().saturating_add(region.height()) as f32 - 0.5) / height;
        let tint = SDL_Color {
            r: color.r,
            g: color.g,
            b: color.b,
            a: glyph_opacity(color.a, opa),
        };
        // Split at texel centers: interpolate at the original scale, then clamp the edge strips.
        let columns = [
            0.0,
            0.5 / region.width() as f32,
            1.0 - 0.5 / region.width() as f32,
            1.0,
        ];
        let rows = [
            0.0,
            0.5 / region.height() as f32,
            1.0 - 0.5 / region.height() as f32,
            1.0,
        ];
        let us = [x0, x0, x1, x1];
        let vs = [y0, y0, y1, y1];
        let vertices = core::array::from_fn(|index| {
            let column = index % 4;
            let row = index / 4;
            let position = |axis: fn(Point) -> Fixed| {
                axis(points[0]).to_f32()
                    + (axis(points[1]) - axis(points[0])).to_f32() * columns[column]
                    + (axis(points[3]) - axis(points[0])).to_f32() * rows[row]
            };
            SDL_Vertex {
                position: SDL_FPoint {
                    x: position(|point| point.x),
                    y: position(|point| point.y),
                },
                color: tint,
                tex_coord: SDL_FPoint {
                    x: us[column],
                    y: vs[row],
                },
            }
        });
        let indices = core::array::from_fn(|index| {
            let cell = index / 6;
            let origin = base + (cell / 3 * 4 + cell % 3) as i32;
            origin + [0, 1, 5, 0, 5, 4][index % 6]
        });
        Some((vertices, indices))
    }

    fn ensure_scalar_surface(
        &mut self,
        key: ScalarSurfaceKey,
        surface: GlyphSurface<'_>,
    ) -> Result<Handle<SizedSdlTexture>, RenderError> {
        let device = &self.device;
        let raster_buf = &mut self.scalar_buf;
        let handle = self
            .scalar_cache
            .entry(key)
            .or_insert_with(|ctor, key| {
                ctor(
                    key,
                    ScalarRasterCtx {
                        surface,
                        device,
                        raster_buf,
                    },
                )
            })
            .map_err(cache_error)?;
        if handle.content_revision.get() != surface.content_revision() {
            self.refresh_scalar_handle(&handle, surface)?;
        }
        Ok(handle)
    }

    fn refresh_scalar_handle(
        &mut self,
        handle: &SizedSdlTexture,
        surface: GlyphSurface<'_>,
    ) -> Result<(), RenderError> {
        let stride = unpack_scalar_rgba32(surface, &mut self.scalar_buf)?;
        let pitch = i32::try_from(stride).map_err(|_| RenderError::InvalidTexture)?;
        let _lease = self.device.canvas()?;
        // SAFETY: `handle.tex.raw()` is a live streaming RGBA32 `SDL_Texture` owned
        // by `self.scalar_cache` (bound to the active canvas lease), and `self.scalar_buf`
        // holds `width * height * 4` bytes matching `pitch`.
        let status = unsafe {
            sdl2_sys::SDL_UpdateTexture(
                handle.tex.raw(),
                core::ptr::null(),
                self.scalar_buf.as_ptr().cast(),
                pitch,
            )
        };
        if status != 0 {
            return Err(RenderError::BackendFailure);
        }
        handle.content_revision.set(surface.content_revision());
        Ok(())
    }

    fn flush_scalar_handle(
        &mut self,
        handle: &SizedSdlTexture,
        clip: Rect,
    ) -> Result<(), RenderError> {
        let mut indices = core::mem::take(&mut self.glyph_indices);
        let result = self.draw_scalar_handle(handle, &indices, clip);
        indices.clear();
        self.glyph_indices = indices;
        self.glyph_vertices.clear();
        result
    }

    fn draw_scalar_handle(
        &self,
        handle: &SizedSdlTexture,
        indices: &[i32],
        clip: Rect,
    ) -> Result<(), RenderError> {
        if indices.is_empty() {
            return Ok(());
        }
        let Some(clip) = sdl_pixel_rect(&clip, &clip) else {
            return Ok(());
        };
        let mut canvas = self.device.canvas()?;
        canvas.set_clip_rect(clip);
        let rendered = unsafe {
            sdl2_sys::SDL_RenderGeometry(
                canvas.raw(),
                handle.tex.raw(),
                self.glyph_vertices.as_ptr(),
                self.glyph_vertices.len() as _,
                indices.as_ptr(),
                indices.len() as _,
            ) == 0
        };
        self.device.finish_draw(&mut canvas);
        rendered.then_some(()).ok_or(RenderError::BackendFailure)
    }

    fn draw_scalar_batch(
        &mut self,
        key: ScalarSurfaceKey,
        surface: GlyphSurface<'_>,
        indices: &[i32],
        clip: Rect,
    ) -> Result<(), RenderError> {
        if indices.is_empty() {
            return Ok(());
        }
        let handle = self.ensure_scalar_surface(key, surface)?;
        self.draw_scalar_handle(&handle, indices, clip)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cached(
        &mut self,
        quad: &[Point; 4],
        content: RasterContent<'_>,
        bounds: RasterRunBounds,
        scale: Fixed,
        key: RasterRunKey,
        font: &Font,
        clip: &Rect,
        color: &Color,
        opa: u8,
    ) -> Result<(), RenderError> {
        let Some(clip_rect) = sdl_pixel_rect(clip, clip) else {
            return Ok(());
        };
        let a = glyph_opacity(color.a, opa);

        let device = &self.device;
        let raster_buf = &mut self.raster_buf;
        let handle = self
            .cache
            .entry(RunKey::Raster(key))
            .or_try_insert_with(|| {
                let ctx = RasterCtx {
                    content,
                    font,
                    color,
                    bounds,
                    scale,
                    device,
                    raster_buf,
                };
                rasterize_label(&key, ctx).map(CachedRun::Raster)
            })?;

        let CachedRun::Raster(handle) = &*handle else {
            unreachable!("raster cache key");
        };

        let mut canvas = device.canvas()?;
        canvas.set_clip_rect(clip_rect);
        let tint = SDL_Color {
            r: 255,
            g: 255,
            b: 255,
            a,
        };
        let vertex = |point: Point, u, v| SDL_Vertex {
            position: SDL_FPoint {
                x: point.x.to_f32(),
                y: point.y.to_f32(),
            },
            color: tint,
            tex_coord: SDL_FPoint { x: u, y: v },
        };
        let vertices = [
            vertex(quad[0], 0.0, 0.0),
            vertex(quad[1], 1.0, 0.0),
            vertex(quad[2], 1.0, 1.0),
            vertex(quad[3], 0.0, 1.0),
        ];
        let indices: [i32; 6] = [0, 1, 2, 0, 2, 3];
        let rendered = unsafe {
            sdl2_sys::SDL_RenderGeometry(
                canvas.raw(),
                handle.tex.raw(),
                vertices.as_ptr(),
                vertices.len() as _,
                indices.as_ptr(),
                indices.len() as _,
            ) == 0
        };
        device.finish_draw(&mut canvas);
        rendered.then_some(()).ok_or(RenderError::BackendFailure)
    }

    pub(super) fn matches(&self, device: &Rc<Device>) -> bool {
        Rc::ptr_eq(&self.device, device) && self.generation == device.generation()
    }

    pub(super) fn as_inspect(&self) -> &dyn crate::core::cache::CacheInspect {
        &self.cache
    }

    pub(super) fn scalar_inspect(&self) -> &dyn crate::core::cache::CacheInspect {
        self.scalar_cache.cache()
    }
}

fn glyph_opacity(alpha: u8, opacity: u8) -> u8 {
    ((u16::from(alpha) * u16::from(opacity)) / 255) as u8
}

fn surface_fits(surface: GlyphSurface<'_>, limit: (u32, u32)) -> bool {
    let (width, height) = (surface.width(), surface.height());
    width > 0
        && height > 0
        && (limit.0 == 0 || width <= limit.0)
        && (limit.1 == 0 || height <= limit.1)
        && (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .is_some_and(|bytes| bytes <= SURFACE_BUDGET)
}

fn scalar_admitted(raster: crate::render::font::RasterGlyph<'_>, limit: (u32, u32)) -> bool {
    matches!(raster.representation.kind(), mirx::font::FontRepresentationKind::Coverage { bits }
        if crate::render::font::scalar::alpha_bits(raster.surface.sample_layout()) == Some(bits))
        && surface_fits(raster.surface, limit)
}

fn cache_error(error: crate::core::cache::CacheError<RenderError>) -> RenderError {
    match error {
        crate::core::cache::CacheError::Factory(error) => error,
        crate::core::cache::CacheError::Disabled | crate::core::cache::CacheError::TooLarge => {
            RenderError::BackendFailure
        }
    }
}

fn unpack_scalar_rgba32(
    surface: GlyphSurface<'_>,
    raster_buf: &mut Vec<u8>,
) -> Result<usize, RenderError> {
    crate::render::font::scalar::unpack_surface(surface, raster_buf)
        .ok_or(RenderError::InvalidTexture)?;
    let pixels = usize::try_from(surface.width())
        .ok()
        .and_then(|width| {
            usize::try_from(surface.height())
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(RenderError::InvalidTexture)?;
    raster_buf.resize(pixels.checked_mul(4).ok_or(RenderError::InvalidTexture)?, 0);
    for index in (0..pixels).rev() {
        let alpha = raster_buf[index];
        let offset = index * 4;
        raster_buf[offset..offset + 4].copy_from_slice(&[255, 255, 255, alpha]);
    }
    usize::try_from(surface.width())
        .map_err(|_| RenderError::InvalidTexture)?
        .checked_mul(4)
        .ok_or(RenderError::InvalidTexture)
}

fn rasterize_scalar_surface(
    _key: &ScalarSurfaceKey,
    ctx: ScalarRasterCtx<'_>,
) -> Result<SizedSdlTexture, RenderError> {
    if !surface_fits(ctx.surface, ctx.device.max_texture_size) {
        return Err(RenderError::ResourceLimit(
            crate::render::RenderResource::Texture,
        ));
    }
    let stride = unpack_scalar_rgba32(ctx.surface, ctx.raster_buf)?;
    let width = ctx.surface.width();
    let height = ctx.surface.height();
    let byte_len = ctx.raster_buf.len();
    let _lease = ctx.device.canvas()?;
    let mut texture = ctx
        .device
        .creator
        .create_texture_streaming(PixelFormatEnum::RGBA32, width, height)
        .map_err(|_| RenderError::BackendFailure)?;
    texture
        .update(None, ctx.raster_buf, stride)
        .map_err(|_| RenderError::BackendFailure)?;
    texture.set_blend_mode(sdl2::render::BlendMode::BLEND);
    if unsafe {
        sdl2_sys::SDL_SetTextureScaleMode(texture.raw(), SDL_ScaleMode::SDL_ScaleModeLinear)
    } != 0
    {
        return Err(RenderError::BackendFailure);
    }
    let texture: SdlTexture<'static> = unsafe { core::mem::transmute(texture) };
    Ok(SizedSdlTexture {
        tex: texture,
        byte_len,
        content_revision: Cell::new(ctx.surface.content_revision()),
    })
}

fn rasterize_label(
    _key: &RasterRunKey,
    ctx: RasterCtx<'_>,
) -> Result<SizedSdlTexture, RenderError> {
    let width = ctx.bounds.width;
    let height = ctx.bounds.height;
    let byte_stride = usize::from(width) * 4;
    let byte_len = byte_stride * usize::from(height);
    let (max_width, max_height) = ctx.device.max_texture_size;
    if byte_len > RUN_BUDGET
        || (max_width > 0 && u32::from(width) > max_width)
        || (max_height > 0 && u32::from(height) > max_height)
    {
        return Err(RenderError::ResourceLimit(
            crate::render::RenderResource::Texture,
        ));
    }
    rasterize_run_pixels(
        ctx.content,
        ctx.font,
        *ctx.color,
        ctx.bounds,
        ctx.scale,
        ctx.raster_buf,
    )?;

    let _lease = ctx.device.canvas()?;
    let mut new_tex = ctx
        .device
        .creator
        .create_texture_streaming(PixelFormatEnum::RGBA32, width.into(), height.into())
        .map_err(|_| RenderError::BackendFailure)?;
    new_tex
        .update(None, ctx.raster_buf, byte_stride)
        .map_err(|_| RenderError::BackendFailure)?;
    new_tex.set_blend_mode(sdl2::render::BlendMode::BLEND);
    if unsafe {
        sdl2_sys::SDL_SetTextureScaleMode(new_tex.raw(), SDL_ScaleMode::SDL_ScaleModeLinear)
    } != 0
    {
        return Err(RenderError::BackendFailure);
    }

    // The cache drops each texture before its creator.
    let new_tex_static: SdlTexture<'static> = unsafe { core::mem::transmute(new_tex) };
    Ok(SizedSdlTexture {
        tex: new_tex_static,
        byte_len,
        content_revision: Cell::new(0),
    })
}

fn rasterize_run_pixels(
    content: RasterContent<'_>,
    font: &Font,
    color: Color,
    bounds: RasterRunBounds,
    scale: Fixed,
    pixels: &mut Vec<u8>,
) -> Result<(), crate::render::RenderError> {
    pixels.resize(
        usize::from(bounds.width) * usize::from(bounds.height) * 4,
        0,
    );
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.copy_from_slice(&[color.r, color.g, color.b, 0]);
    }
    {
        let tex = MiruiTexture::new(pixels, bounds.width, bounds.height, ColorFormat::RGBA8888)?;
        let mut sw = SwRenderer::new(tex).with_alpha_mode(AlphaMode::Blend);
        sw.viewport = Viewport::new(bounds.width, bounds.height, scale);
        let area = Rect {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            w: bounds.size.x,
            h: bounds.size.y,
        };
        let RasterContent::Positioned { glyphs, origin } = content;
        let raster_color = Color { a: 255, ..color };
        sw.draw_glyph_run(&origin, glyphs, font, &area, &raster_color, 255);
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sdl_gpu/label_cache.rs"]
mod tests;
