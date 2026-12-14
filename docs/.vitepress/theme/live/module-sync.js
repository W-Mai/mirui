// Keep module compatibility separate from transport connectivity. Only a
// matching Welcome and an intact manifest can enable automatic installation.
import { shallowRef } from 'vue';
import { MAX_MANIFEST_BYTES, NATIVE_MANIFEST, PROTOCOL_VERSION } from './wire.js';

export function createModuleSync(getSession, enabled) {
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
    result.value = { status: connected ? 'connecting' : 'offline' };
  }

  function evaluate() {
    if (!connection) return result.value;
    const { status, limit, manifest, error } = connection;
    if (!artifact) return { status: status === 'verified' ? 'pending' : status, limit, error };
    const { bytes, check } = artifact;
    if (bytes.length > limit) return { status: 'too_large', limit, bytes: bytes.length };
    if (status !== 'verified') return { status, limit, error, bytes: bytes.length };
    try {
      const report = JSON.parse(check(bytes, manifest, limit));
      if (report.bytes !== bytes.length || report.limit !== limit || !Array.isArray(report.issues)
        || (report.status === 'ready' && report.issues.length)
        || (report.status === 'review' && (!(report.projective === false || report.projective === null)
          || !report.issues.length || !report.issues.every(issue => issue.kind === 'projection')))) {
        throw new Error('Invalid preflight result');
      }
      return report;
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
      || (manual && ['unsupported', 'review'].includes(report.status) && report.bytes <= report.limit);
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
      transfer?.then?.((reply) => {
        if (valid() && reply?.ok) loaded = current;
      }).catch((err) => {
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

  function submit(bytes, { previewIdx = 0, dark = true, themeId = '', force = false, checkDevice } = {}) {
    invalidate();
    if (!bytes?.length) return;
    artifact = {
      bytes: new Uint8Array(bytes),
      check: checkDevice,
      opts: { previewIdx, dark: Boolean(dark), themeId: themeId || 'studio', force: Boolean(force) },
    };
    schedule();
  }

  function preview(index) {
    if (!artifact) return;
    artifact.opts.previewIdx = index;
    if (enabled() && loaded === artifact && connection) getSession()?.selectPreview(index);
  }

  function theme(dark, themeId) {
    if (artifact) Object.assign(artifact.opts, { dark: Boolean(dark), themeId: themeId || 'studio' });
  }

  return {
    result, reset, welcome, invalidate, submit, preview, theme,
    installed: () => { loaded = sent; },
    retry: () => connection ? welcome(connection.info) : getSession()?.reconnect(),
    resume: () => schedule(),
    tryUnverified: () => {
      if (['unsupported', 'review'].includes(result.value.status)) schedule(true);
    },
  };
}
