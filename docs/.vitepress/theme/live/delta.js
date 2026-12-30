// Copy-Literal differential `.mirx` patch encoder & chunk-digest scanner
// matching `extensions/live/src/wire/delta.rs` byte-for-byte.

import { crc32, crc32c } from './cobs.js';

export const DELTA_OP_LITERAL_LONG = 0x80;
export const DELTA_OP_COPY_BASE = 0x81;
export const DELTA_OP_ZERO_FILL = 0x82;

export const DELTA_MIN_TARGET_BYTES = 512;
export const DELTA_MAX_RATIO_PCT = 85;

const MIRX_CHUNK_HEADER_LEN = 44;
const MIRX_CHUNK_ENTRY_LEN = 16;
const MIN_COPY_MATCH = 16;
const MIN_ZERO_RUN = 8;
const HASH_BITS = 14;
const HASH_SLOTS = 1 << HASH_BITS;
const HASH_MASK = HASH_SLOTS - 1;
const EMPTY_SLOT = -1;

/**
 * Parse chunk digests from a validated MIRX v1 chunk-layout container.
 * Returns `null` for flat images, raw bytecode, or malformed headers.
 */
export function parseMirxChunkDigests(mirx) {
  if (!(mirx instanceof Uint8Array) || mirx.length < MIRX_CHUNK_HEADER_LEN) return null;
  if (
    mirx[0] !== 0x4d || mirx[1] !== 0x49 || mirx[2] !== 0x52 || mirx[3] !== 0x58
    || mirx[4] !== 1 || mirx[5] !== 0 || mirx[6] !== 1 || mirx[7] !== 0
    || mirx[10] !== 0 || mirx[11] !== 0
    || mirx[36] !== 0 || mirx[37] !== 0 || mirx[38] !== 0 || mirx[39] !== 0
  ) {
    return null;
  }
  const view = new DataView(mirx.buffer, mirx.byteOffset, mirx.byteLength);
  const storedCrc = view.getUint32(40, true);
  if (storedCrc !== crc32(mirx.subarray(0, 40))) return null;

  const chunkCount = view.getUint16(8, true);
  const tableOff = view.getUint32(12, true);
  const fileSize = view.getUint32(16, true);
  if (fileSize > mirx.length) return null;
  if (tableOff + chunkCount * MIRX_CHUNK_ENTRY_LEN > mirx.length) return null;

  const out = [];
  for (let i = 0; i < chunkCount; i++) {
    const e = tableOff + i * MIRX_CHUNK_ENTRY_LEN;
    if (mirx[e + 12] !== 0 || mirx[e + 13] !== 0 || mirx[e + 14] !== 0 || mirx[e + 15] !== 0) {
      return null;
    }
    const chunk_type = view.getUint16(e, true);
    const offset = view.getUint32(e + 4, true);
    const size = view.getUint32(e + 8, true);
    if (offset + size > mirx.length) return null;
    out.push({
      chunk_type,
      offset,
      size,
      crc32: crc32c(mirx.subarray(offset, offset + size)),
    });
  }
  return out;
}

class PatchBuilder {
  constructor() {
    this.parts = [];
    this.totalLen = 0;
    this.lit = [];
    this.pendingKind = 0; // 0 = none, 1 = copy, 2 = zero, 3 = lit
    this.copyOff = 0;
    this.copyLen = 0;
    this.zeroLen = 0;
  }

  _emitBytes(u8) {
    this.parts.push(u8);
    this.totalLen += u8.length;
  }

