use super::cells::{GLIDER, GRID_HEIGHT, GRID_WIDTH, MossCells};
use super::model::MossModel;
use crate::gallery::play::change::ChangeSet;

fn empty() -> MossCells {
    MossCells::EMPTY
}

fn assert_live_count_is_current(model: &MossModel) {
    assert_eq!(model.live_count(), model.cells().live_count());
}

#[test]
fn empty_and_isolated_cells_die_without_wraparound() {
    assert_eq!(empty().evolve(), empty());
    let mut cells = empty();
    cells.set(0, 0, 1);
    assert_eq!(cells.evolve(), empty());
}

#[test]
fn block_is_stable_and_blinker_returns_after_two_steps() {
    let mut block = empty();
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        block.set(x, y, 1);
    }
    let evolved = block.evolve();
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        assert_eq!(evolved.get(x, y), 2);
    }

    let mut blinker = empty();
    for x in 4..=6 {
        blinker.set(x, 5, 1);
    }
    let second = blinker.evolve().evolve();
    for x in 4..=6 {
        assert_ne!(second.get(x, 5), 0);
    }
    assert_eq!(second.live_count(), 3);
}

#[test]
fn glider_moves_one_cell_after_four_generations() {
    let mut cells = empty();
    for (x, y) in GLIDER {
        cells.set((x + 4) as u8, (y + 3) as u8, 1);
    }
    for _ in 0..4 {
        cells = cells.evolve();
    }
    let mut expected = empty();
    for (x, y) in GLIDER {
        expected.set((x + 5) as u8, (y + 4) as u8, 1);
    }
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            assert_eq!(cells.get(x, y) != 0, expected.get(x, y) != 0);
        }
    }
}

#[test]
fn ages_saturate_and_do_not_change_survival_rules() {
    let mut cells = empty();
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        cells.set(x, y, u8::MAX);
    }
    let next = cells.evolve();
    assert_eq!(next.get(4, 4), u8::MAX);

    let mut parents = empty();
    for (x, y) in [(7, 6), (8, 6), (9, 6)] {
        parents.set(x, y, 3);
    }
    assert_eq!(parents.evolve().get(8, 5), 1);
}

#[test]
fn drag_commit_and_cancel_are_atomic() {
    let mut model = MossModel::default();
    let initial = *model.cells();
    model.begin_stroke(0, 0);
    model.continue_stroke(19, 11);
    model.end_stroke(true);
    assert_eq!(*model.cells(), initial);
    assert_eq!(model.history_len(), 0);
    model.begin_stroke(0, 0);
    model.continue_stroke(19, 11);
    model.end_stroke(false);
    assert_eq!(model.history_len(), 1);
    model.undo();
    assert_eq!(*model.cells(), initial);

    model.paint_cell(0, 0);
    assert_eq!(model.history_len(), 1);
    assert_ne!(*model.cells(), initial);
    model.undo();
    assert_eq!(*model.cells(), initial);
}

#[test]
fn undo_cancels_an_uncommitted_stroke_without_history() {
    let mut model = MossModel::default();
    let initial = *model.cells();
    model.begin_stroke(0, 0);
    assert_ne!(*model.cells(), initial);
    assert_eq!(model.history_len(), 0);

    let changes = model.undo();

    assert!(changes.contains(ChangeSet::MODEL));
    assert!(changes.contains(ChangeSet::VISUAL));
    assert_eq!(*model.cells(), initial);
    assert_eq!(model.history_len(), 0);
    assert_live_count_is_current(&model);

    model.toggle_running();
    assert!(model.running());
    assert_eq!(model.undo(), ChangeSet::NONE);
    assert!(!model.running());
}

#[test]
fn live_count_cache_tracks_every_cell_replacement_path() {
    let mut model = MossModel::default();
    assert_live_count_is_current(&model);

    model.begin_stroke(0, 0);
    model.continue_stroke(2, 0);
    model.end_stroke(false);
    assert_live_count_is_current(&model);
    model.undo();
    assert_live_count_is_current(&model);

    model.set_tool(super::model::MossTool::Erase);
    model.paint_cell(3, 2);
    assert_live_count_is_current(&model);

    model.set_tool(super::model::MossTool::Glider);
    model.paint_cell(0, 0);
    assert_live_count_is_current(&model);

    model.step();
    assert_live_count_is_current(&model);
    model.open_seeds();
    model.load_seed(1);
    assert_live_count_is_current(&model);
    model.open_clear();
    model.confirm_clear();
    assert_eq!(model.live_count(), 0);
    assert_live_count_is_current(&model);
    model.undo();
    assert_live_count_is_current(&model);
}

#[test]
fn automatic_evolution_does_not_accumulate_history() {
    let mut model = MossModel::default();
    model.toggle_running();
    for _ in 0..32 {
        model.advance_ms(125);
    }
    assert_eq!(model.history_len(), 0);
    assert!(model.generation() > 0);
}

#[test]
fn manual_step_seed_and_clear_are_undoable() {
    let mut model = MossModel::default();
    let initial = *model.cells();
    model.step();
    assert_eq!(model.history_len(), 1);
    model.undo();
    assert_eq!(*model.cells(), initial);
    model.open_seeds();
    model.load_seed(1);
    assert_eq!(model.seed_id(), 1);
    model.undo();
    assert_eq!(*model.cells(), initial);
    model.open_clear();
    model.confirm_clear();
    assert_eq!(model.live_count(), 0);
    model.undo();
    assert_eq!(*model.cells(), initial);
}

#[test]
fn random_seed_is_fixed_and_history_is_bounded() {
    assert_eq!(MossCells::seed(2), MossCells::seed(2));
    let mut model = MossModel::default();
    for index in 0..40 {
        model.open_seeds();
        model.load_seed((index % 3) as u8);
    }
    assert_eq!(model.history_len(), 16);
}

