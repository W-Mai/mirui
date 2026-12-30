//! Copy-Literal differential `.mirx` patch codec and zero-allocation chunk digest parser.
//!
//! The decoder and MIRX chunk-table scanner are pure `#![no_std]` with zero heap
//! allocations. Host-side two-stage differential encoding is enabled under the
//! `alloc` feature.

#[cfg(feature = "alloc")]
use alloc::vec;
#[cfg(feature = "alloc")]
use alloc::vec::Vec;

use super::cobs::{crc32, crc32c, update_crc32c};

/// Tag byte for a 32-bit length literal run (`0x80`, `len: u32 LE`, `bytes[len]`).
pub const DELTA_OP_LITERAL_LONG: u8 = 0x80;
/// Tag byte for copying a slice from immutable base (`0x81`, `base_off: u32 LE`, `len: u32 LE`).
pub const DELTA_OP_COPY_BASE: u8 = 0x81;
/// Tag byte for emitting a run of zero bytes (`0x82`, `len: u32 LE`).
pub const DELTA_OP_ZERO_FILL: u8 = 0x82;

/// Encoded wire size of one [`ActiveChunkDigest`] entry (`type: u16, offset: u32, size: u32, crc32: u32`).
pub const ACTIVE_CHUNK_DIGEST_BYTES: usize = 14;
/// Maximum [`ActiveChunkDigest`] entries packed into one default-MTU `ActiveChunksPage`.
pub const MAX_ACTIVE_CHUNKS_PER_PAGE: usize = 14;

/// Targets at or below this size are sent directly via full `ModuleBegin`.
pub const DELTA_MIN_TARGET_BYTES: usize = 512;
/// Patches must be strictly smaller than this percentage of `target.len()` to be profitable.
pub const DELTA_MAX_RATIO_PCT: usize = 85;

const MIRX_MAGIC: [u8; 4] = *b"MIRX";
const MIRX_VERSION_MAJOR: u8 = 1;
const MIRX_VERSION_MINOR: u8 = 0;
const MIRX_LAYOUT_CHUNK: u8 = 0x01;
const MIRX_CHUNK_FILE_HEADER_LEN: usize = 44;
const MIRX_CHUNK_TABLE_ENTRY_LEN: usize = 16;

const ZERO_BLOCK: [u8; 256] = [0u8; 256];

/// Summary of one chunk inside a resident chunk-layout `.mirx` bundle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveChunkDigest {
    pub chunk_type: u16,
    pub offset: u32,
    pub size: u32,
    /// Castagnoli CRC-32C (`0x82F6_3B78`) of the chunk payload bytes.
    pub crc32: u32,
}

impl ActiveChunkDigest {
    #[inline]
    pub const fn to_le_bytes(self) -> [u8; ACTIVE_CHUNK_DIGEST_BYTES] {
        let t = self.chunk_type.to_le_bytes();
        let o = self.offset.to_le_bytes();
        let s = self.size.to_le_bytes();
        let c = self.crc32.to_le_bytes();
        [
            t[0], t[1], o[0], o[1], o[2], o[3], s[0], s[1], s[2], s[3], c[0], c[1], c[2], c[3],
        ]
    }

    #[inline]
    pub const fn from_le_bytes(b: [u8; ACTIVE_CHUNK_DIGEST_BYTES]) -> Self {
        Self {
            chunk_type: u16::from_le_bytes([b[0], b[1]]),
            offset: u32::from_le_bytes([b[2], b[3], b[4], b[5]]),
            size: u32::from_le_bytes([b[6], b[7], b[8], b[9]]),
            crc32: u32::from_le_bytes([b[10], b[11], b[12], b[13]]),
        }
    }
}

/// Validated chunk-table header extracted from a chunk-layout `.mirx` buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MirxChunkHeader {
    chunk_count: u16,
    chunk_table_offset: usize,
}

