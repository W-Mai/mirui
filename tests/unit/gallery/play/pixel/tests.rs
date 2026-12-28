use super::model::PixelModel;
use super::types::{
    COLOR_COUNT, FRAME_COUNT, GRID_HEIGHT, GRID_WIDTH, KITTEN, PixelFrames, PixelTool,
    TEMPLATE_COUNT,
};
use crate::gallery::play::change::ChangeSet;

#[test]
fn templates_have_four_independent_legal_frames() {
    for template in 0..TEMPLATE_COUNT {
        let mut frames = PixelFrames::template(template).unwrap();
        for frame in 0..FRAME_COUNT {
            for y in 0..GRID_HEIGHT {
                for x in 0..GRID_WIDTH {
                    assert!(frames.get(frame, x, y) <= COLOR_COUNT);
                }
            }
        }
        for i in 0..FRAME_COUNT {
            for j in 0..i {
                assert_ne!(
                    frames.frame(i),
                    frames.frame(j),
                    "template {template}: poses {i} and {j}"
                );
            }
        }
        let before = frames.get(1, 0, 0);
        frames.set(0, 0, 0, 5);
        assert_eq!(frames.get(1, 0, 0), before);
    }
}

#[test]
fn one_drag_is_one_undo_step_and_bresenham_has_no_gaps() {
    let mut model = PixelModel::default();
    model.frames.clear_frame(0);
    let original = model.frames;
    model.begin_stroke(0, 0);
    model.continue_stroke(11, 11);
    model.end_stroke(false);
    assert_eq!(model.history_len(), 1);
    for coordinate in 0..12 {
        assert_eq!(model.frames.get(0, coordinate, coordinate), 1);
    }
    model.undo();
    assert_eq!(model.frames, original);
}

#[test]
fn cancelled_stroke_restores_preview_without_history() {
    let mut model = PixelModel::default();
    let original = model.frames;
    model.begin_stroke(0, 0);
    model.continue_stroke(11, 0);
    model.end_stroke(true);
    assert_eq!(model.frames, original);
    assert_eq!(model.history_len(), 0);
}

#[test]
fn tap_is_one_undo_step() {
    let mut model = PixelModel::default();
    model.frames.clear_frame(0);
    let original = model.frames;
    assert!(model.paint_cell(0, 0).contains(ChangeSet::PERSISTENCE));
    assert_eq!(model.history_len(), 1);
    model.undo();
    assert_eq!(model.frames, original);
}

#[test]
fn mirror_and_eraser_apply_to_both_sides() {
    let mut model = PixelModel::default();
    model.frames.clear_frame(0);
    model.select_color(3);
    model.toggle_mirror();
    model.begin_stroke(0, 0);
    model.end_stroke(false);
    assert_eq!(model.frames.get(0, 0, 0), 3);
    assert_eq!(model.frames.get(0, 11, 0), 3);
    model.set_tool(PixelTool::Erase);
    model.begin_stroke(0, 0);
    model.end_stroke(false);
    assert_eq!(model.frames.get(0, 0, 0), 0);
    assert_eq!(model.frames.get(0, 11, 0), 0);
}

#[test]
fn copy_clear_and_template_load_are_atomic_and_undoable() {
    let mut model = PixelModel::default();
    model.select_frame(1);
    model.copy_previous();
    assert_eq!(model.frames.get(1, 5, 1), model.frames.get(0, 5, 1));
    model.open_clear();
    model.confirm_clear();
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            assert_eq!(model.frames.get(1, x, y), 0);
        }
    }
    model.undo();
    assert_ne!(model.frames.get(1, 5, 1), 0);
    let before = model.frames;
    model.open_templates();
    model.load_template(1);
    assert_ne!(model.frames, before);
    model.undo();
    assert_eq!(model.frames, before);
}

#[test]
fn no_op_stroke_does_not_consume_history() {
    let mut model = PixelModel::default();
    model.set_tool(PixelTool::Erase);
    model.begin_stroke(0, 0);
    model.end_stroke(false);
    assert_eq!(model.history_len(), 0);
}

#[test]
fn history_is_capped_at_sixteen_entries() {
    let mut model = PixelModel::default();
    for index in 0..50 {
        model.open_templates();
        model.load_template((index % 3) as u8);
    }
    assert_eq!(model.history_len(), 16);
    for _ in 0..16 {
        assert!(model.undo().contains(ChangeSet::MODEL));
    }
    assert_eq!(model.undo(), ChangeSet::NONE);
}

#[test]
fn playback_advances_preview_without_mutating_pixels() {
    let mut model = PixelModel::default();
    let frames = model.frames;
    model.toggle_playback();
    assert_eq!(model.advance_ms(249), ChangeSet::NONE);
    assert!(model.advance_ms(1).contains(ChangeSet::VISUAL));
    assert_eq!(model.visible_frame(), 1);
    assert_eq!(model.frames, frames);
    model.toggle_playback();
    // Stopped, only the preview keeps looping; the canvas shows the frame
    // being edited and does not repaint.
    let changes = model.advance_ms(250);
    assert_eq!(changes, ChangeSet::MODEL);
    assert_eq!(model.visible_frame(), model.frame());
    assert_eq!(model.preview_frame(), (model.frame() + 1) % FRAME_COUNT);
    model.open_templates();
    assert_eq!(model.advance_ms(500), ChangeSet::NONE);
}

