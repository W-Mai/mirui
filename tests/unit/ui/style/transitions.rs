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
