//! Layout bounds that follow another widget without occupying flex space.

use alloc::vec::Vec;

use crate::anim::Transition;
use crate::ecs::{Entity, World};
use crate::input::event::scroll::ScrollOffset;
use crate::types::{Dimension, Fixed, Point, Rect, Transform3D};
use crate::ui::layout::{
    LayoutStyle, LayoutStyleReader, Position, SnapshotTree, compute_snapshot_subtree,
};
use crate::ui::outputs::graph::OutputGraph;
use crate::ui::prepared_layout::{LayoutParticipant, PreparedLayout};
use crate::ui::property::PropertyChange;
use crate::ui::{ComputedRect, LayoutGeometry, Outputs, Parent, View};

pub(crate) mod clip;
mod motion;

/// Positions this widget around a target's prepared bounds, in its own parent's coordinates.
///
/// Attach with `View(...) [FollowBounds::new(target)]`. The widget does not participate in flex sizing; its children still use normal layout. Missing, hidden, or cyclic targets hide the follower. Removing the component restores the authored layout style.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct FollowBounds {
    /// Source widget whose prepared geometry determines the follower's bounds.
    #[depends_on(LayoutGeometry)]
    pub target: Entity,
    /// Follow resolved content bounds instead of the border box.
    pub content: bool,
    /// Expand the mapped bounds on all sides; negative values inset them.
    pub outset: Fixed,
    /// Translation in the follower parent's coordinates.
    pub offset: Point,
    /// Animate subsequent bounds changes. `None` updates immediately.
    pub transition: Option<Transition>,
}

#[mirui::native]
impl FollowBounds {
    /// Follow a target's border bounds without expansion or translation.
    pub const fn new(target: Entity) -> Self {
        Self {
            target,
            content: false,
            outset: Fixed::ZERO,
            offset: Point::ZERO,
            transition: None,
        }
    }

    /// Select content bounds after resolved padding instead of the border box.
    pub const fn with_content(mut self, content: bool) -> Self {
        self.content = content;
        self
    }

    /// Expand in the follower parent's logical coordinates; negative values inset.
    pub fn with_outset(mut self, outset: impl Into<Fixed>) -> Self {
        self.outset = outset.into();
        self
    }

    /// Translate in the follower parent's logical coordinates.
    pub fn with_offset(mut self, x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
        self.offset = Point::new(x, y);
        self
    }

