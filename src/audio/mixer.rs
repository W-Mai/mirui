use mirx::audio::QoaDecodeCursor;

use super::spectrum::SpectrumAnalyzer;
use super::{
    AudioBank, AudioClip, AudioCommand, AudioTone, ClipId, CueId, DEFAULT_VOICE_PRIORITY,
    DuckConfig, MAX_AUDIO_CLIPS, MIX_BUS_COUNT, MixBus, Score, Waveform,
};

const DUCK_ONE: u32 = 1 << 24;
const MAX_CLIP_VOICES: usize = 4;

#[derive(Clone)]
struct MixerClipSlot {
    generation: u16,
    clip: AudioClip,
}

#[derive(Clone)]
struct ClipVoice {
    clip: ClipId,
    bus: MixBus,
    gain: u8,
    priority: u8,
    looping: bool,
    serial: u64,
    cursor: QoaDecodeCursor,
    cur_sample: i16,
    next_sample: i16,
    has_next: bool,
    finished: bool,
    phase_fp: u32,
    step_fp: u32,
}

impl ClipVoice {
    #[allow(clippy::too_many_arguments)]
    fn start(
        clip_id: ClipId,
        clip: &AudioClip,
        bus: MixBus,
        gain: u8,
        rate_q8: u16,
        looping: bool,
        priority: u8,
        serial: u64,
        out_rate: u32,
    ) -> Option<Self> {
        let mut cursor = clip.cursor();
        let data = clip.qoa_bytes();
        let cur_sample = cursor.next_frame_mono(data)?;
        let next_opt = cursor.next_frame_mono(data);
        let (next_sample, has_next) = match next_opt {
            Some(s) => (s, true),
            None => (cur_sample, false),
        };
        let clamped_rate = u64::from(rate_q8.clamp(32, 2048)); // 0.125x .. 8.0x
        let step_fp = (((u64::from(clip.sample_rate()) << 8) * clamped_rate)
            / u64::from(out_rate.max(1)))
        .clamp(1, u64::from(u32::MAX)) as u32;
        Some(Self {
            clip: clip_id,
            bus,
            gain,
            priority,
            looping,
            serial,
            cursor,
            cur_sample,
            next_sample,
            has_next,
            finished: false,
            phase_fp: 0,
            step_fp,
        })
    }

    fn next_sample(&mut self, data: &[u8]) -> Option<i32> {
        if self.finished {
            return None;
        }
        let frac = (self.phase_fp & 0xFFFF) as i32;
        let a = i32::from(self.cur_sample);
        let b = i32::from(self.next_sample);
        let interp = a + (((b - a) * frac) >> 16);
        let out = (i64::from(interp) * i64::from(self.gain) / 255) as i32;

        self.phase_fp = self.phase_fp.saturating_add(self.step_fp);
        let advance = self.phase_fp >> 16;
        self.phase_fp &= 0xFFFF;

        for _ in 0..advance {
            if !self.has_next {
                if self.looping {
                    self.cursor.reset();
                    let Some(first) = self.cursor.next_frame_mono(data) else {
                        self.finished = true;
                        break;
                    };
                    self.cur_sample = first;
                    match self.cursor.next_frame_mono(data) {
                        Some(second) => {
                            self.next_sample = second;
                            self.has_next = true;
                        }
                        None => {
                            self.next_sample = first;
                            self.has_next = false;
                        }
                    }
                } else {
                    self.finished = true;
                    break;
                }
            } else {
                self.cur_sample = self.next_sample;
                match self.cursor.next_frame_mono(data) {
                    Some(s) => {
                        self.next_sample = s;
                    }
                    None => {
                        self.next_sample = self.cur_sample;
                        self.has_next = false;
                    }
                }
            }
        }
        Some(out)
    }
}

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
    serial: u64,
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
    clips: [Option<MixerClipSlot>; MAX_AUDIO_CLIPS],
    clip_voices: [Option<ClipVoice>; MAX_CLIP_VOICES],
    spectrum: SpectrumAnalyzer,
    sample_rate: u32,
    master_gain: u8,
    bus_gains: [u8; MIX_BUS_COUNT],
    ducks: [DuckState; MIX_BUS_COUNT],
    muted: bool,
    serial: u64,
}

impl<const V: usize> AudioMixer<V> {
    pub fn new(bank: &'static AudioBank, sample_rate: u32) -> Result<Self, MixerError> {
        if sample_rate == 0 {
            return Err(MixerError::InvalidSampleRate);
        }
        Ok(Self {
            bank,
            voices: [Voice::EMPTY; V],
            clips: core::array::from_fn(|_| None),
            clip_voices: core::array::from_fn(|_| None),
            spectrum: SpectrumAnalyzer::new(sample_rate),
            sample_rate,
            master_gain: 220,
            bus_gains: [u8::MAX; MIX_BUS_COUNT],
            ducks: [DuckState::NONE; MIX_BUS_COUNT],
            muted: false,
            serial: 0,
        })
    }

