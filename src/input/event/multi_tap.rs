use crate::ecs::{Entity, World};
use crate::input::event::gesture::GestureEvent;

pub const MULTI_TAP_WINDOW_MS: u32 = 300;

#[derive(Clone, Copy, Debug)]
pub struct MultiTapEntry {
    pub entity: Entity,
    pub time_ms: u32,
    pub count: u8,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct MultiTapTracker {
    pub last: Option<MultiTapEntry>,
}

impl MultiTapTracker {
    pub fn new() -> Self {
        Self::default()
    }
}

pub(crate) fn observe_gesture(world: &mut World, event: &GestureEvent, now_ms: u32) {
    let GestureEvent::Tap { target, .. } = event else {
        return;
    };
    let target = *target;
    if world.resource::<MultiTapTracker>().is_none() {
        world.insert_resource(MultiTapTracker::new());
    }
    let next_entry = {
        let tracker = world.resource::<MultiTapTracker>().unwrap();
        let count = match tracker.last {
            Some(prev)
                if prev.entity == target
                    && now_ms != 0
                    && prev.time_ms != 0
                    && now_ms.wrapping_sub(prev.time_ms) <= MULTI_TAP_WINDOW_MS =>
            {
                prev.count.saturating_add(1)
            }
            _ => 1,
        };
        MultiTapEntry {
            entity: target,
            time_ms: now_ms,
            count,
        }
    };
    if let Some(t) = world.resource_mut::<MultiTapTracker>() {
        t.last = Some(next_entry);
    }
}

pub(crate) fn current_count(world: &World, entity: Entity) -> u8 {
    world
        .resource::<MultiTapTracker>()
        .and_then(|t| t.last.as_ref())
        .filter(|e| e.entity == entity)
        .map(|e| e.count)
        .unwrap_or(1)
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/multi_tap.rs"]
mod tests;