fn parse_mirx_chunk_header(mirx: &[u8]) -> Option<MirxChunkHeader> {
    if mirx.len() < MIRX_CHUNK_FILE_HEADER_LEN {
        return None;
    }
    if mirx[0..4] != MIRX_MAGIC
        || mirx[4] != MIRX_VERSION_MAJOR
        || mirx[5] != MIRX_VERSION_MINOR
        || mirx[6] != MIRX_LAYOUT_CHUNK
        || mirx[7] != 0
        || mirx[10] != 0
        || mirx[11] != 0
        || mirx[36..40] != [0; 4]
    {
        return None;
    }
    let stored_crc = u32::from_le_bytes([mirx[40], mirx[41], mirx[42], mirx[43]]);
    if stored_crc != crc32(&mirx[..40]) {
        return None;
    }
    let chunk_count = u16::from_le_bytes([mirx[8], mirx[9]]);
    let table_off_u32 = u32::from_le_bytes([mirx[12], mirx[13], mirx[14], mirx[15]]);
    let file_size_u32 = u32::from_le_bytes([mirx[16], mirx[17], mirx[18], mirx[19]]);
    let file_size = usize::try_from(file_size_u32).ok()?;
    if file_size > mirx.len() {
        return None;
    }
    let table_off = usize::try_from(table_off_u32).ok()?;
    let table_bytes = usize::from(chunk_count).checked_mul(MIRX_CHUNK_TABLE_ENTRY_LEN)?;
    let table_end = table_off.checked_add(table_bytes)?;
    if table_end > mirx.len() {
        return None;
    }
    Some(MirxChunkHeader {
        chunk_count,
        chunk_table_offset: table_off,
    })
}

/// Return the number of chunks in a valid chunk-layout `.mirx` bundle, or `0`.
pub fn mirx_chunk_count(mirx: &[u8]) -> u16 {
    parse_mirx_chunk_header(mirx).map_or(0, |h| h.chunk_count)
}

/// Compute one chunk digest by table index without allocating heap memory.
pub fn mirx_chunk_digest_at(mirx: &[u8], index: u16) -> Option<ActiveChunkDigest> {
    let hdr = parse_mirx_chunk_header(mirx)?;
    if index >= hdr.chunk_count {
        return None;
    }
    let entry_start = hdr
        .chunk_table_offset
        .checked_add(usize::from(index).checked_mul(MIRX_CHUNK_TABLE_ENTRY_LEN)?)?;
    let entry = mirx.get(entry_start..entry_start + MIRX_CHUNK_TABLE_ENTRY_LEN)?;
    if entry[12..16] != [0; 4] {
        return None;
    }
    let chunk_type = u16::from_le_bytes([entry[0], entry[1]]);
    let offset = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
    let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
    let start = usize::try_from(offset).ok()?;
    let len = usize::try_from(size).ok()?;
    let end = start.checked_add(len)?;
    let payload = mirx.get(start..end)?;
    Some(ActiveChunkDigest {
        chunk_type,
        offset,
        size,
        crc32: crc32c(payload),
    })
}

/// Parse all chunk digests from a chunk-layout `.mirx` bundle.
#[cfg(feature = "alloc")]
pub fn parse_mirx_chunk_digests(mirx: &[u8]) -> Option<Vec<ActiveChunkDigest>> {
    let hdr = parse_mirx_chunk_header(mirx)?;
    let mut out = Vec::with_capacity(usize::from(hdr.chunk_count));
    for i in 0..hdr.chunk_count {
        out.push(mirx_chunk_digest_at(mirx, i)?);
    }
    Some(out)
}

/// Structural or bounds failure encountered while decoding a delta stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaError {
    InvalidTag,
    ZeroLengthOp,
    BaseOutOfBounds,
    TargetOverflow,
    TruncatedOp,
    TargetIncomplete,
}

