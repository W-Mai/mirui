use super::contract::{EntityNotification, EntitySource, Event, EventKey};
use super::listeners::InputBranch;
use crate::ecs::{DeferredCommands, Entity, World};
use crate::types::Rect;
use crate::ui::retained::InputLease;
use crate::ui::{Children, ComputedRect, UserState};
use core::cell::Cell;

/// Keyboard focus entered or left this node. `related` is the other node in the transition.
#[mirui::native(event(no_emit))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FocusChanged {
    pub focused: bool,
    pub related: Option<Entity>,
}

impl Event for FocusChanged {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

/// Focus notifications available on component nodes.
#[allow(non_upper_case_globals)]
pub trait FocusSelectors: crate::ecs::Component {
    const FocusChanged: EventKey<FocusChanged> = FocusChanged::EVENT;
}
impl<W: crate::ecs::Component> FocusSelectors for W {}

#[derive(Clone, Copy)]
enum FocusIdentity {
    Entity(Entity),
    Retained(InputLease),
}

impl FocusIdentity {
    fn entity(self) -> Entity {
        match self {
            Self::Entity(entity) => entity,
            Self::Retained(lease) => lease.target(),
        }
    }

    fn live(self, world: &World) -> bool {
        match self {
            Self::Entity(entity) => world.is_alive(entity),
            Self::Retained(lease) => lease.valid(world),
        }
    }

    fn capture(world: &World, entity: Entity) -> Self {
        InputLease::capture(world, entity).map_or(Self::Entity(entity), Self::Retained)
    }
}

type FocusNotify = fn(&mut World, Entity, FocusChanged);

#[derive(Default)]
pub(super) struct FocusObserver {
    // Keep FocusChanged emission reachable only from listener installation.
    notify: Cell<Option<FocusNotify>>,
    published: Cell<Option<FocusIdentity>>,
    active_trap: Cell<Option<Entity>>,
}

impl FocusObserver {
    pub(super) fn enable(&self, world: &World) {
        if self.notify.replace(Some(Self::notify)).is_none() {
            self.published.set(
                world
                    .resource::<FocusState>()
                    .and_then(|focus| focus.focused)
                    .map(|entity| FocusIdentity::capture(world, entity)),
            );
            if !world
                .resource::<crate::ui::IdMap>()
                .is_some_and(crate::ui::IdMap::is_building)
            {
                self.active_trap.set(active_focus_trap(world));
            }
        }
    }

    pub(super) fn observe(&self, world: &mut World) {
        // Never activate or clamp a FocusScope trap while a `ui!` composition
        // batch is half-constructed (attach hooks can run before later siblings
        // carrying `InitialFocus` have been spawned).
        if world
            .resource::<crate::ui::IdMap>()
            .is_some_and(crate::ui::IdMap::is_building)
        {
            return;
        }
        let old = self.published.get();
        let trap = active_focus_trap(world);
        let prev_trap = self.active_trap.replace(trap);
        let requested = world
            .resource::<FocusState>()
            .and_then(|focus| focus.focused);
        let valid = requested.filter(|&entity| {
            old.is_none_or(|old| old.entity() != entity || old.live(world))
                && focus_observed_valid(world, entity, trap)
        });
        let old_valid_in_trap = |scope| {
            old.filter(|old| {
                old.live(world) && focus_observed_valid(world, old.entity(), Some(scope))
            })
            .map(FocusIdentity::entity)
        };
        let current = match (valid, trap) {
            (Some(entity), _) => Some(entity),
            (None, Some(scope)) => {
                let trap_entered = prev_trap != Some(scope);
                let preserved = old_valid_in_trap(scope);
                if trap_entered {
                    resolve_trap_initial(world, scope)
                } else if requested.is_some() {
                    // If focus was already inside this active trap and an out-of-trap
                    // focus target was requested, preserve the existing live focus
                    // instead of snapping back to the scope's initial target.
                    preserved
                        .filter(|&prev| requested != Some(prev))
                        .or_else(|| resolve_trap_initial(world, scope))
                } else if old.is_some() && preserved.is_none() {
                    // The previously focused control inside this active trap was
                    // hidden, retired, disabled, or despawned (clearing
                    // `FocusState.focused`); move focus to the trap's fallback.
                    resolve_trap_initial(world, scope)
                } else {
                    // Intentional blur (or already blurred) while trap stays active.
                    None
                }
            }
            (None, None) => None,
        };
        if current != requested
            && let Some(focus) = world.resource_mut::<FocusState>()
        {
            focus.focused = current;
        }
        if old.map(FocusIdentity::entity) == current {
            return;
        }
        crate::ui::render_system::output_plan::invalidate_measurements(world);
        if let Some(old) = old.filter(|old| old.live(world))
            && world.has::<crate::ui::Style>(old.entity())
        {
            world.invalidate_visual(old.entity());
        }
        if let Some(entity) = current
            && world.has::<crate::ui::Style>(entity)
        {
            world.invalidate_visual(entity);
        }
        self.published
            .set(current.map(|entity| FocusIdentity::capture(world, entity)));
        let Some(notify) = self.notify.get() else {
            return;
        };
        if let Some(old) = old.filter(|old| old.live(world)) {
            notify(
                world,
                old.entity(),
                FocusChanged {
                    focused: false,
                    related: current,
                },
            );
        }
        if let Some(entity) = current {
            notify(
                world,
                entity,
                FocusChanged {
                    focused: true,
                    related: old.map(FocusIdentity::entity),
                },
            );
        }
    }

