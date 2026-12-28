use core::convert::Infallible;

use super::{AudioBank, AudioClip, AudioCommand, AudioOutputState, ClipId};

pub trait AudioSink {
    type Error;

    fn start(&mut self, bank: &'static AudioBank) -> Result<(), Self::Error>;

    fn unlock(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn update(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error>;

    /// Install or replace a validated dynamic QOA clip for generation-tagged `id`.
    fn load_clip(&mut self, _id: ClipId, _clip: AudioClip) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Stop all voices referencing `id` and release the clip storage cleanly.
    fn unload_clip(&mut self, _id: ClipId) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Latest 8-band `[u8; 8]` spectrum snapshot packed as `u64::from_le_bytes`.
    fn spectrum_packed(&self) -> u64 {
        0
    }

    fn suspend(&mut self) {}

    fn resume(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn stop(&mut self) {}

    fn state(&self) -> AudioOutputState {
        AudioOutputState::Ready
    }
}

#[derive(Default)]
pub struct SilentAudioSink {
    state: AudioOutputState,
}

impl AudioSink for SilentAudioSink {
    type Error = Infallible;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        self.state = AudioOutputState::Ready;
        Ok(())
    }

    fn submit(&mut self, _command: AudioCommand) -> Result<(), Self::Error> {
        Ok(())
    }

    fn suspend(&mut self) {
        self.state = AudioOutputState::Suspended;
    }

    fn resume(&mut self) -> Result<(), Self::Error> {
        self.state = AudioOutputState::Ready;
        Ok(())
    }

    fn stop(&mut self) {
        self.state = AudioOutputState::Stopped;
    }

    fn state(&self) -> AudioOutputState {
        self.state
    }
}
