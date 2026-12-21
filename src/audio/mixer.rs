use super::{
    AudioBank, AudioCommand, AudioTone, CueId, DEFAULT_VOICE_PRIORITY, DuckConfig, MIX_BUS_COUNT,
    MixBus, Score, Waveform,
};

const DUCK_ONE: u32 = 1 << 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MixerError {
    InvalidSampleRate,
    UnknownCue(CueId),
}

#[derive(Clone, Copy)]
struct Voice {
    score: Option<&'static Score>,
    tone: Option<AudioTone>,
    cue: CueId,
    bus: MixBus,
    gain: u8,
    priority: u8,
    cursor: u64,
    note_index: usize,
    active_note: usize,
    phase: u32,
    noise: u32,
    serial: u32,
    delay: u64,
}

impl Voice {
    const EMPTY: Self = Self {
        score: None,
        tone: None,
        cue: CueId::new(0),
        bus: MixBus::SFX,
        gain: 0,
        priority: DEFAULT_VOICE_PRIORITY,
        cursor: 0,
        note_index: 0,
        active_note: usize::MAX,
        phase: 0,
        noise: 0x4f1b_9d23,
        serial: 0,
        delay: 0,
    };

    fn stop(&mut self) {
        *self = Self::EMPTY;
    }

    const fn is_active(&self) -> bool {
        self.score.is_some() || self.tone.is_some()
    }

    const fn is_looping(&self) -> bool {
        matches!(self.score, Some(score) if score.looping)
    }

    const fn is_audible(&self) -> bool {
        if let Some(tone) = self.tone {
            tone.gain > 0 && self.delay == 0
        } else if self.score.is_some() {
            self.gain > 0
        } else {
            false
        }
    }
}

#[derive(Clone, Copy)]
struct DuckState {
    config: Option<DuckConfig>,
    env: u32,
}

impl DuckState {
    const NONE: Self = Self {
        config: None,
        env: DUCK_ONE,
    };
}

pub struct AudioMixer<const V: usize = 8> {
    bank: &'static AudioBank,
    voices: [Voice; V],
    sample_rate: u32,
    master_gain: u8,
    bus_gains: [u8; MIX_BUS_COUNT],
    ducks: [DuckState; MIX_BUS_COUNT],
    muted: bool,
    serial: u32,
}

impl<const V: usize> AudioMixer<V> {
    pub fn new(bank: &'static AudioBank, sample_rate: u32) -> Result<Self, MixerError> {
        if sample_rate == 0 {
            return Err(MixerError::InvalidSampleRate);
        }
        Ok(Self {
            bank,
            voices: [Voice::EMPTY; V],
            sample_rate,
            master_gain: 220,
            bus_gains: [u8::MAX; MIX_BUS_COUNT],
            ducks: [DuckState::NONE; MIX_BUS_COUNT],
            muted: false,
            serial: 0,
        })
    }