/// Error returned by [`DeltaDecoder::feed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeltaFeedError<E> {
    Delta(DeltaError),
    Sink(E),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DecodeState {
    Tag,
    Literal {
        remaining: usize,
    },
    ReadU32 {
        op: u8,
        got: u8,
        buf: [u8; 4],
    },
    ReadCopyLen {
        base_off: u32,
        got: u8,
        buf: [u8; 4],
    },
}

/// Zero-allocation streaming Copy-Literal delta patch decoder.
///
/// Reads copied ranges only from immutable `base`, allowing target bytes to
/// stream sequentially into RAM or write-only storage with `O(1)` scratch RAM.
#[derive(Clone, Debug)]
pub struct DeltaDecoder {
    target_len: usize,
    written: usize,
    target_crc: u32,
    state: DecodeState,
}

impl DeltaDecoder {
    pub const fn new(target_len: usize) -> Self {
        Self {
            target_len,
            written: 0,
            target_crc: u32::MAX,
            state: DecodeState::Tag,
        }
    }

    pub const fn target_len(&self) -> usize {
        self.target_len
    }

    pub const fn written(&self) -> usize {
        self.written
    }

    /// Running Castagnoli CRC-32C (`0x82F6_3B78`) of all reconstructed target bytes emitted so far.
    pub const fn target_crc32(&self) -> u32 {
        !self.target_crc
    }

    fn emit_slice<E>(
        &mut self,
        slice: &[u8],
        emit: &mut impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), DeltaFeedError<E>> {
        if slice.is_empty() {
            return Ok(());
        }
        let next = self
            .written
            .checked_add(slice.len())
            .ok_or(DeltaFeedError::Delta(DeltaError::TargetOverflow))?;
        if next > self.target_len {
            return Err(DeltaFeedError::Delta(DeltaError::TargetOverflow));
        }
        emit(slice).map_err(DeltaFeedError::Sink)?;
        self.target_crc = update_crc32c(self.target_crc, slice);
        self.written = next;
        Ok(())
    }

