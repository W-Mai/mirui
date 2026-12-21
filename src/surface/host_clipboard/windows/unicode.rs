use alloc::vec::Vec;

use crate::ui::clipboard::ClipboardError;

pub(super) fn encode(text: &[u8]) -> Result<Vec<u8>, ClipboardError> {
    let text = core::str::from_utf8(text).map_err(|_| ClipboardError::InvalidData)?;
    if text.as_bytes().contains(&0) {
        return Err(ClipboardError::InvalidData);
    }
    let bytes = text
        .encode_utf16()
        .count()
        .checked_add(1)
        .and_then(|units| units.checked_mul(2))
        .ok_or(ClipboardError::Capacity)?;
    let mut encoded = Vec::new();
    encoded
        .try_reserve_exact(bytes)
        .map_err(|_| ClipboardError::Capacity)?;
    for unit in text.encode_utf16().chain(core::iter::once(0)) {
        encoded.extend_from_slice(&unit.to_le_bytes());
    }
    Ok(encoded)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Vec<u8>, ClipboardError> {
    let units = || {
        bytes
            .chunks_exact(2)
            .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
    };
    let end = units()
        .position(|unit| unit == 0)
        .ok_or(ClipboardError::InvalidData)?;
    decode_units(units().take(end))
}

pub(super) fn decode_units(
    units: impl Iterator<Item = u16> + Clone,
) -> Result<Vec<u8>, ClipboardError> {
    let decoded = || char::decode_utf16(units.clone());
    let length = decoded().try_fold(0usize, |bytes, character| {
        bytes
            .checked_add(
                character
                    .map_err(|_| ClipboardError::InvalidData)?
                    .len_utf8(),
            )
            .ok_or(ClipboardError::Capacity)
    })?;
    let mut text = Vec::new();
    text.try_reserve_exact(length)
        .map_err(|_| ClipboardError::Capacity)?;
    for character in decoded() {
        let mut buffer = [0; 4];
        text.extend_from_slice(
            character
                .map_err(|_| ClipboardError::InvalidData)?
                .encode_utf8(&mut buffer)
                .as_bytes(),
        );
    }
    Ok(text)
}

#[cfg(test)]
#[path = "../../../../tests/unit/surface/host_clipboard/windows/unicode.rs"]
mod tests;
