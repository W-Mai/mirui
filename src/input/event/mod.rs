pub(crate) mod binding;
pub(crate) mod callback;
pub(crate) mod capacity;
pub mod contract;
pub mod drag_drop;
pub(crate) mod emission;
pub mod focus;
pub mod gesture;
pub mod hit_test;
pub mod hover;
pub mod input;
pub mod keyboard_state;
pub mod keymap;
pub mod layout;
pub mod lifecycle;
pub(crate) mod listeners;
pub use listeners::InputBlocked;
pub mod multi_tap;
pub(crate) mod notification;
pub(crate) mod physical_key;
pub(crate) mod pointer_capture;
pub mod press;
pub(crate) mod request;
pub(crate) mod runtime;
pub mod scroll;
pub mod sim;
pub(crate) mod view_attach;
pub(crate) mod view_input;

pub use capacity::{EventCapacity, EventCapacityError};
pub use keyboard_state::KeyboardState;
pub use notification::NotificationError;

/// Deliver an [`AppNotification`][contract::AppNotification] event to all installed
/// app-level listeners in `world` with zero heap allocations.
pub(crate) fn emit_app_event<E>(world: &mut World, event: E) -> usize
where
    E: contract::Event<
            Route = contract::AppNotification,
            Source = contract::AppSource,
            Options = (),
        >,
{
    match crate::ui::delivery::notify_app(world, event) {
        Ok(delivered) => delivered,
        Err(error) => {
            crate::warn!(target: "mirui::event", "app event delivery skipped: {:?}", error);
            0
        }
    }
}

/// Broadcast an [`EntityNotification`][contract::EntityNotification] event (such as a
/// hardware button or sensor trigger) to every live, visible entity listening for `E`
/// with zero heap allocations.
pub(crate) fn broadcast_entity_event<E>(world: &mut World, event: E) -> usize
where
    E: contract::Event<
            Route = contract::EntityNotification,
            Source = contract::EntitySource,
            Options = (),
        >,
{
    match crate::ui::delivery::broadcast_entity_event(world, event) {
        Ok(delivered) => delivered,
        Err(error) => {
            crate::warn!(target: "mirui::event", "entity event broadcast skipped: {:?}", error);
            0
        }
    }
}
pub(crate) use pointer_capture::{
    RawPointerCapture, has_active_raw_pointer_capture, raw_pointer_capture_active,
    raw_pointer_capture_target,
};

use crate::ecs::{Entity, World};
use crate::types::Fixed;
use crate::ui::{Parent, UserState};

use gesture::GestureSystem;
use hit_test::hit_test;
use input::{
    InputEvent, PointerButton, PointerCancel, PointerDown, PointerKind, PointerMove, PointerUp,
};
use pointer_capture::{PointerCaptureSlot, record_raw_pointer_capture, take_valid_capture};
use scroll::ScrollDragState;

#[derive(Clone, Copy)]
pub struct PointerCursor {
    pub kind: PointerKind,
    pub id: u8,
    /// Whether the cursor has a current position inside the surface.
    pub present: bool,
    pub(crate) hover_capable: bool,
    pub x: Fixed,
    pub y: Fixed,
    pub down: bool,
    /// Interaction sequence used by cursor feedback.
    pub event_seq: u32,
}

impl Default for PointerCursor {
    fn default() -> Self {
        Self {
            kind: PointerKind::Unknown,
            id: 0,
            present: false,
            hover_capable: false,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            down: false,
            event_seq: 0,
        }
    }
}

impl PointerCursor {
    fn is_inside(x: Fixed, y: Fixed, width: u16, height: u16) -> bool {
        x >= Fixed::ZERO
            && y >= Fixed::ZERO
            && x < Fixed::from_int(width as i32)
            && y < Fixed::from_int(height as i32)
    }

    fn set_pointer(&mut self, kind: PointerKind, id: u8, x: Fixed, y: Fixed, same: bool) {
        if !same {
            self.hover_capable = false;
        }
        self.kind = kind;
        self.id = id;
        self.x = x;
        self.y = y;
    }

    fn update_position(
        &mut self,
        kind: PointerKind,
        id: u8,
        x: Fixed,
        y: Fixed,
        width: u16,
        height: u16,
    ) {
        let same = (self.kind, self.id) == (kind, id);
        if self.down {
            return;
        }
        self.set_pointer(kind, id, x, y, same);
        self.present = Self::is_inside(x, y, width, height);
        self.hover_capable |= kind == PointerKind::Mouse;
    }