#[test]
fn model_storage_is_bounded() {
    assert_eq!(core::mem::size_of::<MossCells>(), 240);
    assert!(core::mem::size_of::<MossModel>() <= 8_804);
}

#[test]
fn the_glider_button_picks_the_glider_then_turns_it() {
    let mut model = MossModel::default();
    assert_ne!(model.pick_glider(), ChangeSet::NONE);
    assert_eq!(model.tool(), super::model::MossTool::Glider);
    assert_eq!(model.rotation(), 0);
    for turn in 1..=4 {
        model.pick_glider();
        assert_eq!(model.rotation(), turn % 4);
    }
}

#[test]
fn a_saved_garden_grows_back_paused_with_its_generation() {
    use super::model::SAVE_LEN;

    let mut source = MossModel::default();
    source.cycle_rate();
    source.toggle_running();
    for _ in 0..12 {
        source.advance_ms(125);
    }
    source.paint_cell(0, 0);
    let mut bytes = [0_u8; SAVE_LEN];
    assert_eq!(source.encode_into(&mut bytes), Ok(SAVE_LEN));
    assert_eq!(&bytes[..4], b"MOS1");

    let garden = MossModel::decode_garden(&bytes).unwrap();
    let mut restored = MossModel::default();
    restored.restore_garden(garden);
    assert_eq!(*restored.cells(), *source.cells());
    assert_eq!(restored.generation(), source.generation());
    assert_eq!(restored.live_count(), source.live_count());
    assert_eq!(restored.rate(), source.rate());
    assert!(!restored.running());
    assert!(!restored.can_undo());
    assert_live_count_is_current(&restored);

    let mut corrupt = bytes;
    corrupt[20] ^= 1;
    assert!(MossModel::decode_garden(&corrupt).is_err());
    assert!(MossModel::decode_garden(&bytes[..SAVE_LEN - 1]).is_err());
}

#[test]
fn glider_preview_moves_without_planting_and_always_fits_at_the_edges() {
    for turn in 0..4 {
        for &(x, y) in &[(0, 0), (19, 11), (0, 11), (19, 0), (9, 6)] {
            let mut m = MossModel::default();
            m.open_clear();
            m.confirm_clear();
            m.pick_glider();
            for _ in 0..turn {
                m.rotate_glider();
            }
            let history = m.history_len();
            m.begin_stroke(3, 3);
            m.continue_stroke(11, 8);
            assert_eq!(m.brush_tip(), Some((11, 8)));
            m.leave_board();
            assert_eq!(m.brush_tip(), None);
            m.continue_stroke(x, y);
            assert_eq!(m.live_count(), 0);
            assert_eq!(m.history_len(), history);
            m.end_stroke(false);
            assert_eq!(m.live_count(), 5);
            assert_eq!(m.history_len(), history + 1);
            for (col, row) in MossCells::glider(x, y, turn) {
                assert_eq!(m.cells().get(col, row), 1);
            }
            m.undo();
            assert_eq!(m.live_count(), 0);
            assert_eq!(m.history_len(), history);
        }
    }
}

#[test]
fn glider_cancellation_and_release_off_the_glass_discard_only_the_preview() {
    let mut m = MossModel::default();
    m.pick_glider();
    let start = *m.cells();
    for cancel in [true, false] {
        m.begin_stroke(7, 6);
        m.continue_stroke(4, 8);
        if !cancel {
            m.leave_board();
        }
        m.end_stroke(cancel);
        assert_eq!(*m.cells(), start);
        assert_eq!(m.brush_tip(), None);
        assert_eq!(m.history_len(), 0);
    }
}

#[test]
fn gliders_take_a_diagonal_step_in_the_displayed_direction() {
    for (rotation, (dx, dy)) in [(1i8, 1i8), (-1, 1), (-1, -1), (1, -1)]
        .into_iter()
        .enumerate()
    {
        let mut m = MossModel::default();
        m.open_clear();
        m.confirm_clear();
        m.pick_glider();
        for _ in 0..rotation {
            m.rotate_glider();
        }
        m.paint_cell(10, 6);
        for _ in 0..4 {
            m.step();
        }
        assert_eq!(m.live_count(), 5);
        for (x, y) in MossCells::glider(10, 6, rotation as u8) {
            assert_ne!(
                m.cells().get(
                    x.checked_add_signed(dx).unwrap(),
                    y.checked_add_signed(dy).unwrap()
                ),
                0
            );
        }
    }
}

#[test]
fn seed_thumbnails_use_real_generations_and_loading_one_costs_a_single_undo() {
    let mut m = MossModel::default();
    m.paint_cell(0, 0);
    let initial = *m.cells();
    for id in 0..3 {
        let mut next = MossCells::seed(id).unwrap();
        for step in 0u8..=4 {
            let before = m.history_len();
            m.open_seeds();
            assert_eq!(m.preview(), 0);
            m.turn_preview(false);
            assert_eq!(m.preview(), 4);
            m.turn_preview(true);
            for _ in 0..step {
                m.turn_preview(true);
            }
            assert_eq!(m.preview_cells(id), Some(next));
            assert_eq!(*m.cells(), initial);
            assert_eq!(m.history_len(), before);
            m.load_seed(id);
            assert_eq!(m.generation(), u32::from(step));
            assert_eq!(*m.cells(), next);
            assert_eq!(m.live_count(), next.live_count());
            assert!(!m.running());
            assert_eq!(m.history_len(), before + 1);
            m.undo();
            assert_eq!(*m.cells(), initial);
            assert_eq!(m.generation(), 0);
            next = next.evolve();
        }
    }
}