    /// Feed an arbitrary slice of patch stream bytes (1 byte up to full patch).
    pub fn feed<E>(
        &mut self,
        mut input: &[u8],
        base: &[u8],
        mut emit: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), DeltaFeedError<E>> {
        while !input.is_empty() {
            match self.state {
                DecodeState::Tag => {
                    let tag = input[0];
                    input = &input[1..];
                    if tag <= 0x7F {
                        let len = usize::from(tag) + 1;
                        let end = self
                            .written
                            .checked_add(len)
                            .ok_or(DeltaFeedError::Delta(DeltaError::TargetOverflow))?;
                        if end > self.target_len {
                            return Err(DeltaFeedError::Delta(DeltaError::TargetOverflow));
                        }
                        self.state = DecodeState::Literal { remaining: len };
                    } else if tag == DELTA_OP_LITERAL_LONG
                        || tag == DELTA_OP_COPY_BASE
                        || tag == DELTA_OP_ZERO_FILL
                    {
                        self.state = DecodeState::ReadU32 {
                            op: tag,
                            got: 0,
                            buf: [0; 4],
                        };
                    } else {
                        return Err(DeltaFeedError::Delta(DeltaError::InvalidTag));
                    }
                }
                DecodeState::Literal { remaining } => {
                    let take = remaining.min(input.len());
                    self.emit_slice(&input[..take], &mut emit)?;
                    input = &input[take..];
                    let left = remaining - take;
                    self.state = if left == 0 {
                        DecodeState::Tag
                    } else {
                        DecodeState::Literal { remaining: left }
                    };
                }
                DecodeState::ReadU32 {
                    op,
                    mut got,
                    mut buf,
                } => {
                    let need = 4 - usize::from(got);
                    let take = need.min(input.len());
                    buf[usize::from(got)..usize::from(got) + take].copy_from_slice(&input[..take]);
                    input = &input[take..];
                    got += take as u8;
                    if got < 4 {
                        self.state = DecodeState::ReadU32 { op, got, buf };
                        break;
                    }
                    let val = u32::from_le_bytes(buf);
                    match op {
                        DELTA_OP_LITERAL_LONG => {
                            if val == 0 {
                                return Err(DeltaFeedError::Delta(DeltaError::ZeroLengthOp));
                            }
                            let len = usize::try_from(val)
                                .map_err(|_| DeltaFeedError::Delta(DeltaError::TargetOverflow))?;
                            let end = self
                                .written
                                .checked_add(len)
                                .ok_or(DeltaFeedError::Delta(DeltaError::TargetOverflow))?;
                            if end > self.target_len {
                                return Err(DeltaFeedError::Delta(DeltaError::TargetOverflow));
                            }
                            self.state = DecodeState::Literal { remaining: len };
                        }
                        DELTA_OP_COPY_BASE => {
                            self.state = DecodeState::ReadCopyLen {
                                base_off: val,
                                got: 0,
                                buf: [0; 4],
                            };
                        }
                        DELTA_OP_ZERO_FILL => {
                            if val == 0 {
                                return Err(DeltaFeedError::Delta(DeltaError::ZeroLengthOp));
                            }
                            let mut left = usize::try_from(val)
                                .map_err(|_| DeltaFeedError::Delta(DeltaError::TargetOverflow))?;
                            let end = self
                                .written
                                .checked_add(left)
                                .ok_or(DeltaFeedError::Delta(DeltaError::TargetOverflow))?;
                            if end > self.target_len {
                                return Err(DeltaFeedError::Delta(DeltaError::TargetOverflow));
                            }
                            while left > 0 {
                                let step = left.min(ZERO_BLOCK.len());
                                self.emit_slice(&ZERO_BLOCK[..step], &mut emit)?;
                                left -= step;
                            }
                            self.state = DecodeState::Tag;
                        }
                        _ => return Err(DeltaFeedError::Delta(DeltaError::InvalidTag)),
                    }
                }
                DecodeState::ReadCopyLen {
                    base_off,
                    mut got,
                    mut buf,
                } => {
                    let need = 4 - usize::from(got);
                    let take = need.min(input.len());
                    buf[usize::from(got)..usize::from(got) + take].copy_from_slice(&input[..take]);
                    input = &input[take..];
                    got += take as u8;
                    if got < 4 {
                        self.state = DecodeState::ReadCopyLen { base_off, got, buf };
                        break;
                    }
                    let len_u32 = u32::from_le_bytes(buf);
                    if len_u32 == 0 {
                        return Err(DeltaFeedError::Delta(DeltaError::ZeroLengthOp));
                    }
                    let base_start = usize::try_from(base_off)
                        .map_err(|_| DeltaFeedError::Delta(DeltaError::BaseOutOfBounds))?;
                    let copy_len = usize::try_from(len_u32)
                        .map_err(|_| DeltaFeedError::Delta(DeltaError::BaseOutOfBounds))?;
                    let base_end = base_start
                        .checked_add(copy_len)
                        .ok_or(DeltaFeedError::Delta(DeltaError::BaseOutOfBounds))?;
                    let src = base
                        .get(base_start..base_end)
                        .ok_or(DeltaFeedError::Delta(DeltaError::BaseOutOfBounds))?;
                    self.emit_slice(src, &mut emit)?;
                    self.state = DecodeState::Tag;
                }
            }
        }
        Ok(())
    }

    /// Finalize decoding and verify exact target completion without truncated ops.
    pub fn finish(&self) -> Result<u32, DeltaError> {
        if self.state != DecodeState::Tag {
            return Err(DeltaError::TruncatedOp);
        }
        if self.written != self.target_len {
            return Err(DeltaError::TargetIncomplete);
        }
        Ok(!self.target_crc)
    }
}

#[cfg(feature = "alloc")]
mod encoder {
    use super::*;

