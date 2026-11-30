use crate::gameplay::Cue;
use mirui::audio::{AudioBank, AudioCue, CueId, NoteEvent, Score, Waveform};

pub(crate) const fn id(cue: Cue) -> CueId {
    CueId::new(cue as u16)
}

static CUES: &[AudioCue] = &[
    // Magnetic lock-on chirp (ascending harmonic click)
    AudioCue::new(
        id(Cue::Attach),
        Score::new(
            1000,
            96,
            false,
            &[
                NoteEvent::new(0, 32, 62, 58, Waveform::Triangle),
                NoteEvent::new(30, 32, 69, 64, Waveform::Triangle),
                NoteEvent::new(60, 36, 76, 56, Waveform::Square),
            ],
        ),
    ),
    // Slingshot magnetic release whoosh
    AudioCue::new(
        id(Cue::Release),
        Score::new(
            1000,
            90,
            false,
            &[
                NoteEvent::new(0, 28, 78, 60, Waveform::Triangle),
                NoteEvent::new(26, 32, 71, 52, Waveform::Triangle),
                NoteEvent::new(56, 34, 62, 44, Waveform::Noise),
            ],
        ),
    ),
    // Hull impact crunch
    AudioCue::new(
        id(Cue::Hit),
        Score::new(
            1000,
            140,
            false,
            &[
                NoteEvent::new(0, 50, 42, 74, Waveform::Noise),
                NoteEvent::new(24, 56, 34, 68, Waveform::Square),
                NoteEvent::new(72, 68, 26, 54, Waveform::Noise),
            ],
        ),
    ),
    // Guard lock-on warning ping
    AudioCue::new(
        id(Cue::Warning),
        Score::new(
            1000,
            150,
            false,
            &[
                NoteEvent::new(0, 48, 72, 58, Waveform::Square),
                NoteEvent::new(68, 48, 75, 62, Waveform::Square),
            ],
        ),
    ),
    // Core recovered bright major arpeggio
    AudioCue::new(
        id(Cue::Collect),
        Score::new(
            1000,
            210,
            false,
            &[
                NoteEvent::new(0, 52, 72, 62, Waveform::Triangle),
                NoteEvent::new(48, 52, 76, 66, Waveform::Triangle),
                NoteEvent::new(96, 52, 79, 68, Waveform::Triangle),
                NoteEvent::new(144, 66, 84, 64, Waveform::Square),
            ],
        ),
    ),
    // Skiff respawn chime
    AudioCue::new(
        id(Cue::Revive),
        Score::new(
            1000,
            210,
            false,
            &[
                NoteEvent::new(0, 60, 57, 56, Waveform::Triangle),
                NoteEvent::new(60, 65, 64, 60, Waveform::Triangle),
                NoteEvent::new(125, 85, 69, 58, Waveform::Triangle),
            ],
        ),
    ),
    // Warp arch departure fanfare
    AudioCue::new(
        id(Cue::Depart),
        Score::new(
            1000,
            320,
            false,
            &[
                NoteEvent::new(0, 64, 67, 60, Waveform::Triangle),
                NoteEvent::new(60, 64, 72, 64, Waveform::Triangle),
                NoteEvent::new(120, 64, 76, 68, Waveform::Triangle),
                NoteEvent::new(180, 64, 79, 70, Waveform::Square),
                NoteEvent::new(240, 80, 84, 66, Waveform::Triangle),
            ],
        ),
    ),
    // Hydro-boost jet surge
    AudioCue::new(
        id(Cue::Boost),
        Score::new(
            1000,
            115,
            false,
            &[
                NoteEvent::new(0, 40, 55, 64, Waveform::Noise),
                NoteEvent::new(18, 46, 67, 60, Waveform::Triangle),
                NoteEvent::new(60, 55, 74, 54, Waveform::Triangle),
            ],
        ),
    ),
    // Guard stunned satisfying strike
    AudioCue::new(
        id(Cue::Stun),
        Score::new(
            1000,
            165,
            false,
            &[
                NoteEvent::new(0, 42, 48, 70, Waveform::Noise),
                NoteEvent::new(30, 52, 74, 66, Waveform::Square),
                NoteEvent::new(82, 83, 81, 60, Waveform::Triangle),
            ],
        ),
    ),
];

static BANK: AudioBank = AudioBank::new(CUES);

pub fn audio_bank() -> &'static AudioBank {
    &BANK
}
