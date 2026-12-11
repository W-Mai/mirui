// Transport-agnostic browser client speaking `mirui-live` v2 binary wire protocol
// over WebSerial, WebHID, or Web Bluetooth (BLE) without any local bridge daemon.

import { CobsStreamDecoder, crc32, encodeCobsCrc16 } from './cobs.js';
import {
  DEFAULT_MAX_CHUNK,
  MSG,
  PROTOCOL_VERSION,
  STATUS,
  decodeDeviceFrame,
  encodeFrame,
  encodeXrayBody,
} from './wire.js';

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
    this.negotiatedChunk = DEFAULT_MAX_CHUNK;
    this.negotiatedWindow = Math.max(1, Math.min(8, link.maxWindow || 4));
    this.ackTimeoutMs = Math.max(1000, link.ackTimeoutMs || 2000);
    this.ackWaiters = new Map();
    this.earlyAcks = new Map();
    this.statusWaiter = null;
    this.welcomeWaiter = null;
    this.pendingLayout = null;
    this.uploadChain = Promise.resolve();
    this.writeChain = Promise.resolve();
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
    if (msg.type === 'ack') {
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
      this.negotiatedChunk = Math.max(32, Math.min(DEFAULT_MAX_CHUNK, msg.max_chunk || DEFAULT_MAX_CHUNK));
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
      if (this.statusWaiter) {
        const w = this.statusWaiter;
        this.statusWaiter = null;
        clearTimeout(w.timer);
        w.resolve(msg);
      }
      this.onEvent(msg);
      return;
    }

    if (msg.type === 'layout_snapshot_page') {
      this._ingestLayoutPage(msg);
      return;
    }

    this.onEvent(msg);
  }

  _ingestLayoutPage(p) {
    if (!p.total) {
      this.pendingLayout = null;
      this.onEvent({ type: 'layout_snapshot', w: p.w, h: p.h, nodes: [] });
      return;
    }
    if (!this.pendingLayout || this.pendingLayout.seq !== p._seq || p.offset === 0) {
      this.pendingLayout = { seq: p._seq, w: p.w, h: p.h, total: p.total, nodes: [] };
    }
    if (p.offset === this.pendingLayout.nodes.length) {
      this.pendingLayout.nodes.push(...p.nodes);
    }
    if (this.pendingLayout.nodes.length >= this.pendingLayout.total) {
      const snap = this.pendingLayout;
      this.pendingLayout = null;
      this.onEvent({ type: 'layout_snapshot', w: snap.w, h: snap.h, nodes: snap.nodes });
    }
  }

  _writeRaw(bytes) {
    this.writeChain = this.writeChain
      .then(() => (this.closed ? undefined : this.link.writeBytes(bytes)))
      .catch((err) => {
        if (!this.closed) this.onEvent({ type: 'transport_error', error: String(err?.message || err) });
      });
    return this.writeChain;
  }

  sendMessage(msgId, writeBody, capacity = 320) {
    const seq = this.allocSeq();
    const frame = encodeFrame(msgId, seq, writeBody, capacity);
    const encoded = encodeCobsCrc16(frame);
    return this._writeRaw(encoded).then(() => seq);
  }

  _waitAck(reqSeq, reqType, timeoutMs) {
    const key = `${reqSeq}:${reqType}`;
    const cached = this.earlyAcks.get(key);
    if (cached) {
      this.earlyAcks.delete(key);
      return Promise.resolve(cached);
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.ackWaiters.delete(key);
        reject(new Error(`ACK timeout (seq=${reqSeq}, type=0x${reqType.toString(16)})`));
      }, timeoutMs);
      this.ackWaiters.set(key, { resolve, reject, timer });
    });
  }

  _clearPendingAcks() {
    this.earlyAcks.clear();
    for (const w of this.ackWaiters.values()) {
      clearTimeout(w.timer);
    }
    this.ackWaiters.clear();
  }

  async hello(timeoutMs = 1500) {
    await this._writeRaw(new Uint8Array([0x00]));
    const p = new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.welcomeWaiter = null;
        reject(new Error('Welcome handshake timeout'));
      }, timeoutMs);
      this.welcomeWaiter = { resolve, reject, timer };
    });
    await this.sendMessage(MSG.HELLO, (w) => {
      w.u8(PROTOCOL_VERSION);
      w.u16(this.link.maxFrameBytes || 300);
      w.u8(4);
    });
    return p;
  }

  ping() {
    return this.sendMessage(MSG.PING, (w) => w.u32(Date.now() & 0xffffffff));
  }

  uploadModule(bytes, { token = 'playground', previewIdx = 0, dark = true, theme = 'studio' } = {}) {
    // Serialize uploads cleanly so rapid edits never interleave chunks.
    this.uploadChain = this.uploadChain
      .catch(() => {})
      .then(() => this._uploadWithRetry(bytes, { token, previewIdx, dark, theme }));
    return this.uploadChain;
  }

  async _uploadWithRetry(bytes, opts) {
    let lastErr = null;
    for (let attempt = 0; attempt < 2; attempt++) {
      if (this.closed) return null;
      if (attempt > 0) {
        await this.sendMessage(MSG.MODULE_ABORT, null, 8).catch(() => {});
        await new Promise((r) => setTimeout(r, 40));
      }
      try {
        return await this._uploadOnce(bytes, opts);
      } catch (err) {
        lastErr = err;
        if (String(err?.message || '').includes('rejected')) break;
      }
    }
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

  async _uploadOnce(bytes, { token, previewIdx, dark, theme }) {
    const t0 = performance.now();
    this._clearPendingAcks();
    await this._writeRaw(new Uint8Array([0x00]));

    const sum = crc32(bytes);
    const beginSeq = await this.sendMessage(MSG.MODULE_BEGIN, (w) => {
      w.u32(bytes.length);
      w.u32(sum);
      w.strU8(token, 64);
    });
    const beginAck = await this._waitAck(beginSeq, MSG.MODULE_BEGIN, Math.max(2500, this.ackTimeoutMs));
    if (beginAck.status !== STATUS.OK) {
      throw new Error(`ModuleBegin rejected (status=${beginAck.status}, ${bytes.length}B)`);
    }

    const chunkSize = this.negotiatedChunk;
    const windowSize = this.negotiatedWindow;
    let offset = 0;
    const inFlight = [];

    while (offset < bytes.length || inFlight.length > 0) {
      if (this.closed) throw new Error('transport closed');
      while (offset < bytes.length && inFlight.length < windowSize) {
        const end = Math.min(offset + chunkSize, bytes.length);
        const slice = bytes.subarray(offset, end);
        const offNow = offset;
        const seq = await this.sendMessage(
          MSG.MODULE_CHUNK,
          (w) => {
            w.u32(offNow);
            w.bytes(slice);
          },
          slice.length + 16,
        );
        inFlight.push(seq);
        offset = end;
      }

      if (inFlight.length > 0) {
        const oldestSeq = inFlight.shift();
        const ack = await this._waitAck(oldestSeq, MSG.MODULE_CHUNK, this.ackTimeoutMs);
        if (ack.status === STATUS.OUT_OF_ORDER) {
          offset = Math.min(ack.arg, bytes.length);
          inFlight.length = 0;
          this._clearPendingAcks();
        } else if (ack.status !== STATUS.OK) {
          throw new Error(`ModuleChunk NACK (status=${ack.status})`);
        }
      }
    }

    const statusPromise = new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.statusWaiter = null;
        reject(new Error('timeout waiting for ModuleStatus'));
      }, 4000);
      this.statusWaiter = { resolve, reject, timer };
    });

    await this.sendMessage(MSG.MODULE_COMMIT, (w) => {
      w.u8(previewIdx);
      w.bool(dark);
      w.strU8(theme, 64);
    });

    const st = await statusPromise;
    if (st && !st.load_ms) st.load_ms = Math.round(performance.now() - t0);
    return st;
  }

  selectPreview(index) {
    return this.sendMessage(MSG.SELECT_PREVIEW, (w) => w.u8(index));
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
    const k = kind === 'down' ? 0 : kind === 'move' ? 1 : 2;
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
  queryLayout() {
    return this.sendMessage(MSG.QUERY_LAYOUT, null, 8);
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
      this.statusWaiter = null;
    }
    if (this.welcomeWaiter) {
      clearTimeout(this.welcomeWaiter.timer);
      this.welcomeWaiter = null;
    }
    await this.link.close().catch(() => {});
  }
}