  _flush() {
    const kind = this.pendingKind;
    this.pendingKind = 0;
    if (kind === 1) {
      const b = new Uint8Array(9);
      const v = new DataView(b.buffer);
      b[0] = DELTA_OP_COPY_BASE;
      v.setUint32(1, this.copyOff >>> 0, true);
      v.setUint32(5, this.copyLen >>> 0, true);
      this._emitBytes(b);
    } else if (kind === 2) {
      const b = new Uint8Array(5);
      const v = new DataView(b.buffer);
      b[0] = DELTA_OP_ZERO_FILL;
      v.setUint32(1, this.zeroLen >>> 0, true);
      this._emitBytes(b);
    } else if (kind === 3) {
      const len = this.lit.length;
      if (len > 512) {
        const b = new Uint8Array(5 + len);
        const v = new DataView(b.buffer);
        b[0] = DELTA_OP_LITERAL_LONG;
        v.setUint32(1, len >>> 0, true);
        b.set(this.lit, 5);
        this._emitBytes(b);
      } else {
        for (let i = 0; i < len; i += 128) {
          const end = Math.min(i + 128, len);
          const n = end - i;
          const b = new Uint8Array(1 + n);
          b[0] = n - 1;
          for (let j = 0; j < n; j++) b[1 + j] = this.lit[i + j];
          this._emitBytes(b);
        }
      }
      this.lit.length = 0;
    }
  }

  pushCopy(baseOff, len) {
    if (len <= 0) return;
    if (this.pendingKind === 1 && this.copyOff + this.copyLen === baseOff) {
      this.copyLen += len;
      return;
    }
    this._flush();
    this.pendingKind = 1;
    this.copyOff = baseOff;
    this.copyLen = len;
  }

  pushZero(len) {
    if (len <= 0) return;
    if (this.pendingKind === 2) {
      this.zeroLen += len;
      return;
    }
    this._flush();
    this.pendingKind = 2;
    this.zeroLen = len;
  }

  pushLiteralByte(byte) {
    if (this.pendingKind !== 3) {
      this._flush();
      this.pendingKind = 3;
    }
    this.lit.push(byte & 0xff);
  }

  pushLiteralSlice(slice) {
    let pos = 0;
    while (pos < slice.length) {
      if (slice[pos] === 0) {
        let end = pos + 1;
        while (end < slice.length && slice[end] === 0) end++;
        if (end - pos >= MIN_ZERO_RUN) {
          this.pushZero(end - pos);
          pos = end;
          continue;
        }
      }
      if (this.pendingKind !== 3) {
        this._flush();
        this.pendingKind = 3;
      }
      const start = pos;
      pos++;
      while (pos < slice.length) {
        if (slice[pos] === 0) {
          let z = pos + 1;
          while (z < slice.length && slice[z] === 0 && z - pos < MIN_ZERO_RUN) z++;
          if (z - pos >= MIN_ZERO_RUN) break;
        }
        pos++;
      }
      for (let i = start; i < pos; i++) this.lit.push(slice[i]);
    }
  }

  finish() {
    this._flush();
    const out = new Uint8Array(this.totalLen);
    let off = 0;
    for (const part of this.parts) {
      out.set(part, off);
      off += part.length;
    }
    return out;
  }
}

function hash16(buf, pos) {
  let h = 2166136261 >>> 0;
  for (let i = 0; i < 16; i += 4) {
    const w = (buf[pos + i] | (buf[pos + i + 1] << 8) | (buf[pos + i + 2] << 16) | (buf[pos + i + 3] << 24)) >>> 0;
    h = Math.imul(h ^ w, 16777619) >>> 0;
  }
  return ((h ^ (h >>> 14)) >>> 0) & HASH_MASK;
}

function sliceEq(a, aOff, b, bOff, len) {
  for (let i = 0; i < len; i++) {
    if (a[aOff + i] !== b[bOff + i]) return false;
  }
  return true;
}

function stageAMatches(base, baseChunks, target) {
  const targetChunks = parseMirxChunkDigests(target);
  if (!targetChunks || !baseChunks.length) return [];
  const matches = [];
  for (const tc of targetChunks) {
    if (tc.size < 12 || tc.offset + tc.size > target.length) continue;
    const found = baseChunks.find((bc) => {
      if (bc.chunk_type !== tc.chunk_type || bc.size !== tc.size || bc.crc32 !== tc.crc32) {
        return false;
      }
      if (base) {
        if (bc.offset + bc.size > base.length) return false;
        return sliceEq(base, bc.offset, target, tc.offset, tc.size);
      }
      return true;
    });
    if (found) {
      matches.push({ tStart: tc.offset, tEnd: tc.offset + tc.size, bStart: found.offset });
    }
  }
  matches.sort((a, b) => a.tStart - b.tStart);
  const filtered = [];
  let cursor = 0;
  for (const m of matches) {
    if (m.tStart >= cursor) {
      cursor = m.tEnd;
      filtered.push(m);
    }
  }
  return filtered;
}

