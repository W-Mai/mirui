// Binary wire codecs for the `mirui-live` protocol (matching `extensions/live/src/wire/*`).

export const PROTOCOL_VERSION = 1;
export const DEFAULT_MAX_CHUNK = 224;
export const MAX_XRAY_BOXES = 24;
export const NATIVE_MANIFEST = 1 << 9;
export const CAP_PIN_MODULE = 1 << 10;
export const CAP_DELTA_TRANSFER = 1 << 11;
export const CAP_PERF_STATS = 1 << 12;
export const CAP_PERF_TRACE = 1 << 13;
export const CAP_SCREENSHOT = 1 << 14;
export const CAP_NODE_INSPECT = 1 << 15;
export const CAP_LOG_HISTORY = 1 << 16;
export const CAP_CRASH_LOG = 1 << 17;
export const CAP_MODEL_SCHEMA = 1 << 18;
export const RUNTIME_MODE = { AOT: 0, MRVM: 1 };
export const MANIFEST_VERSION = 1;
export const API_FLAG_HAS_DESC = 1 << 0;
export const MANIFEST_HEADER = 19;
export const MAX_MANIFEST_BYTES = 1 << 20;
export const API_DESC_HEADER = 19;
export const MAX_API_DESC_BYTES = 128 * 1024;

export const COLOR_FORMAT = {
  RGBA8888: 0,
  BGRA8888: 1,
  RGB888: 2,
  RGB565: 3,
  RGB565_SWAPPED: 4,
};

export const COLOR_FORMAT_LABELS = [
  'RGBA8888',
  'BGRA8888',
  'RGB888',
  'RGB565',
  'RGB565 (BE)',
];

export function colorFormatLabel(code) {
  return COLOR_FORMAT_LABELS[code] || 'RGBA8888';
}

export const SHELL_KIND = {
  NONE: 0,
  DEV_BOARD: 1,
  WATCH: 2,
  HANDHELD: 3,
  BAR: 4,
  PARAMETRIC: 5,
};

export const SHELL_FITTINGS = {
  NONE: 0,
  USB_BOTTOM: 1 << 0,
  SIDE_BUTTON_RIGHT: 1 << 1,
  SIDE_BUTTON_LEFT: 1 << 2,
  CROWN_RIGHT: 1 << 3,
  SPEAKER_BOTTOM: 1 << 4,
  TOP_BUTTON: 1 << 5,
};

export const MSG = {
  // Host -> Device
  HELLO: 0x01,
  PING: 0x02,
  MODULE_BEGIN: 0x03,
  MODULE_CHUNK: 0x04,
  MODULE_COMMIT: 0x05,
  MODULE_ABORT: 0x06,
  SELECT_PREVIEW: 0x07,
  SET_THEME: 0x08,
  SET_COLOR_TOKEN: 0x09,
  RESET_COLOR_TOKENS: 0x0a,
  SET_LOCALE: 0x0b,
  SET_XRAY: 0x0c,
  POINTER: 0x0d,
  SET_MODEL_FIELD: 0x0e,
  SET_PLAYBACK: 0x0f,
  QUERY_LAYOUT: 0x10,
  QUERY_MODELS: 0x11,
  QUERY_CAPS: 0x12,
  QUERY_API_DESC: 0x13,
  SET_POWER_LEVEL: 0x14,
  PIN_MODULE: 0x15,
  MODULE_DELTA_BEGIN: 0x16,
  QUERY_ACTIVE_CHUNKS: 0x17,
  QUERY_PERF: 0x18,
  TRACE_START: 0x19,
  TRACE_STOP: 0x1a,
  QUERY_TRACE_PAGE: 0x1b,
  QUERY_LOG_HISTORY: 0x1c,
  QUERY_NODE: 0x1d,
  QUERY_FRAMEBUFFER: 0x1e,
  QUERY_MODEL_SCHEMA: 0x1f,
  QUERY_CRASH: 0x20,
  CLEAR_CRASH: 0x21,

  // Device -> Host
  WELCOME: 0x81,
  PONG: 0x82,
  ACK: 0x83,
  MODULE_STATUS: 0x84,
  TELEMETRY: 0x85,
  LOG: 0x86,
  LAYOUT_SNAPSHOT: 0x87,
  MODEL_DELTA: 0x88,
  DEVICE_POINTER: 0x89,
  CAPS_MANIFEST: 0x8a,
  RENDER_STATUS: 0x8b,
  API_DESC_PAGE: 0x8c,
  DISPLAY_CHANGED: 0x8d,
  ACTIVE_CHUNKS_PAGE: 0x8e,
  PERF_SNAPSHOT: 0x8f,
  TRACE_PAGE: 0x90,
  NODE_DETAIL: 0x91,
  FRAMEBUFFER_PAGE: 0x92,
  MODEL_SCHEMA_PAGE: 0x93,
  CRASH_PAGE: 0x94,
};

