import assert from 'node:assert/strict';
import test from 'node:test';

import { CobsStreamDecoder, crc16, crc32, decodeCobsCrc16, encodeCobsCrc16 } from './cobs.js';
import { LiveWireClient } from './client.js';
import { MSG, PROTOCOL_VERSION, STATUS, WireReader, encodeFrame } from './wire.js';

test('CRC16 and CRC32 match Rust reference vectors', () => {
  const vec = new TextEncoder().encode('123456789');
  assert.equal(crc16(vec), 0x29b1);
  assert.equal(crc32(vec), 0xcbf43926);
});

test('Canonical COBS handles zeros, 254-byte boundary, and stream overflow', () => {
  const mixed = new Uint8Array([0x00, 0x11, 0x22, 0x00, 0x00, 0xff, 0x00]);
  const enc = encodeCobsCrc16(mixed);
  assert.equal(enc[enc.length - 1], 0);
  assert.ok(enc.subarray(0, enc.length - 1).every((b) => b !== 0));
  assert.deepEqual(decodeCobsCrc16(enc.subarray(0, enc.length - 1)), mixed);

  // 252 non-zero payload bytes + 2 non-zero CRC bytes = 254 non-zero bytes -> canonical 256B
  const p252 = new Uint8Array(252);
  for (let cand = 1; cand <= 255; cand++) {
    p252.fill(cand);
    const c = crc16(p252);
    if ((c & 0xff) !== 0 && ((c >>> 8) & 0xff) !== 0) break;
  }
  const enc252 = encodeCobsCrc16(p252);
  assert.equal(enc252.length, 256);
  assert.equal(enc252[0], 0xff);
  assert.equal(enc252[255], 0x00);
  assert.deepEqual(decodeCobsCrc16(enc252.subarray(0, 255)), p252);

  // Overflow recovery
  const dec = new CobsStreamDecoder(32);
  const frames = [];
  dec.feed(new Uint8Array(80).fill(0xaa), (f) => frames.push(f));
  dec.feed(new Uint8Array([0x00]), (f) => frames.push(f));
  assert.equal(frames.length, 0);

  const ok = encodeCobsCrc16(new TextEncoder().encode('mirui'));
  dec.feed(ok, (f) => frames.push(new Uint8Array(f)));
  assert.equal(frames.length, 1);
  assert.equal(new TextDecoder().decode(frames[0]), 'mirui');
});