    const MIN_COPY_MATCH: usize = 16;
    const MIN_ZERO_RUN: usize = 8;
    const HASH_BITS: usize = 14;
    const HASH_SLOTS: usize = 1 << HASH_BITS;
    const HASH_MASK: usize = HASH_SLOTS - 1;
    const EMPTY_SLOT: u32 = u32::MAX;

    enum Pending {
        None,
        Copy { base_off: u32, len: u32 },
        Zero { len: u32 },
        Literal,
    }

    struct PatchBuilder {
        out: Vec<u8>,
        lit: Vec<u8>,
        pending: Pending,
    }

    impl PatchBuilder {
        fn new() -> Self {
            Self {
                out: Vec::new(),
                lit: Vec::new(),
                pending: Pending::None,
            }
        }

        fn flush(&mut self) {
            match core::mem::replace(&mut self.pending, Pending::None) {
                Pending::None => {}
                Pending::Copy { base_off, len } => {
                    self.out.push(DELTA_OP_COPY_BASE);
                    self.out.extend_from_slice(&base_off.to_le_bytes());
                    self.out.extend_from_slice(&len.to_le_bytes());
                }
                Pending::Zero { len } => {
                    self.out.push(DELTA_OP_ZERO_FILL);
                    self.out.extend_from_slice(&len.to_le_bytes());
                }
                Pending::Literal => {
                    if self.lit.len() > 512 {
                        self.out.push(DELTA_OP_LITERAL_LONG);
                        self.out
                            .extend_from_slice(&(self.lit.len() as u32).to_le_bytes());
                        self.out.extend_from_slice(&self.lit);
                    } else {
                        for chunk in self.lit.chunks(128) {
                            self.out.push((chunk.len() - 1) as u8);
                            self.out.extend_from_slice(chunk);
                        }
                    }
                    self.lit.clear();
                }
            }
        }

        fn push_copy(&mut self, base_off: u32, len: u32) {
            if len == 0 {
                return;
            }
            if let Pending::Copy {
                base_off: prev_off,
                len: prev_len,
            } = &mut self.pending
                && prev_off.checked_add(*prev_len) == Some(base_off)
                && let Some(merged) = prev_len.checked_add(len)
            {
                *prev_len = merged;
                return;
            }
            self.flush();
            self.pending = Pending::Copy { base_off, len };
        }

        fn push_zero(&mut self, len: u32) {
            if len == 0 {
                return;
            }
            if let Pending::Zero { len: prev_len } = &mut self.pending
                && let Some(merged) = prev_len.checked_add(len)
            {
                *prev_len = merged;
                return;
            }
            self.flush();
            self.pending = Pending::Zero { len };
        }

        fn push_literal_byte(&mut self, byte: u8) {
            if !matches!(self.pending, Pending::Literal) {
                self.flush();
                self.pending = Pending::Literal;
            }
            self.lit.push(byte);
        }

        fn push_literal_slice(&mut self, slice: &[u8]) {
            if slice.is_empty() {
                return;
            }
            let mut pos = 0;
            while pos < slice.len() {
                if slice[pos] == 0 {
                    let mut end = pos + 1;
                    while end < slice.len() && slice[end] == 0 {
                        end += 1;
                    }
                    let run = end - pos;
                    if run >= MIN_ZERO_RUN {
                        self.push_zero(run as u32);
                        pos = end;
                        continue;
                    }
                }
                if !matches!(self.pending, Pending::Literal) {
                    self.flush();
                    self.pending = Pending::Literal;
                }
                let start = pos;
                pos += 1;
                while pos < slice.len() {
                    if slice[pos] == 0 {
                        let mut z = pos + 1;
                        while z < slice.len() && slice[z] == 0 && z - pos < MIN_ZERO_RUN {
                            z += 1;
                        }
                        if z - pos >= MIN_ZERO_RUN {
                            break;
                        }
                    }
                    pos += 1;
                }
                self.lit.extend_from_slice(&slice[start..pos]);
            }
        }

        fn finish(mut self) -> Vec<u8> {
            self.flush();
            self.out
        }
    }

