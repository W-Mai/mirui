//! Canonical `ChunkType::AUDIO` (`MRAU`) container view and pure `#![no_std]`
//! bounded QOA (Quite OK Audio) streaming codec.

use alloc::vec::Vec;

use crate::reader::PayloadLimits;
use crate::wire::{read_u16_le, read_u32_le};

/// Four-byte magic prefix identifying a canonical MIRX `AUDIO` payload.
pub const AUDIO_MAGIC: [u8; 4] = *b"MRAU";

/// Fixed byte length of the `MRAU` envelope header preceding the codec stream.
pub const AUDIO_HEADER_LEN: usize = 16;

/// Minimum supported PCM sample rate in Hz.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
/// Maximum supported PCM sample rate in Hz.
pub const MAX_SAMPLE_RATE: u32 = 48_000;
/// Maximum supported channel count (mono or stereo).
pub const MAX_CHANNELS: u8 = 2;

/// Four-byte magic prefix of a standard QOA stream.
pub const QOA_MAGIC: [u8; 4] = *b"qoaf";
/// Number of samples per QOA slice per channel.
pub const QOA_SLICE_LEN: usize = 20;
/// Maximum number of slices per QOA frame per channel.
pub const QOA_MAX_SLICES_PER_FRAME: usize = 256;
/// Maximum number of samples per channel in one QOA frame.
pub const QOA_FRAME_LEN: usize = QOA_MAX_SLICES_PER_FRAME * QOA_SLICE_LEN;
const QOA_LMS_LEN: usize = 4;

const QOA_QUANT_TAB: [u8; 17] = [7, 7, 7, 5, 5, 3, 3, 1, 0, 0, 2, 2, 4, 4, 6, 6, 6];
const QOA_SCALETAB: [i32; 16] = [
    1, 7, 21, 45, 84, 138, 211, 304, 421, 562, 731, 928, 1157, 1419, 1715, 2048,
];
const QOA_RECIP_TAB: [i32; 16] = [
    65_536, 9_363, 3_121, 1_457, 781, 475, 311, 216, 156, 117, 90, 71, 57, 47, 39, 32,
];

const fn build_dequant_tab() -> [[i32; 8]; 16] {
    let mut tab = [[0i32; 8]; 16];
    let mut sf = 0usize;
    while sf < 16 {
        let s = QOA_SCALETAB[sf];
        let d0 = (s * 3 + 2) >> 2;
        let d2 = (s * 5 + 1) >> 1;
        let d4 = (s * 9 + 1) >> 1;
        let d6 = s * 7;
        tab[sf] = [d0, -d0, d2, -d2, d4, -d4, d6, -d6];
        sf += 1;
    }
    tab
}

const QOA_DEQUANT_TAB: [[i32; 8]; 16] = build_dequant_tab();

/// Supported canonical audio codecs inside `ChunkType::AUDIO`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum AudioCodec {
    /// Quite OK Audio (lossy 3.2 bits/sample LMS-ADPCM).
    Qoa = 1,
}

impl AudioCodec {
    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Qoa),
            _ => None,
        }
    }
}

/// Errors produced when validating or opening a `ChunkType::AUDIO` payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AudioReadError {
    Truncated { needed: usize, available: usize },
    BadMagic,
    UnsupportedCodec(u8),
    ReservedNonZero,
    UnsupportedChannels(u8),
    UnsupportedSampleRate(u32),
    EmptyAudio,
    PayloadTooLarge { size: usize, limit: usize },
    InvalidCodecStream,
}

