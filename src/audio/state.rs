use super::{AudioBus, AudioOutputState, MIX_BUS_COUNT, MixBus};
use crate::core::reactive::Signal;

/// UI-facing snapshot of audio output and controls.
#[mirui::native(namespace = "mirui_audio")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioState {
    pub muted: bool,
    pub master_gain: u8,
    pub bus_gains: [u8; MIX_BUS_COUNT],
    pub output: AudioOutputState,
}

impl AudioState {
    pub const fn from_bus<const N: usize>(bus: &AudioBus<N>) -> Self {
        Self {
            muted: bus.is_muted(),
            master_gain: bus.master_gain(),
            bus_gains: bus.bus_gains(),
            output: bus.state(),
        }
    }
}

#[mirui::native]
impl AudioState {
    /// Returns the configured gain (`0..=255`) for `bus`.
    #[native(no_panic = "MixBus guarantees index() < MIX_BUS_COUNT")]
    pub const fn bus_gain(&self, bus: MixBus) -> u8 {
        self.bus_gains[bus.index()]
    }
}

/// Reactive audio state published by `AudioPlugin`.
#[mirui::native(opaque, namespace = "mirui_audio")]
#[derive(Clone)]
pub struct AudioStateSignal(Signal<AudioState>);

#[mirui::native]
impl AudioStateSignal {
    pub(crate) fn new(initial: AudioState) -> Self {
        Self(Signal::new(initial))
    }

    pub fn get(&self) -> AudioState {
        self.0.get()
    }

    pub fn get_untracked(&self) -> AudioState {
        self.0.get_untracked()
    }

    pub(crate) fn publish(&self, next: AudioState) -> bool {
        if self.0.get_untracked() == next {
            return false;
        }
        self.0.set(next);
        true
    }
}
