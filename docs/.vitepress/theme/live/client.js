// Transport-agnostic browser client speaking the `mirui-live` binary wire protocol
// over WebSerial, WebHID, or Web Bluetooth (BLE) without any local bridge daemon.

import { CobsStreamDecoder, crc32, crc32c, encodeCobsCrc16 } from './cobs.js';
import {
  DELTA_MIN_TARGET_BYTES,
  encodeMirxDeltaFromChunkDigestsIfSmaller,
  encodeMirxDeltaIfSmaller,
  parseMirxChunkDigests,
} from './delta.js';
import {
  API_DESC_HEADER,
  CAP_DELTA_TRANSFER,
  DEFAULT_MAX_CHUNK,
  MAX_API_DESC_BYTES,
  MSG,
  NATIVE_MANIFEST,
  MANIFEST_HEADER,
  PROTOCOL_VERSION,
  STATUS,
  decodeDeviceFrame,
  encodeFrame,
  encodeXrayBody,
} from './wire.js';

let nextManifestToken = globalThis.crypto?.getRandomValues?.(new Uint32Array(1))[0] ?? Date.now();

class ModuleRejected extends Error {}
class AckTimeout extends Error {}

function writeTransfer(w, upload) {
  w.u32(upload.session);
  w.u32(upload.number);
}

function previewIndex(index) {
  if (!Number.isInteger(index) || index < 0 || index > 0xffff) {
    throw new ModuleRejected(`Invalid preview index ${index}`);
  }
  return index;
}

export class LiveWireClient {
  /**
   * @param {object} link
   * @param {(bytes: Uint8Array) => Promise<void>} link.writeBytes
   * @param {() => Promise<void>} link.close
   * @param {number} [link.maxFrameBytes]
   * @param {(ev: object) => void} onEvent
   */
  constructor(link, onEvent) {
    this.link = link;
    this.onEvent = onEvent;
    this.decoder = new CobsStreamDecoder(2048);
    this.nextSeq = 1;
    this.transfer = 0;
    this.negotiatedChunk = DEFAULT_MAX_CHUNK;
    this.negotiatedWindow = Math.max(1, Math.min(8, link.maxWindow || 4));
    this.ackTimeoutMs = Math.max(1000, link.ackTimeoutMs || 2000);
    this.ackWaiters = new Map();
    this.earlyAcks = new Map();
    this.statusWaiter = null;
    this.welcomeWaiter = null;
    this.welcome = null;
    this.pageWaiter = null;
    this.pendingLayout = null;
    this.uploadChain = Promise.resolve();
    this.writeChain = Promise.resolve();
    this._pendingMove = null;
    this._moveScheduled = false;
    this.lastUploadedMirx = null;
    this.cachedActiveChunks = null;
    this.lastUploadStats = null;
    this.closed = false;
  }

  allocSeq() {
    const s = this.nextSeq;
    this.nextSeq = (this.nextSeq + 1) & 0xffff;
    if (this.nextSeq === 0) this.nextSeq = 1;
    return s;
  }

  feedBytes(bytes) {
    if (this.closed) return;
    this.decoder.feed(bytes, (frame) => {
      const msg = decodeDeviceFrame(frame);
      if (msg) this._handleDeviceMsg(msg);
    });
  }