impl core::fmt::Display for AudioReadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated { needed, available } => write!(
                f,
                "truncated AUDIO payload: needed {needed} bytes, available {available}"
            ),
            Self::BadMagic => f.write_str("invalid AUDIO payload magic"),
            Self::UnsupportedCodec(c) => write!(f, "unsupported AUDIO codec id {c}"),
            Self::ReservedNonZero => f.write_str("non-zero reserved flags in AUDIO header"),
            Self::UnsupportedChannels(c) => write!(f, "unsupported AUDIO channel count {c}"),
            Self::UnsupportedSampleRate(r) => write!(f, "unsupported AUDIO sample rate {r} Hz"),
            Self::EmptyAudio => f.write_str("AUDIO payload contains zero samples"),
            Self::PayloadTooLarge { size, limit } => {
                write!(f, "AUDIO payload ({size} B) exceeds limit ({limit} B)")
            }
            Self::InvalidCodecStream => f.write_str("malformed QOA stream inside AUDIO payload"),
        }
    }
}

impl core::error::Error for AudioReadError {}

/// Errors produced when encoding PCM audio into `ChunkType::AUDIO`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AudioEncodeError {
    UnsupportedChannels(u8),
    UnsupportedSampleRate(u32),
    EmptyAudio,
    UnalignedSamples,
    SampleCountOverflow,
    AllocationFailed,
}

impl core::fmt::Display for AudioEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnsupportedChannels(c) => write!(f, "unsupported AUDIO channel count {c}"),
            Self::UnsupportedSampleRate(r) => write!(f, "unsupported AUDIO sample rate {r} Hz"),
            Self::EmptyAudio => f.write_str("cannot encode zero PCM samples"),
            Self::UnalignedSamples => {
                f.write_str("PCM sample slice length is not a multiple of channel count")
            }
            Self::SampleCountOverflow => f.write_str("PCM sample count exceeds u32"),
            Self::AllocationFailed => f.write_str("AUDIO encode allocation failed"),
        }
    }
}

impl core::error::Error for AudioEncodeError {}

/// Zero-copy, preflight-validated view of one `ChunkType::AUDIO` payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioView<'a> {
    bytes: &'a [u8],
    codec: AudioCodec,
    channels: u8,
    sample_rate: u32,
    sample_count: u32,
}