export const STATUS = {
  OK: 0,
  TOO_LARGE: 1,
  OUT_OF_MEMORY: 2,
  OUT_OF_ORDER: 3,
  INCOMPLETE: 4,
  CRC_MISMATCH: 5,
  INVALID_PAYLOAD: 6,
  NOT_FOUND: 7,
  BUSY: 8,
  UNSUPPORTED: 9,
  TIMEOUT: 10,
  VM_ERROR: 11,
  STORAGE_ERROR: 12,
  BASE_MISMATCH: 13,
};

const POINTER_NAMES = ['down', 'move', 'up'];
const textEncoder = new TextEncoder();
const textDecoder = new TextDecoder();
const diagnosticDecoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

export class WireWriter {
  constructor(capacity = 512) {
    this.buf = new Uint8Array(capacity);
    this.view = new DataView(this.buf.buffer);
    this.pos = 0;
  }

  u8(v) {
    this.buf[this.pos++] = v & 0xff;
  }
  bool(v) {
    this.u8(v ? 1 : 0);
  }
  u16(v) {
    this.view.setUint16(this.pos, v & 0xffff, true);
    this.pos += 2;
  }
  i16(v) {
    this.view.setInt16(this.pos, Math.max(-32768, Math.min(32767, Math.round(v || 0))), true);
    this.pos += 2;
  }
  u32(v) {
    this.view.setUint32(this.pos, v >>> 0, true);
    this.pos += 4;
  }
  i32(v) {
    this.view.setInt32(this.pos, v | 0, true);
    this.pos += 4;
  }
  bytes(arr) {
    this.buf.set(arr, this.pos);
    this.pos += arr.length;
  }
  strU8(str, maxLen = 64) {
    const raw = textEncoder.encode(String(str || ''));
    const len = Math.min(raw.length, maxLen, 255);
    this.u8(len);
    this.bytes(raw.subarray(0, len));
  }
  rect(r) {
    const x = r ? r.x : 0;
    const y = r ? r.y : 0;
    const w = r ? r.w : 0;
    const h = r ? r.h : 0;
    this.i16(x);
    this.i16(y);
    this.u16(w);
    this.u16(h);
  }
  wireVal(kind, rawValue) {
    const rawStr = String(rawValue ?? '');
    const s = rawStr.trim();
    const k = String(kind || '').toLowerCase();
    if (k === 'string' || k === 'str' || k === 'textdocument') {
      this.u8(4);
      this.strU8(rawStr, 128);
      return;
    }
    if (k === 'bool' || (!k && (s === 'true' || s === 'false'))) {
      this.u8(1);
      this.bool(s === 'true' || s === '1');
      return;
    }
    if (
      (k === 'i8' || k === 'i16' || k === 'i32' || k === 'isize')
      || (!k && /^-?\d+$/.test(s))
    ) {
      const n = parseInt(s, 10) || 0;
      if (n >= -2147483648 && n <= 2147483647) {
        this.u8(2);
        this.i32(n);
        return;
      }
    }
    if (k === 'u8' || k === 'u16' || k === 'u32' || k === 'usize') {
      const n = parseInt(s, 10) || 0;
      if (n >= 0 && n <= 2147483647) {
        this.u8(2);
        this.i32(n);
        return;
      }
      this.u8(4);
      this.strU8(s, 128);
      return;
    }
    if (k === 'fixed' || (!k && /^-?\d+\.\d+$/.test(s))) {
      this.u8(3);
      this.i32(Math.round((parseFloat(s) || 0) * 256));
      return;
    }
    this.u8(4);
    this.strU8(s, 128);
  }

