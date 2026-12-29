use ::core::cell::RefCell;
use alloc::rc::{Rc, Weak};
use alloc::string::String;

use super::clip::{ClipOp, ClipRegistry};
use super::{
    AudioBus, AudioClip, AudioCommand, AudioOutputState, AudioSpectrum, AudioSpectrumSignal,
    AudioState, AudioStateSignal, AudioTone, ClipId, CueId, DEFAULT_VOICE_PRIORITY, DuckConfig,
    MixBus,
};
use crate::core::model::{BindType, BindingOwner, SharedValue};
use crate::types::Fixed;

trait AudioControl {
    fn submit(&self, command: AudioCommand) -> bool;
    fn state(&self) -> AudioState;
    fn state_signal(&self) -> AudioStateSignal;
    fn spectrum(&self) -> AudioSpectrum;
    fn spectrum_signal(&self) -> AudioSpectrumSignal;
    fn bus_gain(&self, bus: MixBus) -> u8;
    fn register_clip(&self, name: Option<String>, clip: AudioClip) -> Option<ClipId>;
    fn unregister_clip(&self, id: ClipId) -> bool;
    fn find_clip_by_name(&self, name: &str) -> Option<ClipId>;
}

/// A shared command entry point for the audio output installed on an app.
#[mirui::native(opaque, resource, namespace = "mirui_audio")]
#[derive(Clone)]
pub struct AudioHandle(Weak<dyn AudioControl>);

#[mirui::native]
impl AudioHandle {
    pub fn play(&self, cue: CueId) -> bool {
        self.submit(AudioCommand::play(cue))
    }

    pub fn play_with_gain(&self, cue: CueId, gain: u8) -> bool {
        self.play_on(cue, MixBus::SFX, gain, DEFAULT_VOICE_PRIORITY)
    }

    pub fn play_on_bus(&self, cue: CueId, bus: MixBus) -> bool {
        self.play_on(cue, bus, u8::MAX, DEFAULT_VOICE_PRIORITY)
    }

    pub fn play_on(&self, cue: CueId, bus: MixBus, gain: u8, priority: u8) -> bool {
        self.submit(AudioCommand::Play {
            cue,
            bus,
            gain,
            priority,
        })
    }

    pub fn tone(&self, tone: AudioTone) -> bool {
        self.submit(AudioCommand::tone(tone))
    }

    pub fn tone_on_bus(&self, tone: AudioTone, bus: MixBus) -> bool {
        self.tone_on(tone, bus, DEFAULT_VOICE_PRIORITY)
    }