impl<'a> AudioView<'a> {
    /// Open and strictly validate an `AUDIO` payload against `limits` with zero heap allocations.
    pub fn open(bytes: &'a [u8], limits: &PayloadLimits) -> Result<Self, AudioReadError> {
        let max_bytes = limits.max_audio_bytes();
        if bytes.len() > max_bytes {
            return Err(AudioReadError::PayloadTooLarge {
                size: bytes.len(),
                limit: max_bytes,
            });
        }
        if bytes.len() < AUDIO_HEADER_LEN {
            return Err(AudioReadError::Truncated {
                needed: AUDIO_HEADER_LEN,
                available: bytes.len(),
            });
        }
        if bytes[..4] != AUDIO_MAGIC {
            return Err(AudioReadError::BadMagic);
        }
        let codec =
            AudioCodec::from_u8(bytes[4]).ok_or(AudioReadError::UnsupportedCodec(bytes[4]))?;
        let channels = bytes[5];
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(AudioReadError::UnsupportedChannels(channels));
        }
        let flags = read_u16_le(bytes, 6).expect("checked length >= 16");
        if flags != 0 {
            return Err(AudioReadError::ReservedNonZero);
        }
        let sample_rate = read_u32_le(bytes, 8).expect("checked length >= 16");
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(AudioReadError::UnsupportedSampleRate(sample_rate));
        }
        let sample_count = read_u32_le(bytes, 12).expect("checked length >= 16");
        if sample_count == 0 {
            return Err(AudioReadError::EmptyAudio);
        }
        let stream = &bytes[AUDIO_HEADER_LEN..];
        match codec {
            AudioCodec::Qoa => validate_qoa_stream(stream, channels, sample_rate, sample_count)?,
        }
        Ok(Self {
            bytes,
            codec,
            channels,
            sample_rate,
            sample_count,
        })
    }

    #[inline]
    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    #[inline]
    pub const fn codec(self) -> AudioCodec {
        self.codec
    }

    #[inline]
    pub const fn channels(self) -> u8 {
        self.channels
    }

    #[inline]
    pub const fn sample_rate(self) -> u32 {
        self.sample_rate
    }

    #[inline]
    pub const fn sample_count(self) -> u32 {
        self.sample_count
    }

    /// Approximate duration in milliseconds (rounded down).
    #[inline]
    pub const fn duration_ms(self) -> u32 {
        ((self.sample_count as u64 * 1_000) / self.sample_rate as u64) as u32
    }

    /// Borrow the raw codec bitstream following the 16-byte `MRAU` header.
    #[inline]
    pub fn codec_data(self) -> &'a [u8] {
        &self.bytes[AUDIO_HEADER_LEN..]
    }

    /// Construct a zero-allocation streaming QOA decoder over this validated audio clip.
    #[inline]
    pub fn qoa_decoder(self) -> QoaStreamDecoder<'a> {
        QoaStreamDecoder::new_validated(
            self.codec_data(),
            self.channels,
            self.sample_rate,
            self.sample_count,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct QoaLms {
    history: [i32; QOA_LMS_LEN],
    weights: [i32; QOA_LMS_LEN],
}

impl QoaLms {
    #[inline]
    const fn initial() -> Self {
        Self {
            history: [0; QOA_LMS_LEN],
            weights: [0, 0, -(1 << 13), 1 << 14],
        }
    }

    #[inline]
    fn predict(&self) -> i32 {
        let mut pred = 0i32;
        for i in 0..QOA_LMS_LEN {
            pred = pred.wrapping_add(self.weights[i].wrapping_mul(self.history[i]));
        }
        pred >> 13
    }

    #[inline]
    fn update(&mut self, sample: i32, residual: i32) {
        let delta = residual >> 4;
        for i in 0..QOA_LMS_LEN {
            self.weights[i] =
                self.weights[i].wrapping_add(if self.history[i] < 0 { -delta } else { delta });
        }
        self.history[0] = self.history[1];
        self.history[1] = self.history[2];
        self.history[2] = self.history[3];
        self.history[3] = sample;
    }
}

#[inline]
const fn qoa_clamp_s16(v: i32) -> i16 {
    if v < i16::MIN as i32 {
        i16::MIN
    } else if v > i16::MAX as i32 {
        i16::MAX
    } else {
        v as i16
    }
}

#[inline]
const fn qoa_div(v: i32, scalefactor: usize) -> i32 {
    let reciprocal = QOA_RECIP_TAB[scalefactor] as i64;
    let n = ((v as i64) * reciprocal + (1 << 15)) >> 16;
    let sign_v = if v > 0 {
        1
    } else if v < 0 {
        -1
    } else {
        0
    };
    let sign_n = if n > 0 {
        1
    } else if n < 0 {
        -1
    } else {
        0
    };
    (n + sign_v - sign_n) as i32
}

/// Strictly validate a raw QOA bitstream with zero heap allocations.
pub fn validate_qoa_stream(
    bytes: &[u8],
    expected_channels: u8,
    expected_rate: u32,
    expected_samples: u32,
) -> Result<(), AudioReadError> {
    if bytes.len() < 8 {
        return Err(AudioReadError::InvalidCodecStream);
    }
    if bytes[..4] != QOA_MAGIC {
        return Err(AudioReadError::InvalidCodecStream);
    }
    let header_samples = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if header_samples == 0 || header_samples != expected_samples {
        return Err(AudioReadError::InvalidCodecStream);
    }
    let mut pos = 8usize;
    let mut total_samples: u32 = 0;
    while pos < bytes.len() {
        let Some(fh) = bytes.get(pos..pos + 8) else {
            return Err(AudioReadError::InvalidCodecStream);
        };
        let channels = fh[0];
        let rate = ((fh[1] as u32) << 16) | ((fh[2] as u32) << 8) | (fh[3] as u32);
        let fsamples = u16::from_be_bytes([fh[4], fh[5]]) as usize;
        let fsize = u16::from_be_bytes([fh[6], fh[7]]) as usize;
        if channels != expected_channels
            || rate != expected_rate
            || fsamples == 0
            || fsamples > QOA_FRAME_LEN
        {
            return Err(AudioReadError::InvalidCodecStream);
        }
        let slices = fsamples.div_ceil(QOA_SLICE_LEN);
        let expected_fsize = 8 + usize::from(channels) * (16 + slices * 8);
        if fsize != expected_fsize {
            return Err(AudioReadError::InvalidCodecStream);
        }
        let Some(next_pos) = pos.checked_add(fsize) else {
            return Err(AudioReadError::InvalidCodecStream);
        };
        if next_pos > bytes.len() {
            return Err(AudioReadError::InvalidCodecStream);
        }
        total_samples = total_samples
            .checked_add(fsamples as u32)
            .ok_or(AudioReadError::InvalidCodecStream)?;
        pos = next_pos;
    }
    if total_samples != expected_samples {
        return Err(AudioReadError::InvalidCodecStream);
    }
    Ok(())
}

/// Borrow-free streaming cursor over a validated raw QOA bitstream (`&[u8]` passed per step).
///
/// Useful for real-time audio mixers that own clip bytes separately and must avoid
/// self-referential borrows or heap allocations.
#[derive(Clone, Debug)]
pub struct QoaDecodeCursor {
    pos: usize,
    channels: u8,
    sample_rate: u32,
    total_samples: u32,
    decoded_samples: u32,
    frame_remaining: u16,
    lms: [QoaLms; 2],
    slice_buf: [i16; QOA_SLICE_LEN * 2],
    slice_len: u8,
    slice_pos: u8,
}

impl QoaDecodeCursor {
    /// Construct a cursor for an already-validated QOA bitstream.
    #[inline]
    pub const fn new_validated(channels: u8, sample_rate: u32, total_samples: u32) -> Self {
        Self {
            pos: 8,
            channels,
            sample_rate,
            total_samples,
            decoded_samples: 0,
            frame_remaining: 0,
            lms: [
                QoaLms {
                    history: [0; QOA_LMS_LEN],
                    weights: [0; QOA_LMS_LEN],
                },
                QoaLms {
                    history: [0; QOA_LMS_LEN],
                    weights: [0; QOA_LMS_LEN],
                },
            ],
            slice_buf: [0; QOA_SLICE_LEN * 2],
            slice_len: 0,
            slice_pos: 0,
        }
    }

    #[inline]
    pub const fn channels(&self) -> u8 {
        self.channels
    }

    #[inline]
    pub const fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    #[inline]
    pub const fn total_samples(&self) -> u32 {
        self.total_samples
    }

    #[inline]
    pub const fn decoded_samples(&self) -> u32 {
        self.decoded_samples
    }

    /// Rewind the cursor back to sample 0 with zero allocations.
    #[inline]
    pub fn reset(&mut self) {
        self.pos = 8;
        self.decoded_samples = 0;
        self.frame_remaining = 0;
        self.slice_len = 0;
        self.slice_pos = 0;
    }

    /// Decode the next frame as stereo `[left, right]` using `data` (the validated QOA stream).
    #[inline]
    pub fn next_frame_stereo(&mut self, data: &[u8]) -> Option<[i16; 2]> {
        if self.slice_pos >= self.slice_len && !self.refill_slice(data) {
            return None;
        }
        let idx = usize::from(self.slice_pos);
        self.slice_pos += 1;
        self.decoded_samples = self.decoded_samples.saturating_add(1);
        if self.channels == 1 {
            let s = self.slice_buf[idx];
            Some([s, s])
        } else {
            Some([self.slice_buf[idx * 2], self.slice_buf[idx * 2 + 1]])
        }
    }

    /// Decode the next frame mixed down to mono `i16` using `data`.
    #[inline]
    pub fn next_frame_mono(&mut self, data: &[u8]) -> Option<i16> {
        let [l, r] = self.next_frame_stereo(data)?;
        if self.channels == 1 {
            Some(l)
        } else {
            Some(((i32::from(l) + i32::from(r)) >> 1) as i16)
        }
    }

    fn refill_slice(&mut self, data: &[u8]) -> bool {
        if !(1..=2).contains(&self.channels) {
            return false;
        }
        if self.frame_remaining == 0 && !self.begin_frame(data) {
            return false;
        }
        let channels = usize::from(self.channels);
        let slice_samples = usize::from(self.frame_remaining).min(QOA_SLICE_LEN);
        for c in 0..channels {
            let Some(raw) = data.get(self.pos..self.pos + 8) else {
                self.frame_remaining = 0;
                return false;
            };
            self.pos += 8;
            let mut slice = u64::from_be_bytes([
                raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
            ]);
            let sf = ((slice >> 60) & 0x0F) as usize;
            slice <<= 4;
            let lms = &mut self.lms[c];
            for i in 0..slice_samples {
                let predicted = lms.predict();
                let quantized = ((slice >> 61) & 0x07) as usize;
                let dequantized = QOA_DEQUANT_TAB[sf][quantized];
                let reconstructed = qoa_clamp_s16(predicted.wrapping_add(dequantized));
                lms.update(i32::from(reconstructed), dequantized);
                slice <<= 3;
                if channels == 1 {
                    self.slice_buf[i] = reconstructed;
                } else {
                    self.slice_buf[i * 2 + c] = reconstructed;
                }
            }
        }
        self.frame_remaining -= slice_samples as u16;
        self.slice_len = slice_samples as u8;
        self.slice_pos = 0;
        true
    }

    fn begin_frame(&mut self, data: &[u8]) -> bool {
        let channels = usize::from(self.channels);
        let header_bytes = 8 + channels * 16;
        let Some(hdr) = data.get(self.pos..self.pos + header_bytes) else {
            return false;
        };
        let fsamples = u16::from_be_bytes([hdr[4], hdr[5]]);
        if fsamples == 0 || usize::from(fsamples) > QOA_FRAME_LEN {
            return false;
        }
        let mut cursor = 8usize;
        for c in 0..channels {
            for i in 0..QOA_LMS_LEN {
                self.lms[c].history[i] =
                    i32::from(i16::from_be_bytes([hdr[cursor], hdr[cursor + 1]]));
                cursor += 2;
            }
            for i in 0..QOA_LMS_LEN {
                self.lms[c].weights[i] =
                    i32::from(i16::from_be_bytes([hdr[cursor], hdr[cursor + 1]]));
                cursor += 2;
            }
        }
        self.pos += header_bytes;
        self.frame_remaining = fsamples;
        true
    }
}

/// Zero-allocation streaming QOA decoder operating on a validated QOA bitstream.
#[derive(Clone, Debug)]
pub struct QoaStreamDecoder<'a> {
    data: &'a [u8],
    cursor: QoaDecodeCursor,
}

