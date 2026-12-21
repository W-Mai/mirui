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
            view_data: 0,
        }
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

        if let Some(format) = self.renderer.offscreen_format()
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

    /// Blit a texel sub-rectangle (`src_rect`) of `texture` into logical `dst`.
    ///
    /// Uses this view's current transform, `SourceOver` compositing, and `opa`.
    /// Performs zero heap allocations.
    pub fn blit_subrect(&mut self, texture: &Texture<'_>, src_rect: Rect, dst: Rect, opa: u8) {
        if opa == 0 || dst.w <= Fixed::ZERO || dst.h <= Fixed::ZERO {
            return;
        }
        self.draw(&DrawCommand::Blit {
            pos: Point::new(dst.x, dst.y),
            size: Point::new(dst.w, dst.h),
            transform: self.transform,
            quad: None,
            texture,
            src_rect: Some(src_rect),
            opa,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        });
    }

    /// Tile `texture` (or `src_rect` when `Some`) repeatedly across logical `dst`
    /// with each tile sized to `tile_size`, clipping cleanly at `dst` edges.
    ///
    /// Tile iteration is culled to the visible clip intersection for axis-aligned
    /// transforms and performs zero heap allocations across all render backends.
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
            src_rect,
            dst,
            tile_size,
            self.transform,
            opa,
            CompositeMode::SourceOver,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_tiled_with(
        &mut self,
        texture: &Texture<'_>,
        src_rect: Option<Rect>,
        dst: Rect,
        tile_size: Point,
        transform: Transform,
        opa: u8,
        composite: CompositeMode,
    ) {
        if self.error.is_some()
            || opa == 0
            || dst.w <= Fixed::ZERO
            || dst.h <= Fixed::ZERO
            || tile_size.x <= Fixed::ZERO
            || tile_size.y <= Fixed::ZERO
        {
            return;
        }
        let tile_w = tile_size.x;
        let tile_h = tile_size.y;
        let (tx, ty, aligned) = match transform.classify() {
            crate::types::TransformClass::Identity => (Fixed::ZERO, Fixed::ZERO, true),
            crate::types::TransformClass::Translate => (transform.tx, transform.ty, true),
            _ => (Fixed::ZERO, Fixed::ZERO, false),
        };
        let clip_rect = if aligned {
            let world_dst = Rect::new(dst.x + tx, dst.y + ty, dst.w, dst.h);
            let Some(visible) = world_dst.intersect(self.clip) else {
                return;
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
                return;
            }
            let c0 = (i64::from(vis_x0.to_bits()) / i64::from(tile_w.to_bits())) as i32;
            let c1 = ((i64::from(vis_x1.to_bits()) + i64::from(tile_w.to_bits()) - 1)
                / i64::from(tile_w.to_bits())) as i32;
            let r0 = (i64::from(vis_y0.to_bits()) / i64::from(tile_h.to_bits())) as i32;
            let r1 = ((i64::from(vis_y1.to_bits()) + i64::from(tile_h.to_bits()) - 1)
                / i64::from(tile_h.to_bits())) as i32;
            (c0.max(0), c1, r0.max(0), r1)
        } else {
            let c1 = ((i64::from(dst.w.to_bits()) + i64::from(tile_w.to_bits()) - 1)
                / i64::from(tile_w.to_bits())) as i32;
            let r1 = ((i64::from(dst.h.to_bits()) + i64::from(tile_h.to_bits()) - 1)
                / i64::from(tile_h.to_bits())) as i32;
            (0, c1, 0, r1)
        };
        for row in row0..row1 {
            let y = dst.y + Fixed::from_bits(tile_h.to_bits().saturating_mul(row));
            for col in col0..col1 {
                let x = dst.x + Fixed::from_bits(tile_w.to_bits().saturating_mul(col));
                self.draw_clipped(
                    &DrawCommand::Blit {
                        pos: Point::new(x, y),
                        size: tile_size,
                        transform,
                        quad: None,
                        texture,
                        src_rect,
                        opa,
                        radius: Fixed::ZERO,
                        composite,
                    },
                    clip_rect,
                );
                if self.error.is_some() {
                    return;
                }
            }
        }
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
            src_rect,
            dst,
            insets,
            self.transform,
            opa,
            CompositeMode::SourceOver,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn blit_nine_slice_with(
        &mut self,
        texture: &Texture<'_>,
        src_rect: Option<Rect>,
        dst: Rect,
        insets: NineSlice,
        transform: Transform,
        opa: u8,
        composite: CompositeMode,
    ) {
        if self.error.is_some() || opa == 0 || dst.w <= Fixed::ZERO || dst.h <= Fixed::ZERO {
            return;
        }
        let src = src_rect.unwrap_or_else(|| Rect::new(0, 0, texture.width, texture.height));
        let (sx0, sy0, sx1, sy1) = src.pixel_bounds();
        let sw = (sx1 - sx0).max(0);
        let sh = (sy1 - sy0).max(0);
        if sw == 0 || sh == 0 {
            return;
        }

        let sl = i32::from(insets.left).min(sw);
        let sr = i32::from(insets.right).min(sw - sl);
        let st = i32::from(insets.top).min(sh);
        let sb = i32::from(insets.bottom).min(sh - st);

        let raw_dl = Fixed::from_int(sl);
        let raw_dr = Fixed::from_int(sr);
        let (dl, dr) = if raw_dl + raw_dr > dst.w && raw_dl + raw_dr > Fixed::ZERO {
            let scale = dst.w / (raw_dl + raw_dr);
            let left = raw_dl * scale;
            (left, dst.w - left)
        } else {
            (raw_dl, raw_dr)
        };

        let raw_dt = Fixed::from_int(st);
        let raw_db = Fixed::from_int(sb);
        let (dt, db) = if raw_dt + raw_db > dst.h && raw_dt + raw_db > Fixed::ZERO {
            let scale = dst.h / (raw_dt + raw_db);
            let top = raw_dt * scale;
            (top, dst.h - top)
        } else {
            (raw_dt, raw_db)
        };

        let sx = [sx0, sx0 + sl, sx1 - sr, sx1];
        let sy = [sy0, sy0 + st, sy1 - sb, sy1];
        let dx = [dst.x, dst.x + dl, dst.x + dst.w - dr, dst.x + dst.w];
        let dy = [dst.y, dst.y + dt, dst.y + dst.h - db, dst.y + dst.h];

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
                self.draw(&DrawCommand::Blit {
                    pos: Point::new(dx[col], dy[row]),
                    size: Point::new(dw_slice, dh_slice),
                    transform,
                    quad: None,
                    texture,
                    src_rect: Some(Rect::new(sx[col], sy[row], sw_slice, sh_slice)),
                    opa,
                    radius: Fixed::ZERO,
                    composite,
                });
                if self.error.is_some() {
                    return;
                }
            }
        }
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
        if let Some(error) = self.error {
            return Poll::Ready(Err(error));
        }
        if matches!(command, DrawCommand::PushClip { .. } | DrawCommand::PopClip) {
            self.fail(RenderError::InvalidScope);
            return Poll::Ready(Err(RenderError::InvalidScope));
        }
        if let Some(clip) = self.clip.intersect(&clip) {
            let modulated = modulate_command(command, self.opacity);
            let cmd = match &modulated {
                ModulatedCommand::Unchanged => command,
                ModulatedCommand::Skip => return Poll::Ready(Ok(())),
                ModulatedCommand::Modulated(cmd) => cmd,
            };
            let request = DrawRequest::new(cmd, clip);
            let result = self.renderer.poll_draw_request(
                request,
                None,
                &mut Context::from_waker(self.waker),
            );
            match result {
                Poll::Pending => self.resource_pending = true,
                Poll::Ready(result) => self.retain_error(result),
            }
            return result;
        }
        Poll::Ready(Ok(()))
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
        if self.error.is_some() {
            return;
        }
        let Some(clip) = self.clip.intersect(&clip) else {
            return;
        };
        let modulated = modulate_command(command, self.opacity);
        let cmd = match &modulated {
            ModulatedCommand::Unchanged => command,
            ModulatedCommand::Skip => return,
            ModulatedCommand::Modulated(cmd) => cmd,
        };
        let request = DrawRequest::new(cmd, clip);
        let result = self.renderer.poll_draw_request(
            request,
            Some(identity),
            &mut Context::from_waker(self.waker),
        );
        match result {
            Poll::Pending => {
                self.resource_pending = true;
                self.fail(RenderError::ResourcePending);
            }
            Poll::Ready(result) => self.retain_error(result),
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
