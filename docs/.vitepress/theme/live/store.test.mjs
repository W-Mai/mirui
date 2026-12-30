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
        queryLayout() {},
      };
      sessions.push(session);
      return session;
    },
  };
  const store = createLiveLinkStore([provider], { autoConnect: false });
  const submit = (id, opts) => store.pushMirx(new Uint8Array([id]), { checkDevice, force: true, ...opts });
  return { store, sessions, submit };
}

test('pointer and X-Ray use the full preview before a root is measured', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [s] = sessions;
  s.emit({ ...handshake, w: 128, h: 96 });
  const events = [];
  s.sendPointer = (...args) => events.push(args);
  let overlay;
  s.setXray = (value) => { overlay = value; };

  const canvas = {
    clientWidth: 256, clientHeight: 192, style: {},
    getBoundingClientRect: () => ({ left: 20, top: 10, width: 512, height: 384 }),
  };
  store.sendPointer('down', 52, 58, canvas);
  assert.deepEqual(events, [['down', 8, 12]]);
  const root = { depth: 2, x: 0, y: 0, w: 256, h: 192 };
  store.sendPointer('move', 276, 202, canvas, [root]);
  assert.deepEqual(events.at(-1), ['move', 64, 48]);

  const selected = { depth: 3, x: 16, y: 24, w: 160, h: 32 };
  store.syncXray({ enabled: true, selected, canvasW: 256, canvasH: 192 });
  assert.deepEqual(overlay.selected, { x: 8, y: 12, w: 80, h: 16 });
  store.syncXray({ enabled: true, selected });
  assert.deepEqual(overlay.selected, { x: 16, y: 24, w: 160, h: 32 });
});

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
        client.feedBytes(encodeCobsCrc16(encodeFrame(MSG.ACK, frame[1] | frame[2] << 8, (w) => {
          w.bytes(frame.subarray(3, 11));
          w.u16(frame[1] | frame[2] << 8);
          w.u8(msg);
          w.u8(0);
          w.u32(0);
        })));
        allow = false;
      }
    }),
  }, () => {});
  client.welcome = { session: 1, max_module_bytes: 2048 };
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

function previewDrawing(...initial) {
  let revision = 1, features = initial;
  return {
    draw(...next) {
      revision++;
      features = next;
    },
    drawingSince(known) {
      if (known !== revision) return JSON.stringify({ revision, features });
    },
  };
}

test('drawing checks follow actual submissions, not module imports, across previews and devices', async () => {
  const { store, sessions, submit } = fixture();
  const { draw, drawingSince } = previewDrawing('Paint');
  let checks = 0;
  const check = (bytes, manifest, limit) => {
    checks++;
    return JSON.stringify({ status: 'ready', issues: [], bytes: bytes.length, limit,
      drawing: { Paint: true, Warp: manifest[0] === 2, Other: null } });
  };
  await store.connect();
  const [device] = sessions;
  device.emit(handshake);
  device.queries[0].resolve(Uint8Array.of(1));
  submit(1, { checkDevice: check, drawingSince });
  await wait(80);
  assert.equal(device.transfers.length, 1);
  device.emit({ type: 'module_status', ok: true });
  const before = checks;
  for (let i=0; i<50; i++) store.updateDrawing();
  assert.equal(checks, before);

  draw('Paint', 'Warp');
  store.selectPreview(1);
  assert.equal(store.preflight.value.status, 'blocked');
  assert.deepEqual(store.preflight.value.issues, [{ kind: 'drawing', feature: 'Warp', available: false }]);
  assert.deepEqual(device.selections, []);
  store.tryUnverified();
  await wait(25);
  assert.equal(device.transfers.length, 1);
  draw('Paint');
  store.selectPreview(0);
  assert.deepEqual(device.selections, [0]);
  draw('Paint', 'Other');
  store.updateDrawing();
  assert.equal(store.preflight.value.issues[0].available, null);
  draw('Warp');
  store.updateDrawing();
  assert.equal(store.preflight.value.status, 'blocked');

  device.emit(handshake);
  device.queries[1].resolve(Uint8Array.of(2));
  await wait(85);
  assert.equal(store.preflight.value.status, 'ready');
  assert.equal(device.transfers.length, 2);
  store.disconnect();
});

