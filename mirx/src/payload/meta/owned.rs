use alloc::{string::String, vec::Vec};
use core::mem::{self, size_of};

use super::{
    HEADER_LEN, MetaDecodeError, MetaEntryRef, MetaValueRef, MetaView, validate_payload_layout,
};
use crate::payload::envelope::{CRC_TRAILER_LEN, VERSION, checked_payload_len, write_crc_trailer};
use crate::reader::PayloadLimits;

/// One editable ordered META value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetaValue {
    Text(String),
    Bytes(Vec<u8>),
    Extension { kind: u8, flags: u8, bytes: Vec<u8> },
}

/// One editable META entry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetaEntry {
    pub key: String,
    pub value: MetaValue,
}

impl MetaEntry {
    pub fn new(key: impl Into<String>, value: MetaValue) -> Self {
        Self {
            key: key.into(),
            value,
        }
    }

    pub fn text(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: MetaValue::Text(value.into()),
        }
    }

    pub fn bytes(key: impl Into<String>, value: impl Into<Vec<u8>>) -> Self {
        Self {
            key: key.into(),
            value: MetaValue::Bytes(value.into()),
        }
    }

    pub fn extension(
        key: impl Into<String>,
        kind: u8,
        flags: u8,
        bytes: impl Into<Vec<u8>>,
    ) -> Self {
        Self {
            key: key.into(),
            value: MetaValue::Extension {
                kind,
                flags,
                bytes: bytes.into(),
            },
        }
    }
}

/// Editable ordered META multimap.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Meta {
    pub entries: Vec<MetaEntry>,
}

/// Failure from a positional in-memory META mutation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MetaMutationError {
    IndexOutOfBounds { index: usize, len: usize },
    AllocationFailed,
}

impl core::fmt::Display for MetaMutationError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::IndexOutOfBounds { index, len } => {
                write!(f, "META index {index} out of bounds for length {len}")
            }
            Self::AllocationFailed => f.write_str("META mutation allocation failed"),
        }
    }
}

impl core::error::Error for MetaMutationError {}

/// Failure while validating or encoding an editable META value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MetaEncodeError {
    InvalidPayload(MetaDecodeError),
    EntryCountOverflow { actual: usize },
    KeyLengthOverflow { index: usize, actual: usize },
    ValueLengthOverflow { index: usize, actual: usize },
    KnownValueKindAsExtension { index: usize, kind: u8 },
    BufferTooSmall { needed: usize, available: usize },
    AllocationFailed,
}

impl core::fmt::Display for MetaEncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidPayload(err) => write!(f, "invalid META payload: {err}"),
            Self::EntryCountOverflow { actual } => {
                write!(f, "META entry count {actual} exceeds wire limit")
            }
            Self::KeyLengthOverflow { index, actual } => {
                write!(
                    f,
                    "META entry {index} key length {actual} exceeds wire limit"
                )
            }
            Self::ValueLengthOverflow { index, actual } => {
                write!(
                    f,
                    "META entry {index} value length {actual} exceeds wire limit"
                )
            }
            Self::KnownValueKindAsExtension { index, kind } => write!(
                f,
                "META entry {index} uses built-in value kind {kind} as extension"
            ),
            Self::BufferTooSmall { needed, available } => write!(
                f,
                "META output buffer too small: needed {needed} bytes, available {available}"
            ),
            Self::AllocationFailed => f.write_str("META encode allocation failed"),
        }
    }
}

impl core::error::Error for MetaEncodeError {}

impl From<MetaDecodeError> for MetaEncodeError {
    fn from(value: MetaDecodeError) -> Self {
        Self::InvalidPayload(value)
    }
}

impl Meta {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn from_entries(entries: Vec<MetaEntry>) -> Self {
        Self { entries }
    }

    /// Decodes one complete META payload with bounded, fallible allocation.
    ///
    /// Structural, resource, exact-end, and CRC validation complete before
    /// owned entry, key, or value storage is reserved.
    pub fn decode_with_limits(
        payload: &[u8],
        limits: &PayloadLimits,
    ) -> Result<Self, MetaDecodeError> {
        decode_payload_with_allocator(payload, limits, &mut CheckedDecodeAllocator)
    }