  _handleDeviceMsg(msg) {
    if ((msg.type === 'render_status' || msg.type === 'log' || msg.type === 'display_changed') && this.welcome?._seq !== msg._seq) return;
    if (msg.type === 'caps_manifest' || (msg.type === 'ack' && msg.req_type === MSG.QUERY_CAPS)) {
      const w = this.pageWaiter;
      if (!w || w.kind !== 'caps') return;
      if (msg.type === 'ack' ? w.seq !== msg.req_seq : w.seq !== msg._seq || w.token !== msg.token) return;
      this.pageWaiter = null;
      clearTimeout(w.timer);
      w.resolve(msg);
      return;
    }
    if (msg.type === 'api_desc_page' || (msg.type === 'ack' && msg.req_type === MSG.QUERY_API_DESC)) {
      const w = this.pageWaiter;
      if (!w || w.kind !== 'api_desc') return;
      if (msg.type === 'ack' ? w.seq !== msg.req_seq : w.seq !== msg._seq || w.token !== msg.token) return;
      this.pageWaiter = null;
      clearTimeout(w.timer);
      w.resolve(msg);
      return;
    }
    if (msg.type === 'active_chunks_page' || (msg.type === 'ack' && msg.req_type === MSG.QUERY_ACTIVE_CHUNKS)) {
      const w = this.pageWaiter;
      if (!w || w.kind !== 'active_chunks') return;
      if (msg.type === 'ack' ? w.seq !== msg.req_seq : w.seq !== msg._seq) return;
      this.pageWaiter = null;
      clearTimeout(w.timer);
      w.resolve(msg);
      return;
    }

    if (msg.type === 'ack') {
      const isTransferReq =
        msg.req_type === MSG.MODULE_BEGIN ||
        msg.req_type === MSG.MODULE_DELTA_BEGIN ||
        msg.req_type === MSG.MODULE_CHUNK ||
        msg.req_type === MSG.MODULE_ABORT;
      const expectedSession =
        isTransferReq || msg.req_type === MSG.SELECT_PREVIEW ? this.welcome?.session : 0;
      const expectedTransfer = isTransferReq ? this.transfer : 0;
      if (msg.session !== expectedSession || msg.transfer !== expectedTransfer) return;
      const key = `${msg.req_seq}:${msg.req_type}`;
      const waiter = this.ackWaiters.get(key);
      if (waiter) {
        this.ackWaiters.delete(key);
        clearTimeout(waiter.timer);
        waiter.resolve(msg);
      } else {
        this.earlyAcks.set(key, msg);
        if (this.earlyAcks.size > 64) {
          const oldest = this.earlyAcks.keys().next().value;
          this.earlyAcks.delete(oldest);
        }
      }
      return;
    }

    if (msg.type === 'welcome') {
      if (this.welcomeWaiter?.seq !== msg._seq) return;
      if (!msg.session || msg.proto_version !== PROTOCOL_VERSION || msg.max_chunk < 1 || !msg.window_size) {
        this._cancelHandshake('Incompatible device handshake');
        return;
      }
      this.transfer = 0;
      this.welcome = msg;
      this.negotiatedChunk = Math.min(DEFAULT_MAX_CHUNK, msg.max_chunk);
      const maxWin = this.link.maxWindow || 8;
      this.negotiatedWindow = Math.max(1, Math.min(maxWin, msg.window_size || 4));
      if (this.welcomeWaiter) {
        const w = this.welcomeWaiter;
        this.welcomeWaiter = null;
        clearTimeout(w.timer);
        w.resolve(msg);
      }
      this.onEvent(msg);
      return;
    }

    if (msg.type === 'module_status') {
      const w = this.statusWaiter;
      if (w?.seq !== msg._seq || msg.session !== this.welcome?.session || msg.transfer !== this.transfer) return;
      this.statusWaiter = null;
      clearTimeout(w.timer);
      if (msg.ok) this._cancelLayout();
      msg.preview_idx = w.index;
      w.resolve(msg);
      if (w.valid()) this.onEvent(msg);
      return;
    }

    if (msg.type === 'layout_snapshot_page') {
      this._ingestLayoutPage(msg);
      return;
    }

    this.onEvent(msg);
  }

  _cancelLayout() {
    clearTimeout(this.pendingLayout?.timer);
    this.pendingLayout = null;
  }

  _watchLayout(snap) {
    clearTimeout(snap.timer);
    snap.timer = setTimeout(() => {
      if (this.pendingLayout !== snap) return;
      this._cancelLayout();
      // Layout pages describe one point in time. Restart from the first
      // page with a fresh sequence, without replaying the module upload.
      if (snap.retry) this._queryLayout(false);
      else this.onEvent({ type: 'layout_error' });
    }, this.ackTimeoutMs);
  }

  _ingestLayoutPage(p) {
    const snap = this.pendingLayout;
    if (!snap || p._seq !== snap.seq || p.offset !== snap.nodes.length) return;
    if (p.offset === 0) {
      snap.w = p.w;
      snap.h = p.h;
      snap.total = p.total;
    } else if (snap.w !== p.w || snap.h !== p.h || snap.total !== p.total) return;
    snap.nodes.push(...p.nodes);
    if (snap.nodes.length < snap.total) {
      this._watchLayout(snap);
      return;
    }
    this._cancelLayout();
    this.onEvent({ type: 'layout_snapshot', w: snap.w, h: snap.h, nodes: snap.nodes });
  }

  _writeRaw(bytes, allowed) {
    this.writeChain = this.writeChain
      .then(async () => {
        if (this.closed || (allowed && !allowed())) return false;
        let payload = bytes;
        if (payload === null) {
          const move = this._pendingMove;
          this._pendingMove = null;
          if (!move) return false;
          const seq = this.allocSeq();
          const frame = encodeFrame(
            MSG.POINTER,
            seq,
            (w) => {
              w.u8(1);
              w.i16(move.x);
              w.i16(move.y);
            },
            16,
          );
          payload = encodeCobsCrc16(frame);
        }
        await this.link.writeBytes(payload);
        return true;
      })
      .catch((err) => {
        if (!this.closed) this.onEvent({ type: 'transport_error', error: String(err?.message || err) });
      });
    return this.writeChain;
  }