impl<'a> QoaStreamDecoder<'a> {
    /// Create a decoder from a raw QOA bitstream after validating its header and frames.
    pub fn open(data: &'a [u8]) -> Result<Self, AudioReadError> {
        if data.len() < 16 || data[..4] != QOA_MAGIC {
            return Err(AudioReadError::InvalidCodecStream);
        }
        let total_samples = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        let channels = data[8];
        if !(1..=MAX_CHANNELS).contains(&channels) {
            return Err(AudioReadError::UnsupportedChannels(channels));
        }
        let sample_rate = ((data[9] as u32) << 16) | ((data[10] as u32) << 8) | (data[11] as u32);
        if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(AudioReadError::UnsupportedSampleRate(sample_rate));
        }
        if total_samples == 0 {
            return Err(AudioReadError::EmptyAudio);
        }
        validate_qoa_stream(data, channels, sample_rate, total_samples)?;
        Ok(Self::new_validated(
            data,
            channels,
            sample_rate,
            total_samples,
        ))
    }

    pub(crate) fn new_validated(
        data: &'a [u8],
        channels: u8,
        sample_rate: u32,
        total_samples: u32,
    ) -> Self {
        Self {
            data,
            cursor: QoaDecodeCursor::new_validated(channels, sample_rate, total_samples),
        }
    }

    #[inline]
    pub const fn channels(&self) -> u8 {
        self.cursor.channels()
    }

    #[inline]
    pub const fn sample_rate(&self) -> u32 {
        self.cursor.sample_rate()
    }

    #[inline]
    pub const fn total_samples(&self) -> u32 {
        self.cursor.total_samples()
    }

    #[inline]
    pub const fn decoded_samples(&self) -> u32 {
        self.cursor.decoded_samples()
    }

    /// Rewind the decoder back to sample 0 with zero allocations.
    #[inline]
    pub fn reset(&mut self) {
        self.cursor.reset();
    }

    /// Decode the next frame as stereo `[left, right]` (mono clips duplicate left to right).
    #[inline]
    pub fn next_frame_stereo(&mut self) -> Option<[i16; 2]> {
        self.cursor.next_frame_stereo(self.data)
    }

    /// Decode the next frame mixed down to mono `i16`.
    #[inline]
    pub fn next_frame_mono(&mut self) -> Option<i16> {
        self.cursor.next_frame_mono(self.data)
    }
}

