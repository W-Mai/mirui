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
    mixer.apply(AudioCommand::play(TONE)).unwrap();
    let mut output = [0_i16; 256];
    mixer.render_stereo(&mut output);
    assert!(output.iter().any(|sample| *sample != 0));
    assert!(output.chunks_exact(2).all(|frame| frame[0] == frame[1]));
}

#[test]
fn looping_cue_is_idempotent_and_survives_wrap() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 1_000).unwrap();
    mixer.apply(AudioCommand::play(LOOP)).unwrap();
    mixer.apply(AudioCommand::play(LOOP)).unwrap();
    assert_eq!(mixer.active_voice_count(), 1);
    let mut output = [0_i16; 400];
    mixer.render_stereo(&mut output);
    assert_eq!(mixer.active_voice_count(), 1);
}

#[test]
fn mute_and_stop_are_immediate() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 8_000).unwrap();
    mixer.apply(AudioCommand::play(LOOP)).unwrap();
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
        mixer.apply(AudioCommand::play(CueId::new(99))),
        Err(MixerError::UnknownCue(CueId::new(99)))
    );
}

#[test]
fn direct_tone_uses_fixed_voice_storage() {
    let mut mixer = AudioMixer::<2>::new(&BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::tone(AudioTone::new(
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
        .apply(AudioCommand::tone(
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
        .apply(AudioCommand::tone(AudioTone::new(
            72,
            Waveform::Sine,
            100,
            180,
        )))
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: TONE,
            bus: MixBus::SFX,
            gain: 180,
            priority: DEFAULT_VOICE_PRIORITY,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 2);
}

const KEY_CUE: CueId = CueId::new(3);
static KEY_NOTES: [NoteEvent; 1] = [NoteEvent::new(0, 10, 69, 255, Waveform::Square)];
static LONG_NOTES: [NoteEvent; 1] = [NoteEvent::new(0, 20, 60, 220, Waveform::Square)];
static EXT_CUES: [AudioCue; 3] = [
    AudioCue::new(TONE, Score::new(100, 20, false, &LONG_NOTES)),
    AudioCue::new(LOOP, Score::new(10, 1, true, &LOOP_NOTES)),
    AudioCue::new(KEY_CUE, Score::new(100, 10, false, &KEY_NOTES)),
];
static EXT_BANK: AudioBank = AudioBank::new(&EXT_CUES);

fn rms(samples: &[i16]) -> i64 {
    if samples.is_empty() {
        return 0;
    }
    let sum: i128 = samples.iter().map(|&s| i128::from(s) * i128::from(s)).sum();
    let mean = (sum / samples.len() as i128) as u64;
    mean.isqrt() as i64
}

#[test]
fn set_bus_gain_and_set_cue_gain_apply_immediately_to_active_voices() {
    let mut full = AudioMixer::<4>::new(&EXT_BANK, 8_000).unwrap();
    let mut scaled = AudioMixer::<4>::new(&EXT_BANK, 8_000).unwrap();

    for m in [&mut full, &mut scaled] {
        m.apply(AudioCommand::Play {
            cue: LOOP,
            bus: MixBus::MUSIC,
            gain: 120,
            priority: 200,
        })
        .unwrap();
    }
    // Advance past attack transient.
    let mut warmup = [0_i16; 128];
    full.render_mono(&mut warmup);
    scaled.render_mono(&mut warmup);

    // Half bus gain takes effect live on the next sample without restarting the loop.
    scaled
        .apply(AudioCommand::SetBusGain {
            bus: MixBus::MUSIC,
            gain: 128,
        })
        .unwrap();
    let mut a = [0_i16; 256];
    let mut b = [0_i16; 256];
    full.render_mono(&mut a);
    scaled.render_mono(&mut b);
    let r_full = rms(&a);
    let r_half = rms(&b);
    assert!(r_full > 1_000, "unexpected silent reference: {r_full}");
    assert!(
        (r_half * 2 - r_full).abs() < r_full / 12,
        "expected ~0.5x bus gain: full={r_full}, half={r_half}"
    );

    // Live SetCueGain mutes the playing loop immediately.
    scaled
        .apply(AudioCommand::SetCueGain { cue: LOOP, gain: 0 })
        .unwrap();
    let mut muted = [1_i16; 64];
    scaled.render_mono(&mut muted);
    assert!(muted.iter().all(|&s| s == 0));
    assert_eq!(scaled.active_voice_count(), 1);
}

#[test]
fn voice_priority_protects_higher_priority_voices_from_stealing() {
    let mut mixer = AudioMixer::<2>::new(&EXT_BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: TONE,
            bus: MixBus::VOICE,
            gain: 255,
            priority: 220,
        })
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: KEY_CUE,
            bus: MixBus::MUSIC,
            gain: 255,
            priority: 200,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 2);

    // Lower-priority SFX cannot steal either voice.
    mixer
        .apply(AudioCommand::Play {
            cue: LOOP,
            bus: MixBus::SFX,
            gain: 255,
            priority: 64,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 2);
    // Stop VOICE and MUSIC -> if LOOP had stolen a slot, SFX would still be active.
    mixer
        .apply(AudioCommand::StopBus { bus: MixBus::VOICE })
        .unwrap();
    mixer
        .apply(AudioCommand::StopBus { bus: MixBus::MUSIC })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 0);

    // Equal or higher priority steals the lowest-priority voice first.
    mixer
        .apply(AudioCommand::Play {
            cue: TONE,
            bus: MixBus::VOICE,
            gain: 255,
            priority: 240,
        })
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: KEY_CUE,
            bus: MixBus::SFX,
            gain: 255,
            priority: 100,
        })
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: LOOP,
            bus: MixBus::MUSIC,
            gain: 255,
            priority: 150,
        })
        .unwrap();
    // VOICE (priority 240) survived; SFX (priority 100) was stolen by MUSIC (priority 150).
    mixer
        .apply(AudioCommand::StopBus { bus: MixBus::SFX })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 2);
    mixer
        .apply(AudioCommand::StopBus { bus: MixBus::VOICE })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 1);
}

