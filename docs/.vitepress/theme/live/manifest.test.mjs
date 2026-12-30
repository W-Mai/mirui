import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { LiveWireClient } from './client.js';
import { CobsStreamDecoder, crc32, encodeCobsCrc16 } from './cobs.js';
import {
  API_FLAG_HAS_DESC, MSG, PROTOCOL_VERSION, STATUS, NATIVE_MANIFEST, MAX_MANIFEST_BYTES,
  MAX_API_DESC_BYTES, WireReader, decodeDeviceFrame, decodeManifestApis, encodeFrame,
} from './wire.js';

const hex = readFileSync(new URL('../../../../extensions/live/tests/fixtures/native-manifest.hex', import.meta.url), 'utf8');
const manifest = Uint8Array.from(Buffer.from(hex.trim(), 'hex'));

function device(fault = '') {
  const requests = [];
  const decoder = new CobsStreamDecoder(256);
  let hello = 0;
  const client = new LiveWireClient({
    maxFrameBytes: 64,
    close: async () => {},
    writeBytes: async (bytes) => decoder.feed(bytes, (frame) => {
      const reader = new WireReader(frame);
      const id = reader.u8();
      const seq = reader.u16();
      function emit(type, seq, fn) {
        client.feedBytes(encodeCobsCrc16(encodeFrame(type, seq, fn)));
      }
      const welcome = (seq, name) => emit(MSG.WELCOME, seq, (w) => {
        w.u32(17);
        w.u8(PROTOCOL_VERSION);
        w.u16(240);
        w.u16(240);
        w.u16(64);
        w.u16(44);
        w.u32(24576);
        w.u8(4);
        w.u32(fault === 'old' ? 0 : NATIVE_MANIFEST);
        w.u32(123456);
        w.strU8(name);
        w.u16(256);
        w.u8(3); // RGB565
        w.u8(0); // rotation
        w.u16(0); w.u16(0); w.u16(0); w.u16(0);
        w.u16(0);
        w.u16(0); w.u16(0); w.u16(0); w.u16(0);
        w.u8(0);
        w.u32(0);
        w.u32(0);
        w.u8(1); // MRVM
        w.strU8('', 32);
        w.strU8('', 32);
      });
      if (id === MSG.HELLO) {
        welcome(hello, 'stale');
        hello = seq;
        welcome(seq, 'current');
        return;
      }
      assert.equal(id, MSG.QUERY_CAPS);
      assert.equal(reader.u16(), hello);
      const token = reader.u32();
      const offset = reader.u32();
      assert.equal(frame.length, 13);
      requests.push({ token, offset });
      if (fault === 'silent' || (fault === 'lost' && requests.length === 1)) return;
      if (fault === 'unsupported' || (fault === 'busy' && requests.length === 1)) {
        emit(MSG.ACK, seq, (w) => {
          w.u32(0);
          w.u32(0);
          w.u16(seq);
          w.u8(MSG.QUERY_CAPS);
          w.u8(fault === 'busy' ? STATUS.BUSY : STATUS.UNSUPPORTED);
          w.u32(0);
        });
        return;
      }
      function page(seq, nonce) {
        emit(MSG.CAPS_MANIFEST, seq, (w) => {
          w.u32(nonce);
          w.u32(offset + Number(fault === 'gap' && offset === 0));
          w.u32(manifest.length + Number(fault === 'size' && offset > 0));
          w.u32(crc32(manifest) ^ Number(fault === 'crc' || (fault === 'change' && offset > 0)));
          w.bytes(manifest.subarray(offset, offset + (fault === 'large' ? 46 : 35)));
        });
      }
      page(seq, token - 1);
      page(seq - 1, token);
      page(seq, token);
      page(seq, token);
    }),
  }, () => {});
  return { client, requests };
}