  sendMessage(msgId, writeBody, capacity = 320, allowed) {
    const seq = this.allocSeq();
    const frame = encodeFrame(msgId, seq, writeBody, capacity);
    const encoded = encodeCobsCrc16(frame);
    return this._writeRaw(encoded, allowed).then((sent) => sent === false ? null : seq);
  }

  _waitAck(reqSeq, reqType, timeoutMs) {
    return this._waitForAck([reqSeq], reqType, timeoutMs);
  }

  _waitForAck(sequences, reqType, timeoutMs) {
    const keys = sequences.map(seq => `${seq}:${reqType}`);
    for (const key of keys) {
      const cached = this.earlyAcks.get(key);
      if (cached) {
        this.earlyAcks.delete(key);
        return Promise.resolve(cached);
      }
    }
    return new Promise((resolve, reject) => {
      const clear = () => {
        for (const key of keys) this.ackWaiters.delete(key);
      };
      const timer = setTimeout(() => {
        clear();
        reject(new AckTimeout(`ACK timeout (seq=${sequences[0]}, type=0x${reqType.toString(16)})`));
      }, timeoutMs);
      const waiter = { timer, reject, resolve: msg => { clear(); resolve(msg); } };
      for (const key of keys) this.ackWaiters.set(key, waiter);
    });
  }

  _clearPendingAcks() {
    this.earlyAcks.clear();
    for (const w of this.ackWaiters.values()) {
      clearTimeout(w.timer);
    }
    this.ackWaiters.clear();
  }

  _cancelHandshake(reason) {
    this._cancelLayout();
    this.welcome = null;
    for (const w of this.ackWaiters.values()) w.reject(new Error(reason));
    this._clearPendingAcks();
    if (this.statusWaiter) {
      clearTimeout(this.statusWaiter.timer);
      this.statusWaiter.resolve(null);
      this.statusWaiter = null;
    }
    for (const w of [this.welcomeWaiter, this.pageWaiter]) {
      if (!w) continue;
      clearTimeout(w.timer);
      w.reject(new Error(reason));
    }
    this.welcomeWaiter = this.pageWaiter = null;
  }

