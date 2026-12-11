//! Canonical zero-allocation COBS framing and CRC16/CRC32 checksums.
//!
//! All functions operate purely on caller-provided slices (`#![no_std]`, zero `alloc`).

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

/// Standard IEEE CRC32.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Maximum COBS-encoded size (including the trailing `0x00` delimiter) for a raw
/// payload + 2-byte CRC16 of `raw_len` bytes.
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
        if out.len() < 2 {
            return None;
        }
        Some(Self {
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
/// terminated by a trailing `0x00` delimiter. Zero intermediate stack copies.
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

/// Decode one COBS packet (excluding the trailing `0x00` delimiter) into `out`
/// and verify its trailing CRC16. Returns the verified inner frame slice.
pub fn decode_cobs_crc16<'a>(encoded: &[u8], out: &'a mut [u8]) -> Option<&'a [u8]> {
    if encoded.is_empty() {
        return None;
    }
    let mut read_idx = 0usize;
    let mut write_idx = 0usize;

    while read_idx < encoded.len() {
        let code = encoded[read_idx];
        if code == 0 {
            return None;
        }
        read_idx += 1;
        let copy_len = usize::from(code - 1);
        if read_idx + copy_len > encoded.len() || write_idx + copy_len > out.len() {
            return None;
        }
        out[write_idx..write_idx + copy_len]
            .copy_from_slice(&encoded[read_idx..read_idx + copy_len]);
        read_idx += copy_len;
        write_idx += copy_len;
        if code < 0xFF && read_idx < encoded.len() {
            if write_idx >= out.len() {
                return None;
            }
            out[write_idx] = 0;
            write_idx += 1;
        }
    }

    if write_idx < 2 {
        return None;
    }
    let body_len = write_idx - 2;
    let expected_crc = u16::from_le_bytes([out[body_len], out[body_len + 1]]);
    if crc16(&out[..body_len]) != expected_crc {
        return None;
    }
    Some(&out[..body_len])
}

/// Append a 2-byte little-endian CRC16 for packet-framed links (BLE GATT, UDP, ESP-NOW)
/// that already have native packet boundaries and do not need COBS stuffing.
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

/// Verify and strip the trailing CRC16 from a packet-framed link payload.
pub fn decode_packet_crc16(packet: &[u8]) -> Option<&[u8]> {
    if packet.len() < 2 {
        return None;
    }
    let body_len = packet.len() - 2;
    let expected = u16::from_le_bytes([packet[body_len], packet[body_len + 1]]);
    if crc16(&packet[..body_len]) != expected {
        return None;
    }
    Some(&packet[..body_len])
}

/// Stateful byte-by-byte COBS + CRC16 stream decoder shared by both device firmware
/// and host transports. Properly discards overflowing corrupted frames until the next
/// `0x00` delimiter so tail garbage is never misread as a new frame.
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

    /// Feed a single byte from the stream. Returns `Some(frame)` when a complete,
    /// CRC16-verified frame has been decoded into `out`.
    pub fn push_byte<'a>(&mut self, byte: u8, out: &'a mut [u8]) -> Option<&'a [u8]> {
        if byte == 0x00 {
            let len = self.len;
            let overflow = self.overflow;
            self.len = 0;
            self.overflow = false;
            if !overflow && len > 0 {
                return decode_cobs_crc16(&self.buf[..len], out);
            }
            return None;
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
