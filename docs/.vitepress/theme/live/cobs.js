// Bit-exact JavaScript implementation of `mirui-live` canonical COBS framing + CRC16/CRC32/CRC32C.
// Matches `extensions/live/src/wire/cobs.rs` byte-for-byte.

export function crc16(data) {
  let crc = 0xffff;
  for (let i = 0; i < data.length; i++) {
    crc ^= data[i] << 8;
    for (let bit = 0; bit < 8; bit++) {
      if (crc & 0x8000) {
        crc = ((crc << 1) ^ 0x1021) & 0xffff;
      } else {
        crc = (crc << 1) & 0xffff;
      }
    }
  }
  return crc;
}

export function crc32(data) {
  let crc = 0xffffffff;
  for (let i = 0; i < data.length; i++) {
    crc ^= data[i];
    for (let bit = 0; bit < 8; bit++) {
      const mask = -(crc & 1);
      crc = (crc >>> 1) ^ (0xedb88320 & mask);
    }
  }
  return (~crc) >>> 0;
}

// Castagnoli CRC-32C (0x82f63b78) for `.mirx` bundle and chunk content digests.
// Coprime to MIRX's embedded IEEE CRC-32 chunk trailers so digests never cancel.
export function crc32c(data) {
  let crc = 0xffffffff;
  for (let i = 0; i < data.length; i++) {
    crc ^= data[i];
    for (let bit = 0; bit < 8; bit++) {
      const mask = -(crc & 1);
      crc = (crc >>> 1) ^ (0x82f63b78 & mask);
    }
  }
  return (~crc) >>> 0;
}

/**
 * Canonical streaming COBS-encode `frame` + little-endian CRC16 + trailing `0x00`.
 */
export function encodeCobsCrc16(frame) {
  const crc = crc16(frame);
  const totalIn = frame.length + 2;
  const out = new Uint8Array(totalIn + Math.floor(totalIn / 254) + 3);

  let codeIdx = 0;
  let writeIdx = 1;
  let code = 1;

  const pushByte = (b) => {
    if (code === 0xff) {
      out[codeIdx] = 0xff;
      codeIdx = writeIdx++;
      code = 1;
    }
    if (b === 0) {
      out[codeIdx] = code;
      codeIdx = writeIdx++;
      code = 1;
    } else {
      out[writeIdx++] = b;
      code++;
    }
  };

  for (let i = 0; i < frame.length; i++) pushByte(frame[i]);
  pushByte(crc & 0xff);
  pushByte((crc >>> 8) & 0xff);

  out[codeIdx] = code;
  out[writeIdx++] = 0x00;
  return out.subarray(0, writeIdx);
}

/**
 * Decode a COBS packet (excluding trailing `0x00`) and verify trailing CRC16.
 * Returns a Uint8Array view of the verified inner frame, or `null` on error.
 */
export function decodeCobsCrc16(encoded) {
  if (!encoded || encoded.length === 0) return null;
  const out = new Uint8Array(encoded.length);
  let readIdx = 0;
  let writeIdx = 0;

  while (readIdx < encoded.length) {
    const code = encoded[readIdx++];
    if (code === 0) return null;
    const copyLen = code - 1;
    if (readIdx + copyLen > encoded.length || writeIdx + copyLen > out.length) {
      return null;
    }
    out.set(encoded.subarray(readIdx, readIdx + copyLen), writeIdx);
    readIdx += copyLen;
    writeIdx += copyLen;
    if (code < 0xff && readIdx < encoded.length) {
      if (writeIdx >= out.length) return null;
      out[writeIdx++] = 0;
    }
  }

  if (writeIdx < 2) return null;
  const bodyLen = writeIdx - 2;
  const expected = out[bodyLen] | (out[bodyLen + 1] << 8);
  const body = out.subarray(0, bodyLen);
  return crc16(body) === expected ? body : null;
}

/**
 * Stateful COBS stream decoder matching Rust `CobsStreamDecoder` (overflow-safe).
 */
export class CobsStreamDecoder {
  constructor(maxEncoded = 2048) {
    this.buf = new Uint8Array(maxEncoded);
    this.len = 0;
    this.overflow = false;
  }

  reset() {
    this.len = 0;
    this.overflow = false;
  }

  feed(chunk, onFrame) {
    for (let i = 0; i < chunk.length; i++) {
      const b = chunk[i];
      if (b === 0x00) {
        const len = this.len;
        const overflow = this.overflow;
        this.len = 0;
        this.overflow = false;
        if (!overflow && len > 0) {
          const decoded = decodeCobsCrc16(this.buf.subarray(0, len));
          if (decoded) onFrame(decoded);
        }
      } else if (!this.overflow) {
        if (this.len < this.buf.length) {
          this.buf[this.len++] = b;
        } else {
          this.overflow = true;
        }
      }
    }
  }
}
