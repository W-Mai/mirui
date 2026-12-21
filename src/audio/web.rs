use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, AudioScheduledSourceNode,
    DynamicsCompressorNode, GainNode, OscillatorNode, OscillatorType,
};

use super::{
    AudioBank, AudioCommand, AudioOutputState, AudioSink, AudioTone, CueId, DEFAULT_VOICE_PRIORITY,
    DuckConfig, MIX_BUS_COUNT, MixBus, Score, Waveform,
};

const NODE_CAPACITY: usize = 64;
const LOOP_CAPACITY: usize = 4;
const LOOKAHEAD_SECS: f64 = 0.35;

enum ScheduledSource {
    Oscillator(OscillatorNode),
    Noise(AudioBufferSourceNode),
}

impl ScheduledSource {
    fn stop(&self) {
        match self {
            Self::Oscillator(osc) => {
                let _ = osc.stop();
            }
            Self::Noise(buf) => {
                let _ = AudioScheduledSourceNode::stop(buf);
            }
        }
    }
}

struct ScheduledNode {
    cue: Option<CueId>,
    bus: MixBus,
    priority: u8,
    source: ScheduledSource,
    _env_gain: GainNode,
    cue_gain: GainNode,
    ends_at: f64,
}

#[derive(Clone, Copy)]
struct LoopSlot {
    cue: CueId,
    bus: MixBus,
    gain: u8,
    priority: u8,
    cycle_start: f64,
    next_note: usize,
}

struct BusNodes {
    user_gain: GainNode,
    duck_gain: GainNode,
}

pub struct WebAudioSink {
    bank: Option<&'static AudioBank>,
    context: Option<AudioContext>,
    master: Option<GainNode>,
    buses: [Option<BusNodes>; MIX_BUS_COUNT],
    compressor: Option<DynamicsCompressorNode>,
    noise_buffer: Option<AudioBuffer>,
    nodes: [Option<ScheduledNode>; NODE_CAPACITY],
    loops: [Option<LoopSlot>; LOOP_CAPACITY],
    master_gain: u8,
    bus_gains: [u8; MIX_BUS_COUNT],
    ducks: [Option<DuckConfig>; MIX_BUS_COUNT],
    key_until: [f64; MIX_BUS_COUNT],
    muted: bool,
    state: AudioOutputState,
}

impl Default for WebAudioSink {
    fn default() -> Self {
        Self::new()
    }
}

impl WebAudioSink {
    pub fn new() -> Self {
        Self {
            bank: None,
            context: None,
            master: None,
            buses: core::array::from_fn(|_| None),
            compressor: None,
            noise_buffer: None,
            nodes: core::array::from_fn(|_| None),
            loops: [None; LOOP_CAPACITY],
            master_gain: 220,
            bus_gains: [u8::MAX; MIX_BUS_COUNT],
            ducks: [None; MIX_BUS_COUNT],
            key_until: [0.0; MIX_BUS_COUNT],
            muted: false,
            state: AudioOutputState::Starting,
        }
    }

    fn build_noise_buffer(context: &AudioContext) -> Result<AudioBuffer, wasm_bindgen::JsValue> {
        let sample_rate = context.sample_rate().max(8_000.0);
        let length = (sample_rate as u32).max(8_000);
        let buffer = context.create_buffer(1, length, sample_rate)?;
        let mut samples = alloc::vec![0.0_f32; length as usize];
        let mut state: u32 = 0x9e37_79b9;
        for sample in &mut samples {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            *sample = f32::from((state >> 16) as i16) / 32_768.0;
        }
        buffer.copy_to_channel(&samples, 0)?;
        Ok(buffer)
    }

    fn ensure_context(&mut self) -> Result<(), wasm_bindgen::JsValue> {
        if self.context.is_some() {
            return Ok(());
        }
        let context = AudioContext::new()?;
        let master = context.create_gain()?;
        let compressor = context.create_dynamics_compressor()?;
        compressor.threshold().set_value(-14.0);
        compressor.knee().set_value(16.0);
        compressor.ratio().set_value(6.0);
        compressor.attack().set_value(0.004);
        compressor.release().set_value(0.18);
        master.connect_with_audio_node(&compressor)?;
        compressor.connect_with_audio_node(&context.destination())?;
        for bus in 0..MIX_BUS_COUNT {
            let user_gain = context.create_gain()?;
            let duck_gain = context.create_gain()?;
            user_gain
                .gain()
                .set_value(f32::from(self.bus_gains[bus]) / 255.0);
            duck_gain.gain().set_value(1.0);
            user_gain.connect_with_audio_node(&duck_gain)?;
            duck_gain.connect_with_audio_node(&master)?;
            self.buses[bus] = Some(BusNodes {
                user_gain,
                duck_gain,
            });
        }
        let noise_buffer = Self::build_noise_buffer(&context)?;
        self.context = Some(context);
        self.master = Some(master);
        self.compressor = Some(compressor);
        self.noise_buffer = Some(noise_buffer);
        self.apply_master_gain()?;
        Ok(())
    }

