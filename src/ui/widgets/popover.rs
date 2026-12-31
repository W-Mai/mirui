//! Anchored cross-layer overlay positioning with viewport flip, clamping, and dismissal.
//!
//! Attach `[Popover::new(AnchorTarget::Entity(trigger))]` to any container (commonly
//! inside `AppLayer::Top`). During prepared layout, `Popover` measures the overlay
//! (`Auto` or explicit size), positions it relative to the anchor's fresh geometry
//! (including scroll offsets and transforms), flips across the primary axis when
//! overflowing the viewport, clamps the cross axis into view, and emits [`Dismissed`]
//! on outside pointer clicks or `Escape` according to [`DismissPolicy`].

use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::input::event::contract::{EntityNotification, EntitySource, Event, EventKey};
use crate::input::event::scroll::ScrollOffset;
use crate::types::{Dimension, Fixed, Point, Rect, Transform3D};
use crate::ui::layout::{
    LayoutStyle, LayoutStyleReader, Position, SnapshotTree, compute_snapshot_subtree,
    hash_layout_style_with_insets,
};
use crate::ui::prepared_layout::{LayoutParticipant, PreparedLayout};
use crate::ui::property::PropertyChange;
use crate::ui::{ComputedRect, Parent, Style, View};

/// What a [`Popover`] anchors itself to.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorTarget {
    /// Anchor to another entity's resolved border rect (works across layers, e.g. `Main` -> `Top`).
    Entity(Entity),
    /// Anchor to the live caret rect of a `TextInput` / `TextEditing` entity.
    Caret(Entity),
    /// Anchor to a fixed point in logical viewport coordinates (e.g. context menu at cursor).
    Point(Point),
}

/// Preferred side and alignment of a [`Popover`] relative to its anchor.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    BottomStart,
    BottomCenter,
    BottomEnd,
    TopStart,
    TopCenter,
    TopEnd,
    RightStart,
    RightCenter,
    RightEnd,
    LeftStart,
    LeftCenter,
    LeftEnd,
}

impl Placement {
    /// Return the opposite side on the primary axis (used when `flip == true`).
    pub const fn flipped(self) -> Self {
        match self {
            Self::BottomStart => Self::TopStart,
            Self::BottomCenter => Self::TopCenter,
            Self::BottomEnd => Self::TopEnd,
            Self::TopStart => Self::BottomStart,
            Self::TopCenter => Self::BottomCenter,
            Self::TopEnd => Self::BottomEnd,
            Self::RightStart => Self::LeftStart,
            Self::RightCenter => Self::LeftCenter,
            Self::RightEnd => Self::LeftEnd,
            Self::LeftStart => Self::RightStart,
            Self::LeftCenter => Self::RightCenter,
            Self::LeftEnd => Self::RightEnd,
        }
    }
}

/// How outside pointer clicks and `Escape` interact with an open [`Popover`].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DismissPolicy {
    /// Emit [`Dismissed`] and consume the outside pointer-down so underlying widgets do not fire.
    #[default]
    ConsumeOutsideClick,
    /// Emit [`Dismissed`] and let the outside pointer-down continue to the widget beneath.
    PassThrough,
    /// Never auto-dismiss on outside clicks or `Escape` (e.g. hover tooltips managed externally).
    Manual,
}

/// Why a [`Popover`] requested dismissal.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissReason {
    OutsideClick,
    Escape,
}

/// Emitted on a [`Popover`] entity when an outside click or `Escape` requests closing it.
#[mirui::native(event, name = "PopoverDismissed")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dismissed {
    pub reason: DismissReason,
}

