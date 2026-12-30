import assert from 'node:assert/strict';
import test from 'node:test';

import { CobsStreamDecoder, crc16, crc32, crc32c, decodeCobsCrc16, encodeCobsCrc16 } from './cobs.js';
import { LiveWireClient } from './client.js';
import {
  COLOR_FORMAT, MSG, PROTOCOL_VERSION, RUNTIME_MODE, SHELL_FITTINGS, SHELL_KIND, STATUS,
  WireReader, WireWriter, decodeDeviceFrame, encodeFrame,
} from './wire.js';

test('CRC16 and CRC32 match Rust reference vectors', () => {
  const vec = new TextEncoder().encode('123456789');
  assert.equal(crc16(vec), 0x29b1);
  assert.equal(crc32(vec), 0xcbf43926);
  assert.equal(crc32c(vec), 0xe3069283);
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

          if ([MSG.MODULE_BEGIN, MSG.MODULE_CHUNK, MSG.MODULE_COMMIT].includes(id)) {
            assert.equal(r.u32(), 17);
            assert.equal(r.u32(), 1);
          }
          if (id === MSG.HELLO) {
            reply(MSG.WELCOME, seq, (w) => {
              w.u32(17);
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
              w.u16(256); // scale_q8 = 1.0x
              w.u8(COLOR_FORMAT.RGB565_SWAPPED); // color_format
              w.u8(0); // rotation
              w.u16(0); w.u16(0); w.u16(0); w.u16(0); // safe_insets
              w.u16(0); // screen_radius
              w.u16(0); w.u16(0); w.u16(0); w.u16(0); // screen_insets
              w.u8(0); // has_shell = 0
              w.u32(0); // active_mirx_len
              w.u32(0); // active_mirx_crc32
              w.u8(RUNTIME_MODE.MRVM);
              w.strU8('', 32);
              w.strU8('', 32);
            });
          } else if (id === MSG.MODULE_BEGIN) {
            rxTotal = r.u32();
            r.u32(); // crc32
            r.strU8(); // token
            rxBuf = new Uint8Array(rxTotal);
            rxExpected = 0;
            reply(MSG.ACK, seq, (w) => {
              w.u32(17);
              w.u32(1);
              w.u16(seq);
              w.u8(MSG.MODULE_BEGIN);
              w.u8(STATUS.OK);
              w.u32(0);
            });
          } else if (id === MSG.MODULE_CHUNK) {
            const off = r.u32();
            const chunk = frame.subarray(r.pos);
            if (!injectedDropOnce && off === 64) {
              // Simulate a lost packet causing an OutOfOrder rewind at offset 64
              injectedDropOnce = true;
              reply(MSG.ACK, seq, (w) => {
                w.u32(17);
                w.u32(1);
                w.u16(seq);
                w.u8(MSG.MODULE_CHUNK);
                w.u8(STATUS.OUT_OF_ORDER);
                w.u32(rxExpected);
              });
              return;
            }
            if (off > rxExpected) {
              reply(MSG.ACK, seq, (w) => {
                w.u32(17);
                w.u32(1);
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
              w.u32(17);
              w.u32(1);
              w.u16(seq);
              w.u8(MSG.MODULE_CHUNK);
              w.u8(STATUS.OK);
              w.u32(rxExpected);
            });
          } else if (id === MSG.MODULE_COMMIT) {
            reply(MSG.MODULE_STATUS, seq, (w) => {
              w.u32(17);
              w.u32(1);
              w.bool(rxExpected === rxTotal);
              w.u16(12);
              w.u32(72000);
              w.u16(1);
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
            w.u32(17);
            w.u32(1);
            w.u16(seq);
            w.u8(id);
            w.u8(id === MSG.MODULE_BEGIN ? STATUS.OK : STATUS.OUT_OF_ORDER);
            w.u32(offset);
          });
          queueMicrotask(() => client.feedBytes(encodeCobsCrc16(response)));
        });
      },
    }, event => events.push(event));

    client.welcome = { session: 17, max_module_bytes: 64 };
    assert.equal(await client.uploadModule(new Uint8Array(32)), null);
    assert.deepEqual(sent, [
      MSG.MODULE_BEGIN, MSG.MODULE_CHUNK, ...(offset === 0 ? [MSG.MODULE_CHUNK] : []), MSG.MODULE_ABORT,
    ]);
    assert.match(events.at(-1).msg, /ModuleChunk rejected/);
    await client.close();
  }
});

