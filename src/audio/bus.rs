use super::{AudioTone, CueId};

/// Fixed number of mix buses supported by [`super::AudioMixer`] and platform sinks.
pub const MIX_BUS_COUNT: usize = 8;

/// Default voice priority for [`AudioCommand::Play`] and [`AudioCommand::Tone`].
pub const DEFAULT_VOICE_PRIORITY: u8 = 128;

/// A mixer routing channel (`0..MIX_BUS_COUNT`).
///
/// Built-in constants name common channels ([`MixBus::SFX`], [`MixBus::MUSIC`],
/// [`MixBus::VOICE`], [`MixBus::UI`]); slots `4..8` are available for custom
/// submix or sidechain routing via [`MixBus::new`].
#[mirui::native(opaque, namespace = "mirui_audio")]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct MixBus(u8);

impl MixBus {
    pub const COUNT: usize = MIX_BUS_COUNT;
    pub const SFX: Self = Self(0);
    pub const MUSIC: Self = Self(1);
    pub const VOICE: Self = Self(2);
    pub const UI: Self = Self(3);

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[mirui::native]
impl MixBus {
    /// Creates a mix bus handle, clamping out-of-range indices to the last slot.
    pub const fn new(index: u8) -> Self {
        let clamped = if (index as usize) < MIX_BUS_COUNT {
            index
        } else {
            (MIX_BUS_COUNT - 1) as u8
        };
        Self(clamped)
    }

    pub const fn sfx() -> Self {
        Self::SFX
    }

    pub const fn music() -> Self {
        Self::MUSIC
    }

    pub const fn voice() -> Self {
        Self::VOICE
    }

