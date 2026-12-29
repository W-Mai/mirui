use core::task::{Context, Poll, Waker};

use crate::render::command::{CompositeMode, DrawCommand, NineSlice};
use crate::render::path::Path;
use crate::render::raster::FillRule;
use crate::render::renderer::{
    DrawRequest, FallbackRegion, RenderError, RenderFeature, RenderRoute, Renderer, TextRunIdentity,
};
use crate::render::scratch::PlaneLayout;
use crate::render::texture::{Texture, TexturePixels};
use crate::types::{Fixed, Point, Rect, Transform};
use crate::ui::outputs::workspace::PaintWorkspace;
use crate::ui::theme::WidgetState;
use crate::ui::{Style, Typography};

#[derive(Clone, Copy, Default)]
pub(crate) enum FrameRequest {
    #[default]
    None,
    Next,
    IfOutputChanged,
}

/// Optional parameters for [`PaintCtx::blit_with`], [`PaintCtx::blit_tiled_with`],
/// and [`PaintCtx::blit_nine_slice_with`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BlitOptions {
    /// Texel sub-rectangle to sample from the source texture (`None` = entire texture).
    pub src_rect: Option<Rect>,
    /// Override the view's current transform (`None` = inherit [`PaintCtx::transform`]).
    pub transform: Option<Transform>,
    /// Source opacity (`0..=255`, default `255`), further modulated by [`PaintCtx::opacity`].
    pub opa: u8,
    /// Corner radius in logical pixels (applied by [`PaintCtx::blit_with`], default `0`).
    pub radius: Fixed,
    /// Blend formula (default [`CompositeMode::SourceOver`]).
    pub composite: CompositeMode,
}

impl Default for BlitOptions {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl BlitOptions {
    /// Default blit options: full texture, inherited view transform, full opacity,
    /// zero corner radius, and [`CompositeMode::SourceOver`].
    #[inline]
    pub const fn new() -> Self {
        Self {
            src_rect: None,
            transform: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        }
    }

    /// Crop sampling to a texel sub-rectangle of the source texture (`Rect` or `Option<Rect>`).
    #[inline]
    pub fn with_src_rect(mut self, src_rect: impl Into<Option<Rect>>) -> Self {
        self.src_rect = src_rect.into();
        self
    }

    /// Override the inherited view transform for this blit.
    #[inline]
    pub const fn with_transform(mut self, transform: Transform) -> Self {
        self.transform = Some(transform);
        self
    }

    /// Set the source opacity (`0..=255`).
    #[inline]
    pub const fn with_opa(mut self, opa: u8) -> Self {
        self.opa = opa;
        self
    }

    /// Set the logical corner radius (used by [`PaintCtx::blit_with`]).
    #[inline]
    pub fn with_radius(mut self, radius: impl Into<Fixed>) -> Self {
        self.radius = radius.into();
        self
    }

    /// Set the blend formula for this blit.
    #[inline]
    pub const fn with_composite(mut self, composite: CompositeMode) -> Self {
        self.composite = composite;
        self
    }
}

const MAX_TILED_BLIT_AXIS: i64 = 2048;
const MAX_TILED_BLIT_TOTAL: i64 = 16_384;

#[inline]
fn scale_insets(first: Fixed, second: Fixed, limit: Fixed) -> (Fixed, Fixed) {
    if limit <= Fixed::ZERO {
        return (Fixed::ZERO, Fixed::ZERO);
    }
    let a = first.max(Fixed::ZERO);
    let b = second.max(Fixed::ZERO);
    let sum = i64::from(a.to_bits()) + i64::from(b.to_bits());
    let cap = i64::from(limit.to_bits());
    if sum <= cap {
        return (a, b);
    }
    let scaled_a = Fixed::from_bits(((i64::from(a.to_bits()) * cap + sum / 2) / sum) as i32);
    (scaled_a, limit - scaled_a)
}

#[inline]
fn snap_source_insets(first: Fixed, second: Fixed, src_px: i32) -> (i32, i32) {
    if src_px <= 0 {
        return (0, 0);
    }
    let limit = Fixed::from_int(src_px);
    let (scaled_a, scaled_b) = scale_insets(first, second, limit);
    let mut a = scaled_a.round().to_int().clamp(0, src_px);
    let mut b = scaled_b.round().to_int().clamp(0, src_px);
    if a + b > src_px {
        if scaled_a - Fixed::from_int(a) < scaled_b - Fixed::from_int(b) {
            a = src_px - b;
        } else {
            b = src_px - a;
        }
    }
    (a, b)
}

#[inline]
fn quad_has_area(q: &[Point; 4]) -> bool {
    let ax = i128::from(q[1].x.to_bits()) - i128::from(q[0].x.to_bits());
    let ay = i128::from(q[1].y.to_bits()) - i128::from(q[0].y.to_bits());
    let bx = i128::from(q[3].x.to_bits()) - i128::from(q[0].x.to_bits());
    let by = i128::from(q[3].y.to_bits()) - i128::from(q[0].y.to_bits());
    ax * by != ay * bx
}

/// Drawing context supplied to one View paint invocation.
///
/// Module code receives it as `&mut PaintCtx`, a handle its paint call
/// lends: the handle is valid until the call returns, and using it later
/// traps.
#[mirui::native(opaque(ty_only))]
pub struct PaintCtx<'frame> {
    renderer: &'frame mut dyn Renderer,
    style: &'frame Style,
    parent_typography: Option<&'frame Typography<'frame>>,
    line_height: Option<Fixed>,
    rect: &'frame Rect,
    clip: &'frame Rect,
    transform: Transform,
    quad: Option<[Point; 4]>,
    state: WidgetState,
    background_handled: bool,
    error: Option<RenderError>,
    pub(super) workspace: Option<&'frame PaintWorkspace>,
    pub(super) layout_offset: Point,
    frame_request: FrameRequest,
    pub(super) query_reads_global: bool,
    waker: &'frame Waker,
    resource_pending: bool,
    opacity: u8,
    border_radius: Fixed,
    projective_active: bool,
    text_clip: Option<Rect>,
    /// The painting view's own word (see [`Self::view_data`]).
    pub(super) view_data: u64,
}

