use super::*;
use crate::audio::{AudioCue, NoteEvent, Score, Waveform};

const TONE: CueId = CueId::new(1);
const LOOP: CueId = CueId::new(2);
static TONE_NOTES: [NoteEvent; 1] = [NoteEvent::new(0, 4, 69, 220, Waveform::Sine)];
static LOOP_NOTES: [NoteEvent; 1] = [NoteEvent::new(0, 1, 57, 180, Waveform::Triangle)];
static CUES: [AudioCue; 2] = [
    AudioCue::new(TONE, Score::new(100, 5, false, &TONE_NOTES)),
    AudioCue::new(LOOP, Score::new(10, 1, true, &LOOP_NOTES)),
];
static BANK: AudioBank = AudioBank::new(&CUES);

#[test]
fn mixer_generates_bounded_nonzero_pcm() {
    let mut mixer = AudioMixer::<4>::new(&BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: TONE,
            gain: 255,
        })
        .unwrap();
    let mut output = [0_i16; 256];
    mixer.render_stereo(&mut output);
    assert!(output.iter().any(|sample| *sample != 0));
    assert!(output.chunks_exact(2).all(|frame| frame[0] == frame[1]));
}

#[test]
fn looping_cue_is_idempotent_and_survives_wrap() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 1_000).unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: LOOP,
            gain: 255,
        })
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: LOOP,
            gain: 255,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 1);
    let mut output = [0_i16; 400];
    mixer.render_stereo(&mut output);
    assert_eq!(mixer.active_voice_count(), 1);
}

#[test]
fn mute_and_stop_are_immediate() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: LOOP,
            gain: 255,
        })
        .unwrap();
    mixer.apply(AudioCommand::SetMuted(true)).unwrap();
    let mut output = [1_i16; 64];
    mixer.render_mono(&mut output);
    assert!(output.iter().all(|sample| *sample == 0));
    mixer.apply(AudioCommand::StopAll).unwrap();
    assert_eq!(mixer.active_voice_count(), 0);
}

#[test]
fn unknown_cue_is_reported() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 8_000).unwrap();
    assert_eq!(
        mixer.apply(AudioCommand::Play {
            cue: CueId::new(99),
            gain: 255,
        }),
        Err(MixerError::UnknownCue(CueId::new(99)))
    );
}

#[test]
fn direct_tone_uses_fixed_voice_storage() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::Tone(AudioTone::new(
            72,
            Waveform::Triangle,
            40,
            210,
        )))
        .unwrap();
    let mut output = [0_i16; 128];
    mixer.render_mono(&mut output);
    assert!(output.iter().any(|sample| *sample != 0));
    let mut tail = [0_i16; 320];
    mixer.render_mono(&mut tail);
    assert_eq!(mixer.active_voice_count(), 0);
}

#[test]
fn direct_tone_delay_defers_pcm_without_allocating_another_voice() {
    let mut mixer = AudioMixer::<1>::new(&BANK, 1_000).unwrap();
    mixer
        .apply(AudioCommand::Tone(
            AudioTone::new(72, Waveform::Sine, 40, 210).with_delay_ms(20),
        ))
        .unwrap();
    let mut silence = [1_i16; 20];
    mixer.render_mono(&mut silence);
    assert!(silence.iter().all(|sample| *sample == 0));
    assert_eq!(mixer.active_voice_count(), 1);
    let mut output = [0_i16; 40];
    mixer.render_mono(&mut output);
    assert!(output.iter().any(|sample| *sample != 0));
    let mut release = [0_i16; 1];
    mixer.render_mono(&mut release);
    assert_eq!(mixer.active_voice_count(), 0);
}

#[test]
fn cue_and_direct_tone_occupy_distinct_voices() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::Tone(AudioTone::new(
            72,
            Waveform::Sine,
            100,
            180,
        )))
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: TONE,
            gain: 180,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 2);
}