    fn observed_state(&self) -> AudioOutputState {
        match self.state {
            AudioOutputState::Locked | AudioOutputState::Ready => {
                if self
                    .context
                    .as_ref()
                    .is_some_and(|context| context.state() == AudioContextState::Running)
                {
                    AudioOutputState::Ready
                } else {
                    AudioOutputState::Locked
                }
            }
            state => state,
        }
    }

    fn refresh_state(&mut self) {
        self.state = self.observed_state();
    }

    fn apply_master_gain(&self) -> Result<(), wasm_bindgen::JsValue> {
        let (Some(context), Some(master)) = (&self.context, &self.master) else {
            return Ok(());
        };
        let gain = if self.muted {
            0.0
        } else {
            f32::from(self.master_gain) / 255.0
        };
        master
            .gain()
            .set_value_at_time(gain, context.current_time())?;
        Ok(())
    }

    fn apply_bus_gain(&self, bus: MixBus) -> Result<(), wasm_bindgen::JsValue> {
        let (Some(context), Some(nodes)) = (&self.context, &self.buses[bus.index()]) else {
            return Ok(());
        };
        let gain = f32::from(self.bus_gains[bus.index()]) / 255.0;
        nodes
            .user_gain
            .gain()
            .set_value_at_time(gain, context.current_time())?;
        Ok(())
    }

    fn trigger_ducking(
        &mut self,
        key_bus: MixBus,
        start: f64,
        end: f64,
    ) -> Result<(), wasm_bindgen::JsValue> {
        if self.bus_gains[key_bus.index()] == 0 {
            return Ok(());
        }
        let Some(context) = &self.context else {
            return Ok(());
        };
        let key_idx = key_bus.index();
        let prev_until = self.key_until[key_idx];
        let new_until = prev_until.max(end);
        self.key_until[key_idx] = new_until;
        let now = context.current_time();
        for target_idx in 0..MIX_BUS_COUNT {
            let Some(config) = self.ducks[target_idx] else {
                continue;
            };
            if config.key_bus != key_bus {
                continue;
            }
            let Some(nodes) = &self.buses[target_idx] else {
                continue;
            };
            let param = nodes.duck_gain.gain();
            let floor = f32::from(config.floor_gain) / 255.0;
            let attack_tau = (f64::from(config.attack_ms) / 3_000.0).max(0.0005);
            let release_tau = (f64::from(config.release_ms) / 3_000.0).max(0.0005);
            let attack_at = start.max(now);
            let _ = param.cancel_scheduled_values(attack_at);
            let _ = param.set_target_at_time(floor, attack_at, attack_tau);
            let _ = param.set_target_at_time(1.0, new_until.max(attack_at), release_tau);
        }
        Ok(())
    }

    fn reset_duck_gain(&self, target_bus: MixBus) -> Result<(), wasm_bindgen::JsValue> {
        let (Some(context), Some(nodes)) = (&self.context, &self.buses[target_bus.index()]) else {
            return Ok(());
        };
        let now = context.current_time();
        let param = nodes.duck_gain.gain();
        let _ = param.cancel_scheduled_values(now);
        param.set_value_at_time(1.0, now)?;
        Ok(())
    }