    fn update(&mut self, event: &InputEvent, width: u16, height: u16) {
        let Some((kind, id)) = event.pointer_identity() else {
            return;
        };
        let same = (self.kind, self.id) == (kind, id);
        if self.down && !same {
            return;
        }
        match event {
            InputEvent::PointerEnter { .. } => {
                self.kind = kind;
                self.id = id;
                self.present = false;
                self.hover_capable = matches!(kind, PointerKind::Mouse | PointerKind::Pen);
            }
            InputEvent::PointerLeave { .. } if same => self.present = false,
            InputEvent::PointerMove { x, y, .. } => {
                self.set_pointer(kind, id, *x, *y, same);
                self.present = Self::is_inside(*x, *y, width, height);
                self.hover_capable |=
                    kind == PointerKind::Mouse || (kind == PointerKind::Pen && !self.down);
            }
            InputEvent::PointerDown { button, x, y, .. } => {
                if *button == PointerButton::Primary || !self.down {
                    self.set_pointer(kind, id, *x, *y, same);
                    self.present = Self::is_inside(*x, *y, width, height);
                    self.hover_capable |= kind == PointerKind::Mouse;
                    if *button == PointerButton::Primary && !self.down {
                        self.down = true;
                        self.event_seq = self.event_seq.wrapping_add(1);
                    }
                }
            }
            InputEvent::PointerUp { button, x, y, .. } => {
                if *button == PointerButton::Primary {
                    if same && self.down {
                        self.x = *x;
                        self.y = *y;
                        self.present &=
                            Self::is_inside(*x, *y, width, height) && self.hover_capable;
                        self.down = false;
                        self.event_seq = self.event_seq.wrapping_add(1);
                    }
                } else if !self.down {
                    self.set_pointer(kind, id, *x, *y, same);
                    self.hover_capable |= kind == PointerKind::Mouse;
                    self.present = Self::is_inside(*x, *y, width, height) && self.hover_capable;
                }
            }
            InputEvent::PointerCancel { x, y, .. } if same => {
                self.x = *x;
                self.y = *y;
                self.present = false;
                self.hover_capable = false;
                if self.down {
                    self.event_seq = self.event_seq.wrapping_add(1);
                }
                self.down = false;
            }
            _ => {}
        }
    }
}

fn has_active_primary_recognizers(world: &World, pointer: (PointerKind, u8)) -> bool {
    world
        .resource::<ScrollDragState>()
        .is_some_and(|state| state.active && state.pointer == pointer)
        || world
            .resource::<GestureSystem>()
            .is_some_and(|system| system.recognizer.has_active_pointer(pointer))
}

fn is_single_gesture_kind(kind: ::core::any::TypeId) -> bool {
    kind == ::core::any::TypeId::of::<gesture::Tap>()
        || kind == ::core::any::TypeId::of::<gesture::DragStart>()
        || kind == ::core::any::TypeId::of::<gesture::DragMove>()
        || kind == ::core::any::TypeId::of::<gesture::DragEnd>()
        || kind == ::core::any::TypeId::of::<gesture::DragCancel>()
        || kind == ::core::any::TypeId::of::<gesture::LongPress>()
}

fn is_multi_gesture_kind(kind: ::core::any::TypeId) -> bool {
    kind == ::core::any::TypeId::of::<gesture::Pinch>()
        || kind == ::core::any::TypeId::of::<gesture::Rotate>()
}

fn entity_has_view_gesture_hook(
    world: &World,
    entity: Entity,
    matches_kind: fn(::core::any::TypeId) -> bool,
) -> bool {
    let Some(registry) = world.resource::<crate::ui::view::ViewRegistry>() else {
        return false;
    };
    for view in registry.iter() {
        if view
            .component_filter()
            .is_some_and(|kind| !world.has_type(entity, kind))
        {
            continue;
        }
        let Some(inputs) = view.inputs() else {
            continue;
        };
        if !crate::ui::lifecycle::view_input_ready(world, entity, view.registration_id()) {
            continue;
        }
        let Ok(inputs) = inputs.try_borrow() else {
            continue;
        };
        let view_input::InputState::Ready(inputs) = &*inputs else {
            continue;
        };
        if inputs
            .hooks
            .iter()
            .any(|hook| hook.gesture && matches_kind(hook.callback.kind()))
        {
            return true;
        }
    }
    false
}

fn entity_has_single_gesture_listener(world: &World, entity: Entity) -> bool {
    world.has::<drag_drop::Draggable>(entity)
        || runtime::has_entity_any_listener(world, entity, is_single_gesture_kind).unwrap_or(false)
        || entity_has_view_gesture_hook(world, entity, is_single_gesture_kind)
}

fn entity_has_multi_gesture_listener(world: &World, entity: Entity) -> bool {
    runtime::has_entity_any_listener(world, entity, is_multi_gesture_kind).unwrap_or(false)
        || entity_has_view_gesture_hook(world, entity, is_multi_gesture_kind)
}