impl Event for Dismissed {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

impl crate::api::ApiEventHost for Popover {
    const NAME: &'static str = "Popover";
}

impl Popover {
    #[allow(non_upper_case_globals)]
    pub const Dismissed: EventKey<Dismissed> = Dismissed::EVENT;
}

/// Selector trait enabling `on Dismissed` / `on PopoverDismissed` directly on any container
/// with an attached [`Popover`] (`View (...) [Popover::new(...)] on Dismissed { ... }`).
#[allow(non_upper_case_globals)]
pub trait PopoverSelectors: crate::ecs::Component {
    const PopoverDismissed: EventKey<Dismissed> = Dismissed::EVENT;
    const Dismissed: EventKey<Dismissed> = Dismissed::EVENT;
}

impl<T: crate::ecs::Component> PopoverSelectors for T {}

/// Attached anchored-overlay capability for menus, autocomplete popups, dropdowns, and tooltips.
///
/// Typically mounted on a container inside `AppLayer::Top`:
/// `Column (...) [Popover::new(AnchorTarget::Entity(trigger))] on Dismissed { ... }`
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Popover {
    pub anchor: AnchorTarget,
    pub placement: Placement,
    pub offset: Fixed,
    pub flip: bool,
    pub clamp: bool,
    pub dismiss: DismissPolicy,
    pub hide_when_anchor_clipped: bool,
}

impl Popover {
    pub const fn new(anchor: AnchorTarget) -> Self {
        Self {
            anchor,
            placement: Placement::BottomStart,
            offset: Fixed::ZERO,
            flip: true,
            clamp: true,
            dismiss: DismissPolicy::ConsumeOutsideClick,
            hide_when_anchor_clipped: true,
        }
    }

    pub const fn at_entity(entity: Entity) -> Self {
        Self::new(AnchorTarget::Entity(entity))
    }

    pub const fn at_caret(editor: Entity) -> Self {
        Self::new(AnchorTarget::Caret(editor))
    }

    pub const fn at_point(point: Point) -> Self {
        Self::new(AnchorTarget::Point(point))
    }

    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub fn with_offset(mut self, offset: impl Into<Fixed>) -> Self {
        self.offset = offset.into();
        self
    }

    pub const fn with_flip(mut self, flip: bool) -> Self {
        self.flip = flip;
        self
    }

    pub const fn with_clamp(mut self, clamp: bool) -> Self {
        self.clamp = clamp;
        self
    }

    pub const fn with_dismiss(mut self, dismiss: DismissPolicy) -> Self {
        self.dismiss = dismiss;
        self
    }