    fn allocate_node_slot(&mut self, incoming_priority: u8) -> Option<usize> {
        if let Some(slot) = self.nodes.iter().position(Option::is_none) {
            return Some(slot);
        }
        let victim = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, node)| node.as_ref().map(|n| (idx, n)))
            .filter(|(_, node)| node.priority <= incoming_priority)
            .min_by(|(_, a), (_, b)| {
                a.priority
                    .cmp(&b.priority)
                    .then_with(|| a.ends_at.total_cmp(&b.ends_at))
            })
            .map(|(idx, _)| idx)?;
        if let Some(old) = self.nodes[victim].take() {
            old.source.stop();
        }
        Some(victim)
    }

    fn schedule_cue(
        &mut self,
        cue: CueId,
        bus: MixBus,
        gain: u8,
        priority: u8,
        starts_at: f64,
    ) -> Result<f64, wasm_bindgen::JsValue> {
        let bank = self
            .bank
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("audio bank is not started"))?;
        let score = &bank
            .cue(cue)
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("unknown audio cue"))?
            .score;
        let tps = f64::from(score.ticks_per_second.max(1));
        let duration = f64::from(score.length_ticks) / tps;
        for note in score.notes {
            let start = starts_at + f64::from(note.start_ticks) / tps;
            let end = start + f64::from(note.duration_ticks) / tps;
            let _ = self.schedule_note(Some(cue), bus, gain, priority, *note, start, end)?;
        }
        if gain > 0 && duration > 0.0 {
            self.trigger_ducking(bus, starts_at, starts_at + duration)?;
        }
        Ok(duration)
    }

    #[allow(clippy::too_many_arguments)]
    fn schedule_note(
        &mut self,
        cue: Option<CueId>,
        bus: MixBus,
        cue_gain_u8: u8,
        priority: u8,
        note: super::NoteEvent,
        start: f64,
        end: f64,
    ) -> Result<bool, wasm_bindgen::JsValue> {
        let Some(slot) = self.allocate_node_slot(priority) else {
            return Ok(false);
        };
        let context = self
            .context
            .as_ref()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("audio context is locked"))?;
        let bus_input = self.buses[bus.index()]
            .as_ref()
            .map(|nodes| &nodes.user_gain)
            .or(self.master.as_ref())
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("audio bus gain is unavailable"))?;

        let env_gain = context.create_gain()?;
        let cue_gain = context.create_gain()?;
        cue_gain.gain().set_value(f32::from(cue_gain_u8) / 255.0);
        let peak = ((f32::from(note.velocity) / 255.0) * 0.24).max(0.0001);
        let duration = (end - start).max(0.001);
        let end = start + duration;
        let param = env_gain.gain();
        param.set_value_at_time(0.0001, start)?;
        if cue.is_some() {
            // Match AudioMixer::envelope: 5ms attack, sustain plateau, 25ms release (capped at dur/2).
            let attack = 0.005_f64.min(duration * 0.5);
            let release = 0.025_f64.min(duration * 0.5);
            let attack_end = start + attack;
            let release_start = (end - release).max(attack_end);
            param.linear_ramp_to_value_at_time(peak, attack_end)?;
            param.set_value_at_time(peak, release_start)?;
            param.linear_ramp_to_value_at_time(0.0001, end)?;
        } else {
            // Match AudioMixer::tone_envelope: 8ms attack followed by smooth decay.
            let attack_end = (start + 0.008).min(end);
            param.linear_ramp_to_value_at_time(peak, attack_end)?;
            param.exponential_ramp_to_value_at_time(0.0001, end)?;
        }
        env_gain.connect_with_audio_node(&cue_gain)?;
        cue_gain.connect_with_audio_node(bus_input)?;

        let source = match note.waveform {
            Waveform::Noise => {
                let noise = context.create_buffer_source()?;
                noise.set_buffer(self.noise_buffer.as_ref());
                noise.set_loop(true);
                noise.connect_with_audio_node(&env_gain)?;
                noise.start_with_when(start)?;
                AudioScheduledSourceNode::stop_with_when(&noise, end + 0.01)?;
                ScheduledSource::Noise(noise)
            }
            waveform => {
                let oscillator = context.create_oscillator()?;
                oscillator.set_type(match waveform {
                    Waveform::Sine => OscillatorType::Sine,
                    Waveform::Triangle => OscillatorType::Triangle,
                    Waveform::Square => OscillatorType::Square,
                    Waveform::Noise => unreachable!(),
                });
                let frequency = 440.0_f32 * 2.0_f32.powf((f32::from(note.pitch) - 69.0) / 12.0);
                oscillator.frequency().set_value(frequency);
                oscillator.connect_with_audio_node(&env_gain)?;
                oscillator.start_with_when(start)?;
                oscillator.stop_with_when(end + 0.01)?;
                ScheduledSource::Oscillator(oscillator)
            }
        };

        self.nodes[slot] = Some(ScheduledNode {
            cue,
            bus,
            priority,
            source,
            _env_gain: env_gain,
            cue_gain,
            ends_at: end + 0.02,
        });
        Ok(true)
    }

    fn schedule_tone(
        &mut self,
        tone: AudioTone,
        bus: MixBus,
        priority: u8,
    ) -> Result<(), wasm_bindgen::JsValue> {
        let context = self
            .context
            .as_ref()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("audio context is locked"))?;
        let start = context.current_time() + 0.006 + f64::from(tone.delay_ms) / 1_000.0;
        let end = start + f64::from(tone.duration_ms) / 1_000.0;
        let _ = self.schedule_note(
            None,
            bus,
            u8::MAX,
            priority,
            super::NoteEvent::new(0, 1, tone.pitch, tone.gain, tone.waveform),
            start,
            end,
        )?;
        if tone.gain > 0 && tone.duration_ms > 0 {
            self.trigger_ducking(bus, start, end)?;
        }
        Ok(())
    }

    fn cleanup(&mut self, now: f64) {
        for node in &mut self.nodes {
            if node.as_ref().is_some_and(|node| node.ends_at <= now) {
                *node = None;
            }
        }
    }

    fn pump_loops(&mut self) -> Result<(), wasm_bindgen::JsValue> {
        let (Some(bank), Some(context)) = (self.bank, &self.context) else {
            return Ok(());
        };
        let now = context.current_time();
        let horizon = now + LOOKAHEAD_SECS;
        self.cleanup(now);
        for index in 0..LOOP_CAPACITY {
            let Some(mut slot) = self.loops[index] else {
                continue;
            };
            let Some(cue) = bank.cue(slot.cue) else {
                self.loops[index] = None;
                continue;
            };
            let score = &cue.score;
            if score.notes.is_empty() || score.length_ticks == 0 {
                continue;
            }
            let tps = f64::from(score.ticks_per_second.max(1));
            let duration = (f64::from(score.length_ticks) / tps).max(0.05);
            if slot.cycle_start + duration < now {
                let missed = ((now - slot.cycle_start) / duration).floor();
                slot.cycle_start += missed * duration;
                slot.next_note = 0;
            }
            loop {
                if slot.next_note >= score.notes.len() {
                    slot.cycle_start += duration;
                    slot.next_note = 0;
                }
                let note = score.notes[slot.next_note];
                let start = slot.cycle_start + f64::from(note.start_ticks) / tps;
                if start > horizon {
                    break;
                }
                let end = start + f64::from(note.duration_ticks) / tps;
                if end <= now {
                    slot.next_note += 1;
                    continue;
                }
                if !self.schedule_note(
                    Some(slot.cue),
                    slot.bus,
                    slot.gain,
                    slot.priority,
                    note,
                    start,
                    end,
                )? {
                    // Node pool is full; retry from this exact note on the next tick.
                    break;
                }
                if slot.gain > 0 {
                    self.trigger_ducking(slot.bus, start, end)?;
                }
                slot.next_note += 1;
            }
            self.loops[index] = Some(slot);
        }
        Ok(())
    }

    fn stop_cue(&mut self, cue: CueId) {
        for slot in &mut self.loops {
            if slot.is_some_and(|slot| slot.cue == cue) {
                *slot = None;
            }
        }
        for node in &mut self.nodes {
            if node.as_ref().is_some_and(|node| node.cue == Some(cue))
                && let Some(active) = node.take()
            {
                active.source.stop();
            }
        }
    }

    fn stop_bus(&mut self, bus: MixBus) {
        for slot in &mut self.loops {
            if slot.is_some_and(|slot| slot.bus == bus) {
                *slot = None;
            }
        }
        for node in &mut self.nodes {
            if node.as_ref().is_some_and(|node| node.bus == bus)
                && let Some(active) = node.take()
            {
                active.source.stop();
            }
        }
    }

    fn set_cue_gain(&mut self, cue: CueId, gain: u8) -> Result<(), wasm_bindgen::JsValue> {
        for slot in self.loops.iter_mut().flatten() {
            if slot.cue == cue {
                slot.gain = gain;
            }
        }
        if let Some(context) = &self.context {
            let now = context.current_time();
            let linear = f32::from(gain) / 255.0;
            for node in self.nodes.iter().flatten() {
                if node.cue == Some(cue) {
                    node.cue_gain.gain().set_value_at_time(linear, now)?;
                }
            }
        }
        Ok(())
    }

    fn play(
        &mut self,
        cue: CueId,
        bus: MixBus,
        gain: u8,
        priority: u8,
    ) -> Result<(), wasm_bindgen::JsValue> {
        let bank = self
            .bank
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("audio bank is not started"))?;
        let score: &'static Score = &bank
            .cue(cue)
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("unknown audio cue"))?
            .score;
        let context = self
            .context
            .as_ref()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("audio context is locked"))?;
        let now = context.current_time() + 0.015;
        if score.looping {
            if self.loops.iter().flatten().any(|slot| slot.cue == cue) {
                return Ok(());
            }
            if let Some(slot) = self.loops.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(LoopSlot {
                    cue,
                    bus,
                    gain,
                    priority,
                    cycle_start: now,
                    next_note: 0,
                });
                self.pump_loops()?;
            }
        } else {
            self.schedule_cue(cue, bus, gain, priority, now)?;
        }
        Ok(())
    }
}