    /// Animate bounds changes after the first valid placement. A zero duration hint updates immediately.
    pub fn with_transition(mut self, transition: impl Into<Transition>) -> Self {
        self.transition = Some(transition.into());
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Resolved {
    rect: Rect,
    clip: Rect,
}

#[derive(Default)]
pub(crate) struct FollowState {
    geometry: Option<Resolved>,
    warned: bool,
}
impl crate::ecs::Component for FollowState {}

#[derive(Default)]
pub(crate) struct FollowPlan {
    entities: Vec<Entity>,
    graph: OutputGraph,
    follow_revision: u64,
    parent_revision: u64,
    valid: bool,
    #[cfg(test)]
    builds: usize,
}

#[crate::view(component = FollowBounds, invalidation = Visual)]
fn follow_bounds() {}

pub(crate) use follow_bounds::declaration as view_declaration;
/// Registers the layout behavior for followers created through raw ECS operations.
pub fn view() -> View {
    follow_bounds::view()
        .with_prepared_layout::<FollowPlan>()
        .with_layout_style(apply_follow_bounds_layout)
        .with_attach(|scope| {
            let entity = scope.parent();
            prepare(scope.world_mut(), entity);
        })
        .with_reconcile(prepare)
        .with_retire(retire)
        .with_systems(
            const { &[motion::follow_bounds_motion::system()] } as &'static [crate::ecs::System],
        )
}

fn apply_follow_bounds_layout(world: &World, entity: Entity, layout: &mut LayoutStyle) {
    if let Some(state) = world.get::<FollowState>(entity) {
        apply_follow_state(state, layout);
    }
}

fn prepare(world: &mut World, entity: Entity) -> bool {
    world.watch_component_revision::<FollowBounds>();
    world.watch_component_revision::<Parent>();
    let mut changed = motion::prepare(world, entity);
    if !world.has::<FollowState>(entity) {
        world.watch_component_in_group::<FollowState>(crate::ecs::world::RevisionGroup::Geometry);
        world.watch_component_in_group::<FollowState>(
            crate::ecs::world::RevisionGroup::NonStyleGeometry,
        );
        world.insert(entity, FollowState::default());
        changed = true;
    }
    changed
}

fn retire(world: &mut World, entity: Entity) {
    if !world.has::<FollowBounds>(entity) {
        world.remove::<FollowState>(entity);
        world.remove::<motion::FollowMotion>(entity);
    }
}

pub(crate) fn active(world: &World) -> bool {
    world.query::<FollowState>().iter().next().is_some()
}

impl FollowState {
    #[inline(always)]
    pub(crate) fn is_hidden(&self) -> bool {
        self.geometry.is_none()
    }
}

pub(crate) fn hidden(world: &World, entity: Entity) -> bool {
    world.has::<FollowBounds>(entity)
        && world
            .get::<FollowState>(entity)
            .is_some_and(|state| state.geometry.is_none())
}

pub(crate) fn clip(world: &World, entity: Entity) -> Option<Rect> {
    world.get::<FollowBounds>(entity)?;
    world
        .get::<FollowState>(entity)?
        .geometry
        .map(|geometry| geometry.clip)
}

pub(crate) fn apply_follow_state(state: &FollowState, layout: &mut LayoutStyle) {
    let rect = state.geometry.map_or(Rect::ZERO, |geometry| geometry.rect);
    layout.position = Position::Absolute;
    layout.left = Dimension::Px(rect.x);
    layout.top = Dimension::Px(rect.y);
    layout.width = Dimension::Px(rect.w);
    layout.height = Dimension::Px(rect.h);
    layout.min_width = Dimension::Auto;
    layout.max_width = Dimension::Auto;
    layout.min_height = Dimension::Auto;
    layout.max_height = Dimension::Auto;
}

impl FollowPlan {
    pub(crate) fn invalidate(&mut self) {
        self.valid = false;
    }

    pub(crate) fn targets(&self) -> &[Entity] {
        &self.entities
    }

    pub(crate) fn revision(&self) -> [u64; 2] {
        [self.follow_revision, self.parent_revision]
    }

    pub(crate) fn prepare(&mut self, world: &World, entities: &[Entity]) {
        let parent_revision = world.component_revision::<Parent>();
        let follow_revision = world.component_revision::<FollowBounds>();
        if self.valid
            && self.parent_revision == parent_revision
            && self.follow_revision == follow_revision
        {
            return;
        }
        self.parent_revision = parent_revision;
        self.follow_revision = follow_revision;
        self.valid = true;
        #[cfg(test)]
        {
            self.builds += 1;
        }
        self.entities.clear();
        self.graph.clear();
        self.entities
            .extend(entities.iter().copied().filter(|&entity| {
                world.has::<FollowState>(entity) && world.has::<FollowBounds>(entity)
            }));
        if self.entities.is_empty() {
            self.entities = Vec::new();
            self.graph = OutputGraph::default();
            return;
        }
        for _ in &self.entities {
            self.graph.add_node();
        }
        let followers = &self.entities;
        self.graph.resolve_implicit(|producer, consumer| {
            let entity = followers[consumer];
            let source = followers[producer];
            let target = world.get::<FollowBounds>(entity).unwrap().target;
            let parent = world.get::<Parent>(entity).map(|parent| parent.0);
            crate::ui::branch::is_in_subtree(world, source, target)
                || parent
                    .is_some_and(|parent| crate::ui::branch::is_in_subtree(world, source, parent))
        });
    }
}

impl LayoutParticipant for FollowPlan {
    fn active(world: &World) -> bool {
        active(world)
    }
    fn prepare(&mut self, world: &World, entities: &[Entity]) -> bool {
        let valid = self.valid;
        let before = self.revision();
        FollowPlan::prepare(self, world, entities);
        !valid || before != self.revision()
    }
    fn has_geometry(&self) -> bool {
        !self.entities.is_empty()
    }
    fn needs_geometry(&self, entity: Entity) -> bool {
        self.targets().contains(&entity)
    }
    fn invalidate(&mut self) {
        FollowPlan::invalidate(self);
    }
    fn reconcile(
        &mut self,
        world: &mut World,
        layout: &mut PreparedLayout<'_>,
    ) -> Result<PropertyChange, crate::ui::render_system::TextLayoutFailure> {
        Ok(reconcile(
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

fn resolve(world: &World, entity: Entity) -> Option<Resolved> {
    let follow = world.get::<FollowBounds>(entity)?;
    let parent = world.get::<Parent>(entity)?.0;
    let source = world
        .resource::<Outputs<LayoutGeometry>>()?
        .get(follow.target)?;
    let (parent_rect, affine, projective) =
        crate::ui::geometry::widget_render_geometry(world, parent)?;
    let parent_bw = world
        .get::<crate::ui::Style>(parent)
        .map_or(Fixed::ZERO, crate::ui::Style::border_inset);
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
    let transform = parent_transform.inverse()?.compose(&source.transform());
    let local = if follow.content {
        source.content_rect()
    } else {
        source.border_rect()
    };
    let mut rect = Rect::bounding_quad(&transform.apply_rect(local)?).inflate(follow.outset);
    rect.w = rect.w.max(Fixed::ZERO);
    rect.h = rect.h.max(Fixed::ZERO);
    rect.x += follow.offset.x;
    rect.y += follow.offset.y;
    Some(Resolved {
        rect,
        clip: source.clip(),
    })
}

fn assign(world: &mut World, entity: Entity, geometry: Option<Resolved>) -> PropertyChange {
    let geometry = geometry.map(|mut geometry| {
        geometry.rect = motion::redirect(world, entity, geometry.rect);
        geometry
    });
    let previous = world.get::<FollowState>(entity).unwrap();
    let geometry_changed = previous.geometry != geometry;
    if !geometry_changed && previous.warned == geometry.is_none() {
        return PropertyChange::Unchanged;
    }
    let state = world.get_mut::<FollowState>(entity).unwrap();
    if geometry.is_none() && !state.warned {
        crate::warn!(target: "mirui::layout", "FollowBounds has no valid target geometry: {:?}", entity);
    }
    state.warned = geometry.is_none();
    if !geometry_changed {
        return PropertyChange::Unchanged;
    }
    let layout_changed = state.geometry.map(|value| (value.rect.w, value.rect.h))
        != geometry.map(|value| (value.rect.w, value.rect.h));
    state.geometry = geometry;
    if layout_changed {
        world.mark_subtree_dirty(entity);
        PropertyChange::Layout
    } else {
        world.invalidate_subtree_visual(entity);
        PropertyChange::Transform
    }
}

pub(crate) fn reconcile(
    world: &mut World,
    tree: &mut SnapshotTree,
    entities: &[Entity],
    paths: &crate::ui::layout::paths::LayoutPaths,
    plan: &FollowPlan,
    viewport: Rect,
) -> PropertyChange {
    let mut changed = PropertyChange::Unchanged;
    for (index, &entity) in plan.entities.iter().enumerate() {
        if plan.graph.is_blocked(index) {
            changed = changed.merge(assign(world, entity, None));
        }
    }
    crate::ui::layout_geometry::publish(world, tree, entities, paths, viewport);
    for &index in plan.graph.order() {
        let entity = plan.entities[index];
        let geometry = resolve(world, entity);
        let previous = world.get::<FollowState>(entity).unwrap().geometry;
        changed = changed.merge(assign(world, entity, geometry));
        let mut publish = previous != world.get::<FollowState>(entity).unwrap().geometry;
        if let Some(geometry) = world.get::<FollowState>(entity).unwrap().geometry {
            let parent = world.get::<Parent>(entity).unwrap().0;
            let origin = world.get::<ComputedRect>(parent).unwrap().0;
            let parent_bw = world
                .get::<crate::ui::Style>(parent)
                .map_or(Fixed::ZERO, crate::ui::Style::border_inset);
            let node_idx = paths.node_index(tree, entity).unwrap();
            let rect = Rect::new(
                origin.x + parent_bw + geometry.rect.x,
                origin.y + parent_bw + geometry.rect.y,
                geometry.rect.w,
                geometry.rect.h,
            );
            let prev_rect = {
                let styles = LayoutStyleReader::new(world);
                let next_style = styles.style(entity);
                let next_hash = crate::ui::layout::hash_layout_style_with_insets(
                    &next_style,
                    styles.insets(entity),
                );
                let node = tree.node_mut(node_idx);
                node.set_style_with_hash(&next_style, next_hash);
                let prev = node.rect;
                if prev != rect {
                    compute_snapshot_subtree(
                        tree,
                        node_idx,
                        &styles,
                        crate::ui::layout::LayoutEnv::new(None, viewport),
                        rect.x,
                        rect.y,
                        rect.w,
                        rect.h,
                    );
                }
                prev
            };
            if prev_rect != rect {
                changed = changed.merge(if prev_rect.w != rect.w || prev_rect.h != rect.h {
                    PropertyChange::Layout
                } else {
                    PropertyChange::Transform
                });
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

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/follow_bounds/tests.rs"]
mod tests;
