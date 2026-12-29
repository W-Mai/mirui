//! Generation-tagged dynamic audio clip handles and validated QOA clip storage.

use alloc::string::String;
use alloc::vec::Vec;

use mirx::audio::{AudioReadError, AudioView, QoaDecodeCursor};
use mirx::reader::PayloadLimits;

/// Maximum number of concurrently registered dynamic audio clips per `AudioMixer`.
pub const MAX_AUDIO_CLIPS: usize = 16;

/// Thread-safe shared byte slice on `std` (`Arc<[u8]>`) and zero-atomic shared
/// byte slice on single-core `no_std` (`Rc<[u8]>`).
#[cfg(feature = "std")]
pub type ClipBytes = alloc::sync::Arc<[u8]>;
#[cfg(not(feature = "std"))]
pub type ClipBytes = alloc::rc::Rc<[u8]>;

/// Generation-tagged handle to a dynamically loaded QOA audio clip.
///
/// Unloading or hot-reloading a module bumps the slot generation so stale
/// handles can never accidentally trigger a newly loaded clip.
#[mirui::native(opaque, namespace = "mirui_audio")]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct ClipId(u32);

impl ClipId {
    pub const INVALID: Self = Self(0);

    #[inline]
    pub const fn from_parts(slot: u16, generation: u16) -> Self {
        Self(((generation as u32) << 16) | (slot as u32))
    }

    #[inline]
    pub const fn slot(self) -> usize {
        (self.0 & 0xFFFF) as usize
    }

    #[inline]
    pub const fn generation(self) -> u16 {
        (self.0 >> 16) as u16
    }

    #[inline]
    pub const fn raw(self) -> u32 {
        self.0
    }
}

#[mirui::native]
impl ClipId {
    #[inline]
    pub const fn is_valid(self) -> bool {
        self.generation() != 0
    }

    #[inline]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Validated, ref-counted QOA audio clip safe to share with audio playback sinks.
#[derive(Clone, Debug)]
pub struct AudioClip {
    qoa_bytes: ClipBytes,
    channels: u8,
    sample_rate: u32,
    sample_count: u32,
}

impl AudioClip {
    /// Validate and adopt a canonical `ChunkType::AUDIO` (`MRAU` + QOA) payload.
    pub fn from_audio_payload(
        payload: &[u8],
        limits: &PayloadLimits,
    ) -> Result<Self, AudioReadError> {
        let view = AudioView::open(payload, limits)?;
        let qoa = view.codec_data();
        Ok(Self {
            qoa_bytes: ClipBytes::from(qoa),
            channels: view.channels(),
            sample_rate: view.sample_rate(),
            sample_count: view.sample_count(),
        })
    }

    /// Validate and adopt a standalone `.mirx` container with an `AUDIO` chunk.
    pub fn from_mirx(mirx_bytes: &[u8], limits: &PayloadLimits) -> Result<Self, AudioReadError> {
        let opts = mirx::reader::ReadOptions::new().with_payload_limits(limits);
        let reader = mirx::Reader::open_with(mirx_bytes, &opts).map_err(|err| match err {
            mirx::reader::ReadError::CriticalPayload(p) => match p.failure() {
                mirx::reader::PayloadValidationFailure::Audio(a) => a,
                _ => AudioReadError::BadMagic,
            },
            _ => AudioReadError::BadMagic,
        })?;
        let chunk = reader
            .primary()
            .filter(|c| c.chunk_type() == mirx::ChunkType::AUDIO)
            .or_else(|| reader.chunks_of(mirx::ChunkType::AUDIO).next())
            .ok_or(AudioReadError::BadMagic)?;
        let view = chunk.audio(limits)?.ok_or(AudioReadError::BadMagic)?;
        Ok(Self {
            qoa_bytes: ClipBytes::from(view.codec_data()),
            channels: view.channels(),
            sample_rate: view.sample_rate(),
            sample_count: view.sample_count(),
        })
    }