/// Encode interleaved 16-bit PCM samples into a raw QOA bitstream.
pub fn encode_qoa(
    pcm: &[i16],
    channels: u8,
    sample_rate: u32,
) -> Result<Vec<u8>, AudioEncodeError> {
    if !(1..=MAX_CHANNELS).contains(&channels) {
        return Err(AudioEncodeError::UnsupportedChannels(channels));
    }
    if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sample_rate) {
        return Err(AudioEncodeError::UnsupportedSampleRate(sample_rate));
    }
    if pcm.is_empty() {
        return Err(AudioEncodeError::EmptyAudio);
    }
    let ch = usize::from(channels);
    if pcm.len() % ch != 0 {
        return Err(AudioEncodeError::UnalignedSamples);
    }
    let total_samples_usize = pcm.len() / ch;
    let total_samples =
        u32::try_from(total_samples_usize).map_err(|_| AudioEncodeError::SampleCountOverflow)?;

    let total_frames = total_samples_usize.div_ceil(QOA_FRAME_LEN);
    let total_slices = total_samples_usize.div_ceil(QOA_SLICE_LEN);
    let est_size = 8 + total_frames * (8 + ch * 16) + total_slices * ch * 8;
    let mut out = Vec::new();
    out.try_reserve_exact(est_size)
        .map_err(|_| AudioEncodeError::AllocationFailed)?;

    out.extend_from_slice(&QOA_MAGIC);
    out.extend_from_slice(&total_samples.to_be_bytes());

    let mut lms = [QoaLms::initial(); 2];
    let mut prev_sf = [0usize; 2];
    let mut sample_index = 0usize;

    while sample_index < total_samples_usize {
        let frame_len = (total_samples_usize - sample_index).min(QOA_FRAME_LEN);
        let slices = frame_len.div_ceil(QOA_SLICE_LEN);
        let fsize = (8 + ch * (16 + slices * 8)) as u16;

        out.push(channels);
        out.push(((sample_rate >> 16) & 0xFF) as u8);
        out.push(((sample_rate >> 8) & 0xFF) as u8);
        out.push((sample_rate & 0xFF) as u8);
        out.extend_from_slice(&(frame_len as u16).to_be_bytes());
        out.extend_from_slice(&fsize.to_be_bytes());

        for state in lms.iter().take(ch) {
            for &h in &state.history {
                out.extend_from_slice(&(h as i16).to_be_bytes());
            }
            for &w in &state.weights {
                out.extend_from_slice(&(w as i16).to_be_bytes());
            }
        }

        let mut slice_start = 0usize;
        while slice_start < frame_len {
            let slice_len = (frame_len - slice_start).min(QOA_SLICE_LEN);
            for c in 0..ch {
                let mut best_rank = u64::MAX;
                let mut best_slice = 0u64;
                let mut best_lms = lms[c];
                let mut best_sf = 0usize;

                for sfi in 0..16usize {
                    let sf = (sfi + prev_sf[c]) & 0x0F;
                    let mut cand_lms = lms[c];
                    let mut slice = (sf as u64) << 60;
                    let mut current_rank = 0u64;

                    for si in 0..slice_len {
                        let sample = i32::from(pcm[(sample_index + slice_start + si) * ch + c]);
                        let predicted = cand_lms.predict();
                        let residual = sample - predicted;
                        let scaled = qoa_div(residual, sf);
                        let clamped = scaled.clamp(-8, 8);
                        let quantized = QOA_QUANT_TAB[(clamped + 8) as usize];
                        let dequantized = QOA_DEQUANT_TAB[sf][usize::from(quantized)];
                        let reconstructed = i32::from(qoa_clamp_s16(predicted + dequantized));

                        let w0 = i64::from(cand_lms.weights[0]);
                        let w1 = i64::from(cand_lms.weights[1]);
                        let w2 = i64::from(cand_lms.weights[2]);
                        let w3 = i64::from(cand_lms.weights[3]);
                        let weights_penalty =
                            (((w0 * w0 + w1 * w1 + w2 * w2 + w3 * w3) >> 18) - 0x8FF).max(0) as u64;
                        let error = i64::from(sample - reconstructed);
                        let error_sq = (error * error) as u64;
                        current_rank = current_rank
                            .saturating_add(error_sq)
                            .saturating_add(weights_penalty * weights_penalty);
                        if current_rank >= best_rank {
                            break;
                        }
                        cand_lms.update(reconstructed, dequantized);
                        slice |= u64::from(quantized) << (57 - si * 3);
                    }

                    if current_rank < best_rank {
                        best_rank = current_rank;
                        best_slice = slice;
                        best_lms = cand_lms;
                        best_sf = sf;
                    }
                }

                prev_sf[c] = best_sf;
                lms[c] = best_lms;
                out.extend_from_slice(&best_slice.to_be_bytes());
            }
            slice_start += slice_len;
        }
        sample_index += frame_len;
    }

    Ok(out)
}