  finish() {
    return this.buf.subarray(0, this.pos);
  }
}

export class WireReader {
  constructor(bytes) {
    this.bytes = bytes;
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    this.pos = 0;
  }

  has(n) {
    return this.pos + n <= this.bytes.length;
  }
  u8() {
    if (!this.has(1)) return null;
    return this.bytes[this.pos++];
  }
  bool() {
    const b = this.u8();
    return b === null ? null : b !== 0;
  }
  u16() {
    if (!this.has(2)) return null;
    const v = this.view.getUint16(this.pos, true);
    this.pos += 2;
    return v;
  }
  i16() {
    if (!this.has(2)) return null;
    const v = this.view.getInt16(this.pos, true);
    this.pos += 2;
    return v;
  }
  u32() {
    if (!this.has(4)) return null;
    const v = this.view.getUint32(this.pos, true);
    this.pos += 4;
    return v;
  }
  i32() {
    if (!this.has(4)) return null;
    const v = this.view.getInt32(this.pos, true);
    this.pos += 4;
    return v;
  }
  strU8() {
    const len = this.u8();
    if (len === null || !this.has(len)) return null;
    const s = textDecoder.decode(this.bytes.subarray(this.pos, this.pos + len));
    this.pos += len;
    return s;
  }
  wireVal() {
    const tag = this.u8();
    if (tag === 1) return { kind: 'Bool', value: this.bool() };
    if (tag === 2) return { kind: 'I32', value: this.i32() };
    if (tag === 3) {
      const bits = this.i32();
      return bits === null ? null : { kind: 'Fixed', value: bits / 256.0 };
    }
    if (tag === 4) return { kind: 'Str', value: this.strU8() };
    return null;
  }
}

export function encodeFrame(msgId, seq, writeBody, capacity = 320) {
  const w = new WireWriter(capacity);
  w.u8(msgId);
  w.u16(seq);
  if (writeBody) writeBody(w);
  return w.finish();
}

export function decodeDeviceFrame(frame) {
  if (!frame || frame.length < 3) return null;
  const r = new WireReader(frame);
  const msgId = r.u8();
  const seq = r.u16();

  const decoder = DEVICE_DECODERS[msgId];
  if (!decoder) return { type: 'custom', msg_id: msgId, seq, body: frame.subarray(3) };
  const parsed = decoder(r, seq);
  return parsed ? { ...parsed, _seq: seq } : null;
}

function readDiagnostic(r, maxLength) {
  const len = r.u8();
  if (len === null || len > maxLength || r.pos + len !== r.bytes.length) return null;
  try {
    return diagnosticDecoder.decode(r.bytes.subarray(r.pos));
  } catch {
    return null;
  }
}