    #[inline]
    fn hash16(slice: &[u8]) -> usize {
        let a = u64::from_le_bytes([
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ]);
        let b = u64::from_le_bytes([
            slice[8], slice[9], slice[10], slice[11], slice[12], slice[13], slice[14], slice[15],
        ]);
        let mixed = a
            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
            .xor_mix(b.wrapping_mul(0xBF58_476D_1CE4_E5B9));
        ((mixed >> (64 - HASH_BITS)) as usize) & HASH_MASK
    }

    trait XorMix {
        fn xor_mix(self, other: Self) -> Self;
    }
    impl XorMix for u64 {
        #[inline]
        fn xor_mix(self, other: Self) -> Self {
            let x = self ^ other;
            x ^ (x >> 27)
        }
    }

    struct BaseIndex {
        /// Two-way associative slots per bucket (`[slot0, slot1]`).
        table: Vec<[u32; 2]>,
    }

    impl BaseIndex {
        fn build(base: &[u8], skip_ranges: &[(usize, usize)]) -> Self {
            let mut table = vec![[EMPTY_SLOT; 2]; HASH_SLOTS];
            if base.len() < MIN_COPY_MATCH {
                return Self { table };
            }
            let max_i = base.len() - MIN_COPY_MATCH;
            let mut skip_idx = 0usize;
            let mut i = 0usize;
            while i <= max_i {
                while skip_idx < skip_ranges.len() && skip_ranges[skip_idx].1 <= i {
                    skip_idx += 1;
                }
                let in_skipped = skip_idx < skip_ranges.len()
                    && i >= skip_ranges[skip_idx].0
                    && i < skip_ranges[skip_idx].1;
                let h = hash16(&base[i..i + MIN_COPY_MATCH]);
                let bucket = &mut table[h];
                if bucket[0] == EMPTY_SLOT {
                    bucket[0] = i as u32;
                } else {
                    bucket[1] = i as u32;
                }
                // Sample already-matched large media chunks coarsely while indexing
                // unmatched regions (e.g. MODULE bytecode & headers) at stride 1.
                i += if in_skipped { 32 } else { 1 };
            }
            Self { table }
        }

        fn best_match(
            &self,
            base: &[u8],
            target: &[u8],
            t_pos: usize,
            t_end: usize,
            hints: [Option<usize>; 2],
        ) -> Option<(usize, usize)> {
            let avail = t_end - t_pos;
            if avail < MIN_COPY_MATCH {
                return None;
            }
            let bucket = self.table[hash16(&target[t_pos..t_pos + MIN_COPY_MATCH])];
            let mut best_off = 0usize;
            let mut best_len = 0usize;

            let candidates = [
                Some(t_pos),
                hints[0],
                hints[1],
                (bucket[0] != EMPTY_SLOT).then_some(bucket[0] as usize),
                (bucket[1] != EMPTY_SLOT).then_some(bucket[1] as usize),
            ];
            for cand in candidates.into_iter().flatten() {
                if cand + MIN_COPY_MATCH > base.len() {
                    continue;
                }
                if base[cand..cand + MIN_COPY_MATCH] != target[t_pos..t_pos + MIN_COPY_MATCH] {
                    continue;
                }
                let max_len = avail.min(base.len() - cand);
                let mut len = MIN_COPY_MATCH;
                while len + 8 <= max_len
                    && base[cand + len..cand + len + 8] == target[t_pos + len..t_pos + len + 8]
                {
                    len += 8;
                }
                while len < max_len && base[cand + len] == target[t_pos + len] {
                    len += 1;
                }
                if len > best_len {
                    best_len = len;
                    best_off = cand;
                    if best_len == avail {
                        break;
                    }
                }
            }
            (best_len >= MIN_COPY_MATCH).then_some((best_off, best_len))
        }
    }

    struct MatchedInterval {
        t_start: usize,
        t_end: usize,
        b_start: usize,
    }

