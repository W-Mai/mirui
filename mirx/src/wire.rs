#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(s) => {
                    offset as int + len as int <= bytes.len() as int
                        && s.len() == len
                        && s@ == bytes@.subrange(offset as int, (offset + len) as int)
                },
                None => offset as int + len as int > bytes.len() as int,
            },
))]
#[inline(always)]
pub(crate) fn slice(bytes: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    let end = offset.checked_add(len)?;
    if end > bytes.len() {
        return None;
    }
    Some(&bytes[offset..end])
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(v) => {
                    offset as int + 2 <= bytes.len() as int
                        && v == verus_proofs::spec_u16_le(bytes[offset as int], bytes[offset + 1])
                },
                None => offset as int + 2 > bytes.len() as int,
            },
))]
#[inline(always)]
pub(crate) fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let raw = slice(bytes, offset, 2)?;
    Some((raw[0] as u16) | ((raw[1] as u16) << 8))
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    ret =>
        ensures
            match ret {
                Some(v) => {
                    offset as int + 4 <= bytes.len() as int
                        && v == verus_proofs::spec_u32_le(
                            bytes[offset as int],
                            bytes[offset + 1],
                            bytes[offset + 2],
                            bytes[offset + 3],
                        )
                },
                None => offset as int + 4 > bytes.len() as int,
            },
))]
#[inline(always)]
pub(crate) fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw = slice(bytes, offset, 4)?;
    Some(
        (raw[0] as u32)
            | ((raw[1] as u32) << 8)
            | ((raw[2] as u32) << 16)
            | ((raw[3] as u32) << 24),
    )
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    requires
        offset as int + 2 <= old(bytes).len() as int,
    ensures
        final(bytes).len() == old(bytes).len(),
        final(bytes)[offset as int] == (value as u8),
        final(bytes)[offset + 1] == ((value >> 8) as u8),
        verus_proofs::spec_u16_le(final(bytes)[offset as int], final(bytes)[offset + 1]) == value,
        forall|i: int| 0 <= i < final(bytes).len() && i != offset && i != offset + 1 ==> final(bytes)[i] == old(bytes)[i],
))]
#[inline]
pub(crate) fn write_u16_le(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset] = value as u8;
    bytes[offset + 1] = (value >> 8) as u8;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_u16_le_roundtrip(value);
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    requires
        offset as int + 4 <= old(bytes).len() as int,
    ensures
        final(bytes).len() == old(bytes).len(),
        final(bytes)[offset as int] == (value as u8),
        final(bytes)[offset + 1] == ((value >> 8) as u8),
        final(bytes)[offset + 2] == ((value >> 16) as u8),
        final(bytes)[offset + 3] == ((value >> 24) as u8),
        verus_proofs::spec_u32_le(
            final(bytes)[offset as int],
            final(bytes)[offset + 1],
            final(bytes)[offset + 2],
            final(bytes)[offset + 3],
        ) == value,
        forall|i: int| 0 <= i < final(bytes).len() && (i < offset || i >= offset + 4) ==> final(bytes)[i] == old(bytes)[i],
))]
#[inline]
pub(crate) fn write_u32_le(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset] = value as u8;
    bytes[offset + 1] = (value >> 8) as u8;
    bytes[offset + 2] = (value >> 16) as u8;
    bytes[offset + 3] = (value >> 24) as u8;
    #[cfg(verus_keep_ghost)]
    proof! {
        verus_proofs::lemma_u32_le_roundtrip(value);
    }
}

#[cfg(verus_keep_ghost)]
#[path = "../proofs/verus/wire.rs"]
mod verus_proofs;

#[cfg(kani)]
#[path = "../proofs/kani/wire.rs"]
mod kani_proofs;
