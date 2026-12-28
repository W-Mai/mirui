use super::super::change::ChangeSet;
use super::field::Field;
use super::model::MarbleModel;
use super::transport::MAX_SOUND_EVENTS;
use super::types::{
    MAX_BALLS, MAX_PADS, MAX_PARTICLES, MAX_RINGS, PAD_PITCHES, PALETTE, Pad, PadTimbre, THEMES,
    Vec2,
};
use crate::tr;
use crate::types::Fixed64;

pub(super) fn reset_scene(model: &mut MarbleModel, index: usize) -> ChangeSet {
    model.cancel_input();
    model.scene = index.min(THEMES.len() - 1);
    model.gravity = model.theme().gravity;
    model.bpm = [96, 72, 128][model.scene];
    model.pads = [None; MAX_PADS];
    model.balls = [None; MAX_BALLS];
    model.rings = [None; MAX_RINGS];
    model.particles = [None; MAX_PARTICLES];
    let poses = [
        (92, 114, 18),
        (388, 114, 18),
        (240, 185, 20),
        (86, 247, 18),
        (394, 247, 18),
    ];
    const PITCHES: [[u8; 5]; 3] = [
        [
            PAD_PITCHES[5],
            PAD_PITCHES[3],
            PAD_PITCHES[7],
            PAD_PITCHES[0],
            PAD_PITCHES[6],
        ],
        [
            PAD_PITCHES[0],
            PAD_PITCHES[3],
            PAD_PITCHES[2],
            PAD_PITCHES[0],
            PAD_PITCHES[1],
        ],
        [
            PAD_PITCHES[5],
            PAD_PITCHES[8],
            PAD_PITCHES[2],
            PAD_PITCHES[0],
            PAD_PITCHES[9],
        ],
    ];
    const TIMBRES: [[PadTimbre; 5]; 3] = [
        [
            PadTimbre::Mallet,
            PadTimbre::Mallet,
            PadTimbre::Mallet,
            PadTimbre::Drum,
            PadTimbre::Mallet,
        ],
        [
            PadTimbre::Synth,
            PadTimbre::Synth,
            PadTimbre::Mallet,
            PadTimbre::Bass,
            PadTimbre::Synth,
        ],
        [
            PadTimbre::Synth,
            PadTimbre::Mallet,
            PadTimbre::Bass,
            PadTimbre::Drum,
            PadTimbre::Synth,
        ],
    ];
    for (slot, (x, y, radius)) in poses.into_iter().enumerate() {
        let color = PALETTE[if model.scene == 1 {
            (slot + 1) % 5
        } else {
            slot
        }];
        model.pads[slot] = Some(Pad {
            id: slot as u32 + 1,
            letter: b'A' + slot as u8,
            pos: model.field.map_from(
                Field::REFERENCE,
                Vec2::new(x, y),
                Fixed64::from_int(radius - 1),
            ),
            radius: Fixed64::from_int(radius),
            color,
            bounce: Fixed64::from_ratio(11, 10),
            pulse: Fixed64::ZERO,
            pitch: PITCHES[model.scene][slot],
            timbre: TIMBRES[model.scene][slot],
            last_hit: Fixed64::from_int(-99),
        });
    }
    model.selected = 0;
    model.next_id = 6;
    model.hits = 0;
    model.sim_time = Fixed64::ZERO;
    model.paused = false;
    model.tilt = Vec2::default();
    model.target = Vec2::default();
    model.keys = 0;
    model.ring_cursor = 0;
    model.particle_cursor = 0;
    model.sounds = [None; MAX_SOUND_EVENTS];
    model.sound_len = 0;
    model.stop_recording();
    model.transport_steps = Fixed64::ZERO;
    model.last_audio_step = 0;
    for (x, y, vx, vy) in [
        (152, 78, 91, 12),
        (317, 175, -83, -24),
        (449, 199, -71, 45),
        (39, 183, 72, 36),
        (288, 286, -83, -91),
    ] {
        let _ = model.spawn_at(model.field.initial(x, y), Vec2::new(vx, vy));
    }
    model.page = super::types::Page::Play;
    model.inspector = false;
    model.add_mode = false;
    model.notify(tr!(en: "SCENE LOADED", zh: "场景已载入"));
    ChangeSet::MODEL | ChangeSet::VISUAL | ChangeSet::PERSISTENCE
}