    fn stage_a_matches(
        base: Option<&[u8]>,
        base_chunks: &[ActiveChunkDigest],
        target: &[u8],
    ) -> Vec<MatchedInterval> {
        let Some(target_chunks) = parse_mirx_chunk_digests(target) else {
            return Vec::new();
        };
        let mut matches = Vec::new();
        for tc in target_chunks {
            let len = tc.size as usize;
            if len < 12 {
                continue;
            }
            let t_start = tc.offset as usize;
            let Some(t_end) = t_start.checked_add(len) else {
                continue;
            };
            if t_end > target.len() {
                continue;
            }
            let found = base_chunks.iter().find(|bc| {
                if bc.chunk_type != tc.chunk_type || bc.size != tc.size || bc.crc32 != tc.crc32 {
                    return false;
                }
                if let Some(base_bytes) = base {
                    let b_start = bc.offset as usize;
                    let Some(b_end) = b_start.checked_add(len) else {
                        return false;
                    };
                    base_bytes.get(b_start..b_end) == Some(&target[t_start..t_end])
                } else {
                    true
                }
            });
            if let Some(bc) = found {
                matches.push(MatchedInterval {
                    t_start,
                    t_end,
                    b_start: bc.offset as usize,
                });
            }
        }
        matches.sort_unstable_by_key(|m| m.t_start);
        // Drop any overlapping matches to guarantee strict sequential monotonicity.
        let mut filtered: Vec<MatchedInterval> = Vec::with_capacity(matches.len());
        let mut cursor = 0usize;
        for m in matches {
            if m.t_start >= cursor {
                cursor = m.t_end;
                filtered.push(m);
            }
        }
        filtered
    }

    fn encode_gap_with_index(
        builder: &mut PatchBuilder,
        base: &[u8],
        index: &BaseIndex,
        target: &[u8],
        gap_start: usize,
        gap_end: usize,
    ) {
        let mut pos = gap_start;
        let mut last_copy_end: Option<(usize, usize)> = None;
        while pos < gap_end {
            if target[pos] == 0 {
                let mut end = pos + 1;
                while end < gap_end && target[end] == 0 {
                    end += 1;
                }
                let run = end - pos;
                if run >= MIN_ZERO_RUN {
                    builder.push_zero(run as u32);
                    pos = end;
                    continue;
                }
            }
            let hints = match last_copy_end {
                Some((prev_t_end, prev_b_end)) => {
                    let delta = pos.saturating_sub(prev_t_end);
                    [
                        (delta <= 256).then_some(prev_b_end),
                        (delta <= 256).then(|| prev_b_end.saturating_add(delta)),
                    ]
                }
                None => [None, None],
            };
            if let Some((b_off, len)) = index.best_match(base, target, pos, gap_end, hints) {
                builder.push_copy(b_off as u32, len as u32);
                pos += len;
                last_copy_end = Some((pos, b_off + len));
            } else {
                builder.push_literal_byte(target[pos]);
                pos += 1;
            }
        }
    }