    pub fn tone_on(&self, tone: AudioTone, bus: MixBus, priority: u8) -> bool {
        self.submit(AudioCommand::Tone {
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

    /// Map a human-perceptual volume percentage (`0..=100`) onto linear mixer
    /// gain (`0..=255`) using Stevens' Power Law (`50%` ≈ `-10 dB`, half perceived loudness).
    pub fn perceptual_gain(percent: u8) -> u8 {
        super::perceptual_volume_gain(percent)
    }

    /// Set master volume using a human-perceptual `0..=100` slider mapped via
    /// Stevens' Power Law ([`super::perceptual_volume_gain`]) so `50%` sounds
    /// half as loud as `100%`.
    pub fn set_master_volume_percent(&self, percent: u8) -> bool {
        self.set_master_gain(super::perceptual_volume_gain(percent))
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

    /// Look up a bundled or named dynamic QOA clip by asset name.
    pub fn clip_by_name(&self, name: &str) -> Option<ClipId> {
        self.0
            .upgrade()
            .and_then(|control| control.find_clip_by_name(name))
    }

    /// Play a registered QOA clip at normal speed (`1.0x`) on [`MixBus::SFX`].
    pub fn play_clip(&self, clip: ClipId) -> bool {
        self.play_clip_on(
            clip,
            MixBus::SFX,
            u8::MAX,
            Fixed::ONE,
            false,
            DEFAULT_VOICE_PRIORITY,
        )
    }

    /// Play a registered QOA clip with a custom playback rate multiplier (`Fixed`, e.g. `1.25x`).
    pub fn play_clip_with_rate(&self, clip: ClipId, rate: Fixed) -> bool {
        self.play_clip_on(
            clip,
            MixBus::SFX,
            u8::MAX,
            rate,
            false,
            DEFAULT_VOICE_PRIORITY,
        )
    }

    /// Play a registered QOA clip with explicit bus, gain, playback rate, loop, and priority.
    pub fn play_clip_on(
        &self,
        clip: ClipId,
        bus: MixBus,
        gain: u8,
        rate: Fixed,
        looping: bool,
        priority: u8,
    ) -> bool {
        if !clip.is_valid() {
            return false;
        }
        let rate_q8 = rate.to_bits().clamp(32, 2048) as u16;
        self.submit(AudioCommand::PlayClip {
            clip,
            bus,
            gain,
            rate_q8,
            looping,
            priority,
        })
    }

    /// Play a named bundled QOA clip (such as `assets::audio::CHIME`) at normal speed.
    pub fn play_named_clip(&self, name: &str) -> bool {
        self.clip_by_name(name)
            .is_some_and(|clip| self.play_clip(clip))
    }

    /// Play a named bundled QOA clip with a custom playback rate multiplier.
    pub fn play_named_clip_with_rate(&self, name: &str, rate: Fixed) -> bool {
        self.clip_by_name(name)
            .is_some_and(|clip| self.play_clip_with_rate(clip, rate))
    }

    /// Stop all voices currently playing `clip`.
    pub fn stop_clip(&self, clip: ClipId) -> bool {
        self.submit(AudioCommand::StopClip { clip })
    }

    /// Unload a registered QOA clip, stopping active voices before dropping its bytes.
    pub fn unload_clip(&self, clip: ClipId) -> bool {
        self.0
            .upgrade()
            .is_some_and(|control| control.unregister_clip(clip))
    }

    /// Returns the latest 8-band output spectrum snapshot.
    pub fn spectrum(&self) -> AudioSpectrum {
        self.0
            .upgrade()
            .map_or_else(AudioSpectrum::default, |control| control.spectrum())
    }

    /// Returns the reactive 8-band spectrum signal for visualizers.
    pub fn spectrum_signal(&self) -> Option<AudioSpectrumSignal> {
        self.0.upgrade().map(|control| control.spectrum_signal())
    }

    fn submit(&self, command: AudioCommand) -> bool {
        self.0
            .upgrade()
            .is_some_and(|control| control.submit(command))
    }
}

impl AudioHandle {
    /// Register a validated [`AudioClip`] (optionally associated with a lookup name).
    pub fn register_clip(&self, name: Option<String>, clip: AudioClip) -> Option<ClipId> {
        self.0
            .upgrade()
            .and_then(|control| control.register_clip(name, clip))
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
    clips: RefCell<ClipRegistry>,
    state: AudioStateSignal,
    spectrum: AudioSpectrumSignal,
}

impl<const N: usize> SharedAudioCore<N> {
    pub(crate) fn new(bus: AudioBus<N>) -> Rc<Self> {
        let state = AudioStateSignal::new(AudioState::from_bus(&bus));
        let spectrum = AudioSpectrumSignal::new(AudioSpectrum::default());
        Rc::new(Self {
            bus: RefCell::new(bus),
            clips: RefCell::new(ClipRegistry::new()),
            state,
            spectrum,
        })
    }

    pub(crate) fn handle(core: &Rc<Self>) -> AudioHandle {
        let erased: Rc<dyn AudioControl> = core.clone();
        AudioHandle(Rc::downgrade(&erased))
    }

    pub(crate) fn state_signal(&self) -> AudioStateSignal {
        self.state.clone()
    }

    pub(crate) fn spectrum_signal(&self) -> AudioSpectrumSignal {
        self.spectrum.clone()
    }

    pub(crate) fn publish_spectrum(&self, packed: u64) {
        self.spectrum.publish(AudioSpectrum::from_packed(packed));
    }

    pub(crate) fn drain_clip_ops(&self, visit: impl FnMut(ClipOp)) {
        self.clips.borrow_mut().drain_ops(visit);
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
        let accepted = self.bus.borrow_mut().submit(command);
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

    fn spectrum(&self) -> AudioSpectrum {
        self.spectrum.get_untracked()
    }

    fn spectrum_signal(&self) -> AudioSpectrumSignal {
        self.spectrum.clone()
    }

    fn bus_gain(&self, bus: MixBus) -> u8 {
        self.bus.borrow().bus_gain(bus)
    }

    fn register_clip(&self, name: Option<String>, clip: AudioClip) -> Option<ClipId> {
        self.clips.borrow_mut().register(name, clip)
    }

    fn unregister_clip(&self, id: ClipId) -> bool {
        self.clips.borrow_mut().unregister(id)
    }

    fn find_clip_by_name(&self, name: &str) -> Option<ClipId> {
        self.clips.borrow().find_by_name(name)
    }
}