impl<'frame> PaintCtx<'frame> {
    pub(crate) fn new(
        renderer: &'frame mut dyn Renderer,
        style: &'frame Style,
        rect: &'frame Rect,
        clip: &'frame Rect,
        transform: Transform,
        quad: Option<[Point; 4]>,
        state: WidgetState,
    ) -> Self {
        Self {
            renderer,
            style,
            parent_typography: None,
            line_height: None,
            rect,
            clip,
            transform,
            quad,
            state,
            background_handled: false,
            error: None,
            workspace: None,
            layout_offset: Point::new(0, 0),
            frame_request: FrameRequest::None,
            query_reads_global: true,
            waker: Waker::noop(),
            resource_pending: false,
            opacity: 255,
            border_radius: style.border_radius,
            projective_active: false,
            text_clip: None,
            view_data: 0,
        }
    }

    #[inline]
    pub(crate) fn set_projective_active(&mut self, active: bool) {
        self.projective_active = active;
    }

    #[inline]
    pub(crate) fn set_text_clip(&mut self, clip: Rect) {
        self.text_clip = Some(clip);
    }

    #[inline]
    pub(crate) fn text_clip(&self) -> Rect {
        self.text_clip.unwrap_or(*self.clip)
    }

    /// Effective accumulated opacity (`0..=255`) for the current paint pass.
    ///
    /// Commands submitted through [`Self::draw`], [`Self::draw_clipped`],
    /// [`Self::poll_draw`], [`Self::replay`], and [`Self::with_clip_path`] are
    /// modulated by this value automatically.
    #[inline]
    pub fn opacity(&self) -> u8 {
        self.opacity
    }

    #[inline]
    pub(crate) fn set_opacity(&mut self, opacity: u8) {
        self.opacity = opacity;
    }

    /// Effective corner radius for this widget, incorporating [`ConcentricRadius`][crate::ui::ConcentricRadius]
    /// when attached and falling back to `style().border_radius` otherwise.
    #[inline]
    pub fn border_radius(&self) -> Fixed {
        self.border_radius
    }

    #[inline]
    pub(crate) fn set_border_radius(&mut self, radius: Fixed) {
        self.border_radius = radius;
    }

    pub fn style(&self) -> &Style {
        self.style
    }

