import assert from 'node:assert/strict';
import test from 'node:test';
import { deviceDiagnostics, deviceSummary, diagnosticTone, editorOffset } from './diagnostics.js';

const site = {
  file: 'panel.rs', line: 7, col: 5, end_line: 7, end_col: 11,
  import: 4, local_id: 1854, namespace: 'mirui',
};
const call = { kind: 'call', import: 4, local_id: 1854, namespace: 'mirui' };
const blocked = { status: 'blocked', issues: [call] };

test('one import can point to many ranges and a range can require several calls', () => {
  const second = { ...site, file: 'other.rs', line: 3, end_line: 4 };
  const sites = [site, second, site, { ...site, import: 5, local_id: 19 }];
  const issues = [call, { ...call, kind: 'component', import: 5, local_id: 19 }];
  const list = deviceDiagnostics(sites, { ...blocked, issues }, false);
  assert.equal(list.length, 2);
  assert.equal(list[0].message, 'Missing native call mirui#1854\nComponent query unavailable for mirui#19');
  assert.equal(list[1].message, 'Missing native call mirui#1854');
  assert.equal(list[1].file, 'other.rs');
  assert.equal(list[1].end_line, 4);
});

test('namespace failures map only to matching sources', () => {
  const deps = { ...blocked, issues: [{ namespace: 'mirui', kind: 'version', version: 2, available: 1 }] };
  const list = deviceDiagnostics([site, { ...site, namespace: 'ext', col: 2 }], deps, true);
  assert.equal(list.length, 1);
  assert.match(list[0].message, /mirui.*v2.*v1/);
});

test('a size error, edited source, unknown site or changed target leaves no obsolete markers', () => {
  for (const status of ['too_large', 'pending', 'ready', 'querying', 'offline', 'invalid_module']) {
    assert.deepEqual(deviceDiagnostics([site], { ...blocked, status }, false), []);
  }
  assert.deepEqual(deviceDiagnostics([
    { ...site, namespace: 'other' }, { ...site, import: 99 }, { ...site, local_id: 42 },
    { ...site, col: 0 }, { ...site, end_line: 6 }, { ...site, end_col: site.col },
  ], blocked, true), []);
  assert.deepEqual(deviceDiagnostics([], blocked, true), []);
});

test('source columns count scalars while editor positions count UTF-16 units', () => {
  const line = '中文🦀e\u0301 border';
  assert.equal(line.slice(editorOffset(line, 7), editorOffset(line, 13)), 'border');
  assert.equal(editorOffset(line, 0), 0);
  assert.equal(editorOffset(line, 300), line.length);
});

test('projection review warns only at unambiguous writes and distinguishes an unknown renderer', () => {
  const issue = { kind: 'projection', namespace: 'mirui', import: 4, local_id: 1854, mixed: false };
  const report = { status: 'review', issues: [issue], projective: false };
  const list = deviceDiagnostics([site, { ...site, line: 5, import: 7 }], report, true);
  assert.equal(list.length, 1);
  assert.equal(list[0].severity, 'warning');
  assert.match(list[0].message, /仿射/);
  assert.match(deviceSummary(report, false), /affine/i);
  report.projective = null;
  assert.match(deviceSummary(report, true), /未报告/);
  assert.match(deviceDiagnostics([site], report, false)[0].message, /not report/i);
  issue.mixed = true;
  assert.deepEqual(deviceDiagnostics([site], report, true), []);
  assert.match(deviceSummary(report, true), /投影/);
});

test('file and status indicators reserve red for actual errors', () => {
  assert.equal(diagnosticTone(undefined, 'rs'), 'rs');
  assert.equal(diagnosticTone([]), '');
  assert.equal(diagnosticTone([{ severity: 'warning' }]), 'warn');
  assert.equal(diagnosticTone([{ severity: 'warning' }, { severity: 'error' }]), 'err');
  assert.equal(diagnosticTone([{ code: 'UNKNOWN' }]), 'err');
});