  async hello(timeoutMs = 1500) {
    if (this.closed) throw new Error('transport closed');
    this._cancelHandshake('new session');
    const seq = this.allocSeq();
    const frame = encodeFrame(MSG.HELLO, seq, (w) => {
      w.u8(PROTOCOL_VERSION);
      w.u16(this.link.maxFrameBytes || 300);
      w.u8(Math.max(1, Math.min(8, this.link.maxWindow || 4)));
    });
    const reply = new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.welcomeWaiter = null;
        reject(new Error('Welcome handshake timeout'));
      }, timeoutMs);
      this.welcomeWaiter = { seq, resolve, reject, timer };
    });
    this._writeRaw(new Uint8Array([0x00]));
    this._writeRaw(encodeCobsCrc16(frame));
    return reply;
  }

  _readCapsPage(hello, token, offset, timeoutMs) {
    const seq = this.allocSeq();
    const frame = encodeFrame(MSG.QUERY_CAPS, seq, (w) => {
      w.u16(hello._seq);
      w.u32(token);
      w.u32(offset);
    });
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pageWaiter = null;
        resolve(null);
      }, timeoutMs);
      this.pageWaiter = { kind: 'caps', seq, token, resolve, reject, timer };
      this._writeRaw(encodeCobsCrc16(frame));
    });
  }

  _readApiDescPage(hello, namespace, token, offset, timeoutMs) {
    const seq = this.allocSeq();
    const frame = encodeFrame(MSG.QUERY_API_DESC, seq, (w) => {
      w.u16(hello._seq);
      w.u32(token);
      w.u32(offset);
      w.strU8(namespace, 64);
    });
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pageWaiter = null;
        resolve(null);
      }, timeoutMs);
      this.pageWaiter = { kind: 'api_desc', seq, token, resolve, reject, timer };
      this._writeRaw(encodeCobsCrc16(frame));
    });
  }

  _readActiveChunksPage(startIndex, timeoutMs) {
    const seq = this.allocSeq();
    const frame = encodeFrame(MSG.QUERY_ACTIVE_CHUNKS, seq, (w) => {
      w.u16(startIndex);
    }, 16);
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pageWaiter = null;
        resolve(null);
      }, timeoutMs);
      this.pageWaiter = { kind: 'active_chunks', seq, resolve, reject, timer };
      this._writeRaw(encodeCobsCrc16(frame));
    });
  }

  async queryActiveChunks(timeoutMs = 3000) {
    const hello = this.welcome;
    if (!hello?.session || !(hello.caps & CAP_DELTA_TRANSFER)) {
      throw new Error('Delta transfer unavailable');
    }
    if (this.pageWaiter) throw new Error('Page query already in progress');
    const deadline = performance.now() + timeoutMs;
    const chunks = [];
    let identity = null;
    let attempts = 0;
    while (attempts < 3 && performance.now() < deadline) {
      const startIndex = chunks.length;
      const timeout = Math.min(deadline - performance.now(), this.ackTimeoutMs, timeoutMs / 3);
      const page = await this._readActiveChunksPage(startIndex, timeout);
      if (this.closed || hello !== this.welcome) throw new Error('Session changed');
      if (!page || page.status === STATUS.BUSY) {
        attempts++;
        continue;
      }
      if (page.type === 'ack') throw new Error(`QueryActiveChunks rejected (status=${page.status})`);
      if (page.start_index !== startIndex) throw new Error('Invalid ActiveChunksPage index');
      const key = `${page.base_len}:${page.base_crc32}:${page.total_chunks}`;
      if (identity === null) identity = key;
      else if (identity !== key) throw new Error('Resident module changed during chunk query');
      if (page.total_chunks === 0) {
        this.cachedActiveChunks = { len: page.base_len, crc32: page.base_crc32, chunks: [] };
        return [];
      }
      if (!page.chunks.length) throw new Error('Empty ActiveChunksPage');
      chunks.push(...page.chunks);
      attempts = 0;
      if (chunks.length >= page.total_chunks) {
        const result = chunks.slice(0, page.total_chunks);
        this.cachedActiveChunks = { len: page.base_len, crc32: page.base_crc32, chunks: result };
        this.welcome.active_mirx_len = page.base_len;
        this.welcome.active_mirx_crc32 = page.base_crc32;
        return result;
      }
    }
    throw new Error('Timeout waiting for ActiveChunksPage');
  }

  // Return only the complete, CRC-checked bytes. WASM validates the same
  // namespace and ID representation used by the Rust host.
  async queryCaps(timeoutMs = 6000) {
    const hello = this.welcome;
    if (hello?.proto_version !== PROTOCOL_VERSION || !(hello.caps & NATIVE_MANIFEST)) {
      throw new Error('Native manifest unavailable');
    }
    if (this.pageWaiter) throw new Error('Manifest query already in progress');
    const token = (nextManifestToken = (nextManifestToken + 1) >>> 0);
    const limit = Math.min(hello.max_frame, this.link.maxFrameBytes || 300);
    const deadline = performance.now() + timeoutMs;
    let bytes, checksum, offset = 0, attempts = 0;
    while (attempts < 3 && performance.now() < deadline) {
      const timeout = Math.min(deadline - performance.now(), this.ackTimeoutMs, timeoutMs / 3);
      const page = await this._readCapsPage(hello, token, offset, timeout);
      if (this.closed || hello !== this.welcome) throw new Error('Manifest session changed');
      if (!page || page.status === STATUS.BUSY) {
        attempts++;
        continue;
      }
      if (page.type === 'ack') throw new Error(`Manifest rejected (status=${page.status})`);
      if (page.offset !== offset || page.data.length + MANIFEST_HEADER > limit) {
        throw new Error('Invalid manifest page');
      }
      if (!bytes) {
        checksum = page.checksum;
        bytes = new Uint8Array(page.total);
      }
      if (page.total !== bytes.length || page.checksum !== checksum) throw new Error('Manifest changed');
      bytes.set(page.data, offset);
      offset += page.data.length;
      attempts = 0;
      if (offset === bytes.length) {
        if (crc32(bytes) !== checksum) throw new Error('Manifest checksum mismatch');
        return bytes;
      }
    }
    throw new Error(`Manifest timeout at byte ${offset}`);
  }

  /**
   * Stream and CRC-verify the `.mrapi` description exported by the connected
   * device for `namespace` under the current Hello session.
   */
  async queryApiDesc(namespace, timeoutMs = 8000) {
    const hello = this.welcome;
    if (hello?.proto_version !== PROTOCOL_VERSION || !(hello.caps & NATIVE_MANIFEST)) {
      throw new Error('Native manifest unavailable');
    }
    if (typeof namespace !== 'string' || !namespace.length || new TextEncoder().encode(namespace).length > 64) {
      throw new Error('Invalid extension namespace');
    }
    if (this.pageWaiter) throw new Error('Page query already in progress');
    const token = (nextManifestToken = (nextManifestToken + 1) >>> 0);
    const limit = Math.min(hello.max_frame, this.link.maxFrameBytes || 300);
    const deadline = performance.now() + timeoutMs;
    let bytes, checksum, offset = 0, attempts = 0;
    while (attempts < 3 && performance.now() < deadline) {
      const timeout = Math.min(deadline - performance.now(), this.ackTimeoutMs, timeoutMs / 3);
      const page = await this._readApiDescPage(hello, namespace, token, offset, timeout);
      if (this.closed || hello !== this.welcome) throw new Error('API description session changed');
      if (!page || page.status === STATUS.BUSY) {
        attempts++;
        continue;
      }
      if (page.type === 'ack') throw new Error(`API description rejected (status=${page.status})`);
      if (
        page.offset !== offset
        || page.total > MAX_API_DESC_BYTES
        || page.data.length + API_DESC_HEADER > limit
      ) {
        throw new Error('Invalid API description page');
      }
      if (!bytes) {
        checksum = page.checksum;
        bytes = new Uint8Array(page.total);
      }
      if (page.total !== bytes.length || page.checksum !== checksum) {
        throw new Error('API description changed');
      }
      bytes.set(page.data, offset);
      offset += page.data.length;
      attempts = 0;
      if (offset === bytes.length) {
        if (crc32(bytes) !== checksum) throw new Error('API description checksum mismatch');
        return bytes;
      }
    }
    throw new Error(`API description timeout at byte ${offset}`);
  }

  ping() {
    return this.sendMessage(MSG.PING, (w) => w.u32(Date.now() & 0xffffffff));
  }

  uploadModule(bytes, options = {}) {
    const hello = this.welcome;
    const opts = {
      token: 'playground', previewIdx: 0, dark: true, theme: 'studio', ...options,
      valid: () => !this.closed && this.welcome === hello && (!options.valid || options.valid()),
    };
    // Serialize uploads cleanly so rapid edits never interleave chunks.
    this.uploadChain = this.uploadChain
      .catch(() => {})
      .then(async () => {
        const response = await this._uploadWithRetry(bytes, opts);
        if (!response && opts.started && !opts.committing && !this.closed && this.welcome === hello) {
          await this.sendMessage(MSG.MODULE_ABORT, w => writeTransfer(w, opts), 12, () => this.welcome === hello);
        }
        return response;
      });
    return this.uploadChain;
  }

  async _uploadWithRetry(bytes, opts) {
    let lastErr = null;
    for (let attempt = 0; attempt < 2; attempt++) {
      if (!opts.valid()) return null;
      if (attempt > 0) {
        await this.sendMessage(MSG.MODULE_ABORT, w => writeTransfer(w, opts), 12, opts.valid).catch(() => {});
        await new Promise((r) => setTimeout(r, 40));
      }
      try {
        return await this._uploadOnce(bytes, opts);
      } catch (err) {
        lastErr = err;
        if (opts.committing || err instanceof ModuleRejected) break;
      }
    }
    if (!opts.valid()) return null;
    this.onEvent({
      type: 'module_status',
      ok: false,
      load_ms: 0,
      free_heap: 0,
      preview_count: 0,
      msg: String(lastErr?.message || 'upload failed'),
    });
    return null;
  }

  async _uploadOnce(bytes, transfer) {
    const { token, previewIdx, dark, theme, valid, beforeBegin, currentOptions } = transfer;
    if (!this.welcome?.session) throw new ModuleRejected('Hello required before uploading');
    if (!bytes.length || bytes.length > this.welcome.max_module_bytes) {
      throw new ModuleRejected(`Module size ${bytes.length} B exceeds the device limit of ${this.welcome.max_module_bytes} B`);
    }
    if (this.transfer === 0xffffffff) throw new ModuleRejected('Reconnect to start a new session');
    if (new TextEncoder().encode(token).length > 64) throw new ModuleRejected('Module token exceeds 64 bytes');
    transfer.session = this.welcome.session;
    transfer.number = ++this.transfer;
    const t0 = performance.now();
    this._clearPendingAcks();
    await this._writeRaw(new Uint8Array([0x00]));

    const targetDigest = crc32c(bytes);
    const fullCrc = crc32(bytes);
    let wireBytes = bytes;
    let uploadKind = 'full';
    let useDelta = false;
    let baseLen = 0;
    let baseCrc = 0;

    if (
      !transfer.forceFull
      && (this.welcome.caps & CAP_DELTA_TRANSFER)
      && this.welcome.active_mirx_len > 0
      && bytes.length > DELTA_MIN_TARGET_BYTES
    ) {
      baseLen = this.welcome.active_mirx_len;
      baseCrc = this.welcome.active_mirx_crc32;
      let patch = null;
      if (
        this.lastUploadedMirx
        && this.lastUploadedMirx.length === baseLen
        && crc32c(this.lastUploadedMirx) === baseCrc
      ) {
        patch = encodeMirxDeltaIfSmaller(this.lastUploadedMirx, bytes);
        if (patch) uploadKind = 'delta_full';
      } else if (parseMirxChunkDigests(bytes)) {
        let activeChunks =
          this.cachedActiveChunks
          && this.cachedActiveChunks.len === baseLen
          && this.cachedActiveChunks.crc32 === baseCrc
            ? this.cachedActiveChunks.chunks
            : null;
        if (!activeChunks) {
          try {
            activeChunks = await this.queryActiveChunks(1500);
            baseLen = this.welcome.active_mirx_len;
            baseCrc = this.welcome.active_mirx_crc32;
          } catch {
            activeChunks = null;
          }
        }
        if (activeChunks?.length) {
          patch = encodeMirxDeltaFromChunkDigestsIfSmaller(activeChunks, bytes);
          if (patch) uploadKind = 'delta_chunks';
        }
      }
      if (patch) {
        wireBytes = patch;
        useDelta = true;
      }
    }

    if (useDelta) {
      const patchCrc = crc32(wireBytes);
      const deltaSeq = await this.sendMessage(MSG.MODULE_DELTA_BEGIN, (w) => {
        writeTransfer(w, transfer);
        w.u32(baseLen);
        w.u32(baseCrc);
        w.u32(bytes.length);
        w.u32(targetDigest);
        w.u32(wireBytes.length);
        w.u32(patchCrc);
        w.strU8(token, 64);
      }, 320, () => valid() && (!beforeBegin || beforeBegin()));
      if (deltaSeq === null) return null;
      transfer.started = true;
      const deltaAck = await this._waitAck(
        deltaSeq,
        MSG.MODULE_DELTA_BEGIN,
        Math.max(2500, this.ackTimeoutMs),
      );
      if (deltaAck.status !== STATUS.OK) {
        transfer.started = false;
        if (
          deltaAck.status === STATUS.BASE_MISMATCH
          || deltaAck.status === STATUS.OUT_OF_MEMORY
          || deltaAck.status === STATUS.UNSUPPORTED
        ) {
          this.lastUploadedMirx = null;
          this.cachedActiveChunks = null;
          if (deltaAck.status === STATUS.BASE_MISMATCH && this.welcome) {
            this.welcome.active_mirx_len = 0;
            this.welcome.active_mirx_crc32 = 0;
          }
          useDelta = false;
          wireBytes = bytes;
          uploadKind = 'full';
          if (this.transfer === 0xffffffff) throw new ModuleRejected('Reconnect to start a new session');
          transfer.number = ++this.transfer;
          this._clearPendingAcks();
          await this._writeRaw(new Uint8Array([0x00]));
        } else {
          throw new ModuleRejected(`ModuleDeltaBegin rejected (status=${deltaAck.status})`);
        }
      }
    }

    if (!useDelta) {
      const beginSeq = await this.sendMessage(MSG.MODULE_BEGIN, (w) => {
        writeTransfer(w, transfer);
        w.u32(bytes.length);
        w.u32(fullCrc);
        w.strU8(token, 64);
      }, 320, () => valid() && (!beforeBegin || beforeBegin()));
      if (beginSeq === null) return null;
      transfer.started = true;
      const beginAck = await this._waitAck(beginSeq, MSG.MODULE_BEGIN, Math.max(2500, this.ackTimeoutMs));
      if (beginAck.status !== STATUS.OK) {
        transfer.started = false;
        if (beginAck.status === STATUS.OUT_OF_MEMORY) {
          throw new ModuleRejected(`Device has insufficient memory to receive the ${bytes.length} B module`);
        }
        if (beginAck.status === STATUS.TOO_LARGE && this.welcome?.max_module_bytes) {
          throw new ModuleRejected(`Module size ${bytes.length} B exceeds the device limit of ${this.welcome.max_module_bytes} B`);
        }
        throw new ModuleRejected(`ModuleBegin rejected (status=${beginAck.status}, ${bytes.length}B)`);
      }
    }

    const chunkSize = this.negotiatedChunk;
    const windowSize = this.negotiatedWindow;
    let offset = 0;
    let lastRewind = -1;
    let replays = 0;
    const inFlight = [];

    while (offset < wireBytes.length || inFlight.length > 0) {
      if (!valid()) return null;
      while (offset < wireBytes.length && inFlight.length < windowSize) {
        const end = Math.min(offset + chunkSize, wireBytes.length);
        const slice = wireBytes.subarray(offset, end);
        const offNow = offset;
        const seq = await this.sendMessage(
          MSG.MODULE_CHUNK,
          (w) => {
            writeTransfer(w, transfer);
            w.u32(offNow);
            w.bytes(slice);
          },
          slice.length + 16,
          valid,
        );
        if (seq === null) return null;
        inFlight.push({ seq, start: offNow, end });
        offset = end;
      }

      // A later ACK also confirms preceding chunks. Recover a silent
      // window before the receiver's 2500 ms inactivity deadline.
      let ack;
      try {
        ack = await this._waitForAck(
          inFlight.map(part => part.seq), MSG.MODULE_CHUNK, Math.min(650, this.ackTimeoutMs),
        );
      } catch (err) {
        if (!(err instanceof AckTimeout) || replays >= 2) throw err;
        replays++;
        offset = inFlight[0].start;
        inFlight.length = 0;
        continue;
      }
      const { start, end } = inFlight.find(part => part.seq === ack.req_seq);
      if (ack.status === STATUS.OUT_OF_ORDER) {
        // Accept only a missing chunk boundary in this window. Each
        // successive rewind must advance past the previous gap.
        if (ack.arg > start || ack.arg <= lastRewind || !inFlight.some(p => p.start === ack.arg)) {
          throw new ModuleRejected(`ModuleChunk rejected invalid or repeated offset ${ack.arg} at ${start}`);
        }
        lastRewind = ack.arg;
        offset = ack.arg;
        inFlight.length = 0;
        this._clearPendingAcks();
      } else if (ack.status !== STATUS.OK) {
        throw new ModuleRejected(`ModuleChunk NACK (status=${ack.status})`);
      } else {
        const through = inFlight.findIndex(p => p.end === ack.arg);
        if (ack.arg < end || through < 0) throw new ModuleRejected(`Invalid cumulative ACK ${ack.arg}`);
        inFlight.splice(0, through + 1);
      }
      replays = 0;
    }

    if (!valid()) return null;
    const opts = currentOptions?.();
    const index = previewIndex(opts?.previewIdx ?? previewIdx);
    const palette = opts?.themeId ?? theme;
    const selectedDark = opts?.dark ?? dark;
    if (new TextEncoder().encode(palette).length > 64) throw new ModuleRejected('Theme name exceeds 64 bytes');
    const writeCommit = w => {
      writeTransfer(w, transfer);
      w.u16(index);
      w.bool(selectedDark);
      w.strU8(palette, 64);
    };
    // On a lost receipt retry the identical commit, never the application.
    transfer.committing = true;
    for (let attempt = 0; attempt < 2; attempt++) {
      if (!valid()) return null;
      const seq = this.allocSeq();
      const frame = encodeCobsCrc16(encodeFrame(MSG.MODULE_COMMIT, seq, writeCommit));
      // A loopback response can arrive inside writeBytes.
      const status = new Promise(resolve => {
        const timer = setTimeout(() => {
          this.statusWaiter = null;
          resolve(undefined);
        }, 4000);
        this.statusWaiter = { seq, index, valid, resolve, timer };
      });
      this._writeRaw(frame, valid).then(sent => {
        if (sent === false && this.statusWaiter?.seq === seq) {
          clearTimeout(this.statusWaiter.timer);
          this.statusWaiter.resolve(null);
          this.statusWaiter = null;
        }
      });
      const result = await status;
      if (result === undefined) continue;
      if (result && !result.load_ms) result.load_ms = Math.round(performance.now() - t0);
      this.lastUploadStats = {
        kind: uploadKind,
        target_bytes: bytes.length,
        wire_bytes: wireBytes.length,
      };
      if (result) {
        result.upload_kind = uploadKind;
        result.wire_bytes = wireBytes.length;
        if (result.ok) {
          this.lastUploadedMirx = bytes.slice();
          this.cachedActiveChunks = null;
          if (this.welcome) {
            this.welcome.active_mirx_len = bytes.length;
            this.welcome.active_mirx_crc32 = targetDigest;
          }
        }
      }
      return result;
    }
    throw new ModuleRejected('Timeout waiting for ModuleStatus');
  }

  selectPreview(index, valid = () => true) {
    const hello = this.welcome;
    const current = () => !this.closed && hello?.session && hello === this.welcome && valid();
    this.uploadChain = this.uploadChain.catch(() => {}).then(async () => {
      if (!current()) return null;
      const result = { type: 'preview_status', preview_idx: index, ok: false };
      try {
        const seq = await this.sendMessage(MSG.SELECT_PREVIEW, w => {
          w.u32(hello.session);
          w.u16(previewIndex(index));
        }, 12, current);
        if (seq === null) return null;
        const ack = await this._waitAck(seq, MSG.SELECT_PREVIEW, 4000);
        if (ack.status !== STATUS.OK || ack.arg !== index) {
          throw new Error(`status=${ack.status}, index=${ack.arg}`);
        }
        this._cancelLayout();
        result.ok = true;
      } catch (err) {
        result.msg = `Preview ${index} failed: ${err.message}`;
      }
      if (current()) this.onEvent(result);
      return result;
    });
    return this.uploadChain;
  }

  setTheme(dark, theme) {
    return this.sendMessage(MSG.SET_THEME, (w) => {
      w.bool(dark);
      w.strU8(theme, 64);
    });
  }
  setColorToken(name, r, g, b, a = 255) {
    return this.sendMessage(MSG.SET_COLOR_TOKEN, (w) => {
      w.u8(r);
      w.u8(g);
      w.u8(b);
      w.u8(a);
      w.strU8(name, 64);
    });
  }
  resetColorTokens() {
    return this.sendMessage(MSG.RESET_COLOR_TOKENS, null, 8);
  }
  setLocale(tag) {
    return this.sendMessage(MSG.SET_LOCALE, (w) => w.strU8(tag, 32));
  }
  setXray(payload) {
    return this.sendMessage(MSG.SET_XRAY, (w) => encodeXrayBody(w, payload), 320);
  }
  sendPointer(kind, x, y) {
    if (kind === 'move') {
      this._pendingMove = { x, y };
      if (this._moveScheduled) return this.writeChain;
      this._moveScheduled = true;
      return this._writeRaw(null, () => {
        this._moveScheduled = false;
        return !this.closed && this._pendingMove !== null;
      }).catch(() => {});
    }
    this._pendingMove = null;
    const k = kind === 'down' ? 0 : 2;
    return this.sendMessage(MSG.POINTER, (w) => {
      w.u8(k);
      w.i16(x);
      w.i16(y);
    });
  }
  setModelField(slot, fieldIdx, rawValue, kind = '') {
    return this.sendMessage(MSG.SET_MODEL_FIELD, (w) => {
      w.u32(slot);
      w.u16(fieldIdx);
      w.wireVal(kind, rawValue);
    });
  }
  setPlayback(paused, timeScale) {
    const x100 = Math.round(Math.max(0, Math.min(4, Number(timeScale || 1))) * 100);
    return this.sendMessage(MSG.SET_PLAYBACK, (w) => {
      w.bool(paused);
      w.u16(x100);
    });
  }
  setPowerLevel(level) {
    const clamped = Math.max(0, Math.min(4, Math.round(Number(level) || 0)));
    return this.sendMessage(MSG.SET_POWER_LEVEL, (w) => {
      w.u8(clamped);
    }, 8);
  }
  async pinModule(pin = true, timeoutMs = 6000) {
    if (this.closed) throw new Error('Device disconnected');
    const seq = await this.sendMessage(MSG.PIN_MODULE, (w) => {
      w.bool(Boolean(pin));
    }, 8);
    if (seq === null) throw new Error('Failed to send PinModule');
    const ack = await this._waitForAck([seq], MSG.PIN_MODULE, timeoutMs);
    if (ack.status !== STATUS.OK) {
      throw new Error(`PinModule rejected (status=${ack.status})`);
    }
    return { pinned: Boolean(pin), bytes: ack.arg >>> 0 };
  }
  queryLayout() {
    return this._queryLayout(true);
  }
  async _queryLayout(retry) {
    this._cancelLayout();
    if (this.closed) return null;
    const seq = this.allocSeq();
    const snap = { seq, nodes: [], retry };
    this.pendingLayout = snap;
    const frame = encodeFrame(MSG.QUERY_LAYOUT, seq, null, 8);
    const sent = await this._writeRaw(encodeCobsCrc16(frame), () => this.pendingLayout === snap);
    // A loopback adapter can deliver the entire reply inside writeBytes.
    if (this.pendingLayout === snap) {
      if (sent) this._watchLayout(snap);
      else this._cancelLayout();
    }
    return sent ? seq : null;
  }
  queryModels() {
    return this.sendMessage(MSG.QUERY_MODELS, null, 8);
  }

  async close() {
    this.closed = true;
    for (const w of this.ackWaiters.values()) {
      clearTimeout(w.timer);
      w.reject(new Error('closed'));
    }
    this.ackWaiters.clear();
    if (this.statusWaiter) {
      clearTimeout(this.statusWaiter.timer);
      this.statusWaiter.resolve(null);
      this.statusWaiter = null;
    }
    this._cancelHandshake('closed');
    await this.link.close().catch(() => {});
  }
}