    /// Install or replace a validated dynamic QOA clip for generation-tagged `id`.
    pub fn load_clip(&mut self, id: ClipId, clip: AudioClip) {
        let slot = id.slot();
        if slot >= MAX_AUDIO_CLIPS || !id.is_valid() {
            return;
        }
        self.stop_clip_slot(slot);
        self.clips[slot] = Some(MixerClipSlot {
            generation: id.generation(),
            clip,
        });
    }

    /// Stop all voices referencing `id` and drop the clip bytes cleanly.
    pub fn unload_clip(&mut self, id: ClipId) {
        let slot = id.slot();
        if slot >= MAX_AUDIO_CLIPS {
            return;
        }
        if self.clips[slot]
            .as_ref()
            .is_some_and(|entry| entry.generation == id.generation())
        {
            self.stop_clip_slot(slot);
            self.clips[slot] = None;
        }
    }

    /// Latest 8-band `[u8; 8]` output spectrum packed as `u64::from_le_bytes`.
    #[inline]
    pub const fn spectrum_packed(&self) -> u64 {
        self.spectrum.packed()
    }

    fn stop_clip_slot(&mut self, slot: usize) {
        for voice in &mut self.clip_voices {
            if voice.as_ref().is_some_and(|v| v.clip.slot() == slot) {
                *voice = None;
            }
        }
    }

    pub fn apply(&mut self, command: AudioCommand) -> Result<(), MixerError> {
        match command {
            AudioCommand::Play {
                cue,
                bus,
                gain,
                priority,
            } => self.play(cue, bus, gain, priority),
            AudioCommand::Tone {
                tone,
                bus,
                priority,
            } => {
                self.play_tone(tone, bus, priority);
                Ok(())
            }
            AudioCommand::PlayClip {
                clip,
                bus,
                gain,
                rate_q8,
                looping,
                priority,
            } => {
                self.play_clip(clip, bus, gain, rate_q8, looping, priority);
                Ok(())
            }
            AudioCommand::StopClip { clip } => {
                for voice in &mut self.clip_voices {
                    if voice.as_ref().is_some_and(|v| v.clip == clip) {
                        *voice = None;
                    }
                }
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
                for voice in &mut self.clip_voices {
                    if voice.as_ref().is_some_and(|v| v.bus == bus) {
                        *voice = None;
                    }
                }
                Ok(())
            }
            AudioCommand::StopAll => {
                for voice in &mut self.voices {
                    voice.stop();
                }
                for voice in &mut self.clip_voices {
                    *voice = None;
                }
                self.spectrum.reset();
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
            + self.clip_voices.iter().filter(|v| v.is_some()).count()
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
            noise: 0x9e37_79b9 ^ (self.serial as u32),
            serial: self.serial,
            delay: u64::from(tone.delay_ms) * u64::from(self.sample_rate) / 1_000,
        };
    }

    fn play_clip(
        &mut self,
        clip_id: ClipId,
        bus: MixBus,
        gain: u8,
        rate_q8: u16,
        looping: bool,
        priority: u8,
    ) {
        let Some(slot_entry) = self
            .clips
            .get(clip_id.slot())
            .and_then(|s| s.as_ref())
            .filter(|s| s.generation == clip_id.generation())
        else {
            return;
        };
        if looping
            && self
                .clip_voices
                .iter()
                .flatten()
                .any(|v| v.clip == clip_id && v.looping)
        {
            return;
        }
        let target = self
            .clip_voices
            .iter()
            .position(Option::is_none)
            .or_else(|| {
                self.clip_voices
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, v)| v.as_ref().map(|voice| (idx, voice)))
                    .filter(|(_, voice)| voice.priority <= priority)
                    .min_by_key(|(_, voice)| (voice.priority, voice.looping, voice.serial))
                    .map(|(idx, _)| idx)
            });
        let Some(target) = target else {
            return;
        };
        self.serial = self.serial.wrapping_add(1);
        self.clip_voices[target] = ClipVoice::start(
            clip_id,
            &slot_entry.clip,
            bus,
            gain,
            rate_q8,
            looping,
            priority,
            self.serial,
            self.sample_rate,
        );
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
        for slot in &mut self.clip_voices {
            let Some(voice) = slot.as_mut() else {
                continue;
            };
            let Some(clip_entry) = self
                .clips
                .get(voice.clip.slot())
                .and_then(|s| s.as_ref())
                .filter(|s| s.generation == voice.clip.generation())
            else {
                *slot = None;
                continue;
            };
            let bus = voice.bus.index();
            let audible = voice.gain > 0;
            match voice.next_sample(clip_entry.clip.qoa_bytes()) {
                Some(sample) => {
                    bus_sums[bus] += i64::from(sample);
                    if audible && self.bus_gains[bus] > 0 {
                        bus_keyed[bus] = true;
                    }
                }
                None => {
                    *slot = None;
                }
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
            let _ = self.spectrum.push_sample(0);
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
        let out =
            (scaled.signum() * compressed).clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16;
        let _ = self.spectrum.push_sample(out);
        out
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
