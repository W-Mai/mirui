use super::*;
use crate::gallery::play::marble::Page;

fn saved(model: &MarbleModel) -> [u8; SAVE_LEN] {
    let mut bytes = [0; SAVE_LEN];
    assert_eq!(model.encode_into(&mut bytes), Ok(SAVE_LEN));
    bytes
}

#[test]
fn a_layout_comes_back_with_its_pads_and_settings() {
    let mut model = MarbleModel::new();
    let _ = model.reset_scene(2);
    let _ = model.set_page(Page::Edit);
    let pad = model.selected_pad().pos;
    let _ = model.begin_board_drag(pad);
    let _ = model.move_board_drag(Vec2 {
        x: pad.x + Fixed64::from_ratio(41, 2),
        y: pad.y,
    });
    let _ = model.end_board_drag(false);
    let _ = model.remove_selected();
    let _ = model.set_bpm(Fixed64::from_int(140));
    let _ = model.set_bounce(Fixed64::from_ratio(13, 10));
    let _ = model.cycle_timbre();
    let _ = model.toggle_trails();
    let bytes = saved(&model);

    let mut restored = MarbleModel::new();
    restored.restore(MarbleLayout::decode(&bytes).unwrap());
    assert_eq!(restored.scene, 2);
    assert_eq!(restored.gravity, model.gravity);
    assert_eq!(restored.bpm, 140);
    assert!(!restored.trails);
    assert_eq!(restored.pad_count(), model.pad_count());
    for (left, right) in restored.pads.iter().zip(model.pads.iter()) {
        match (left, right) {
            (Some(left), Some(right)) => {
                assert_eq!(left.letter, right.letter);
                assert_eq!(left.pos, right.pos);
                assert_eq!(left.radius, right.radius);
                assert_eq!(left.bounce, right.bounce);
                assert_eq!(left.pitch, right.pitch);
                assert_eq!(left.timbre, right.timbre);
                assert_eq!(left.color, right.color);
            }
            (None, None) => {}
            _ => panic!("pad slots differ"),
        }
    }
    assert_eq!(restored.ball_count(), 5);
    assert_eq!(saved(&restored), bytes);
}

#[test]
fn a_layout_without_pads_or_with_twin_letters_is_refused() {
    let model = MarbleModel::new();
    let bytes = saved(&model);
    let mut empty = bytes;
    for slot in 0..MAX_PADS {
        empty[9 + slot * PAD_BYTES] = 0;
    }
    finish_packet(&mut empty, SAVE_PAYLOAD);
    assert!(MarbleLayout::decode(&empty).is_err());
    let mut twins = bytes;
    twins[9 + PAD_BYTES] = twins[9];
    finish_packet(&mut twins, SAVE_PAYLOAD);
    assert!(MarbleLayout::decode(&twins).is_err());
    let mut broken = bytes;
    broken[10] ^= 1;
    assert!(MarbleLayout::decode(&broken).is_err(), "checksum");
}