    /// Resolve the widget's text styling, including inherited declarations.
    pub fn typography(&self) -> Typography<'frame> {
        match self.parent_typography {
            Some(parent) => Typography::with_parent(self.style, Some(parent)),
            None => Typography::local(self.style),
        }
    }

    pub(crate) fn set_parent_typography(&mut self, parent: Option<&'frame Typography<'frame>>) {
        self.parent_typography = parent;
    }

    #[inline]
    pub(crate) fn set_line_height(&mut self, line_height: Fixed) {
        self.line_height = Some(line_height.max(Fixed::ONE));
    }

    pub(crate) fn set_waker(&mut self, waker: &'frame Waker) {
        self.waker = waker;
    }

    pub(crate) fn resource_pending(&self) -> bool {
        self.resource_pending
    }

    /// Request one more paint after this output or main-target drawing batch succeeds. Repeated requests for the same entity coalesce; failed drawing discards its requests. State and dependency changes already invalidate their Views without this call.
    pub fn request_frame(&mut self) {
        self.frame_request = FrameRequest::Next;
    }

    pub(crate) fn request_frame_on_change(&mut self) {
        if matches!(self.frame_request, FrameRequest::None) {
            self.frame_request = FrameRequest::IfOutputChanged;
        }
    }

    pub(crate) fn frame_request(&self) -> FrameRequest {
        self.frame_request
    }

    pub(crate) fn set_workspace(&mut self, workspace: &'frame PaintWorkspace) {
        self.workspace = Some(workspace);
    }

    pub(crate) fn set_layout_offset(&mut self, offset: Point) {
        self.layout_offset = offset;
    }

    pub(crate) fn map_layout_rect(&self, rect: Rect) -> Rect {
        Rect {
            x: rect.x - self.layout_offset.x,
            y: rect.y - self.layout_offset.y,
            ..rect
        }
    }

    pub(crate) fn with_workspace(
        &mut self,
        layout: PlaneLayout,
        body: impl FnOnce(&mut Texture<'_>, &mut Self),
    ) -> bool {
        let Some(workspace) = self.workspace else {
            return false;
        };
        workspace.with_texture(layout, |texture| body(texture, self))
    }

    /// Borrow source pixels and retain any read failure for the render walker. Pending registers a resource wait and fails this paint attempt without publishing partial pixels. The pixels borrow the texture, not this paint context.
    pub fn read_pixels<'texture>(
        &mut self,
        texture: &'texture Texture<'_>,
    ) -> Option<TexturePixels<'texture>> {
        if self.error.is_some() {
            return None;
        }
        match texture.poll_read_pixels(&mut Context::from_waker(self.waker)) {
            Poll::Ready(Ok(pixels)) => Some(pixels),
            Poll::Ready(Err(error)) => {
                self.fail(error);
                None
            }
            Poll::Pending => {
                self.resource_pending = true;
                self.fail(RenderError::ResourcePending);
                None
            }
        }
    }

    pub fn rect(&self) -> Rect {
        *self.rect
    }

    /// Inner padding box: outer [`Self::rect`] inset by `style.border_inset()` on all sides.
    #[inline]
    pub fn padding_rect(&self) -> Rect {
        self.rect.inset_uniform(self.style.border_inset())
    }

    /// Inner content box: outer [`Self::rect`] inset by `border_inset + resolved padding`.
    #[inline]
    pub fn content_rect(&self) -> Rect {
        let bw = self.style.border_inset();
        let pad = &self.style.layout.padding;
        let resolve_side = |side: crate::types::Dimension, parent: Fixed| match side {
            crate::types::Dimension::Em(n) => {
                let lh = self.line_height.unwrap_or_else(|| {
                    Fixed::from_int(i32::from(self.typography().font_size.unwrap_or(16)))
                        .max(Fixed::ONE)
                });
                n * lh
            }
            other => other.resolve(parent).unwrap_or(Fixed::ZERO),
        };
        let pl = resolve_side(pad.left, self.rect.w) + bw;
        let pr = resolve_side(pad.right, self.rect.w) + bw;
        let pt = resolve_side(pad.top, self.rect.h) + bw;
        let pb = resolve_side(pad.bottom, self.rect.h) + bw;
        Rect {
            x: self.rect.x + pl,
            y: self.rect.y + pt,
            w: (self.rect.w - pl - pr).max(Fixed::ZERO),
            h: (self.rect.h - pt - pb).max(Fixed::ZERO),
        }
    }

    /// Inner corner radius inside `border_width`: `(border_radius - border_inset).max(0)`.
    #[inline]
    pub fn inner_radius(&self) -> Fixed {
        (self.border_radius - self.style.border_inset()).max(Fixed::ZERO)
    }

    /// Pre-transformed quad for a sub-rectangle of this widget under affine transforms,
    /// returning `None` when projective, axis-aligned, collapsed, or degenerate.
    #[inline]
    pub fn quad_for(&self, rect: Rect) -> Option<[Point; 4]> {
        if self.projective_active || rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
            return None;
        }
        let q = if rect == *self.rect {
            self.quad?
        } else if !matches!(
            self.transform.classify(),
            crate::types::TransformClass::Identity | crate::types::TransformClass::Translate
        ) {
            self.transform.apply_rect(rect)
        } else {
            return None;
        };
        quad_has_area(&q).then_some(q)
    }

    /// The word the painting view was made with by [`dynamic_view`]
    /// (0 for any other view): it tells one shared render function which
    /// view it is painting.
    ///
    /// [`dynamic_view`]: super::dynamic_view
    #[doc(hidden)]
    pub fn view_data(&self) -> u64 {
        self.view_data
    }

    /// Record whether a dynamic view's paint read outside the painted entity,
    /// matching [`super::generated::report_query_reads`].
    #[doc(hidden)]
    pub fn report_query_reads_global(&mut self, global: bool) {
        self.query_reads_global = global;
    }

    /// The inherited clip in the current render target's logical coordinates.
    pub fn clip(&self) -> Rect {
        *self.clip
    }

    pub fn transform(&self) -> Transform {
        self.transform
    }

    pub fn quad(&self) -> Option<[Point; 4]> {
        self.quad
    }

    pub fn state(&self) -> WidgetState {
        self.state
    }

    pub fn output_scale(&self) -> crate::types::Fixed {
        self.renderer.output_scale()
    }

    /// Choose storage for an opaque image within its per-pixel byte limit.
    /// Use the renderer's preference when it fits. An unsupported limit returns an error.
    pub fn opaque_output_format(
        &self,
        max_bytes_per_pixel: usize,
    ) -> Result<crate::render::texture::ColorFormat, RenderError> {
        use crate::render::texture::ColorFormat;

        if let Some(format) = self.renderer.preferred_target_format()
            && format.bytes_per_pixel() <= max_bytes_per_pixel
        {
            return Ok(format);
        }
        match max_bytes_per_pixel {
            4.. => Ok(ColorFormat::RGBA8888),
            3 => Ok(ColorFormat::RGB888),
            2 => Ok(ColorFormat::RGB565),
            _ => Err(RenderError::InvalidGeometry),
        }
    }

    pub fn background_handled(&self) -> bool {
        self.background_handled
    }

    pub fn set_background_handled(&mut self, handled: bool) {
        self.background_handled = handled;
    }

    /// Submit a draw and retain its first failure for the render walker.
    /// Path clip commands must use [`Self::with_clip_path`] so cleanup cannot
    /// be skipped after a body draw fails.
    pub fn draw(&mut self, command: &DrawCommand<'_>) {
        self.draw_clipped(command, *self.clip);
    }

    /// Submit a draw with an explicit clip in render-target logical coordinates and retain its first failure. The command's transform does not transform this clip.
    pub fn draw_clipped(&mut self, command: &DrawCommand<'_>, clip: Rect) {
        if self.poll_draw_clipped(command, clip).is_pending() {
            self.fail(RenderError::ResourcePending);
        }
    }

    /// Blit the full `texture` into logical `dst`.
    ///
    /// Uses this view's current transform, `SourceOver` compositing, and `opa`.
    /// Performs zero heap allocations.
    pub fn blit(&mut self, texture: &Texture<'_>, dst: Rect, opa: u8) {
        self.blit_with(texture, dst, BlitOptions::new().with_opa(opa));
    }

    /// Blit a texel sub-rectangle (`src_rect`) of `texture` into logical `dst`.
    ///
    /// Uses this view's current transform, `SourceOver` compositing, and `opa`.
    /// Performs zero heap allocations.
    pub fn blit_subrect(&mut self, texture: &Texture<'_>, src_rect: Rect, dst: Rect, opa: u8) {
        self.blit_with(
            texture,
            dst,
            BlitOptions::new().with_src_rect(src_rect).with_opa(opa),
        );
    }

    /// Blit `texture` into logical `dst` with explicit [`BlitOptions`]
    /// (optional `src_rect`, custom `transform`, `opa`, `radius`, and `composite`).
    /// Performs zero heap allocations.
    pub fn blit_with(&mut self, texture: &Texture<'_>, dst: Rect, options: BlitOptions) {
        if self.poll_blit_with(texture, dst, options).is_pending() {
            self.fail(RenderError::ResourcePending);
        }
    }

    pub(crate) fn poll_blit_with(
        &mut self,
        texture: &Texture<'_>,
        dst: Rect,
        options: BlitOptions,
    ) -> Poll<()> {
        if self.error.is_some()
            || scale_opa(options.opa, self.opacity) == 0
            || dst.w <= Fixed::ZERO
            || dst.h <= Fixed::ZERO
        {
            return Poll::Ready(());
        }
        let transform = options.transform.unwrap_or(self.transform);
        let quad = match self.quad {
            Some(q)
                if !self.projective_active && options.transform.is_none() && dst == *self.rect =>
            {
                if !quad_has_area(&q) {
                    return Poll::Ready(());
                }
                Some(q)
            }
            _ if !self.projective_active
                && !matches!(
                    transform.classify(),
                    crate::types::TransformClass::Identity
                        | crate::types::TransformClass::Translate
                ) =>
            {
                let q = transform.apply_rect(dst);
                if !quad_has_area(&q) {
                    return Poll::Ready(());
                }
                Some(q)
            }
            _ => None,
        };
        let command = DrawCommand::Blit {
            pos: Point::new(dst.x, dst.y),
            size: Point::new(dst.w, dst.h),
            transform,
            quad,
            texture,
            src_rect: options.src_rect,
            opa: options.opa,
            radius: options.radius,
            composite: options.composite,
        };
        match self.poll_draw(&command) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(_) => Poll::Ready(()),
        }
    }

    /// Tile `texture` (or `src_rect` when `Some`) repeatedly across logical `dst`
    /// with each tile sized to `tile_size`, clipping cleanly at `dst` edges.
    ///
    /// Partial edge tiles crop both destination and source bounds proportionally
    /// so tiles never overflow `dst` under any transform. Performs zero heap
    /// allocations across all render backends.
    pub fn blit_tiled(
        &mut self,
        texture: &Texture<'_>,
        src_rect: Option<Rect>,
        dst: Rect,
        tile_size: Point,
        opa: u8,
    ) {
        self.blit_tiled_with(
            texture,
            dst,
            tile_size,
            BlitOptions::new().with_src_rect(src_rect).with_opa(opa),
        );
    }

    /// Tile `texture` repeatedly across logical `dst` with explicit [`BlitOptions`].
    ///
    /// Note: [`BlitOptions::radius`] applies only to single-quad [`Self::blit_with`]
    /// and is ignored when tiling. Performs zero heap allocations across all render backends.
    pub fn blit_tiled_with(
        &mut self,
        texture: &Texture<'_>,
        dst: Rect,
        tile_size: Point,
        options: BlitOptions,
    ) {
        if self
            .poll_blit_tiled_with(texture, dst, tile_size, options)
            .is_pending()
        {
            self.fail(RenderError::ResourcePending);
        }
    }

    pub(crate) fn poll_blit_tiled_with(
        &mut self,
        texture: &Texture<'_>,
        dst: Rect,
        tile_size: Point,
        options: BlitOptions,
    ) -> Poll<()> {
        if self.error.is_some()
            || scale_opa(options.opa, self.opacity) == 0
            || dst.w <= Fixed::ZERO
            || dst.h <= Fixed::ZERO
        {
            return Poll::Ready(());
        }
        let src = match texture.validate_src_rect(options.src_rect) {
            Ok(rect) => rect,
            Err(error) => {
                self.fail(error);
                return Poll::Ready(());
            }
        };
        if tile_size.x <= Fixed::ZERO || tile_size.y <= Fixed::ZERO {
            return Poll::Ready(());
        }
        let tile_w = tile_size.x;
        let tile_h = tile_size.y;
        let tile_w_bits = i64::from(tile_w.to_bits());
        let tile_h_bits = i64::from(tile_h.to_bits());
        let transform = options.transform.unwrap_or(self.transform);
        let (tx, ty, aligned) = if self.projective_active {
            (Fixed::ZERO, Fixed::ZERO, false)
        } else {
            match transform.classify() {
                crate::types::TransformClass::Identity => (Fixed::ZERO, Fixed::ZERO, true),
                crate::types::TransformClass::Translate => (transform.tx, transform.ty, true),
                _ => (Fixed::ZERO, Fixed::ZERO, false),
            }
        };
        let clip_rect = if aligned {
            let world_dst = Rect::new(dst.x + tx, dst.y + ty, dst.w, dst.h);
            let Some(visible) = world_dst.intersect(self.clip) else {
                return Poll::Ready(());
            };
            visible
        } else {
            *self.clip
        };
        let (col0, col1, row0, row1) = if aligned {
            let vis_x0 = (clip_rect.x - tx - dst.x).max(Fixed::ZERO);
            let vis_y0 = (clip_rect.y - ty - dst.y).max(Fixed::ZERO);
            let vis_x1 = (clip_rect.x + clip_rect.w - tx - dst.x).min(dst.w);
            let vis_y1 = (clip_rect.y + clip_rect.h - ty - dst.y).min(dst.h);
            if vis_x1 <= vis_x0 || vis_y1 <= vis_y0 {
                return Poll::Ready(());
            }
            let c0 = (i64::from(vis_x0.to_bits()) / tile_w_bits).max(0);
            let c1 = (i64::from(vis_x1.to_bits()) + tile_w_bits - 1) / tile_w_bits;
            let r0 = (i64::from(vis_y0.to_bits()) / tile_h_bits).max(0);
            let r1 = (i64::from(vis_y1.to_bits()) + tile_h_bits - 1) / tile_h_bits;
            (c0, c1, r0, r1)
        } else {
            let c1 = (i64::from(dst.w.to_bits()) + tile_w_bits - 1) / tile_w_bits;
            let r1 = (i64::from(dst.h.to_bits()) + tile_h_bits - 1) / tile_h_bits;
            (0, c1, 0, r1)
        };
        let cols = col1 - col0;
        let rows = row1 - row0;
        if cols <= 0 || rows <= 0 {
            return Poll::Ready(());
        }
        if cols > MAX_TILED_BLIT_AXIS
            || rows > MAX_TILED_BLIT_AXIS
            || cols.saturating_mul(rows) > MAX_TILED_BLIT_TOTAL
        {
            self.fail(RenderError::InvalidGeometry);
            return Poll::Ready(());
        }

        // Pre-poll and pin decoded/shared CPU sources before emitting tiles so a
        // later tile cannot return Poll::Pending or trigger cache eviction mid-loop.
        let _pinned = match texture.pre_poll_source_region(
            src,
            !aligned,
            &mut Context::from_waker(self.waker),
        ) {
            Poll::Pending => {
                self.resource_pending = true;
                return Poll::Pending;
            }
            Poll::Ready(Err(error)) => {
                self.fail(error);
                return Poll::Ready(());
            }
            Poll::Ready(Ok(guard)) => guard,
        };

        let src_w_bits = i64::from(src.w.to_bits());
        let src_h_bits = i64::from(src.h.to_bits());
        let use_quad = !aligned && !self.projective_active;

        for row in row0..row1 {
            let rel_y = Fixed::from_bits(
                tile_h_bits
                    .saturating_mul(row)
                    .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            );
            let rem_h = dst.h - rel_y;
            if rem_h <= Fixed::ZERO {
                continue;
            }
            let draw_h = tile_h.min(rem_h);
            let tile_src_h = if draw_h == tile_h {
                src.h
            } else {
                let bits =
                    (src_h_bits * i64::from(draw_h.to_bits()) + tile_h_bits / 2) / tile_h_bits;
                Fixed::from_bits(bits.clamp(1, src_h_bits) as i32)
            };
            let y = dst.y + rel_y;
            for col in col0..col1 {
                let rel_x = Fixed::from_bits(
                    tile_w_bits
                        .saturating_mul(col)
                        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
                );
                let rem_w = dst.w - rel_x;
                if rem_w <= Fixed::ZERO {
                    continue;
                }
                let draw_w = tile_w.min(rem_w);
                let tile_src_w = if draw_w == tile_w {
                    src.w
                } else {
                    let bits =
                        (src_w_bits * i64::from(draw_w.to_bits()) + tile_w_bits / 2) / tile_w_bits;
                    Fixed::from_bits(bits.clamp(1, src_w_bits) as i32)
                };
                let x = dst.x + rel_x;
                let tile_dst = Rect::new(x, y, draw_w, draw_h);
                let quad = if use_quad {
                    let q = transform.apply_rect(tile_dst);
                    if !quad_has_area(&q) {
                        continue;
                    }
                    Some(q)
                } else {
                    None
                };
                let tile_src = if draw_w == tile_w && draw_h == tile_h {
                    options.src_rect
                } else {
                    Some(Rect::new(src.x, src.y, tile_src_w, tile_src_h))
                };
                let command = DrawCommand::Blit {
                    pos: Point::new(x, y),
                    size: Point::new(draw_w, draw_h),
                    transform,
                    quad,
                    texture,
                    src_rect: tile_src,
                    opa: options.opa,
                    radius: Fixed::ZERO,
                    composite: options.composite,
                };
                if self.poll_draw_clipped(&command, clip_rect).is_pending() {
                    return Poll::Pending;
                }
                if self.error.is_some() {
                    return Poll::Ready(());
                }
            }
        }
        Poll::Ready(())
    }

    /// Draw a 9-slice panel from `texture` (or atlas `src_rect` when `Some`) into
    /// logical `dst`, keeping the corner borders unstretched while stretching the
    /// edges and center. Performs zero heap allocations across all render backends.
    pub fn blit_nine_slice(
        &mut self,
        texture: &Texture<'_>,
        src_rect: Option<Rect>,
        dst: Rect,
        insets: NineSlice,
        opa: u8,
    ) {
        self.blit_nine_slice_with(
            texture,
            dst,
            insets,
            BlitOptions::new().with_src_rect(src_rect).with_opa(opa),
        );
    }

    /// Draw a 9-slice panel from `texture` into logical `dst` with explicit [`BlitOptions`].
    ///
    /// Note: [`BlitOptions::radius`] applies only to single-quad [`Self::blit_with`]
    /// and is ignored when 9-slicing. Performs zero heap allocations across all render backends.
    pub fn blit_nine_slice_with(
        &mut self,
        texture: &Texture<'_>,
        dst: Rect,
        insets: NineSlice,
        options: BlitOptions,
    ) {
        if self
            .poll_blit_nine_slice_with(texture, dst, insets, options)
            .is_pending()
        {
            self.fail(RenderError::ResourcePending);
        }
    }

    pub(crate) fn poll_blit_nine_slice_with(
        &mut self,
        texture: &Texture<'_>,
        dst: Rect,
        insets: NineSlice,
        options: BlitOptions,
    ) -> Poll<()> {
        if self.error.is_some()
            || scale_opa(options.opa, self.opacity) == 0
            || dst.w <= Fixed::ZERO
            || dst.h <= Fixed::ZERO
        {
            return Poll::Ready(());
        }
        let src = match texture.validate_src_rect(options.src_rect) {
            Ok(rect) => rect,
            Err(error) => {
                self.fail(error);
                return Poll::Ready(());
            }
        };

        let transform = options.transform.unwrap_or(self.transform);
        let aligned = !self.projective_active
            && matches!(
                transform.classify(),
                crate::types::TransformClass::Identity | crate::types::TransformClass::Translate
            );
        let _pinned = match texture.pre_poll_source_region(
            src,
            !aligned,
            &mut Context::from_waker(self.waker),
        ) {
            Poll::Pending => {
                self.resource_pending = true;
                return Poll::Pending;
            }
            Poll::Ready(Err(error)) => {
                self.fail(error);
                return Poll::Ready(());
            }
            Poll::Ready(Ok(guard)) => guard,
        };

        let (sx0, sy0, sx1, sy1) = src.pixel_bounds();
        let sw = sx1 - sx0;
        let sh = sy1 - sy0;
        let (sl, sr) = snap_source_insets(insets.left, insets.right, sw);
        let (st, sb) = snap_source_insets(insets.top, insets.bottom, sh);

        let (dl, dr) = if sl + sr >= sw {
            let left = Fixed::from_bits(
                ((i64::from(dst.w.to_bits()) * i64::from(sl) + i64::from(sw) / 2) / i64::from(sw))
                    as i32,
            );
            (left, dst.w - left)
        } else {
            scale_insets(Fixed::from_int(sl), Fixed::from_int(sr), dst.w)
        };
        let (dt, db) = if st + sb >= sh {
            let top = Fixed::from_bits(
                ((i64::from(dst.h.to_bits()) * i64::from(st) + i64::from(sh) / 2) / i64::from(sh))
                    as i32,
            );
            (top, dst.h - top)
        } else {
            scale_insets(Fixed::from_int(st), Fixed::from_int(sb), dst.h)
        };

        let sx = [sx0, sx0 + sl, sx1 - sr, sx1];
        let sy = [sy0, sy0 + st, sy1 - sb, sy1];
        let dx = [dst.x, dst.x + dl, dst.x + dst.w - dr, dst.x + dst.w];
        let dy = [dst.y, dst.y + dt, dst.y + dst.h - db, dst.y + dst.h];

        let use_quad = !aligned && !self.projective_active;

        for row in 0..3 {
            let sh_slice = sy[row + 1] - sy[row];
            let dh_slice = dy[row + 1] - dy[row];
            if sh_slice <= 0 || dh_slice <= Fixed::ZERO {
                continue;
            }
            for col in 0..3 {
                let sw_slice = sx[col + 1] - sx[col];
                let dw_slice = dx[col + 1] - dx[col];
                if sw_slice <= 0 || dw_slice <= Fixed::ZERO {
                    continue;
                }
                let slice_dst = Rect::new(dx[col], dy[row], dw_slice, dh_slice);
                let quad = if use_quad {
                    let q = transform.apply_rect(slice_dst);
                    if !quad_has_area(&q) {
                        continue;
                    }
                    Some(q)
                } else {
                    None
                };
                let command = DrawCommand::Blit {
                    pos: Point::new(dx[col], dy[row]),
                    size: Point::new(dw_slice, dh_slice),
                    transform,
                    quad,
                    texture,
                    src_rect: Some(Rect::new(sx[col], sy[row], sw_slice, sh_slice)),
                    opa: options.opa,
                    radius: Fixed::ZERO,
                    composite: options.composite,
                };
                if self.poll_draw(&command).is_pending() {
                    return Poll::Pending;
                }
                if self.error.is_some() {
                    return Poll::Ready(());
                }
            }
        }
        Poll::Ready(())
    }

    /// Prepare and submit a command. Pending leaves this command unsubmitted and permits drawing a fallback; source readiness invalidates the View. A real error is retained even when the caller ignores the result.
    pub fn poll_draw(&mut self, command: &DrawCommand<'_>) -> Poll<Result<(), RenderError>> {
        self.poll_draw_clipped(command, *self.clip)
    }

    fn poll_draw_clipped(
        &mut self,
        command: &DrawCommand<'_>,
        clip: Rect,
    ) -> Poll<Result<(), RenderError>> {
        self.poll_draw_request_inner(command, clip, None)
    }

    #[inline(never)]
    fn poll_draw_request_inner(
        &mut self,
        command: &DrawCommand<'_>,
        clip: Rect,
        text_run: Option<TextRunIdentity>,
    ) -> Poll<Result<(), RenderError>> {
        if let Some(error) = self.error {
            return Poll::Ready(Err(error));
        }
        if text_run.is_none()
            && matches!(command, DrawCommand::PushClip { .. } | DrawCommand::PopClip)
        {
            self.fail(RenderError::InvalidScope);
            return Poll::Ready(Err(RenderError::InvalidScope));
        }
        let Some(clip) = self.clip.intersect(&clip) else {
            return Poll::Ready(Ok(()));
        };
        if self.opacity != 255 {
            return self.poll_draw_modulated(command, clip, text_run);
        }
        let result = self.renderer.poll_draw_request(
            DrawRequest::new(command, clip),
            text_run,
            &mut Context::from_waker(self.waker),
        );
        match result {
            Poll::Pending => self.resource_pending = true,
            Poll::Ready(result) => self.retain_error(result),
        }
        result
    }

    #[cold]
    #[inline(never)]
    fn poll_draw_modulated(
        &mut self,
        command: &DrawCommand<'_>,
        clip: Rect,
        text_run: Option<TextRunIdentity>,
    ) -> Poll<Result<(), RenderError>> {
        let modulated = modulate_command(command, self.opacity);
        let cmd = match &modulated {
            ModulatedCommand::Unchanged => command,
            ModulatedCommand::Skip => return Poll::Ready(Ok(())),
            ModulatedCommand::Modulated(cmd) => cmd,
        };
        let result = self.renderer.poll_draw_request(
            DrawRequest::new(cmd, clip),
            text_run,
            &mut Context::from_waker(self.waker),
        );
        match result {
            Poll::Pending => self.resource_pending = true,
            Poll::Ready(result) => self.retain_error(result),
        }
        result
    }

    /// Draw inside a path clip, using the renderer's software scope when native path clipping is unavailable. The callback borrows the scope's drawing context and executes at most once.
    ///
    /// The body is skipped when entering the clip fails. If drawing the body fails, the matching pop still runs and the first failure is retained.
    pub fn with_clip_path(
        &mut self,
        path: &Path,
        transform: Transform,
        fill_rule: FillRule,
        body: impl FnOnce(&mut PaintCtx<'_>),
    ) {
        if self.error.is_some() {
            return;
        }

        let clip = *self.clip;
        let push = DrawCommand::PushClip {
            path,
            transform,
            fill_rule,
        };
        let region = match self.renderer.route(&DrawRequest::new(&push, clip)) {
            Ok(RenderRoute::Native) => {
                self.draw_clip_scope(&push, body);
                return;
            }
            Ok(RenderRoute::ExactFallback(region)) => Ok(region),
            Err(RenderError::Unsupported(RenderFeature::PathClip)) => {
                self.renderer.plan_scope(&clip)
            }
            Err(error) => Err(error),
        };
        match region {
            Ok(region) => self.draw_software_clip_scope(region, &push, body),
            Err(error) => self.fail(error),
        }
    }

    fn draw_clip_scope(&mut self, push: &DrawCommand<'_>, body: impl FnOnce(&mut PaintCtx<'_>)) {
        let clip = *self.clip;
        let result = self.renderer.draw_request(&DrawRequest::new(push, clip));
        self.retain_error(result);
        if self.error.is_some() {
            return;
        }

        body(self);

        let result = self
            .renderer
            .draw_request(&DrawRequest::new(&DrawCommand::PopClip, clip));
        self.retain_error(result);
    }

    fn draw_software_clip_scope(
        &mut self,
        region: FallbackRegion,
        push: &DrawCommand<'_>,
        body: impl FnOnce(&mut PaintCtx<'_>),
    ) {
        let mut body = Some(body);
        let mut error = None;
        let result = self.renderer.render_scope(region, &mut |renderer| {
            let body = body.take().ok_or(RenderError::InvalidScope)?;
            let mut paint = PaintCtx {
                renderer,
                style: self.style,
                parent_typography: self.parent_typography,
                line_height: self.line_height,
                rect: self.rect,
                clip: self.clip,
                transform: self.transform,
                quad: self.quad,
                state: self.state,
                background_handled: self.background_handled,
                error: None,
                workspace: self.workspace,
                layout_offset: self.layout_offset,
                frame_request: self.frame_request,
                query_reads_global: self.query_reads_global,
                waker: self.waker,
                resource_pending: self.resource_pending,
                opacity: self.opacity,
                border_radius: self.border_radius,
                projective_active: self.projective_active,
                text_clip: self.text_clip,
                view_data: self.view_data,
            };
            paint.draw_clip_scope(push, body);
            self.background_handled = paint.background_handled;
            self.frame_request = paint.frame_request;
            self.query_reads_global = paint.query_reads_global;
            self.resource_pending = paint.resource_pending;
            error = paint.error;
            error.map_or(Ok(()), Err)
        });
        if let Some(error) = error {
            self.fail(error);
        }
        self.retain_error(result.map(|_| ()));
    }

    /// Replay borrowed scene operations and retain the first failure.
    pub fn replay(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
    ) {
        self.replay_transformed(ops, resolver, Transform::IDENTITY);
    }

    /// Replay borrowed scene operations under one shared root transform without
    /// cloning or re-wrapping `ops`.
    pub fn replay_transformed(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
        transform: Transform,
    ) {
        let mut frames = [crate::render::scene::replay::ReplayFrame::EMPTY; 8];
        let mut routes = [crate::render::scene::replay::ReplayPlan::EMPTY; 8];
        let mut scopes = [crate::render::scene::replay::ReplayScopePlan::EMPTY; 8];
        self.replay_transformed_with_scratch(
            ops,
            resolver,
            transform,
            crate::render::scene::replay::ReplayScratch::new(&mut frames, &mut routes, &mut scopes),
        );
    }

    /// Replay a scene using caller-owned group frames.
    pub fn replay_with_workspace(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
        frames: &mut [crate::render::scene::replay::ReplayFrame],
    ) {
        if self.error.is_some() {
            return;
        }
        let mut routes = [crate::render::scene::replay::ReplayPlan::EMPTY; 8];
        let mut scopes = [crate::render::scene::replay::ReplayScopePlan::EMPTY; 8];
        self.replay_with_scratch(
            ops,
            resolver,
            crate::render::scene::replay::ReplayScratch::new(frames, &mut routes, &mut scopes),
        );
    }

    /// Replay a scene with caller-owned storage for isolated groups.
    pub fn replay_with_rgba(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
        rgba: &mut [u8],
    ) {
        let mut frames = [crate::render::scene::replay::ReplayFrame::EMPTY; 8];
        let mut routes = [crate::render::scene::replay::ReplayPlan::EMPTY; 8];
        let mut scopes = [crate::render::scene::replay::ReplayScopePlan::EMPTY; 8];
        self.replay_with_scratch(
            ops,
            resolver,
            crate::render::scene::replay::ReplayScratch::new(&mut frames, &mut routes, &mut scopes)
                .with_rgba(rgba),
        );
    }

    /// Replay borrowed scene operations under one shared root transform.
    pub fn replay_transformed_with_rgba(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
        transform: Transform,
        rgba: &mut [u8],
    ) {
        let mut frames = [crate::render::scene::replay::ReplayFrame::EMPTY; 8];
        let mut routes = [crate::render::scene::replay::ReplayPlan::EMPTY; 8];
        let mut scopes = [crate::render::scene::replay::ReplayScopePlan::EMPTY; 8];
        self.replay_transformed_with_scratch(
            ops,
            resolver,
            transform,
            crate::render::scene::replay::ReplayScratch::new(&mut frames, &mut routes, &mut scopes)
                .with_rgba(rgba),
        );
    }

    /// Replay a scene using caller-owned group, route, and scope storage.
    pub fn replay_with_scratch(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
        scratch: crate::render::scene::replay::ReplayScratch<'_>,
    ) {
        self.replay_transformed_with_scratch(ops, resolver, Transform::IDENTITY, scratch);
    }

    /// Replay borrowed scene operations under one shared root transform and
    /// caller-owned replay storage.
    pub fn replay_transformed_with_scratch(
        &mut self,
        ops: &[crate::render::scene::SceneOp],
        resolver: &dyn crate::render::scene::replay::SceneResolver,
        transform: Transform,
        scratch: crate::render::scene::replay::ReplayScratch<'_>,
    ) {
        if self.error.is_some() || self.opacity == 0 {
            return;
        }
        self.error = crate::render::scene::replay::replay_scene_with_root(
            ops,
            self.renderer,
            self.clip,
            resolver,
            scratch.with_waker(self.waker),
            crate::render::scene::replay::ReplayFrame::with_transform_and_alpha(
                transform,
                self.opacity,
            ),
        )
        .err()
        .map(Self::replay_error);
        self.resource_pending |= self.error == Some(RenderError::ResourcePending);
    }

    pub(super) fn replay_error(error: crate::render::scene::replay::ReplayError) -> RenderError {
        match error {
            crate::render::scene::replay::ReplayError::Render(error) => error,
            crate::render::scene::replay::ReplayError::Bounds(
                crate::render::scene::bbox::BoundsError::ProjectiveGroup,
            ) => {
                RenderError::Unsupported(crate::render::renderer::RenderFeature::ProjectiveGeometry)
            }
            crate::render::scene::replay::ReplayError::Bounds(
                crate::render::scene::bbox::BoundsError::GlyphInk,
            ) => RenderError::Unsupported(crate::render::renderer::RenderFeature::TextInkBounds),
            crate::render::scene::replay::ReplayError::Bounds(
                crate::render::scene::bbox::BoundsError::InsufficientWorkspace { .. },
            ) => RenderError::MissingWorkspace,
            crate::render::scene::replay::ReplayError::GroupOpacityNeedsOffscreen => {
                RenderError::MissingWorkspace
            }
            crate::render::scene::replay::ReplayError::InsufficientWorkspace {
                required,
                available,
            } => RenderError::InsufficientWorkspace {
                required_bytes: required.saturating_mul(core::mem::size_of::<
                    crate::render::scene::replay::ReplayFrame,
                >()),
                capacity_bytes: available.saturating_mul(core::mem::size_of::<
                    crate::render::scene::replay::ReplayFrame,
                >()),
            },
            crate::render::scene::replay::ReplayError::InsufficientScopePlans {
                required,
                available,
            } => RenderError::InsufficientWorkspace {
                required_bytes: required.saturating_mul(core::mem::size_of::<
                    crate::render::scene::replay::ReplayScopePlan,
                >()),
                capacity_bytes: available.saturating_mul(core::mem::size_of::<
                    crate::render::scene::replay::ReplayScopePlan,
                >()),
            },
            crate::render::scene::replay::ReplayError::UnresolvedFont
            | crate::render::scene::replay::ReplayError::UnresolvedTexture => {
                RenderError::InvalidTexture
            }
            _ => RenderError::InvalidGeometry,
        }
    }

    pub(crate) fn sample_target_region(&mut self, rect: Rect) -> Option<Texture<'static>> {
        if self.error.is_some() {
            return None;
        }

        let result = self.renderer.prepare_readback(&rect);
        self.retain_error(result);
        if self.error.is_some() {
            return None;
        }

        match self.renderer.sample_target_region(&rect) {
            Ok(texture) => texture,
            Err(error) => {
                self.fail(error);
                None
            }
        }
    }

    pub(crate) fn recycle_sampled_target(&mut self, texture: Texture<'static>) {
        self.renderer.recycle_sampled_target(texture);
    }

    pub(crate) fn draw_text_run(
        &mut self,
        command: &DrawCommand<'_>,
        clip: Rect,
        identity: TextRunIdentity,
    ) {
        if self
            .poll_draw_request_inner(command, clip, Some(identity))
            .is_pending()
        {
            self.fail(RenderError::ResourcePending);
        }
    }

    /// Records the first error encountered while preparing or drawing this View. Subsequent draws skip submission and the render walker receives the failure.
    pub fn fail(&mut self, error: RenderError) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    pub(crate) fn error(&self) -> Option<RenderError> {
        self.error
    }

    fn retain_error(&mut self, result: Result<(), RenderError>) {
        if let Err(error) = result {
            self.fail(error);
        }
    }
}