    /// Encode a bit-exact Copy-Literal delta patch from full `base` to `target`.
    ///
    /// Runs Stage A (`MIRX` chunk-table matching) followed by Stage B (16-byte
    /// rolling-hash matching across unmatched gaps such as `MODULE` bytecode).
    pub fn encode_delta(base: &[u8], target: &[u8]) -> Vec<u8> {
        let mut builder = PatchBuilder::new();
        if target.is_empty() {
            return builder.finish();
        }
        if base.is_empty() {
            builder.push_literal_slice(target);
            return builder.finish();
        }

        let base_chunks = parse_mirx_chunk_digests(base).unwrap_or_default();
        let matched = if base_chunks.is_empty() {
            Vec::new()
        } else {
            stage_a_matches(Some(base), &base_chunks, target)
        };

        // Check whether any unmatched gap is long enough to benefit from Stage B indexing.
        let mut needs_index = false;
        let mut cursor = 0usize;
        for m in &matched {
            if m.t_start - cursor >= MIN_COPY_MATCH {
                needs_index = true;
                break;
            }
            cursor = m.t_end;
        }
        if target.len() - cursor >= MIN_COPY_MATCH {
            needs_index = true;
        }

        let index = if needs_index {
            let mut skip_ranges: Vec<(usize, usize)> = matched
                .iter()
                .map(|m| (m.b_start, m.b_start + (m.t_end - m.t_start)))
                .collect();
            skip_ranges.sort_unstable_by_key(|r| r.0);
            Some(BaseIndex::build(base, &skip_ranges))
        } else {
            None
        };

        let mut pos = 0usize;
        for m in matched {
            if pos < m.t_start {
                if let Some(idx) = &index {
                    encode_gap_with_index(&mut builder, base, idx, target, pos, m.t_start);
                } else {
                    builder.push_literal_slice(&target[pos..m.t_start]);
                }
            }
            builder.push_copy(m.b_start as u32, (m.t_end - m.t_start) as u32);
            pos = m.t_end;
        }
        if pos < target.len() {
            if let Some(idx) = &index {
                encode_gap_with_index(&mut builder, base, idx, target, pos, target.len());
            } else {
                builder.push_literal_slice(&target[pos..]);
            }
        }
        builder.finish()
    }

    /// Encode a Stage A chunk-reuse delta patch when the host only holds the
    /// device's active chunk digests (e.g. fresh CLI/browser session) rather
    /// than the full resident `.mirx` bytes.
    pub fn encode_delta_from_chunk_digests(
        base_chunks: &[ActiveChunkDigest],
        target: &[u8],
    ) -> Option<Vec<u8>> {
        if base_chunks.is_empty() || target.is_empty() {
            return None;
        }
        let matched = stage_a_matches(None, base_chunks, target);
        if matched.is_empty() {
            return None;
        }
        let mut builder = PatchBuilder::new();
        let mut pos = 0usize;
        for m in matched {
            if pos < m.t_start {
                builder.push_literal_slice(&target[pos..m.t_start]);
            }
            builder.push_copy(m.b_start as u32, (m.t_end - m.t_start) as u32);
            pos = m.t_end;
        }
        if pos < target.len() {
            builder.push_literal_slice(&target[pos..]);
        }
        Some(builder.finish())
    }

    /// Encode a full-base delta patch only when it satisfies size and profitability thresholds.
    pub fn encode_delta_if_smaller(base: &[u8], target: &[u8]) -> Option<Vec<u8>> {
        if base.is_empty() || target.len() <= DELTA_MIN_TARGET_BYTES {
            return None;
        }
        let patch = encode_delta(base, target);
        let limit =
            ((target.len() as u64).saturating_mul(DELTA_MAX_RATIO_PCT as u64) / 100) as usize;
        (patch.len() < limit).then_some(patch)
    }

    /// Encode a chunk-digest-only delta patch only when it satisfies size and profitability thresholds.
    pub fn encode_delta_from_chunk_digests_if_smaller(
        base_chunks: &[ActiveChunkDigest],
        target: &[u8],
    ) -> Option<Vec<u8>> {
        if base_chunks.is_empty() || target.len() <= DELTA_MIN_TARGET_BYTES {
            return None;
        }
        let patch = encode_delta_from_chunk_digests(base_chunks, target)?;
        let limit =
            ((target.len() as u64).saturating_mul(DELTA_MAX_RATIO_PCT as u64) / 100) as usize;
        (patch.len() < limit).then_some(patch)
    }
}

#[cfg(feature = "alloc")]
pub use encoder::{
    encode_delta, encode_delta_from_chunk_digests, encode_delta_from_chunk_digests_if_smaller,
    encode_delta_if_smaller,
};

#[cfg(test)]
#[path = "../../tests/unit/wire/delta.rs"]
mod tests;