/// Encode interleaved 16-bit PCM samples into a canonical `ChunkType::AUDIO` (`MRAU` + QOA) payload.
pub fn encode_audio_payload(
    pcm: &[i16],
    channels: u8,
    sample_rate: u32,
) -> Result<Vec<u8>, AudioEncodeError> {
    let qoa = encode_qoa(pcm, channels, sample_rate)?;
    let sample_count = (pcm.len() / usize::from(channels)) as u32;
    let mut payload = Vec::new();
    payload
        .try_reserve_exact(AUDIO_HEADER_LEN + qoa.len())
        .map_err(|_| AudioEncodeError::AllocationFailed)?;
    payload.extend_from_slice(&AUDIO_MAGIC);
    payload.push(AudioCodec::Qoa as u8);
    payload.push(channels);
    payload.extend_from_slice(&0u16.to_le_bytes());
    payload.extend_from_slice(&sample_rate.to_le_bytes());
    payload.extend_from_slice(&sample_count.to_le_bytes());
    payload.extend_from_slice(&qoa);
    Ok(payload)
}

/// Encode interleaved 16-bit PCM samples into a standalone `.mirx` container with
/// primary `ChunkType::AUDIO`.
pub fn encode_audio_mirx(
    pcm: &[i16],
    channels: u8,
    sample_rate: u32,
) -> Result<Vec<u8>, AudioEncodeError> {
    let payload = encode_audio_payload(pcm, channels, sample_rate)?;
    let mut doc = crate::Document::new_with_limits(&PayloadLimits::HOST);
    let id = doc
        .push_audio(&payload)
        .map_err(|_| AudioEncodeError::AllocationFailed)?;
    doc.set_primary(id)
        .map_err(|_| AudioEncodeError::AllocationFailed)?;
    doc.encode(&crate::document::EncodeOptions::default())
        .map_err(|_| AudioEncodeError::AllocationFailed)
}

#[cfg(test)]
#[path = "../tests/unit/audio.rs"]
mod tests;