function layoutFixture() {
  const sent = [];
  const events = [];
  let notifyRetry, notifyTimeout;
  const retry = new Promise((resolve) => { notifyRetry = resolve; });
  const timeout = new Promise((resolve) => { notifyTimeout = resolve; });
  const client = new LiveWireClient({
    writeBytes: async (bytes) => {
      if (bytes.length === 1) return;
      const r = new WireReader(decodeCobsCrc16(bytes.subarray(0, -1)));
      const type = r.u8();
      const seq = r.u16();
      if (type !== MSG.QUERY_LAYOUT) return;
      sent.push(seq);
      if (sent.length === 2) notifyRetry();
    },
    close: async () => {},
  }, (event) => {
    events.push(event);
    if (event.type === 'layout_error') notifyTimeout();
  });
  client.ackTimeoutMs = 15;
  function page(seq, offset, total, ids, width = 128, count = ids.length) {
    client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.LAYOUT_SNAPSHOT, seq, (w) => {
      w.u16(width);
      w.u16(128);
      w.u16(total);
      w.u16(offset);
      w.u8(count);
      for (const id of ids) {
        w.u32(id);
        w.u32(0);
        w.rect({ x: 0, y: 0, w: 60, h: 20 });
        w.u32(0);
        w.u8(1);
      }
    })));
  }
  return { client, sent, events, page, retry, timeout };
}

test('a lost layout page retries only the query and discards delayed pages from the first snapshot', async () => {
  const { client, sent, events, page, retry } = layoutFixture();
  const first = await client.queryLayout();
  page(first, 0, 2, [10]);
  await retry;
  assert.equal(sent.length, 2);
  const second = sent[1];
  assert.notEqual(second, first);
  page(first, 1, 2, [11]);
  page(second, 0, 2, [20]);
  page(first, 0, 0, []);
  page(second, 1, 2, [21]);
  assert.deepEqual(events.map((e) => e.nodes.map((n) => n.entity_id)), [[20, 21]]);
  await client.close();
});

test('invalid layout sizes and delayed empty snapshots cannot replace a fresh query', async () => {
  const { client, sent, events, page } = layoutFixture();
  const old = await client.queryLayout();
  const seq = await client.queryLayout();
  page(old, 0, 0, []);
  page(seq, 0, 1, [1], 128, 2);
  page(seq, 0, 1, [2, 3]);
  page(seq, 0, 2, [4]);
  page(seq, 1, 2, [5], 240);
  page(seq, 1, 3, [6]);
  assert.equal(events.length, 0);
  page(seq, 1, 2, [7]);
  page(seq, 0, 0, []);
  assert.deepEqual(events[0].nodes.map((n) => n.entity_id), [4, 7]);
  const empty = await client.queryLayout();
  page(empty, 0, 0, []);
  assert.equal(events.length, 2);
  assert.deepEqual(events[1].nodes, []);
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.equal(sent.length, 3);
  await client.close();
});

test('layout timeouts stop after one retry and session changes cancel pending work', async () => {
  const { client, sent, events, page, timeout } = layoutFixture();
  await client.queryLayout();
  await timeout;
  assert.equal(sent.length, 2);
  assert.deepEqual(events.map((e) => e.type), ['layout_error']);
  const prev = await client.queryLayout();
  await assert.rejects(client.hello(5), /timeout/);
  page(prev, 0, 1, [7]);
  await client.queryLayout();
  await client.close();
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.equal(sent.length, 4);
  assert.equal(events.length, 1);
});

test('a stale success cannot retire a newer layout request', async () => {
  const { client, sent, events, page } = layoutFixture();
  const seq = await client.queryLayout();
  page(seq, 0, 2, [10]);
  client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.MODULE_STATUS, 7, (w) => {
    w.u32(17);
    w.u32(1);
    w.bool(true);
    w.u16(1);
    w.u32(16384);
    w.u16(1);
    w.strU8('ready');
  })));
  page(seq, 1, 2, [11]);
  await new Promise((resolve) => setTimeout(resolve, 40));
  assert.deepEqual(events.map((e) => e.type), ['layout_snapshot']);
  assert.equal(sent.length, 1);
  await client.close();
});

test('a refusal to begin reports memory and size failures separately without a second upload', async () => {
  for (const [status, reason] of [
    [STATUS.OUT_OF_MEMORY, /insufficient memory.*32 B/],
    [STATUS.TOO_LARGE, /32 B.*limit.*16 B/],
  ]) {
    const decoder = new CobsStreamDecoder(2048);
    const sent = [];
    const events = [];
    const client = new LiveWireClient({
      close: async () => {},
      writeBytes: async bytes => decoder.feed(bytes, frame => {
        const reader = new WireReader(frame);
        const id = reader.u8();
        const seq = reader.u16();
        sent.push(id);
        const response = encodeFrame(MSG.ACK, seq, w => {
          w.u32(17);
          w.u32(1);
          w.u16(seq);
          w.u8(id);
          w.u8(status);
          w.u32(0);
        });
        queueMicrotask(() => client.feedBytes(encodeCobsCrc16(response)));
      }),
    }, event => events.push(event));
    client.welcome = { session: 17, max_module_bytes: status === STATUS.TOO_LARGE ? 16 : 64 };
    assert.equal(await client.uploadModule(new Uint8Array(32)), null);
    assert.deepEqual(sent, status === STATUS.TOO_LARGE ? [] : [MSG.MODULE_BEGIN]);
    assert.match(events.at(-1).msg, reason);
    await client.close();
  }
});