    pub const fn with_hide_when_anchor_clipped(mut self, hide: bool) -> Self {
        self.hide_when_anchor_clipped = hide;
        self
    }
}

#[inline]
fn rect_right(r: Rect) -> Fixed {
    r.x + r.w
}

#[inline]
fn rect_bottom(r: Rect) -> Fixed {
    r.y + r.h
}

#[inline]
fn rect_contains(r: Rect, x: Fixed, y: Fixed) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

/// Pure placement solver computing the screen-space `(x, y)` of a popover of size
/// `(popover_w, popover_h)` anchored to `anchor_rect` within `viewport`.
#[allow(clippy::too_many_arguments)]
pub fn compute_placement(
    anchor_rect: Rect,
    popover_w: Fixed,
    popover_h: Fixed,
    viewport: Rect,
    placement: Placement,
    offset: Fixed,
    flip: bool,
    clamp: bool,
) -> (Point, Placement) {
    let mut chosen = placement;
    let mut pos = raw_placement_origin(anchor_rect, popover_w, popover_h, chosen, offset);

    if flip {
        let overflows = match chosen {
            Placement::BottomStart | Placement::BottomCenter | Placement::BottomEnd => {
                pos.y + popover_h > rect_bottom(viewport)
            }
            Placement::TopStart | Placement::TopCenter | Placement::TopEnd => pos.y < viewport.y,
            Placement::RightStart | Placement::RightCenter | Placement::RightEnd => {
                pos.x + popover_w > rect_right(viewport)
            }
            Placement::LeftStart | Placement::LeftCenter | Placement::LeftEnd => pos.x < viewport.x,
        };
        if overflows {
            let alt = chosen.flipped();
            let alt_pos = raw_placement_origin(anchor_rect, popover_w, popover_h, alt, offset);
            let orig_overflow = primary_overflow(pos, popover_w, popover_h, viewport, chosen);
            let alt_overflow = primary_overflow(alt_pos, popover_w, popover_h, viewport, alt);
            if alt_overflow < orig_overflow {
                chosen = alt;
                pos = alt_pos;
            }
        }
    }

    if clamp {
        let max_x = (rect_right(viewport) - popover_w).max(viewport.x);
        let max_y = (rect_bottom(viewport) - popover_h).max(viewport.y);
        pos.x = pos.x.clamp(viewport.x, max_x);
        pos.y = pos.y.clamp(viewport.y, max_y);
    }

    (pos, chosen)
}

fn raw_placement_origin(
    anchor: Rect,
    pw: Fixed,
    ph: Fixed,
    placement: Placement,
    offset: Fixed,
) -> Point {
    let two = Fixed::from_int(2);
    let align_x_center = anchor.x + (anchor.w - pw) / two;
    let align_x_end = rect_right(anchor) - pw;
    let align_y_center = anchor.y + (anchor.h - ph) / two;
    let align_y_end = rect_bottom(anchor) - ph;

    match placement {
        Placement::BottomStart => Point::new(anchor.x, rect_bottom(anchor) + offset),
        Placement::BottomCenter => Point::new(align_x_center, rect_bottom(anchor) + offset),
        Placement::BottomEnd => Point::new(align_x_end, rect_bottom(anchor) + offset),
        Placement::TopStart => Point::new(anchor.x, anchor.y - offset - ph),
        Placement::TopCenter => Point::new(align_x_center, anchor.y - offset - ph),
        Placement::TopEnd => Point::new(align_x_end, anchor.y - offset - ph),
        Placement::RightStart => Point::new(rect_right(anchor) + offset, anchor.y),
        Placement::RightCenter => Point::new(rect_right(anchor) + offset, align_y_center),
        Placement::RightEnd => Point::new(rect_right(anchor) + offset, align_y_end),
        Placement::LeftStart => Point::new(anchor.x - offset - pw, anchor.y),
        Placement::LeftCenter => Point::new(anchor.x - offset - pw, align_y_center),
        Placement::LeftEnd => Point::new(anchor.x - offset - pw, align_y_end),
    }
}

fn primary_overflow(
    pos: Point,
    pw: Fixed,
    ph: Fixed,
    viewport: Rect,
    placement: Placement,
) -> Fixed {
    match placement {
        Placement::BottomStart | Placement::BottomCenter | Placement::BottomEnd => {
            (pos.y + ph - rect_bottom(viewport)).max(Fixed::ZERO)
        }
        Placement::TopStart | Placement::TopCenter | Placement::TopEnd => {
            (viewport.y - pos.y).max(Fixed::ZERO)
        }
        Placement::RightStart | Placement::RightCenter | Placement::RightEnd => {
            (pos.x + pw - rect_right(viewport)).max(Fixed::ZERO)
        }
        Placement::LeftStart | Placement::LeftCenter | Placement::LeftEnd => {
            (viewport.x - pos.x).max(Fixed::ZERO)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ResolvedPopover {
    /// Local position inside the popover's parent padding box.
    local_pos: Point,
    /// Final resolved placement after any flip.
    placement: Placement,
}

#[derive(Default)]
pub(crate) struct PopoverState {
    resolved: Option<ResolvedPopover>,
}

impl crate::ecs::Component for PopoverState {}

impl PopoverState {
    #[inline(always)]
    pub(crate) fn is_hidden(&self) -> bool {
        self.resolved.is_none()
    }
}

#[derive(Default)]
pub(crate) struct PopoverPlan {
    entities: Vec<Entity>,
    popover_revision: u64,
    parent_revision: u64,
    valid: bool,
}

#[crate::view(component = Popover, invalidation = Visual)]
fn popover_view() {}

pub(crate) use popover_view::declaration as view_declaration;

pub(crate) struct PopoverDriver {
    pub(crate) handle_escape: fn(&mut World) -> bool,
    pub(crate) has_escape_dismissible: fn(&World) -> bool,
    pub(crate) handle_outside_pointer_down: fn(&mut World, Option<Entity>, Point) -> bool,
    pub(crate) hidden: fn(&World, Entity) -> bool,
    pub(crate) has_popover: fn(&World, Entity) -> bool,
}

/// Demand-installed runtime handle keeping [`Popover`] dismissal and visibility hooks
/// decoupled from core UI/input delivery and 100% dead-code eliminated when no [`Popover`] is used.
pub(crate) struct PopoverRuntime(pub(crate) &'static PopoverDriver);

static POPOVER_DRIVER: PopoverDriver = PopoverDriver {
    handle_escape: handle_escape_impl,
    has_escape_dismissible: has_escape_dismissible_impl,
    handle_outside_pointer_down: handle_outside_pointer_down_impl,
    hidden: hidden_impl,
    has_popover: has_popover_impl,
};

pub(crate) fn install_runtime(world: &mut World) {
    if world.resource::<PopoverRuntime>().is_none() {
        world.insert_resource(PopoverRuntime(&POPOVER_DRIVER));
    }
}

pub fn view() -> View {
    popover_view::view()
        .with_setup(install_runtime)
        .with_layout_style(layout_style)
        .with_prepared_layout::<PopoverPlan>()
        .with_attach(|scope| {
            let entity = scope.parent();
            prepare(scope.world_mut(), entity);
        })
        .with_reconcile(prepare)
        .with_retire(retire)
}

fn prepare(world: &mut World, entity: Entity) -> bool {
    install_runtime(world);
    world.watch_component_revision::<Popover>();
    world.watch_component_revision::<Parent>();
    if !world.has::<PopoverState>(entity) {
        world.watch_component_in_group::<PopoverState>(crate::ecs::world::RevisionGroup::Geometry);
        world.watch_component_in_group::<PopoverState>(
            crate::ecs::world::RevisionGroup::NonStyleGeometry,
        );
        world.insert(entity, PopoverState::default());
        return true;
    }
    false
}

fn retire(world: &mut World, entity: Entity) {
    if !world.has::<Popover>(entity) {
        world.remove::<PopoverState>(entity);
    }
}

pub(crate) fn active(world: &World) -> bool {
    world
        .storage::<PopoverState>()
        .is_some_and(|s| !s.is_empty())
}

#[inline]
pub(crate) fn hidden(world: &World, entity: Entity) -> bool {
    let Some(runtime) = world.resource::<PopoverRuntime>() else {
        return false;
    };
    (runtime.0.hidden)(world, entity)
}

#[inline]
pub(crate) fn is_popover(world: &World, entity: Entity) -> bool {
    let Some(runtime) = world.resource::<PopoverRuntime>() else {
        return false;
    };
    (runtime.0.has_popover)(world, entity)
}

fn hidden_impl(world: &World, entity: Entity) -> bool {
    world.has::<Popover>(entity)
        && world
            .get::<PopoverState>(entity)
            .is_some_and(PopoverState::is_hidden)
}

fn has_popover_impl(world: &World, entity: Entity) -> bool {
    world.has::<Popover>(entity)
}

pub(crate) fn layout_style(world: &World, entity: Entity, layout: &mut LayoutStyle) {
    if !world.has::<Popover>(entity) {
        return;
    }
    // Always measure `Absolute Auto` popovers from `(0, 0)` so the previous frame's
    // resolved offset never shrinks the available auto-sizing width on subsequent frames;
    // `reconcile_popovers` translates the measured subtree to its final anchored rect.
    layout.position = Position::Absolute;
    layout.left = Dimension::Px(Fixed::ZERO);
    layout.top = Dimension::Px(Fixed::ZERO);
}

impl LayoutParticipant for PopoverPlan {
    fn active(world: &World) -> bool {
        active(world)
    }

    fn needed(world: &World) -> bool {
        let Some(popovers) = world.storage::<PopoverState>() else {
            return false;
        };
        popovers.entities().iter().any(|&entity| {
            world.has::<Popover>(entity)
                && !crate::ui::branch::is_authored_hidden_in_tree(world, entity)
        })
    }

    fn prepare(&mut self, world: &World, entities: &[Entity]) -> bool {
        let parent_revision = world.component_revision::<Parent>();
        let popover_revision = world.component_revision::<Popover>();
        if self.valid
            && self.parent_revision == parent_revision
            && self.popover_revision == popover_revision
        {
            return false;
        }
        self.parent_revision = parent_revision;
        self.popover_revision = popover_revision;
        self.valid = true;
        self.entities.clear();
        self.entities.extend(
            entities.iter().copied().filter(|&entity| {
                world.has::<PopoverState>(entity) && world.has::<Popover>(entity)
            }),
        );
        true
    }

    fn has_geometry(&self) -> bool {
        !self.entities.is_empty()
    }

    fn needs_geometry(&self, entity: Entity) -> bool {
        self.entities.contains(&entity)
    }

    fn invalidate(&mut self) {
        self.valid = false;
    }

    fn reconcile(
        &mut self,
        world: &mut World,
        layout: &mut PreparedLayout<'_>,
    ) -> Result<PropertyChange, crate::ui::render_system::TextLayoutFailure> {
        Ok(reconcile_popovers(
            world,
            layout.tree,
            layout.entities,
            layout.paths,
            self,
            layout.viewport,
        ))
    }

    #[cfg(test)]
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }
}

fn ancestor_screen_clip(world: &World, entity: Entity, viewport: Rect) -> Option<Rect> {
    let mut clip = viewport;
    let mut current = world.get::<Parent>(entity).map(|p| p.0);
    let mut hops = 0u16;
    while let Some(anc) = current {
        if hops > 512 {
            break;
        }
        hops += 1;
        let clips = world.get::<Style>(anc).is_some_and(|s| s.clip_children)
            || world.has::<crate::input::event::scroll::ScrollConfig>(anc);
        if clips {
            if let Some((rect, affine, projective)) =
                crate::ui::geometry::widget_render_geometry(world, anc)
            {
                let inner = crate::ui::widgets::scrollbar::scroll_viewport_rect(
                    world,
                    anc,
                    rect,
                    world.get::<Style>(anc),
                );
                let bounds =
                    crate::ui::geometry::transformed_clip_bounds(inner, affine, projective)?;
                clip = clip.intersect(&bounds)?;
            }
        }
        current = world.get::<Parent>(anc).map(|p| p.0);
    }
    Some(clip)
}

fn entity_screen_rect(world: &World, target: Entity) -> Option<Rect> {
    let (rect, affine, projective) = crate::ui::geometry::widget_render_geometry(world, target)?;
    crate::ui::geometry::transformed_clip_bounds(rect, affine, projective)
}

fn resolve_anchor_rect(world: &mut World, popover: Popover, viewport: Rect) -> Option<Rect> {
    match popover.anchor {
        AnchorTarget::Point(pt) => Some(Rect::new(pt.x, pt.y, Fixed::ZERO, Fixed::ZERO)),
        AnchorTarget::Entity(target) => {
            if !world.is_alive(target) || crate::ui::branch::is_hidden_in_tree(world, target) {
                return None;
            }
            let rect = entity_screen_rect(world, target)?;
            if popover.hide_when_anchor_clipped {
                let clip = ancestor_screen_clip(world, target, viewport)?;
                let visible = rect.intersect(&clip)?;
                if visible.w <= Fixed::ZERO || visible.h <= Fixed::ZERO {
                    return None;
                }
            }
            Some(rect)
        }
        AnchorTarget::Caret(editor) => {
            if !world.is_alive(editor) || crate::ui::branch::is_hidden_in_tree(world, editor) {
                return None;
            }
            if popover.hide_when_anchor_clipped {
                let rect = entity_screen_rect(world, editor)?;
                let clip = ancestor_screen_clip(world, editor, viewport)?;
                let visible = rect.intersect(&clip)?;
                if visible.w <= Fixed::ZERO || visible.h <= Fixed::ZERO {
                    return None;
                }
            }
            // Ensure editor text layout is ready even on Frame 1 before the final text publish pass.
            let mut caret = crate::ui::widgets::text_editing::geometry::caret_rect(world, editor);
            if caret.is_none() {
                crate::ui::widgets::text_editing::geometry::ensure_editor_layout(world, editor);
                caret = crate::ui::widgets::text_editing::geometry::caret_rect(world, editor);
            }
            if caret.is_none() {
                caret = world
                    .get::<crate::ui::text_input::LiveCaretProvider>(editor)
                    .and_then(|provider| (provider.0)(world, editor));
            }
            if caret.is_none() && !world.has::<crate::ui::widgets::TextEditing>(editor) {
                caret = world
                    .get::<crate::ui::text_input::TextInputCaret>(editor)
                    .and_then(|c| c.rect);
            }
            if let Some(rect) = caret {
                return Some(rect);
            }
            // Fallback to editor border rect if caret is currently inactive/unfocused.
            let rect = entity_screen_rect(world, editor)?;
            Some(Rect::new(rect.x, rect.y, Fixed::ONE, rect.h))
        }
    }
}

fn screen_to_parent_local(world: &World, entity: Entity, screen_pos: Point) -> Option<Point> {
    let Some(parent) = world.get::<Parent>(entity).map(|p| p.0) else {
        return Some(screen_pos);
    };
    let (parent_rect, affine, projective) =
        crate::ui::geometry::widget_render_geometry(world, parent)?;
    let parent_bw = world
        .get::<Style>(parent)
        .map_or(Fixed::ZERO, Style::border_inset);
    let scroll = world
        .get::<ScrollOffset>(parent)
        .copied()
        .unwrap_or_default();
    let parent_transform = if projective.is_identity() {
        Transform3D::from(affine)
    } else {
        projective
    }
    .compose(&Transform3D::translate(
        parent_rect.x + parent_bw - scroll.x,
        parent_rect.y + parent_bw - scroll.y,
    ));
    let inv = parent_transform.inverse()?;
    let mapped = inv.apply_point(screen_pos)?;
    Some(mapped)
}

fn parent_padding_origin(world: &World, entity: Entity) -> Point {
    let Some(parent) = world.get::<Parent>(entity).map(|p| p.0) else {
        return Point::ZERO;
    };
    let origin = world
        .get::<ComputedRect>(parent)
        .map_or(Rect::ZERO, |r| r.0);
    let bw = world
        .get::<Style>(parent)
        .map_or(Fixed::ZERO, Style::border_inset);
    Point::new(origin.x + bw, origin.y + bw)
}

fn reconcile_popovers(
    world: &mut World,
    tree: &mut SnapshotTree,
    entities: &[Entity],
    paths: &crate::ui::layout::paths::LayoutPaths,
    plan: &PopoverPlan,
    viewport: Rect,
) -> PropertyChange {
    if plan.entities.is_empty() {
        return PropertyChange::Unchanged;
    }
    crate::ui::layout_geometry::publish(world, tree, entities, paths, viewport);
    let mut changed = PropertyChange::Unchanged;

    for &entity in &plan.entities {
        let Some(popover) = world.get::<Popover>(entity).copied() else {
            continue;
        };
        let Some(node_idx) = paths.node_index(tree, entity) else {
            continue;
        };
        let rect = tree.node(node_idx).rect;
        let pw = rect.w;
        let ph = rect.h;

        let next = resolve_anchor_rect(world, popover, viewport).and_then(|anchor_rect| {
            let (screen_pos, chosen) = compute_placement(
                anchor_rect,
                pw,
                ph,
                viewport,
                popover.placement,
                popover.offset,
                popover.flip,
                popover.clamp,
            );
            let local_pos = screen_to_parent_local(world, entity, screen_pos)?;
            Some(ResolvedPopover {
                local_pos,
                placement: chosen,
            })
        });

        let prev = world.get::<PopoverState>(entity).and_then(|s| s.resolved);
        let state_changed = prev != next;
        if state_changed {
            if let Some(state) = world.get_mut::<PopoverState>(entity) {
                state.resolved = next;
            }
            world.invalidate_subtree_visual(entity);
            changed = changed.merge(PropertyChange::Transform);
        }

        let mut publish = state_changed;
        if let Some(resolved) = next {
            let origin = parent_padding_origin(world, entity);
            let target_rect = Rect::new(
                origin.x + resolved.local_pos.x,
                origin.y + resolved.local_pos.y,
                pw,
                ph,
            );
            let prev_rect = {
                let styles = LayoutStyleReader::new(world);
                let next_style = styles.style(entity);
                let next_hash = hash_layout_style_with_insets(&next_style, styles.insets(entity));
                let node = tree.node_mut(node_idx);
                node.set_style_with_hash(&next_style, next_hash);
                let prev = node.rect;
                if prev != target_rect {
                    compute_snapshot_subtree(
                        tree,
                        node_idx,
                        &styles,
                        crate::ui::layout::LayoutEnv::new(None, viewport),
                        target_rect.x,
                        target_rect.y,
                        target_rect.w,
                        target_rect.h,
                    );
                }
                prev
            };
            if prev_rect != target_rect {
                changed = changed.merge(PropertyChange::Transform);
                crate::ui::render_system::write_computed_rects_subtree(tree, node_idx, world);
                publish = true;
            }
        }
        if publish {
            crate::ui::layout_geometry::publish_subtree(world, tree, entity, paths, viewport);
        }
    }

    changed
}

/// Handle a global `PointerDown` for active popovers.
///
/// Emits [`Dismissed`] on every visible mounted popover whose [`DismissPolicy`] is
/// not [`DismissPolicy::Manual`] when the click falls outside the popover's subtree.
/// Returns `true` if any dismissed popover requested [`DismissPolicy::ConsumeOutsideClick`].
fn handle_outside_pointer_down_impl(
    world: &mut World,
    target: Option<Entity>,
    point: Point,
) -> bool {
    let Point { x, y } = point;
    let Some(storage) = world.storage::<Popover>() else {
        return false;
    };
    if storage.is_empty() {
        return false;
    }

    // Stack-first buffer (0 heap allocations for <= 16 concurrent popovers) with
    // dynamic overflow so > 16 popovers are never silently skipped.
    let mut inline: [(Entity, DismissPolicy); 16] = [(
        Entity {
            id: 0,
            generation: 0,
        },
        DismissPolicy::Manual,
    ); 16];
    let mut inline_len = 0usize;
    let mut overflow: Option<Vec<(Entity, DismissPolicy)>> = None;

    for (entity, popover) in storage.iter() {
        if popover.dismiss == DismissPolicy::Manual {
            continue;
        }
        if !world.is_alive(entity)
            || !crate::ui::layers::AppLayers::is_mounted_or_unmanaged(world, entity)
            || crate::ui::branch::is_hidden_in_tree(world, entity)
        {
            continue;
        }
        let inside_subtree =
            target.is_some_and(|hit| crate::ui::branch::is_in_subtree(world, entity, hit));
        let inside_rect = entity_screen_rect(world, entity)
            .or_else(|| world.get::<ComputedRect>(entity).map(|r| r.0))
            .is_some_and(|r| rect_contains(r, x, y));
        if !inside_subtree && !inside_rect {
            if inline_len < inline.len() {
                inline[inline_len] = (entity, popover.dismiss);
                inline_len += 1;
            } else {
                overflow
                    .get_or_insert_with(Vec::new)
                    .push((entity, popover.dismiss));
            }
        }
    }

    if inline_len == 0 {
        return false;
    }

    let mut consume = false;
    for &(entity, policy) in &inline[..inline_len] {
        let _ = crate::input::event::emission::submit(
            world,
            entity,
            Dismissed {
                reason: DismissReason::OutsideClick,
            },
        );
        if policy == DismissPolicy::ConsumeOutsideClick {
            consume = true;
        }
    }
    if let Some(extra) = overflow {
        for (entity, policy) in extra {
            let _ = crate::input::event::emission::submit(
                world,
                entity,
                Dismissed {
                    reason: DismissReason::OutsideClick,
                },
            );
            if policy == DismissPolicy::ConsumeOutsideClick {
                consume = true;
            }
        }
    }
    consume
}

fn is_escape_dismissible(world: &World, entity: Entity) -> bool {
    let Some(popover) = world.get::<Popover>(entity) else {
        return false;
    };
    popover.dismiss != DismissPolicy::Manual
        && world.is_alive(entity)
        && crate::ui::layers::AppLayers::is_mounted_or_unmanaged(world, entity)
        && !crate::ui::branch::is_hidden_in_tree(world, entity)
}

/// Find the topmost visible mounted popover under `root` (reverse paint order: last child wins).
fn find_topmost_popover_in_subtree(world: &World, root: Entity, depth: u16) -> Option<Entity> {
    if depth > 256 || !world.is_alive(root) || world.has::<crate::ui::Hidden>(root) {
        return None;
    }
    if let Some(children) = world.get::<crate::ui::Children>(root) {
        for &child in children.0.iter().rev() {
            if let Some(found) = find_topmost_popover_in_subtree(world, child, depth + 1) {
                return Some(found);
            }
        }
    }
    if is_escape_dismissible(world, root) {
        Some(root)
    } else {
        None
    }
}

fn topmost_escape_popover(world: &World) -> Option<Entity> {
    if !world
        .storage::<Popover>()
        .is_some_and(|storage| !storage.is_empty())
    {
        return None;
    }
    if let Some(layers) = world.resource::<crate::ui::layers::AppLayers>() {
        for (_, root) in layers.top_down() {
            if let Some(found) = find_topmost_popover_in_subtree(world, root, 0) {
                return Some(found);
            }
        }
    }
    // Fallback for unmanaged worlds without `AppLayers`: pick the last eligible storage entry.
    let storage = world.storage::<Popover>()?;
    let mut chosen = None;
    for (entity, _) in storage.iter() {
        if is_escape_dismissible(world, entity) {
            chosen = Some(entity);
        }
    }
    chosen
}

/// Returns `true` when at least one visible mounted popover can be dismissed by `Escape`.
fn has_escape_dismissible_impl(world: &World) -> bool {
    topmost_escape_popover(world).is_some()
}

/// Handle an `Escape` key press by dismissing ONLY the topmost visible mounted popover
/// whose [`DismissPolicy`] is not [`DismissPolicy::Manual`].
fn handle_escape_impl(world: &mut World) -> bool {
    let Some(entity) = topmost_escape_popover(world) else {
        return false;
    };
    let _ = crate::input::event::emission::submit(
        world,
        entity,
        Dismissed {
            reason: DismissReason::Escape,
        },
    );
    true
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/popover.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../../proofs/kani/ui/widgets/popover.rs"]
mod kani_proofs;