#[test]
fn sidechain_ducking_attenuates_target_and_releases_smoothly_without_allocating() {
    for sample_rate in [8_000_u32, 48_000_u32] {
        let mut ducked = AudioMixer::<4>::new(&EXT_BANK, sample_rate).unwrap();
        let mut dry = AudioMixer::<4>::new(&EXT_BANK, sample_rate).unwrap();
        let mut key_only = AudioMixer::<4>::new(&EXT_BANK, sample_rate).unwrap();

        let cfg = DuckConfig::new(MixBus::VOICE, MixBus::SFX, 80, 4, 90);
        ducked.apply(AudioCommand::SetDucking(cfg)).unwrap();

        // Start a steady SFX loop on both mixers (gain 100 to stay below soft-knee limiter).
        for m in [&mut ducked, &mut dry] {
            m.apply(AudioCommand::Play {
                cue: LOOP,
                bus: MixBus::SFX,
                gain: 100,
                priority: 128,
            })
            .unwrap();
        }
        // Silent key (gain 0) must NOT duck.
        ducked
            .apply(AudioCommand::Play {
                cue: KEY_CUE,
                bus: MixBus::VOICE,
                gain: 0,
                priority: 200,
            })
            .unwrap();
        let ms_samples = |ms: usize| (ms * sample_rate as usize) / 1_000;
        let mut a = alloc::vec![0_i16; ms_samples(40)];
        let mut b = alloc::vec![0_i16; ms_samples(40)];
        ducked.render_mono(&mut a);
        dry.render_mono(&mut b);
        assert_eq!(a, b, "silent key cue must not trigger ducking");

        // Now trigger audible key on VOICE (100ms duration).
        for m in [&mut ducked, &mut key_only] {
            m.apply(AudioCommand::StopBus { bus: MixBus::VOICE })
                .unwrap();
            m.apply(AudioCommand::Play {
                cue: KEY_CUE,
                bus: MixBus::VOICE,
                gain: 60,
                priority: 220,
            })
            .unwrap();
        }
        let mut mix_buf = alloc::vec![0_i16; ms_samples(260)];
        let mut dry_buf = alloc::vec![0_i16; ms_samples(260)];
        let mut key_buf = alloc::vec![0_i16; ms_samples(260)];
        let allocs = crate::test_support::tracked_allocations(|| {
            ducked.render_mono(&mut mix_buf);
            dry.render_mono(&mut dry_buf);
            key_only.render_mono(&mut key_buf);
        });
        assert_eq!(allocs, 0);

        let residual_rms = |start_ms: usize, end_ms: usize| -> (i64, i64) {
            let s = ms_samples(start_ms);
            let e = ms_samples(end_ms);
            let mut sub = alloc::vec![0_i16; e - s];
            for i in 0..(e - s) {
                sub[i] = (i32::from(mix_buf[s + i]) - i32::from(key_buf[s + i])) as i16;
            }
            (rms(&sub), rms(&dry_buf[s..e]))
        };

        // During key hold (20..90ms), SFX should sit near floor_gain/255 ≈ 31%.
        let (hold_ducked, hold_dry) = residual_rms(20, 90);
        assert!(hold_dry > 500);
        let hold_pct = hold_ducked * 100 / hold_dry;
        assert!(
            (25..=38).contains(&hold_pct),
            "sr={sample_rate}: expected ~31% during hold, got {hold_pct}% ({hold_ducked}/{hold_dry})"
        );

        // After key ends + release (210..255ms), SFX should recover close to 100%.
        let (rel_ducked, rel_dry) = residual_rms(210, 255);
        let rel_pct = rel_ducked * 100 / rel_dry;
        assert!(
            rel_pct >= 94,
            "sr={sample_rate}: expected >=94% after release, got {rel_pct}%"
        );
    }
}