enum ModulatedCommand<'a> {
    Unchanged,
    Skip,
    Modulated(DrawCommand<'a>),
}

#[inline]
fn scale_opa(opa: u8, factor: u8) -> u8 {
    ((u16::from(opa) * u16::from(factor) + 127) / 255) as u8
}

#[inline]
fn modulate_command<'a>(command: &DrawCommand<'a>, factor: u8) -> ModulatedCommand<'a> {
    if factor == 255 {
        return ModulatedCommand::Unchanged;
    }
    let mut cmd = *command;
    let opa = match &mut cmd {
        DrawCommand::Fill { opa, .. }
        | DrawCommand::Border { opa, .. }
        | DrawCommand::GlyphRun { opa, .. }
        | DrawCommand::PosedGlyphRun { opa, .. }
        | DrawCommand::Line { opa, .. }
        | DrawCommand::Arc { opa, .. }
        | DrawCommand::Blit { opa, .. }
        | DrawCommand::FillPath { opa, .. }
        | DrawCommand::StrokePath { opa, .. } => opa,
        DrawCommand::PushClip { .. } | DrawCommand::PopClip | DrawCommand::ApplyBlur { .. } => {
            return ModulatedCommand::Unchanged;
        }
    };
    *opa = scale_opa(*opa, factor);
    if *opa == 0 {
        ModulatedCommand::Skip
    } else {
        ModulatedCommand::Modulated(cmd)
    }
}