/// Returns a common ancestor listening to `Pinch` or `Rotate` when two fingers
/// hit distinct entities `a` and `b` without an intervening single-pointer
/// gesture widget below that ancestor. Uses fixed stack storage (0 allocs).
fn resolve_multi_gesture_target(world: &World, a: Entity, b: Entity) -> Option<Entity> {
    const MAX_DEPTH: usize = 32;
    let mut chain_a = [(
        Entity {
            id: 0,
            generation: 0,
        },
        false,
    ); MAX_DEPTH];
    let mut len_a = 0;
    let mut cur = Some(a);
    let mut single_below_a = false;
    while let Some(node) = cur {
        if len_a >= MAX_DEPTH {
            return None;
        }
        chain_a[len_a] = (node, single_below_a);
        len_a += 1;
        single_below_a |= entity_has_single_gesture_listener(world, node);
        cur = world.get::<Parent>(node).map(|parent| parent.0);
    }

    let mut cur_b = Some(b);
    let mut single_below_b = false;
    let mut lca = None;
    let mut depth_b = 0;
    while let Some(node) = cur_b {
        if depth_b >= MAX_DEPTH {
            return None;
        }
        if let Some(&(_, a_blocked)) = chain_a[..len_a].iter().find(|&&(cand, _)| cand == node) {
            if a_blocked || single_below_b {
                return None;
            }
            lca = Some(node);
            break;
        }
        single_below_b |= entity_has_single_gesture_listener(world, node);
        cur_b = world.get::<Parent>(node).map(|parent| parent.0);
        depth_b += 1;
    }

    let mut anc = lca;
    let mut depth = 0;
    while let Some(node) = anc {
        if depth >= MAX_DEPTH {
            return None;
        }
        if entity_has_multi_gesture_listener(world, node) {
            return Some(node);
        }
        if entity_has_single_gesture_listener(world, node) {
            return None;
        }
        anc = world.get::<Parent>(node).map(|parent| parent.0);
        depth += 1;
    }
    None
}

fn feed_recognizers(
    world: &mut World,
    root: Entity,
    event: &InputEvent,
    now_ms: u32,
    lw: u16,
    lh: u16,
    pointer_down_target: Option<Entity>,
) {
    let active_press = runtime::active_press_pointer(world);
    let event_pointer = event.pointer_identity();
    let can_start = active_press.is_none()
        && event_pointer.is_some_and(|pointer| {
            world
                .resource::<GestureSystem>()
                .is_some_and(|system| !system.recognizer.has_active_pointer(pointer))
        });
    let scroll_was_claimed = world
        .resource::<ScrollDragState>()
        .filter(|s| s.active && s.resolved)
        .map(|s| s.pointer);
    scroll::system::dispatch(world, root, event, lw, lh, pointer_down_target, now_ms);

    let scroll_claimed_pointer = scroll_was_claimed.or_else(|| {
        world
            .resource::<ScrollDragState>()
            .filter(|s| s.active && s.resolved)
            .map(|s| s.pointer)
    });
    let mut resolved_multi: [(Option<Entity>, Option<Entity>); 4] = [(None, None); 4];
    if matches!(
        event,
        InputEvent::PointerDown {
            button: PointerButton::Primary,
            ..
        }
    ) && let Some(down_target) = pointer_down_target
        && let Some((ops, pending)) = world.resource::<GestureSystem>().and_then(|gs| {
            Some((
                gs.recognizer.extended_ops()?,
                gs.recognizer.pending_targets(),
            ))
        })
    {
        for (dst, candidate) in resolved_multi.iter_mut().zip(pending) {
            if let Some(existing) = candidate
                && existing != down_target
            {
                *dst = (
                    Some(existing),
                    (ops.resolve_multi_gesture_target)(world, existing, down_target),
                );
            }
        }
    }

    let font_key = world
        .resource::<crate::render::font::FontManager>()
        .map(|manager| {
            let (ptr, rev) = manager.revision_snapshot();
            (ptr as usize, rev)
        })
        .unwrap_or((0, 0));
    let cached_threshold = world
        .resource::<GestureSystem>()
        .and_then(|gs| gs.cached_drag_threshold)
        .filter(|&(ptr, rev, _)| (ptr, rev) == font_key)
        .map(|(_, _, threshold)| threshold);
    let drag_threshold = cached_threshold.unwrap_or_else(|| metric_drag_threshold(world));
    if let Some(gs) = world.resource_mut::<GestureSystem>() {
        gs.cached_drag_threshold = Some((font_key.0, font_key.1, drag_threshold));
        gs.recognizer.set_drag_threshold(drag_threshold);
        if let Some(scroll_ptr) = scroll_claimed_pointer {
            gs.recognizer.claim_scroll(scroll_ptr);
        }
        gs.recognizer.update_with_multi_resolver(
            event,
            now_ms,
            pointer_down_target,
            |a, _| {
                resolved_multi
                    .iter()
                    .find_map(|&(existing, common)| (existing == Some(a)).then_some(common)?)
            },
            &mut gs.events,
        );
    }
    let press_pointer = active_press.or(event_pointer);
    let after = press_pointer.and_then(|pointer| {
        world
            .resource::<GestureSystem>()
            .and_then(|system| system.recognizer.single_press_for(pointer))
    });
    let scroll_claimed_for_press =
        press_pointer.is_some() && scroll_claimed_pointer == press_pointer;
    runtime::observe_press_input(world, event, can_start, after, scroll_claimed_for_press);
}