test('LiveWireClient performs Hello, sliding-window upload, layout reassembly, and ModelDelta', async () => {
  const events = [];
  const devDec = new CobsStreamDecoder(2048);
  let rxExpected = 0;
  let rxTotal = 0;
  let rxBuf = null;
  let injectedDropOnce = false;

  const client = new LiveWireClient(
    {
      maxFrameBytes: 300,
      writeBytes: async (bytes) => {
        devDec.feed(bytes, (frame) => {
          const r = new WireReader(frame);
          const id = r.u8();
          const seq = r.u16();
          const reply = (msgId, replySeq, bodyFn) => {
            const out = encodeCobsCrc16(encodeFrame(msgId, replySeq, bodyFn));
            queueMicrotask(() => client.feedBytes(out));
          };

          if (id === MSG.HELLO) {
            reply(MSG.WELCOME, seq, (w) => {
              w.u8(PROTOCOL_VERSION);
              w.u16(128);
              w.u16(128);
              w.u16(300);
              w.u16(64);
              w.u32(24576);
              w.u8(4);
              w.u32(0x1ff);
              w.u32(81920);
              w.strU8('Mock-ESP32', 48);
            });
          } else if (id === MSG.MODULE_BEGIN) {
            rxTotal = r.u32();
            r.u32(); // crc32
            r.strU8(); // token
            rxBuf = new Uint8Array(rxTotal);
            rxExpected = 0;
            reply(MSG.ACK, seq, (w) => {
              w.u16(seq);
              w.u8(MSG.MODULE_BEGIN);
              w.u8(STATUS.OK);
              w.u32(0);
            });
          } else if (id === MSG.MODULE_CHUNK) {
            const off = r.u32();
            const chunk = frame.subarray(7);
            if (!injectedDropOnce && off === 64) {
              // Simulate a lost packet causing an OutOfOrder rewind at offset 64
              injectedDropOnce = true;
              reply(MSG.ACK, seq, (w) => {
                w.u16(seq);
                w.u8(MSG.MODULE_CHUNK);
                w.u8(STATUS.OUT_OF_ORDER);
                w.u32(rxExpected);
              });
              return;
            }
            if (off > rxExpected) {
              reply(MSG.ACK, seq, (w) => {
                w.u16(seq);
                w.u8(MSG.MODULE_CHUNK);
                w.u8(STATUS.OUT_OF_ORDER);
                w.u32(rxExpected);
              });
              return;
            }
            rxBuf.set(chunk, off);
            if (off + chunk.length > rxExpected) rxExpected = off + chunk.length;
            reply(MSG.ACK, seq, (w) => {
              w.u16(seq);
              w.u8(MSG.MODULE_CHUNK);
              w.u8(STATUS.OK);
              w.u32(rxExpected);
            });
          } else if (id === MSG.MODULE_COMMIT) {
            reply(MSG.MODULE_STATUS, seq, (w) => {
              w.bool(rxExpected === rxTotal);
              w.u16(12);
              w.u32(72000);
              w.u8(1);
              w.strU8('playground::main', 200);
            });
          } else if (id === MSG.QUERY_LAYOUT) {
            // Send 2 paginated LayoutSnapshot frames
            for (const [offset, entityId] of [
              [0, 10],
              [1, 11],
            ]) {
              reply(MSG.LAYOUT_SNAPSHOT, seq, (w) => {
                w.u16(128);
                w.u16(128);
                w.u16(2);
                w.u16(offset);
                w.u8(1);
                w.u32(entityId);
                w.u32(1);
                w.rect({ x: offset * 10, y: 0, w: 60, h: 20 });
                w.u8(0);
                w.u8(0);
                w.u8(0);
                w.u8(0);
                w.u8(1);
              });
            }
          }
        });
      },
      close: async () => {},
    },
    (ev) => events.push(ev),
  );

  const info = await client.hello(1000);
  assert.equal(info.device_name, 'Mock-ESP32');
  assert.equal(client.negotiatedChunk, 64);
  assert.equal(client.negotiatedWindow, 4);

  const payload = new Uint8Array(210);
  for (let i = 0; i < payload.length; i++) payload[i] = (i * 37) & 0xff;
  const st = await client.uploadModule(payload, { previewIdx: 0, dark: true, theme: 'studio' });
  assert.equal(st.ok, true);
  assert.deepEqual(rxBuf, payload);

  await client.queryLayout();
  await new Promise((r) => setTimeout(r, 20));
  const snap = events.find((e) => e.type === 'layout_snapshot');
  assert.ok(snap);
  assert.equal(snap.nodes.length, 2);
  assert.equal(snap.nodes[1].entity_id, 11);

  // Bidirectional ModelDelta from device -> browser
  const deltaFrame = encodeCobsCrc16(
    encodeFrame(MSG.MODEL_DELTA, 0, (w) => {
      w.u32(0);
      w.u16(2);
      w.wireVal('Fixed', '2.5');
    }),
  );
  client.feedBytes(deltaFrame);
  const delta = events.find((e) => e.type === 'model_delta');
  assert.deepEqual(delta, { type: 'model_delta', slot: 0, field_idx: 2, kind: 'Fixed', value: 2.5, _seq: 0 });

  await client.close();
});

test('invalid or stalled chunk offsets abort without skipping bytes or committing', async () => {
  for (const offset of [0, 1, 32, 0xffffffff]) {
    const decoder = new CobsStreamDecoder(2048);
    const sent = [];
    const events = [];
    const client = new LiveWireClient({
      maxWindow: 1,
      close: async () => {},
      writeBytes: async bytes => {
        decoder.feed(bytes, frame => {
          const reader = new WireReader(frame);
          const id = reader.u8();
          const seq = reader.u16();
          sent.push(id);
          if (id === MSG.MODULE_ABORT) return;
          if (id === MSG.MODULE_COMMIT || sent.length > 4) throw new Error('unexpected request');
          const response = encodeFrame(MSG.ACK, seq, w => {
            w.u16(seq);
            w.u8(id);
            w.u8(id === MSG.MODULE_BEGIN ? STATUS.OK : STATUS.OUT_OF_ORDER);
            w.u32(offset);
          });
          queueMicrotask(() => client.feedBytes(encodeCobsCrc16(response)));
        });
      },
    }, event => events.push(event));

    assert.equal(await client.uploadModule(new Uint8Array(32)), null);
    assert.deepEqual(sent, [
      MSG.MODULE_BEGIN, MSG.MODULE_CHUNK, ...(offset === 0 ? [MSG.MODULE_CHUNK] : []), MSG.MODULE_ABORT,
    ]);
    assert.match(events.at(-1).msg, /ModuleChunk rejected/);
    await client.close();
  }
});
