use super::lifecycle::prepare;
use crate::ecs::World;
use crate::input::event::contract::{
    AppNotification, AppSource, EntityNotification, EntitySource, Event,
};
use crate::input::event::focus::FocusState;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::listeners::{InputBranch, ListenerError};
use crate::input::event::{BubbleControl, multi_tap, runtime};

pub(super) struct KeyboardDelivery {
    origin: Option<crate::ecs::Entity>,
    key: crate::input::event::input::Key,
    shortcut: Option<super::selection::Shortcut>,
}

impl KeyboardDelivery {
    pub(super) fn capture(
        world: &World,
        origin: Option<crate::ecs::Entity>,
        key: crate::input::event::input::Key,
    ) -> Self {
        Self {
            origin,
            shortcut: origin
                .and_then(|target| super::selection::Shortcut::capture(world, target, &key)),
            key,
        }
    }

    pub(super) fn deliver(self, world: &mut World) -> Result<(), ListenerError> {
        if runtime::keyboard(world, self.origin, &self.key)? == BubbleControl::Allow {
            if self.key.pressed
                && (matches!(
                    self.key.physical,
                    Some(crate::input::event::input::PhysicalKey::Escape)
                ) || self.key.code == crate::input::event::input::KEY_ESCAPE)
                && let Some(handle_escape) = world
                    .resource::<super::widgets::popover::PopoverRuntime>()
                    .map(|rt| rt.0.handle_escape)
                && handle_escape(world)
            {
                return Ok(());
            }
            if let Some(shortcut) = self.shortcut {
                shortcut.apply(world);
            }
        }
        Ok(())
    }
}

pub fn flush(world: &mut World) -> Result<usize, runtime::RuntimeRunError> {
    let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
    let result = runtime::flush(world, prepare);
    if super::text_input::has_active_or_possible(world) {
        super::text_input::flush(world);
    }
    result
}

#[inline(never)]
pub(crate) fn dispatch_input(
    world: &mut World,
    root: Option<crate::ecs::Entity>,
    event: &crate::input::event::input::InputEvent,
    now_ms: u32,
    width: u16,
    height: u16,
) -> Result<bool, ListenerError> {
    use crate::input::event::input::{InputEvent, Key};
    if matches!(
        event,
        InputEvent::Key { .. }
            | InputEvent::ClipboardInput(_)
            | InputEvent::TextInput(_)
            | InputEvent::TextCommitted(_)
    ) {
        let before = world
            .resource::<FocusState>()
            .and_then(|focus| focus.focused);
        runtime::observe_focus(world);
        let after = world
            .resource::<FocusState>()
            .and_then(|focus| focus.focused);
        if after != before && super::text_input::has_active_or_possible(world) {
            super::text_input::flush(world);
        }
    }
    match event {
        InputEvent::ClipboardInput(input) => {
            if let Some(target) = world
                .resource::<FocusState>()
                .and_then(|focus| focus.focused)
            {
                input.deliver(world, target);
            }
            return Ok(true);
        }
        InputEvent::Clipboard(response) => {
            super::clipboard::complete(world, response);
            return Ok(true);
        }
        InputEvent::TextInput(event) => {
            super::text_input::deliver_native(world, event);
            return Ok(true);
        }
        InputEvent::Key {
            physical,
            code,
            pressed,
            modifiers,
            repeat,
        } => {
            let key = Key {
                physical: *physical,
                code: *code,
                pressed: *pressed,
                modifiers: *modifiers,
                repeat: *repeat,
            };
            let origin = world
                .resource::<FocusState>()
                .and_then(|focus| focus.focused);
            let delivery = KeyboardDelivery::capture(world, origin, key);
            if super::text_input::intercept_key(world, &delivery.key) {
                return Ok(true);
            }
            delivery.deliver(world)?;
            return Ok(true);
        }
        InputEvent::TextCommitted(_) if super::text_input::software_selected(world) => {
            return Ok(true);
        }
        _ => {}
    }
    runtime::dispatch_input(world, root, event, now_ms, width, height)
}

pub(crate) fn notify_app<E>(world: &mut World, event: E) -> Result<usize, runtime::RuntimeRunError>
where
    E: Event<Route = AppNotification, Source = AppSource, Options = ()>,
{
    let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
    prepare(world);
    let result = runtime::notify_app(world, event, prepare);
    if super::text_input::has_active_or_possible(world) {
        super::text_input::flush(world);
    }
    result
}

pub(crate) fn broadcast_entity_event<E>(
    world: &mut World,
    event: E,
) -> Result<usize, runtime::RuntimeRunError>
where
    E: Event<Route = EntityNotification, Source = EntitySource, Options = ()>,
{
    let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
    prepare(world);
    let result = runtime::broadcast_entity_event(world, event, prepare);
    if super::text_input::has_active_or_possible(world) {
        super::text_input::flush(world);
    }
    result
}

pub fn dispatch_gesture(
    world: &mut World,
    event: &GestureEvent,
    now_ms: u32,
) -> Result<BubbleControl, ListenerError> {
    prepare(world);
    let branch = InputBranch::scan(world, event.target())?;
    if branch.is_hidden() || !crate::ui::retained::enabled(world, event.target()) {
        if matches!(
            event,
            GestureEvent::DragMove { .. }
                | GestureEvent::DragEnd { .. }
                | GestureEvent::DragCancel { .. }
        ) {
            crate::input::event::drag_drop::dispatch_cancel(world, event.target());
        }
        return Ok(BubbleControl::Allow);
    }
    let _owner_scope = crate::core::reactive::OwnerGuard::enter(world);
    let origin = crate::ui::retained::InputLease::capture(world, event.target());
    if matches!(event, GestureEvent::Tap { .. }) && !branch.preserves_pointer_focus() {
        crate::input::event::focus::apply_pointer_tap_focus(world, branch.focus_target());
    }
    multi_tap::observe_gesture(world, event, now_ms);
    crate::input::event::drag_drop::dispatch_gesture(world, event);
    runtime::initialize(world);
    if matches!(event, GestureEvent::Tap { .. })
        && let Err(error) = flush(world)
    {
        crate::warn!(target: "mirui::event::focus", "focus delivery skipped: {:?}", error);
    }
    if origin.is_some_and(|lease| !lease.valid(world)) {
        return Ok(BubbleControl::Allow);
    }
    prepare(world);
    runtime::dispatch_gesture(world, event)
}