    /// Validate and adopt a raw QOA bitstream (`qoaf`).
    pub fn from_qoa(qoa_bytes: &[u8]) -> Result<Self, AudioReadError> {
        let dec = mirx::audio::QoaStreamDecoder::open(qoa_bytes)?;
        Ok(Self {
            qoa_bytes: ClipBytes::from(qoa_bytes),
            channels: dec.channels(),
            sample_rate: dec.sample_rate(),
            sample_count: dec.total_samples(),
        })
    }

    #[inline]
    pub fn qoa_bytes(&self) -> &[u8] {
        &self.qoa_bytes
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
    pub const fn sample_count(&self) -> u32 {
        self.sample_count
    }

    #[inline]
    pub const fn duration_ms(&self) -> u32 {
        ((self.sample_count as u64 * 1_000) / self.sample_rate as u64) as u32
    }

    #[inline]
    pub const fn cursor(&self) -> QoaDecodeCursor {
        QoaDecodeCursor::new_validated(self.channels, self.sample_rate, self.sample_count)
    }
}

/// Lifecycle operation queued from the UI thread to an [`super::AudioSink`] before
/// draining [`super::AudioCommand`]s on the same frame.
#[derive(Clone, Debug)]
pub(crate) enum ClipOp {
    Load { id: ClipId, clip: AudioClip },
    Unload { id: ClipId },
}

#[derive(Clone)]
struct RegisteredClipSlot {
    generation: u16,
    occupied: bool,
    serial: u64,
    name: Option<String>,
}

impl RegisteredClipSlot {
    const EMPTY: Self = Self {
        generation: 0,
        occupied: false,
        serial: 0,
        name: None,
    };
}

/// UI-thread registry assigning generation-safe [`ClipId`]s and tracking named bundled clips.
pub(crate) struct ClipRegistry {
    slots: [RegisteredClipSlot; MAX_AUDIO_CLIPS],
    next_serial: u64,
    pending: Vec<ClipOp>,
}

impl ClipRegistry {
    pub(crate) fn new() -> Self {
        Self {
            slots: core::array::from_fn(|_| RegisteredClipSlot::EMPTY),
            next_serial: 1,
            pending: Vec::new(),
        }
    }

    pub(crate) fn register(&mut self, name: Option<String>, clip: AudioClip) -> Option<ClipId> {
        let slot_idx = self.slots.iter().position(|slot| !slot.occupied)?;
        let slot = &mut self.slots[slot_idx];
        let mut next_gen = slot.generation.wrapping_add(1);
        if next_gen == 0 {
            next_gen = 1;
        }
        slot.generation = next_gen;
        slot.occupied = true;
        slot.serial = self.next_serial;
        self.next_serial = self.next_serial.wrapping_add(1).max(1);
        slot.name = name;
        let id = ClipId::from_parts(slot_idx as u16, next_gen);
        self.pending.push(ClipOp::Load { id, clip });
        Some(id)
    }

    pub(crate) fn unregister(&mut self, id: ClipId) -> bool {
        let idx = id.slot();
        let Some(slot) = self.slots.get_mut(idx) else {
            return false;
        };
        if !slot.occupied || slot.generation != id.generation() {
            return false;
        }
        slot.occupied = false;
        slot.serial = 0;
        slot.name = None;
        self.pending.push(ClipOp::Unload { id });
        true
    }

    pub(crate) fn find_by_name(&self, name: &str) -> Option<ClipId> {
        let mut best: Option<(u64, ClipId)> = None;
        for (idx, slot) in self.slots.iter().enumerate() {
            if slot.occupied && slot.name.as_deref() == Some(name) {
                let id = ClipId::from_parts(idx as u16, slot.generation);
                if best.is_none_or(|(s, _)| slot.serial >= s) {
                    best = Some((slot.serial, id));
                }
            }
        }
        best.map(|(_, id)| id)
    }

    pub(crate) fn drain_ops(&mut self, mut visit: impl FnMut(ClipOp)) {
        for op in self.pending.drain(..) {
            visit(op);
        }
    }
}
