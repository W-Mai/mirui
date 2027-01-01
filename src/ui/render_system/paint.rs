use super::damage::{planned_visual_bounds, resolve_widget_state};
use super::layout::{LayoutSnapshot, build_snapshot_tree, reset_paint_preparation};
use super::{output_plan, prepared_paint, prepared_paint::PreparedPaint};
use crate::core::reactive::PaintRequestScope;
use crate::ecs::{Entity, World};
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::font::{FontStack, FontToken};
use crate::render::renderer::{DrawRequest, FallbackRegion, RenderError, RenderRoute, Renderer};
use crate::render::texture::Texture;
use crate::render::{BackendTarget, PlaneLayout, TargetPlan};
use crate::types::{Fixed, Point, Rect, Transform, Transform3D, Viewport};
use crate::ui::geometry::transformed_clip_bounds;
use crate::ui::layout::{LayoutStyleReader, SnapshotNode, SnapshotTree, compute_snapshot_layout};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::view::{FrameRequest, PaintCtx, ViewRegistry};
use crate::ui::{self, Outputs, Style, WidgetTexture};
use alloc::{boxed::Box, vec::Vec};

pub(crate) struct ScopedRenderer<'a> {
    physical_clip: Option<crate::types::PhysicalRect>,
    inner: &'a mut dyn Renderer,
    transform: Option<&'a Transform3D>,
}

impl<'a> ScopedRenderer<'a> {
    pub(crate) fn new(
        inner: &'a mut dyn Renderer,
        transform: &'a Transform3D,
        physical_clip: Option<crate::types::PhysicalRect>,
    ) -> Self {
        Self {
            inner,
            transform: (!transform.is_identity()).then_some(transform),
            physical_clip,
        }
    }

    fn apply_scope(&self, request: &mut DrawRequest<'_, '_>) {
        request.physical_clip = match (self.physical_clip, request.physical_clip) {
            (Some(left), Some(right)) => Some(
                left.intersection(right)
                    .unwrap_or(crate::types::PhysicalRect::EMPTY),
            ),
            (left, right) => left.or(right),
        };
        if let Some(transform) = self.transform {
            request.projective = transform.compose(&request.projective);
        }
    }
}

impl Renderer for ScopedRenderer<'_> {
    fn software_rasterizer(&self) -> crate::render::SwRasterizer {
        self.inner.software_rasterizer()
    }

    type TargetState = ();

    fn poll_draw_request(
        &mut self,
        mut request: DrawRequest<'_, '_>,
        text_run: Option<crate::render::TextRunIdentity>,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<(), RenderError>> {
        self.apply_scope(&mut request);
        self.inner.poll_draw_request(request, text_run, cx)
    }

    fn plan_target(&self, layout: PlaneLayout) -> Result<Option<TargetPlan>, RenderError> {
        self.inner.plan_target(layout)
    }

    fn can_reuse_target(
        &self,
        target: &dyn BackendTarget,
        plan: &TargetPlan,
    ) -> Result<bool, RenderError> {
        self.inner.can_reuse_target(target, plan)
    }

    fn create_target(&mut self, plan: &TargetPlan) -> Result<Box<dyn BackendTarget>, RenderError> {
        self.inner.create_target(plan)
    }

    fn with_target(
        &mut self,
        target: &mut dyn BackendTarget,
        viewport: Viewport,
        update: crate::render::TargetUpdate,
        workspace: &mut [u8],
        body: &mut dyn FnMut(&mut dyn Renderer) -> Result<(), RenderError>,
    ) -> Result<(), RenderError> {
        self.inner
            .with_target(target, viewport, update, workspace, body)
    }

    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        let mut request = *request;
        self.apply_scope(&mut request);
        self.inner.route(&request)
    }

    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        self.inner.submit(draw)
    }

    fn submit_text_run(
        &mut self,
        draw: &::mirui::render::PreparedDraw<'_>,
        identity: crate::render::renderer::TextRunIdentity,
    ) -> Result<(), RenderError> {
        self.inner.submit_text_run(draw, identity)
    }

    fn prepare<'data>(
        &mut self,
        mut request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<crate::render::PreparedDraw<'data>, RenderError>> {
        self.apply_scope(&mut request);
        self.inner.prepare(request, route, cx)
    }

    fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
        self.inner.flush()
    }

    fn output_scale(&self) -> Fixed {
        self.inner.output_scale()
    }

    fn preferred_target_format(&self) -> Option<crate::render::texture::ColorFormat> {
        self.inner.preferred_target_format()
    }

    fn plan_scope(&self, bounds: &Rect) -> Result<FallbackRegion, RenderError> {
        self.inner.plan_scope(bounds)
    }

    fn render_scope(
        &mut self,
        region: FallbackRegion,
        draw: &mut dyn FnMut(&mut dyn Renderer) -> Result<(), RenderError>,
    ) -> Result<bool, RenderError> {
        let transform = self.transform;
        let physical_clip = self.physical_clip;
        self.inner.render_scope(region, &mut |local| {
            let mut projected = ScopedRenderer {
                inner: local,
                transform,
                physical_clip,
            };
            draw(&mut projected)
        })
    }

    fn prepare_readback(&mut self, src: &Rect) -> Result<(), RenderError> {
        self.inner.prepare_readback(src)
    }

    fn read_target_region(&self, src: &Rect, dst: &mut Texture) -> Result<(), RenderError> {
        self.inner.read_target_region(src, dst)
    }

    fn sample_target_region(&self, src: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
        self.inner.sample_target_region(src)
    }

    fn recycle_sampled_target(&mut self, texture: Texture<'static>) {
        self.inner.recycle_sampled_target(texture);
    }
}

/// Disabled (subtree) > Errored (self) > Pressed > Hovered > Enabled.
pub(super) fn rects_intersect(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
}

pub(crate) fn count_nodes(tree: &SnapshotTree, node_idx: u32) -> usize {
    tree.subtree_count(node_idx)
}

fn skip_subtree(
    tree: &SnapshotTree,
    node_idx: u32,
    index: &mut usize,
    preparation: Option<&PreparedPaint>,
    plan: Option<&output_plan::TexturePlan>,
) {
    if tree.get(node_idx).is_none_or(SnapshotNode::is_leaf) {
        *index += 1;
        return;
    }
    *index = preparation
        .and_then(|prepared| prepared.subtree_end(*index))
        .or_else(|| plan.and_then(|plan| plan.subtree_end(*index)))
        .unwrap_or_else(|| *index + count_nodes(tree, node_idx));
}

#[inline]
fn skip_culled_subtree(
    tree: &SnapshotTree,
    node_idx: u32,
    index: &mut usize,
    preparation: Option<&PreparedPaint>,
    plan: Option<&output_plan::TexturePlan>,
) {
    #[cfg(feature = "perf")]
    let probe_before = *index;
    skip_subtree(tree, node_idx, index, preparation, plan);
    #[cfg(feature = "perf")]
    crate::core::perf::probe_add_render_skipped_nodes((*index).saturating_sub(probe_before) as u32);
}

/// Read-only component storages resolved once per draw walk, replacing
/// per-node `World::get`/`World::storage` hash probes in the draw tree walk.
struct DrawStorages<'a> {
    vis: ui::branch::VisibilityLookup<'a>,
    parents: Option<&'a crate::ecs::SparseSet<ui::Parent>>,
    styles: Option<&'a crate::ecs::SparseSet<Style>>,
    scrolls: Option<&'a crate::ecs::SparseSet<crate::input::event::scroll::ScrollOffset>>,
    fallbacks: Option<&'a crate::ecs::SparseSet<crate::ui::offscreen::CompositeFallback>>,
    texts: Option<&'a crate::ecs::SparseSet<crate::ui::widgets::Text>>,
    text_paths: Option<&'a crate::ecs::SparseSet<crate::text::TextPath>>,
    opacities: Option<&'a crate::ecs::SparseSet<ui::NodeOpacity>>,
    border_radii: Option<&'a crate::ecs::SparseSet<ui::ComputedBorderRadius>>,
}

impl<'a> DrawStorages<'a> {
    fn new(world: &'a World) -> Self {
        Self {
            vis: ui::branch::VisibilityLookup::new(world),
            parents: world.storage::<ui::Parent>(),
            styles: world.storage::<Style>(),
            scrolls: world.storage::<crate::input::event::scroll::ScrollOffset>(),
            fallbacks: world.storage::<crate::ui::offscreen::CompositeFallback>(),
            texts: world.storage::<crate::ui::widgets::Text>(),
            text_paths: world.storage::<crate::text::TextPath>(),
            opacities: world.storage::<ui::NodeOpacity>(),
            border_radii: world.storage::<ui::ComputedBorderRadius>(),
        }
    }

    #[inline]
    fn border_radius(&self, entity: Entity, style: &Style) -> Fixed {
        self.border_radii
            .and_then(|radii| radii.get(entity))
            .map_or(style.border_radius, |computed| computed.0)
    }
}

#[derive(Clone, Copy)]
struct FramePaintEnv<'a> {
    registry: Option<&'a ViewRegistry>,
    has_exits: bool,
}

