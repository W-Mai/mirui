use alloc::rc::{Rc, Weak};
use core::cell::RefCell;

use super::{
    AudioBus, AudioCommand, AudioOutputState, AudioState, AudioStateSignal, AudioTone, CueId,
    DuckConfig, MixBus,
};
use crate::core::model::{BindType, BindingOwner, SharedValue};

trait AudioControl {
    fn submit(&self, command: AudioCommand) -> bool;
    fn state(&self) -> AudioState;
    fn state_signal(&self) -> AudioStateSignal;
    fn bus_gain(&self, bus: MixBus) -> u8;
}

/// A shared command entry point for the audio output installed on an app.
#[mirui::native(opaque, resource, namespace = "mirui_audio")]
#[derive(Clone)]
pub struct AudioHandle(Weak<dyn AudioControl>);

#[mirui::native]
impl AudioHandle {
    pub fn play(&self, cue: CueId) -> bool {
        self.submit(AudioCommand::Play { cue, gain: u8::MAX })
    }

    pub fn play_with_gain(&self, cue: CueId, gain: u8) -> bool {
        self.submit(AudioCommand::Play { cue, gain })
    }

    pub fn play_on(&self, cue: CueId, bus: MixBus, gain: u8, priority: u8) -> bool {
        self.submit(AudioCommand::PlayOn {
            cue,
            bus,
            gain,
            priority,
        })
    }

    pub fn tone(&self, tone: AudioTone) -> bool {
        self.submit(AudioCommand::Tone(tone))
    }

    pub fn tone_on(&self, tone: AudioTone, bus: MixBus, priority: u8) -> bool {
        self.submit(AudioCommand::ToneOn {
            tone,
            bus,
            priority,
        })
    }

    pub fn stop(&self, cue: CueId) -> bool {
        self.submit(AudioCommand::Stop { cue })
    }

    pub fn stop_bus(&self, bus: MixBus) -> bool {
        self.submit(AudioCommand::StopBus { bus })
    }

    pub fn stop_all(&self) -> bool {
        self.submit(AudioCommand::StopAll)
    }

    pub fn set_muted(&self, muted: bool) -> bool {
        self.submit(AudioCommand::SetMuted(muted))
    }

    pub fn toggle_muted(&self) -> bool {
        self.state()
            .is_some_and(|state| self.set_muted(!state.muted))
    }

    pub fn set_master_gain(&self, gain: u8) -> bool {
        self.submit(AudioCommand::SetMasterGain(gain))
    }

    pub fn set_bus_gain(&self, bus: MixBus, gain: u8) -> bool {
        self.submit(AudioCommand::SetBusGain { bus, gain })
    }

    pub fn bus_gain(&self, bus: MixBus) -> Option<u8> {
        self.0.upgrade().map(|control| control.bus_gain(bus))
    }

    pub fn set_cue_gain(&self, cue: CueId, gain: u8) -> bool {
        self.submit(AudioCommand::SetCueGain { cue, gain })
    }

    pub fn set_ducking(&self, config: DuckConfig) -> bool {
        self.submit(AudioCommand::SetDucking(config))
    }

    pub fn clear_ducking(&self, target_bus: MixBus) -> bool {
        self.submit(AudioCommand::ClearDucking { target_bus })
    }

    pub fn state(&self) -> Option<AudioState> {
        self.0.upgrade().map(|control| control.state())
    }

    /// Returns the reactive state source for properties that follow audio changes.
    ///
    /// Call [`AudioStateSignal::get`] while evaluating a reactive property to subscribe.
    /// Returns `None` after the owning app is dropped.
    pub fn state_signal(&self) -> Option<AudioStateSignal> {
        self.0.upgrade().map(|control| control.state_signal())
    }

    fn submit(&self, command: AudioCommand) -> bool {
        self.0
            .upgrade()
            .is_some_and(|control| control.submit(command))
    }
}

impl BindType for AudioHandle {
    type Shared = Self;
}

impl SharedValue for AudioHandle {
    fn binding_owner(&self) -> BindingOwner {
        BindingOwner::unbound()
    }
}

pub(crate) struct SharedAudioCore<const N: usize> {
    bus: RefCell<AudioBus<N>>,
    state: AudioStateSignal,
}

impl<const N: usize> SharedAudioCore<N> {
    pub(crate) fn new(bus: AudioBus<N>) -> Rc<Self> {
        let state = AudioStateSignal::new(AudioState::from_bus(&bus));
        Rc::new(Self {
            bus: RefCell::new(bus),
            state,
        })
    }

    pub(crate) fn handle(core: &Rc<Self>) -> AudioHandle {
        let erased: Rc<dyn AudioControl> = core.clone();
        AudioHandle(Rc::downgrade(&erased))
    }

    pub(crate) fn state_signal(&self) -> AudioStateSignal {
        self.state.clone()
    }

    pub(crate) fn set_output_state(&self, state: AudioOutputState) {
        self.bus.borrow_mut().set_state(state);
        self.publish_state();
    }

    pub(crate) fn record_failure(&self) {
        self.bus.borrow_mut().record_failure();
        self.publish_state();
    }

    pub(crate) fn pop(&self) -> Option<AudioCommand> {
        self.bus.borrow_mut().pop()
    }

    fn publish_state(&self) {
        let state = AudioState::from_bus(&self.bus.borrow());
        self.state.publish(state);
    }
}

impl<const N: usize> AudioControl for SharedAudioCore<N> {
    fn submit(&self, command: AudioCommand) -> bool {
        let accepted = {
            let mut bus = self.bus.borrow_mut();
            match command {
                AudioCommand::Play { cue, gain } => bus.play_with_gain(cue, gain),
                AudioCommand::PlayOn {
                    cue,
                    bus: mix_bus,
                    gain,
                    priority,
                } => bus.play_on(cue, mix_bus, gain, priority),
                AudioCommand::Tone(tone) => bus.tone(tone),
                AudioCommand::ToneOn {
                    tone,
                    bus: mix_bus,
                    priority,
                } => bus.tone_on(tone, mix_bus, priority),
                AudioCommand::Stop { cue } => bus.stop(cue),
                AudioCommand::StopBus { bus: mix_bus } => bus.stop_bus(mix_bus),
                AudioCommand::StopAll => bus.stop_all(),
                AudioCommand::SetMasterGain(gain) => bus.set_master_gain(gain),
                AudioCommand::SetBusGain { bus: mix_bus, gain } => bus.set_bus_gain(mix_bus, gain),
                AudioCommand::SetCueGain { cue, gain } => bus.set_cue_gain(cue, gain),
                AudioCommand::SetDucking(config) => bus.set_ducking(config),
                AudioCommand::ClearDucking { target_bus } => bus.clear_ducking(target_bus),
                AudioCommand::SetMuted(muted) => bus.set_muted(muted),
            }
        };
        if accepted {
            self.publish_state();
        }
        accepted
    }

    fn state(&self) -> AudioState {
        AudioState::from_bus(&self.bus.borrow())
    }

    fn state_signal(&self) -> AudioStateSignal {
        self.state.clone()
    }

    fn bus_gain(&self, bus: MixBus) -> u8 {
        self.bus.borrow().bus_gain(bus)
    }
}