test('a receipt must match the active session, transfer and commit request', async () => {
  const sent = [];
  const events = [];
  const decoder = new CobsStreamDecoder(2048);
  const client = new LiveWireClient({
    close: async () => {},
    writeBytes: async bytes => decoder.feed(bytes, frame => {
      const r = new WireReader(frame);
      const id = r.u8();
      const seq = r.u16();
      sent.push(id);
      const reply = (kind, packet, body) =>
        client.feedBytes(encodeCobsCrc16(encodeFrame(kind, packet, body)));
      assert.equal(r.u32(), 17);
      assert.equal(r.u32(), 1);
      if (id === MSG.MODULE_COMMIT) {
        assert.equal(r.u16(), 300);
        for (const [session, number, packet, ok] of [
          [16, 1, seq, false], [17, 2, seq, false], [17, 1, seq - 1, false], [17, 1, seq, true],
        ]) {
          reply(MSG.MODULE_STATUS, packet, w => {
            w.u32(session);
            w.u32(number);
            w.bool(ok);
            w.u16(5);
            w.u32(7000);
            w.u16(420);
            w.strU8('watch');
          });
        }
        return;
      }
      for (const [session, number, status] of [[16, 1, STATUS.BUSY], [17, 2, STATUS.BUSY], [17, 1, STATUS.OK]]) {
        reply(MSG.ACK, seq, w => {
          w.u32(session);
          w.u32(number);
          w.u16(seq);
          w.u8(id);
          w.u8(status);
          w.u32(id === MSG.MODULE_CHUNK ? 2 : 0);
        });
      }
    }),
  }, e => events.push(e));
  client.welcome = { session: 17, max_module_bytes: 2048 };
  const result = await client.uploadModule(Uint8Array.of(1, 2), { previewIdx: 300 });
  assert.equal(result.ok, true);
  assert.equal(result.preview_count, 420);
  assert.deepEqual(sent, [MSG.MODULE_BEGIN, MSG.MODULE_CHUNK, MSG.MODULE_COMMIT]);
  assert.deepEqual(events, [result]);
  await client.close();
});

test('a cumulative ACK, a missing chunk and a lost final ACK recover within one upload', async () => {
  const decoder = new CobsStreamDecoder(2048);
  const offsets = [];
  const control = [];
  const client = new LiveWireClient({
    maxWindow: 3,
    close: async () => {},
    writeBytes: async bytes => {
      decoder.feed(bytes, frame => {
        const r = new WireReader(frame);
        const id = r.u8(), seq = r.u16();
        const session = r.u32(), transfer = r.u32();
        if (id !== MSG.MODULE_CHUNK) control.push(id);
        let status = STATUS.OK, next = 0;
        if (id === MSG.MODULE_CHUNK) {
          const start = r.u32();
          offsets.push(start);
          next = start + frame.length - r.pos;
          // The first ACK is lost. Chunk 2 never gets to the device.
          // A later NACK tells us exactly which bytes are missing.
          if (start === 0 || (start === 64 && offsets.length === 3)) return;
          if (start >= 96 && offsets.length <= 5) {
            status = STATUS.OUT_OF_ORDER;
            next = 64;
          }
          if (start === 128 && offsets.length === 8) return;
        }
        const commit = id === MSG.MODULE_COMMIT;
        const response = encodeFrame(commit ? MSG.MODULE_STATUS : MSG.ACK, seq, w => {
          w.u32(session);
          w.u32(transfer);
          if (commit) {
            w.bool(true);
            w.u16(12);
            w.u32(65000);
            w.u16(1);
            w.strU8('preview', 200);
          } else {
            w.u16(seq);
            w.u8(id);
            w.u8(status);
            w.u32(next);
          }
        });
        setTimeout(() => client.feedBytes(encodeCobsCrc16(response)), 1);
      });
    },
  }, () => {});
  client.welcome = { session: 17, max_module_bytes: 1024 };
  client.negotiatedChunk = 32;
  client.ackTimeoutMs = 50;
  assert.equal((await client.uploadModule(new Uint8Array(129)))?.ok, true);
  assert.deepEqual(control, [MSG.MODULE_BEGIN, MSG.MODULE_COMMIT]);
  assert.deepEqual(offsets, [0, 32, 64, 96, 128, 64, 96, 128, 128]);
  assert.equal(client.ackWaiters.size, 0);
  await client.close();
});

test('a preview needs the current session, index and a successful ACK', async () => {
  const events = [];
  const decoder = new CobsStreamDecoder(512);
  const client = new LiveWireClient({
    close: async () => {},
    writeBytes: async bytes => decoder.feed(bytes, frame => {
      const r = new WireReader(frame);
      assert.equal(r.u8(), MSG.SELECT_PREVIEW);
      const seq = r.u16();
      assert.equal(r.u32(), 41);
      const index = r.u16();
      assert.equal(index, 301 + events.length);
      for (const [session, transfer, status] of [
        [40, 0, STATUS.OK], [41, 9, STATUS.OK],
        [41, 0, index === 301 ? STATUS.NOT_FOUND : STATUS.OK],
      ]) {
        client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.ACK, seq, w => {
          w.u32(session);
          w.u32(transfer);
          w.u16(seq);
          w.u8(MSG.SELECT_PREVIEW);
          w.u8(status);
          w.u32(index === 302 ? 1 : index);
        })));
      }
    }),
  }, event => events.push(event));
  client.welcome = { session: 41 };
  client.transfer = 9;
  await client.selectPreview(300, () => false);
  for (const index of [301, 302, 303]) await client.selectPreview(index);
  assert.deepEqual(events.map(e => [e.type, e.preview_idx, e.ok]), [
    ['preview_status', 301, false], ['preview_status', 302, false], ['preview_status', 303, true],
  ]);
  assert.match(events[0].msg, /301/);
  await client.close();
});

