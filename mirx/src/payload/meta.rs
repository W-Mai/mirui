use core::{iter::FusedIterator, str};

use crate::payload::envelope::{Envelope, EnvelopeError, ExactEnvelope, checked_payload_len};
use crate::reader::PayloadLimits;
use crate::wire::{read_u16_le, read_u32_le};

#[path = "meta/owned.rs"]
mod owned;

pub use owned::{Meta, MetaEncodeError, MetaEntry, MetaMutationError, MetaValue};

const HEADER_LEN: usize = 4;
const ENTRY_HEADER_LEN: usize = 8;

/// Failure while validating or opening a META payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum MetaDecodeError {
    Truncated {
        needed: usize,
        available: usize,
    },
    UnsupportedVersion(u8),
    UnknownFlags(u8),
    TooManyEntries {
        count: u32,
        limit: u32,
    },
    /// An entry declares bytes beyond the CRC-covered payload prefix.
    /// `available` excludes the four-byte CRC trailer.
    EntryOutOfBounds {
        index: u16,
        declared_end: u64,
        available: usize,
    },
    EmptyKey {
        index: u16,
    },
    MetaBytesLimitExceeded {
        needed: usize,
        limit: usize,
    },
    InvalidKeyUtf8 {
        index: u16,
    },
    KeyContainsNul {
        index: u16,
    },
    InvalidTextUtf8 {
        index: u16,
    },
    PayloadLengthMismatch {
        expected: usize,
        actual: usize,
    },
    CrcMismatch {
        expected: u32,
        actual: u32,
    },
    DecodedBytesLimitExceeded {
        needed: usize,
        limit: usize,
    },
    AllocationFailed,
    SizeOverflow,
}

impl core::fmt::Display for MetaDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated { needed, available } => write!(
                f,
                "truncated META payload: needed {needed} bytes, available {available}"
            ),
            Self::UnsupportedVersion(v) => write!(f, "unsupported META payload version {v}"),
            Self::UnknownFlags(flags) => write!(f, "unknown META payload flags {flags:#x}"),
            Self::TooManyEntries { count, limit } => {
                write!(f, "META entry count {count} exceeds limit {limit}")
            }
            Self::EntryOutOfBounds {
                index,
                declared_end,
                available,
            } => write!(
                f,
                "META entry {index} end {declared_end} exceeds available {available} bytes"
            ),
            Self::EmptyKey { index } => write!(f, "META entry {index} has an empty key"),
            Self::MetaBytesLimitExceeded { needed, limit } => {
                write!(f, "META byte total {needed} exceeds limit {limit}")
            }
            Self::InvalidKeyUtf8 { index } => {
                write!(f, "META entry {index} key is not valid UTF-8")
            }
            Self::KeyContainsNul { index } => write!(f, "META entry {index} key contains NUL byte"),
            Self::InvalidTextUtf8 { index } => {
                write!(f, "META entry {index} text value is not valid UTF-8")
            }
            Self::PayloadLengthMismatch { expected, actual } => write!(
                f,
                "META payload length mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::CrcMismatch { expected, actual } => write!(
                f,
                "META CRC mismatch: expected {expected:#010x}, got {actual:#010x}"
            ),
            Self::DecodedBytesLimitExceeded { needed, limit } => {
                write!(f, "META decoded size {needed} exceeds limit {limit}")
            }
            Self::AllocationFailed => f.write_str("META allocation failed"),
            Self::SizeOverflow => f.write_str("META size overflow"),
        }
    }
}

impl core::error::Error for MetaDecodeError {}

/// One borrowed META value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MetaValueRef<'a> {
    Text(&'a str),
    Bytes(&'a [u8]),
    Extension {
        kind: u8,
        flags: u8,
        bytes: &'a [u8],
    },
}

/// One borrowed META entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MetaEntryRef<'a> {
    pub key: &'a str,
    pub value: MetaValueRef<'a>,
}

/// Zero-allocation view over one validated ordered META payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MetaView<'a> {
    payload: &'a [u8],
    entry_count: u16,
    meta_bytes: usize,
}

impl<'a> MetaView<'a> {
    /// Opens and validates one complete META payload without allocating.
    pub fn open(payload: &'a [u8], limits: &PayloadLimits) -> Result<Self, MetaDecodeError> {
        validate_payload_layout(payload, limits)?.validate_crc()
    }