function buildBaseIndex(base, skipRanges) {
  const slot0 = new Int32Array(HASH_SLOTS).fill(EMPTY_SLOT);
  const slot1 = new Int32Array(HASH_SLOTS).fill(EMPTY_SLOT);
  if (base.length < MIN_COPY_MATCH) return { slot0, slot1 };
  const maxI = base.length - MIN_COPY_MATCH;
  let skipIdx = 0;
  for (let i = 0; i <= maxI;) {
    while (skipIdx < skipRanges.length && skipRanges[skipIdx][1] <= i) skipIdx++;
    const skipped = skipIdx < skipRanges.length && i >= skipRanges[skipIdx][0] && i < skipRanges[skipIdx][1];
    const h = hash16(base, i);
    if (slot0[h] === EMPTY_SLOT) slot0[h] = i;
    else slot1[h] = i;
    i += skipped ? 32 : 1;
  }
  return { slot0, slot1 };
}

function bestMatch(index, base, target, tPos, tEnd, hint0, hint1) {
  const avail = tEnd - tPos;
  if (avail < MIN_COPY_MATCH) return null;
  const h = hash16(target, tPos);
  const cands = [tPos, hint0, hint1, index.slot0[h], index.slot1[h]];
  let bestOff = 0;
  let bestLen = 0;
  for (const cand of cands) {
    if (cand < 0 || cand + MIN_COPY_MATCH > base.length) continue;
    if (!sliceEq(base, cand, target, tPos, MIN_COPY_MATCH)) continue;
    const maxLen = Math.min(avail, base.length - cand);
    let len = MIN_COPY_MATCH;
    while (len < maxLen && base[cand + len] === target[tPos + len]) len++;
    if (len > bestLen) {
      bestLen = len;
      bestOff = cand;
      if (bestLen === avail) break;
    }
  }
  return bestLen >= MIN_COPY_MATCH ? { off: bestOff, len: bestLen } : null;
}

function encodeGap(builder, base, index, target, gapStart, gapEnd) {
  let pos = gapStart;
  let prevTEnd = -1;
  let prevBEnd = -1;
  while (pos < gapEnd) {
    if (target[pos] === 0) {
      let end = pos + 1;
      while (end < gapEnd && target[end] === 0) end++;
      if (end - pos >= MIN_ZERO_RUN) {
        builder.pushZero(end - pos);
        pos = end;
        continue;
      }
    }
    let hint0 = -1;
    let hint1 = -1;
    if (prevTEnd >= 0 && pos >= prevTEnd && pos - prevTEnd <= 256) {
      hint0 = prevBEnd;
      hint1 = prevBEnd + (pos - prevTEnd);
    }
    const m = bestMatch(index, base, target, pos, gapEnd, hint0, hint1);
    if (m) {
      builder.pushCopy(m.off, m.len);
      pos += m.len;
      prevTEnd = pos;
      prevBEnd = m.off + m.len;
    } else {
      builder.pushLiteralByte(target[pos]);
      pos++;
    }
  }
}

export function encodeMirxDelta(base, target) {
  const builder = new PatchBuilder();
  if (!target.length) return builder.finish();
  if (!base || !base.length) {
    builder.pushLiteralSlice(target);
    return builder.finish();
  }
  const baseChunks = parseMirxChunkDigests(base) || [];
  const matched = baseChunks.length ? stageAMatches(base, baseChunks, target) : [];

  let needsIndex = false;
  let cursor = 0;
  for (const m of matched) {
    if (m.tStart - cursor >= MIN_COPY_MATCH) {
      needsIndex = true;
      break;
    }
    cursor = m.tEnd;
  }
  if (target.length - cursor >= MIN_COPY_MATCH) needsIndex = true;

  const index = needsIndex
    ? buildBaseIndex(
      base,
      matched.map((m) => [m.bStart, m.bStart + (m.tEnd - m.tStart)]).sort((a, b) => a[0] - b[0]),
    )
    : null;

  let pos = 0;
  for (const m of matched) {
    if (pos < m.tStart) {
      if (index) encodeGap(builder, base, index, target, pos, m.tStart);
      else builder.pushLiteralSlice(target.subarray(pos, m.tStart));
    }
    builder.pushCopy(m.bStart, m.tEnd - m.tStart);
    pos = m.tEnd;
  }
  if (pos < target.length) {
    if (index) encodeGap(builder, base, index, target, pos, target.length);
    else builder.pushLiteralSlice(target.subarray(pos));
  }
  return builder.finish();
}