test('WireWriter.wireVal matches lowercase and mixed-case kinds and preserves String whitespace', () => {
  const roundtrip = (kind, raw) => {
    const w = new WireWriter(256);
    w.wireVal(kind, raw);
    return new WireReader(w.finish()).wireVal();
  };
  assert.deepEqual(roundtrip('bool', 'true'), { kind: 'Bool', value: true });
  assert.deepEqual(roundtrip('Bool', 'false'), { kind: 'Bool', value: false });
  assert.deepEqual(roundtrip('i8', '-12'), { kind: 'I32', value: -12 });
  assert.deepEqual(roundtrip('i32', '4800'), { kind: 'I32', value: 4800 });
  assert.deepEqual(roundtrip('u16', '50000'), { kind: 'I32', value: 50000 });
  assert.deepEqual(roundtrip('u32', '3000000000'), { kind: 'Str', value: '3000000000' });
  assert.deepEqual(roundtrip('Fixed', '1.5'), { kind: 'Fixed', value: 1.5 });
  assert.deepEqual(roundtrip('f32', '3.25'), { kind: 'Str', value: '3.25' });
  assert.deepEqual(roundtrip('String', '  Ada  '), { kind: 'Str', value: '  Ada  ' });
  assert.deepEqual(roundtrip('Color', '#ff4080cc'), { kind: 'Str', value: '#ff4080cc' });
  assert.deepEqual(roundtrip('enum', '#2'), { kind: 'Str', value: '#2' });
});

test('LiveWireClient coalesces queued PointerMove frames and drops stale moves on PointerUp', async () => {
  const sent = [];
  let releaseFirstWrite;
  let writeCount = 0;
  const decoder = new CobsStreamDecoder(512);
  const client = new LiveWireClient({
    close: async () => {},
    writeBytes: async (bytes) => {
      writeCount++;
      decoder.feed(bytes, (frame) => {
        const r = new WireReader(frame);
        const msgId = r.u8();
        r.u16();
        assert.equal(msgId, MSG.POINTER);
        sent.push([r.u8(), r.i16(), r.i16()]);
      });
      if (writeCount === 1) {
        await new Promise((resolve) => { releaseFirstWrite = resolve; });
      }
    },
  }, () => {});

  const pDown = client.sendPointer('down', 10, 20);
  await Promise.resolve();
  // Queue a burst of PointerMove frames while `down` write is still in flight.
  client.sendPointer('move', 11, 21);
  client.sendPointer('move', 12, 22);
  client.sendPointer('move', 13, 23);
  client.sendPointer('move', 14, 24);
  releaseFirstWrite();
  await pDown;
  await client.writeChain;

  // Only the latest coalesced move (14, 24) should be sent instead of all 4 moves.
  assert.deepEqual(sent, [
    [0, 10, 20],
    [1, 14, 24],
  ]);

  // Queue moves followed immediately by PointerUp before writeChain drains: stale move is discarded.
  sent.length = 0;
  writeCount = 0;
  const pDown2 = client.sendPointer('down', 30, 40);
  await Promise.resolve();
  client.sendPointer('move', 35, 45);
  const pUp = client.sendPointer('up', 36, 46);
  releaseFirstWrite();
  await pDown2;
  await pUp;
  assert.deepEqual(sent, [
    [0, 30, 40],
    [2, 36, 46],
  ]);
  await client.close();
});