test('manifest matches the Rust fixture with delayed, repeated, busy and missing pages', async () => {
  for (const fault of ['', 'busy', 'lost']) {
    const { client, requests } = device(fault);
    for (let i = 0; i < 2; i++) {
      assert.equal((await client.hello()).device_name, 'current');
      const bytes = await client.queryCaps(300);
      assert.deepEqual(bytes, manifest);
      assert.equal(new DataView(bytes.buffer).getBigUint64(43, true), 0xb2b882e988e7d7b3n);
    }
    assert.notEqual(requests[0].token, requests.at(-1).token);
    if (fault) assert.deepEqual(requests[0], requests[1]);
    await client.close();
  }
});

test('incomplete, changed, oversized and rejected manifests cannot succeed', async () => {
  for (const [fault, error] of [
    ['old', /unavailable/], ['silent', /timeout/], ['gap', /Invalid/], ['large', /Invalid/],
    ['unsupported', /rejected/], ['crc', /checksum/], ['size', /changed/], ['change', /changed/],
  ]) {
    const { client } = device(fault);
    await client.hello();
    await assert.rejects(client.queryCaps(150), error);
    await client.close();
  }
});

test('disconnects and new handshake reject any outstanding query', async () => {
  const { client } = device('silent');
  await client.hello();
  let pending = assert.rejects(client.queryCaps(), /new session/);
  await client.hello();
  await pending;
  pending = assert.rejects(client.queryCaps(), /closed/);
  await client.close();
  await pending;
});

test('reject malformed capability page lengths before allocating a receive buffer', () => {
  for (const [offset, total, length] of [[0, 1, 0], [1, 1, 1], [0, MAX_MANIFEST_BYTES + 1, 1]]) {
    const frame = encodeFrame(MSG.CAPS_MANIFEST, 42, (w) => {
      w.u32(1);
      w.u32(offset);
      w.u32(total);
      w.u32(0);
      w.bytes(new Uint8Array(length));
    });
    assert.equal(decodeDeviceFrame(frame), null);
  }
  assert.equal(decodeDeviceFrame(encodeFrame(MSG.WELCOME, 1)), null);
});

test('only complete render status changes from the active handshake reach the host', async () => {
  const { client } = device();
  const changes = [];
  client.onEvent = msg => {
    if (msg.type === 'render_status') changes.push(msg.error);
  };
  const report = (seq, body) => client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.RENDER_STATUS, seq, body)));
  report(1, w => w.strU8('before hello'));
  const old = await client.hello();
  const current = await client.hello();
  report(old._seq, w => w.strU8('stale'));
  report(current._seq, w => w.strU8('device diagnostic ✓'));
  report(current._seq, w => w.bytes(Uint8Array.of(0, 1)));
  report(current._seq, w => w.bytes(Uint8Array.of(1, 255)));
  report(current._seq, w => w.u8(2));
  report(current._seq, w => w.strU8(''));
  assert.deepEqual(changes, ['device diagnostic ✓', null]);
  await client.close();
});

test('only well-formed log frames from the current device reach the console', async () => {
  const { client } = device();
  const records = [];
  client.onEvent = event => {
    if (event.type === 'log') records.push([event.level, event.msg]);
  };
  const emit = (seq, body) => client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.LOG, seq, body)));
  const message = w => { w.u8(2); w.strU8('[board] 温度过高'); };
  emit(0, message);
  const first = await client.hello();
  const current = await client.hello();
  emit(first._seq, message);
  emit(current._seq, message);
  for (const bytes of [[], [2], [2, 1], [2, 1, 255], [2, 0, 1], [2, 181, ...Array(181).fill(65)]]) {
    emit(current._seq, w => w.bytes(Uint8Array.from(bytes)));
  }
  await client.close();
  emit(current._seq, message);
  assert.deepEqual(records, [[2, '[board] 温度过高']]);
});

