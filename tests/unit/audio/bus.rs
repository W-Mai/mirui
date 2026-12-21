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