test('a newly observed incompatibility cancels pending transmission without compiling again', async () => {
  const {store, sessions, submit} = fixture();
  await store.connect();
  const [device] = sessions;
  device.emit(handshake);
  device.queries[0].resolve(Uint8Array.of(1));
  await wait(0);
  const { draw, drawingSince } = previewDrawing();
  const check = (bytes, _, limit) => JSON.stringify({
    status: 'ready', issues: [], bytes: bytes.length, limit, drawing: {Depth: false},
  });
  submit(1, { drawingSince, checkDevice: check });
  draw('Depth');
  await wait(50);
  assert.equal(device.transfers.length, 0);
  assert.equal(store.preflight.value.status, 'blocked');
  draw();
  store.selectPreview(2);
  await wait(80);
  assert.equal(device.transfers.length, 1);
  assert.equal(device.transfers[0].opts.previewIdx, 2);
  store.disconnect();
});

test('submitting the same snapshot twice cannot consume a drawing requirement', async () => {
  const { store, sessions, submit } = fixture();
  await store.connect();
  const [device] = sessions;
  device.emit(handshake);
  device.queries[0].resolve(Uint8Array.of(1));
  await wait(0);
  const { drawingSince } = previewDrawing('Layers');
  const checkDevice = (bytes, _, limit) => JSON.stringify({
    status: 'ready', issues: [], bytes: bytes.length, limit, drawing: { Layers: false },
  });
  submit(1, { drawingSince, checkDevice });
  submit(1, { drawingSince, checkDevice });
  await wait(80);
  assert.equal(store.preflight.value.status, 'blocked');
  assert.equal(device.transfers.length, 0);
  for (const empty of [undefined, '{}', '{"revision":1,"features":[null]}']) {
    submit(1, { drawingSince: () => empty, checkDevice });
    assert.equal(store.preflight.value.status, 'unknown');
  }
  await wait(40);
  assert.equal(device.transfers.length, 0);
  store.disconnect();
});

test('device drawing errors survive load and layout updates until recovery or a new device', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  const failure = { type: 'render_status', error: 'device diagnostic' };
  s.emit(failure);
  s.emit({ type: 'module_status', ok: true });
  s.emit({ type: 'layout_error' });
  assert.equal(store.renderError.value, failure.error);
  assert.ok(store.error.value);
  s.emit({ type: 'render_status', error: null });
  assert.equal(store.renderError.value, '');
  assert.ok(store.error.value);
  s.emit(failure);
  s.emit(handshake);
  assert.equal(store.renderError.value, '');
  s.emit(failure);
  await store.disconnect();
  s.emit(failure);
  assert.equal(store.renderError.value, '');
});

test('device logs follow the active session independently of module sync and drawing errors', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [first] = sessions;
  const info = { type: 'log', level: 3, msg: '<b>device</b>' };
  first.emit(info);
  assert.deepEqual(store.logs.value, []);
  first.emit(handshake);
  store.syncEnabled.value = false;
  first.emit({ type: 'render_status', error: 'draw' });
  first.emit(info);
  assert.equal(store.logs.value[0].msg, info.msg);
  first.emit({ type: 'log', level: 1, msg: '温度过高' });
  assert.equal(store.logs.value[1].level, 1);
  assert.equal(store.renderError.value, 'draw');
  first.emit({ type: 'log', level: 2, msg: {} });
  first.emit({ type: 'log', level: -1, msg: 'bad' });
  assert.equal(store.logs.value.length, 2);
  store.clearLogs();
  assert.deepEqual(store.logs.value, []);
  assert.equal(store.renderError.value, 'draw');
  for (let i = 0; i < 230; i++) first.emit({ ...info, msg: String(i) });
  assert.equal(store.logs.value.length, 200);
  assert.equal(store.logs.value[0].msg, '30');
  assert.equal(store.logs.value.at(-1).msg, '229');
  first.emit(handshake);
  assert.deepEqual(store.logs.value, []);
  first.emit(info);
  await store.selectTransport('mock');
  const second = sessions[1];
  first.emit(info);
  second.emit(info);
  assert.deepEqual(store.logs.value, []);
  second.emit(handshake);
  second.emit(info);
  first.emit(info);
  assert.equal(store.logs.value.length, 1);
  await store.disconnect();
  second.emit(info);
  assert.deepEqual(store.logs.value, []);
});

test('only the current Welcome names the device, even after switching or reconnecting', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [a] = sessions;
  assert.equal(store.deviceName.value, '');
  a.emit({ ...handshake, device_name: ' 跑表 01 ' });
  assert.equal(store.deviceName.value, '跑表 01');
  await store.selectTransport('mock');
  assert.equal(store.deviceName.value, '');
  a.emit({ ...handshake, device_name: 'Late' });
  assert.equal(store.deviceName.value, '');
  const b = sessions[1];
  b.emit({ ...handshake, device_name: 'Workshop' });
  assert.equal(store.deviceName.value, 'Workshop');
  b.emit(handshake);
  assert.equal(store.deviceName.value, '');
  b.emit({ ...handshake, device_name: 'Another' });
  await store.disconnect();
  assert.equal(store.deviceName.value, '');
});