    pub(crate) fn decode_view_with_limits(
        view: MetaView<'_>,
        limits: &PayloadLimits,
    ) -> Result<Self, MetaDecodeError> {
        validate_decoded_budget(view.len(), view.meta_bytes, limits)?;
        decode_view_with_allocator(view, &mut CheckedDecodeAllocator)
    }

    /// Appends an entry after reserving its slot fallibly.
    pub fn push(&mut self, entry: MetaEntry) -> Result<(), MetaMutationError> {
        self.insert(self.entries.len(), entry)
    }

    /// Inserts an entry at an exact position, including `len()` for append.
    pub fn insert(&mut self, index: usize, entry: MetaEntry) -> Result<(), MetaMutationError> {
        self.insert_with(index, entry, |entries| {
            entries
                .try_reserve(1)
                .map_err(|_| MetaMutationError::AllocationFailed)
        })
    }

    /// Replaces one entry and returns the previous value.
    pub fn replace(
        &mut self,
        index: usize,
        entry: MetaEntry,
    ) -> Result<MetaEntry, MetaMutationError> {
        let len = self.entries.len();
        let current = self
            .entries
            .get_mut(index)
            .ok_or(MetaMutationError::IndexOutOfBounds { index, len })?;
        Ok(mem::replace(current, entry))
    }

    /// Removes and returns one entry at an exact position.
    pub fn remove(&mut self, index: usize) -> Result<MetaEntry, MetaMutationError> {
        let len = self.entries.len();
        if index >= len {
            return Err(MetaMutationError::IndexOutOfBounds { index, len });
        }
        Ok(self.entries.remove(index))
    }

    /// Removes every exact key match while retaining all other wire order.
    pub fn remove_all(&mut self, key: &str) -> usize {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.key != key);
        before - self.entries.len()
    }

    /// Returns the exact size of this value's canonical META payload.
    pub fn encoded_len(&self) -> Result<usize, MetaEncodeError> {
        Ok(self.payload_plan()?.encoded_len())
    }

    /// Encodes a canonical META payload into the start of `out`.
    ///
    /// Complete validation precedes the capacity check. Errors leave all of
    /// `out` unchanged, and success preserves its unused suffix.
    pub fn encode_into(&self, out: &mut [u8]) -> Result<usize, MetaEncodeError> {
        self.payload_plan()?.copy_payload_into(out)
    }

    /// Allocates and encodes one exact-length canonical META payload.
    pub fn encode(&self) -> Result<Vec<u8>, MetaEncodeError> {
        self.payload_plan()?.payload_to_vec()
    }

    pub(crate) fn payload_plan(&self) -> Result<MetaPayloadPlan<'_>, MetaEncodeError> {
        MetaPayloadPlan::new(self)
    }

    fn insert_with(
        &mut self,
        index: usize,
        entry: MetaEntry,
        reserve: impl FnOnce(&mut Vec<MetaEntry>) -> Result<(), MetaMutationError>,
    ) -> Result<(), MetaMutationError> {
        let len = self.entries.len();
        if index > len {
            return Err(MetaMutationError::IndexOutOfBounds { index, len });
        }
        reserve(&mut self.entries)?;
        self.entries.insert(index, entry);
        Ok(())
    }

    #[cfg(test)]
    fn encode_payload_with(
        &self,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), MetaEncodeError>,
    ) -> Result<Vec<u8>, MetaEncodeError> {
        self.payload_plan()?.payload_to_vec_with(reserve)
    }
}

trait DecodeAllocator {
    fn reserve_entries(
        &mut self,
        entries: &mut Vec<MetaEntry>,
        count: usize,
    ) -> Result<(), MetaDecodeError>;

    fn copy_string(&mut self, value: &str) -> Result<String, MetaDecodeError>;

    fn copy_bytes(&mut self, value: &[u8]) -> Result<Vec<u8>, MetaDecodeError>;
}

