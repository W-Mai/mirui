use crate::ColorFormat;

/// Reads a packed palette index at an MSB-first bit offset in one row. The caller checks the image width when the row contains padding.
#[inline]
pub fn read_index_at(row: &[u8], bit_offset: usize, format: ColorFormat) -> Option<u8> {
    let depth = format.indexed_bit_depth()?;
    let byte = bit_offset / 8;
    let bit = (bit_offset % 8) as u8;
    let mut value = *row.get(byte)? << bit;
    if bit + depth > 8 {
        value |= *row.get(byte + 1)? >> (8 - bit);
    }
    Some(value >> (8 - depth))
}

/// Copies validated MSB-first sample bits while preserving neighbouring bits.
/// Starts are intra-byte offsets; the caller has already checked both spans.
pub(crate) fn copy(
    source: &[u8],
    mut source_bit: u8,
    target: &mut [u8],
    mut target_bit: u8,
    mut bits: u64,
) {
    debug_assert!(source_bit < 8 && target_bit < 8);
    debug_assert!(u64::from(source_bit) + bits <= source.len() as u64 * 8);
    debug_assert!(u64::from(target_bit) + bits <= target.len() as u64 * 8);
    let mut source_byte = 0;
    let mut target_byte = 0;
    while bits != 0 {
        if source_bit == 0 && target_bit == 0 && bits >= 8 {
            let bytes = (bits / 8) as usize;
            target[target_byte..target_byte + bytes]
                .copy_from_slice(&source[source_byte..source_byte + bytes]);
            source_byte += bytes;
            target_byte += bytes;
            bits %= 8;
            continue;
        }
        let take = bits.min(u64::from(8 - target_bit)) as u8;
        let mut value = source[source_byte] << source_bit;
        if source_bit + take > 8 {
            value |= source[source_byte + 1] >> (8 - source_bit);
        }
        let mask = (0xff >> (8 - take)) << (8 - target_bit - take);
        target[target_byte] = (target[target_byte] & !mask) | ((value >> target_bit) & mask);
        source_bit += take;
        source_byte += usize::from(source_bit / 8);
        source_bit %= 8;
        target_bit += take;
        target_byte += usize::from(target_bit / 8);
        target_bit %= 8;
        bits -= u64::from(take);
    }
}

/// Clears MSB-first samples while preserving neighbouring bits.
pub(super) fn clear(target: &mut [u8], mut target_bit: u8, mut bits: u64) {
    debug_assert!(target_bit < 8);
    debug_assert!(u64::from(target_bit) + bits <= target.len() as u64 * 8);
    let mut target_byte = 0;
    while bits != 0 {
        if target_bit == 0 && bits >= 8 {
            let bytes = (bits / 8) as usize;
            target[target_byte..target_byte + bytes].fill(0);
            target_byte += bytes;
            bits %= 8;
            continue;
        }
        let take = bits.min(u64::from(8 - target_bit)) as u8;
        let mask = (0xff >> (8 - take)) << (8 - target_bit - take);
        target[target_byte] &= !mask;
        target_bit += take;
        target_byte += usize::from(target_bit / 8);
        target_bit %= 8;
        bits -= u64::from(take);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/image/samples.rs"]
mod tests;
