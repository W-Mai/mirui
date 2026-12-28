//! Cross-platform audio sink backed by `cpal` (CoreAudio on macOS/iOS,
//! AAudio/Oboe on Android, WASAPI on Windows, ALSA/JACK on Linux).
//!
//! Reuses [`AudioMixer`] so multi-bus routing, voice priority, live gain
//! updates, and sidechain ducking match the software synthesizer note for note
//! without allocating inside the real-time audio callback.

use alloc::format;
use alloc::string::String;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, SizedSample, Stream, StreamConfig};

use super::{
    AudioBank, AudioClip, AudioCommand, AudioMixer, AudioOutputState, AudioSink, ClipId,
    SpectrumBridge,
};

const RT_CHUNK_SAMPLES: usize = 1024;

fn build_converted_stream<T, F>(
    device: &Device,
    config: StreamConfig,
    mixer: Arc<Mutex<AudioMixer<16>>>,
    spectrum: Arc<SpectrumBridge>,
    channels: u8,
    silence: T,
    convert: F,
) -> Result<Stream, String>
where
    T: SizedSample + Copy + Send + 'static,
    F: Fn(i16) -> T + Send + 'static,
{
    let chunk_len = (RT_CHUNK_SAMPLES / usize::from(channels)).max(1) * usize::from(channels);
    device
        .build_output_stream(
            config,
            move |out: &mut [T], _| {
                let mut scratch = [0_i16; RT_CHUNK_SAMPLES];
                if let Ok(mut guard) = mixer.lock() {
                    for chunk in out.chunks_mut(chunk_len) {
                        let buf = &mut scratch[..chunk.len()];
                        guard.render_interleaved(buf, channels);
                        for (dst, &src) in chunk.iter_mut().zip(buf.iter()) {
                            *dst = convert(src);
                        }
                    }
                    spectrum.store(guard.spectrum_packed());
                } else {
                    out.fill(silence);
                }
            },
            |error| {
                crate::warn!(target: "mirui::audio::cpal", "audio stream error: {error}");
            },
            None,
        )
        .map_err(|error| format!("build audio output stream: {error}"))
}

/// Audio sink powered by `cpal`, driving a 16-voice [`AudioMixer`].
pub struct CpalAudioSink {
    stream: Option<Stream>,
    mixer: Option<Arc<Mutex<AudioMixer<16>>>>,
    spectrum: Arc<SpectrumBridge>,
    state: AudioOutputState,
}

impl Default for CpalAudioSink {
    fn default() -> Self {
        Self::new()
    }
}

impl CpalAudioSink {
    pub fn new() -> Self {
        Self {
            stream: None,
            mixer: None,
            spectrum: Arc::new(SpectrumBridge::new()),
            state: AudioOutputState::Starting,
        }
    }

    fn start_inner(&mut self, bank: &'static AudioBank) -> Result<(), String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| String::from("no default audio output device"))?;
        let supported = device
            .default_output_config()
            .map_err(|error| format!("default audio output config: {error}"))?;
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let channels = config.channels.clamp(1, u16::from(u8::MAX)) as u8;
        let sample_rate = config.sample_rate.max(1);
        let mixer = Arc::new(Mutex::new(
            AudioMixer::<16>::new(bank, sample_rate)
                .map_err(|error| format!("audio mixer init error: {error:?}"))?,
        ));
        let stream = match sample_format {
            SampleFormat::I16 => build_converted_stream(
                &device,
                config,
                Arc::clone(&mixer),
                Arc::clone(&self.spectrum),
                channels,
                0_i16,
                |s| s,
            ),
            SampleFormat::F32 => build_converted_stream(
                &device,
                config,
                Arc::clone(&mixer),
                Arc::clone(&self.spectrum),
                channels,
                0.0_f32,
                |src| f32::from(src) * (1.0 / 32_768.0),
            ),
            SampleFormat::U16 => build_converted_stream(
                &device,
                config,
                Arc::clone(&mixer),
                Arc::clone(&self.spectrum),
                channels,
                32_768_u16,
                |src| (i32::from(src) + 32_768) as u16,
            ),
            other => {
                return Err(format!("unsupported cpal sample format: {other:?}"));
            }
        }?;

        self.mixer = Some(mixer);
        self.stream = Some(stream);
        self.resume()
    }
}

impl AudioSink for CpalAudioSink {
    type Error = String;

    fn start(&mut self, bank: &'static AudioBank) -> Result<(), Self::Error> {
        if let Err(error) = self.start_inner(bank) {
            self.stream = None;
            self.mixer = None;
            self.state = AudioOutputState::Failed;
            return Err(error);
        }
        Ok(())
    }

    fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
        let Some(mixer) = &self.mixer else {
            return Err(String::from("cpal audio device is not started"));
        };
        let mut guard = mixer
            .lock()
            .map_err(|_| String::from("cpal audio mixer lock poisoned"))?;
        guard
            .apply(command)
            .map_err(|error| format!("audio mixer error: {error:?}"))
    }

    fn load_clip(&mut self, id: ClipId, clip: AudioClip) -> Result<(), Self::Error> {
        let Some(mixer) = &self.mixer else {
            return Ok(());
        };
        let mut guard = mixer
            .lock()
            .map_err(|_| String::from("cpal audio mixer lock poisoned"))?;
        guard.load_clip(id, clip);
        Ok(())
    }

    fn unload_clip(&mut self, id: ClipId) -> Result<(), Self::Error> {
        let Some(mixer) = &self.mixer else {
            return Ok(());
        };
        let mut guard = mixer
            .lock()
            .map_err(|_| String::from("cpal audio mixer lock poisoned"))?;
        guard.unload_clip(id);
        Ok(())
    }

    fn spectrum_packed(&self) -> u64 {
        self.spectrum.load()
    }

    fn suspend(&mut self) {
        if let Some(stream) = &self.stream {
            let _ = stream.pause();
        }
        self.state = AudioOutputState::Suspended;
    }

    fn resume(&mut self) -> Result<(), Self::Error> {
        let Some(stream) = &self.stream else {
            return Err(String::from("cpal audio device is not started"));
        };
        stream
            .play()
            .map_err(|error| format!("resume cpal audio stream: {error}"))?;
        self.state = AudioOutputState::Ready;
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(stream) = self.stream.take() {
            let _ = stream.pause();
        }
        if let Some(mixer) = self.mixer.take()
            && let Ok(mut guard) = mixer.lock()
        {
            let _ = guard.apply(AudioCommand::StopAll);
        }
        self.state = AudioOutputState::Stopped;
    }

    fn state(&self) -> AudioOutputState {
        self.state
    }
}
