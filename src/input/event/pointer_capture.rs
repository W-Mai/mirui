use crate::ecs::{Entity, World};
use crate::ui::branch::is_in_subtree;

use super::input::{PointerButton, PointerKind};
use super::listeners;

const RAW_POINTER_CAPTURE_SLOTS: usize = 16;

#[derive(Clone, Copy)]
pub(super) struct PointerCaptureSlot {
    pub(super) kind: PointerKind,
    pub(super) id: u8,
    pub(super) buttons: u8,
    pub(super) target: Entity,
    pub(super) lease: Option<crate::ui::retained::InputLease>,
}

#[derive(Default)]
pub(crate) struct RawPointerCapture {
    slots: [Option<PointerCaptureSlot>; RAW_POINTER_CAPTURE_SLOTS],
}

impl RawPointerCapture {
    pub(super) fn valid_target(world: &World, slot: PointerCaptureSlot) -> bool {
        world.is_alive(slot.target)
            && slot.lease.is_none_or(|lease| lease.valid(world))
            && crate::ui::retained::enabled(world, slot.target)
            && listeners::InputBranch::scan(world, slot.target).is_ok_and(|branch| branch.allowed())
    }

    pub(super) fn find_index(&self, kind: PointerKind, id: u8) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.is_some_and(|slot| slot.kind == kind && slot.id == id))
    }

    pub(super) fn clear(&mut self) {
        self.slots = [None; RAW_POINTER_CAPTURE_SLOTS];
    }

    pub(super) fn record(&mut self, slot: PointerCaptureSlot) {
        if let Some(index) = self.find_index(slot.kind, slot.id) {
            self.slots[index] = Some(slot);
            return;
        }
        if let Some(empty) = self.slots.iter_mut().find(|entry| entry.is_none()) {
            *empty = Some(slot);
        } else {
            crate::warn!(
                target: "mirui::event::pointer",
                "raw pointer capture capacity exhausted"
            );
        }
    }

    pub(super) fn add_button(&mut self, slot_index: usize, button: PointerButton) {
        if let Some(entry) = &mut self.slots[slot_index] {
            entry.buttons |= button.bit();
        }
    }

    pub(super) fn find_button(
        &self,
        kind: PointerKind,
        id: u8,
        button: PointerButton,
    ) -> Option<(usize, PointerCaptureSlot)> {
        self.find_index(kind, id).and_then(|index| {
            let slot = self.slots[index]?;
            (slot.buttons & button.bit() != 0).then_some((index, slot))
        })
    }

    pub(super) fn release_button(&mut self, slot_index: usize, button: PointerButton, valid: bool) {
        if let Some(entry) = &mut self.slots[slot_index] {
            entry.buttons &= !button.bit();
            if entry.buttons == 0 || !valid {
                self.slots[slot_index] = None;
            }
        }
    }

    pub(super) fn take_pointer(&mut self, kind: PointerKind, id: u8) -> Option<PointerCaptureSlot> {
        self.find_index(kind, id)
            .and_then(|index| self.slots[index].take())
    }

    pub(super) fn first_invalid_root(&self, world: &World) -> Option<Entity> {
        self.slots
            .iter()
            .flatten()
            .find_map(|slot| crate::ui::retained::invalid_root(world, slot.target))
    }

    pub(super) fn retire_subtree(world: &mut World, root: Entity) {
        let retired_mask = world.resource::<Self>().map_or(0_u16, |capture| {
            let mut mask = 0_u16;
            for (index, slot) in capture.slots.iter().enumerate() {
                if let Some(slot) = slot
                    && is_in_subtree(world, root, slot.target)
                {
                    mask |= 1 << index;
                }
            }
            mask
        });
        if retired_mask != 0
            && let Some(capture) = world.resource_mut::<Self>()
        {
            for (index, slot) in capture.slots.iter_mut().enumerate() {
                if retired_mask & (1 << index) != 0 {
                    *slot = None;
                }
            }
        }
    }
}

pub(crate) fn has_active_raw_pointer_capture(world: &World) -> bool {
    world
        .resource::<RawPointerCapture>()
        .is_some_and(|capture| {
            capture
                .slots
                .iter()
                .flatten()
                .any(|&slot| RawPointerCapture::valid_target(world, slot))
        })
}

pub(crate) fn raw_pointer_capture_active(world: &World, kind: PointerKind, id: u8) -> bool {
    world
        .resource::<RawPointerCapture>()
        .is_some_and(|capture| {
            capture
                .find_index(kind, id)
                .and_then(|index| capture.slots[index])
                .is_some_and(|slot| RawPointerCapture::valid_target(world, slot))
        })
}

pub(crate) fn raw_pointer_capture_target(
    world: &World,
    kind: PointerKind,
    id: u8,
) -> Option<Entity> {
    world
        .resource::<RawPointerCapture>()
        .and_then(|capture| {
            capture
                .find_index(kind, id)
                .and_then(|index| capture.slots[index])
        })
        .filter(|&slot| RawPointerCapture::valid_target(world, slot))
        .map(|slot| slot.target)
}

pub(super) fn record_raw_pointer_capture(world: &mut World, slot: PointerCaptureSlot) {
    if !RawPointerCapture::valid_target(world, slot) {
        return;
    }
    if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
        capture.record(slot);
    } else {
        let mut capture = RawPointerCapture::default();
        capture.record(slot);
        world.insert_resource(capture);
    }
}

pub(super) fn take_valid_capture(
    world: &mut World,
    kind: PointerKind,
    id: u8,
) -> Option<(usize, PointerCaptureSlot)> {
    let found = world.resource::<RawPointerCapture>().and_then(|capture| {
        capture
            .find_index(kind, id)
            .and_then(|index| capture.slots[index].map(|slot| (index, slot)))
    })?;
    if RawPointerCapture::valid_target(world, found.1) {
        Some(found)
    } else {
        if let Some(capture) = world.resource_mut::<RawPointerCapture>() {
            capture.slots[found.0] = None;
        }
        None
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/pointer_capture/tests.rs"]
mod tests;
