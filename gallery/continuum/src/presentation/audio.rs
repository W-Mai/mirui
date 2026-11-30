use mirui::audio::{AudioBank, AudioCue, CueId, NoteEvent, Score, Waveform};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum SoundCue {
    WorldCrossing = 1,
    HoverEngage = 2,
    HoverDisengage = 3,
    LandingThud = 4,
    StyleBrush = 5,
    SurveyorPin = 6,
    LightningCrack = 7,
    CorkscrewChime = 8,
    CavernEcho = 9,
    InfernoRumble = 10,
    AbyssSonar = 11,
    SpaceShimmer = 12,
    CollisionBump = 13,
}

pub const fn cue_id(cue: SoundCue) -> CueId {
    CueId::new(cue as u16)
}

static CUES: &[AudioCue] = &[
    // Gentle pentatonic chime when crossing into a new world.
    AudioCue::new(
        cue_id(SoundCue::WorldCrossing),
        Score::new(
            1000,
            260,
            false,
            &[
                NoteEvent::new(0, 80, 62, 46, Waveform::Triangle),
                NoteEvent::new(65, 90, 69, 52, Waveform::Triangle),
                NoteEvent::new(135, 120, 74, 48, Waveform::Triangle),
            ],
        ),
    ),
    // Smooth rising harmonic hum as Stratos-GT wheels fold 90° into hover!
    AudioCue::new(
        cue_id(SoundCue::HoverEngage),
        Score::new(
            1000,
            220,
            false,
            &[
                NoteEvent::new(0, 70, 52, 42, Waveform::Triangle),
                NoteEvent::new(55, 80, 59, 48, Waveform::Triangle),
                NoteEvent::new(115, 100, 67, 50, Waveform::Square),
            ],
        ),
    ),
    // Descending hydraulic settle when wheels unfold below 20 km/h.
    AudioCue::new(
        cue_id(SoundCue::HoverDisengage),
        Score::new(
            1000,
            190,
            false,
            &[
                NoteEvent::new(0, 60, 64, 44, Waveform::Triangle),
                NoteEvent::new(55, 70, 57, 40, Waveform::Triangle),
                NoteEvent::new(115, 75, 50, 36, Waveform::Triangle),
            ],
        ),
    ),
    // Suspension compression thud after catching air over a crest.
    AudioCue::new(
        cue_id(SoundCue::LandingThud),
        Score::new(
            1000,
            130,
            false,
            &[
                NoteEvent::new(0, 48, 36, 68, Waveform::Noise),
                NoteEvent::new(22, 72, 31, 60, Waveform::Triangle),
            ],
        ),
    ),
    // Crisp paper-scroll swoosh on style switch.
    AudioCue::new(
        cue_id(SoundCue::StyleBrush),
        Score::new(
            1000,
            110,
            false,
            &[
                NoteEvent::new(0, 50, 68, 36, Waveform::Noise),
                NoteEvent::new(35, 65, 76, 38, Waveform::Triangle),
            ],
        ),
    ),
    // Engineering confirmation ping when placing a Surveyor route waypoint.
    AudioCue::new(
        cue_id(SoundCue::SurveyorPin),
        Score::new(
            1000,
            140,
            false,
            &[
                NoteEvent::new(0, 40, 74, 50, Waveform::Square),
                NoteEvent::new(50, 80, 81, 46, Waveform::Triangle),
            ],
        ),
    ),
    // Upside-Down distant red-cloud thunder crack.
    AudioCue::new(
        cue_id(SoundCue::LightningCrack),
        Score::new(
            1000,
            240,
            false,
            &[
                NoteEvent::new(0, 45, 56, 66, Waveform::Noise),
                NoteEvent::new(35, 195, 29, 54, Waveform::Noise),
            ],
        ),
    ),
    // Surreal low harmonic chord on corkscrew inversion.
    AudioCue::new(
        cue_id(SoundCue::CorkscrewChime),
        Score::new(
            1000,
            320,
            false,
            &[
                NoteEvent::new(0, 140, 45, 52, Waveform::Triangle),
                NoteEvent::new(80, 160, 52, 54, Waveform::Triangle),
                NoteEvent::new(150, 170, 58, 48, Waveform::Square),
            ],
        ),
    ),
    // Resonant crystal drip echo entering Cavern.
    AudioCue::new(
        cue_id(SoundCue::CavernEcho),
        Score::new(
            1000,
            300,
            false,
            &[
                NoteEvent::new(0, 75, 76, 48, Waveform::Triangle),
                NoteEvent::new(90, 95, 71, 36, Waveform::Triangle),
                NoteEvent::new(180, 110, 64, 26, Waveform::Triangle),
            ],
        ),
    ),
    // Deep volcanic sub-rumble entering Inferno.
    AudioCue::new(
        cue_id(SoundCue::InfernoRumble),
        Score::new(
            1000,
            310,
            false,
            &[
                NoteEvent::new(0, 180, 33, 64, Waveform::Noise),
                NoteEvent::new(40, 240, 38, 56, Waveform::Square),
            ],
        ),
    ),
    // Muffled bioluminescent sonar ping entering Abyss.
    AudioCue::new(
        cue_id(SoundCue::AbyssSonar),
        Score::new(
            1000,
            340,
            false,
            &[
                NoteEvent::new(0, 140, 57, 46, Waveform::Triangle),
                NoteEvent::new(140, 180, 52, 34, Waveform::Triangle),
            ],
        ),
    ),
    // High crystalline orbital shimmer entering Space.
    AudioCue::new(
        cue_id(SoundCue::SpaceShimmer),
        Score::new(
            1000,
            340,
            false,
            &[
                NoteEvent::new(0, 100, 79, 44, Waveform::Triangle),
                NoteEvent::new(85, 110, 86, 48, Waveform::Triangle),
                NoteEvent::new(175, 150, 91, 42, Waveform::Triangle),
            ],
        ),
    ),
    // Solid impact bump on off-road obstacle, traffic brush, or critter strike.
    AudioCue::new(
        cue_id(SoundCue::CollisionBump),
        Score::new(
            1000,
            150,
            false,
            &[
                NoteEvent::new(0, 55, 42, 74, Waveform::Noise),
                NoteEvent::new(20, 85, 34, 62, Waveform::Square),
            ],
        ),
    ),
];

static BANK: AudioBank = AudioBank::new(CUES);

pub fn bank() -> &'static AudioBank {
    &BANK
}