    fn notify(world: &mut World, entity: Entity, event: FocusChanged) {
        if let Err(error) = super::emission::submit_if_listened(world, entity, event) {
            crate::warn!(target: "mirui::event::focus", "focus notification skipped: {:?}", error);
        }
    }
}

/// Marker component: this entity can receive keyboard/char input.
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct Focusable;
impl crate::ecs::Component for Focusable {}

/// Marker component indicating the preferred initial focus target inside a
/// trapping [`FocusScope`].
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InitialFocus;

/// Controls whether pointer activation changes keyboard focus. The closest explicit policy on the hit node or an ancestor applies.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerFocus {
    /// Focus the closest focusable ancestor, or clear focus when none exists.
    #[default]
    Automatic,
    /// Keep the current keyboard focus while allowing pointer input normally.
    Preserve,
}

/// World resource tracking which entity currently has keyboard focus.
#[mirui::native(resource)]
#[derive(Clone, Copy, Default)]
pub struct FocusState {
    pub focused: Option<Entity>,
}

/// Cardinal direction for 2D spatial focus navigation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusDirection {
    Up,
    Down,
    Left,
    Right,
}

/// Marks a subtree as a focus navigation scope, optionally trapping keyboard
/// and directional focus inside it while it is live, visible, and enabled
/// (for example a modal dialog on [`AppLayer::Top`][crate::ui::AppLayer::Top]).
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusScope {
    /// When `true`, focus navigation and focus clamping stay confined to
    /// focusable descendants of this entity while it is the topmost active trap.
    pub trap: bool,
    /// Optional preferred focus target entered automatically when this trapped
    /// scope becomes active or when navigation enters without a current focus.
    pub initial: Option<Entity>,
}

impl FocusScope {
    /// Create a non-trapping focus scope.
    #[inline]
    pub const fn new() -> Self {
        Self {
            trap: false,
            initial: None,
        }
    }

    /// Create a trapping modal focus scope (e.g. for a dialog overlay).
    #[inline]
    pub const fn modal() -> Self {
        Self {
            trap: true,
            initial: None,
        }
    }

    /// Set whether this scope traps focus inside its subtree.
    #[inline]
    pub const fn with_trap(mut self, trap: bool) -> Self {
        self.trap = trap;
        self
    }

    /// Set the preferred initial focus target for this scope.
    #[inline]
    pub const fn with_initial(mut self, entity: Entity) -> Self {
        self.initial = Some(entity);
        self
    }
}

const MAX_SCOPE_DEPTH: usize = 64;

fn scope_node_active(world: &World, entity: Entity) -> bool {
    world.is_alive(entity)
        && !crate::ui::branch::is_effectively_hidden(world, entity)
        && !crate::anim::is_exiting(world, entity)
        && crate::ui::retained::enabled(world, entity)
        && !matches!(world.get::<UserState>(entity), Some(UserState::Disabled))
        && !world.has::<super::InputBlocked>(entity)
}

fn scope_entity_active(world: &World, entity: Entity) -> bool {
    world.is_alive(entity)
        && crate::ui::retained::enabled(world, entity)
        && InputBranch::scan(world, entity).is_ok_and(|branch| branch.allowed())
}