const DEVICE_DECODERS = {
  [MSG.WELCOME]: (r) => {
    if (!r.has(27)) return null;
    const msg = {
      type: 'welcome',
      session: r.u32(),
      proto_version: r.u8(),
      w: r.u16(),
      h: r.u16(),
      max_frame: r.u16(),
      max_chunk: r.u16(),
      max_module_bytes: r.u32(),
      window_size: r.u8(),
      caps: r.u32(),
      free_heap: r.u32(),
      device_name: r.strU8(),
    };
    if (msg.device_name === null || !r.has(23)) return null;
    const scale_q8 = r.u16();
    if (!scale_q8) return null;
    const color_format = r.u8();
    if (color_format === null || color_format > COLOR_FORMAT.RGB565_SWAPPED) return null;
    const rotation = r.u8();
    if (rotation === null || rotation > 3) return null;
    const safe_insets = [r.u16(), r.u16(), r.u16(), r.u16()];
    const screen_radius = r.u16();
    const screen_insets = [r.u16(), r.u16(), r.u16(), r.u16()];
    const has_shell = r.u8();
    if (has_shell !== 0 && has_shell !== 1) return null;
    let shell = null;
    if (has_shell === 1) {
      if (!r.has(22)) return null;
      const kind = r.u8();
      if (kind === null || kind > SHELL_KIND.PARAMETRIC) return null;
      const bezel_insets = [r.u16(), r.u16(), r.u16(), r.u16()];
      const housing_radius = r.u16();
      const ring_width = r.u8();
      const housing_rgba = [r.u8(), r.u8(), r.u8(), r.u8()];
      const accent_rgba = [r.u8(), r.u8(), r.u8(), r.u8()];
      const fittings = r.u16();
      shell = { kind, bezel_insets, housing_radius, ring_width, housing_rgba, accent_rgba, fittings };
    }
    if (!r.has(9)) return null;
    const active_mirx_len = r.u32();
    const active_mirx_crc32 = r.u32();
    const runtime_mode = r.u8();
    if (runtime_mode === null || runtime_mode > RUNTIME_MODE.MRVM) return null;
    const fw_version = r.strU8();
    const fw_build = r.strU8();
    if (fw_version === null || fw_build === null || r.pos !== r.bytes.length) return null;
    msg.device_name ||= 'mirui-device';
    msg.scale_q8 = scale_q8;
    msg.scale = scale_q8 / 256;
    msg.color_format = color_format;
    msg.color_format_label = colorFormatLabel(color_format);
    msg.rotation = rotation;
    msg.safe_insets = safe_insets;
    msg.screen_radius = screen_radius;
    msg.screen_insets = screen_insets;
    msg.shell = shell;
    msg.active_mirx_len = active_mirx_len;
    msg.active_mirx_crc32 = active_mirx_crc32;
    msg.runtime_mode = runtime_mode;
    msg.runtime_mode_label = runtime_mode === RUNTIME_MODE.AOT ? 'AOT' : 'MRVM';
    msg.fw_version = fw_version;
    msg.fw_build = fw_build;
    return msg;
  },
  [MSG.DISPLAY_CHANGED]: (r) => {
    if (!r.has(26)) return null;
    const w = r.u16();
    const h = r.u16();
    const scale_q8 = r.u16();
    if (!scale_q8) return null;
    const color_format = r.u8();
    if (color_format === null || color_format > COLOR_FORMAT.RGB565_SWAPPED) return null;
    const rotation = r.u8();
    if (rotation === null || rotation > 3) return null;
    const safe_insets = [r.u16(), r.u16(), r.u16(), r.u16()];
    const screen_radius = r.u16();
    const screen_insets = [r.u16(), r.u16(), r.u16(), r.u16()];
    if (r.pos !== r.bytes.length) return null;
    return {
      type: 'display_changed',
      w,
      h,
      scale_q8,
      scale: scale_q8 / 256,
      color_format,
      color_format_label: colorFormatLabel(color_format),
      rotation,
      safe_insets,
      screen_radius,
      screen_insets,
    };
  },
  [MSG.CAPS_MANIFEST]: (r) => {
    if (!r.has(17)) return null;
    const token = r.u32();
    const offset = r.u32();
    const total = r.u32();
    const checksum = r.u32();
    if (total > MAX_MANIFEST_BYTES || offset + r.bytes.length - r.pos > total) return null;
    // The COBS decoder can reuse its input buffer before the page is consumed.
    return { type: 'caps_manifest', token, offset, total, checksum, data: r.bytes.slice(r.pos) };
  },
  [MSG.API_DESC_PAGE]: (r) => {
    if (!r.has(17)) return null;
    const token = r.u32();
    const offset = r.u32();
    const total = r.u32();
    const checksum = r.u32();
    if (total > MAX_API_DESC_BYTES || offset + r.bytes.length - r.pos > total) return null;
    return { type: 'api_desc_page', token, offset, total, checksum, data: r.bytes.slice(r.pos) };
  },
  [MSG.PONG]: (r) => ({
    type: 'pong',
    seq: r.u32(),
    w: r.u16(),
    h: r.u16(),
    free_heap: r.u32(),
    fps: (r.u16() || 0) / 10.0,
    reloads: r.u16(),
    xray_on: Boolean(r.bool()),
  }),
  [MSG.ACK]: (r, seq) => {
    if (r.bytes.length - r.pos !== 16) return null;
    const ack = {
      type: 'ack',
      session: r.u32(),
      transfer: r.u32(),
      req_seq: r.u16(),
      req_type: r.u8(),
      status: r.u8(),
      arg: r.u32(),
    };
    return ack.req_seq === seq ? ack : null;
  },
  [MSG.MODULE_STATUS]: (r) => {
    if (!r.has(18)) return null;
    const session = r.u32();
    const transfer = r.u32();
    const ok = r.u8();
    if (ok > 1) return null;
    const load_ms = r.u16();
    const free_heap = r.u32();
    const preview_count = r.u16();
    const msg = readDiagnostic(r, 200);
    if (msg === null) return null;
    return { type: 'module_status', session, transfer, ok: !!ok, load_ms, free_heap, preview_count, msg };
  },
  [MSG.RENDER_STATUS]: (r) => {
    const error = readDiagnostic(r, 255);
    return error === null ? null : { type: 'render_status', error: error || null };
  },
  [MSG.TELEMETRY]: (r) => ({
    type: 'telemetry',
    free_heap: r.u32(),
    fps: (r.u16() || 0) / 10.0,
    reloads: r.u16(),
    last_frame_us: r.u32(),
    mirx_bytes: r.u32(),
    xray_on: Boolean(r.bool()),
  }),
  [MSG.LOG]: (r) => {
    const level = r.u8();
    const msg = readDiagnostic(r, 180);
    return level === null || msg === null ? null : { type: 'log', level, msg };
  },
  [MSG.LAYOUT_SNAPSHOT]: (r) => {
    if (!r.has(9)) return null;
    const w = r.u16();
    const h = r.u16();
    const total = r.u16();
    const offset = r.u16();
    const count = r.u8();
    if (offset + count > total || (count === 0 && total !== 0) || !r.has(count * 21)) return null;
    const nodes = [];
    for (let i = 0; i < count; i++) {
      nodes.push({
        entity_id: r.u32(),
        parent_id: r.u32(),
        x: r.i16(),
        y: r.i16(),
        w: r.u16(),
        h: r.u16(),
        pad: [r.u8(), r.u8(), r.u8(), r.u8()],
        kind: r.u8(),
      });
    }
    return { type: 'layout_snapshot_page', w, h, total, offset, nodes };
  },
  [MSG.MODEL_DELTA]: (r) => {
    const slot = r.u32();
    const field_idx = r.u16();
    const val = r.wireVal();
    if (!val) return null;
    return { type: 'model_delta', slot, field_idx, kind: val.kind, value: val.value };
  },
  [MSG.DEVICE_POINTER]: (r) => {
    const k = r.u8();
    return {
      type: 'device_pointer',
      kind: POINTER_NAMES[k] || 'up',
      x: r.i16(),
      y: r.i16(),
    };
  },
  [MSG.ACTIVE_CHUNKS_PAGE]: (r) => {
    if (!r.has(13)) return null;
    const base_len = r.u32();
    const base_crc32 = r.u32();
    const total_chunks = r.u16();
    const start_index = r.u16();
    const count = r.u8();
    if (count > 14 || r.bytes.length - r.pos !== count * 14) return null;
    const chunks = [];
    for (let i = 0; i < count; i++) {
      chunks.push({
        chunk_type: r.u16(),
        offset: r.u32(),
        size: r.u32(),
        crc32: r.u32(),
      });
    }
    return { type: 'active_chunks_page', base_len, base_crc32, total_chunks, start_index, chunks };
  },
};