test('a write error ends the capability check and a new handshake can recover', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  s.emit({ type: 'transport_error', error: 'write failed' });
  assert.equal(store.error.value, 'write failed');
  assert.notEqual(store.preflight.value.status, 'connecting');
  s.emit(handshake);
  assert.equal(store.error.value, '');
  assert.equal(store.preflight.value.status, 'querying');
  await store.disconnect();
});

test('switching preview during activation selects the last requested entry after the receipt', async () => {
  const { store, sessions, submit } = fixture();
  await store.connect();
  const [s] = sessions;
  s.emit(handshake);
  s.queries[0].resolve(Uint8Array.of(1));
  submit(1, { token: 'preset:pace' });
  await wait(30);
  const first = s.transfers[0].opts;
  assert.equal(first.token, 'preset:pace');
  store.selectPreview(1);
  store.selectPreview(2);
  assert.deepEqual(s.selections, []);
  s.emit({ type: 'module_status', ok: true, preview_idx: 0 });
  assert.deepEqual(s.selections, [2]);
  s.emit({ type: 'preview_status', ok: false, msg: 'Preview 2 failed' });
  assert.equal(store.error.value, 'Preview 2 failed');
  s.emit({ type: 'preview_status', ok: true, preview_idx: 1 });
  assert.equal(store.error.value, '');
  submit(1, { token: 'project:training' });
  assert.equal(first.valid(), false);
  await wait(30);
  assert.equal(s.transfers[1].opts.token, 'project:training');
  s.emit({ type: 'module_status', ok: true, preview_idx: 0 });
  assert.deepEqual(s.selections, [2]);
  await store.disconnect();
});

test('Welcome populates deviceDisplay and deviceShell and clears them on disconnect', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [s] = sessions;
  assert.equal(store.protocolVersion.value, 0);
  assert.equal(store.deviceDisplay.value, null);
  assert.equal(store.deviceShell.value, null);
  const shell = {
    kind: 5,
    bezel_insets: [14, 14, 14, 14],
    housing_radius: 48,
    ring_width: 6,
    housing_rgba: [232, 228, 216, 255],
    accent_rgba: [48, 52, 60, 255],
    fittings: 3,
  };
  s.emit({
    ...handshake,
    w: 240,
    h: 240,
    scale_q8: 512,
    color_format: 3,
    safe_insets: [10, 8, 12, 6],
    screen_radius: 36,
    screen_insets: [1, 2, 3, 4],
    shell,
    device_name: 'HiDPI Square DevKit',
  });
  assert.equal(store.protocolVersion.value, PROTOCOL_VERSION);
  assert.deepEqual(store.deviceDisplay.value, {
    w: 240,
    h: 240,
    scaleQ8: 512,
    scale: 2,
    physicalW: 480,
    physicalH: 480,
    colorFormat: 3,
    colorFormatLabel: 'RGB565',
    rotation: 0,
    safeInsets: [10, 8, 12, 6],
    screenRadius: 36,
    screenInsets: [1, 2, 3, 4],
  });
  assert.deepEqual(store.deviceShell.value, shell);

  // Live DisplayChanged updates viewport, rotation, and rotated safe insets mid-session.
  s.emit({
    type: 'display_changed',
    w: 240,
    h: 320,
    scale_q8: 512,
    color_format: 3,
    rotation: 1,
    safe_insets: [8, 12, 6, 10],
    screen_radius: 36,
    screen_insets: [2, 3, 4, 1],
  });
  assert.deepEqual(store.viewport.value, { w: 240, h: 320 });
  assert.equal(store.deviceDisplay.value.rotation, 1);
  assert.deepEqual(store.deviceDisplay.value.safeInsets, [8, 12, 6, 10]);

  await store.disconnect();
  assert.equal(store.protocolVersion.value, 0);
  assert.equal(store.deviceDisplay.value, null);
  assert.equal(store.deviceShell.value, null);
});

test('module_status and preview_status ok query live device models automatically', async () => {
  const { store, sessions } = fixture();
  await store.connect();
  const [s] = sessions;
  let modelQueries = 0;
  s.queryModels = () => { modelQueries += 1; };
  s.emit(handshake);
  s.emit({ type: 'module_status', ok: false, msg: 'trap' });
  assert.equal(modelQueries, 0);
  s.emit({ type: 'module_status', ok: true, preview_idx: 0 });
  assert.equal(modelQueries, 1);
  s.emit({ type: 'preview_status', ok: true, preview_idx: 1 });
  assert.equal(modelQueries, 2);
  await store.disconnect();
});
