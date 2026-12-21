pub(crate) mod binding;
pub(crate) mod callback;
pub(crate) mod capacity;
pub mod contract;
pub(crate) mod emission;
pub mod focus;
pub mod gesture;
pub mod hit_test;
pub mod hover;
pub mod input;
pub mod keyboard_state;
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
pub(crate) use pointer_capture::{
    RawPointerCapture, has_active_raw_pointer_capture, raw_pointer_capture_active,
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
        if self.down && !same {
            return;
        }
        if self.down {
            return;
        }
        let inside = x >= Fixed::ZERO
            && y >= Fixed::ZERO
            && x < Fixed::from_int(width as i32)
            && y < Fixed::from_int(height as i32);
        if !same {
            self.hover_capable = false;
        }
        self.kind = kind;
        self.id = id;
        self.x = x;
        self.y = y;
        self.present = inside;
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
        let inside = |x: Fixed, y: Fixed| {
            x >= Fixed::ZERO
                && y >= Fixed::ZERO
                && x < Fixed::from_int(width as i32)
                && y < Fixed::from_int(height as i32)
        };
        match event {
            InputEvent::PointerEnter { .. } => {
                self.kind = kind;
                self.id = id;
                self.present = false;
                self.hover_capable = matches!(kind, PointerKind::Mouse | PointerKind::Pen);
            }
            InputEvent::PointerLeave { .. } if same => self.present = false,
            InputEvent::PointerMove { x, y, .. } => {
                if !same {
                    self.hover_capable = false;
                }
                self.kind = kind;
                self.id = id;
                self.x = *x;
                self.y = *y;
                self.present = inside(*x, *y);
                self.hover_capable |=
                    kind == PointerKind::Mouse || (kind == PointerKind::Pen && !self.down);
            }
            InputEvent::PointerDown { button, x, y, .. } => {
                if *button == PointerButton::Primary {
                    if !same {
                        self.hover_capable = false;
                    }
                    self.kind = kind;
                    self.id = id;
                    self.x = *x;
                    self.y = *y;
                    self.present = inside(*x, *y);
                    self.hover_capable |= kind == PointerKind::Mouse;
                    if !self.down {
                        self.down = true;
                        self.event_seq = self.event_seq.wrapping_add(1);
                    }
                } else if !self.down {
                    if !same {
                        self.hover_capable = false;
                    }
                    self.kind = kind;
                    self.id = id;
                    self.x = *x;
                    self.y = *y;
                    self.present = inside(*x, *y);
                    self.hover_capable |= kind == PointerKind::Mouse;
                }
            }
            InputEvent::PointerUp { button, x, y, .. } => {
                if *button == PointerButton::Primary {
                    if same && self.down {
                        self.x = *x;
                        self.y = *y;
                        self.present &= inside(*x, *y) && self.hover_capable;
                        self.down = false;
                        self.event_seq = self.event_seq.wrapping_add(1);
                    }
                } else if !self.down {
                    if !same {
                        self.hover_capable = false;
                    }
                    self.kind = kind;
                    self.id = id;
                    self.x = *x;
                    self.y = *y;
                    self.hover_capable |= kind == PointerKind::Mouse;
                    self.present = inside(*x, *y) && self.hover_capable;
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

fn feed_recognizers(
    world: &mut World,
    root: Entity,
    event: &InputEvent,
    now_ms: u32,
    lw: u16,
    lh: u16,
    pointer_down_target: Option<Entity>,
) {
    let can_start = world
        .resource::<GestureSystem>()
        .is_some_and(|system| system.recognizer.can_start_press());
    let scroll_was_claimed = world
        .resource::<ScrollDragState>()
        .is_some_and(|s| s.active && s.resolved);
    scroll::system::dispatch(world, root, event, lw, lh, pointer_down_target, now_ms);

    let scroll_claimed = scroll_was_claimed
        || world
            .resource::<ScrollDragState>()
            .is_some_and(|s| s.active && s.resolved);
    if let Some(gs) = world.resource_mut::<GestureSystem>() {
        if scroll_claimed {
            gs.recognizer.scroll_claimed = true;
        }
        gs.recognizer
            .update(event, now_ms, pointer_down_target, &mut gs.events);
    }
    let after = world
        .resource::<GestureSystem>()
        .and_then(|system| system.recognizer.single_press());
    runtime::observe_press_input(world, event, can_start, after, scroll_claimed);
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
    use crate::surface::{HostCapabilities, InputDeviceKind};

    let modality = match event {
        InputEvent::Key { .. } | InputEvent::TextCommitted { .. } => {
            Some(InputDeviceKind::Keyboard)
        }
        InputEvent::PointerDown { kind, .. }
        | InputEvent::PointerMove { kind, .. }
        | InputEvent::PointerUp { kind, .. } => match kind {
            PointerKind::Mouse => Some(InputDeviceKind::Mouse),
            PointerKind::Touch => Some(InputDeviceKind::Touch),
            PointerKind::Pen => Some(InputDeviceKind::Pen),
            PointerKind::Unknown => None,
        },
        _ => None,
    };
    let Some(modality) = modality else {
        return;
    };
    if let Some(caps) = world.resource_mut::<HostCapabilities>() {
        caps.last_input = modality;
        if modality == InputDeviceKind::Touch {
            caps.touch_capable = true;
        }
    }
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
        let viewport = world
            .resource::<crate::app::RenderViewport>()
            .map(|viewport| viewport.0)
            .unwrap_or_else(|| crate::types::Viewport::new(width, height, Fixed::ONE));
        if let Err(error) = crate::ui::render_system::prepare_input_geometry(world, root, &viewport)
        {
            crate::warn!("input geometry unavailable: {:?}", error);
            cancel_active_input(world, now_ms, press::PressCancelReason::Unavailable);
            dispatch_pending_gestures(world, now_ms);
            return;
        }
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
        .and_then(|system| system.recognizer.captured_target())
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
    match crate::ui::delivery::dispatch_input(world, root, event, now_ms, lw, lh) {
        Ok(true) => return,
        Ok(false) => {}
        Err(error) => {
            crate::warn!("input event dispatch failed: {:?}", error);
            return;
        }
    }

    match event {
        InputEvent::PointerDown {
            kind,
            id,
            button,
            x,
            y,
        } => {
            if let Some((slot_index, slot)) = take_valid_capture(world, *kind, *id) {
                update_pointer_cursor(world, |cursor| {
                    cursor.update_position(*kind, *id, *x, *y, lw, lh);
                });
                if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
                    capture.add_button(slot_index, *button);
                }
                if runtime::has_raw_pointer_listener::<PointerDown>(world) {
                    let payload = PointerDown {
                        kind: *kind,
                        id: *id,
                        button: *button,
                        x: *x,
                        y: *y,
                        local_x: *x,
                        local_y: *y,
                    };
                    if let Err(error) = runtime::dispatch_spatial(world, Some(slot.target), payload)
                    {
                        crate::warn!("pointer down dispatch failed: {:?}", error);
                    }
                }
                return;
            }

            let pointer_down_target = root.and_then(|root| hit_test(world, root, *x, *y, lw, lh));
            if pointer_down_target.is_some_and(|target| {
                entity_or_ancestor_disabled(world, target)
                    || !crate::ui::retained::enabled(world, target)
            }) {
                update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
                runtime::observe_pointer(world, event, lw, lh);
                return;
            }

            update_pointer_cursor(world, |cursor| {
                cursor.update_position(*kind, *id, *x, *y, lw, lh);
            });
            if runtime::has_raw_pointer_listener::<PointerDown>(world) {
                let payload = PointerDown {
                    kind: *kind,
                    id: *id,
                    button: *button,
                    x: *x,
                    y: *y,
                    local_x: *x,
                    local_y: *y,
                };
                match runtime::dispatch_spatial(world, pointer_down_target, payload) {
                    Ok(Some(listeners::ListenerTarget::Entity(consumer))) => {
                        record_raw_pointer_capture(
                            world,
                            PointerCaptureSlot {
                                kind: *kind,
                                id: *id,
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

            update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
            runtime::observe_pointer(world, event, lw, lh);
            if let Some(root) = root {
                feed_recognizers(world, root, event, now_ms, lw, lh, pointer_down_target);
            }
        }
        InputEvent::PointerMove { kind, id, x, y } => {
            update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
            runtime::observe_pointer(world, event, lw, lh);
            if let Some((_, slot)) = take_valid_capture(world, *kind, *id) {
                let owns_primary = slot.buttons & PointerButton::Primary.bit() != 0;
                if runtime::has_raw_pointer_listener::<PointerMove>(world) {
                    let payload = PointerMove {
                        kind: *kind,
                        id: *id,
                        x: *x,
                        y: *y,
                        local_x: *x,
                        local_y: *y,
                    };
                    if let Err(error) = runtime::dispatch_spatial(world, Some(slot.target), payload)
                    {
                        crate::warn!("pointer move dispatch failed: {:?}", error);
                    }
                }
                if owns_primary || !has_active_primary_recognizers(world, (*kind, *id)) {
                    return;
                }
            } else if runtime::has_raw_pointer_listener::<PointerMove>(world) {
                let target = root.and_then(|root| hit_test(world, root, *x, *y, lw, lh));
                let payload = PointerMove {
                    kind: *kind,
                    id: *id,
                    x: *x,
                    y: *y,
                    local_x: *x,
                    local_y: *y,
                };
                if let Err(error) = runtime::dispatch_spatial(world, target, payload) {
                    crate::warn!("pointer move dispatch failed: {:?}", error);
                }
            }
            if let Some(root) = root {
                feed_recognizers(world, root, event, now_ms, lw, lh, None);
            }
        }
        InputEvent::PointerUp {
            kind,
            id,
            button,
            x,
            y,
        } => {
            let captured = world
                .resource::<RawPointerCapture>()
                .and_then(|capture| capture.find_button(*kind, *id, *button));
            if let Some((slot_index, slot)) = captured {
                let valid = RawPointerCapture::valid_target(world, slot);
                if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
                    capture.release_button(slot_index, *button, valid);
                }
                update_pointer_cursor(world, |cursor| {
                    cursor.update_position(*kind, *id, *x, *y, lw, lh);
                });
                if valid && runtime::has_raw_pointer_listener::<PointerUp>(world) {
                    let payload = PointerUp {
                        kind: *kind,
                        id: *id,
                        button: *button,
                        x: *x,
                        y: *y,
                        local_x: *x,
                        local_y: *y,
                    };
                    if let Err(error) = runtime::dispatch_spatial(world, Some(slot.target), payload)
                    {
                        crate::warn!("pointer up dispatch failed: {:?}", error);
                    }
                }
                return;
            }

            let mut prevented = false;
            if runtime::has_raw_pointer_listener::<PointerUp>(world) {
                let target = root.and_then(|root| hit_test(world, root, *x, *y, lw, lh));
                let payload = PointerUp {
                    kind: *kind,
                    id: *id,
                    button: *button,
                    x: *x,
                    y: *y,
                    local_x: *x,
                    local_y: *y,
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
            if prevented && *button == PointerButton::Primary {
                if world
                    .resource::<ScrollDragState>()
                    .is_some_and(|state| state.active && state.pointer == (*kind, *id))
                {
                    scroll::system::cancel(world);
                }
                let cancel = InputEvent::PointerCancel {
                    kind: *kind,
                    id: *id,
                    x: *x,
                    y: *y,
                };
                let can_start = world
                    .resource::<GestureSystem>()
                    .is_some_and(|system| system.recognizer.can_start_press());
                if let Some(gs) = world.resource_mut::<GestureSystem>() {
                    gs.recognizer.update(&cancel, now_ms, None, &mut gs.events);
                }
                let after = world
                    .resource::<GestureSystem>()
                    .and_then(|system| system.recognizer.single_press());
                runtime::observe_press_input(world, &cancel, can_start, after, false);
            } else {
                feed_recognizers(world, root, event, now_ms, lw, lh, None);
            }
        }
        InputEvent::PointerCancel { kind, id, x, y } => {
            let captured = world
                .resource_mut::<RawPointerCapture>()
                .and_then(|capture| capture.take_pointer(*kind, *id));
            if runtime::has_raw_pointer_listener::<PointerCancel>(world) {
                let target = match captured {
                    Some(slot) if RawPointerCapture::valid_target(world, slot) => Some(slot.target),
                    Some(_) => None,
                    None => root.and_then(|root| hit_test(world, root, *x, *y, lw, lh)),
                };
                let payload = PointerCancel {
                    kind: *kind,
                    id: *id,
                    x: *x,
                    y: *y,
                    local_x: *x,
                    local_y: *y,
                };
                if let Err(error) = runtime::dispatch_spatial(world, target, payload) {
                    crate::warn!("pointer cancel dispatch failed: {:?}", error);
                }
            }
            update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
            runtime::observe_pointer(world, event, lw, lh);
            if let Some(slot) = captured {
                let owns_primary = slot.buttons & PointerButton::Primary.bit() != 0;
                if owns_primary || !has_active_primary_recognizers(world, (*kind, *id)) {
                    return;
                }
            }
            if let Some(root) = root {
                feed_recognizers(world, root, event, now_ms, lw, lh, None);
            }
        }
        InputEvent::PointerEnter { .. } | InputEvent::PointerLeave { .. } => {
            update_pointer_cursor(world, |cursor| cursor.update(event, lw, lh));
            runtime::observe_pointer(world, event, lw, lh);
        }
        _ => {
            if let Some(root) = root {
                feed_recognizers(world, root, event, now_ms, lw, lh, None);
            }
        }
    }
}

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

pub(crate) fn retire_subtree_interaction(world: &mut World, root: Entity) {
    use crate::ui::branch::is_in_subtree;
    crate::ui::retained::retire(world, root);
    runtime::observe_press(world);
    let captured = world
        .resource::<GestureSystem>()
        .and_then(|system| system.recognizer.captured_target());
    let cancellation = if captured.is_some_and(|target| is_in_subtree(world, root, target)) {
        world
            .resource_mut::<GestureSystem>()
            .and_then(|system| system.recognizer.release_capture())
    } else {
        None
    };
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
    if let Some(event) = cancellation
        && let Err(error) = runtime::dispatch_gesture(world, &event)
    {
        crate::warn!(target: "mirui::event", "retained cell cancellation skipped: {:?}", error);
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
    if world
        .resource::<ScrollDragState>()
        .is_some_and(|drag| drag.active && is_in_subtree(world, root, drag.target))
    {
        scroll::system::cancel(world);
    }
    crate::ui::state::clear_subtree_interaction_states(world, root);
}

pub(crate) fn entity_or_ancestor_disabled(world: &World, entity: Entity) -> bool {
    if crate::anim::is_exiting_in_tree(world, entity) {
        return true;
    }
    let mut cur = Some(entity);
    while let Some(e) = cur {
        if matches!(world.get::<UserState>(e), Some(UserState::Disabled))
            || world.has::<listeners::InputBlocked>(e)
        {
            return true;
        }
        cur = world.get::<Parent>(e).map(|p| p.0);
    }
    false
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