#[test]
fn self_ducking_is_ignored_and_clear_ducking_restores_full_gain() {
    let mut mixer = AudioMixer::<2>::new(&EXT_BANK, 8_000).unwrap();
    mixer
        .apply(AudioCommand::SetDucking(DuckConfig::new(
            MixBus::SFX,
            MixBus::SFX,
            10,
            0,
            0,
        )))
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: LOOP,
            bus: MixBus::SFX,
            gain: 200,
            priority: 128,
        })
        .unwrap();
    let mut buf = [0_i16; 256];
    mixer.render_mono(&mut buf);
    assert!(rms(&buf) > 1_000, "self-ducking must not attenuate bus");

    mixer
        .apply(AudioCommand::SetDucking(DuckConfig::new(
            MixBus::VOICE,
            MixBus::SFX,
            0,
            0,
            500,
        )))
        .unwrap();
    mixer
        .apply(AudioCommand::Play {
            cue: KEY_CUE,
            bus: MixBus::VOICE,
            gain: 200,
            priority: 200,
        })
        .unwrap();
    let mut step = [0_i16; 16];
    mixer.render_mono(&mut step);
    mixer
        .apply(AudioCommand::StopBus { bus: MixBus::VOICE })
        .unwrap();
    mixer
        .apply(AudioCommand::ClearDucking {
            target_bus: MixBus::SFX,
        })
        .unwrap();
    let mut after = [0_i16; 256];
    mixer.render_mono(&mut after);
    assert!(
        rms(&after) > 1_000,
        "ClearDucking must restore full bus gain immediately"
    );
}

