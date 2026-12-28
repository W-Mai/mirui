// Keep module compatibility separate from transport connectivity. Only a
// matching Welcome and an intact manifest can enable automatic installation.
import { shallowRef } from 'vue';
import { MAX_MANIFEST_BYTES, NATIVE_MANIFEST, PROTOCOL_VERSION } from './wire.js';

export function createModuleSync(getSession, enabled, onManifest = null) {
  const result = shallowRef({ status: 'offline' });
  let connection = null;
  let artifact = null;
  let timer = null;
  let ticket = 0;
  let sent = null;
  let loaded = null;

  function cancel() {
    clearTimeout(timer);
    ticket++;
  }

  function reset(connected = false) {
    cancel();
    sent = loaded = null;
    connection = null;
    onManifest?.(null);
    result.value = { status: connected ? 'connecting' : 'offline' };
  }

  function readDrawing() {
    if (!artifact.drawingSince) return false;
    const change = artifact.drawingSince(artifact.revision);
    if (change == null && artifact.revision) return false;
    const { revision, features } = JSON.parse(change);
    if (!Number.isSafeInteger(revision) || revision <= 0 || !Array.isArray(features)
      || !features.every(name => typeof name === 'string' && name.length > 0)) {
      throw new Error('Invalid drawing report');
    }
    artifact.revision = revision;
    artifact.features = features;
    return true;
  }

  function compareDrawing(report) {
    if (report.status !== 'ready' || !artifact.drawingSince) return report;
    if (!report.drawing || typeof report.drawing !== 'object' || Array.isArray(report.drawing)) {
      throw new Error('Invalid drawing capabilities');
    }
    const issues = [];
    for (const feature of artifact.features) {
      if (!Object.hasOwn(report.drawing, feature)) continue;
      const available = report.drawing[feature];
      if (available !== true) issues.push({ kind: 'drawing', feature, available });
    }
    return issues.length ? { ...report, status: 'blocked', issues } : report;
  }

  function evaluate(changesOnly = false) {
    if (!connection) return result.value;
    const { status, limit, manifest, error } = connection;
    if (!artifact) return { status: status === 'verified' ? 'pending' : status, limit, error };
    const { bytes, check } = artifact;
    if (bytes.length > limit) return { status: 'too_large', limit, bytes: bytes.length };
    if (status !== 'verified') return { status, limit, error, bytes: bytes.length };
    try {
      if (changesOnly && !readDrawing()) return result.value;
      const report = JSON.parse(check(bytes, manifest, limit));
      if (report.bytes !== bytes.length || report.limit !== limit || !Array.isArray(report.issues)
        || (report.status === 'ready' && report.issues.length)) {
        throw new Error('Invalid preflight result');
      }
      if (!changesOnly) readDrawing();
      return compareDrawing(report);
    } catch (err) {
      return { status: 'unknown', error: String(err?.message || err) };
    }
  }

  function schedule(manual = false) {
    cancel();
    result.value = evaluate();
    const current = artifact;
    const target = getSession();
    const device = connection;
    const expected = ticket;
    const allowed = (report) => report.status === 'ready'
      || (manual && report.status === 'unsupported' && report.bytes <= report.limit);
    const valid = () => expected === ticket && device === connection && current === artifact
      && target === getSession() && enabled() && allowed(result.value);
    if (!current || !target || !device || !valid()) return;
    const beforeBegin = () => {
      if (!valid()) return false;
      const report = evaluate();
      if (allowed(report)) return true;
      result.value = report;
      return false;
    };
    timer = setTimeout(() => {
      if (!valid()) return;
      sent = current;
      const { opts } = current;
      const transfer = target.uploadMirx(current.bytes, {
        ...opts, theme: opts.themeId, beforeBegin, valid, currentOptions: () => opts, session: device.session,
      });
      opts.force = false;
      transfer?.catch?.((err) => {
        if (valid()) result.value = { status: 'unknown', error: String(err?.message || err) };
      });
    }, current.opts.force || manual ? 10 : 60);
  }

  async function welcome(info) {
    reset(true);
    const limit = info.max_module_bytes;
    if (info.proto_version !== PROTOCOL_VERSION || !Number.isSafeInteger(limit) || limit < 0) {
      result.value = { status: 'unknown' };
      return;
    }
    const supported = Boolean(info.caps & NATIVE_MANIFEST);
    const target = getSession();
    const current = { info, limit, session: info.session, status: supported ? 'querying' : 'unsupported' };
    connection = current;
    result.value = evaluate();
    if (!supported) return;
    try {
      const bytes = await target.queryCaps();
      if (connection !== current || target !== getSession()) return;
      if (!(bytes instanceof Uint8Array) || !bytes.length || bytes.length > MAX_MANIFEST_BYTES) {
        throw new Error('Invalid native manifest');
      }
      current.manifest = bytes;
      current.status = 'verified';
      onManifest?.(bytes);
    } catch (err) {
      if (connection !== current || target !== getSession()) return;
      current.status = 'unknown';
      current.error = String(err?.message || err);
    }
    if (typeof document === 'undefined' || document.visibilityState === 'visible') schedule();
    else result.value = evaluate();
  }

  function invalidate() {
    cancel();
    artifact = null;
    sent = loaded = null;
    result.value = evaluate();
  }

  function submit(bytes, { token = 'playground', previewIdx = 0, dark = true, themeId = '', force = false, checkDevice, drawingSince } = {}) {
    invalidate();
    if (!bytes?.length) return;
    artifact = {
      bytes: new Uint8Array(bytes),
      check: checkDevice,
      revision: 0,
      features: [],
      drawingSince,
      opts: { token, previewIdx, dark: Boolean(dark), themeId: themeId || 'studio', force: Boolean(force) },
    };
    schedule();
  }

  function updateDrawing() {
    if (!artifact || connection?.status !== 'verified') return;
    const previous = result.value;
    if (previous.status !== 'ready' && previous.status !== 'blocked') return;
    const next = evaluate(true);
    if (previous === next) return;
    result.value = next;
    if (next.status !== 'ready') cancel();
    else if (previous.status === 'blocked' && loaded !== artifact) schedule();
  }

  function preview(index) {
    if (!artifact) return;
    artifact.opts.previewIdx = index;
    updateDrawing();
    const { status } = result.value;
    if (enabled() && loaded === artifact && connection && (status === 'ready' || status === 'unsupported')) {
      const current = artifact;
      const device = connection;
      getSession()?.selectPreview(index, () => current === artifact && device === connection
        && current.opts.previewIdx === index && enabled()
        && ['ready', 'unsupported'].includes(result.value.status));
    }
  }

  // The user may have changed tabs between ModuleCommit and its receipt.
  function installed(index) {
    loaded = sent;
    if (!loaded || loaded !== artifact || index == null || index === loaded.opts.previewIdx) return false;
    preview(loaded.opts.previewIdx);
    return true;
  }

  function theme(dark, themeId) {
    if (artifact) Object.assign(artifact.opts, { dark: Boolean(dark), themeId: themeId || 'studio' });
  }

  return {
    result, reset, welcome, invalidate, submit, preview, theme, updateDrawing,
    installed,
    retry: () => connection ? welcome(connection.info) : getSession()?.reconnect(),
    resume: () => schedule(),
    tryUnverified: () => {
      if (result.value.status === 'unsupported') schedule(true);
    },
  };
}
