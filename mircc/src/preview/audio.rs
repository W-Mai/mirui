//! Zero-external-dependency native desktop audio output sink for `mircc preview`.
//!
//! Feeds `mirui::audio::AudioMixer` directly into the host OS audio pipeline
//! without pulling in `libSDL2` or any C build-time headers:
//! - **macOS**: Apple `AudioToolbox.framework` (`AudioQueueNewOutput`)
//! - **Windows**: built-in `winmm.dll` (`waveOutOpen` / `waveOutWrite`)
//! - **Linux (non-musl)**: runtime `dlopen("libasound.so.2")` with graceful
//!   silent fallback on headless / container machines
//! - **Headless / static musl**: silent fallback (never touches OS audio)

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use mirui::audio::{
    AudioBank, AudioClip, AudioCommand, AudioMixer, AudioOutputState, AudioSink, ClipId,
};

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u8 = 2;
const FRAMES_PER_BUFFER: usize = 512;

static EMPTY_BANK: AudioBank = AudioBank::new(&[]);

/// Shared host-lifetime audio controller so reloading a Guest module or
/// toggling theme never tears down and re-opens the OS audio stream.
pub struct DesktopAudioController {
    mixer: Arc<Mutex<AudioMixer>>,
    muted: bool,
    _backend: Option<PlatformBackend>,
}

impl DesktopAudioController {
    /// Open native desktop audio output (falls back cleanly to silent if no
    /// OS audio device is available).
    pub fn open_desktop() -> Self {
        let mixer = Arc::new(Mutex::new(
            AudioMixer::new(&EMPTY_BANK, SAMPLE_RATE).expect("positive sample rate"),
        ));
        let backend = PlatformBackend::start(Arc::clone(&mixer));
        Self {
            mixer,
            muted: false,
            _backend: backend,
        }
    }

    /// Create a silent controller (used for headless `--snapshot` & tests).
    pub fn silent() -> Self {
        let mixer = Arc::new(Mutex::new(
            AudioMixer::new(&EMPTY_BANK, SAMPLE_RATE).expect("positive sample rate"),
        ));
        Self {
            mixer,
            muted: false,
            _backend: None,
        }
    }

    /// Whether a real OS audio device is attached.
    pub fn is_live(&self) -> bool {
        self._backend.is_some()
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Ok(mut mixer) = self.mixer.lock() {
            let _ = mixer.apply(AudioCommand::SetMuted(muted));
        }
    }

    pub fn toggle_muted(&mut self) -> bool {
        self.set_muted(!self.muted);
        self.muted
    }

    /// Immediately silence all active synth voices (called on reload / entry switch).
    pub fn stop_all(&self) {
        if let Ok(mut mixer) = self.mixer.lock() {
            let _ = mixer.apply(AudioCommand::StopAll);
        }
    }

    /// Create a lightweight [`AudioSink`] handle for one Guest `App` instance.
    pub fn guest_sink(&self) -> SharedAudioSink {
        SharedAudioSink {
            mixer: Arc::clone(&self.mixer),
            state: AudioOutputState::Ready,
        }
    }

    /// Static empty audio bank reference for `AudioPlugin::new`.
    pub fn empty_bank() -> &'static AudioBank {
        &EMPTY_BANK
    }
}

/// Per-Guest [`AudioSink`] forwarding `AudioCommand`s into the shared
/// [`DesktopAudioController`] mixer.
pub struct SharedAudioSink {
    mixer: Arc<Mutex<AudioMixer>>,
    state: AudioOutputState,
}

impl AudioSink for SharedAudioSink {
    type Error = Infallible;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        self.state = AudioOutputState::Ready;
        Ok(())
    }

    fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
        if let Ok(mut mixer) = self.mixer.lock() {
            let _ = mixer.apply(command);
        }
        Ok(())
    }

    fn load_clip(&mut self, id: ClipId, clip: AudioClip) -> Result<(), Self::Error> {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.load_clip(id, clip);
        }
        Ok(())
    }

    fn unload_clip(&mut self, id: ClipId) -> Result<(), Self::Error> {
        if let Ok(mut mixer) = self.mixer.lock() {
            mixer.unload_clip(id);
        }
        Ok(())
    }

    fn spectrum_packed(&self) -> u64 {
        self.mixer.lock().map_or(0, |mixer| mixer.spectrum_packed())
    }

    fn suspend(&mut self) {
        self.state = AudioOutputState::Suspended;
    }

    fn resume(&mut self) -> Result<(), Self::Error> {
        self.state = AudioOutputState::Ready;
        Ok(())
    }

    fn stop(&mut self) {
        if let Ok(mut mixer) = self.mixer.lock() {
            let _ = mixer.apply(AudioCommand::StopAll);
        }
        self.state = AudioOutputState::Stopped;
    }

    fn state(&self) -> AudioOutputState {
        self.state
    }
}