struct CheckedDecodeAllocator;

impl DecodeAllocator for CheckedDecodeAllocator {
    fn reserve_entries(
        &mut self,
        entries: &mut Vec<MetaEntry>,
        count: usize,
    ) -> Result<(), MetaDecodeError> {
        entries
            .try_reserve_exact(count)
            .map_err(|_| MetaDecodeError::AllocationFailed)
    }

    fn copy_string(&mut self, value: &str) -> Result<String, MetaDecodeError> {
        let mut owned = String::new();
        owned
            .try_reserve_exact(value.len())
            .map_err(|_| MetaDecodeError::AllocationFailed)?;
        owned.push_str(value);
        Ok(owned)
    }

    fn copy_bytes(&mut self, value: &[u8]) -> Result<Vec<u8>, MetaDecodeError> {
        let mut owned = Vec::new();
        owned
            .try_reserve_exact(value.len())
            .map_err(|_| MetaDecodeError::AllocationFailed)?;
        owned.extend_from_slice(value);
        Ok(owned)
    }
}

fn decode_payload_with_allocator<A: DecodeAllocator>(
    payload: &[u8],
    limits: &PayloadLimits,
    allocator: &mut A,
) -> Result<Meta, MetaDecodeError> {
    let layout = validate_payload_layout(payload, limits)?;
    validate_decoded_budget(
        usize::from(layout.entry_count()),
        layout.meta_bytes(),
        limits,
    )?;
    let view = layout.validate_crc()?;
    decode_view_with_allocator(view, allocator)
}

fn decode_view_with_allocator<A: DecodeAllocator>(
    view: MetaView<'_>,
    allocator: &mut A,
) -> Result<Meta, MetaDecodeError> {
    let mut entries = Vec::new();
    allocator.reserve_entries(&mut entries, view.len())?;
    for entry in view.entries() {
        entries.push(copy_entry(entry, allocator)?);
    }
    Ok(Meta { entries })
}

fn copy_entry<A: DecodeAllocator>(
    entry: MetaEntryRef<'_>,
    allocator: &mut A,
) -> Result<MetaEntry, MetaDecodeError> {
    let key = allocator.copy_string(entry.key)?;
    let value = match entry.value {
        MetaValueRef::Text(value) => MetaValue::Text(allocator.copy_string(value)?),
        MetaValueRef::Bytes(value) => MetaValue::Bytes(allocator.copy_bytes(value)?),
        MetaValueRef::Extension { kind, flags, bytes } => MetaValue::Extension {
            kind,
            flags,
            bytes: allocator.copy_bytes(bytes)?,
        },
    };
    Ok(MetaEntry { key, value })
}

fn validate_decoded_budget(
    entry_count: usize,
    meta_bytes: usize,
    limits: &PayloadLimits,
) -> Result<(), MetaDecodeError> {
    let needed = checked_decoded_bytes(entry_count, meta_bytes)?;
    let limit = limits.max_decoded_bytes();
    if needed > limit {
        return Err(MetaDecodeError::DecodedBytesLimitExceeded { needed, limit });
    }
    Ok(())
}

fn checked_decoded_bytes(entry_count: usize, meta_bytes: usize) -> Result<usize, MetaDecodeError> {
    entry_count
        .checked_mul(size_of::<MetaEntry>())
        .and_then(|entry_bytes| entry_bytes.checked_add(meta_bytes))
        .ok_or(MetaDecodeError::SizeOverflow)
}

#[derive(Clone, Copy)]
pub(crate) struct MetaPayloadPlan<'a> {
    meta: &'a Meta,
    entry_count: u16,
    // Retained for bounded typed writes before the document layer consumes it.
    #[allow(dead_code)]
    meta_bytes: usize,
    covered_len: usize,
    payload_len: usize,
}