#[test]
fn a_saved_drawing_reopens_with_its_frames_and_settings() {
    use super::model::{PixelSave, SAVE_LEN};

    let mut model = PixelModel::default();
    model.select_frame(2);
    model.select_color(4);
    model.toggle_mirror();
    model.cycle_fps();
    model.paint_cell(0, 0);
    let mut bytes = [0_u8; SAVE_LEN];
    assert_eq!(model.encode_into(&mut bytes), Ok(SAVE_LEN));
    let mut restored = PixelModel::default();
    restored.restore(PixelSave::decode(&bytes).unwrap());
    assert_eq!(restored.frames, model.frames);
    assert_eq!(restored.frame(), 2);
    assert_eq!(restored.color(), 4);
    assert!(restored.mirror());
    assert_eq!(restored.fps(), model.fps());
    assert_eq!(restored.history_len(), 0);
    assert!(!restored.playing());

    let mut broken = bytes;
    broken[10] = 0x0f;
    crate::gallery::play::expeditions::finish_packet(&mut broken, SAVE_LEN - 4);
    assert!(
        PixelSave::decode(&broken).is_err(),
        "a colour outside the palette"
    );
    assert!(PixelSave::decode(&bytes[..SAVE_LEN - 1]).is_err());
}

#[test]
fn model_storage_is_bounded() {
    assert!(core::mem::size_of::<PixelModel>() <= 5_500);
    assert_eq!(core::mem::size_of::<PixelFrames>(), 288);
}

#[test]
fn clipboard_edits_are_atomic_undoable_and_independent_of_playback() {
    use super::types::PixelFrame;
    let mut model = PixelModel::default();
    let original = model.selected_frame();
    let revision = model.selection_revision();
    model.toggle_onion();
    model.toggle_playback();
    model.advance_ms(250);
    assert_eq!(model.selection_revision(), revision);
    assert_eq!(model.selected_frame(), original);
    assert_ne!(model.visible_frame(), model.frame());
    model.replace_frame(PixelFrame::EMPTY).unwrap();
    assert_eq!(model.history_len(), 1);
    assert_eq!(model.selected_frame(), PixelFrame::EMPTY);
    assert_ne!(model.selection_revision(), revision);
    model.replace_frame(PixelFrame::EMPTY).unwrap();
    assert_eq!(model.history_len(), 1);
    model.toggle_playback();
    model.undo();
    assert_eq!(model.selected_frame(), original);
    assert_ne!(model.selection_revision(), revision);
}

#[test]
fn selection_and_edit_transactions_invalidate_pending_import_even_after_restoration() {
    let mut model = PixelModel::default();
    let original = model.selected_frame();
    let revision = model.selection_revision();
    model.select_frame(1);
    model.select_frame(0);
    assert_ne!(model.selection_revision(), revision);
    let revision = model.selection_revision();
    model.begin_stroke(0, 0);
    assert_eq!(model.selection_revision(), None);
    assert!(model.replace_frame(original).is_err());
    model.end_stroke(true);
    assert_eq!(model.selected_frame(), original);
    assert_ne!(model.selection_revision(), revision);
    let revision = model.selection_revision();
    model.open_templates();
    assert_eq!(model.selection_revision(), None);
    model.close_modal();
    assert_ne!(model.selection_revision(), revision);
}

#[test]
fn an_edit_during_playback_stops_it_and_lands_on_the_edited_frame() {
    let mut model = PixelModel::default();
    model.toggle_playback();
    model.advance_ms(250);
    assert_ne!(model.visible_frame(), model.frame());
    let changes = model.set_tool(PixelTool::Erase);
    assert!(changes.contains(ChangeSet::VISUAL));
    assert!(!model.playing());
    assert_eq!(model.visible_frame(), model.frame());

    model.toggle_playback();
    model.advance_ms(250);
    model.frames.clear_frame(0);
    model.select_color(2);
    model.paint_cell(1, 1);
    assert!(!model.playing());
    assert_eq!(model.frames.get(0, 1, 1), 2);
}

#[test]
fn scarf_cat_has_four_distinct_poses_and_both_palettes_fit_the_same_save() {
    use super::model::{PixelSave, SAVE_LEN};
    let cat = PixelFrames::template(KITTEN).unwrap();
    for i in 0..FRAME_COUNT {
        for j in 0..i {
            assert_ne!(cat.frame(i), cat.frame(j));
        }
    }
    assert_eq!(SAVE_LEN, 302);
    for (card, color) in [(0, 6), (1, 3), (2, 5), (KITTEN, COLOR_COUNT)] {
        let mut model = PixelModel::default();
        model.open_templates();
        model.load_template(card);
        model.select_color(color);
        model.select_color(COLOR_COUNT + 1);
        assert_eq!(model.color(), color);
        model.paint_cell(0, 0);
        let mut bytes = [0u8; SAVE_LEN];
        model.encode_into(&mut bytes).unwrap();
        let mut copy = PixelModel::default();
        copy.restore(PixelSave::decode(&bytes).unwrap());
        assert_eq!(copy.template_id(), card);
        assert_eq!(copy.frames, model.frames);
        assert_eq!(copy.frames.get(0, 0, 0), color);
    }
}