impl<'a> FramePaintEnv<'a> {
    fn capture(world: &'a World) -> Self {
        Self {
            registry: world.resource::<ViewRegistry>(),
            has_exits: world.component_count(core::any::TypeId::of::<crate::anim::Exiting>()) != 0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_children(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &World,
    env: FramePaintEnv<'_>,
    index: &mut usize,
    preparation: Option<&PreparedPaint>,
    plan: Option<&output_plan::TexturePlan>,
    mut draw: impl FnMut(u32, &mut usize) -> Result<(), RenderError>,
) -> Result<(), RenderError> {
    use crate::anim::{ExitCompletion, is_exiting_for};

    let Some(node) = tree.get(node_idx) else {
        return Ok(());
    };
    let child_count = node.child_count();
    let has_exits = env.has_exits && child_count > 1;
    let first_child = node.first_child;
    let cached_exit = |child_idx: u32| {
        is_exiting_for(
            world,
            tree.node(child_idx).entity,
            ExitCompletion::HideBranch,
        )
    };
    // A cached exit keeps its authored child position for layout and re-entry.
    // Defer only its paint, retaining the original indices into the paint plan.
    let mut deferred = None;
    for position in 0..child_count {
        let child_idx = first_child + position as u32;
        if has_exits && cached_exit(child_idx) {
            deferred.get_or_insert((position, *index));
            skip_subtree(tree, child_idx, index, preparation, plan);
        } else {
            draw(child_idx, index)?;
        }
    }
    if let Some((position, mut exit_index)) = deferred {
        for pos in position..child_count {
            let child_idx = first_child + pos as u32;
            if cached_exit(child_idx) {
                draw(child_idx, &mut exit_index)?;
            } else {
                skip_subtree(tree, child_idx, &mut exit_index, preparation, plan);
            }
        }
    }
    Ok(())
}

/// Recursively emit draw commands from the computed layout tree
#[allow(clippy::too_many_arguments)]
fn intersect_with_self(clip: &Rect, rect: &Rect) -> Rect {
    let cx = clip.x.max(rect.x);
    let cy = clip.y.max(rect.y);
    let cx2 = (clip.x + clip.w).min(rect.x + rect.w);
    let cy2 = (clip.y + clip.h).min(rect.y + rect.h);
    Rect {
        x: cx,
        y: cy,
        w: if cx2 > cx { cx2 - cx } else { Fixed::ZERO },
        h: if cy2 > cy { cy2 - cy } else { Fixed::ZERO },
    }
}

#[inline]
const fn combine_opacity(parent: u8, local: u8) -> u8 {
    if parent == 255 {
        local
    } else if local == 255 {
        parent
    } else {
        ((parent as u16 * local as u16 + 127) / 255) as u8
    }
}

const FRAME_PASS_EXITING: u8 = 1 << 0;
const FRAME_PUSHED_CLIP: u8 = 1 << 1;
const FRAME_PUSHED_TF: u8 = 1 << 2;
const FRAME_PUSHED_TF3D: u8 = 1 << 3;
const FRAME_PUSHED_TYPO: u8 = 1 << 4;
const FRAME_HAS_EXITS: u8 = 1 << 5;
const FRAME_HAS_POST_CHILDREN: u8 = 1 << 6;

static DEFAULT_FONT_STACK: FontStack = FontStack::new(FontToken::Default);

#[derive(Clone, Copy, PartialEq, Eq)]
struct StaticTypography {
    font_stack_owner: Option<Entity>,
    font_size: Option<u16>,
    text_color: ThemedColor,
}

impl StaticTypography {
    fn from_inherited_with(
        parents: Option<&crate::ecs::SparseSet<ui::Parent>>,
        styles: Option<&crate::ecs::SparseSet<Style>>,
        entity: Entity,
        style: &Style,
    ) -> Self {
        let mut font_stack_owner = style.font_stack.as_ref().map(|_| entity);
        let mut font_size = style.font_size;
        let mut text_color = style.text_color;
        if font_stack_owner.is_none() || font_size == ui::FontSize::Inherit || text_color.is_none()
        {
            let mut cur = entity;
            while let Some(parent) = parents.and_then(|p| p.get(cur)).map(|p| p.0) {
                cur = parent;
                if let Some(ancestor_style) = styles.and_then(|s| s.get(cur)) {
                    if font_stack_owner.is_none() && ancestor_style.font_stack.is_some() {
                        font_stack_owner = Some(cur);
                    }
                    if font_size == ui::FontSize::Inherit {
                        font_size = ancestor_style.font_size;
                    }
                    text_color = text_color.or(ancestor_style.text_color);
                    if font_stack_owner.is_some()
                        && font_size != ui::FontSize::Inherit
                        && text_color.is_some()
                    {
                        break;
                    }
                }
            }
        }
        Self {
            font_stack_owner,
            font_size: match font_size {
                ui::FontSize::Pixels(size) => Some(if size == 0 { 1 } else { size }),
                ui::FontSize::Inherit | ui::FontSize::Native => None,
            },
            text_color: text_color.unwrap_or(ThemedColor::Token(ColorToken::OnSurface)),
        }
    }

    fn with_parent(entity: Entity, style: &Style, parent: Option<Self>) -> Self {
        Self {
            font_stack_owner: if style.font_stack.is_some() {
                Some(entity)
            } else {
                parent.and_then(|p| p.font_stack_owner)
            },
            font_size: match style.font_size {
                ui::FontSize::Inherit => parent.and_then(|p| p.font_size),
                ui::FontSize::Native => None,
                ui::FontSize::Pixels(size) => Some(if size == 0 { 1 } else { size }),
            },
            text_color: style.text_color.unwrap_or_else(|| {
                parent.map_or(ThemedColor::Token(ColorToken::OnSurface), |p| p.text_color)
            }),
        }
    }

    #[inline]
    fn resolve_with<'a>(
        self,
        styles: Option<&'a crate::ecs::SparseSet<Style>>,
    ) -> ui::Typography<'a> {
        let font_stack = self
            .font_stack_owner
            .and_then(|owner| styles?.get(owner))
            .and_then(|style| style.font_stack.as_ref())
            .unwrap_or(&DEFAULT_FONT_STACK);
        ui::Typography {
            font_stack,
            font_size: self.font_size,
            text_color: self.text_color,
        }
    }
}

#[derive(Clone, Copy)]
struct PaintFrameState {
    child_clip: Rect,
    scroll_x: Fixed,
    scroll_y: Fixed,
    node_idx: u32,
    child_cursor: u32,
    deferred_pos: u32,
    deferred_idx: u32,
    opacity: u8,
    flags: u8,
}

impl PaintFrameState {
    const EMPTY: Self = Self {
        child_clip: Rect::ZERO,
        scroll_x: Fixed::ZERO,
        scroll_y: Fixed::ZERO,
        node_idx: 0,
        child_cursor: 0,
        deferred_pos: u32::MAX,
        deferred_idx: 0,
        opacity: 255,
        flags: 0,
    };
}

struct InlineStack<T: Copy, const N: usize> {
    inline: [T; N],
    len: usize,
    overflow: Vec<T>,
}

impl<T: Copy, const N: usize> InlineStack<T, N> {
    const fn new(empty: T) -> Self {
        Self {
            inline: [empty; N],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    fn clear(&mut self) {
        self.len = 0;
        self.overflow.clear();
    }

    fn trim_memory(&mut self) {
        self.len = 0;
        self.overflow = Vec::new();
    }

    #[inline]
    fn push(&mut self, value: T) {
        if self.len < N {
            self.inline[self.len] = value;
            self.len += 1;
        } else {
            self.overflow.push(value);
        }
    }

    #[inline]
    fn pop(&mut self) -> Option<T> {
        if let Some(value) = self.overflow.pop() {
            Some(value)
        } else if self.len > 0 {
            self.len -= 1;
            Some(self.inline[self.len])
        } else {
            None
        }
    }

    #[inline]
    fn last(&self) -> Option<&T> {
        if let Some(value) = self.overflow.last() {
            Some(value)
        } else if self.len > 0 {
            Some(&self.inline[self.len - 1])
        } else {
            None
        }
    }

    #[inline]
    fn last_mut(&mut self) -> Option<&mut T> {
        if let Some(value) = self.overflow.last_mut() {
            Some(value)
        } else if self.len > 0 {
            Some(&mut self.inline[self.len - 1])
        } else {
            None
        }
    }
}

#[derive(Clone, Copy)]
struct PostChildrenFrame {
    entity: Entity,
    node_pos: usize,
    shifted_rect: Rect,
    view_clip: Rect,
    layout_offset: Point,
    quad: Option<[Point; 4]>,
    opacity: u8,
    has_after_children: bool,
    overlay: Option<ui::style_view::EntityOverlay>,
}

/// Reusable scratch buffers for iterative tree painting.
///
/// Stored on [`crate::app::App`] so the paint walker keeps its call stack
/// bounded (`O(1)` stack depth) while reusing retained capacity across frames
/// with zero steady-state allocations and releasing it on memory warnings.
/// Keeping the first 8 tree frames inline also keeps standalone
/// [`render`] / [`render_region`] and offscreen capture walks allocation-free
/// on normal trees even immediately after [`Self::trim_memory`].
pub(crate) struct PaintWalkScratch {
    frames: InlineStack<PaintFrameState, 8>,
    transforms: InlineStack<Transform, 2>,
    transforms_3d: Vec<Transform3D>,
    typography: InlineStack<Option<StaticTypography>, 4>,
    follow_clips: InlineStack<Rect, 1>,
    post_children: Vec<PostChildrenFrame>,
}

impl PaintWalkScratch {
    pub(crate) const fn new() -> Self {
        Self {
            frames: InlineStack::new(PaintFrameState::EMPTY),
            transforms: InlineStack::new(Transform::IDENTITY),
            transforms_3d: Vec::new(),
            typography: InlineStack::new(None),
            follow_clips: InlineStack::new(Rect::ZERO),
            post_children: Vec::new(),
        }
    }

    #[inline]
    pub(crate) fn clear(&mut self) {
        self.frames.clear();
        self.transforms.clear();
        self.transforms_3d.clear();
        self.typography.clear();
        self.follow_clips.clear();
        self.post_children.clear();
    }

    pub(crate) fn trim_memory(&mut self) {
        self.frames.trim_memory();
        self.transforms.trim_memory();
        self.transforms_3d = Vec::new();
        self.typography.trim_memory();
        self.follow_clips.trim_memory();
        self.post_children = Vec::new();
    }
}

impl Default for PaintWalkScratch {
    fn default() -> Self {
        Self::new()
    }
}

#[inline]
fn is_cached_exit(world: &World, child: &SnapshotNode) -> bool {
    use crate::anim::{ExitCompletion, is_exiting_for};
    is_exiting_for(world, child.entity, ExitCompletion::HideBranch)
}

#[cold]
#[inline(never)]
fn unwind_paint_scratch(scratch: &mut PaintWalkScratch, renderer: &mut dyn Renderer) {
    while let Some(frame) = scratch.frames.pop() {
        let flags = frame.flags;
        if flags & FRAME_PUSHED_TYPO != 0 {
            let _ = scratch.typography.pop();
        }
        if flags & FRAME_HAS_POST_CHILDREN != 0 {
            let _ = scratch.post_children.pop();
        }
        if flags & FRAME_PUSHED_TF3D != 0 {
            let _ = scratch.transforms_3d.pop();
        }
        if flags & FRAME_PUSHED_TF != 0 {
            let _ = scratch.transforms.pop();
        }
        if flags & FRAME_PUSHED_CLIP != 0 {
            let clip_rect = scratch.follow_clips.pop().expect("balanced clip stack");
            let _ = ui::widgets::follow_bounds::clip::exit(renderer, clip_rect);
        }
    }
    scratch.clear();
}

struct WalkContext<'a> {
    tree: &'a SnapshotTree,
    world: &'a World,
    env: FramePaintEnv<'a>,
    entities: &'a [Entity],
    output_plan: Option<&'a output_plan::TexturePlan>,
    requests: &'a PaintRequestScope,
    preparation: Option<&'a PreparedPaint>,
    storages: &'a DrawStorages<'a>,
}

struct WalkRoot<'a> {
    clip: &'a Rect,
    offset_x: Fixed,
    offset_y: Fixed,
    parent_transform: &'a Transform,
    parent_transform_3d: &'a Transform3D,
    parent_typography: Option<StaticTypography>,
    parent_opacity: u8,
}

enum NodeStep {
    Done,
    Descend {
        child_clip: Rect,
        scroll_x: Fixed,
        scroll_y: Fixed,
        opacity: u8,
        child_typo: Option<StaticTypography>,
        has_post_children: bool,
    },
}

#[allow(clippy::too_many_arguments)]
fn draw_tree_offset(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &World,
    env: FramePaintEnv<'_>,
    entities: &[Entity],
    idx: &mut usize,
    renderer: &mut dyn Renderer,
    clip: &Rect,
    offset_x: Fixed,
    offset_y: Fixed,
    parent_transform: &Transform,
    parent_transform_3d: &Transform3D,
    output_plan: Option<&output_plan::TexturePlan>,
    requests: &PaintRequestScope,
    preparation: Option<&PreparedPaint>,
    scratch: &mut PaintWalkScratch,
    storages: &DrawStorages,
) -> Result<(), RenderError> {
    if tree.is_empty() {
        return Ok(());
    }
    if let Some(&entity) = entities.get(*idx)
        && ui::branch::is_hidden_in_tree_with(&storages.vis, storages.parents, entity)
    {
        skip_culled_subtree(tree, node_idx, idx, preparation, output_plan);
        return Ok(());
    }
    let parent_typography = entities.get(*idx).and_then(|entity| {
        let parent = storages
            .parents
            .and_then(|parents| parents.get(*entity))
            .map(|parent| parent.0)?;
        let style = storages.styles.and_then(|styles| styles.get(parent))?;
        Some(StaticTypography::from_inherited_with(
            storages.parents,
            storages.styles,
            parent,
            style,
        ))
    });
    let walk = WalkContext {
        tree,
        world,
        env,
        entities,
        output_plan,
        requests,
        preparation,
        storages,
    };
    let root = WalkRoot {
        clip,
        offset_x,
        offset_y,
        parent_transform,
        parent_transform_3d,
        parent_typography,
        parent_opacity: 255,
    };
    draw_visible_tree_offset(&walk, node_idx, idx, renderer, &root, scratch)
}

#[inline(never)]
fn draw_visible_tree_offset(
    walk: &WalkContext<'_>,
    root_idx: u32,
    idx: &mut usize,
    renderer: &mut dyn Renderer,
    root: &WalkRoot<'_>,
    scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    let tree = walk.tree;
    let world = walk.world;
    let env = walk.env;
    let entities = walk.entities;
    let output_plan = walk.output_plan;
    let preparation = walk.preparation;

    scratch.clear();
    if !root.parent_transform_3d.is_identity() {
        scratch.transforms_3d.push(*root.parent_transform_3d);
    }

    let mut cur_tf = *root.parent_transform;
    let mut cur_typo = root.parent_typography;
    let mut tf = Transform::IDENTITY;
    let mut tf_3d = Transform3D::IDENTITY;
    let mut current: Option<u32> = Some(root_idx);
    let mut error: Option<RenderError> = None;

    loop {
        if let Some(cur_idx) = current.take() {
            #[cfg(feature = "perf")]
            crate::core::perf::probe_render_node_entry();
            let (p_clip, p_off_x, p_off_y, p_opacity) = match scratch.frames.last() {
                None => (
                    *root.clip,
                    root.offset_x,
                    root.offset_y,
                    root.parent_opacity,
                ),
                Some(parent) => (
                    parent.child_clip,
                    parent.scroll_x,
                    parent.scroll_y,
                    parent.opacity,
                ),
            };

            let Some(&entity) = entities.get(*idx) else {
                continue;
            };
            let Some(cur_node) = tree.get(cur_idx) else {
                continue;
            };
            if output_plan.is_none()
                && let Some(prepared) = preparation
            {
                if let Some(bounds) = prepared.subtree_bounds(*idx) {
                    if bounds.w <= Fixed::ZERO
                        || bounds.h <= Fixed::ZERO
                        || !rects_intersect(&bounds, &p_clip)
                    {
                        skip_culled_subtree(tree, cur_idx, idx, preparation, output_plan);
                        continue;
                    }
                } else if cur_node.is_leaf()
                    && let Some(coverage) = prepared.get(*idx)
                    && !rects_intersect(&coverage.outer, &p_clip)
                {
                    *idx += 1;
                    #[cfg(feature = "perf")]
                    crate::core::perf::probe_add_render_skipped_nodes(1);
                    continue;
                }
            }

            let visibility = prepared_paint::visibility_with(
                world,
                entity,
                *idx,
                preparation,
                &walk.storages.vis,
            );
            if visibility == prepared_paint::PaintVisibility::Hidden {
                skip_culled_subtree(tree, cur_idx, idx, preparation, output_plan);
                continue;
            }

            let shifted_rect = Rect {
                x: cur_node.rect.x - p_off_x,
                y: cur_node.rect.y - p_off_y,
                w: cur_node.rect.w,
                h: cur_node.rect.h,
            };
            let cur_tf_3d = scratch
                .transforms_3d
                .last()
                .unwrap_or(&Transform3D::IDENTITY);
            prepared_paint::transforms_into(
                &cur_tf,
                cur_tf_3d,
                world,
                entity,
                &shifted_rect,
                *idx,
                preparation,
                &mut tf,
                &mut tf_3d,
            );

            let (node_clip, pushed_clip) =
                if visibility == prepared_paint::PaintVisibility::Unclipped {
                    (p_clip, false)
                } else {
                    match ui::widgets::follow_bounds::clip::enter(
                        world,
                        entity,
                        shifted_rect,
                        &tf,
                        &tf_3d,
                        renderer,
                        p_clip,
                    ) {
                        Ok(ui::widgets::follow_bounds::clip::ClipOutcome::Skip) => {
                            skip_culled_subtree(tree, cur_idx, idx, preparation, output_plan);
                            continue;
                        }
                        Ok(ui::widgets::follow_bounds::clip::ClipOutcome::Enter {
                            clip,
                            pushed_clip,
                        }) => (clip, pushed_clip),
                        Err(err) => {
                            skip_culled_subtree(tree, cur_idx, idx, preparation, output_plan);
                            error = Some(err);
                            break;
                        }
                    }
                };

            let step = enter_node_content(
                cur_idx,
                cur_node,
                entity,
                shifted_rect,
                &tf,
                &tf_3d,
                &node_clip,
                p_off_x,
                p_off_y,
                p_opacity,
                cur_typo,
                walk,
                idx,
                renderer,
                &mut scratch.post_children,
            );

            match step {
                Err(err) => {
                    if pushed_clip {
                        let _ = ui::widgets::follow_bounds::clip::exit(renderer, node_clip);
                    }
                    error = Some(err);
                    break;
                }
                Ok(NodeStep::Done) => {
                    if pushed_clip
                        && let Err(err) =
                            ui::widgets::follow_bounds::clip::exit(renderer, node_clip)
                    {
                        error = Some(err);
                        break;
                    }
                    continue;
                }
                Ok(NodeStep::Descend {
                    child_clip,
                    scroll_x,
                    scroll_y,
                    opacity,
                    child_typo,
                    has_post_children,
                }) => {
                    let mut flags = 0u8;
                    if pushed_clip {
                        flags |= FRAME_PUSHED_CLIP;
                        scratch.follow_clips.push(node_clip);
                    }
                    if tf != cur_tf {
                        flags |= FRAME_PUSHED_TF;
                        scratch.transforms.push(cur_tf);
                        cur_tf = tf;
                    }
                    let cur_tf_3d = scratch
                        .transforms_3d
                        .last()
                        .unwrap_or(&Transform3D::IDENTITY);
                    if tf_3d != *cur_tf_3d {
                        flags |= FRAME_PUSHED_TF3D;
                        scratch.transforms_3d.push(tf_3d);
                    }
                    if child_typo != cur_typo {
                        flags |= FRAME_PUSHED_TYPO;
                        scratch.typography.push(cur_typo);
                        cur_typo = child_typo;
                    }
                    if env.has_exits && cur_node.child_count() > 1 {
                        flags |= FRAME_HAS_EXITS;
                    }
                    if has_post_children {
                        flags |= FRAME_HAS_POST_CHILDREN;
                    }
                    scratch.frames.push(PaintFrameState {
                        child_clip,
                        scroll_x,
                        scroll_y,
                        node_idx: cur_idx,
                        child_cursor: 0,
                        deferred_pos: u32::MAX,
                        deferred_idx: 0,
                        opacity,
                        flags,
                    });
                }
            }
        }

        let Some(frame) = scratch.frames.last_mut() else {
            break;
        };
        let parent_node = tree.node(frame.node_idx);

        let has_exits = frame.flags & FRAME_HAS_EXITS != 0;
        let pass_exiting = frame.flags & FRAME_PASS_EXITING != 0;
        let child_count = parent_node.child_count();
        let first_child = parent_node.first_child;

        let mut next_child = None;
        while (frame.child_cursor as usize) < child_count {
            let pos = frame.child_cursor;
            frame.child_cursor += 1;
            let child_idx = first_child + pos;
            let child = tree.node(child_idx);
            if !pass_exiting {
                if has_exits && is_cached_exit(world, child) {
                    if frame.deferred_pos == u32::MAX {
                        frame.deferred_pos = pos;
                        frame.deferred_idx = *idx as u32;
                    }
                    skip_subtree(tree, child_idx, idx, preparation, output_plan);
                    continue;
                }
                next_child = Some(child_idx);
                break;
            } else {
                if is_cached_exit(world, child) {
                    next_child = Some(child_idx);
                    break;
                }
                skip_subtree(tree, child_idx, idx, preparation, output_plan);
            }
        }

        if let Some(child_idx) = next_child {
            current = Some(child_idx);
            continue;
        }

        if !pass_exiting && frame.deferred_pos != u32::MAX {
            frame.flags |= FRAME_PASS_EXITING;
            frame.child_cursor = frame.deferred_pos;
            *idx = frame.deferred_idx as usize;
            continue;
        }

        let flags = frame.flags;
        scratch.frames.pop();
        if flags & FRAME_PUSHED_TYPO != 0 {
            cur_typo = scratch.typography.pop().expect("balanced typography stack");
        }
        let post_err = if flags & FRAME_HAS_POST_CHILDREN != 0 {
            let post = scratch
                .post_children
                .pop()
                .expect("balanced post-children stack");
            let cur_tf_3d = scratch
                .transforms_3d
                .last()
                .unwrap_or(&Transform3D::IDENTITY);
            exit_node_post_children(post, &cur_tf, cur_tf_3d, cur_typo, walk, renderer).err()
        } else {
            None
        };
        if flags & FRAME_PUSHED_TF3D != 0 {
            let _ = scratch
                .transforms_3d
                .pop()
                .expect("balanced 3d transform stack");
        }
        if flags & FRAME_PUSHED_TF != 0 {
            cur_tf = scratch.transforms.pop().expect("balanced transform stack");
        }
        if flags & FRAME_PUSHED_CLIP != 0 {
            let clip_rect = scratch.follow_clips.pop().expect("balanced clip stack");
            let clip_err = ui::widgets::follow_bounds::clip::exit(renderer, clip_rect).err();
            if let Some(err) = post_err.or(clip_err) {
                error = Some(err);
                break;
            }
        } else if let Some(err) = post_err {
            error = Some(err);
            break;
        }
    }

    if let Some(err) = error {
        unwind_paint_scratch(scratch, renderer);
        return Err(err);
    }

    scratch.clear();
    Ok(())
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
#[cfg_attr(feature = "perf", mirui::trace_fn("draw.entity"))]
fn enter_node_content(
    node_idx: u32,
    node: &SnapshotNode,
    entity: Entity,
    shifted_rect: Rect,
    tf: &Transform,
    tf_3d: &Transform3D,
    clip: &Rect,
    offset_x: Fixed,
    offset_y: Fixed,
    parent_opacity: u8,
    parent_typography: Option<StaticTypography>,
    walk: &WalkContext<'_>,
    idx: &mut usize,
    renderer: &mut dyn Renderer,
    post_children: &mut Vec<PostChildrenFrame>,
) -> Result<NodeStep, RenderError> {
    let tree = walk.tree;
    let world = walk.world;
    let entities = walk.entities;
    let output_plan = walk.output_plan;
    let preparation = walk.preparation;
    let storages = walk.storages;

    let quad = if tf_3d.is_identity()
        && !matches!(
            tf.classify(),
            crate::types::TransformClass::Identity | crate::types::TransformClass::Translate
        ) {
        Some(tf.apply_rect(shifted_rect))
    } else {
        None
    };

    let cull_rect = planned_visual_bounds(
        world,
        entity,
        shifted_rect,
        tf,
        tf_3d,
        renderer.output_scale(),
        *idx,
        output_plan,
        preparation,
    );
    let visible = rects_intersect(&cull_rect, clip);
    let style = storages.styles.and_then(|styles| styles.get(entity));
    let scroll = if node.is_leaf() {
        None
    } else {
        storages.scrolls.and_then(|scrolls| scrolls.get(entity))
    };
    let clips_children =
        !node.is_leaf() && (scroll.is_some() || style.is_some_and(|style| style.clip_children));
    let child_clip = if clips_children {
        let viewport_rect =
            ui::widgets::scrollbar::scroll_viewport_rect(world, entity, shifted_rect, style);
        child_clip_bounds(&viewport_rect, tf, tf_3d, clip)
    } else {
        *clip
    };
    if !visible && (node.is_leaf() || child_clip.w <= Fixed::ZERO || child_clip.h <= Fixed::ZERO) {
        skip_culled_subtree(tree, node_idx, idx, preparation, output_plan);
        return Ok(NodeStep::Done);
    }

    if output_plan.is_some_and(|plan| plan.blocked(entity)) {
        skip_culled_subtree(tree, node_idx, idx, preparation, output_plan);
        return Ok(NodeStep::Done);
    }

    let offscreen = prepared_paint::offscreen(world, entity, *idx, preparation);
    let mut local_opacity = storages
        .opacities
        .and_then(|opacities| opacities.get(entity))
        .map_or(255, |o| o.0);
    if let Some(fallback) = storages
        .fallbacks
        .and_then(|fallbacks| fallbacks.get(entity))
        && !output_plan.is_some_and(|plan| plan.ready(entity) && plan.ready(fallback.required))
    {
        local_opacity = fallback.opacity;
    }
    let effective_opacity = combine_opacity(parent_opacity, local_opacity);
    if effective_opacity == 0 {
        skip_culled_subtree(tree, node_idx, idx, preparation, output_plan);
        return Ok(NodeStep::Done);
    }
    if output_plan.is_some_and(|plan| plan.ready(entity))
        && offscreen.is_some()
        && let Some(outputs) = world.resource::<Outputs<WidgetTexture>>()
        && (outputs.driver().draw_prepared_output)(
            world,
            renderer,
            clip,
            &shifted_rect,
            effective_opacity,
            entity,
            tf,
            tf_3d,
        )?
    {
        skip_culled_subtree(tree, node_idx, idx, preparation, output_plan);
        return Ok(NodeStep::Done);
    }

    let node_pos = *idx;
    let entity_in_bounds = node_pos < entities.len();
    let overlay_spec = if visible && entity_in_bounds {
        style.and_then(|style| {
            if ui::style_view::entity_overlay_width(world, entity, style) <= Fixed::ZERO {
                return None;
            }
            let theme = world.resource::<ui::Theme>()?;
            let state = prepared_paint::state(world, entity, node_pos, preparation);
            ui::style_view::resolve_entity_overlay(world, entity, style, theme, state)
        })
    } else {
        None
    };

    if visible && entity_in_bounds {
        if let Some(style) = style {
            let occluded_by_child = !node.is_leaf()
                && tf.is_identity()
                && tf_3d.is_identity()
                && offscreen.is_none()
                && effective_opacity == 255
                && child_clip == *clip
                && first_visible_child_opaquely_covers(
                    tree,
                    node,
                    world,
                    entities,
                    node_pos,
                    scroll.map_or((offset_x, offset_y), |s| (offset_x + s.x, offset_y + s.y)),
                    clip,
                    preparation,
                );
            if !occluded_by_child {
                let state = prepared_paint::state(world, entity, node_pos, preparation);
                let text_clip = if storages.texts.is_some_and(|texts| texts.contains(entity))
                    && !storages
                        .text_paths
                        .is_some_and(|paths| paths.contains(entity))
                {
                    Some(compute_text_view_clip(
                        node,
                        style,
                        &shifted_rect.inset_uniform(style.border_inset()),
                        tf,
                        tf_3d,
                        clip,
                    ))
                } else {
                    None
                };
                let resolved_typography =
                    parent_typography.map(|t| t.resolve_with(storages.styles));
                if !tf_3d.is_identity() {
                    render_views_3d(
                        world,
                        walk.env,
                        entity,
                        renderer,
                        style,
                        &shifted_rect,
                        clip,
                        text_clip,
                        tf,
                        tf_3d,
                        quad,
                        state,
                        output_plan,
                        Point::new(offset_x, offset_y),
                        resolved_typography.as_ref(),
                        effective_opacity,
                        walk.requests,
                        preparation,
                        node_pos,
                    )?;
                } else {
                    let mut ctx =
                        PaintCtx::new(renderer, style, &shifted_rect, clip, *tf, quad, state);
                    if let Some(text_clip) = text_clip {
                        ctx.set_text_clip(text_clip);
                    }
                    if let Some(plan) = output_plan {
                        ctx.set_workspace(&plan.workspace);
                    }
                    ctx.set_layout_offset(Point::new(offset_x, offset_y));
                    ctx.set_parent_typography(resolved_typography.as_ref());
                    set_em_line_height_if_needed(world, entity, style, &mut ctx);
                    ctx.set_border_radius(storages.border_radius(entity, style));
                    ctx.set_opacity(effective_opacity);
                    render_views(
                        world,
                        walk.env.registry,
                        entity,
                        &mut ctx,
                        walk.requests,
                        preparation,
                        node_pos,
                    )?;
                }
            }
        }
    }
    *idx += 1;

    let has_after_children = visible
        && entity_in_bounds
        && style.is_some()
        && walk.env.registry.is_some_and(|r| {
            r.has_after_children_paint() && r.has_after_children_for(world, entity)
        });
    let has_post_children = has_after_children || overlay_spec.is_some();

    if node.is_leaf() {
        if has_post_children {
            exit_node_post_children(
                PostChildrenFrame {
                    entity,
                    node_pos,
                    shifted_rect,
                    view_clip: *clip,
                    layout_offset: Point::new(offset_x, offset_y),
                    quad,
                    opacity: effective_opacity,
                    has_after_children,
                    overlay: overlay_spec,
                },
                tf,
                tf_3d,
                parent_typography,
                walk,
                renderer,
            )?;
        }
        return Ok(NodeStep::Done);
    }
    if has_post_children {
        post_children.push(PostChildrenFrame {
            entity,
            node_pos,
            shifted_rect,
            view_clip: *clip,
            layout_offset: Point::new(offset_x, offset_y),
            quad,
            opacity: effective_opacity,
            has_after_children,
            overlay: overlay_spec,
        });
    }
    let own_typography = style
        .filter(|style| ui::Typography::declared_style(style))
        .map(|style| StaticTypography::with_parent(entity, style, parent_typography));
    let child_typo = own_typography.or(parent_typography);
    let (scroll_x, scroll_y) = scroll.map_or((offset_x, offset_y), |scroll| {
        (offset_x + scroll.x, offset_y + scroll.y)
    });

    Ok(NodeStep::Descend {
        child_clip,
        scroll_x,
        scroll_y,
        opacity: effective_opacity,
        child_typo,
        has_post_children,
    })
}

#[cold]
#[inline(never)]
fn exit_node_post_children(
    post: PostChildrenFrame,
    tf: &Transform,
    tf_3d: &Transform3D,
    parent_typography: Option<StaticTypography>,
    walk: &WalkContext<'_>,
    renderer: &mut dyn Renderer,
) -> Result<(), RenderError> {
    if post.has_after_children
        && let Some(style) = walk
            .storages
            .styles
            .and_then(|styles| styles.get(post.entity))
    {
        let resolved_typography = parent_typography.map(|t| t.resolve_with(walk.storages.styles));
        render_after_children_views(
            walk.world,
            walk.env,
            post.entity,
            renderer,
            style,
            &post.shifted_rect,
            &post.view_clip,
            *tf,
            tf_3d,
            post.quad,
            walk.output_plan,
            post.layout_offset,
            resolved_typography.as_ref(),
            post.opacity,
            walk.requests,
            walk.preparation,
            post.node_pos,
        )?;
    }
    if let Some(overlay) = post.overlay {
        render_entity_overlay(
            renderer,
            &post.shifted_rect,
            &post.view_clip,
            *tf,
            tf_3d,
            post.quad,
            post.opacity,
            overlay,
        )?;
    }
    Ok(())
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_entity_overlay(
    renderer: &mut dyn Renderer,
    area: &Rect,
    clip: &Rect,
    transform: Transform,
    tf_3d: &Transform3D,
    quad: Option<[Point; 4]>,
    opacity: u8,
    overlay: ui::style_view::EntityOverlay,
) -> Result<(), RenderError> {
    if opacity == 0
        || overlay.width <= Fixed::ZERO
        || area.w <= Fixed::ZERO
        || area.h <= Fixed::ZERO
    {
        return Ok(());
    }
    let cmd = DrawCommand::Border {
        area: *area,
        transform,
        quad: if tf_3d.is_identity() { quad } else { None },
        color: overlay.color,
        width: overlay.width,
        radius: overlay.radius,
        opa: opacity,
    };
    let req = DrawRequest::new(&cmd, *clip).with_overlay(overlay.kind);
    if !tf_3d.is_identity() {
        let mut scoped = ScopedRenderer::new(renderer, tf_3d, None);
        scoped.draw_request(&req)
    } else {
        renderer.draw_request(&req)
    }
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_after_children_views(
    world: &World,
    env: FramePaintEnv<'_>,
    entity: Entity,
    renderer: &mut dyn Renderer,
    style: &Style,
    shifted_rect: &Rect,
    view_clip: &Rect,
    tf: Transform,
    tf_3d: &Transform3D,
    quad: Option<[Point; 4]>,
    output_plan: Option<&output_plan::TexturePlan>,
    layout_offset: Point,
    parent_typography: Option<&ui::Typography<'_>>,
    opacity: u8,
    requests: &PaintRequestScope,
    preparation: Option<&PreparedPaint>,
    position: usize,
) -> Result<(), RenderError> {
    let Some(registry) = env.registry else {
        return Ok(());
    };
    if !registry.has_after_children_for(world, entity) {
        return Ok(());
    }
    let state = prepared_paint::state(world, entity, position, preparation);
    if !tf_3d.is_identity() {
        let mut scoped = ScopedRenderer::new(renderer, tf_3d, None);
        let mut ctx = PaintCtx::new(&mut scoped, style, shifted_rect, view_clip, tf, quad, state);
        ctx.set_projective_active(true);
        if let Some(plan) = output_plan {
            ctx.set_workspace(&plan.workspace);
        }
        ctx.set_layout_offset(layout_offset);
        ctx.set_parent_typography(parent_typography);
        set_em_line_height_if_needed(world, entity, style, &mut ctx);
        ctx.set_border_radius(ui::effective_border_radius(world, entity, style));
        ctx.set_opacity(opacity);
        dispatch_after_children_views(world, registry, entity, &mut ctx, requests, preparation)
    } else {
        let mut ctx = PaintCtx::new(renderer, style, shifted_rect, view_clip, tf, quad, state);
        if let Some(plan) = output_plan {
            ctx.set_workspace(&plan.workspace);
        }
        ctx.set_layout_offset(layout_offset);
        ctx.set_parent_typography(parent_typography);
        set_em_line_height_if_needed(world, entity, style, &mut ctx);
        ctx.set_border_radius(ui::effective_border_radius(world, entity, style));
        ctx.set_opacity(opacity);
        dispatch_after_children_views(world, registry, entity, &mut ctx, requests, preparation)
    }
}

#[inline]
fn set_em_line_height_if_needed(
    world: &World,
    entity: Entity,
    style: &Style,
    ctx: &mut PaintCtx<'_>,
) {
    if style.layout.padding.has_em() {
        ctx.set_line_height(super::resolve_inherited_line_height(world, entity, style));
    }
}

fn dispatch_after_children_views<'frame>(
    world: &World,
    registry: &ViewRegistry,
    entity: Entity,
    ctx: &mut PaintCtx<'frame>,
    requests: &'frame PaintRequestScope,
    preparation: Option<&PreparedPaint>,
) -> Result<(), RenderError> {
    ctx.set_waker(requests.waker());
    for view in registry.after_children_paint_iter() {
        if !view
            .component_filter_ref()
            .is_none_or(|ty| world.has_type_ref(entity, ty))
        {
            continue;
        }
        let reusable = preparation.is_some() && view.measurement_reusable();
        #[cfg(feature = "perf")]
        crate::core::perf::probe_render_view_paint();
        view.paint(world, entity, ctx);
        if reusable
            && !view.measurement_reusable()
            && let Some(preparation) = preparation
        {
            preparation.clear_coverage();
        }
        if ctx.resource_pending() && !requests.wait_for_resource(entity) {
            return Err(RenderError::MissingWorkspace);
        }
        if let Some(error) = ctx.error() {
            return Err(error);
        }
    }
    let recorded = match ctx.frame_request() {
        FrameRequest::None => true,
        FrameRequest::Next => requests.request(entity),
        FrameRequest::IfOutputChanged => requests.request_on_change(entity),
    };
    if !recorded {
        return Err(RenderError::MissingWorkspace);
    }
    Ok(())
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(in crate::ui) fn draw_prepared_output_branch(
    world: &World,
    renderer: &mut dyn Renderer,
    clip: &Rect,
    shifted_rect: &Rect,
    opacity: u8,
    entity: Entity,
    tf: &Transform,
    tf_3d: &Transform3D,
) -> Result<bool, RenderError> {
    if !tf_3d.is_identity() {
        let mut scoped = ScopedRenderer::new(renderer, tf_3d, None);
        draw_prepared_output(
            world,
            &mut scoped,
            clip,
            shifted_rect,
            opacity,
            entity,
            tf,
            true,
        )
    } else {
        draw_prepared_output(
            world,
            renderer,
            clip,
            shifted_rect,
            opacity,
            entity,
            tf,
            false,
        )
    }
}

#[cold]
#[inline(never)]
fn child_clip_bounds(
    shifted_rect: &Rect,
    tf: &Transform,
    tf_3d: &Transform3D,
    clip: &Rect,
) -> Rect {
    transformed_clip_bounds(*shifted_rect, *tf, *tf_3d)
        .map(|bounds| intersect_with_self(clip, &bounds))
        .unwrap_or(Rect::ZERO)
}

#[cold]
#[inline(never)]
fn compute_text_view_clip(
    node: &SnapshotNode,
    style: &Style,
    shifted_rect: &Rect,
    tf: &Transform,
    tf_3d: &Transform3D,
    clip: &Rect,
) -> Rect {
    let clip_x = !matches!(
        style.layout.width,
        crate::types::Dimension::Auto | crate::types::Dimension::Content
    ) || (style.layout.width == crate::types::Dimension::Auto
        && node
            .intrinsic_width()
            .is_some_and(|intrinsic| node.rect.w < intrinsic));
    let clip_y = !matches!(
        style.layout.height,
        crate::types::Dimension::Auto | crate::types::Dimension::Content
    ) || (style.layout.height == crate::types::Dimension::Auto
        && node
            .intrinsic_height()
            .is_some_and(|intrinsic| node.rect.h < intrinsic));
    if !(clip_x || clip_y) {
        return *clip;
    }
    let mut bounds = transformed_clip_bounds(*shifted_rect, *tf, *tf_3d)
        .map(|bounds| intersect_with_self(clip, &bounds))
        .unwrap_or(Rect {
            x: clip.x,
            y: clip.y,
            w: Fixed::ZERO,
            h: Fixed::ZERO,
        });
    if !clip_x {
        bounds.x = clip.x;
        bounds.w = clip.w;
    }
    if !clip_y {
        bounds.y = clip.y;
        bounds.h = clip.h;
    }
    bounds
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_views_3d(
    world: &World,
    env: FramePaintEnv<'_>,
    entity: Entity,
    renderer: &mut dyn Renderer,
    style: &Style,
    shifted_rect: &Rect,
    view_clip: &Rect,
    text_clip: Option<Rect>,
    tf: &Transform,
    tf_3d: &Transform3D,
    quad: Option<[Point; 4]>,
    state: crate::ui::theme::WidgetState,
    output_plan: Option<&output_plan::TexturePlan>,
    layout_offset: Point,
    parent_typography: Option<&ui::Typography>,
    opacity: u8,
    requests: &PaintRequestScope,
    preparation: Option<&PreparedPaint>,
    position: usize,
) -> Result<(), RenderError> {
    let mut scoped = ScopedRenderer::new(renderer, tf_3d, None);
    let mut ctx = PaintCtx::new(
        &mut scoped,
        style,
        shifted_rect,
        view_clip,
        *tf,
        quad,
        state,
    );
    ctx.set_projective_active(true);
    if let Some(text_clip) = text_clip {
        ctx.set_text_clip(text_clip);
    }
    if let Some(plan) = output_plan {
        ctx.set_workspace(&plan.workspace);
    }
    ctx.set_layout_offset(layout_offset);
    ctx.set_parent_typography(parent_typography);
    set_em_line_height_if_needed(world, entity, style, &mut ctx);
    ctx.set_border_radius(ui::effective_border_radius(world, entity, style));
    ctx.set_opacity(opacity);
    render_views(
        world,
        env.registry,
        entity,
        &mut ctx,
        requests,
        preparation,
        position,
    )
}

fn render_views<'frame>(
    world: &World,
    registry: Option<&ViewRegistry>,
    entity: Entity,
    ctx: &mut PaintCtx<'frame>,
    requests: &'frame PaintRequestScope,
    preparation: Option<&PreparedPaint>,
    position: usize,
) -> Result<(), RenderError> {
    ctx.set_waker(requests.waker());
    let Some(registry) = registry else {
        return Ok(());
    };
    #[cfg(feature = "perf")]
    crate::trace_span!("draw.view_dispatch");
    let matching =
        preparation.and_then(|prepared| prepared.matching_views(world, registry, entity, position));
    let mut index = 0;
    loop {
        if let Some(matching) = &matching {
            let Some(next) = matching.next_index(index) else {
                break;
            };
            index = next;
        }
        let Some(view) = registry.paint_at(index) else {
            break;
        };
        index += 1;
        if matching.is_none()
            && !view
                .component_filter_ref()
                .is_none_or(|ty| world.has_type_ref(entity, ty))
        {
            continue;
        }
        let reusable = preparation.is_some() && view.measurement_reusable();
        #[cfg(feature = "perf")]
        crate::core::perf::probe_render_view_paint();
        view.paint(world, entity, ctx);
        if reusable
            && !view.measurement_reusable()
            && let Some(preparation) = preparation
        {
            preparation.clear_coverage();
        }
        if ctx.resource_pending() && !requests.wait_for_resource(entity) {
            return Err(RenderError::MissingWorkspace);
        }
        if let Some(error) = ctx.error() {
            return Err(error);
        }
    }
    let recorded = match ctx.frame_request() {
        FrameRequest::None => true,
        FrameRequest::Next => requests.request(entity),
        FrameRequest::IfOutputChanged => requests.request_on_change(entity),
    };
    if !recorded {
        return Err(RenderError::MissingWorkspace);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_offscreen(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &World,
    entities: &[Entity],
    idx: &mut usize,
    renderer: &mut dyn Renderer,
    shifted_rect: &Rect,
    key: ui::offscreen::BufferKey,
    entity: Entity,
    output_plan: Option<&output_plan::TexturePlan>,
    scratch: &mut crate::render::backends::sw::SwScratch,
) -> Result<bool, RenderError> {
    use crate::render::canvas::Canvas;

    if renderer.offscreen_format().is_none() || ui::branch::is_hidden_in_tree(world, entity) {
        return Ok(false);
    }

    // Preparation is independent of the parent clip: a visible consumer can
    // need a source outside the current damage region.

    let scale = key.scale;
    let (buf_w, buf_h) = (key.w, key.h);

    let outputs = match world.resource::<Outputs<WidgetTexture>>() {
        Some(p) => p,
        None => return Ok(false),
    };

    #[cfg(feature = "perf")]
    crate::trace_span!("draw.offscreen");

    if outputs.texture_matches(key)? {
        #[cfg(feature = "perf")]
        outputs.trace_texture_reuse(key);
        skip_subtree(tree, node_idx, idx, None, output_plan);
        return Ok(true);
    }

    // Keep unfinished pixels outside the readable cache. View callbacks can
    // borrow completed sources without overlapping a mutable cache borrow.
    let Some(mut write) = outputs.prepare_texture(key) else {
        return Ok(false);
    };
    let requests = PaintRequestScope::new(world);
    let texture = write.texture_mut();

    if texture.is_native() {
        #[cfg(feature = "perf")]
        crate::trace_span!("draw.offscreen.native");
        let workspace = &output_plan
            .ok_or(RenderError::MissingWorkspace)?
            .target_workspace;
        workspace.with_bytes(texture.target_workspace_bytes(), |bytes| {
            texture.render_native(
                renderer,
                Viewport::new(buf_w, buf_h, scale),
                bytes,
                &mut |inner| {
                    draw_output_subtree(
                        tree,
                        node_idx,
                        world,
                        entities,
                        idx,
                        inner,
                        shifted_rect,
                        key,
                        output_plan,
                        &requests,
                    )
                },
            )
        })?;
    } else {
        #[cfg(feature = "perf")]
        crate::trace_span!("draw.offscreen.software");
        let mut pixels = texture.pixels_mut()?;
        let stride = pixels.stride();
        let inner_tex =
            Texture::new(pixels.bytes_mut(), buf_w, buf_h, key.format)?.with_stride(stride)?;
        let mut inner = renderer
            .software_rasterizer()
            .with_scratch(inner_tex, scratch)
            .with_alpha_mode(crate::render::sw::AlphaMode::Blend);
        inner.viewport = Viewport::new(buf_w, buf_h, scale);

        draw_output_subtree(
            tree,
            node_idx,
            world,
            entities,
            idx,
            &mut inner,
            shifted_rect,
            key,
            output_plan,
            &requests,
        )?;
        Canvas::flush(&mut inner)?;
    }

    let changed = requests.has_change_requests() && write.differs_from_previous()?;
    let published = write.publish();
    if published {
        requests.commit_output(changed);
    }
    Ok(published)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_output_subtree(
    tree: &SnapshotTree,
    node_idx: u32,
    world: &World,
    entities: &[Entity],
    idx: &mut usize,
    renderer: &mut dyn Renderer,
    shifted_rect: &Rect,
    key: ui::offscreen::BufferKey,
    output_plan: Option<&output_plan::TexturePlan>,
    requests: &PaintRequestScope,
) -> Result<(), RenderError> {
    // Render the capture root directly; its marker must not recursively capture itself.
    let entity = key.entity;
    let offset_x = shifted_rect.x + key.local_bounds.x;
    let offset_y = shifted_rect.y + key.local_bounds.y;
    let entity_rect = Rect {
        x: -key.local_bounds.x,
        y: -key.local_bounds.y,
        w: shifted_rect.w,
        h: shifted_rect.h,
    };
    let clip = Rect::new(0, 0, key.local_bounds.w, key.local_bounds.h);

    ui::widgets::follow_bounds::clip::draw(
        world,
        entity,
        entity_rect,
        Transform::IDENTITY,
        Transform3D::IDENTITY,
        renderer,
        clip,
        |renderer, clip| {
            let root_pos = *idx;
            let style = world.get::<Style>(entity);
            let overlay_spec = style.and_then(|style| {
                if ui::style_view::entity_overlay_width(world, entity, style) <= Fixed::ZERO {
                    return None;
                }
                let theme = world.resource::<ui::Theme>()?;
                let state = resolve_widget_state(world, entity);
                ui::style_view::resolve_entity_overlay(world, entity, style, theme, state)
            });
            let env = FramePaintEnv::capture(world);
            if let Some(style) = style {
                let state = resolve_widget_state(world, entity);
                let mut ctx = PaintCtx::new(
                    renderer,
                    style,
                    &entity_rect,
                    &clip,
                    Transform::IDENTITY,
                    None,
                    state,
                );
                ctx.set_border_radius(ui::effective_border_radius(world, entity, style));
                if world.get::<crate::ui::widgets::Text>(entity).is_some()
                    && world.get::<crate::text::TextPath>(entity).is_none()
                    && let Some(node) = tree.get(node_idx)
                {
                    ctx.set_text_clip(compute_text_view_clip(
                        node,
                        style,
                        &entity_rect.inset_uniform(style.border_inset()),
                        &Transform::IDENTITY,
                        &Transform3D::IDENTITY,
                        &clip,
                    ));
                }
                if let Some(plan) = output_plan {
                    ctx.set_workspace(&plan.workspace);
                }
                ctx.set_layout_offset(Point::new(offset_x, offset_y));
                set_em_line_height_if_needed(world, entity, style, &mut ctx);
                render_views(
                    world,
                    env.registry,
                    entity,
                    &mut ctx,
                    requests,
                    None,
                    root_pos,
                )?;
            }
            *idx += 1;

            let scroll = world.get::<crate::input::event::scroll::ScrollOffset>(entity);
            let (sx, sy) = scroll.map_or((offset_x, offset_y), |scroll| {
                (offset_x + scroll.x, offset_y + scroll.y)
            });
            let child_clip = if scroll.is_some() || style.is_some_and(|s| s.clip_children) {
                let viewport_rect =
                    ui::widgets::scrollbar::scroll_viewport_rect(world, entity, entity_rect, style);
                clip.intersect(&viewport_rect).unwrap_or(Rect::ZERO)
            } else {
                clip
            };
            let storages = DrawStorages::new(world);

            let mut scratch = PaintWalkScratch::new();
            draw_children(
                tree,
                node_idx,
                world,
                env,
                idx,
                None,
                output_plan,
                |child_idx, idx| {
                    draw_tree_offset(
                        tree,
                        child_idx,
                        world,
                        env,
                        entities,
                        idx,
                        renderer,
                        &child_clip,
                        sx,
                        sy,
                        &Transform::IDENTITY,
                        &Transform3D::IDENTITY,
                        output_plan,
                        requests,
                        None,
                        &mut scratch,
                        &storages,
                    )
                },
            )?;
            if let Some(style) = style
                && env
                    .registry
                    .is_some_and(ViewRegistry::has_after_children_paint)
            {
                render_after_children_views(
                    world,
                    env,
                    entity,
                    renderer,
                    style,
                    &entity_rect,
                    &clip,
                    Transform::IDENTITY,
                    &Transform3D::IDENTITY,
                    None,
                    output_plan,
                    Point::new(offset_x, offset_y),
                    None,
                    255,
                    requests,
                    None,
                    root_pos,
                )?;
            }
            if let Some(overlay) = overlay_spec {
                render_entity_overlay(
                    renderer,
                    &entity_rect,
                    &clip,
                    Transform::IDENTITY,
                    &Transform3D::IDENTITY,
                    None,
                    255,
                    overlay,
                )?;
            }
            Ok(())
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_prepared_output(
    world: &World,
    renderer: &mut dyn Renderer,
    clip: &Rect,
    shifted_rect: &Rect,
    opacity: u8,
    entity: Entity,
    outer_tf: &Transform,
    projective: bool,
) -> Result<bool, RenderError> {
    // Blit buffer back to the outer renderer through DrawCommand::Blit.
    // This is the only Canvas-style operation we need from outer; going
    // through the DrawCommand path keeps Renderer trait the single
    // entry point and lets every backend handle the blit identically.

    {
        let Some(texture) = world
            .resource::<Outputs<WidgetTexture>>()
            .and_then(|outputs| outputs.get(entity))
        else {
            return Ok(false);
        };
        let local = texture.local_bounds();
        let footprint = Rect::new(
            shifted_rect.x + local.x,
            shifted_rect.y + local.y,
            local.w,
            local.h,
        );
        let corners = outer_tf.apply_rect(footprint);
        let integral = corners.iter().all(|point| {
            let scale = crate::types::Fixed64::from_fixed(renderer.output_scale());
            let x = crate::types::Fixed64::from_fixed(point.x).mul_wide(scale);
            let y = crate::types::Fixed64::from_fixed(point.y).mul_wide(scale);
            x == crate::types::Fixed64::from_int(x.to_int())
                && y == crate::types::Fixed64::from_int(y.to_int())
        });
        // Projective requests carry `tf_3d` on `DrawRequest::projective` and must
        // keep `quad: None` so backends compose `projective * outer_tf` over `(pos, size)`
        // rather than failing `DrawRequest::validate_projection()`.
        let quad = if projective
            || (integral
                && matches!(
                    outer_tf.classify(),
                    crate::types::TransformClass::Identity
                        | crate::types::TransformClass::Translate
                )) {
            None
        } else {
            Some(corners)
        };
        let blit_cmd = DrawCommand::Blit {
            pos: Point::new(footprint.x, footprint.y),
            size: Point::new(footprint.w, footprint.h),
            transform: *outer_tf,
            quad,
            texture: texture.texture(),
            src_rect: None,
            opa: opacity,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        };
        renderer.draw_request(&DrawRequest::new(&blit_cmd, *clip))?;
    }
    Ok(true)
}

/// Run the render system: build layout → compute → emit logical-coord
/// DrawCommands. Backends convert to physical at draw time.
pub fn render(
    world: &World,
    root: Entity,
    transform: &Viewport,
    renderer: &mut dyn Renderer,
) -> Result<(), RenderError> {
    reset_paint_preparation(world);
    ui::offscreen::reconcile_texture_outputs(world);
    let _outputs_batch = world
        .resource::<Outputs<WidgetTexture>>()
        .map(Outputs::begin_batch);
    let (logical_w, logical_h) = transform.logical_size();
    if let Some(snapshot) = world
        .resource::<LayoutSnapshot>()
        .filter(|snapshot| snapshot.matches(root, logical_w, logical_h))
    {
        return render_full_with(
            world,
            &snapshot.layout_tree,
            &snapshot.entities,
            logical_w,
            logical_h,
            renderer,
        );
    }
    output_plan::invalidate_structure(world);
    let Some(mut layout_tree) =
        build_snapshot_tree(world, root).map_err(|_| RenderError::TextLayout)?
    else {
        return Ok(());
    };
    let mut safe_area = ui::layout::SafeAreaTable::default();
    safe_area.prepare(&layout_tree, world, logical_w, logical_h);
    let styles = if safe_area.is_empty() {
        LayoutStyleReader::new(world)
    } else {
        LayoutStyleReader::with_safe_table(world, &safe_area)
    };
    compute_snapshot_layout(
        &mut layout_tree,
        &styles,
        styles.env(Rect::new(0, 0, logical_w, logical_h)),
        Fixed::ZERO,
        Fixed::ZERO,
        logical_w.into(),
        logical_h.into(),
    );
    let entities: Vec<Entity> = layout_tree
        .dfs_to_node()
        .iter()
        .map(|&idx| layout_tree.node(idx).entity)
        .collect();
    render_full_with(
        world,
        &layout_tree,
        &entities,
        logical_w,
        logical_h,
        renderer,
    )
}

fn render_full_with(
    world: &World,
    layout_tree: &SnapshotTree,
    entities: &[Entity],
    logical_w: u16,
    logical_h: u16,
    renderer: &mut dyn Renderer,
) -> Result<(), RenderError> {
    let requests = prepare_paint_requests(world)?;
    let clip = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: logical_w.into(),
        h: logical_h.into(),
    };
    let prepared = output_plan::prepare(world, layout_tree, entities, renderer)?;

    #[cfg(feature = "perf")]
    crate::core::perf::probe_render_region();
    let storages = DrawStorages::new(world);
    let mut idx = 0;
    let env = FramePaintEnv::capture(world);
    let mut scratch = PaintWalkScratch::new();
    draw_tree_offset(
        layout_tree,
        SnapshotTree::ROOT,
        world,
        env,
        entities,
        &mut idx,
        renderer,
        &clip,
        Fixed::ZERO,
        Fixed::ZERO,
        &Transform::IDENTITY,
        &Transform3D::IDENTITY,
        prepared
            .as_ref()
            .and_then(output_plan::PreparedTextures::plan),
        &requests,
        None,
        &mut scratch,
        &storages,
    )?;
    ui::outputs::relations::OutputRelations::acknowledge_world(world, entities);
    requests.commit();
    Ok(())
}

fn entity_is_opaque_unclipped_bg(
    world: &World,
    entity: Entity,
    theme: Option<&ui::Theme>,
    registry: Option<&ViewRegistry>,
) -> bool {
    if ui::branch::is_effectively_hidden(world, entity)
        || world.has::<ui::widgets::transform::WidgetTransform>(entity)
        || world.has::<ui::widgets::transform_3d::WidgetTransform3D>(entity)
        || crate::ui::offscreen::config(world, entity).is_some()
        || world.has::<ui::OffscreenRender>(entity)
        || world
            .get::<ui::NodeOpacity>(entity)
            .is_some_and(|opacity| opacity.0 < 255)
        || world.has::<ui::offscreen::CompositeFallback>(entity)
        || world.has::<ui::widgets::FollowBounds>(entity)
        || world.has::<ui::widgets::BackgroundBlur>(entity)
        || crate::anim::is_exiting(world, entity)
    {
        return false;
    }
    let Some(style) = world.get::<Style>(entity) else {
        return false;
    };
    if ui::effective_border_radius(world, entity, style) > Fixed::ZERO {
        return false;
    }
    let Some(bg) = style.bg_color else {
        return false;
    };
    let Some(theme) = theme else {
        return false;
    };
    let Some(registry) = registry else {
        return false;
    };
    let mut style_ready = false;
    for view in registry.paint_iter() {
        if view.name() == "Style" {
            style_ready = true;
            break;
        }
        // A matching paint view before Style may handle background painting itself.
        if view
            .component_filter_ref()
            .is_none_or(|key| world.has_type_ref(entity, key))
        {
            return false;
        }
    }
    if !style_ready {
        return false;
    }
    let state = resolve_widget_state(world, entity);
    let color = bg.resolve_in(theme, state);
    color.a == 255
}

fn entity_opaque_covers(world: &World, entity: Entity, entity_rect: Rect, rect: &Rect) -> bool {
    if entity_rect.x > rect.x
        || entity_rect.y > rect.y
        || entity_rect.x + entity_rect.w < rect.x + rect.w
        || entity_rect.y + entity_rect.h < rect.y + rect.h
    {
        return false;
    }
    entity_is_opaque_unclipped_bg(
        world,
        entity,
        world.resource::<ui::Theme>(),
        world.resource::<ViewRegistry>(),
    )
}

fn entity_only_style_view(
    world: &World,
    entity: Entity,
    position: usize,
    preparation: Option<&PreparedPaint>,
) -> bool {
    let Some(registry) = world.resource::<ViewRegistry>() else {
        return false;
    };
    let matching =
        preparation.and_then(|prepared| prepared.matching_views(world, registry, entity, position));
    let mut saw_style = false;
    if let Some(matching) = matching {
        let mut idx = 0;
        while let Some(next) = matching.next_index(idx) {
            let Some(view) = registry.paint_at(next) else {
                break;
            };
            if view.name() != "Style" {
                return false;
            }
            saw_style = true;
            idx = next + 1;
        }
    } else {
        for view in registry.paint_iter() {
            if view
                .component_filter_ref()
                .is_none_or(|key| world.has_type_ref(entity, key))
            {
                if view.name() != "Style" {
                    return false;
                }
                saw_style = true;
            }
        }
    }
    saw_style
}

fn entity_is_transparent_passthrough(
    world: &World,
    entity: Entity,
    position: usize,
    preparation: Option<&PreparedPaint>,
) -> bool {
    if ui::branch::is_effectively_hidden(world, entity)
        || !entity_only_style_view(world, entity, position, preparation)
    {
        return false;
    }
    let Some(style) = world.get::<Style>(entity) else {
        return false;
    };
    if style.bg_color.is_some()
        || style.border_inset() > Fixed::ZERO
        || ui::style_view::entity_overlay_width(world, entity, style) > Fixed::ZERO
        || style.clip_children
    {
        return false;
    }
    if world
        .get::<ui::NodeOpacity>(entity)
        .is_some_and(|opacity| opacity.0 != 255)
    {
        return false;
    }
    if crate::ui::offscreen::config(world, entity).is_some()
        || world.has::<ui::OffscreenRender>(entity)
        || world.has::<ui::offscreen::CompositeFallback>(entity)
        || world.has::<ui::widgets::FollowBounds>(entity)
        || world.has::<crate::input::event::scroll::ScrollOffset>(entity)
        || world.has::<crate::ui::widgets::BackgroundBlur>(entity)
        || world.has::<crate::ui::widgets::transform::WidgetTransform>(entity)
        || world.has::<crate::ui::widgets::transform_3d::WidgetTransform3D>(entity)
        || crate::anim::is_exiting(world, entity)
    {
        return false;
    }
    true
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn first_visible_child_opaquely_covers(
    tree: &SnapshotTree,
    node: &SnapshotNode,
    world: &World,
    entities: &[Entity],
    parent_idx: usize,
    child_offset: (Fixed, Fixed),
    clip: &Rect,
    preparation: Option<&PreparedPaint>,
) -> bool {
    let parent_entity = entities[parent_idx];
    if !entity_only_style_view(world, parent_entity, parent_idx, preparation) {
        return false;
    }
    // Check the first visible direct child (descending through up to 4 transparent
    // unclipped passthrough wrappers): no earlier sibling exists to observe parent's
    // background, so if the descendant covers `clip` opaquely via Style, parent's
    // background/border fill inside `clip` is 100% occluded.
    let mut cur_node = node;
    let mut cur_dfs = parent_idx;
    for _depth in 0..4 {
        let mut child_dfs_idx = cur_dfs + 1;
        let mut found = None;
        for child_node_idx in cur_node.child_indices() {
            if child_dfs_idx >= entities.len() {
                break;
            }
            let child_entity = entities[child_dfs_idx];
            if ui::branch::is_hidden_in_tree(world, child_entity) {
                skip_subtree(tree, child_node_idx, &mut child_dfs_idx, preparation, None);
                continue;
            }
            found = Some((child_node_idx, child_dfs_idx, child_entity));
            break;
        }
        let Some((child_node_idx, child_dfs_idx, child_entity)) = found else {
            return false;
        };
        let child = tree.node(child_node_idx);
        let child_rect = Rect {
            x: child.rect.x - child_offset.0,
            y: child.rect.y - child_offset.1,
            w: child.rect.w,
            h: child.rect.h,
        };
        if entity_opaque_covers(world, child_entity, child_rect, clip) {
            return true;
        }
        if !child.is_leaf()
            && entity_is_transparent_passthrough(world, child_entity, child_dfs_idx, preparation)
        {
            cur_node = child;
            cur_dfs = child_dfs_idx;
            continue;
        }
        return false;
    }
    false
}

fn opaque_cover_rects(
    world: &World,
    snapshot: &LayoutSnapshot,
    env: FramePaintEnv<'_>,
) -> ([Rect; 4], usize) {
    let theme = world.resource::<ui::Theme>();
    let mut rects = [Rect::ZERO; 4];
    let mut len = 0usize;
    let Some(&root) = snapshot.entities.first() else {
        return (rects, 0);
    };
    let Some(root_node) = snapshot.layout_tree.root() else {
        return (rects, 0);
    };
    if entity_is_opaque_unclipped_bg(world, root, theme, env.registry) {
        rects[0] = root_node.rect;
        return (rects, 1);
    }
    let is_stage = world
        .resource::<ui::layers::AppLayers>()
        .and_then(ui::layers::AppLayers::stage)
        == Some(root);
    if !is_stage {
        return (rects, 0);
    }
    // Multi-layer stage: check direct visible layer roots so adding a small
    // Top toast or System HUD never re-introduces full-region clear overdraw
    // when Main or Bottom already covers the dirty region opaquely.
    let mut child_idx = 1usize;
    for child_node_idx in root_node.child_indices() {
        if child_idx >= snapshot.entities.len() {
            break;
        }
        let child_entity = snapshot.entities[child_idx];
        if entity_is_opaque_unclipped_bg(world, child_entity, theme, env.registry)
            && len < rects.len()
        {
            rects[len] = snapshot.layout_tree.node(child_node_idx).rect;
            len += 1;
        }
        skip_subtree(
            &snapshot.layout_tree,
            child_node_idx,
            &mut child_idx,
            Some(&snapshot.prepared_paint),
            None,
        );
    }
    (rects, len)
}

#[inline(never)]
fn root_opaquely_covers(
    world: &World,
    snapshot: &LayoutSnapshot,
    env: FramePaintEnv<'_>,
    cover: &Rect,
) -> bool {
    let (opaque_rects, opaque_len) = opaque_cover_rects(world, snapshot, env);
    opaque_rects[..opaque_len].iter().any(|root_rect| {
        root_rect.x <= cover.x
            && root_rect.y <= cover.y
            && root_rect.x + root_rect.w >= cover.x + cover.w
            && root_rect.y + root_rect.h >= cover.y + cover.h
    })
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn draw_single_region_offscreen(
    world: &World,
    env: FramePaintEnv<'_>,
    snapshot: &LayoutSnapshot,
    rect: &Rect,
    area: crate::types::PhysicalRect,
    renderer: &mut dyn Renderer,
    requests: &PaintRequestScope,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    let prepared =
        output_plan::prepare(world, &snapshot.layout_tree, &snapshot.entities, renderer)?;
    let storages = DrawStorages::new(world);
    draw_prepared_region(
        world,
        env,
        &storages,
        &snapshot.layout_tree,
        &snapshot.entities,
        rect,
        renderer,
        requests,
        Some(area),
        Some(&snapshot.prepared_paint),
        prepared
            .as_ref()
            .and_then(output_plan::PreparedTextures::plan),
        paint_scratch,
    )
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_single_region_cached(
    world: &World,
    snapshot: &LayoutSnapshot,
    area: crate::types::PhysicalRect,
    viewport: &Viewport,
    renderer: &mut (impl Renderer + crate::render::Canvas),
    requests: &PaintRequestScope,
    always_clear: bool,
    clear_color: crate::types::Color,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    let _outputs_batch = world
        .resource::<Outputs<WidgetTexture>>()
        .map(Outputs::begin_batch);
    let (width, height) = viewport.logical_size();
    let bounds = Rect::new(0, 0, width, height);
    let cover = viewport.logical_cover(area);
    let Some(rect) = cover.intersect(&bounds) else {
        renderer.clear(&area, &clear_color);
        return Ok(());
    };
    let env = FramePaintEnv::capture(world);
    if always_clear || !root_opaquely_covers(world, snapshot, env, &cover) {
        renderer.clear(&area, &clear_color);
    }
    if renderer.offscreen_format().is_some() {
        return draw_single_region_offscreen(
            world,
            env,
            snapshot,
            &rect,
            area,
            renderer,
            requests,
            paint_scratch,
        );
    }
    let storages = DrawStorages::new(world);
    draw_prepared_region(
        world,
        env,
        &storages,
        &snapshot.layout_tree,
        &snapshot.entities,
        &rect,
        renderer,
        requests,
        Some(area),
        Some(&snapshot.prepared_paint),
        None,
        paint_scratch,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_regions_cached(
    world: &World,
    snapshot: &LayoutSnapshot,
    regions: &[crate::types::PhysicalRect],
    viewport: &Viewport,
    renderer: &mut (impl Renderer + crate::render::Canvas),
    requests: &PaintRequestScope,
    clear_color: crate::types::Color,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    let _outputs_batch = world
        .resource::<Outputs<WidgetTexture>>()
        .map(Outputs::begin_batch);
    let (width, height) = viewport.logical_size();
    let bounds = Rect::new(0, 0, width, height);
    let env = FramePaintEnv::capture(world);
    let storages = DrawStorages::new(world);
    let multi_opaque = (regions.len() > 1).then(|| opaque_cover_rects(world, snapshot, env));
    let mut prepared = None;
    let offscreen_capable = renderer.offscreen_format().is_some();
    for &area in regions {
        let cover = viewport.logical_cover(area);
        let Some(rect) = cover.intersect(&bounds) else {
            renderer.clear(&area, &clear_color);
            continue;
        };
        let root_covers = match &multi_opaque {
            Some((opaque_rects, opaque_len)) => {
                opaque_rects[..*opaque_len].iter().any(|root_rect| {
                    root_rect.x <= cover.x
                        && root_rect.y <= cover.y
                        && root_rect.x + root_rect.w >= cover.x + cover.w
                        && root_rect.y + root_rect.h >= cover.y + cover.h
                })
            }
            None => root_opaquely_covers(world, snapshot, env, &cover),
        };
        if !root_covers {
            renderer.clear(&area, &clear_color);
        }
        if offscreen_capable && prepared.is_none() {
            prepared = Some(output_plan::prepare(
                world,
                &snapshot.layout_tree,
                &snapshot.entities,
                renderer,
            )?);
        }
        draw_prepared_region(
            world,
            env,
            &storages,
            &snapshot.layout_tree,
            &snapshot.entities,
            &rect,
            renderer,
            requests,
            Some(area),
            Some(&snapshot.prepared_paint),
            prepared
                .as_ref()
                .and_then(Option::as_ref)
                .and_then(output_plan::PreparedTextures::plan),
            paint_scratch,
        )?;
    }
    Ok(())
}

pub(crate) fn prepare_paint_requests(world: &World) -> Result<PaintRequestScope, RenderError> {
    if !crate::core::reactive::reserve_paint_requests(world.live_entity_count()) {
        return Err(RenderError::MissingWorkspace);
    }
    Ok(PaintRequestScope::new(world))
}

/// Render only the region that intersects `dirty_rect`. Widgets outside are skipped.
pub fn render_region(
    world: &World,
    root: Entity,
    transform: &Viewport,
    dirty_rect: &Rect,
    renderer: &mut dyn Renderer,
) -> Result<(), RenderError> {
    let requests = prepare_paint_requests(world)?;
    let mut paint_scratch = PaintWalkScratch::new();
    render_region_in_batch(
        world,
        root,
        transform,
        dirty_rect,
        renderer,
        &requests,
        None,
        &mut paint_scratch,
    )?;
    requests.commit();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_region_in_batch(
    world: &World,
    root: Entity,
    transform: &Viewport,
    dirty_rect: &Rect,
    renderer: &mut dyn Renderer,
    requests: &PaintRequestScope,
    physical_clip: Option<crate::types::PhysicalRect>,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    reset_paint_preparation(world);
    ui::offscreen::reconcile_texture_outputs(world);
    let _outputs_batch = world
        .resource::<Outputs<WidgetTexture>>()
        .map(Outputs::begin_batch);
    let (logical_w, logical_h) = transform.logical_size();
    if let Some(snapshot) = world
        .resource::<LayoutSnapshot>()
        .filter(|snapshot| snapshot.matches(root, logical_w, logical_h))
    {
        return render_region_with(
            world,
            &snapshot.layout_tree,
            &snapshot.entities,
            dirty_rect,
            renderer,
            requests,
            physical_clip,
            None,
            paint_scratch,
        );
    }
    render_region_uncached(
        world,
        root,
        logical_w,
        logical_h,
        dirty_rect,
        renderer,
        requests,
        physical_clip,
        paint_scratch,
    )
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_region_uncached(
    world: &World,
    root: Entity,
    logical_w: u16,
    logical_h: u16,
    dirty_rect: &Rect,
    renderer: &mut dyn Renderer,
    requests: &PaintRequestScope,
    physical_clip: Option<crate::types::PhysicalRect>,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    output_plan::invalidate_structure(world);
    let Some(mut layout_tree) =
        build_snapshot_tree(world, root).map_err(|_| RenderError::TextLayout)?
    else {
        return Ok(());
    };
    let mut safe_area = ui::layout::SafeAreaTable::default();
    safe_area.prepare(&layout_tree, world, logical_w, logical_h);
    let styles = if safe_area.is_empty() {
        LayoutStyleReader::new(world)
    } else {
        LayoutStyleReader::with_safe_table(world, &safe_area)
    };
    compute_snapshot_layout(
        &mut layout_tree,
        &styles,
        styles.env(Rect::new(0, 0, logical_w, logical_h)),
        Fixed::ZERO,
        Fixed::ZERO,
        logical_w.into(),
        logical_h.into(),
    );
    let entities: Vec<Entity> = layout_tree
        .dfs_to_node()
        .iter()
        .map(|&idx| layout_tree.node(idx).entity)
        .collect();
    render_region_with(
        world,
        &layout_tree,
        &entities,
        dirty_rect,
        renderer,
        requests,
        physical_clip,
        None,
        paint_scratch,
    )
}

pub(crate) fn acknowledge_rendered_outputs(world: &World) {
    if let Some(snapshot) = world.resource::<LayoutSnapshot>() {
        ui::outputs::relations::OutputRelations::acknowledge_world(world, &snapshot.entities);
    }
}

/// Internal cached variant: caller supplies a layout tree + entity
/// preorder produced earlier in the same frame (typically by the
/// dirty walker). Skips the build / compute / collect phases.
///
/// Caller must guarantee the snapshot was produced in the same frame
/// against the same `transform` and `root`. Public `render_region` is
/// the safe entry point — this one is `pub(crate)` and only invoked
/// from App frame rendering.
pub(crate) fn render_region_cached(
    world: &World,
    snapshot: &LayoutSnapshot,
    dirty_rect: &Rect,
    renderer: &mut dyn Renderer,
    requests: &PaintRequestScope,
    physical_clip: Option<crate::types::PhysicalRect>,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    let _outputs_batch = world
        .resource::<Outputs<WidgetTexture>>()
        .map(Outputs::begin_batch);
    render_region_with(
        world,
        &snapshot.layout_tree,
        &snapshot.entities,
        dirty_rect,
        renderer,
        requests,
        physical_clip,
        Some(&snapshot.prepared_paint),
        paint_scratch,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_region_with(
    world: &World,
    layout_tree: &SnapshotTree,
    entities: &[Entity],
    dirty_rect: &Rect,
    renderer: &mut dyn Renderer,
    requests: &PaintRequestScope,
    physical_clip: Option<crate::types::PhysicalRect>,
    preparation: Option<&PreparedPaint>,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    let prepared = output_plan::prepare(world, layout_tree, entities, renderer)?;
    let env = FramePaintEnv::capture(world);
    let storages = DrawStorages::new(world);
    draw_prepared_region(
        world,
        env,
        &storages,
        layout_tree,
        entities,
        dirty_rect,
        renderer,
        requests,
        physical_clip,
        preparation,
        prepared
            .as_ref()
            .and_then(output_plan::PreparedTextures::plan),
        paint_scratch,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_prepared_region(
    world: &World,
    env: FramePaintEnv<'_>,
    storages: &DrawStorages<'_>,
    layout_tree: &SnapshotTree,
    entities: &[Entity],
    dirty_rect: &Rect,
    renderer: &mut dyn Renderer,
    requests: &PaintRequestScope,
    physical_clip: Option<crate::types::PhysicalRect>,
    preparation: Option<&PreparedPaint>,
    output_plan: Option<&output_plan::TexturePlan>,
    paint_scratch: &mut PaintWalkScratch,
) -> Result<(), RenderError> {
    #[cfg(feature = "perf")]
    crate::core::perf::probe_render_region();
    {
        #[cfg(feature = "perf")]
        crate::trace_span!("render.draw_tree");
        let mut idx = 0;
        let mut renderer = ScopedRenderer::new(renderer, &Transform3D::IDENTITY, physical_clip);
        draw_tree_offset(
            layout_tree,
            SnapshotTree::ROOT,
            world,
            env,
            entities,
            &mut idx,
            &mut renderer,
            dirty_rect,
            Fixed::ZERO,
            Fixed::ZERO,
            &Transform::IDENTITY,
            &Transform3D::IDENTITY,
            output_plan,
            requests,
            preparation,
            paint_scratch,
            storages,
        )?;
    }
    Ok(())
}