impl AudioSink for WebAudioSink {
    type Error = wasm_bindgen::JsValue;

    fn start(&mut self, bank: &'static AudioBank) -> Result<(), Self::Error> {
        self.bank = Some(bank);
        self.state = AudioOutputState::Locked;
        Ok(())
    }

    fn unlock(&mut self) -> Result<(), Self::Error> {
        self.ensure_context()?;
        if let Some(context) = &self.context {
            let _ = context.resume()?;
        }
        self.state = AudioOutputState::Locked;
        self.refresh_state();
        Ok(())
    }

    fn update(&mut self) -> Result<(), Self::Error> {
        self.refresh_state();
        if self.state == AudioOutputState::Ready {
            self.pump_loops()?;
        }
        Ok(())
    }

    fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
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
                self.schedule_tone(tone, MixBus::SFX, DEFAULT_VOICE_PRIORITY)
            }
            AudioCommand::ToneOn {
                tone,
                bus,
                priority,
            } => self.schedule_tone(tone, bus, priority),
            AudioCommand::Stop { cue } => {
                self.stop_cue(cue);
                Ok(())
            }
            AudioCommand::StopBus { bus } => {
                self.stop_bus(bus);
                Ok(())
            }
            AudioCommand::StopAll => {
                for slot in &mut self.loops {
                    *slot = None;
                }
                for node in &mut self.nodes {
                    if let Some(active) = node.take() {
                        active.source.stop();
                    }
                }
                Ok(())
            }
            AudioCommand::SetMasterGain(gain) => {
                self.master_gain = gain;
                self.apply_master_gain()
            }
            AudioCommand::SetBusGain { bus, gain } => {
                self.bus_gains[bus.index()] = gain;
                self.apply_bus_gain(bus)
            }
            AudioCommand::SetCueGain { cue, gain } => self.set_cue_gain(cue, gain),
            AudioCommand::SetDucking(config) => {
                let target = config.target_bus.index();
                if config.key_bus == config.target_bus {
                    self.ducks[target] = None;
                    self.reset_duck_gain(config.target_bus)?;
                } else {
                    self.ducks[target] = Some(config);
                }
                Ok(())
            }
            AudioCommand::ClearDucking { target_bus } => {
                self.ducks[target_bus.index()] = None;
                self.reset_duck_gain(target_bus)
            }
            AudioCommand::SetMuted(muted) => {
                self.muted = muted;
                self.apply_master_gain()
            }
        }
    }

    fn suspend(&mut self) {
        if let Some(context) = &self.context {
            let _ = context.suspend();
        }
        self.state = AudioOutputState::Suspended;
    }

    fn resume(&mut self) -> Result<(), Self::Error> {
        if let Some(context) = &self.context {
            let _ = context.resume()?;
            self.state = AudioOutputState::Locked;
            self.refresh_state();
        } else {
            self.state = AudioOutputState::Locked;
        }
        Ok(())
    }

    fn stop(&mut self) {
        let _ = self.submit(AudioCommand::StopAll);
        if let Some(context) = self.context.take() {
            let _ = context.close();
        }
        self.master = None;
        for bus in &mut self.buses {
            *bus = None;
        }
        self.compressor = None;
        self.noise_buffer = None;
        self.key_until = [0.0; MIX_BUS_COUNT];
        self.state = AudioOutputState::Stopped;
    }

    fn state(&self) -> AudioOutputState {
        self.observed_state()
    }
}