export function encodeXrayBody(w, p) {
  let flags = 0;
  if (p.enabled) flags |= 1;
  if (p.show_all) flags |= 2;
  if (p.show_padding) flags |= 4;
  w.u8(flags);
  w.rect(p.selected);
  w.rect(p.hovered);
  const pad = p.pad || [0, 0, 0, 0];
  w.u8(pad[0] || 0);
  w.u8(pad[1] || 0);
  w.u8(pad[2] || 0);
  w.u8(pad[3] || 0);
  const boxes = Array.isArray(p.boxes) ? p.boxes.slice(0, MAX_XRAY_BOXES) : [];
  w.u8(boxes.length);
  for (const b of boxes) {
    w.rect(b);
    w.u8(b.kind || 0);
  }
}

/**
 * Decode a reassembled `DeviceManifest` payload (`MANIFEST_VERSION = 1`) into
 * structured API entries including 64-bit hex fingerprints and `hasDesc`.
 */
export function decodeManifestApis(bytes) {
  if (!(bytes instanceof Uint8Array) || bytes.length < 4 || bytes.length > MAX_MANIFEST_BYTES) {
    return null;
  }
  const r = new WireReader(bytes);
  if (r.u8() !== MANIFEST_VERSION) return null;
  const rawDrawing = r.u8();
  if (rawDrawing === null || rawDrawing > 2) return null;
  const projective = rawDrawing === 0 ? null : rawDrawing === 2;
  const count = r.u16();
  if (!count || count > Math.floor((bytes.length - r.pos) / 25)) return null;
  const seen = new Set();
  const apis = [];
  for (let i = 0; i < count; i++) {
    const len = r.u16();
    if (len === null || len === 0 || !r.has(len)) return null;
    let namespace;
    try {
      namespace = diagnosticDecoder.decode(r.bytes.subarray(r.pos, r.pos + len));
    } catch {
      return null;
    }
    r.pos += len;
    if ((i === 0 && namespace !== 'lang') || seen.has(namespace)) return null;
    seen.add(namespace);
    if (!r.has(22)) return null;
    const version = r.u32();
    const fpLo = BigInt(r.u32());
    const fpHi = BigInt(r.u32());
    const fp = (fpHi << 32n) | fpLo;
    const fingerprint = `0x${fp.toString(16).padStart(16, '0')}`;
    const flags = r.u8();
    if ((flags & ~API_FLAG_HAS_DESC) !== 0 || (i === 0 && flags !== 0)) return null;
    const selection = r.u8();
    const callCount = r.u32();
    const queryCount = r.u32();
    if (callCount > 65536 || queryCount > callCount) return null;
    if (selection === 1) {
      if (i === 0 || !r.has(callCount * 2)) return null;
      r.pos += callCount * 2;
    } else if (selection !== 0) {
      return null;
    }
    if ((i === 0 && queryCount !== 0) || !r.has(queryCount * 2)) return null;
    r.pos += queryCount * 2;
    apis.push({
      namespace,
      version,
      fingerprint,
      flags,
      hasDesc: (flags & API_FLAG_HAS_DESC) !== 0,
      callCount,
    });
  }
  if (r.pos !== bytes.length) return null;
  return { projective, apis };
}