test('Welcome decodes HiDPI scale, safe-area insets, screen radius, and parametric shell', () => {
  const frame = encodeFrame(MSG.WELCOME, 11, (w) => {
    w.u32(42);
    w.u8(PROTOCOL_VERSION);
    w.u16(240);
    w.u16(240);
    w.u16(300);
    w.u16(224);
    w.u32(262144);
    w.u8(8);
    w.u32(0x1ff);
    w.u32(2048000);
    w.strU8('HiDPI Square DevKit', 48);
    w.u16(512); // 2.0x HiDPI
    w.u8(COLOR_FORMAT.RGB565); // color_format
    w.u8(1); // rotation 90°
    w.u16(10); w.u16(8); w.u16(12); w.u16(6); // safe_insets
    w.u16(36); // screen_radius
    w.u16(1); w.u16(2); w.u16(3); w.u16(4); // screen_insets
    w.u8(1); // has_shell
    w.u8(SHELL_KIND.PARAMETRIC);
    w.u16(14); w.u16(14); w.u16(14); w.u16(14); // bezel_insets
    w.u16(48); // housing_radius
    w.u8(6); // ring_width
    w.bytes(new Uint8Array([232, 228, 216, 255]));
    w.bytes(new Uint8Array([48, 52, 60, 255]));
    w.u16(SHELL_FITTINGS.USB_BOTTOM | SHELL_FITTINGS.SIDE_BUTTON_RIGHT);
    w.u32(148000); // active_mirx_len
    w.u32(0xdeadbeef); // active_mirx_crc32
    w.u8(RUNTIME_MODE.AOT);
    w.strU8('0.65.0', 32);
    w.strU8('g1d286b5-release', 32);
  });

  const decoded = decodeDeviceFrame(frame);
  assert.ok(decoded);
  assert.equal(decoded.type, 'welcome');
  assert.equal(decoded.active_mirx_len, 148000);
  assert.equal(decoded.active_mirx_crc32, 0xdeadbeef);
  assert.equal(decoded.runtime_mode, RUNTIME_MODE.AOT);
  assert.equal(decoded.runtime_mode_label, 'AOT');
  assert.equal(decoded.fw_version, '0.65.0');
  assert.equal(decoded.fw_build, 'g1d286b5-release');
  assert.equal(decoded.w, 240);
  assert.equal(decoded.h, 240);
  assert.equal(decoded.scale_q8, 512);
  assert.equal(decoded.scale, 2);
  assert.equal(decoded.color_format, COLOR_FORMAT.RGB565);
  assert.equal(decoded.color_format_label, 'RGB565');
  assert.equal(decoded.rotation, 1);
  assert.deepEqual(decoded.safe_insets, [10, 8, 12, 6]);
  assert.equal(decoded.screen_radius, 36);
  assert.deepEqual(decoded.screen_insets, [1, 2, 3, 4]);
  assert.deepEqual(decoded.shell, {
    kind: SHELL_KIND.PARAMETRIC,
    bezel_insets: [14, 14, 14, 14],
    housing_radius: 48,
    ring_width: 6,
    housing_rgba: [232, 228, 216, 255],
    accent_rgba: [48, 52, 60, 255],
    fittings: SHELL_FITTINGS.USB_BOTTOM | SHELL_FITTINGS.SIDE_BUTTON_RIGHT,
  });

  // Truncated shell, zero scale_q8, or invalid color_format must be rejected cleanly.
  assert.equal(decodeDeviceFrame(frame.subarray(0, frame.length - 1)), null);
  const scaleOff = 3 + 26 + 1 + 'HiDPI Square DevKit'.length;
  const badScale = frame.slice();
  badScale[scaleOff] = 0;
  badScale[scaleOff + 1] = 0;
  assert.equal(decodeDeviceFrame(badScale), null);
  const badFmt = frame.slice();
  badFmt[scaleOff + 2] = 99;
  assert.equal(decodeDeviceFrame(badFmt), null);
  const badRot = frame.slice();
  badRot[scaleOff + 3] = 4;
  assert.equal(decodeDeviceFrame(badRot), null);

  // DisplayChanged roundtrip & bounds checks
  const dcFrame = encodeFrame(MSG.DISPLAY_CHANGED, 11, (w) => {
    w.u16(240);
    w.u16(320);
    w.u16(512);
    w.u8(COLOR_FORMAT.RGB565);
    w.u8(3);
    w.u16(4); w.u16(8); w.u16(12); w.u16(16);
    w.u16(24);
    w.u16(1); w.u16(1); w.u16(1); w.u16(1);
  });
  const dc = decodeDeviceFrame(dcFrame);
  assert.ok(dc);
  assert.equal(dc.type, 'display_changed');
  assert.equal(dc.w, 240);
  assert.equal(dc.h, 320);
  assert.equal(dc.scale, 2);
  assert.equal(dc.rotation, 3);
  assert.deepEqual(dc.safe_insets, [4, 8, 12, 16]);
  assert.equal(dc.screen_radius, 24);
  assert.deepEqual(dc.screen_insets, [1, 1, 1, 1]);
  assert.equal(decodeDeviceFrame(dcFrame.subarray(0, dcFrame.length - 1)), null);
});

test('LiveWireClient sends SetPowerLevel wire frame cleanly', async () => {
  const sent = [];
  const dec = new CobsStreamDecoder(512);
  const client = new LiveWireClient({
    maxFrameBytes: 300,
    writeBytes: async (bytes) => {
      dec.feed(bytes, (frame) => {
        const r = new WireReader(frame);
        sent.push({ id: r.u8(), seq: r.u16(), level: r.u8() });
      });
    },
  });
  await client.setPowerLevel(2);
  await client.setPowerLevel(0);
  assert.equal(sent.length, 2);
  assert.equal(sent[0].id, MSG.SET_POWER_LEVEL);
  assert.equal(sent[0].level, 2);
  assert.equal(sent[1].id, MSG.SET_POWER_LEVEL);
  assert.equal(sent[1].level, 0);
});