impl<'a> MetaPayloadPlan<'a> {
    fn new(meta: &'a Meta) -> Result<Self, MetaEncodeError> {
        let entry_count = checked_entry_count(meta.entries.len())?;
        let mut entries_len = 0usize;
        let mut meta_bytes = 0usize;

        for (index, entry) in meta.entries.iter().enumerate() {
            let (_, _, value) = entry.value.wire_parts();
            let entry_len = checked_entry_wire_len(index, entry.key.len(), value.len())?;
            if entry.key.is_empty() {
                return Err(invalid_payload(MetaDecodeError::EmptyKey {
                    index: u16::try_from(index).expect("validated META entry count"),
                }));
            }
            if entry.key.as_bytes().contains(&0) {
                return Err(invalid_payload(MetaDecodeError::KeyContainsNul {
                    index: u16::try_from(index).expect("validated META entry count"),
                }));
            }
            if let Some(kind) = entry.value.known_kind_as_extension() {
                return Err(MetaEncodeError::KnownValueKindAsExtension { index, kind });
            }
            entries_len = entries_len
                .checked_add(entry_len)
                .ok_or_else(size_overflow)?;
            meta_bytes = meta_bytes
                .checked_add(entry.key.len())
                .and_then(|bytes| bytes.checked_add(value.len()))
                .ok_or_else(size_overflow)?;
        }

        let covered_len = HEADER_LEN
            .checked_add(entries_len)
            .ok_or_else(size_overflow)?;
        let payload_len = checked_payload_len(covered_len).map_err(|_| size_overflow())?;
        Ok(Self {
            meta,
            entry_count,
            meta_bytes,
            covered_len,
            payload_len,
        })
    }

    pub(crate) const fn encoded_len(self) -> usize {
        self.payload_len
    }

    #[allow(dead_code)]
    pub(crate) fn validate_limits(self, limits: &PayloadLimits) -> Result<(), MetaDecodeError> {
        let count = u32::from(self.entry_count);
        if count > limits.max_meta_entries() {
            return Err(MetaDecodeError::TooManyEntries {
                count,
                limit: limits.max_meta_entries(),
            });
        }
        if self.meta_bytes > limits.max_meta_bytes() {
            return Err(MetaDecodeError::MetaBytesLimitExceeded {
                needed: self.meta_bytes,
                limit: limits.max_meta_bytes(),
            });
        }
        validate_decoded_budget(usize::from(self.entry_count), self.meta_bytes, limits)
    }

    #[allow(dead_code)]
    pub(crate) fn equals_payload(self, candidate: &[u8]) -> bool {
        if candidate.len() != self.payload_len {
            return false;
        }
        let expected_header = [
            VERSION,
            0,
            self.entry_count.to_le_bytes()[0],
            self.entry_count.to_le_bytes()[1],
        ];
        if candidate[..HEADER_LEN] != expected_header {
            return false;
        }

        let mut offset = HEADER_LEN;
        for entry in &self.meta.entries {
            let (kind, flags, value) = entry.value.wire_parts();
            let key_len = u16::try_from(entry.key.len()).expect("validated META key length");
            let value_len = u32::try_from(value.len()).expect("validated META value length");
            let mut header = [0; 8];
            header[..2].copy_from_slice(&key_len.to_le_bytes());
            header[2] = kind;
            header[3] = flags;
            header[4..].copy_from_slice(&value_len.to_le_bytes());
            if candidate[offset..offset + header.len()] != header {
                return false;
            }
            offset += header.len();
            if candidate[offset..offset + entry.key.len()] != *entry.key.as_bytes() {
                return false;
            }
            offset += entry.key.len();
            if candidate[offset..offset + value.len()] != *value {
                return false;
            }
            offset += value.len();
        }
        debug_assert_eq!(offset, self.covered_len);

        let (covered, trailer) = candidate.split_at(self.covered_len);
        let mut expected_trailer = [0; CRC_TRAILER_LEN];
        write_crc_trailer(covered, &mut expected_trailer);
        trailer == expected_trailer
    }

