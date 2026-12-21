use super::*;

const A: CueId = CueId::new(1);
const B: CueId = CueId::new(2);

#[test]
fn queue_preserves_command_order() {
    let mut bus = AudioBus::<4>::new();
    assert!(bus.play(A));
    assert!(bus.play(B));
    assert_eq!(bus.pop(), Some(AudioCommand::Play { cue: A, gain: 255 }));
    assert_eq!(bus.pop(), Some(AudioCommand::Play { cue: B, gain: 255 }));
    assert_eq!(bus.pop(), None);
}

#[test]
fn priority_command_replaces_disposable_play_when_full() {
    let mut bus = AudioBus::<2>::new();
    bus.play(A);
    bus.play(B);
    assert!(bus.set_muted(true));
    assert_eq!(bus.saturation_count(), 1);
    assert_eq!(bus.pop(), Some(AudioCommand::Play { cue: B, gain: 255 }));
    assert_eq!(bus.pop(), Some(AudioCommand::SetMuted(true)));
}

#[test]
fn state_updates_coalesce_before_dispatch() {
    let mut bus = AudioBus::<2>::new();
    bus.set_master_gain(10);
    bus.set_master_gain(90);
    bus.set_muted(true);
    assert_eq!(bus.pending(), 2);
    assert_eq!(bus.pop(), Some(AudioCommand::SetMasterGain(90)));
    assert_eq!(bus.pop(), Some(AudioCommand::SetMuted(true)));
}

#[test]
fn zero_capacity_bus_fails_without_panicking() {
    let mut bus = AudioBus::<0>::new();
    assert!(!bus.play(A));
    assert_eq!(bus.saturation_count(), 1);
}

#[test]
fn rejected_control_commands_do_not_change_reported_state() {
    let mut bus = AudioBus::<0>::new();
    assert!(!bus.set_muted(true));
    assert!(!bus.is_muted());
    assert!(!bus.toggle_muted());
    assert!(!bus.is_muted());
    assert!(!bus.set_master_gain(64));
    assert_eq!(bus.master_gain(), 220);
    assert_eq!(bus.pending(), 0);
    assert_eq!(bus.saturation_count(), 3);
}

#[test]
fn one_slot_control_replaces_disposable_command_and_updates_state() {
    let mut bus = AudioBus::<1>::new();
    assert!(bus.play(A));
    assert!(bus.set_muted(true));
    assert!(bus.is_muted());
    assert_eq!(bus.pending(), 1);
    assert_eq!(bus.pop(), Some(AudioCommand::SetMuted(true)));
    assert_eq!(bus.saturation_count(), 1);
}

#[test]
fn direct_tones_share_the_bounded_command_queue() {
    let mut bus = AudioBus::<1>::new();
    let tone = AudioTone::new(69, super::super::Waveform::Sine, 120, 180);
    assert!(bus.tone(tone));
    assert!(!bus.tone(tone));
    assert_eq!(bus.saturation_count(), 1);
    assert_eq!(bus.pop(), Some(AudioCommand::Tone(tone)));
}

#[test]
fn mix_bus_clamps_out_of_range_and_tracks_per_bus_gains() {
    assert_eq!(MixBus::new(0), MixBus::SFX);
    assert_eq!(MixBus::new(1), MixBus::MUSIC);
    assert_eq!(MixBus::new(99).get(), (MIX_BUS_COUNT - 1) as u8);

    let mut bus = AudioBus::<4>::new();
    assert_eq!(bus.bus_gain(MixBus::MUSIC), 255);
    assert!(bus.set_bus_gain(MixBus::MUSIC, 64));
    assert!(bus.set_bus_gain(MixBus::MUSIC, 128));
    assert!(bus.set_bus_gain(MixBus::SFX, 200));
    assert_eq!(bus.bus_gain(MixBus::MUSIC), 128);
    assert_eq!(bus.bus_gain(MixBus::SFX), 200);
    // Same-bus gain coalesced, distinct bus preserved.
    assert_eq!(bus.pending(), 2);
    assert_eq!(
        bus.pop(),
        Some(AudioCommand::SetBusGain {
            bus: MixBus::MUSIC,
            gain: 128,
        })
    );
    assert_eq!(
        bus.pop(),
        Some(AudioCommand::SetBusGain {
            bus: MixBus::SFX,
            gain: 200,
        })
    );
}

#[test]
fn cue_gain_and_ducking_coalesce_by_target_and_outrank_disposable_plays() {
    let mut bus = AudioBus::<2>::new();
    assert!(bus.play_on(A, MixBus::SFX, 200, 64));
    assert!(bus.play_on(B, MixBus::MUSIC, 180, 200));
    let duck = DuckConfig::new(MixBus::VOICE, MixBus::SFX, 80, 4, 120);
    assert!(bus.set_ducking(duck));
    assert_eq!(bus.saturation_count(), 1);
    assert!(bus.clear_ducking(MixBus::SFX));
    // ClearDucking coalesced with SetDucking on the same target_bus.
    assert_eq!(bus.pending(), 2);
    assert_eq!(
        bus.pop(),
        Some(AudioCommand::PlayOn {
            cue: B,
            bus: MixBus::MUSIC,
            gain: 180,
            priority: 200,
        })
    );
    assert_eq!(
        bus.pop(),
        Some(AudioCommand::ClearDucking {
            target_bus: MixBus::SFX,
        })
    );

    assert!(bus.set_cue_gain(A, 40));
    assert!(bus.set_cue_gain(A, 160));
    assert_eq!(bus.pending(), 1);
    assert_eq!(
        bus.pop(),
        Some(AudioCommand::SetCueGain { cue: A, gain: 160 })
    );
}