#[test]
fn qoa_clip_resamples_populates_spectrum_and_unloads_safely_without_allocating() {
    let mut pcm = alloc::vec::Vec::with_capacity(2_400);
    let period = 24_000u32 / 440;
    for i in 0..2_400u32 {
        let phase = ((i % period) * 65_536) / period;
        let x = (phase as i32) - 32_768;
        let s =
            (4i64 * i64::from(x) * i64::from(32_768 - x.abs()) / 32_768 * 20_000 / 32_768) as i16;
        pcm.push(s);
    }
    let mirx = mirx::audio::encode_audio_mirx(&pcm, 1, 24_000).expect("encode_audio_mirx");
    let clip = crate::audio::AudioClip::from_mirx(&mirx, &mirx::reader::PayloadLimits::EMBEDDED)
        .expect("load AudioClip");
    let id_v1 = crate::audio::ClipId::from_parts(0, 1);
    let stale_id = crate::audio::ClipId::from_parts(0, 99);

    let mut mixer = AudioMixer::<4>::new(&EXT_BANK, 16_000).unwrap();
    mixer.load_clip(id_v1, clip);

    // Stale generation must be ignored silently.
    mixer
        .apply(AudioCommand::PlayClip {
            clip: stale_id,
            bus: MixBus::SFX,
            gain: 255,
            rate_q8: 256,
            looping: false,
            priority: 128,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 0);

    // Play 24 kHz clip on 16 kHz sink at 1.25x speed (`rate_q8 = 320`), verifying 0 heap allocs.
    mixer
        .apply(AudioCommand::PlayClip {
            clip: id_v1,
            bus: MixBus::SFX,
            gain: 255,
            rate_q8: 320,
            looping: false,
            priority: 128,
        })
        .unwrap();
    assert_eq!(mixer.active_voice_count(), 1);

    let mut out = [0_i16; 1024];
    let allocs = crate::test_support::tracked_allocations(|| {
        mixer.render_mono(&mut out);
    });
    assert_eq!(allocs, 0, "QOA streaming playback must allocate 0 bytes");
    assert!(rms(&out) > 4_000, "QOA clip output should be full-scale");

    let spec = crate::audio::AudioSpectrum::from_packed(mixer.spectrum_packed());
    assert!(
        spec.peak() > 20,
        "8-band spectrum must respond to active QOA audio: {spec:?}"
    );

    // Unloading stops the active voice immediately and silences subsequent output.
    mixer.unload_clip(id_v1);
    assert_eq!(mixer.active_voice_count(), 0);
    let mut silent = [0_i16; 256];
    mixer.render_mono(&mut silent);
    assert!(silent.iter().all(|&s| s == 0));
}

#[test]
fn spectrum_analyzer_converges_to_exact_zero_after_negative_signal_and_one_sample_clip_emits() {
    use crate::audio::{AudioClip, AudioCommand, ClipId, MixBus};

    // 1. Regression for P1-1: negative PCM followed by silence must decay spectrum_packed() to exact 0.
    let neg_pcm = [-12_000_i16; 600];
    let neg_mirx = mirx::audio::encode_audio_mirx(&neg_pcm, 1, 24_000).expect("encode neg QOA");
    let neg_clip = AudioClip::from_mirx(&neg_mirx, &mirx::reader::PayloadLimits::HOST).unwrap();
    let id = ClipId::from_parts(0, 1);
    let mut mixer = AudioMixer::<4>::new(&EXT_BANK, 24_000).unwrap();
    mixer.load_clip(id, neg_clip);
    mixer
        .apply(AudioCommand::PlayClip {
            clip: id,
            bus: MixBus::SFX,
            gain: 255,
            rate_q8: 256,
            looping: false,
            priority: 128,
        })
        .unwrap();
    let mut buf = [0_i16; 512];
    mixer.render_mono(&mut buf);
    assert_ne!(mixer.spectrum_packed(), 0, "active audio excites spectrum");
    mixer.unload_clip(id);
    for _ in 0..80 {
        mixer.render_mono(&mut buf);
    }
    assert_eq!(
        mixer.spectrum_packed(),
        0,
        "spectrum must converge strictly to 0 in silence (got 0x{:016x})",
        mixer.spectrum_packed()
    );

    // 2. Regression for P1-4: 1-sample non-looping clip must emit its sample before terminating.
    let one_pcm = [16_000_i16; 1];
    let one_mirx =
        mirx::audio::encode_audio_mirx(&one_pcm, 1, 24_000).expect("encode 1-sample QOA");
    let one_clip = AudioClip::from_mirx(&one_mirx, &mirx::reader::PayloadLimits::HOST).unwrap();
    let id2 = ClipId::from_parts(1, 1);
    mixer.load_clip(id2, one_clip);
    mixer
        .apply(AudioCommand::PlayClip {
            clip: id2,
            bus: MixBus::SFX,
            gain: 255,
            rate_q8: 256,
            looping: false,
            priority: 128,
        })
        .unwrap();
    let mut one_out = [0_i16; 8];
    mixer.render_mono(&mut one_out);
    assert!(
        one_out[0] > 4_000,
        "1-sample clip must emit non-zero first sample: {one_out:?}"
    );
    assert_eq!(mixer.active_voice_count(), 0);
}

#[test]
fn audio_clip_from_mirx_honors_host_limits_above_embedded_cap() {
    use crate::audio::AudioClip;

    // 1.4M samples mono @ 24 kHz -> QOA > 560 KB (exceeds EMBEDDED 512 KB, within HOST 8 MB).
    let pcm = vec![0_i16; 1_400_000];
    let mirx_bytes = mirx::audio::encode_audio_mirx(&pcm, 1, 24_000).expect("encode large QOA");
    assert!(
        mirx_bytes.len() > mirx::reader::PayloadLimits::EMBEDDED.max_audio_bytes(),
        "fixture must exceed EMBEDDED audio limit"
    );
    assert!(
        AudioClip::from_mirx(&mirx_bytes, &mirx::reader::PayloadLimits::EMBEDDED).is_err(),
        "EMBEDDED limit must reject >512 KB audio"
    );
    let clip = AudioClip::from_mirx(&mirx_bytes, &mirx::reader::PayloadLimits::HOST)
        .expect("HOST limit must accept >512 KB audio");
    assert_eq!(clip.sample_count(), 1_400_000);
}