    fn copy_payload_into(self, out: &mut [u8]) -> Result<usize, MetaEncodeError> {
        let needed = self.encoded_len();
        if out.len() < needed {
            return Err(MetaEncodeError::BufferTooSmall {
                needed,
                available: out.len(),
            });
        }
        self.emit_payload(&mut out[..needed]);
        Ok(needed)
    }

    pub(crate) fn payload_to_vec(self) -> Result<Vec<u8>, MetaEncodeError> {
        self.payload_to_vec_with(|out, needed| {
            out.try_reserve_exact(needed)
                .map_err(|_| MetaEncodeError::AllocationFailed)
        })
    }

    fn payload_to_vec_with(
        self,
        reserve: impl FnOnce(&mut Vec<u8>, usize) -> Result<(), MetaEncodeError>,
    ) -> Result<Vec<u8>, MetaEncodeError> {
        let needed = self.encoded_len();
        let mut out = Vec::new();
        reserve(&mut out, needed)?;
        out.resize(needed, 0);
        self.emit_payload(&mut out);
        Ok(out)
    }

    fn emit_payload(self, out: &mut [u8]) {
        debug_assert_eq!(out.len(), self.payload_len);
        let (covered, trailer) = out.split_at_mut(self.covered_len);
        covered[0] = VERSION;
        covered[1] = 0;
        covered[2..4].copy_from_slice(&self.entry_count.to_le_bytes());

        let mut offset = HEADER_LEN;
        for entry in &self.meta.entries {
            let (kind, flags, value) = entry.value.wire_parts();
            let key_len = u16::try_from(entry.key.len()).expect("validated META key length");
            let value_len = u32::try_from(value.len()).expect("validated META value length");
            covered[offset..offset + 2].copy_from_slice(&key_len.to_le_bytes());
            covered[offset + 2] = kind;
            covered[offset + 3] = flags;
            covered[offset + 4..offset + 8].copy_from_slice(&value_len.to_le_bytes());
            offset += 8;
            covered[offset..offset + entry.key.len()].copy_from_slice(entry.key.as_bytes());
            offset += entry.key.len();
            covered[offset..offset + value.len()].copy_from_slice(value);
            offset += value.len();
        }
        debug_assert_eq!(offset, covered.len());
        let trailer: &mut [u8; CRC_TRAILER_LEN] =
            trailer.try_into().expect("validated META trailer length");
        write_crc_trailer(covered, trailer);
    }
}

impl MetaValue {
    fn known_kind_as_extension(&self) -> Option<u8> {
        match self {
            Self::Extension { kind, flags, .. } if *flags == 0 && (*kind == 0 || *kind == 1) => {
                Some(*kind)
            }
            _ => None,
        }
    }

    fn wire_parts(&self) -> (u8, u8, &[u8]) {
        match self {
            Self::Text(value) => (0, 0, value.as_bytes()),
            Self::Bytes(value) => (1, 0, value),
            Self::Extension { kind, flags, bytes } => (*kind, *flags, bytes),
        }
    }
}

fn checked_entry_count(actual: usize) -> Result<u16, MetaEncodeError> {
    u16::try_from(actual).map_err(|_| MetaEncodeError::EntryCountOverflow { actual })
}

fn checked_entry_wire_len(
    index: usize,
    key_len: usize,
    value_len: usize,
) -> Result<usize, MetaEncodeError> {
    u16::try_from(key_len).map_err(|_| MetaEncodeError::KeyLengthOverflow {
        index,
        actual: key_len,
    })?;
    u32::try_from(value_len).map_err(|_| MetaEncodeError::ValueLengthOverflow {
        index,
        actual: value_len,
    })?;
    8usize
        .checked_add(key_len)
        .and_then(|len| len.checked_add(value_len))
        .ok_or_else(size_overflow)
}

fn invalid_payload(error: MetaDecodeError) -> MetaEncodeError {
    MetaEncodeError::InvalidPayload(error)
}

fn size_overflow() -> MetaEncodeError {
    invalid_payload(MetaDecodeError::SizeOverflow)
}

#[cfg(test)]
#[path = "../../../tests/unit/payload/meta/owned.rs"]
mod tests;