test('decodeManifestApis parses v2 flags and preserves 64-bit hex fingerprints', () => {
  const parsed = decodeManifestApis(manifest);
  assert.ok(parsed);
  assert.equal(parsed.projective, true);
  assert.equal(parsed.apis.length, 2);
  assert.equal(parsed.apis[0].namespace, 'lang');
  assert.equal(parsed.apis[0].hasDesc, false);
  assert.equal(parsed.apis[1].namespace, 'mirui');
  assert.equal(parsed.apis[1].version, 1);
  assert.equal(parsed.apis[1].fingerprint, '0xb2b882e988e7d7b3');
  assert.equal(parsed.apis[1].hasDesc, false);

  const withDesc = new Uint8Array(manifest);
  withDesc[51] = API_FLAG_HAS_DESC;
  const parsedDesc = decodeManifestApis(withDesc);
  assert.equal(parsedDesc.apis[1].hasDesc, true);

  const badFlags = new Uint8Array(manifest);
  badFlags[51] = 2;
  assert.equal(decodeManifestApis(badFlags), null);

  const langFlag = new Uint8Array(manifest);
  langFlag[22] = API_FLAG_HAS_DESC;
  assert.equal(decodeManifestApis(langFlag), null);
});

test('queryApiDesc streams paginated .mrapi bytes with CRC, retry, and rejection handling', async () => {
  const payload = Uint8Array.from({ length: 112 }, (_, i) => (i * 7 + 3) & 0xff);
  const decoder = new CobsStreamDecoder(256);
  let hello = 0;
  let fault = '';
  let seen = 0;
  const client = new LiveWireClient({
    maxFrameBytes: 64,
    close: async () => {},
    writeBytes: async (bytes) => decoder.feed(bytes, (frame) => {
      const r = new WireReader(frame);
      const id = r.u8();
      const seq = r.u16();
      const emit = (type, s, fn) => client.feedBytes(encodeCobsCrc16(encodeFrame(type, s, fn)));
      if (id === MSG.HELLO) {
        hello = seq;
        emit(MSG.WELCOME, seq, (w) => {
          w.u32(21);
          w.u8(PROTOCOL_VERSION);
          w.u16(240);
          w.u16(240);
          w.u16(64);
          w.u16(44);
          w.u32(24576);
          w.u8(4);
          w.u32(NATIVE_MANIFEST);
          w.u32(123456);
          w.strU8('dev');
          w.u16(256);
          w.u8(3);
          w.u8(0);
          w.u16(0); w.u16(0); w.u16(0); w.u16(0);
          w.u16(0);
          w.u16(0); w.u16(0); w.u16(0); w.u16(0);
          w.u8(0);
          w.u32(0);
          w.u32(0);
          w.u8(1); // MRVM
          w.strU8('', 32);
          w.strU8('', 32);
        });
        return;
      }
      assert.equal(id, MSG.QUERY_API_DESC);
      assert.equal(r.u16(), hello);
      const token = r.u32();
      const offset = r.u32();
      const namespace = r.strU8();
      seen++;
      if (namespace !== 'demo_ext') {
        emit(MSG.ACK, seq, (w) => {
          w.u32(0); w.u32(0); w.u16(seq); w.u8(MSG.QUERY_API_DESC); w.u8(STATUS.NOT_FOUND); w.u32(0);
        });
        return;
      }
      if (fault === 'busy' && seen === 1) {
        emit(MSG.ACK, seq, (w) => {
          w.u32(0); w.u32(0); w.u16(seq); w.u8(MSG.QUERY_API_DESC); w.u8(STATUS.BUSY); w.u32(0);
        });
        return;
      }
      emit(MSG.API_DESC_PAGE, seq, (w) => {
        w.u32(token);
        w.u32(offset);
        w.u32(payload.length);
        w.u32(crc32(payload) ^ Number(fault === 'crc'));
        w.bytes(payload.subarray(offset, offset + 35));
      });
    }),
  }, () => {});

  await client.hello();
  fault = 'busy';
  const reassembled = await client.queryApiDesc('demo_ext', 500);
  assert.deepEqual(reassembled, payload);

  await assert.rejects(client.queryApiDesc('missing_ext', 300), /rejected/);
  fault = 'crc';
  await assert.rejects(client.queryApiDesc('demo_ext', 300), /checksum/);

  const badPage = encodeFrame(MSG.API_DESC_PAGE, 9, (w) => {
    w.u32(1); w.u32(0); w.u32(MAX_API_DESC_BYTES + 1); w.u32(0); w.bytes(Uint8Array.of(1));
  });
  assert.equal(decodeDeviceFrame(badPage), null);
  await client.close();
});