fn find_topmost_trap_in_subtree(world: &World, entity: Entity, depth: usize) -> Option<Entity> {
    if depth >= MAX_SCOPE_DEPTH {
        return None;
    }
    let active = if depth == 0 {
        scope_entity_active(world, entity)
    } else {
        scope_node_active(world, entity)
    };
    if !active {
        return None;
    }
    if let Some(children) = world.get::<Children>(entity) {
        for &child in children.0.iter().rev() {
            if let Some(found) = find_topmost_trap_in_subtree(world, child, depth + 1) {
                return Some(found);
            }
        }
    }
    world
        .get::<FocusScope>(entity)
        .filter(|scope| scope.trap)
        .map(|_| entity)
}

fn find_initial_focus_in_subtree(
    world: &World,
    scope: Entity,
    entity: Entity,
    depth: usize,
) -> Option<Entity> {
    if depth >= MAX_SCOPE_DEPTH {
        return None;
    }
    let active = if depth == 0 {
        scope_entity_active(world, entity)
    } else {
        scope_node_active(world, entity)
    };
    if !active {
        return None;
    }
    if world.has::<InitialFocus>(entity) && focus_candidate_eligible(world, entity, Some(scope)) {
        return Some(entity);
    }
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            if let Some(found) = find_initial_focus_in_subtree(world, scope, child, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RootLink {
    UnderRoot,
    MissingParent,
    Detached,
}

fn entity_under_root(world: &World, root: Entity, mut entity: Entity) -> RootLink {
    if !world.is_alive(root) {
        return RootLink::Detached;
    }
    let parents = world.storage::<crate::ui::Parent>();
    let children = world.storage::<crate::ui::Children>();
    let mut depth = 0usize;
    loop {
        if depth >= MAX_SCOPE_DEPTH {
            return RootLink::Detached;
        }
        if entity == root {
            return RootLink::UnderRoot;
        }
        let Some(parent) = parents.and_then(|parents| parents.get(entity)) else {
            return RootLink::MissingParent;
        };
        if !children
            .and_then(|children| children.get(parent.0))
            .is_some_and(|list| list.0.contains(&entity))
        {
            return RootLink::Detached;
        }
        entity = parent.0;
        depth += 1;
    }
}

/// Return the topmost live, visible, enabled [`FocusScope`] with `trap == true`.
///
/// Walks active same-display layers from top to bottom (`System -> Top -> Main -> Bottom`)
/// in reverse painter order without allocating.
pub fn active_focus_trap(world: &World) -> Option<Entity> {
    let scopes = world.storage::<FocusScope>()?;
    if scopes.is_empty() {
        return None;
    }
    // Fast O(scopes.len()) pre-filter: most apps have 0–2 FocusScopes (often retained
    // inside hidden modal branches). Avoid walking entire display layer trees on every
    // `FocusObserver::observe` callback when zero or one trapping scope is active.
    let mut single_active: Option<Entity> = None;
    let mut active_count = 0usize;
    for (entity, scope) in scopes.iter() {
        if scope.trap && scope_entity_active(world, entity) {
            if active_count == 0 {
                single_active = Some(entity);
            }
            active_count += 1;
        }
    }
    if active_count == 0 {
        return None;
    }
    if let Some(layers) = world.resource::<crate::ui::layers::AppLayers>()
        && layers.has_live_roots(world)
    {
        if active_count == 1
            && let Some(candidate) = single_active
        {
            let mut needs_subtree_scan = false;
            for (_, root) in layers.top_down() {
                if !world.is_alive(root) {
                    continue;
                }
                match entity_under_root(world, root, candidate) {
                    RootLink::UnderRoot => return Some(candidate),
                    RootLink::MissingParent => {
                        needs_subtree_scan = true;
                    }
                    RootLink::Detached => {}
                }
            }
            if !needs_subtree_scan {
                return None;
            }
        }
        for (_, root) in layers.top_down() {
            if !world.is_alive(root) {
                continue;
            }
            if let Some(found) = find_topmost_trap_in_subtree(world, root, 0) {
                return Some(found);
            }
        }
        return None;
    }
    if let Some(root) = world.resource::<crate::ui::WidgetRoot>()
        && world.is_alive(root.0)
    {
        if active_count == 1
            && let Some(candidate) = single_active
        {
            match entity_under_root(world, root.0, candidate) {
                RootLink::UnderRoot => return Some(candidate),
                RootLink::Detached => return None,
                RootLink::MissingParent => {}
            }
        }
        return find_topmost_trap_in_subtree(world, root.0, 0);
    }
    if world.resource::<crate::ui::layers::AppLayers>().is_some()
        || world.resource::<crate::ui::WidgetRoot>().is_some()
    {
        return None;
    }
    let mut fallback = None;
    for (entity, scope) in scopes.iter() {
        if scope.trap && scope_entity_active(world, entity) {
            fallback = Some(entity);
        }
    }
    fallback
}

fn focus_observed_valid(world: &World, entity: Entity, trap: Option<Entity>) -> bool {
    scope_entity_active(world, entity)
        && crate::ui::layers::AppLayers::is_mounted_or_unmanaged(world, entity)
        && trap.is_none_or(|scope| crate::ui::branch::is_in_subtree(world, scope, entity))
}

fn focus_candidate_eligible(world: &World, entity: Entity, trap: Option<Entity>) -> bool {
    world.has::<Focusable>(entity) && focus_observed_valid(world, entity, trap)
}

fn focus_candidate_rect(world: &World, entity: Entity) -> Option<Rect> {
    let rect = world.get::<ComputedRect>(entity)?.0;
    (rect.w > crate::types::Fixed::ZERO && rect.h > crate::types::Fixed::ZERO).then_some(rect)
}

fn resolve_trap_initial(world: &World, scope: Entity) -> Option<Entity> {
    if let Some(initial) = world.get::<FocusScope>(scope)?.initial
        && focus_candidate_eligible(world, initial, Some(scope))
    {
        return Some(initial);
    }
    if world
        .storage::<InitialFocus>()
        .is_some_and(|storage| !storage.is_empty())
        && let Some(marked) = find_initial_focus_in_subtree(world, scope, scope, 0)
    {
        return Some(marked);
    }
    first_eligible_in_reading_order(world, Some(scope))
}

/// Apply pointer-tap focus while respecting any active [`FocusScope`] trap.
///
/// Tapping a focusable widget inside the active trap focuses it; tapping
/// outside the trap or on a non-focusable scrim/background preserves the
/// current focus instead of clearing it or jumping back to the trap's initial
/// target.
pub(crate) fn apply_pointer_tap_focus(world: &mut World, target: Option<Entity>) {
    if let Some(trap) = active_focus_trap(world) {
        if let Some(entity) = target
            && crate::ui::branch::is_in_subtree(world, trap, entity)
            && let Some(focus) = world.resource_mut::<FocusState>()
        {
            focus.focused = Some(entity);
        }
        return;
    }
    if let Some(focus) = world.resource_mut::<FocusState>() {
        focus.focused = target;
    }
}

fn set_focused(world: &mut World, target: Option<Entity>) {
    if let Some(focus) = world.resource_mut::<FocusState>() {
        focus.focused = target;
    } else {
        world.insert_resource(FocusState { focused: target });
    }
}

/// Explicitly focus `target` if it is live, [`Focusable`], visible, enabled,
/// and inside any active [`FocusScope`] trap. Returns `true` when focus was set.
pub fn focus_entity(world: &mut World, target: Entity) -> bool {
    let trap = active_focus_trap(world);
    if !focus_candidate_eligible(world, target, trap) {
        return false;
    }
    set_focused(world, Some(target));
    true
}

/// Clear keyboard focus.
pub fn blur_focus(world: &mut World) {
    set_focused(world, None);
}

type ReadingKey = (i32, i32, u32, u32);
type SpatialScore = (i64, i64, i32, i32, u32);

fn reading_key(entity: Entity, rect: Rect) -> ReadingKey {
    (
        rect.y.to_bits(),
        rect.x.to_bits(),
        entity.id,
        entity.generation,
    )
}

fn reading_key_of(world: &World, entity: Entity) -> ReadingKey {
    focus_candidate_rect(world, entity)
        .map(|rect| reading_key(entity, rect))
        .unwrap_or((i32::MAX, i32::MAX, entity.id, entity.generation))
}

fn current_eligible_focus(world: &World, trap: Option<Entity>) -> Option<Entity> {
    world
        .resource::<FocusState>()
        .and_then(|focus| focus.focused)
        .filter(|&entity| focus_candidate_eligible(world, entity, trap))
}

fn first_eligible_in_reading_order(world: &World, trap: Option<Entity>) -> Option<Entity> {
    let focusables = world.storage::<Focusable>()?;
    let mut best: Option<(Entity, ReadingKey)> = None;
    for (entity, _) in focusables.iter() {
        if !focus_candidate_eligible(world, entity, trap) {
            continue;
        }
        let key = reading_key_of(world, entity);
        if best.is_none_or(|(_, best_key)| key < best_key) {
            best = Some((entity, key));
        }
    }
    best.map(|(entity, _)| entity)
}

fn spatial_score(
    cur: Rect,
    cand: Rect,
    direction: FocusDirection,
    entity: Entity,
) -> Option<SpatialScore> {
    let cur_l = i64::from(cur.x.to_bits());
    let cur_r = cur_l + i64::from(cur.w.to_bits());
    let cur_t = i64::from(cur.y.to_bits());
    let cur_b = cur_t + i64::from(cur.h.to_bits());

    let cand_l = i64::from(cand.x.to_bits());
    let cand_r = cand_l + i64::from(cand.w.to_bits());
    let cand_t = i64::from(cand.y.to_bits());
    let cand_b = cand_t + i64::from(cand.h.to_bits());

    let cur_cx2 = cur_l + cur_r;
    let cur_cy2 = cur_t + cur_b;
    let cand_cx2 = cand_l + cand_r;
    let cand_cy2 = cand_t + cand_b;

    let (primary2, ortho2, primary_gap, ortho_gap) = match direction {
        FocusDirection::Right => (
            cand_cx2 - cur_cx2,
            (cand_cy2 - cur_cy2).abs(),
            (cand_l - cur_r).max(0),
            (cand_t - cur_b).max(cur_t - cand_b).max(0),
        ),
        FocusDirection::Left => (
            cur_cx2 - cand_cx2,
            (cand_cy2 - cur_cy2).abs(),
            (cur_l - cand_r).max(0),
            (cand_t - cur_b).max(cur_t - cand_b).max(0),
        ),
        FocusDirection::Down => (
            cand_cy2 - cur_cy2,
            (cand_cx2 - cur_cx2).abs(),
            (cand_t - cur_b).max(0),
            (cand_l - cur_r).max(cur_l - cand_r).max(0),
        ),
        FocusDirection::Up => (
            cur_cy2 - cand_cy2,
            (cand_cx2 - cur_cx2).abs(),
            (cur_t - cand_b).max(0),
            (cand_l - cur_r).max(cur_l - cand_r).max(0),
        ),
    };

    if primary2 <= 0 {
        return None;
    }

    let edge_metric = primary_gap
        .saturating_mul(primary_gap)
        .saturating_add(ortho_gap.saturating_mul(ortho_gap).saturating_mul(4));
    let primary = primary2 / 2;
    let ortho = ortho2 / 2;
    let center_metric = primary
        .saturating_mul(primary)
        .saturating_add(ortho.saturating_mul(ortho).saturating_mul(4));

    Some((
        edge_metric,
        center_metric,
        cand.y.to_bits(),
        cand.x.to_bits(),
        entity.id,
    ))
}

/// Move keyboard focus spatially in `direction` using [`ComputedRect`] geometry.
///
/// Respects the topmost active trapping [`FocusScope`]. If no valid focusable
/// currently holds focus (or current focus lies outside an active trap), enters
/// the trap's `initial` target if eligible or the first eligible candidate in
/// reading order. Returns the newly focused entity, or `None` if no candidate
/// exists in that direction. Performs zero heap allocations.
pub fn move_focus(world: &mut World, direction: FocusDirection) -> Option<Entity> {
    let trap = active_focus_trap(world);
    let current = current_eligible_focus(world, trap);

    let Some(cur_entity) = current else {
        let initial = trap
            .and_then(|scope| resolve_trap_initial(world, scope))
            .or_else(|| first_eligible_in_reading_order(world, trap))?;
        set_focused(world, Some(initial));
        return Some(initial);
    };

    let Some(cur_rect) = focus_candidate_rect(world, cur_entity) else {
        let fallback = first_eligible_in_reading_order(world, trap)?;
        set_focused(world, Some(fallback));
        return Some(fallback);
    };

    let mut best: Option<(Entity, SpatialScore)> = None;
    if let Some(focusables) = world.storage::<Focusable>() {
        for (entity, _) in focusables.iter() {
            if entity == cur_entity || !focus_candidate_eligible(world, entity, trap) {
                continue;
            }
            let Some(cand_rect) = focus_candidate_rect(world, entity) else {
                continue;
            };
            let Some(score) = spatial_score(cur_rect, cand_rect, direction, entity) else {
                continue;
            };
            if best.is_none_or(|(_, best_score)| score < best_score) {
                best = Some((entity, score));
            }
        }
    }

    let next = best.map(|(entity, _)| entity)?;
    set_focused(world, Some(next));
    Some(next)
}

fn cycle_focus(world: &mut World, forward: bool) -> Option<Entity> {
    let trap = active_focus_trap(world);
    let current = current_eligible_focus(world, trap);
    let current_key = current.map(|entity| reading_key_of(world, entity));

    let mut wrap_target: Option<(Entity, ReadingKey)> = None;
    let mut adjacent: Option<(Entity, ReadingKey)> = None;

    if let Some(focusables) = world.storage::<Focusable>() {
        for (entity, _) in focusables.iter() {
            if !focus_candidate_eligible(world, entity, trap) {
                continue;
            }
            let key = reading_key_of(world, entity);

            if forward {
                if wrap_target.is_none_or(|(_, k)| key < k) {
                    wrap_target = Some((entity, key));
                }
                if let Some(cur_k) = current_key
                    && key > cur_k
                    && adjacent.is_none_or(|(_, k)| key < k)
                {
                    adjacent = Some((entity, key));
                }
            } else {
                if wrap_target.is_none_or(|(_, k)| key > k) {
                    wrap_target = Some((entity, key));
                }
                if let Some(cur_k) = current_key
                    && key < cur_k
                    && adjacent.is_none_or(|(_, k)| key > k)
                {
                    adjacent = Some((entity, key));
                }
            }
        }
    }

    let chosen = if current.is_none() {
        trap.and_then(|scope| resolve_trap_initial(world, scope))
            .or_else(|| wrap_target.map(|(entity, _)| entity))
    } else {
        adjacent.or(wrap_target).map(|(entity, _)| entity)
    }?;
    set_focused(world, Some(chosen));
    Some(chosen)
}

/// Advance focus to the next eligible [`Focusable`] in reading order, wrapping
/// cleanly within any active [`FocusScope`] trap. Performs zero heap allocations.
pub fn focus_next(world: &mut World) -> Option<Entity> {
    cycle_focus(world, true)
}

/// Move focus to the previous eligible [`Focusable`] in reading order, wrapping
/// cleanly within any active [`FocusScope`] trap. Performs zero heap allocations.
pub fn focus_prev(world: &mut World) -> Option<Entity> {
    cycle_focus(world, false)
}

#[derive(Clone, Copy)]
pub(crate) enum FocusCommand {
    Entity(Entity),
    Blur,
    Move(FocusDirection),
    Next,
    Prev,
}

fn apply_focus_command(world: &mut World, cmd: FocusCommand) {
    match cmd {
        FocusCommand::Entity(entity) => {
            let _ = focus_entity(world, entity);
        }
        FocusCommand::Blur => blur_focus(world),
        FocusCommand::Move(direction) => {
            let _ = move_focus(world, direction);
        }
        FocusCommand::Next => {
            let _ = focus_next(world);
        }
        FocusCommand::Prev => {
            let _ = focus_prev(world);
        }
    }
}

impl DeferredCommands<'_> {
    /// Queue focusing `entity` after the current callback completes.
    pub fn focus(&mut self, entity: Entity) {
        self.apply_resource(FocusCommand::Entity(entity), apply_focus_command);
    }

    /// Queue clearing keyboard focus after the current callback completes.
    pub fn blur(&mut self) {
        self.apply_resource(FocusCommand::Blur, apply_focus_command);
    }

    /// Queue spatial 2D directional focus navigation after the current callback completes.
    pub fn move_focus(&mut self, direction: FocusDirection) {
        self.apply_resource(FocusCommand::Move(direction), apply_focus_command);
    }

    /// Queue advancing focus to the next eligible focusable widget.
    pub fn focus_next(&mut self) {
        self.apply_resource(FocusCommand::Next, apply_focus_command);
    }

    /// Queue moving focus to the previous eligible focusable widget.
    pub fn focus_prev(&mut self) {
        self.apply_resource(FocusCommand::Prev, apply_focus_command);
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve deferred focus operations (`focus`, `blur`, `move_focus`,
    /// `focus_next`, `focus_prev`).
    pub const fn focus(self, count: usize) -> Self {
        self.resource_value::<FocusCommand>(count)
    }
}

crate::types::wire_mirror!(
    PointerFocus = mirui_schema::input::PointerFocus {
        Automatic,
        Preserve
    }
);

#[cfg(test)]
#[path = "../../../tests/unit/input/event/focus/tests.rs"]
mod tests;