test('LiveWireClient sends PinModule wire frame and resolves Ack', async () => {
  const sent = [];
  const dec = new CobsStreamDecoder(512);
  let client;
  client = new LiveWireClient(
    {
      maxFrameBytes: 300,
      writeBytes: async (bytes) => {
        dec.feed(bytes, (frame) => {
          const r = new WireReader(frame);
          const id = r.u8();
          const seq = r.u16();
          const pin = r.u8();
          sent.push({ id, seq, pin });
          if (id === MSG.PIN_MODULE) {
            const ack = encodeFrame(MSG.ACK, seq, (w) => {
              w.u32(0);
              w.u32(0);
              w.u16(seq);
              w.u8(MSG.PIN_MODULE);
              w.u8(STATUS.OK);
              w.u32(pin ? 4096 : 0);
            });
            client.feedBytes(encodeCobsCrc16(ack));
          }
        });
      },
    },
    () => {},
  );
  const pinned = await client.pinModule(true);
  assert.deepEqual(pinned, { pinned: true, bytes: 4096 });
  const cleared = await client.pinModule(false);
  assert.deepEqual(cleared, { pinned: false, bytes: 0 });
  assert.equal(sent[0].id, MSG.PIN_MODULE);
  assert.equal(sent[0].pin, 1);
  assert.equal(sent[1].id, MSG.PIN_MODULE);
  assert.equal(sent[1].pin, 0);
});