#[inline]
pub(crate) fn default_line_height(world: &World) -> Fixed {
    if let Some(manager) = world.resource::<crate::render::font::FontManager>() {
        let key = crate::render::font::FontToken::Default.cache_key();
        let font = manager
            .resolve_registered(key)
            .unwrap_or_else(|| manager.fallback_value());
        font.metrics(font.size).line_height.max(Fixed::ONE)
    } else {
        Fixed::from_int(16)
    }
}

#[inline]
fn metric_drag_threshold(world: &World) -> Fixed {
    let lh = default_line_height(world);
    if lh <= Fixed::ONE {
        Fixed::HALF
    } else {
        crate::input::event::gesture::recognizer::DRAG_THRESHOLD
    }
}

fn update_pointer_cursor(world: &mut World, update: impl FnOnce(&mut PointerCursor)) {
    if let Some(cursor) = world.resource_mut::<PointerCursor>() {
        update(cursor);
    } else {
        let mut cursor = PointerCursor::default();
        update(&mut cursor);
        world.insert_resource(cursor);
    }
}

fn record_host_input_modality(world: &mut World, event: &InputEvent) {
    use crate::surface::InputDeviceKind;

    let modality = match event {
        InputEvent::Key { .. } | InputEvent::TextCommitted { .. } => {
            Some(InputDeviceKind::Keyboard)
        }
        InputEvent::PointerDown { kind, .. }
        | InputEvent::PointerMove { kind, .. }
        | InputEvent::PointerUp { kind, .. }
        | InputEvent::PointerEnter { kind, .. } => match kind {
            PointerKind::Mouse => Some(InputDeviceKind::Mouse),
            PointerKind::Touch => Some(InputDeviceKind::Touch),
            PointerKind::Pen => Some(InputDeviceKind::Pen),
            PointerKind::Unknown => None,
        },
        InputEvent::Wheel { .. } | InputEvent::Magnify { .. } => Some(InputDeviceKind::Mouse),
        _ => None,
    };
    let Some(modality) = modality else {
        return;
    };
    crate::surface::record_input_device(world, modality);
}

pub(crate) fn deliver_input(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    now_ms: u32,
    width: u16,
    height: u16,
) {
    crate::ui::lifecycle::prepare(world);
    if matches!(
        event,
        InputEvent::PointerDown { .. }
            | InputEvent::PointerMove { .. }
            | InputEvent::PointerUp { .. }
            | InputEvent::Wheel { .. }
            | InputEvent::Magnify { .. }
    ) && let Some(root) = root
    {
        if hit_test::preparation_blocked(world) {
            cancel_active_input(world, now_ms, press::PressCancelReason::Unavailable);
            dispatch_pending_gestures(world, now_ms);
            return;
        }
        let skip_scroll_drag_geometry = matches!(
            event,
            InputEvent::PointerMove {
                kind: PointerKind::Touch,
                id,
                ..
            } if !runtime::has_raw_pointer_listener::<PointerMove>(world)
                && !has_active_raw_pointer_capture(world)
                && world
                    .resource::<crate::ui::Outputs<crate::ui::LayoutGeometry>>()
                    .is_none_or(|outputs| !outputs.has_requests())
                && world
                    .resource::<crate::ui::Outputs<crate::text::TextGeometry>>()
                    .is_none_or(|outputs| !outputs.has_requests())
                && world.resource::<ScrollDragState>().is_some_and(|state| {
                    state.active
                        && state.resolved
                        && state.pointer == (PointerKind::Touch, *id)
                        && world.is_alive(state.target)
                })
                && !hit_test::geometry_changes(world).0
        );
        if !skip_scroll_drag_geometry {
            let viewport = world
                .resource::<crate::surface::RenderViewport>()
                .map(|viewport| viewport.0)
                .unwrap_or_else(|| crate::types::Viewport::new(width, height, Fixed::ONE));
            if let Err(error) =
                crate::ui::render_system::prepare_input_geometry(world, root, &viewport)
            {
                crate::warn!("input geometry unavailable: {:?}", error);
                cancel_active_input(world, now_ms, press::PressCancelReason::Unavailable);
                dispatch_pending_gestures(world, now_ms);
                return;
            }
        }
    }
    if matches!(
        event,
        InputEvent::Key { .. }
            | InputEvent::ClipboardInput(_)
            | InputEvent::TextInput(_)
            | InputEvent::TextCommitted(_)
    ) {
        if let Err(error) = crate::ui::delivery::flush(world) {
            crate::warn!("pre-input focus flush failed: {:?}", error);
        }
        crate::core::reactive::flush_signal_dirty(world);
    }
    dispatch_prepared_input(world, root, event, now_ms, width, height);
    if let Err(error) = crate::ui::delivery::flush(world) {
        crate::warn!("input notification flush failed: {:?}", error);
    }
    dispatch_pending_gestures(world, now_ms);
    if let Err(error) = crate::ui::delivery::flush(world) {
        crate::warn!("input notification flush failed: {:?}", error);
    }
    crate::core::reactive::flush_signal_dirty(world);
}