    /// Returns the complete validated META payload bytes (including header and CRC).
    pub const fn payload(&self) -> &'a [u8] {
        self.payload
    }

    /// Decodes this META view into an owned [`Meta`] within `limits`.
    pub fn decode(self, limits: &PayloadLimits) -> Result<Meta, MetaDecodeError> {
        Meta::decode_view_with_limits(self, limits)
    }

    /// Returns the number of entries in wire order.
    pub const fn len(&self) -> usize {
        self.entry_count as usize
    }

    /// Returns whether this META payload contains no entries.
    pub const fn is_empty(&self) -> bool {
        self.entry_count == 0
    }

    /// Iterates over all entries in wire order without allocating.
    pub fn entries(&self) -> MetaEntryIter<'a> {
        let end = self.payload.len() - crate::payload::envelope::CRC_TRAILER_LEN;
        MetaEntryIter {
            remaining: &self.payload[HEADER_LEN..end],
            remaining_entries: self.entry_count,
        }
    }

    /// Returns the first entry whose key is an exact, case-sensitive match.
    pub fn get_first(&self, key: &str) -> Option<MetaEntryRef<'a>> {
        self.entries().find(|entry| entry.key == key)
    }

    /// Returns the last entry whose key is an exact, case-sensitive match.
    pub fn get_last(&self, key: &str) -> Option<MetaEntryRef<'a>> {
        self.entries().filter(|entry| entry.key == key).last()
    }

    /// Iterates over every exact key match in wire order without allocating.
    pub fn get_all<'b>(
        &'b self,
        key: &'b str,
    ) -> impl Clone + FusedIterator<Item = MetaEntryRef<'a>> + 'b
    where
        'a: 'b,
    {
        self.entries().filter(move |entry| entry.key == key)
    }
}

pub(crate) struct ValidatedMetaLayout<'a> {
    exact: ExactEnvelope<'a>,
    payload: &'a [u8],
    entry_count: u16,
    meta_bytes: usize,
}

impl<'a> ValidatedMetaLayout<'a> {
    pub(crate) const fn entry_count(&self) -> u16 {
        self.entry_count
    }

    pub(crate) const fn meta_bytes(&self) -> usize {
        self.meta_bytes
    }

    pub(crate) fn validate_crc(self) -> Result<MetaView<'a>, MetaDecodeError> {
        self.exact.validate_crc().map_err(map_envelope_error)?;
        Ok(MetaView {
            payload: self.payload,
            entry_count: self.entry_count,
            meta_bytes: self.meta_bytes,
        })
    }
}

pub(crate) fn validate_payload_layout<'a>(
    payload: &'a [u8],
    limits: &PayloadLimits,
) -> Result<ValidatedMetaLayout<'a>, MetaDecodeError> {
    let envelope = Envelope::open_v1(payload, HEADER_LEN).map_err(map_envelope_error)?;
    let covered = envelope.covered();
    let flags = covered[1];
    if flags != 0 {
        return Err(MetaDecodeError::UnknownFlags(flags));
    }

    let entry_count = read_u16_le(covered, 2).ok_or(MetaDecodeError::SizeOverflow)?;
    let count = u32::from(entry_count);
    let minimum_entries_len = usize::from(entry_count)
        .checked_mul(ENTRY_HEADER_LEN)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    let minimum_covered_len = HEADER_LEN
        .checked_add(minimum_entries_len)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    let minimum_payload_len =
        checked_payload_len(minimum_covered_len).map_err(map_envelope_error)?;
    if payload.len() < minimum_payload_len {
        return Err(MetaDecodeError::Truncated {
            needed: minimum_payload_len,
            available: payload.len(),
        });
    }

    let limit = limits.max_meta_entries();
    if count > limit {
        return Err(MetaDecodeError::TooManyEntries { count, limit });
    }

    let mut offset = HEADER_LEN;
    let mut meta_bytes = 0usize;
    for index in 0..entry_count {
        let scanned = scan_entry(covered, offset, index, meta_bytes, limits)?;
        offset = scanned.end;
        meta_bytes = scanned.meta_bytes;
    }

    let exact = envelope
        .validate_exact_end(offset)
        .map_err(map_envelope_error)?;

    let _ = covered
        .get(HEADER_LEN..offset)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    Ok(ValidatedMetaLayout {
        exact,
        payload,
        entry_count,
        meta_bytes,
    })
}

impl<'a> IntoIterator for MetaView<'a> {
    type Item = MetaEntryRef<'a>;
    type IntoIter = MetaEntryIter<'a>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries()
    }
}

/// Iterator over validated borrowed META entries.
#[derive(Clone, Debug)]
pub struct MetaEntryIter<'a> {
    remaining: &'a [u8],
    remaining_entries: u16,
}