test('JS delta encoder matches Rust format, shrinks 1-line edits, and LiveWireClient auto-deltas with fallback', async () => {
  const {
    decodeMirxDelta,
    encodeMirxDeltaIfSmaller,
    parseMirxChunkDigests,
  } = await import('./delta.js');
  const { CAP_DELTA_TRANSFER } = await import('./wire.js');

  function makeSyntheticMirx(chunks) {
    const tableOff = 44;
    let dataOff = tableOff + chunks.length * 16;
    let total = dataOff;
    for (const [, p] of chunks) total += p.length;
    const out = new Uint8Array(total);
    const view = new DataView(out.buffer);
    out.set([0x4d, 0x49, 0x52, 0x58, 1, 0, 1, 0], 0);
    view.setUint16(8, chunks.length, true);
    view.setUint32(12, tableOff, true);
    view.setUint32(16, total, true);
    view.setUint32(40, crc32(out.subarray(0, 40)), true);
    chunks.forEach(([ty, payload], i) => {
      const e = tableOff + i * 16;
      view.setUint16(e, ty, true);
      view.setUint32(e + 4, dataOff, true);
      view.setUint32(e + 8, payload.length, true);
      out.set(payload, dataOff);
      dataOff += payload.length;
    });
    return out;
  }

  const modV1 = new Uint8Array(4096);
  for (let i = 0; i < modV1.length; i++) modV1[i] = ((i * 131) ^ (i >> 3)) & 0xff;
  const img = new Uint8Array(16384);
  for (let i = 0; i < img.length; i++) img[i] = ((i * 29) ^ 0x5a) & 0xff;
  const base = makeSyntheticMirx([[0x0010, modV1], [0x0001, img]]);

  const modV2 = modV1.slice();
  modV2.set([0xde, 0xad, 0xbe, 0xef], 1024);
  const target = makeSyntheticMirx([[0x0010, modV2], [0x0001, img]]);

  // Real MIRX chunks end in a 4-byte IEEE CRC-32 trailer; CRC-32C digests must NOT cancel.
  const withIeeeTail = (body) => {
    const out = new Uint8Array(body.length + 4);
    out.set(body, 0);
    new DataView(out.buffer).setUint32(body.length, crc32(body), true);
    return out;
  };
  const mirxTailA = makeSyntheticMirx([[0x0010, withIeeeTail(modV1)]]);
  const mirxTailB = makeSyntheticMirx([[0x0010, withIeeeTail(modV2)]]);
  assert.equal(crc32(mirxTailA), crc32(mirxTailB));
  assert.notEqual(crc32c(mirxTailA), crc32c(mirxTailB));
  assert.notEqual(parseMirxChunkDigests(mirxTailA)[0].crc32, parseMirxChunkDigests(mirxTailB)[0].crc32);

  const digests = parseMirxChunkDigests(base);
  assert.equal(digests.length, 2);
  const patch = encodeMirxDeltaIfSmaller(base, target);
  assert.ok(patch && patch.length < 256, `expected tiny patch, got ${patch?.length}`);
  assert.deepEqual(decodeMirxDelta(patch, base, target.length), target);

  // End-to-end LiveWireClient: full -> delta -> BaseMismatch fallback -> full
  const dec = new CobsStreamDecoder(2048);
  const began = [];
  let resident = null;
  let rxMode = 'full';
  let rxTargetLen = 0;
  let rxExpectedCrc = 0;
  let rxExpectedPatchCrc = 0;
  let rxPatch = null;
  let rxWritten = 0;
  let forceMismatchOnce = false;
  let client;
  client = new LiveWireClient(
    {
      maxFrameBytes: 300,
      writeBytes: async (bytes) => {
        dec.feed(bytes, (frame) => {
          const r = new WireReader(frame);
          const id = r.u8();
          const seq = r.u16();
          const reply = (msgId, replySeq, bodyFn) =>
            queueMicrotask(() => client.feedBytes(encodeCobsCrc16(encodeFrame(msgId, replySeq, bodyFn))));
          if (id === MSG.HELLO) {
            reply(MSG.WELCOME, seq, (w) => {
              w.u32(7);
              w.u8(PROTOCOL_VERSION);
              w.u16(128); w.u16(128);
              w.u16(300); w.u16(224);
              w.u32(65536); w.u8(4);
              w.u32(CAP_DELTA_TRANSFER);
              w.u32(200000);
              w.strU8('DeltaMock', 48);
              w.u16(256); w.u8(COLOR_FORMAT.RGBA8888); w.u8(0);
              w.u16(0); w.u16(0); w.u16(0); w.u16(0);
              w.u16(0);
              w.u16(0); w.u16(0); w.u16(0); w.u16(0);
              w.u8(0);
              w.u32(resident ? resident.length : 0);
              w.u32(resident ? crc32c(resident) : 0);
              w.u8(RUNTIME_MODE.MRVM);
              w.strU8('', 32);
              w.strU8('', 32);
            });
          } else if (id === MSG.MODULE_BEGIN) {
            const session = r.u32(); const transfer = r.u32();
            rxMode = 'full';
            rxTargetLen = r.u32();
            rxExpectedCrc = r.u32();
            rxExpectedPatchCrc = 0;
            rxPatch = new Uint8Array(rxTargetLen);
            rxWritten = 0;
            began.push('full');
            reply(MSG.ACK, seq, (w) => {
              w.u32(session); w.u32(transfer); w.u16(seq); w.u8(id); w.u8(STATUS.OK); w.u32(0);
            });
          } else if (id === MSG.MODULE_DELTA_BEGIN) {
            const session = r.u32(); const transfer = r.u32();
            const bLen = r.u32(); const bCrc = r.u32();
            const tLen = r.u32(); const tCrc = r.u32();
            const pLen = r.u32(); const pCrc = r.u32();
            began.push('delta');
            if (forceMismatchOnce || !resident || resident.length !== bLen || crc32c(resident) !== bCrc) {
              forceMismatchOnce = false;
              reply(MSG.ACK, seq, (w) => {
                w.u32(session); w.u32(transfer); w.u16(seq); w.u8(id); w.u8(STATUS.BASE_MISMATCH); w.u32(0);
              });
              return;
            }
            rxMode = 'delta';
            rxTargetLen = tLen;
            rxExpectedCrc = tCrc;
            rxExpectedPatchCrc = pCrc;
            rxPatch = new Uint8Array(pLen);
            rxWritten = 0;
            reply(MSG.ACK, seq, (w) => {
              w.u32(session); w.u32(transfer); w.u16(seq); w.u8(id); w.u8(STATUS.OK); w.u32(0);
            });
          } else if (id === MSG.MODULE_CHUNK) {
            const session = r.u32(); const transfer = r.u32();
            const off = r.u32();
            const data = frame.subarray(r.pos);
            rxPatch.set(data, off);
            rxWritten = Math.max(rxWritten, off + data.length);
            reply(MSG.ACK, seq, (w) => {
              w.u32(session); w.u32(transfer); w.u16(seq); w.u8(id); w.u8(STATUS.OK); w.u32(rxWritten);
            });
          } else if (id === MSG.MODULE_COMMIT) {
            const session = r.u32(); const transfer = r.u32();
            if (rxMode === 'delta') {
              assert.equal(crc32(rxPatch), rxExpectedPatchCrc, 'patch_crc32 must be IEEE CRC-32');
              resident = decodeMirxDelta(rxPatch, resident, rxTargetLen);
              assert.equal(crc32c(resident), rxExpectedCrc, 'target_crc32 must be Castagnoli CRC-32C');
            } else {
              assert.equal(crc32(rxPatch), rxExpectedCrc, 'ModuleBegin.crc32 must be IEEE CRC-32');
              resident = rxPatch.slice();
            }
            reply(MSG.MODULE_STATUS, seq, (w) => {
              w.u32(session); w.u32(transfer); w.bool(true); w.u16(4); w.u32(180000); w.u16(1); w.strU8('ok');
            });
          }
        });
      },
      close: async () => {},
    },
    () => {},
  );

  await client.hello(1000);
  const s1 = await client.uploadModule(base);
  assert.equal(s1.ok, true);
  assert.equal(s1.upload_kind, 'full');
  assert.deepEqual(resident, base);

  const s2 = await client.uploadModule(target);
  assert.equal(s2.ok, true);
  assert.equal(s2.upload_kind, 'delta_full');
  assert.ok(s2.wire_bytes < 256);
  assert.deepEqual(resident, target);

  // Forced BaseMismatch falls back cleanly to full upload without failing.
  forceMismatchOnce = true;
  const s3 = await client.uploadModule(base);
  assert.equal(s3.ok, true);
  assert.equal(s3.upload_kind, 'full');
  assert.deepEqual(resident, base);
  assert.deepEqual(began, ['full', 'delta', 'delta', 'full']);
  await client.close();

  // Cross-tab Stage A chunk-digest-only upload (`QueryActiveChunks` -> `delta_chunks`).
  const dec2 = new CobsStreamDecoder(2048);
  let resident2 = base.slice();
  let rx2Mode = 'full';
  let rx2TargetLen = 0;
  let rx2ExpectedTargetCrc = 0;
  let rx2ExpectedPatchCrc = 0;
  let rx2Patch = null;
  let rx2Written = 0;
  let queriedChunks = 0;
  let freshClient;
  freshClient = new LiveWireClient(
    {
      maxFrameBytes: 300,
      writeBytes: async (bytes) => {
        dec2.feed(bytes, (frame) => {
          const r = new WireReader(frame);
          const id = r.u8();
          const seq = r.u16();
          const reply = (msgId, replySeq, bodyFn) =>
            queueMicrotask(() => freshClient.feedBytes(encodeCobsCrc16(encodeFrame(msgId, replySeq, bodyFn))));
          if (id === MSG.HELLO) {
            reply(MSG.WELCOME, seq, (w) => {
              w.u32(9);
              w.u8(PROTOCOL_VERSION);
              w.u16(128); w.u16(128);
              w.u16(300); w.u16(224);
              w.u32(65536); w.u8(4);
              w.u32(CAP_DELTA_TRANSFER);
              w.u32(200000);
              w.strU8('FreshTabMock', 48);
              w.u16(256); w.u8(COLOR_FORMAT.RGBA8888); w.u8(0);
              w.u16(0); w.u16(0); w.u16(0); w.u16(0);
              w.u16(0);
              w.u16(0); w.u16(0); w.u16(0); w.u16(0);
              w.u8(0);
              w.u32(resident2.length);
              w.u32(crc32c(resident2));
              w.u8(RUNTIME_MODE.MRVM);
              w.strU8('', 32);
              w.strU8('', 32);
            });
          } else if (id === MSG.QUERY_ACTIVE_CHUNKS) {
            queriedChunks++;
            const start = r.u16();
            const all = parseMirxChunkDigests(resident2);
            const slice = all.slice(start, start + 1);
            reply(MSG.ACTIVE_CHUNKS_PAGE, seq, (w) => {
              w.u32(resident2.length);
              w.u32(crc32c(resident2));
              w.u16(all.length);
              w.u16(start);
              w.u8(slice.length);
              for (const d of slice) {
                w.u16(d.chunk_type);
                w.u32(d.offset);
                w.u32(d.size);
                w.u32(d.crc32);
              }
            });
          } else if (id === MSG.MODULE_DELTA_BEGIN) {
            const session = r.u32(); const transfer = r.u32();
            const bLen = r.u32(); const bCrc = r.u32();
            const tLen = r.u32(); const tCrc = r.u32();
            const pLen = r.u32(); const pCrc = r.u32();
            assert.equal(bLen, resident2.length);
            assert.equal(bCrc, crc32c(resident2));
            rx2Mode = 'delta';
            rx2TargetLen = tLen;
            rx2ExpectedTargetCrc = tCrc;
            rx2ExpectedPatchCrc = pCrc;
            rx2Patch = new Uint8Array(pLen);
            rx2Written = 0;
            reply(MSG.ACK, seq, (w) => {
              w.u32(session); w.u32(transfer); w.u16(seq); w.u8(id); w.u8(STATUS.OK); w.u32(0);
            });
          } else if (id === MSG.MODULE_CHUNK) {
            const session = r.u32(); const transfer = r.u32();
            const off = r.u32();
            const data = frame.subarray(r.pos);
            rx2Patch.set(data, off);
            rx2Written = Math.max(rx2Written, off + data.length);
            reply(MSG.ACK, seq, (w) => {
              w.u32(session); w.u32(transfer); w.u16(seq); w.u8(id); w.u8(STATUS.OK); w.u32(rx2Written);
            });
          } else if (id === MSG.MODULE_COMMIT) {
            const session = r.u32(); const transfer = r.u32();
            assert.equal(crc32(rx2Patch), rx2ExpectedPatchCrc, 'chunk-delta patch_crc32 must be IEEE CRC-32');
            resident2 = rx2Mode === 'delta' ? decodeMirxDelta(rx2Patch, resident2, rx2TargetLen) : rx2Patch.slice();
            assert.equal(crc32c(resident2), rx2ExpectedTargetCrc, 'chunk-delta target_crc32 must be Castagnoli CRC-32C');
            reply(MSG.MODULE_STATUS, seq, (w) => {
              w.u32(session); w.u32(transfer); w.bool(true); w.u16(3); w.u32(180000); w.u16(1); w.strU8('ok');
            });
          }
        });
      },
      close: async () => {},
    },
    () => {},
  );
  await freshClient.hello(1000);
  const sChunk = await freshClient.uploadModule(target);
  assert.equal(sChunk.ok, true);
  assert.equal(sChunk.upload_kind, 'delta_chunks');
  assert.equal(queriedChunks, 2, 'should paginate 2 chunks across 2 ActiveChunksPage replies');
  assert.ok(sChunk.wire_bytes < 5000, `stage A delta should skip 16 KiB image, got ${sChunk.wire_bytes}`);
  assert.deepEqual(resident2, target);
  await freshClient.close();
});
