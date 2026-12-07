use alloc::{borrow::Cow, vec::Vec};

use crate::anim::{
    AnimSlot, EntityPresence, EntityTransitions, Presence, PresencePhase, Transition,
};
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

/// Install the `transition:` declarations `ui!` wrote on a widget.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn install_ui_transitions(
    world: &mut World,
    entity: Entity,
    transitions: &[(AnimSlot, Transition)],
) {
    update_layer(world, entity, transitions.is_empty(), |layers| {
        layers.ui_layer = if transitions.is_empty() {
            Cow::Borrowed(&[])
        } else {
            Cow::Owned(transitions.to_vec())
        };
    });
}

/// Custom component-field transitions declared by `animate: (field = transition)`
/// on a described component widget.
#[derive(Clone, Debug, Default)]
pub(crate) struct FieldTransitions {
    entries: Vec<(alloc::string::String, Transition)>,
}

/// Look up the transition declared for component field `field` on `entity`.
pub(crate) fn field_transition(world: &World, entity: Entity, field: &str) -> Option<Transition> {
    world.get::<FieldTransitions>(entity).and_then(|ft| {
        ft.entries
            .iter()
            .find_map(|(name, transition)| (name == field).then_some(*transition))
    })
}

/// Install a component-field `animate: (field = transition)` declaration on `entity`.
#[doc(hidden)]
#[mirui::native(path = "ui::style", no_panic = "World::insert skips a dead entity")]
pub fn install_field_transition(
    world: &mut World,
    entity: Entity,
    field: &str,
    transition: Transition,
) {
    if let Some(ft) = world.get_mut::<FieldTransitions>(entity) {
        if let Some((_, existing)) = ft.entries.iter_mut().find(|(name, _)| name == field) {
            *existing = transition;
        } else {
            ft.entries
                .push((alloc::string::String::from(field), transition));
        }
    } else {
        world.insert(
            entity,
            FieldTransitions {
                entries: alloc::vec![(alloc::string::String::from(field), transition)],
            },
        );
    }
}

pub(super) type Presences = Cow<'static, [(PresencePhase, Presence)]>;

/// Stack scratch for composing rules in descending precedence order.
#[doc(hidden)]
#[derive(Default)]
pub struct PresenceList {
    borrowed: Option<&'static [(PresencePhase, Presence)]>,
    entries: [Option<Presence>; 2],
}

impl PresenceList {
    pub(super) fn add(&mut self, presence: &Presences) {
        if presence.is_empty() {
            return;
        }
        if self.borrowed.is_none()
            && self.entries.iter().all(Option::is_none)
            && let Cow::Borrowed(entries) = presence
        {
            self.borrowed = Some(entries);
            return;
        }
        if let Some(entries) = self.borrowed.take() {
            self.fill(entries);
        }
        self.fill(presence);
    }

    fn fill(&mut self, entries: &[(PresencePhase, Presence)]) {
        for &(slot, pose) in entries.iter().rev() {
            self.entries[slot as usize].get_or_insert(pose);
        }
    }

    fn is_empty(&self) -> bool {
        self.borrowed.is_none() && self.entries.iter().all(Option::is_none)
    }

    fn write(self, layer: &mut Presences) {
        if let Some(entries) = self.borrowed {
            if let Cow::Owned(buffer) = layer
                && buffer.capacity() >= entries.len()
            {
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
                *layer = Cow::Owned(Vec::with_capacity(2));
            }
            let buffer = layer.to_mut();
            buffer.clear();
            buffer.extend(
                [PresencePhase::Enter, PresencePhase::Exit]
                    .into_iter()
                    .filter_map(|slot| self.entries[slot as usize].map(|pose| (slot, pose))),
            );
        }
    }
}

pub(super) fn merge_presence(mut first: Presences, second: Presences) -> Presences {
    if first.is_empty() {
        return second;
    }
    if second.is_empty() {
        return first;
    }
    let mut list = PresenceList::default();
    list.add(&second);
    list.add(&first);
    list.write(&mut first);
    first
}

fn update_presence_layer(
    world: &mut World,
    entity: Entity,
    empty: bool,
    update: impl FnOnce(&mut EntityPresence),
) {
    if let Some(layers) = world.get_mut::<EntityPresence>(entity) {
        update(layers);
        if layers.is_empty() {
            world.remove::<EntityPresence>(entity);
        }
    } else if !empty {
        let mut layers = EntityPresence::default();
        update(&mut layers);
        world.insert(entity, layers);
    }
}

pub(super) fn install_inline_presence(world: &mut World, entity: Entity, list: PresenceList) {
    update_presence_layer(world, entity, list.is_empty(), |layers| {
        list.write(&mut layers.inline)
    });
}

pub(super) fn install_class_presence(world: &mut World, entity: Entity, list: PresenceList) {
    update_presence_layer(world, entity, list.is_empty(), |layers| {
        list.write(&mut layers.class)
    });
}

/// Install the `enter:` / `exit:` presence `ui!` wrote on a widget.
#[doc(hidden)]
#[mirui::native(path = "ui::style")]
pub fn install_ui_presence(
    world: &mut World,
    entity: Entity,
    presence: &[(PresencePhase, Presence)],
) {
    update_presence_layer(world, entity, presence.is_empty(), |layers| {
        layers.set_ui(if presence.is_empty() {
            Cow::Borrowed(&[])
        } else {
            Cow::Owned(presence.to_vec())
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{INTERACTIVE, SNAPPY};
    use crate::ui::style::{StyleInput, StylePreset};

    #[test]
    fn a_const_presence_preset_installs_without_allocating_a_layer() {
        const PRESET: StylePreset = crate::style! {
            enter: SNAPPY.slide_px(0, 12).fade(),
            exit: INTERACTIVE.fade(),
        };
        let mut world = World::new();
        let entity = world.spawn_empty();
        world.reserve_component_storage::<EntityPresence>(entity.id, 1);
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                let mut list = PresenceList::default();
                <StylePreset as StyleInput<()>>::collect_presence(&PRESET, &mut list);
                install_inline_presence(&mut world, entity, list);
            }),
            0
        );
        let presence = world.get::<EntityPresence>(entity).unwrap();
        assert!(matches!(presence.inline, Cow::Borrowed(_)));
        assert_eq!(presence.get(PresencePhase::Exit), Some(INTERACTIVE.fade()));
    }
}