pub(crate) fn dispatch_pending_gestures(world: &mut World, now_ms: u32) {
    if let Err(error) = gesture::system::drain_gestures(world, |world, gesture| {
        crate::ui::delivery::dispatch_gesture(world, gesture, now_ms)?;
        crate::ui::delivery::flush(world)?;
        crate::core::reactive::flush_signal_dirty(world);
        Ok::<(), runtime::RuntimeRunError>(())
    }) {
        crate::warn!("gesture dispatch failed: {:?}", error);
    }
}

/// Feed one raw input through key dispatch, scrolling, and gesture recognition.
/// Recognized gestures remain queued until delivery; App and simulation use a
/// shared delivery boundary before processing their next raw input.
pub fn dispatch_input(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    now_ms: u32,
    lw: u16,
    lh: u16,
) {
    crate::ui::lifecycle::prepare(world);
    dispatch_prepared_input(world, root, event, now_ms, lw, lh);
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn handle_pointer_down(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    kind: PointerKind,
    id: u8,
    button: PointerButton,
    x: Fixed,
    y: Fixed,
    now_ms: u32,
    lw: u16,
    lh: u16,
) {
    if let Some((slot_index, slot)) = take_valid_capture(world, kind, id) {
        update_pointer_cursor(world, |cursor| {
            cursor.update_position(kind, id, x, y, lw, lh);
        });
        if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
            capture.add_button(slot_index, button);
        }
        if runtime::has_raw_pointer_listener::<PointerDown>(world) {
            let payload = PointerDown {
                kind,
                id,
                button,
                x,
                y,
                local_x: x,
                local_y: y,
            };
            if let Err(error) = runtime::dispatch_spatial(world, Some(slot.target), payload) {
                crate::warn!("pointer down dispatch failed: {:?}", error);
            }
        }
        return;
    }

    let pointer_down_target = root.and_then(|root| hit_test(world, root, x, y, lw, lh));
    if let Some(handle_outside) = world
        .resource::<crate::ui::widgets::popover::PopoverRuntime>()
        .map(|rt| rt.0.handle_outside_pointer_down)
        && handle_outside(world, pointer_down_target, crate::types::Point::new(x, y))
    {
        update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
        runtime::observe_pointer(world, event, lw, lh);
        return;
    }
    if pointer_down_target.is_some_and(|target| {
        entity_or_ancestor_disabled(world, target) || !crate::ui::retained::enabled(world, target)
    }) {
        update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
        runtime::observe_pointer(world, event, lw, lh);
        return;
    }

    update_pointer_cursor(world, |cursor| {
        cursor.update_position(kind, id, x, y, lw, lh);
    });
    if runtime::has_raw_pointer_listener::<PointerDown>(world) {
        let payload = PointerDown {
            kind,
            id,
            button,
            x,
            y,
            local_x: x,
            local_y: y,
        };
        match runtime::dispatch_spatial(world, pointer_down_target, payload) {
            Ok(Some(listeners::ListenerTarget::Entity(consumer))) => {
                record_raw_pointer_capture(
                    world,
                    PointerCaptureSlot {
                        kind,
                        id,
                        buttons: button.bit(),
                        target: consumer,
                        lease: crate::ui::retained::InputLease::capture(world, consumer),
                    },
                );
                return;
            }
            Ok(Some(listeners::ListenerTarget::App)) => return,
            Ok(None) => {}
            Err(error) => {
                crate::warn!("pointer down dispatch failed: {:?}", error);
                return;
            }
        }
    }

    if button == PointerButton::Primary
        && kind == PointerKind::Mouse
        && let Some(target) = pointer_down_target
        && crate::ui::window_chrome::try_handle_window_drag(world, target, x, y, now_ms)
    {
        // Leave `PointerCursor.down == false` because modal OS window drags
        // swallow the matching PointerUp; blur non-trapped focus cleanly.
        focus::apply_pointer_tap_focus(world, None);
        return;
    }
    update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
    runtime::observe_pointer(world, event, lw, lh);
    if pointer_down_target.is_none() && button == PointerButton::Primary {
        focus::apply_pointer_tap_focus(world, None);
    }
    if let Some(root) = root {
        feed_recognizers(world, root, event, now_ms, lw, lh, pointer_down_target);
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn handle_pointer_move(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    kind: PointerKind,
    id: u8,
    x: Fixed,
    y: Fixed,
    now_ms: u32,
    lw: u16,
    lh: u16,
) {
    update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
    runtime::observe_pointer(world, event, lw, lh);
    if let Some((_, slot)) = take_valid_capture(world, kind, id) {
        let owns_primary = slot.buttons & PointerButton::Primary.bit() != 0;
        if runtime::has_raw_pointer_listener::<PointerMove>(world) {
            let payload = PointerMove {
                kind,
                id,
                x,
                y,
                local_x: x,
                local_y: y,
            };
            if let Err(error) = runtime::dispatch_spatial(world, Some(slot.target), payload) {
                crate::warn!("pointer move dispatch failed: {:?}", error);
            }
        }
        if owns_primary || !has_active_primary_recognizers(world, (kind, id)) {
            return;
        }
    } else if runtime::has_raw_pointer_listener::<PointerMove>(world) {
        let target = root.and_then(|root| hit_test(world, root, x, y, lw, lh));
        crate::ui::widgets::scrollbar::clear_stale_hover(world, target);
        crate::ui::widgets::split_pane::clear_stale_hover(world, target);
        let payload = PointerMove {
            kind,
            id,
            x,
            y,
            local_x: x,
            local_y: y,
        };
        if let Err(error) = runtime::dispatch_spatial(world, target, payload) {
            crate::warn!("pointer move dispatch failed: {:?}", error);
        }
    }
    if let Some(root) = root {
        feed_recognizers(world, root, event, now_ms, lw, lh, None);
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn handle_pointer_up(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    kind: PointerKind,
    id: u8,
    button: PointerButton,
    x: Fixed,
    y: Fixed,
    now_ms: u32,
    lw: u16,
    lh: u16,
) {
    let captured = world
        .resource::<RawPointerCapture>()
        .and_then(|capture| capture.find_button(kind, id, button));
    if let Some((slot_index, slot)) = captured {
        let valid = RawPointerCapture::valid_target(world, slot);
        if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
            capture.release_button(slot_index, button, valid);
        }
        update_pointer_cursor(world, |cursor| {
            cursor.update_position(kind, id, x, y, lw, lh);
        });
        if valid && runtime::has_raw_pointer_listener::<PointerUp>(world) {
            let payload = PointerUp {
                kind,
                id,
                button,
                x,
                y,
                local_x: x,
                local_y: y,
            };
            if let Err(error) = runtime::dispatch_spatial(world, Some(slot.target), payload) {
                crate::warn!("pointer up dispatch failed: {:?}", error);
            }
        }
        return;
    }

    let mut prevented = false;
    if runtime::has_raw_pointer_listener::<PointerUp>(world) {
        let target = root.and_then(|root| hit_test(world, root, x, y, lw, lh));
        let payload = PointerUp {
            kind,
            id,
            button,
            x,
            y,
            local_x: x,
            local_y: y,
        };
        match runtime::dispatch_spatial(world, target, payload) {
            Ok(Some(_)) => prevented = true,
            Ok(None) => {}
            Err(error) => {
                crate::warn!("pointer up dispatch failed: {:?}", error);
            }
        }
    }

    update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
    runtime::observe_pointer(world, event, lw, lh);
    let Some(root) = root else {
        return;
    };
    if prevented && button == PointerButton::Primary {
        if world
            .resource::<ScrollDragState>()
            .is_some_and(|state| state.active && state.pointer == (kind, id))
        {
            scroll::system::cancel(world);
        }
        let cancel = InputEvent::PointerCancel { kind, id, x, y };
        let active_press = runtime::active_press_pointer(world);
        let can_start = active_press.is_none()
            && world
                .resource::<GestureSystem>()
                .is_some_and(|system| !system.recognizer.has_active_pointer((kind, id)));
        if let Some(gs) = world.resource_mut::<GestureSystem>() {
            gs.recognizer.update(&cancel, now_ms, None, &mut gs.events);
        }
        let after = active_press.and_then(|pointer| {
            world
                .resource::<GestureSystem>()
                .and_then(|system| system.recognizer.single_press_for(pointer))
        });
        runtime::observe_press_input(world, &cancel, can_start, after, false);
    } else {
        feed_recognizers(world, root, event, now_ms, lw, lh, None);
    }
}

#[cold]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn handle_pointer_cancel(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    kind: PointerKind,
    id: u8,
    x: Fixed,
    y: Fixed,
    now_ms: u32,
    lw: u16,
    lh: u16,
) {
    let captured = world
        .resource_mut::<RawPointerCapture>()
        .and_then(|capture| capture.take_pointer(kind, id));
    if runtime::has_raw_pointer_listener::<PointerCancel>(world) {
        let target = match captured {
            Some(slot) if RawPointerCapture::valid_target(world, slot) => Some(slot.target),
            Some(_) => None,
            None => root.and_then(|root| hit_test(world, root, x, y, lw, lh)),
        };
        let payload = PointerCancel {
            kind,
            id,
            x,
            y,
            local_x: x,
            local_y: y,
        };
        if let Err(error) = runtime::dispatch_spatial(world, target, payload) {
            crate::warn!("pointer cancel dispatch failed: {:?}", error);
        }
    }
    update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
    runtime::observe_pointer(world, event, lw, lh);
    if let Some(slot) = captured {
        let owns_primary = slot.buttons & PointerButton::Primary.bit() != 0;
        if owns_primary || !has_active_primary_recognizers(world, (kind, id)) {
            return;
        }
    }
    if let Some(root) = root {
        feed_recognizers(world, root, event, now_ms, lw, lh, None);
    }
}

#[inline(never)]
fn dispatch_prepared_input(
    world: &mut World,
    root: Option<Entity>,
    event: &InputEvent,
    now_ms: u32,
    lw: u16,
    lh: u16,
) {
    let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
    if matches!(event, InputEvent::AppSuspend) {
        cancel_active_input(world, now_ms, press::PressCancelReason::Suspended);
        return;
    }
    runtime::initialize(world);
    crate::ui::text_input::flush(world);
    if let Some(invalid) = world
        .resource::<GestureSystem>()
        .and_then(|system| {
            system.recognizer.find_captured_target(|target| {
                crate::ui::retained::invalid_root(world, target).is_some()
            })
        })
        .and_then(|target| crate::ui::retained::invalid_root(world, target))
    {
        retire_subtree_interaction(world, invalid);
    }
    let invalid_raw = world
        .resource::<RawPointerCapture>()
        .and_then(|capture| capture.first_invalid_root(world));
    if let Some(invalid) = invalid_raw {
        retire_subtree_interaction(world, invalid);
    }
    if let Err(error) = runtime::prepare(world) {
        crate::warn!("input route preparation failed: {:?}", error);
        return;
    }
    if let InputEvent::Key {
        physical,
        pressed,
        modifiers,
        repeat,
        ..
    } = *event
    {
        if let Some(keyboard) = world.resource_mut::<KeyboardState>() {
            keyboard.record_key(physical, pressed, modifiers, repeat);
        } else {
            let mut keyboard = KeyboardState::default();
            keyboard.record_key(physical, pressed, modifiers, repeat);
            world.insert_resource(keyboard);
        }
    }
    record_host_input_modality(world, event);
    match *event {
        InputEvent::PointerDown {
            kind,
            id,
            button,
            x,
            y,
        } => handle_pointer_down(world, root, event, kind, id, button, x, y, now_ms, lw, lh),
        InputEvent::PointerMove { kind, id, x, y } => {
            handle_pointer_move(world, root, event, kind, id, x, y, now_ms, lw, lh)
        }
        InputEvent::PointerUp {
            kind,
            id,
            button,
            x,
            y,
        } => handle_pointer_up(world, root, event, kind, id, button, x, y, now_ms, lw, lh),
        InputEvent::PointerCancel { kind, id, x, y } => {
            handle_pointer_cancel(world, root, event, kind, id, x, y, now_ms, lw, lh)
        }
        InputEvent::PointerEnter { .. } | InputEvent::PointerLeave { .. } => {
            if matches!(event, InputEvent::PointerLeave { .. }) {
                crate::ui::widgets::scrollbar::clear_stale_hover(world, None);
                crate::ui::widgets::split_pane::clear_stale_hover(world, None);
            }
            update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
            runtime::observe_pointer(world, event, lw, lh);
        }
        _ => {
            match crate::ui::delivery::dispatch_input(world, root, event, now_ms, lw, lh) {
                Ok(true) => return,
                Ok(false) => {}
                Err(error) => {
                    crate::warn!("input event dispatch failed: {:?}", error);
                    return;
                }
            }
            if let Some(root) = root {
                feed_recognizers(world, root, event, now_ms, lw, lh, None);
            }
        }
    }
}

#[cold]
#[inline(never)]
pub(crate) fn cancel_active_input(
    world: &mut World,
    now_ms: u32,
    reason: press::PressCancelReason,
) {
    runtime::cancel_hover(world);
    runtime::cancel_press(world, reason);
    if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
        capture.clear();
    }
    if let Some(keyboard) = world.resource_mut::<KeyboardState>() {
        keyboard.clear();
    }
    if let Some(cursor) = world.resource_mut::<PointerCursor>() {
        cursor.down = false;
        cursor.present = false;
        cursor.hover_capable = false;
        cursor.event_seq = cursor.event_seq.wrapping_add(1);
    }
    scroll::system::cancel(world);
    if let Some(gestures) = world.resource_mut::<GestureSystem>() {
        gestures
            .recognizer
            .update(&InputEvent::AppSuspend, now_ms, None, &mut gestures.events);
    }
    crate::ui::state::clear_active_interaction_states(world);
}

#[cold]
#[inline(never)]
pub(crate) fn retire_subtree_interaction(world: &mut World, root: Entity) {
    use crate::ui::branch::is_in_subtree;
    crate::ui::retained::retire(world, root);
    runtime::observe_press(world);
    let mut cancellations: [Option<gesture::GestureEvent>; 4] = [None, None, None, None];
    let mut cancel_len = 0;
    let mut retired_targets = [Entity {
        id: 0,
        generation: 0,
    }; 5];
    let mut retired_count = 0;
    if let Some(system) = world.resource::<GestureSystem>() {
        system.recognizer.find_captured_target(|target| {
            if is_in_subtree(world, root, target) && retired_count < retired_targets.len() {
                retired_targets[retired_count] = target;
                retired_count += 1;
            }
            false
        });
    }
    if retired_count > 0
        && let Some(system) = world.resource_mut::<GestureSystem>()
    {
        let slice = &retired_targets[..retired_count];
        system.recognizer.release_captures_matching(
            |target| slice.contains(&target),
            |event| {
                if cancel_len < cancellations.len() {
                    cancellations[cancel_len] = Some(event);
                    cancel_len += 1;
                }
            },
        );
    }
    gesture::system::discard_pending_in_subtree(world, root);
    let mut index = 0;
    while let Some(target) = world
        .resource::<GestureSystem>()
        .and_then(|system| system.events.buffer.get(index))
        .map(|event| event.target())
    {
        if is_in_subtree(world, root, target) {
            world
                .resource_mut::<GestureSystem>()
                .unwrap()
                .events
                .buffer
                .remove(index);
        } else {
            index += 1;
        }
    }
    drag_drop::dispatch_retire_subtree(world, root);
    for event in cancellations[..cancel_len].iter().flatten() {
        if let Err(error) = runtime::dispatch_gesture(world, event) {
            crate::warn!(target: "mirui::event", "retained cell cancellation skipped: {:?}", error);
        }
    }
    if world
        .resource::<focus::FocusState>()
        .and_then(|focus| focus.focused)
        .is_some_and(|entity| is_in_subtree(world, root, entity))
    {
        world.resource_mut::<focus::FocusState>().unwrap().focused = None;
    }
    if world
        .resource::<multi_tap::MultiTapTracker>()
        .and_then(|tracker| tracker.last)
        .is_some_and(|last| is_in_subtree(world, root, last.entity))
    {
        world
            .resource_mut::<multi_tap::MultiTapTracker>()
            .unwrap()
            .last = None;
    }
    RawPointerCapture::retire_subtree(world, root);
    if world.resource::<ScrollDragState>().is_some_and(|drag| {
        drag.active
            && if drag.resolved {
                is_in_subtree(world, root, drag.target)
            } else {
                is_in_subtree(world, root, drag.target)
                    || is_in_subtree(world, root, drag.hit_entity)
            }
    }) {
        scroll::system::cancel(world);
    }
    if let Some(target) = world
        .resource::<scroll::ScrollMotion>()
        .and_then(|motion| motion.target_entity)
        .filter(|&target| is_in_subtree(world, root, target))
    {
        scroll::system::retire(world, target);
    }
    crate::ui::state::clear_subtree_interaction_states(world, root);
}

pub(crate) fn entity_or_ancestor_disabled_or_blocked(world: &World, mut entity: Entity) -> bool {
    let limit = world.live_entity_count();
    for _ in 0..=limit {
        if matches!(world.get::<UserState>(entity), Some(UserState::Disabled))
            || world.has::<listeners::InputBlocked>(entity)
        {
            return true;
        }
        let Some(parent) = world.get::<Parent>(entity) else {
            return false;
        };
        entity = parent.0;
    }
    true
}

pub(crate) fn entity_or_ancestor_disabled(world: &World, entity: Entity) -> bool {
    crate::anim::is_exiting_in_tree(world, entity)
        || entity_or_ancestor_disabled_or_blocked(world, entity)
}

/// Spelled-out bubble control for `on EventKind` body return values.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BubbleControl {
    Prevent,
    Allow,
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/tests.rs"]
mod tests;