    pub fn apply(&mut self, command: AudioCommand) -> Result<(), MixerError> {
        match command {
            AudioCommand::Play { cue, gain } => {
                self.play(cue, MixBus::SFX, gain, DEFAULT_VOICE_PRIORITY)
            }
            AudioCommand::PlayOn {
                cue,
                bus,
                gain,
                priority,
            } => self.play(cue, bus, gain, priority),
            AudioCommand::Tone(tone) => {
                self.play_tone(tone, MixBus::SFX, DEFAULT_VOICE_PRIORITY);
                Ok(())
            }
            AudioCommand::ToneOn {
                tone,
                bus,
                priority,
            } => {
                self.play_tone(tone, bus, priority);
                Ok(())
            }
            AudioCommand::Stop { cue } => {
                for voice in &mut self.voices {
                    if voice.score.is_some() && voice.cue == cue {
                        voice.stop();
                    }
                }
                Ok(())
            }
            AudioCommand::StopBus { bus } => {
                for voice in &mut self.voices {
                    if voice.is_active() && voice.bus == bus {
                        voice.stop();
                    }
                }
                Ok(())
            }
            AudioCommand::StopAll => {
                for voice in &mut self.voices {
                    voice.stop();
                }
                Ok(())
            }
            AudioCommand::SetMasterGain(gain) => {
                self.master_gain = gain;
                Ok(())
            }
            AudioCommand::SetBusGain { bus, gain } => {
                self.bus_gains[bus.index()] = gain;
                Ok(())
            }
            AudioCommand::SetCueGain { cue, gain } => {
                for voice in &mut self.voices {
                    if voice.score.is_some() && voice.cue == cue {
                        voice.gain = gain;
                    }
                }
                Ok(())
            }
            AudioCommand::SetDucking(config) => {
                let target = config.target_bus.index();
                if config.key_bus == config.target_bus {
                    self.ducks[target] = DuckState::NONE;
                } else {
                    self.ducks[target].config = Some(config);
                }
                Ok(())
            }
            AudioCommand::ClearDucking { target_bus } => {
                self.ducks[target_bus.index()] = DuckState::NONE;
                Ok(())
            }
            AudioCommand::SetMuted(muted) => {
                self.muted = muted;
                Ok(())
            }
        }
    }

    pub fn render_interleaved(&mut self, output: &mut [i16], channels: u8) {
        if channels == 0 {
            output.fill(0);
            return;
        }
        let channels = usize::from(channels);
        for frame in output.chunks_mut(channels) {
            let sample = self.next_sample();
            frame.fill(sample);
        }
    }

    pub fn render_stereo(&mut self, output: &mut [i16]) {
        self.render_interleaved(output, 2);
    }

