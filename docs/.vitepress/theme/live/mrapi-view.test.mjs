import assert from 'node:assert/strict';
import test from 'node:test';

import {
  buildMrapiDocModel,
  filterMrapiDoc,
  parseSignatureParts,
  renderMrapiRustStub,
} from './mrapi-view.js';

const SAMPLE_SINGLETON_EXT = {
  valid: true,
  namespace: 'sensor_hub',
  version: 2,
  fingerprint: '0x1234abcd5678ef01',
  bytes: 4096,
  callable_count: 18,
  models: [
    {
      name: 'HubAudio',
      singleton: false,
      fields: 2,
      methods: 2,
      field_list: [
        { name: 'volume', ty: 'u8', observed: true, owned_child: false },
        { name: 'muted', ty: 'bool', observed: true, owned_child: false },
      ],
      method_list: [
        { name: 'set_volume', signature: 'fn set_volume(&mut self, level: u8)', mutates: true },
        { name: 'is_loud', signature: 'fn is_loud(&self) -> bool', mutates: false },
      ],
    },
    {
      name: 'SensorHub',
      singleton: true,
      fields: 1,
      methods: 0,
      field_list: [
        { name: 'audio', ty: 'HubAudio', observed: false, owned_child: true },
      ],
      method_list: [],
    },
  ],
  types: [
    { name: 'ButtonPress', kind: 'struct', fields: [{ name: 'clicks', ty: 'u32' }] },
    { name: 'AlertLevel', kind: 'enum', variants: ['Low', 'High'] },
  ],
  widget_list: [],
  event_list: [
    { name: 'ButtonPress', payload: 'ButtonPress', emittable: false },
  ],
  composes: [],
  function_list: [
    { path: 'dsp', name: 'gain_db', signature: 'fn gain_db(pct: u8) -> i16' },
  ],
  consts: [
    { path: 'dsp', name: 'MAX_GAIN', ty: 'u8' },
  ],
};

test('parseSignatureParts strips receiver, handles nested parens, and preserves return type', () => {
  const p1 = parseSignatureParts('fn set_volume(&mut self, level: u8, ramp: bool) -> bool');
  assert.equal(p1.name, 'set_volume');
  assert.equal(p1.receiver, '&mut self');
  assert.equal(p1.paramsText, 'level: u8, ramp: bool');
  assert.deepEqual(p1.paramNames, ['level', 'ramp']);
  assert.equal(p1.ret, 'bool');
  assert.equal(p1.compactDecl, 'fn set_volume(level: u8, ramp: bool) -> bool');

  const p2 = parseSignatureParts('fn click(&mut self)');
  assert.equal(p2.compactDecl, 'fn click()');
  assert.deepEqual(p2.paramNames, []);

  const p3 = parseSignatureParts('fn set_pos(&mut self, pt: (i32, i32), cb: fn(u8) -> bool) -> Option<(i32, i32)>');
  assert.equal(p3.receiver, '&mut self');
  assert.deepEqual(p3.paramNames, ['pt', 'cb']);
  assert.equal(p3.ret, 'Option<(i32, i32)>');
  assert.equal(p3.compactDecl, 'fn set_pos(pt: (i32, i32), cb: fn(u8) -> bool) -> Option<(i32, i32)>');
});

test('buildMrapiDocModel orders singleton root first, derives owned child paths, and inlines event payloads', () => {
  const doc = buildMrapiDocModel(SAMPLE_SINGLETON_EXT, { zh: true });

  // Singleton root comes first, followed by its owned child with derived access path.
  assert.equal(doc.models[0].name, 'SensorHub');
  assert.equal(doc.models[0].singleton, true);
  assert.equal(doc.models[0].ownedChildren[0].accessPath, 'sensor_hub.audio');

  assert.equal(doc.models[1].name, 'HubAudio');
  assert.equal(doc.models[1].isOwnedChild, true);
  assert.equal(doc.models[1].accessPath, 'sensor_hub.audio');
  assert.equal(doc.models[1].stateFields[0].getterExpr, 'sensor_hub.audio.volume()');
  assert.equal(doc.models[1].methods[0].copySnippet, 'sensor_hub.audio.set_volume(level)');

  // Event-only payload struct is inlined into Events and deduplicated out of Types.
  assert.equal(doc.events[0].payloadFields.length, 1);
  assert.equal(doc.events[0].payloadFields[0].name, 'clicks');
  assert.deepEqual(doc.types.map((t) => t.name), ['AlertLevel']);

  // Free function gets properly formatted path prefix (`fn dsp::gain_db(...)`).
  assert.equal(doc.functions[0].signature, 'fn dsp::gain_db(pct: u8) -> i16');

  // Quick-start derives real singleton import and getter/method examples.
  assert.match(doc.quickStartCode, /use sensor_hub::\{SensorHub, ButtonPress\};/);
  assert.match(doc.quickStartCode, /sensor_hub: model!\(SensorHub\)/);
  assert.match(doc.quickStartCode, /sensor_hub\.audio\.volume\(\)/);
});

test('filterMrapiDoc narrows fields, methods, events, and categories cleanly', () => {
  const doc = buildMrapiDocModel(SAMPLE_SINGLETON_EXT);

  const byVol = filterMrapiDoc(doc, 'vol', 'all');
  assert.equal(byVol.models.length, 1);
  assert.equal(byVol.models[0].name, 'HubAudio');
  assert.deepEqual(byVol.models[0].stateFields.map((f) => f.name), ['volume']);
  assert.deepEqual(byVol.models[0].methods.map((m) => m.name), ['set_volume']);
  assert.equal(byVol.events.length, 0);

  const byEventsOnly = filterMrapiDoc(doc, '', 'events');
  assert.equal(byEventsOnly.models.length, 0);
  assert.equal(byEventsOnly.events.length, 1);
  assert.equal(byEventsOnly.types.length, 0);
});

test('renderMrapiRustStub outputs idiomatic Rust declarations with singleton-first ordering', () => {
  const stub = renderMrapiRustStub(SAMPLE_SINGLETON_EXT, { path: 'extensions/sensor_hub.mrapi' });
  assert.ok(!stub.includes('──'), 'must use idiomatic Rust comments without box-drawing dividers');
  assert.match(stub, /^\/\/! sensor_hub v2 \| 18 callables/);
  assert.match(stub, /#\[model\(host_singleton\)\]\npub struct SensorHub \{/);
  assert.match(stub, /pub audio: model!\(owned HubAudio\),/);
  assert.match(stub, /\/\/\/ Accessed via `sensor_hub\.audio`\./);
  assert.match(stub, /pub fn set_volume\(&mut self, level: u8\);/);
  assert.match(stub, /pub enum AlertLevel \{\n    Low,\n    High,\n\}/);
  assert.match(stub, /pub const dsp::MAX_GAIN: u8;/);
  assert.match(stub, /pub fn dsp::gain_db\(pct: u8\) -> i16;/);
  // Singleton must appear before its child in the stub.
  assert.ok(stub.indexOf('pub struct SensorHub') < stub.indexOf('pub struct HubAudio'));
});
