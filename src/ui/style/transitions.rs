use alloc::{borrow::Cow, vec::Vec};

use crate::anim::{AnimSlot, EntityTransitions, Transition};
use crate::ecs::{Entity, World};
use mirui_schema::anim::ANIM_SLOTS;

pub(super) type Transitions = Cow<'static, [(AnimSlot, Transition)]>;

/// Stack scratch for composing rules in descending precedence order.
#[doc(hidden)]
#[derive(Default)]
pub struct TransitionList {
    borrowed: Option<&'static [(AnimSlot, Transition)]>,
    entries: [Option<Transition>; AnimSlot::COUNT],
}

impl TransitionList {
    pub(super) fn add(&mut self, transitions: &Transitions) {
        if transitions.is_empty() {
            return;
        }
        if self.borrowed.is_none()
            && self.entries.iter().all(Option::is_none)
            && let Cow::Borrowed(entries) = transitions
        {
            self.borrowed = Some(entries);
            return;
        }
        if let Some(entries) = self.borrowed.take() {
            self.fill(entries);
        }
        self.fill(transitions);
    }

    fn fill(&mut self, entries: &[(AnimSlot, Transition)]) {
        for &(slot, transition) in entries {
            self.entries[slot as usize].get_or_insert(transition);
        }
    }

    fn is_empty(&self) -> bool {
        self.borrowed.is_none() && self.entries.iter().all(Option::is_none)
    }

    fn write(self, layer: &mut Transitions) {
        if let Some(entries) = self.borrowed {
            if let Cow::Owned(buffer) = layer {
                buffer.clear();
                buffer.extend_from_slice(entries);
            } else {
                *layer = Cow::Borrowed(entries);
            }
        } else if self.is_empty() {
            if let Cow::Owned(buffer) = layer {
                buffer.clear();
            } else {
                *layer = Cow::Borrowed(&[]);
            }
        } else {
            if matches!(layer, Cow::Borrowed(_)) {
                *layer = Cow::Owned(Vec::new());
            }
            let buffer = layer.to_mut();
            buffer.clear();
            buffer.extend(ANIM_SLOTS.iter().filter_map(|&(slot, _, _)| {
                self.entries[slot as usize].map(|transition| (slot, transition))
            }));
        }
    }
}

pub(super) fn merge_transitions(mut first: Transitions, second: Transitions) -> Transitions {
    if first.is_empty() {
        return second;
    }
    if second.is_empty() {
        return first;
    }
    let mut list = TransitionList::default();
    list.add(&second);
    list.add(&first);
    list.write(&mut first);
    first
}

fn update_layer(
    world: &mut World,
    entity: Entity,
    empty: bool,
    update: impl FnOnce(&mut EntityTransitions),
) {
    if let Some(layers) = world.get_mut::<EntityTransitions>(entity) {
        update(layers);
        if layers.ui_layer.is_empty()
            && layers.inline_layer.is_empty()
            && layers.class_layer.is_empty()
        {
            world.remove::<EntityTransitions>(entity);
        }
    } else if !empty {
        let mut layers = EntityTransitions::default();
        update(&mut layers);
        world.insert(entity, layers);
    }
}

pub(super) fn install_inline_transitions(world: &mut World, entity: Entity, list: TransitionList) {
    update_layer(world, entity, list.is_empty(), |layers| {
        list.write(&mut layers.inline_layer)
    });
}

pub(super) fn install_class_transitions(world: &mut World, entity: Entity, list: TransitionList) {
    update_layer(world, entity, list.is_empty(), |layers| {
        list.write(&mut layers.class_layer)
    });
}

#[doc(hidden)]
pub fn install_ui_transitions<const N: usize>(
    world: &mut World,
    entity: Entity,
    transitions: [(AnimSlot, Transition); N],
) {
    update_layer(world, entity, N == 0, |layers| {
        layers.ui_layer = if N == 0 {
            Cow::Borrowed(&[])
        } else {
            Cow::Owned(Vec::from(transitions))
        };
    });
}