impl<'a> Iterator for MetaEntryIter<'a> {
    type Item = MetaEntryRef<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining_entries == 0 {
            return None;
        }
        let (entry, remaining) = decode_validated_entry(self.remaining)
            .expect("MetaView::open validated every META entry");
        self.remaining = remaining;
        self.remaining_entries -= 1;
        Some(entry)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = usize::from(self.remaining_entries);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for MetaEntryIter<'_> {}
impl FusedIterator for MetaEntryIter<'_> {}

struct ScannedEntry {
    end: usize,
    meta_bytes: usize,
}

fn scan_entry(
    covered: &[u8],
    offset: usize,
    index: u16,
    current_meta_bytes: usize,
    limits: &PayloadLimits,
) -> Result<ScannedEntry, MetaDecodeError> {
    let fixed_end = offset
        .checked_add(ENTRY_HEADER_LEN)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    checked_payload_len(fixed_end).map_err(map_envelope_error)?;
    if fixed_end > covered.len() {
        return Err(MetaDecodeError::EntryOutOfBounds {
            index,
            declared_end: fixed_end as u64,
            available: covered.len(),
        });
    }

    let key_len = usize::from(read_u16_le(covered, offset).ok_or(MetaDecodeError::SizeOverflow)?);
    if key_len == 0 {
        return Err(MetaDecodeError::EmptyKey { index });
    }
    let kind = covered[offset + 2];
    let flags = covered[offset + 3];
    let value_len =
        u64::from(read_u32_le(covered, offset + 4).ok_or(MetaDecodeError::SizeOverflow)?);

    let declared_end = (fixed_end as u64)
        .checked_add(key_len as u64)
        .and_then(|end| end.checked_add(value_len))
        .ok_or(MetaDecodeError::SizeOverflow)?;
    let end = usize::try_from(declared_end).map_err(|_| MetaDecodeError::SizeOverflow)?;
    checked_payload_len(end).map_err(map_envelope_error)?;
    if end > covered.len() {
        return Err(MetaDecodeError::EntryOutOfBounds {
            index,
            declared_end,
            available: covered.len(),
        });
    }
    let value_len = usize::try_from(value_len).map_err(|_| MetaDecodeError::SizeOverflow)?;

    let entry_meta_bytes = key_len
        .checked_add(value_len)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    let meta_bytes = current_meta_bytes
        .checked_add(entry_meta_bytes)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    let limit = limits.max_meta_bytes();
    if meta_bytes > limit {
        return Err(MetaDecodeError::MetaBytesLimitExceeded {
            needed: meta_bytes,
            limit,
        });
    }

    let key_end = fixed_end
        .checked_add(key_len)
        .ok_or(MetaDecodeError::SizeOverflow)?;
    let key_bytes = &covered[fixed_end..key_end];
    str::from_utf8(key_bytes).map_err(|_| MetaDecodeError::InvalidKeyUtf8 { index })?;
    if key_bytes.contains(&0) {
        return Err(MetaDecodeError::KeyContainsNul { index });
    }

    if kind == 0 && flags == 0 {
        str::from_utf8(&covered[key_end..end])
            .map_err(|_| MetaDecodeError::InvalidTextUtf8 { index })?;
    }

    Ok(ScannedEntry { end, meta_bytes })
}

fn decode_validated_entry(remaining: &[u8]) -> Option<(MetaEntryRef<'_>, &[u8])> {
    let key_len = usize::from(read_u16_le(remaining, 0)?);
    let kind = *remaining.get(2)?;
    let flags = *remaining.get(3)?;
    let value_len = usize::try_from(read_u32_le(remaining, 4)?).ok()?;
    let key_end = ENTRY_HEADER_LEN.checked_add(key_len)?;
    let entry_end = key_end.checked_add(value_len)?;
    let key = str::from_utf8(remaining.get(ENTRY_HEADER_LEN..key_end)?).ok()?;
    let bytes = remaining.get(key_end..entry_end)?;
    let value = match (kind, flags) {
        (0, 0) => MetaValueRef::Text(str::from_utf8(bytes).ok()?),
        (1, 0) => MetaValueRef::Bytes(bytes),
        _ => MetaValueRef::Extension { kind, flags, bytes },
    };
    Some((MetaEntryRef { key, value }, remaining.get(entry_end..)?))
}

fn map_envelope_error(error: EnvelopeError) -> MetaDecodeError {
    match error {
        EnvelopeError::Truncated { needed, available } => {
            MetaDecodeError::Truncated { needed, available }
        }
        EnvelopeError::UnsupportedVersion(version) => MetaDecodeError::UnsupportedVersion(version),
        EnvelopeError::PayloadLengthMismatch { expected, actual } => {
            MetaDecodeError::PayloadLengthMismatch { expected, actual }
        }
        EnvelopeError::CrcMismatch { expected, actual } => {
            MetaDecodeError::CrcMismatch { expected, actual }
        }
        EnvelopeError::SizeOverflow => MetaDecodeError::SizeOverflow,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/payload/meta.rs"]
mod tests;
