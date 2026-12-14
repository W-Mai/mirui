import assert from 'node:assert/strict';
import test from 'node:test';
import { setTimeout as wait } from 'node:timers/promises';
import { LiveWireClient } from './client.js';
import { CobsStreamDecoder, encodeCobsCrc16 } from './cobs.js';
import { createLiveLinkStore } from './store.js';
import { NATIVE_MANIFEST, PROTOCOL_VERSION, MSG, encodeFrame } from './wire.js';

const handshake = { type: 'welcome', proto_version: PROTOCOL_VERSION, caps: NATIVE_MANIFEST, max_module_bytes: 3 };
const connected = { type: 'serial_status', connected: true };
const closed = { ...connected, connected: false };

function checkDevice(bytes, manifest, limit) {
  const status = bytes[0] === manifest[0] ? 'ready' : 'blocked';
  return JSON.stringify({ bytes: bytes.length, limit, status, issues: status === 'ready' ? [] : [{local_id: 1854}] });
}

function fixture() {
  const sessions = [];
  const provider = {
    id: 'mock',
    isSupported: () => true,
    create(emit) {
      const session = {
        emit,
        queries: [],
        transfers: [],
        selections: [],
        connect: () => emit(connected),
        disconnect: () => emit(closed),
        queryCaps: () => new Promise((resolve, reject) => session.queries.push({ resolve, reject })),
        uploadMirx(bytes, opts) {
          if (opts.beforeBegin()) session.transfers.push({ bytes, opts });
        },
        selectPreview: (i) => session.selections.push(i),
      };
      sessions.push(session);
      return session;
    },
  };
  const store = createLiveLinkStore([provider], { autoConnect: false });
  const submit = (id, opts) => store.pushMirx(new Uint8Array([id]), { checkDevice, force: true, ...opts });
  return { store, sessions, submit };
}

test('opening the port, waiting, an unsupported device and retrying never bypass preflight', async () => {
  const { store, sessions, submit } = fixture();
  submit(1);
  await store.connect();
  const [s] = sessions;
  assert.equal(store.preflight.value.status, 'connecting');
  s.emit(handshake);
  await wait(80);
  assert.equal(s.transfers.length, 0);
  s.queries[0].reject(new Error('CRC'));
  await wait(0);
  assert.equal(store.preflight.value.status, 'unknown');
  store.tryUnverified();
  const retry = store.recheck();
  s.queries[1].resolve(Uint8Array.of(2));
  await retry;
  assert.equal(store.preflight.value.status, 'blocked');
  store.selectPreview(1);
  await wait(80);
  assert.deepEqual(s.selections, []);
  assert.equal(s.transfers.length, 0);
  s.emit({ ...handshake, caps: 0 });
  assert.equal(store.preflight.value.status, 'unsupported');
  await wait(80);
  assert.equal(s.transfers.length, 0);
  store.tryUnverified();
  await wait(25);
  assert.equal(s.transfers.length, 1);
  assert.equal(s.transfers[0].opts.previewIdx, 1);
  store.pushMirx(new Uint8Array(4), { force: true, checkDevice });
  store.tryUnverified();
  assert.equal(store.preflight.value.status, 'too_large');
  await wait(25);
  assert.equal(s.transfers.length, 1);
  await store.disconnect();
});

test('changing transport drops old replies and reuses the same package without another edit', async () => {
  const { store, sessions, submit } = fixture();
  await store.connect();
  const [a] = sessions;
  a.emit(handshake);
  submit(1);
  await store.selectTransport('mock');
  const b = sessions[1];
  b.emit(handshake);
  b.queries[0].resolve(Uint8Array.of(2));
  a.queries[0].resolve(Uint8Array.of(1));
  a.emit(closed);
  a.emit(handshake);
  await wait(35);
  assert.equal(store.preflight.value.status, 'blocked');
  assert.equal(b.transfers.length, 0);
  b.emit(closed);
  b.emit(connected);
  b.emit(handshake);
  b.queries[1].resolve(Uint8Array.of(1));
  await wait(35);
  assert.equal(store.preflight.value.status, 'ready');
  assert.equal(a.transfers.length, 0);
  assert.equal(b.transfers.length, 1);
  const { opts } = b.transfers[0];
  assert.equal(opts.beforeBegin(), true);
  store.invalidateMirx();
  assert.equal(opts.beforeBegin(), false);
  store.resumeMirx();
  assert.equal(store.preflight.value.status, 'pending');
  await wait(75);
  assert.equal(b.transfers.length, 1);
});