export function encodeMirxDeltaFromChunkDigests(baseChunks, target) {
  if (!Array.isArray(baseChunks) || !baseChunks.length || !target.length) return null;
  const matched = stageAMatches(null, baseChunks, target);
  if (!matched.length) return null;
  const builder = new PatchBuilder();
  let pos = 0;
  for (const m of matched) {
    if (pos < m.tStart) builder.pushLiteralSlice(target.subarray(pos, m.tStart));
    builder.pushCopy(m.bStart, m.tEnd - m.tStart);
    pos = m.tEnd;
  }
  if (pos < target.length) builder.pushLiteralSlice(target.subarray(pos));
  return builder.finish();
}

export function encodeMirxDeltaIfSmaller(base, target) {
  if (!base || !base.length || target.length <= DELTA_MIN_TARGET_BYTES) return null;
  const patch = encodeMirxDelta(base, target);
  const limit = Math.floor((target.length * DELTA_MAX_RATIO_PCT) / 100);
  return patch.length < limit ? patch : null;
}

export function encodeMirxDeltaFromChunkDigestsIfSmaller(baseChunks, target) {
  if (!Array.isArray(baseChunks) || !baseChunks.length || target.length <= DELTA_MIN_TARGET_BYTES) {
    return null;
  }
  const patch = encodeMirxDeltaFromChunkDigests(baseChunks, target);
  if (!patch) return null;
  const limit = Math.floor((target.length * DELTA_MAX_RATIO_PCT) / 100);
  return patch.length < limit ? patch : null;
}

/** Reference decoder used for testing wire compatibility with Rust `DeltaDecoder`. */
export function decodeMirxDelta(patch, base, targetLen) {
  const out = new Uint8Array(targetLen);
  const view = new DataView(patch.buffer, patch.byteOffset, patch.byteLength);
  let p = 0;
  let w = 0;
  while (p < patch.length) {
    const tag = patch[p++];
    if (tag <= 0x7f) {
      const len = tag + 1;
      if (p + len > patch.length || w + len > targetLen) throw new Error('literal out of bounds');
      out.set(patch.subarray(p, p + len), w);
      p += len;
      w += len;
    } else if (tag === DELTA_OP_LITERAL_LONG) {
      if (p + 4 > patch.length) throw new Error('truncated literal long');
      const len = view.getUint32(p, true);
      p += 4;
      if (!len || p + len > patch.length || w + len > targetLen) throw new Error('literal long oob');
      out.set(patch.subarray(p, p + len), w);
      p += len;
      w += len;
    } else if (tag === DELTA_OP_COPY_BASE) {
      if (p + 8 > patch.length) throw new Error('truncated copy base');
      const off = view.getUint32(p, true);
      const len = view.getUint32(p + 4, true);
      p += 8;
      if (!len || off + len > base.length || w + len > targetLen) throw new Error('copy base oob');
      out.set(base.subarray(off, off + len), w);
      w += len;
    } else if (tag === DELTA_OP_ZERO_FILL) {
      if (p + 4 > patch.length) throw new Error('truncated zero fill');
      const len = view.getUint32(p, true);
      p += 4;
      if (!len || w + len > targetLen) throw new Error('zero fill oob');
      out.fill(0, w, w + len);
      w += len;
    } else {
      throw new Error(`invalid delta opcode 0x${tag.toString(16)}`);
    }
  }
  if (w !== targetLen) throw new Error(`incomplete target ${w}/${targetLen}`);
  return out;
}
