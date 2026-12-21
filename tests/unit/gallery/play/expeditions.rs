use super::*;
use crate::core::reactive::{Effect, flush_signal_dirty};
use crate::ecs::World;
use alloc::rc::Rc;
use core::cell::Cell;

#[test]
fn packed_directions_round_trip_and_bound_capacity() {
    let mut actions = PackedDirections::default();
    for index in 0..MAX_EXPEDITION_ACTIONS {
        let direction = Direction4::ALL[index & 3];
        assert!(actions.push(direction));
        assert_eq!(actions.get(index as u16), Some(direction));
    }
    assert!(!actions.push(Direction4::Up));
    for index in (0..MAX_EXPEDITION_ACTIONS).rev() {
        assert_eq!(actions.pop(), Some(Direction4::ALL[index & 3]));
    }
    assert!(actions.is_empty());
}

#[test]
fn generated_tables_have_expected_bounds() {
    assert_eq!(super::super::expeditions_data::TWIN_LEVELS.len(), 36);
    assert_eq!(super::super::expeditions_data::FOLD_LEVELS.len(), 36);
    assert_eq!(super::super::expeditions_data::PICTURE_LEVELS.len(), 36);
    assert_eq!(super::super::expeditions_data::TWIN_MAPS.len() / 36, 18);
    assert_eq!(super::super::expeditions_data::FOLD_MAPS.len() / 36, 27);
    assert_eq!(picture_level(0).unwrap().size(), 5);
    assert_eq!(picture_level(35).unwrap().size(), 10);
}

#[test]
fn records_unlock_only_the_contiguous_frontier() {
    let mut records = [LevelRecord::default(); EXPEDITION_LEVELS];
    records[1].submit(7, 3);
    assert_eq!(unlocked_level(&records), 0);
    records[0].submit(5, 3);
    assert_eq!(unlocked_level(&records), 2);
}

#[test]
fn hint_workspace_is_fixed_and_reusable() {
    let mut workspace = ExpeditionHintWorkspace::new();
    assert!(workspace.visit(7, Direction4::Left));
    assert!(!workspace.visit(7, Direction4::Right));
    assert!(workspace.push(7));
    assert_eq!(workspace.pop(), Some(7));
    assert_eq!(workspace.first(7), Direction4::Left);
    workspace.clear();
    assert!(workspace.visit(7, Direction4::Right));
}

#[test]
fn expedition_panels_preserve_the_selected_chapter() {
    let mut state = ExpeditionUiModel::default();
    state.open(17);
    assert_eq!(state.panel(), ExpeditionPanel::Map);
    assert_eq!(state.chapter(), 2);
    state.select_chapter(5);
    state.open_rules();
    assert_eq!(state.panel(), ExpeditionPanel::Rules);
    assert_eq!(state.chapter(), 5);
    state.open_briefing();
    assert_eq!(state.panel(), ExpeditionPanel::Briefing);
    state.open_summary();
    assert_eq!(state.panel(), ExpeditionPanel::Summary);
    state.close();
    assert_eq!(state.panel(), ExpeditionPanel::None);
    state.close();
    state.select_chapter(99);
    assert_eq!(state.chapter(), 5);
}

#[test]
fn expedition_model_notifies_only_when_observed_state_changes() {
    let mut world = World::new();
    let (cell, model) = crate::core::model::register(&mut world, ExpeditionUiModel::default());
    let registration = world.spawn_empty();
    world.insert(registration, cell);
    let reads = Rc::new(Cell::new(0));
    let observed = model.clone();
    let effect_reads = reads.clone();
    let _effect = Effect::new(move || {
        let _ = (observed.panel(), observed.chapter());
        effect_reads.set(effect_reads.get() + 1);
    });

    model.close();
    model.select_chapter(0);
    flush_signal_dirty(&mut world);
    assert_eq!(reads.get(), 1);

    model.open(17);
    flush_signal_dirty(&mut world);
    assert_eq!(reads.get(), 2);
    assert_eq!(model.panel(), ExpeditionPanel::Map);
    assert_eq!(model.chapter(), 2);

    model.open(17);
    flush_signal_dirty(&mut world);
    assert_eq!(reads.get(), 2);
}