    pub const fn ui() -> Self {
        Self::UI
    }

    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Sidechain ducking parameters: active audible voices on `key_bus` smoothly
/// lower `target_bus` down to `floor_gain` (`0..=255`).
///
/// `attack_ms` and `release_ms` express the ~95% settling times (`3 * tau`).
/// Passing `0` snaps instantaneously. Self-ducking (`key_bus == target_bus`)
/// is ignored.
#[mirui::native(namespace = "mirui_audio")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DuckConfig {
    pub key_bus: MixBus,
    pub target_bus: MixBus,
    pub floor_gain: u8,
    pub attack_ms: u16,
    pub release_ms: u16,
}

#[mirui::native]
impl DuckConfig {
    pub const fn new(
        key_bus: MixBus,
        target_bus: MixBus,
        floor_gain: u8,
        attack_ms: u16,
        release_ms: u16,
    ) -> Self {
        Self {
            key_bus,
            target_bus,
            floor_gain,
            attack_ms,
            release_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioCommand {
    Play {
        cue: CueId,
        gain: u8,
    },
    PlayOn {
        cue: CueId,
        bus: MixBus,
        gain: u8,
        priority: u8,
    },
    Tone(AudioTone),
    ToneOn {
        tone: AudioTone,
        bus: MixBus,
        priority: u8,
    },
    Stop {
        cue: CueId,
    },
    StopBus {
        bus: MixBus,
    },
    StopAll,
    SetMasterGain(u8),
    SetBusGain {
        bus: MixBus,
        gain: u8,
    },
    SetCueGain {
        cue: CueId,
        gain: u8,
    },
    SetDucking(DuckConfig),
    ClearDucking {
        target_bus: MixBus,
    },
    SetMuted(bool),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CoalesceKey {
    MasterGain,
    Muted,
    BusGain(MixBus),
    CueGain(CueId),
    Ducking(MixBus),
}

impl AudioCommand {
    const fn is_disposable(self) -> bool {
        matches!(
            self,
            Self::Play { .. } | Self::PlayOn { .. } | Self::Tone(_) | Self::ToneOn { .. }
        )
    }

    const fn coalesce_key(self) -> Option<CoalesceKey> {
        match self {
            Self::SetMasterGain(_) => Some(CoalesceKey::MasterGain),
            Self::SetMuted(_) => Some(CoalesceKey::Muted),
            Self::SetBusGain { bus, .. } => Some(CoalesceKey::BusGain(bus)),
            Self::SetCueGain { cue, .. } => Some(CoalesceKey::CueGain(cue)),
            Self::SetDucking(config) => Some(CoalesceKey::Ducking(config.target_bus)),
            Self::ClearDucking { target_bus } => Some(CoalesceKey::Ducking(target_bus)),
            _ => None,
        }
    }

    const fn is_priority(self) -> bool {
        !self.is_disposable()
    }
}

#[mirui::native(namespace = "mirui_audio")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AudioOutputState {
    #[default]
    Starting,
    Locked,
    Ready,
    Suspended,
    Failed,
    Stopped,
}

pub struct AudioBus<const N: usize = 32> {
    queue: [Option<AudioCommand>; N],
    head: usize,
    len: usize,
    muted: bool,
    master_gain: u8,
    bus_gains: [u8; MIX_BUS_COUNT],
    saturation_count: u32,
    failure_count: u32,
    state: AudioOutputState,
}

impl<const N: usize> Default for AudioBus<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> AudioBus<N> {
    pub const fn new() -> Self {
        Self {
            queue: [None; N],
            head: 0,
            len: 0,
            muted: false,
            master_gain: 220,
            bus_gains: [u8::MAX; MIX_BUS_COUNT],
            saturation_count: 0,
            failure_count: 0,
            state: AudioOutputState::Starting,
        }
    }

    pub fn play(&mut self, cue: CueId) -> bool {
        self.play_with_gain(cue, u8::MAX)
    }

    pub fn play_with_gain(&mut self, cue: CueId, gain: u8) -> bool {
        self.enqueue(AudioCommand::Play { cue, gain })
    }

    pub fn play_on(&mut self, cue: CueId, bus: MixBus, gain: u8, priority: u8) -> bool {
        self.enqueue(AudioCommand::PlayOn {
            cue,
            bus,
            gain,
            priority,
        })
    }

    pub fn tone(&mut self, tone: AudioTone) -> bool {
        self.enqueue(AudioCommand::Tone(tone))
    }

    pub fn tone_on(&mut self, tone: AudioTone, bus: MixBus, priority: u8) -> bool {
        self.enqueue(AudioCommand::ToneOn {
            tone,
            bus,
            priority,
        })
    }

    pub fn stop(&mut self, cue: CueId) -> bool {
        self.enqueue(AudioCommand::Stop { cue })
    }

    pub fn stop_bus(&mut self, bus: MixBus) -> bool {
        self.enqueue(AudioCommand::StopBus { bus })
    }

    pub fn stop_all(&mut self) -> bool {
        self.enqueue(AudioCommand::StopAll)
    }

    pub fn set_muted(&mut self, muted: bool) -> bool {
        let accepted = self.enqueue(AudioCommand::SetMuted(muted));
        if accepted {
            self.muted = muted;
        }
        accepted
    }

    pub fn toggle_muted(&mut self) -> bool {
        self.set_muted(!self.muted)
    }

    pub fn set_master_gain(&mut self, gain: u8) -> bool {
        let accepted = self.enqueue(AudioCommand::SetMasterGain(gain));
        if accepted {
            self.master_gain = gain;
        }
        accepted
    }

    pub fn set_bus_gain(&mut self, bus: MixBus, gain: u8) -> bool {
        let accepted = self.enqueue(AudioCommand::SetBusGain { bus, gain });
        if accepted {
            self.bus_gains[bus.index()] = gain;
        }
        accepted
    }

    pub fn set_cue_gain(&mut self, cue: CueId, gain: u8) -> bool {
        self.enqueue(AudioCommand::SetCueGain { cue, gain })
    }

    pub fn set_ducking(&mut self, config: DuckConfig) -> bool {
        self.enqueue(AudioCommand::SetDucking(config))
    }

    pub fn clear_ducking(&mut self, target_bus: MixBus) -> bool {
        self.enqueue(AudioCommand::ClearDucking { target_bus })
    }

    pub const fn is_muted(&self) -> bool {
        self.muted
    }

    pub const fn master_gain(&self) -> u8 {
        self.master_gain
    }

    pub const fn bus_gain(&self, bus: MixBus) -> u8 {
        self.bus_gains[bus.index()]
    }

    pub const fn pending(&self) -> usize {
        self.len
    }

    pub const fn saturation_count(&self) -> u32 {
        self.saturation_count
    }

    pub const fn failure_count(&self) -> u32 {
        self.failure_count
    }

    pub const fn state(&self) -> AudioOutputState {
        self.state
    }

    pub(crate) fn set_state(&mut self, state: AudioOutputState) {
        self.state = state;
    }

    pub(crate) fn record_failure(&mut self) {
        self.failure_count = self.failure_count.saturating_add(1);
        self.state = AudioOutputState::Failed;
    }

    pub(crate) fn pop(&mut self) -> Option<AudioCommand> {
        if self.len == 0 || N == 0 {
            return None;
        }
        let command = self.queue[self.head].take();
        self.head = (self.head + 1) % N;
        self.len -= 1;
        command
    }

    fn enqueue(&mut self, command: AudioCommand) -> bool {
        if N == 0 {
            self.saturation_count = self.saturation_count.saturating_add(1);
            return false;
        }
        if let Some(key) = command.coalesce_key() {
            for offset in (0..self.len).rev() {
                let index = (self.head + offset) % N;
                if self.queue[index].is_some_and(|queued| queued.coalesce_key() == Some(key)) {
                    self.queue[index] = Some(command);
                    return true;
                }
            }
        }
        if self.len == N {
            if command.is_priority()
                && let Some(offset) = (0..self.len).find(|offset| {
                    let index = (self.head + *offset) % N;
                    self.queue[index].is_some_and(AudioCommand::is_disposable)
                })
            {
                self.remove(offset);
            } else if command.is_priority() {
                let _ = self.pop();
            } else {
                self.saturation_count = self.saturation_count.saturating_add(1);
                return false;
            }
            self.saturation_count = self.saturation_count.saturating_add(1);
        }
        let tail = (self.head + self.len) % N;
        self.queue[tail] = Some(command);
        self.len += 1;
        true
    }

    fn remove(&mut self, offset: usize) {
        for current in offset..self.len - 1 {
            let from = (self.head + current + 1) % N;
            let to = (self.head + current) % N;
            self.queue[to] = self.queue[from].take();
        }
        let tail = (self.head + self.len - 1) % N;
        self.queue[tail] = None;
        self.len -= 1;
    }
}

#[cfg(test)]
#[path = "../../tests/unit/audio/bus.rs"]
mod tests;