    pub fn render_mono(&mut self, output: &mut [i16]) {
        self.render_interleaved(output, 1);
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|voice| voice.is_active()).count()
    }

    pub const fn bus_gain(&self, bus: MixBus) -> u8 {
        self.bus_gains[bus.index()]
    }

    fn play(&mut self, cue: CueId, bus: MixBus, gain: u8, priority: u8) -> Result<(), MixerError> {
        let score = &self.bank.cue(cue).ok_or(MixerError::UnknownCue(cue))?.score;
        if score.looping
            && self
                .voices
                .iter()
                .any(|voice| voice.score.is_some() && voice.cue == cue)
        {
            return Ok(());
        }
        let Some(slot) = self.voice_slot(priority) else {
            return Ok(());
        };
        self.serial = self.serial.wrapping_add(1);
        self.voices[slot] = Voice {
            score: Some(score),
            tone: None,
            cue,
            bus,
            gain,
            priority,
            cursor: 0,
            note_index: 0,
            active_note: usize::MAX,
            phase: 0,
            noise: 0x9e37_79b9 ^ u32::from(cue.get()),
            serial: self.serial,
            delay: 0,
        };
        Ok(())
    }

    fn play_tone(&mut self, tone: AudioTone, bus: MixBus, priority: u8) {
        let Some(slot) = self.voice_slot(priority) else {
            return;
        };
        self.serial = self.serial.wrapping_add(1);
        self.voices[slot] = Voice {
            score: None,
            tone: Some(tone),
            cue: CueId::new(0),
            bus,
            gain: u8::MAX,
            priority,
            cursor: 0,
            note_index: 0,
            active_note: 0,
            phase: 0,
            noise: 0x9e37_79b9 ^ self.serial,
            serial: self.serial,
            delay: u64::from(tone.delay_ms) * u64::from(self.sample_rate) / 1_000,
        };
    }

    fn voice_slot(&self, incoming_priority: u8) -> Option<usize> {
        self.voices
            .iter()
            .position(|voice| !voice.is_active())
            .or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .filter(|(_, voice)| voice.priority <= incoming_priority)
                    .min_by_key(|(_, voice)| (voice.priority, voice.is_looping(), voice.serial))
                    .map(|(index, _)| index)
            })
    }

    fn next_sample(&mut self) -> i16 {
        let mut bus_sums = [0_i64; MIX_BUS_COUNT];
        let mut bus_keyed = [false; MIX_BUS_COUNT];
        for voice in &mut self.voices {
            if !voice.is_active() {
                continue;
            }
            let bus = voice.bus.index();
            let audible = voice.is_audible();
            let sample = Self::voice_sample(voice, self.sample_rate);
            bus_sums[bus] += i64::from(sample);
            if audible && self.bus_gains[bus] > 0 && (sample != 0 || voice.is_active()) {
                bus_keyed[bus] = true;
            }
        }

        let mut mixed = 0_i64;
        for (bus, &sum) in bus_sums.iter().enumerate() {
            let duck = &mut self.ducks[bus];
            if let Some(config) = duck.config {
                let keyed = bus_keyed[config.key_bus.index()];
                let target = if keyed {
                    ((u64::from(config.floor_gain) * u64::from(DUCK_ONE) + 127) / 255) as u32
                } else {
                    DUCK_ONE
                };
                let ms = if target < duck.env {
                    config.attack_ms
                } else {
                    config.release_ms
                };
                if ms == 0 {
                    duck.env = target;
                } else {
                    let diff = i64::from(target) - i64::from(duck.env);
                    if diff != 0 {
                        let denom =
                            ((u64::from(ms) * u64::from(self.sample_rate)) / 3_000).max(1) as i64;
                        let step = diff / denom;
                        let step = if step == 0 { diff.signum() } else { step };
                        duck.env =
                            (i64::from(duck.env) + step).clamp(0, i64::from(DUCK_ONE)) as u32;
                    }
                }
            }
            let mut bus_sample = sum * i64::from(self.bus_gains[bus]) / 255;
            if duck.env < DUCK_ONE {
                bus_sample = (bus_sample * i64::from(duck.env >> 8)) >> 16;
            }
            mixed += bus_sample;
        }

        if self.muted {
            return 0;
        }
        let scaled = mixed * i64::from(self.master_gain) / 255;
        let magnitude = scaled.abs();
        let threshold = 12_000_i64;
        let compressed = if magnitude > threshold {
            threshold + (magnitude - threshold) / 4
        } else {
            magnitude
        };
        (scaled.signum() * compressed).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16
    }

    fn voice_sample(voice: &mut Voice, sample_rate: u32) -> i32 {
        if let Some(tone) = voice.tone {
            return Self::tone_sample(voice, tone, sample_rate);
        }
        let Some(score) = voice.score else {
            return 0;
        };
        if score.ticks_per_second == 0 || score.length_ticks == 0 || score.notes.is_empty() {
            voice.stop();
            return 0;
        }
        let length = Self::tick_sample(score.length_ticks, score.ticks_per_second, sample_rate);
        if voice.cursor >= length {
            if score.looping && length > 0 {
                voice.cursor %= length;
                voice.note_index = 0;
                voice.active_note = usize::MAX;
                voice.phase = 0;
            } else {
                voice.stop();
                return 0;
            }
        }
        while voice.note_index < score.notes.len() {
            let note = score.notes[voice.note_index];
            let end = Self::tick_sample(
                note.start_ticks.saturating_add(note.duration_ticks),
                score.ticks_per_second,
                sample_rate,
            );
            if voice.cursor < end {
                break;
            }
            voice.note_index += 1;
        }
        let mut output = 0;
        if let Some(note) = score.notes.get(voice.note_index).copied() {
            let start = Self::tick_sample(note.start_ticks, score.ticks_per_second, sample_rate);
            let end = Self::tick_sample(
                note.start_ticks.saturating_add(note.duration_ticks),
                score.ticks_per_second,
                sample_rate,
            );
            if voice.cursor >= start && voice.cursor < end {
                if voice.active_note != voice.note_index {
                    voice.active_note = voice.note_index;
                    voice.phase = 0;
                }
                let raw = Self::wave_sample(note.waveform, voice);
                let envelope = Self::envelope(voice.cursor - start, end - start, sample_rate);
                output = (i64::from(raw)
                    * i64::from(note.velocity)
                    * i64::from(voice.gain)
                    * i64::from(envelope)
                    / (255 * 255 * 32_767)) as i32;
                voice.phase = voice
                    .phase
                    .wrapping_add(Self::phase_increment(note.pitch, sample_rate));
            }
        }
        voice.cursor = voice.cursor.saturating_add(1);
        output
    }

    fn tone_sample(voice: &mut Voice, tone: AudioTone, sample_rate: u32) -> i32 {
        if voice.delay > 0 {
            voice.delay -= 1;
            return 0;
        }
        let duration = u64::from(tone.duration_ms) * u64::from(sample_rate) / 1_000;
        if duration == 0 || voice.cursor >= duration {
            voice.stop();
            return 0;
        }
        let raw = Self::wave_sample(tone.waveform, voice);
        let envelope = Self::tone_envelope(voice.cursor, duration, sample_rate);
        let output =
            i64::from(raw) * i64::from(tone.gain) * i64::from(envelope) / (255 * 32_767 * 5);
        voice.phase = voice
            .phase
            .wrapping_add(Self::phase_increment(tone.pitch, sample_rate));
        voice.cursor = voice.cursor.saturating_add(1);
        output as i32
    }

    fn tick_sample(tick: u16, ticks_per_second: u16, sample_rate: u32) -> u64 {
        u64::from(tick) * u64::from(sample_rate) / u64::from(ticks_per_second)
    }

    fn phase_increment(pitch: u8, sample_rate: u32) -> u32 {
        const MIDI_ZERO_MILLIHERTZ: [u32; 12] = [
            8_176, 8_662, 9_177, 9_723, 10_301, 10_914, 11_563, 12_250, 12_978, 13_750, 14_568,
            15_434,
        ];
        let octave = pitch / 12;
        let note = usize::from(pitch % 12);
        let frequency = u64::from(MIDI_ZERO_MILLIHERTZ[note]) << octave.min(15);
        ((frequency << 32) / (u64::from(sample_rate) * 1_000)).min(u64::from(u32::MAX)) as u32
    }

    fn wave_sample(waveform: Waveform, voice: &mut Voice) -> i32 {
        let phase = voice.phase;
        match waveform {
            Waveform::Sine => {
                let x = ((phase >> 16) as i32) - 32_768;
                4 * x * (32_768 - x.abs()) / 32_768
            }
            Waveform::Triangle => {
                let value = (phase >> 16) as i32;
                if value < 16_384 {
                    value * 2
                } else if value < 49_152 {
                    65_535 - value * 2
                } else {
                    value * 2 - 131_070
                }
            }
            Waveform::Square => {
                if phase & 0x8000_0000 == 0 {
                    24_000
                } else {
                    -24_000
                }
            }
            Waveform::Noise => {
                let mut noise = voice.noise;
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                voice.noise = noise;
                (noise >> 16) as i16 as i32
            }
        }
    }

    fn envelope(local: u64, duration: u64, sample_rate: u32) -> i32 {
        let attack = u64::from((sample_rate / 200).max(1));
        let release = u64::from((sample_rate / 40).max(1)).min(duration / 2);
        let attack_gain = ((local.min(attack) * 32_767) / attack) as i32;
        let remaining = duration.saturating_sub(local);
        let release_gain = (remaining.min(release) * 32_767)
            .checked_div(release)
            .unwrap_or(32_767) as i32;
        attack_gain.min(release_gain)
    }

    fn tone_envelope(local: u64, duration: u64, sample_rate: u32) -> i32 {
        let attack = u64::from((sample_rate / 125).max(1)).min(duration);
        let attack_gain = ((local.min(attack) * 32_767) / attack.max(1)) as i64;
        let remaining = duration.saturating_sub(local);
        let linear = (remaining * 32_767 / duration.max(1)) as i64;
        let decay = linear * linear / 32_767;
        attack_gain.min(decay) as i32
    }
}

#[cfg(test)]
#[path = "../../tests/unit/audio/mixer.rs"]
mod tests;
