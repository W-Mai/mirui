import test from 'node:test';
import assert from 'node:assert/strict';

import {
  buildTopLevelWire,
  clampBigIntStr,
  collectFieldFingerprints,
  compositeBadgeText,
  formatReadOnlyValue,
  numericStepSize,
  opKindForTag,
} from './model-value.js';

test('opKindForTag maps editable scalar and string/document tags cleanly', () => {
  assert.equal(opKindForTag('string'), 'string');
  assert.equal(opKindForTag('text_document'), 'string');
  assert.equal(opKindForTag('signed'), 'signed');
  assert.equal(opKindForTag('color'), 'color');
  assert.equal(opKindForTag('static_str'), null);
  assert.equal(opKindForTag('opaque'), null);
});

test('compositeBadgeText formats struct, tuple, and sequence counts', () => {
  assert.equal(compositeBadgeText('struct', 3), '{3}');
  assert.equal(compositeBadgeText('tuple', 2), '(2)');
  assert.equal(compositeBadgeText('vec', 5), '[5]');
  assert.equal(compositeBadgeText('array', 0), '[0]');
});

test('numericStepSize is deterministic without field-name heuristics', () => {
  assert.equal(numericStepSize('signed', false), 1);
  assert.equal(numericStepSize('signed', true), 10);
  assert.equal(numericStepSize('fixed', false), 0.25);
  assert.equal(numericStepSize('float', true), 2.5);
});

test('clampBigIntStr enforces 64-bit integer bounds and rejects empty/malformed text', () => {
  assert.equal(clampBigIntStr('999', -128, 127), '127');
  assert.equal(clampBigIntStr('-5', 0, 255), '0');
  assert.equal(clampBigIntStr('9223372036854775807', '-9223372036854775808', '9223372036854775807'), '9223372036854775807');
  assert.equal(clampBigIntStr('', 0, 100), null);
  assert.equal(clampBigIntStr('abc', 0, 100), null);
});

test('buildTopLevelWire mirrors top-level String, Color, Enum, and 32-bit scalars only', () => {
  assert.deepEqual(
    buildTopLevelWire({ depth: 0, slotOffset: 1, tag: 'string', value: {}, opKind: 'string', rawValue: 'Hello MirUI' }),
    { slotOffset: 1, raw: 'Hello MirUI', kind: 'string' },
  );
  assert.equal(
    buildTopLevelWire({ depth: 1, slotOffset: 1, tag: 'string', value: {}, opKind: 'string', rawValue: 'Nested' }),
    null,
  );
  assert.deepEqual(
    buildTopLevelWire({
      depth: 0,
      slotOffset: 2,
      tag: 'enum',
      value: { variants: [{ disc: 0, has_payload: false }] },
      opKind: 'enum_variant',
      rawValue: '1',
    }),
    { slotOffset: 2, raw: '#1', kind: 'enum' },
  );
  assert.equal(
    buildTopLevelWire({
      depth: 0,
      slotOffset: 2,
      tag: 'signed',
      value: { width: 'i64' },
      opKind: 'signed',
      rawValue: '42',
    }),
    null,
  );
});

test('formatReadOnlyValue and collectFieldFingerprints handle nested trees', () => {
  assert.equal(formatReadOnlyValue({ tag: 'static_str', value: 'hi' }), '"hi"');
  assert.equal(formatReadOnlyValue({ tag: 'unit' }), '()');
  const map = collectFieldFingerprints([
    {
      slot: 1,
      fields: [{ slot_offset: 0, value: { tag: 'signed', value: '7' } }],
      children: [
        {
          kind: 'model',
          node: {
            slot: 2,
            fields: [{ slot_offset: 0, value: { tag: 'string', value: 'Ada' } }],
            children: [],
          },
        },
      ],
    },
  ]);
  assert.equal(map.size, 2);
  assert.equal(map.get('2:0'), '{"tag":"string","value":"Ada"}');
});
