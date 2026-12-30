//! Canonical zero-allocation COBS framing and CRC16 / CRC32 / CRC32C checksums.

/// CRC16-CCITT (poly `0x1021`, init `0xFFFF`).
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

/// Standard IEEE CRC32 (poly `0xEDB8_8320`).
pub fn crc32(data: &[u8]) -> u32 {
    !update_crc32(u32::MAX, data)
}

pub(crate) fn update_crc32(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    crc
}

/// Castagnoli CRC-32C (poly `0x82F6_3B78`) for `.mirx` bundle and chunk content digests.
///
/// Its generator polynomial is coprime to the IEEE CRC-32 (`0xEDB8_8320`) trailers
/// embedded inside MIRX v1 containers, avoiding the constant-residue cancellation
/// (`0x2144_DF1C`) that occurs when hashing a MIRX chunk or container with IEEE CRC-32.
pub fn crc32c(data: &[u8]) -> u32 {
    !update_crc32c(u32::MAX, data)
}

pub(crate) fn update_crc32c(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0x82F6_3B78 & mask);
        }
    }
    crc
}

/// Maximum COBS-encoded size (including trailing `0x00`) for `raw_len` bytes + 2-byte CRC16.
pub const fn max_cobs_len(raw_len: usize) -> usize {
    let with_crc = raw_len + 2;
    with_crc + (with_crc / 254) + 2
}

struct CobsWriter<'a> {
    out: &'a mut [u8],
    code_idx: usize,
    write_idx: usize,
    code: u8,
}

impl<'a> CobsWriter<'a> {
    fn new(out: &'a mut [u8]) -> Option<Self> {
        (out.len() >= 2).then_some(Self {
            out,
            code_idx: 0,
            write_idx: 1,
            code: 1,
        })
    }

    #[inline]
    fn push(&mut self, byte: u8) -> Option<()> {
        if self.code == 0xFF {
            self.out[self.code_idx] = 0xFF;
            self.code_idx = self.write_idx;
            self.write_idx += 1;
            if self.write_idx > self.out.len() {
                return None;
            }
            self.code = 1;
        }
        if byte == 0 {
            self.out[self.code_idx] = self.code;
            self.code_idx = self.write_idx;
            self.write_idx += 1;
            if self.write_idx > self.out.len() {
                return None;
            }
            self.code = 1;
        } else {
            if self.write_idx >= self.out.len() {
                return None;
            }
            self.out[self.write_idx] = byte;
            self.write_idx += 1;
            self.code += 1;
        }
        Some(())
    }

    fn finish(self) -> Option<usize> {
        if self.write_idx >= self.out.len() {
            return None;
        }
        self.out[self.code_idx] = self.code;
        self.out[self.write_idx] = 0x00;
        Some(self.write_idx + 1)
    }
}

/// Streaming canonical COBS-encode `frame` + little-endian CRC16 into `out`,
/// terminated by `0x00`. Zero intermediate stack copies.
pub fn encode_cobs_crc16(frame: &[u8], out: &mut [u8]) -> Option<usize> {
    let crc = crc16(frame).to_le_bytes();
    let mut writer = CobsWriter::new(out)?;
    for &b in frame {
        writer.push(b)?;
    }
    writer.push(crc[0])?;
    writer.push(crc[1])?;
    writer.finish()
}

/// Decode one COBS packet (excluding the delimiter) and verify its CRC16.
/// A buffer exactly the size of the decoded frame is sufficient.
pub fn decode_cobs_crc16<'a>(encoded: &[u8], out: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut remaining = 0u8;
    let mut insert_zero = false;
    let mut trailer = [0; 2];
    let mut decoded = 0usize;
    for &byte in encoded {
        if byte == 0 {
            return None;
        }
        let value = if remaining == 0 {
            // Only a following block confirms the previous run ended in a zero.
            let separator = insert_zero;
            remaining = byte - 1;
            insert_zero = byte != 0xff;
            if !separator {
                continue;
            }
            0
        } else {
            remaining -= 1;
            byte
        };
        // Delay output by two bytes so the checksum never occupies payload space.
        if decoded >= 2 {
            *out.get_mut(decoded - 2)? = trailer[0];
        }
        trailer = [trailer[1], value];
        decoded += 1;
    }
    if remaining != 0 {
        return None;
    }
    let body = &out[..decoded.checked_sub(2)?];
    (crc16(body) == u16::from_le_bytes(trailer)).then_some(body)
}

/// Append a 2-byte little-endian CRC16 for natively packet-framed links (BLE GATT, UDP, ESP-NOW).
pub fn encode_packet_crc16(frame: &[u8], out: &mut [u8]) -> Option<usize> {
    let need = frame.len() + 2;
    if out.len() < need {
        return None;
    }
    out[..frame.len()].copy_from_slice(frame);
    let crc = crc16(frame).to_le_bytes();
    out[frame.len()] = crc[0];
    out[frame.len() + 1] = crc[1];
    Some(need)
}

/// Verify and strip the trailing CRC16 from a packet-framed payload.
pub fn decode_packet_crc16(packet: &[u8]) -> Option<&[u8]> {
    if packet.len() < 2 {
        return None;
    }
    let body_len = packet.len() - 2;
    let expected = u16::from_le_bytes([packet[body_len], packet[body_len + 1]]);
    (crc16(&packet[..body_len]) == expected).then_some(&packet[..body_len])
}

/// Stateful byte-by-byte COBS + CRC16 stream decoder shared by device and host links.
pub struct CobsStreamDecoder<const MAX_ENCODED: usize> {
    buf: [u8; MAX_ENCODED],
    len: usize,
    overflow: bool,
}

impl<const MAX_ENCODED: usize> Default for CobsStreamDecoder<MAX_ENCODED> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const MAX_ENCODED: usize> CobsStreamDecoder<MAX_ENCODED> {
    pub const fn new() -> Self {
        Self {
            buf: [0u8; MAX_ENCODED],
            len: 0,
            overflow: false,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
        self.overflow = false;
    }

    pub fn push_byte<'a>(&mut self, byte: u8, out: &'a mut [u8]) -> Option<&'a [u8]> {
        if byte == 0x00 {
            let len = self.len;
            let overflow = self.overflow;
            self.len = 0;
            self.overflow = false;
            return (!overflow && len > 0)
                .then(|| decode_cobs_crc16(&self.buf[..len], out))
                .flatten();
        }
        if !self.overflow {
            if self.len < MAX_ENCODED {
                self.buf[self.len] = byte;
                self.len += 1;
            } else {
                self.overflow = true;
            }
        }
        None
    }
}