test('debounced edits, paused sync and failed rechecks do not release stale bytes', async () => {
  const { store, sessions, submit } = fixture();
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  s.queries[0].resolve(Uint8Array.of(1));
  await wait(0);
  submit(1);
  submit(2);
  await wait(30);
  assert.equal(s.transfers.length, 0);
  submit(1);
  store.syncEnabled.value = false;
  await wait(30);
  assert.equal(s.transfers.length, 0);
  store.syncEnabled.value = true;
  submit(1, { checkDevice: () => '{bad' });
  assert.equal(store.preflight.value.status, 'unknown');
  submit(1);
  store.selectPreview(3);
  await wait(35);
  assert.equal(s.transfers[0].opts.previewIdx, 3);
  const gate = s.transfers[0].opts;
  const p = store.recheck();
  assert.equal(gate.valid(), false);
  s.queries[1].reject(new Error('timeout'));
  await p;
  assert.equal(store.preflight.value.status, 'unknown');
  assert.equal(s.transfers.length, 1);
});

test('the write queue checks the current session before ModuleBegin and every chunk', async () => {
  const decoder = new CobsStreamDecoder(256);
  const sent = [];
  let allow = true;
  const client = new LiveWireClient({
    close: async () => {},
    writeBytes: async (bytes) => decoder.feed(bytes, frame => {
      const msg = frame[0];
      sent.push(msg);
      if (msg === MSG.MODULE_BEGIN) {
        client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.ACK, 0, (w) => {
          w.u16(frame[1] | frame[2] << 8);
          w.u8(msg);
          w.u8(0);
          w.u32(0);
        })));
        allow = false;
      }
    }),
  }, () => {});
  const opts = { valid: () => allow };
  const blocked = client.uploadModule(Uint8Array.of(1), { ...opts, beforeBegin: () => false });
  const first = client.uploadModule(Uint8Array.of(2), opts);
  const queued = client.uploadModule(Uint8Array.of(3), opts);
  assert.deepEqual(await Promise.all([blocked, first, queued]), [null, null, null]);
  assert.deepEqual(sent, [MSG.MODULE_BEGIN, MSG.MODULE_ABORT]);
  await client.close();
});

test('a missing layout preserves device preflight and clears its own warning on a fresh snapshot', async () => {
  const { store, sessions, submit } = fixture();
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  submit(1);
  s.queries[0].resolve(Uint8Array.of(2));
  await wait(0);
  const frame = { type: 'layout_snapshot', w: 128, h: 128, nodes: [{ entity_id: 1 }] };
  s.emit(frame);
  assert.equal(store.deviceLayout.value.nodes.length, 1);
  s.emit({ type: 'layout_error' });
  assert.match(store.error.value, /layout/i);
  assert.equal(store.preflight.value.status, 'blocked');
  s.emit(frame);
  assert.equal(store.error.value, '');
  s.emit({ type: 'module_status', ok: false, msg: 'unavailable' });
  s.emit({ type: 'layout_error' });
  s.emit(frame);
  assert.equal(store.error.value, 'unavailable');
  s.emit(closed);
  assert.deepEqual(store.deviceLayout.value.nodes, []);
  assert.equal(s.transfers.length, 0);
  await store.disconnect();
});

test('an uncertain projection requires a single explicit attempt bound to this device and build', async () => {
  const { store, sessions, submit } = fixture();
  const issues = [{ kind: 'projection', namespace: 'mirui', import: 2, local_id: 10 }];
  const check = (bytes, manifest, limit) => JSON.stringify({
    bytes: bytes.length, limit, projective: manifest[0] === 2, status: manifest[0] === 2 ? 'ready' : 'review',
    issues: manifest[0] === 2 ? [] : issues,
  });
  submit(1, { checkDevice: check });
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  s.queries[0].resolve(Uint8Array.of(1));
  await wait(80);
  assert.equal(store.preflight.value.status, 'review');
  assert.equal(s.transfers.length, 0);
  store.tryUnverified();
  await wait(30);
  assert.equal(s.transfers.length, 1);
  const { opts } = s.transfers[0];
  submit(2, { checkDevice: check });
  assert.equal(opts.beforeBegin(), false);
  await wait(80);
  assert.equal(s.transfers.length, 1);
  store.tryUnverified();
  s.emit(handshake);
  s.queries[1].resolve(Uint8Array.of(2));
  await wait(85);
  assert.equal(store.preflight.value.status, 'ready');
  assert.equal(s.transfers.length, 2);
  assert.equal(s.transfers[1].bytes[0], 2);
  store.disconnect();
});

test('a projection review cannot waive a missing call or override a failed size check', async () => {
  const { store, sessions, submit } = fixture();
  const check = (bytes, _manifest, limit) => JSON.stringify({
    bytes: bytes.length, limit, status: 'review', projective: false,
    issues: [{kind: 'projection'}, {kind: 'call'}],
  });
  submit(1, { checkDevice: check });
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  s.queries[0].resolve(Uint8Array.of(1));
  await wait(20);
  assert.equal(store.preflight.value.status, 'unknown');
  store.tryUnverified();
  await wait(25);
  assert.equal(s.transfers.length, 0);
  store.disconnect();
});