/// Platform-native zero-external-dep audio playback backends.
#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, Mutex};

    use mirui::audio::AudioMixer;

    use super::{CHANNELS, FRAMES_PER_BUFFER, SAMPLE_RATE};

    type OSStatus = i32;
    type AudioQueueRef = *mut c_void;

    const K_AUDIO_FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
    const K_LINEAR_PCM_FORMAT_FLAG_IS_SIGNED_INTEGER: u32 = 1 << 2;
    const K_LINEAR_PCM_FORMAT_FLAG_IS_PACKED: u32 = 1 << 3;
    const BUFFER_COUNT: usize = 3;
    const BUFFER_BYTES: u32 = (FRAMES_PER_BUFFER * CHANNELS as usize * 2) as u32;

    #[repr(C)]
    struct AudioStreamBasicDescription {
        sample_rate: f64,
        format_id: u32,
        format_flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels_per_frame: u32,
        bits_per_channel: u32,
        reserved: u32,
    }

    #[repr(C)]
    struct AudioQueueBuffer {
        audio_data_bytes_capacity: u32,
        audio_data: *mut c_void,
        audio_data_byte_size: u32,
        user_data: *mut c_void,
        packet_description_capacity: u32,
        packet_descriptions: *const c_void,
        packet_description_count: u32,
    }

    type AudioQueueOutputCallback =
        extern "C" fn(user_data: *mut c_void, queue: AudioQueueRef, buf: *mut AudioQueueBuffer);

    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioQueueNewOutput(
            in_format: *const AudioStreamBasicDescription,
            in_callback_proc: AudioQueueOutputCallback,
            in_user_data: *mut c_void,
            in_callback_run_loop: *const c_void,
            in_callback_run_loop_mode: *const c_void,
            in_flags: u32,
            out_aq: *mut AudioQueueRef,
        ) -> OSStatus;

        fn AudioQueueAllocateBuffer(
            in_aq: AudioQueueRef,
            in_buffer_byte_size: u32,
            out_buffer: *mut *mut AudioQueueBuffer,
        ) -> OSStatus;

        fn AudioQueueEnqueueBuffer(
            in_aq: AudioQueueRef,
            in_buffer: *mut AudioQueueBuffer,
            in_num_packet_descs: u32,
            in_packet_descs: *const c_void,
        ) -> OSStatus;

        fn AudioQueueStart(in_aq: AudioQueueRef, in_start_time: *const c_void) -> OSStatus;
        fn AudioQueueStop(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
        fn AudioQueueDispose(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
    }

    extern "C" fn output_callback(
        user_data: *mut c_void,
        queue: AudioQueueRef,
        buf: *mut AudioQueueBuffer,
    ) {
        if user_data.is_null() || buf.is_null() {
            return;
        }
        // SAFETY: `user_data` points to a leaked `Arc<Mutex<AudioMixer>>` kept alive until
        // after `AudioQueueDispose(..., 1)` completes in `Drop`.
        let mixer_arc = unsafe { &*(user_data as *const Arc<Mutex<AudioMixer>>) };
        let samples = unsafe {
            let cap_samples = ((*buf).audio_data_bytes_capacity as usize) / 2;
            std::slice::from_raw_parts_mut((*buf).audio_data as *mut i16, cap_samples)
        };
        if let Ok(mut mixer) = mixer_arc.try_lock() {
            mixer.render_interleaved(samples, CHANNELS);
        } else {
            samples.fill(0);
        }
        unsafe {
            (*buf).audio_data_byte_size = (samples.len() * 2) as u32;
            let _ = AudioQueueEnqueueBuffer(queue, buf, 0, null());
        }
    }

    pub struct PlatformBackend {
        queue: AudioQueueRef,
        user_data: *mut Arc<Mutex<AudioMixer>>,
    }

    impl PlatformBackend {
        pub fn start(mixer: Arc<Mutex<AudioMixer>>) -> Option<Self> {
            let bytes_per_frame = u32::from(CHANNELS) * 2;
            let desc = AudioStreamBasicDescription {
                sample_rate: f64::from(SAMPLE_RATE),
                format_id: K_AUDIO_FORMAT_LINEAR_PCM,
                format_flags: K_LINEAR_PCM_FORMAT_FLAG_IS_SIGNED_INTEGER
                    | K_LINEAR_PCM_FORMAT_FLAG_IS_PACKED,
                bytes_per_packet: bytes_per_frame,
                frames_per_packet: 1,
                bytes_per_frame,
                channels_per_frame: u32::from(CHANNELS),
                bits_per_channel: 16,
                reserved: 0,
            };

            let user_data = Box::into_raw(Box::new(mixer));
            let mut queue: AudioQueueRef = null_mut();
            let status = unsafe {
                AudioQueueNewOutput(
                    &desc,
                    output_callback,
                    user_data as *mut c_void,
                    null(),
                    null(),
                    0,
                    &mut queue,
                )
            };
            if status != 0 || queue.is_null() {
                unsafe {
                    drop(Box::from_raw(user_data));
                }
                return None;
            }

            for _ in 0..BUFFER_COUNT {
                let mut buf: *mut AudioQueueBuffer = null_mut();
                let alloc_status =
                    unsafe { AudioQueueAllocateBuffer(queue, BUFFER_BYTES, &mut buf) };
                if alloc_status != 0 || buf.is_null() {
                    unsafe {
                        AudioQueueDispose(queue, 1);
                        drop(Box::from_raw(user_data));
                    }
                    return None;
                }
                output_callback(user_data as *mut c_void, queue, buf);
            }

            let start_status = unsafe { AudioQueueStart(queue, null()) };
            if start_status != 0 {
                unsafe {
                    AudioQueueDispose(queue, 1);
                    drop(Box::from_raw(user_data));
                }
                return None;
            }

            Some(Self { queue, user_data })
        }
    }

    impl Drop for PlatformBackend {
        fn drop(&mut self) {
            unsafe {
                let _ = AudioQueueStop(self.queue, 1);
                let _ = AudioQueueDispose(self.queue, 1);
                drop(Box::from_raw(self.user_data));
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    use mirui::audio::AudioMixer;

    use super::{CHANNELS, FRAMES_PER_BUFFER, SAMPLE_RATE};

    const WAVE_MAPPER: u32 = u32::MAX;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WHDR_DONE: u32 = 0x0000_0001;
    const BUFFER_COUNT: usize = 3;
    const SAMPLES_PER_BUF: usize = FRAMES_PER_BUFFER * CHANNELS as usize;

    #[repr(C)]
    struct WaveFormatEx {
        format_tag: u16,
        channels: u16,
        samples_per_sec: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        data: *mut i16,
        buffer_length: u32,
        bytes_recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(
            phwo: *mut *mut c_void,
            device_id: u32,
            pwfx: *const WaveFormatEx,
            callback: usize,
            instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveOutPrepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutWrite(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutUnprepareHeader(hwo: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveOutReset(hwo: *mut c_void) -> u32;
        fn waveOutClose(hwo: *mut c_void) -> u32;
    }

    pub struct PlatformBackend {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl PlatformBackend {
        pub fn start(mixer: Arc<Mutex<AudioMixer>>) -> Option<Self> {
            let block_align = u16::from(CHANNELS) * 2;
            let fmt = WaveFormatEx {
                format_tag: WAVE_FORMAT_PCM,
                channels: u16::from(CHANNELS),
                samples_per_sec: SAMPLE_RATE,
                avg_bytes_per_sec: SAMPLE_RATE * u32::from(block_align),
                block_align,
                bits_per_sample: 16,
                cb_size: 0,
            };
            let mut hwo: *mut c_void = null_mut();
            let res = unsafe { waveOutOpen(&mut hwo, WAVE_MAPPER, &fmt, 0, 0, 0) };
            if res != 0 || hwo.is_null() {
                return None;
            }
            let raw_handle = hwo as usize;
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);

            let thread = thread::Builder::new()
                .name("mircc-audio".into())
                .spawn(move || {
                    let hwo = raw_handle as *mut c_void;
                    let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
                    let mut buffers: Vec<Vec<i16>> = (0..BUFFER_COUNT)
                        .map(|_| vec![0i16; SAMPLES_PER_BUF])
                        .collect();
                    let mut headers: Vec<WaveHdr> = buffers
                        .iter_mut()
                        .map(|b| WaveHdr {
                            data: b.as_mut_ptr(),
                            buffer_length: (SAMPLES_PER_BUF * 2) as u32,
                            bytes_recorded: 0,
                            user: 0,
                            flags: WHDR_DONE,
                            loops: 0,
                            next: null_mut(),
                            reserved: 0,
                        })
                        .collect();

                    for hdr in &mut headers {
                        unsafe {
                            let _ = waveOutPrepareHeader(hwo, hdr, hdr_size);
                        }
                        hdr.flags |= WHDR_DONE;
                    }

                    while !stop_bg.load(Ordering::Relaxed) {
                        let mut queued = false;
                        for (buf, hdr) in buffers.iter_mut().zip(headers.iter_mut()) {
                            if (hdr.flags & WHDR_DONE) != 0 {
                                if let Ok(mut m) = mixer.lock() {
                                    m.render_interleaved(buf, CHANNELS);
                                } else {
                                    buf.fill(0);
                                }
                                hdr.flags &= !WHDR_DONE;
                                unsafe {
                                    let _ = waveOutWrite(hwo, hdr, hdr_size);
                                }
                                queued = true;
                            }
                        }
                        if !queued {
                            thread::sleep(Duration::from_millis(4));
                        }
                    }

                    unsafe {
                        let _ = waveOutReset(hwo);
                        for hdr in &mut headers {
                            let _ = waveOutUnprepareHeader(hwo, hdr, hdr_size);
                        }
                        let _ = waveOutClose(hwo);
                    }
                })
                .ok()?;

            Some(Self {
                stop,
                thread: Some(thread),
            })
        }
    }

    impl Drop for PlatformBackend {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(all(target_os = "linux", not(target_env = "musl")))]
mod platform {
    use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_ulong, c_void};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};

    use mirui::audio::AudioMixer;

    use super::{CHANNELS, FRAMES_PER_BUFFER, SAMPLE_RATE};

    const RTLD_LAZY: c_int = 1;
    const SND_PCM_STREAM_PLAYBACK: c_int = 0;
    const SND_PCM_FORMAT_S16_LE: c_int = 2;
    const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }

    type FnOpen = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
    type FnSetParams =
        unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    type FnWriteI = unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long;
    type FnRecover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
    type FnClose = unsafe extern "C" fn(*mut c_void) -> c_int;

    pub struct PlatformBackend {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl PlatformBackend {
        pub fn start(mixer: Arc<Mutex<AudioMixer>>) -> Option<Self> {
            let lib = unsafe { dlopen(c"libasound.so.2".as_ptr(), RTLD_LAZY) };
            if lib.is_null() {
                return None;
            }
            let sym = |name: &CStr| -> Option<*mut c_void> {
                let p = unsafe { dlsym(lib, name.as_ptr()) };
                (!p.is_null()).then_some(p)
            };
            let (open, set_params, writei, recover, close) = unsafe {
                (
                    std::mem::transmute::<*mut c_void, FnOpen>(sym(c"snd_pcm_open")?),
                    std::mem::transmute::<*mut c_void, FnSetParams>(sym(c"snd_pcm_set_params")?),
                    std::mem::transmute::<*mut c_void, FnWriteI>(sym(c"snd_pcm_writei")?),
                    std::mem::transmute::<*mut c_void, FnRecover>(sym(c"snd_pcm_recover")?),
                    std::mem::transmute::<*mut c_void, FnClose>(sym(c"snd_pcm_close")?),
                )
            };

            let mut pcm: *mut c_void = null_mut();
            let err = unsafe { open(&mut pcm, c"default".as_ptr(), SND_PCM_STREAM_PLAYBACK, 0) };
            if err < 0 || pcm.is_null() {
                unsafe {
                    dlclose(lib);
                }
                return None;
            }
            let err = unsafe {
                set_params(
                    pcm,
                    SND_PCM_FORMAT_S16_LE,
                    SND_PCM_ACCESS_RW_INTERLEAVED,
                    u32::from(CHANNELS),
                    SAMPLE_RATE,
                    1,
                    30_000, // 30ms latency
                )
            };
            if err < 0 {
                unsafe {
                    close(pcm);
                    dlclose(lib);
                }
                return None;
            }

            let pcm_raw = pcm as usize;
            let lib_raw = lib as usize;
            let stop = Arc::new(AtomicBool::new(false));
            let stop_bg = Arc::clone(&stop);

            let thread = thread::Builder::new()
                .name("mircc-audio".into())
                .spawn(move || {
                    let pcm = pcm_raw as *mut c_void;
                    let lib = lib_raw as *mut c_void;
                    let mut buf = vec![0i16; FRAMES_PER_BUFFER * CHANNELS as usize];
                    while !stop_bg.load(Ordering::Relaxed) {
                        if let Ok(mut m) = mixer.lock() {
                            m.render_interleaved(&mut buf, CHANNELS);
                        } else {
                            buf.fill(0);
                        }
                        let written = unsafe {
                            writei(
                                pcm,
                                buf.as_ptr() as *const c_void,
                                FRAMES_PER_BUFFER as c_ulong,
                            )
                        };
                        if written < 0 {
                            let _ = unsafe { recover(pcm, written as c_int, 1) };
                        }
                    }
                    unsafe {
                        close(pcm);
                        dlclose(lib);
                    }
                })
                .ok()?;

            Some(Self {
                stop,
                thread: Some(thread),
            })
        }
    }

    impl Drop for PlatformBackend {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    all(target_os = "linux", not(target_env = "musl"))
)))]
mod platform {
    use mirui::audio::AudioMixer;
    use std::sync::{Arc, Mutex};

    pub struct PlatformBackend;

    impl PlatformBackend {
        pub fn start(_mixer: Arc<Mutex<AudioMixer>>) -> Option<Self> {
            None
        }
    }
}

use platform::PlatformBackend;
