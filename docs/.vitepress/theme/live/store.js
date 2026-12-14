// Protocol-driven reactive store for `mirui-live` v2 browser & bridge transports.
// Hardware-agnostic: device name, viewport dimensions, capabilities, and heap telemetry
// all come from the device's `Welcome` / `Telemetry` wire frames.

import { ref, shallowRef } from 'vue';
import { PROTOCOL_VERSION } from './wire.js';
import { createModuleSync } from './module-sync.js';

const STAGE_PAD = 14;
const LOG_LIMIT = 200;
const LAYOUT_TIMEOUT = 'Device layout query timed out';

function classifyKind(kindStr) {
  const k = (kindStr || '').toLowerCase();
  if (k.includes('text')) return 1;
  if (k.includes('button') || k.includes('slider') || k.includes('switch') || k.includes('input')) return 2;
  if (k.includes('canvas') || k.includes('image') || k.includes('sprite') || k.includes('icon')) return 3;
  return 0;
}

export function createLiveLinkStore(providers, options = {}) {
  const list = Array.isArray(providers) && providers.length ? providers : [];
  const storagePrefix = options.storagePrefix || 'mirui-live';
  const STORAGE_TRANSPORT_KEY = `${storagePrefix}:transport`;
  const STORAGE_BAUD_KEY = `${storagePrefix}:serial-baud`;
  const defaultId = options.defaultTransportId || list[0]?.id || 'webserial';

  const getProvider = (id) => list.find((t) => t.id === id) || list.find((t) => t.id === defaultId) || list[0];

  const loadStoredTransport = () => {
    try {
      const saved = localStorage.getItem(STORAGE_TRANSPORT_KEY);
      if (saved && list.some((t) => t.id === saved)) return saved;
    } catch {}
    const supportedDefault = list.find((t) => t.id === defaultId && t.isSupported());
    if (supportedDefault) return supportedDefault.id;
    const firstSupported = list.find((t) => t.isSupported());
    return firstSupported?.id || defaultId;
  };

  const loadStoredBaud = () => {
    try {
      const n = Number(localStorage.getItem(STORAGE_BAUD_KEY));
      if (n > 0) return n;
    } catch {}
    return 115200;
  };

  const transportId = ref(loadStoredTransport());
  const serialBaud = ref(loadStoredBaud());
  const transports = list.map((t) => ({
    id: t.id,
    label: t.label,
    labelZh: t.labelZh,
    shortLabel: t.shortLabel,
    description: t.description,
    descriptionZh: t.descriptionZh,
    needsUserGesture: t.needsUserGesture,
    supported: t.isSupported(),
  }));

  const connected = ref(false);
  const port = ref('');
  const deviceName = ref('Live Device');
  const viewport = ref({ w: 128, h: 128 });
  const deviceLayout = ref({ w: 128, h: 128, nodes: [] });
  const fps = ref(0);
  const heapKb = ref(0);
  const reloads = ref(0);
  const lastMs = ref(0);
  const syncEnabled = ref(true);
  const statusText = ref('Disconnected');
  const error = ref('');
  const renderError = ref('');
  const logs = shallowRef([]);
  let logId = 0;
  let logSession = false;

  function clearLogs() {
    logs.value = [];
  }

  function resetLogs(welcome) {
    logSession = welcome?.proto_version === PROTOCOL_VERSION;
    clearLogs();
  }

  function recordLog({ level, msg }) {
    if (!logSession || !Number.isInteger(level) || level < 0 || level > 255
      || typeof msg !== 'string' || msg.length > 180) return;
    const entries = logs.value.slice(1 - LOG_LIMIT);
    entries.push({ id: ++logId, level, msg, time: new Date().toTimeString().slice(0, 8) });
    logs.value = entries;
  }

  let activeSession = null;
  let generation = 0;
  const modules = createModuleSync(() => activeSession, () => connected.value && syncEnabled.value);
  const lastTokenOverrides = new Map();
  let lastXrayKey = '';
  let lastXrayArgs = null;
  const modelDeltaListeners = new Set();

  function computeStageTransform(nodes, canvasW, canvasH) {
    const devW = viewport.value.w || 128;
    const devH = viewport.value.h || 128;
    const rootNode = Array.isArray(nodes) ? nodes.find((n) => n.depth === 2) : null;
    if (rootNode && rootNode.w > 0 && rootNode.h > 0) {
      return { ox: rootNode.x, oy: rootNode.y, sx: devW / rootNode.w, sy: devH / rootNode.h };
    }
    const innerW = Math.max(1, (canvasW || devW) - STAGE_PAD * 2);
    const innerH = Math.max(1, (canvasH || devH) - STAGE_PAD * 2);
    return { ox: STAGE_PAD, oy: STAGE_PAD, sx: devW / innerW, sy: devH / innerH };
  }

  function mapRect(node, tf) {
    if (!node) return null;
    return {
      x: Math.round((node.x - tf.ox) * tf.sx),
      y: Math.round((node.y - tf.oy) * tf.sy),
      w: Math.max(1, Math.round(node.w * tf.sx)),
      h: Math.max(1, Math.round(node.h * tf.sy)),
    };
  }

  function syncXray(args, force = false) {
    lastXrayArgs = args;
    if (!connected.value || !syncEnabled.value || !activeSession) return;

    const { enabled, nodes = [], hovered = null, selected = null, canvasW = 156, canvasH = 156 } = args || {};
    const tf = computeStageTransform(nodes, canvasW, canvasH);
    const innerNodes = Array.isArray(nodes) ? nodes.filter((n) => n.depth >= 2 && n.w > 0 && n.h > 0) : [];
    const selNode = selected && selected.depth >= 2 ? selected : null;
    const hovNode = hovered && hovered.depth >= 2 ? hovered : null;
    const focus = hovNode || selNode;
    const pad = focus && Array.isArray(focus.pad)
      ? [
          Math.max(0, Math.min(255, Math.round(focus.pad[0] * tf.sy))),
          Math.max(0, Math.min(255, Math.round(focus.pad[1] * tf.sx))),
          Math.max(0, Math.min(255, Math.round(focus.pad[2] * tf.sy))),
          Math.max(0, Math.min(255, Math.round(focus.pad[3] * tf.sx))),
        ]
      : [0, 0, 0, 0];

    const payload = {
      enabled: Boolean(enabled),
      show_all: Boolean(enabled),
      show_padding: Boolean(enabled),
      selected: mapRect(selNode, tf),
      hovered: mapRect(hovNode, tf),
      pad,
      boxes: enabled
        ? innerNodes.slice(0, 24).map((n) => ({ ...mapRect(n, tf), kind: classifyKind(n.kind) }))
        : [],
    };

    const key = JSON.stringify(payload);
    if (!force && key === lastXrayKey) return;
    lastXrayKey = key;
    activeSession.setXray(payload);
  }

  function resetDeviceLayout() {
    deviceLayout.value = { ...viewport.value, nodes: [] };
    if (error.value === LAYOUT_TIMEOUT) error.value = '';
  }

  function handleTransportEvent(msg) {
    if (!msg || typeof msg !== 'object') return;

    if (msg.type === 'serial_status') {
      const wasConnected = connected.value;
      connected.value = Boolean(msg.connected);
      if (!msg.connected || !wasConnected) {
        resetLogs();
        renderError.value = '';
        modules.reset(connected.value);
        resetDeviceLayout();
      }
      port.value = msg.port || '';
      error.value = msg.error || '';
      const provider = getProvider(transportId.value);
      if (!msg.connected) {
        deviceName.value = 'Live Device';
        fps.value = 0;
        heapKb.value = 0;
      }
      statusText.value = msg.connected
        ? `${deviceName.value} · ${(msg.port || provider?.shortLabel || '').replace('/dev/', '')}`
        : msg.offlineLabel || `${provider?.shortLabel || 'Link'} Offline`;

      const isVisible = typeof document === 'undefined' || document.visibilityState === 'visible';
      if (msg.connected && !wasConnected && syncEnabled.value && isVisible) {
        for (const [name, rgba] of lastTokenOverrides.entries()) {
          activeSession?.setColorToken(name, rgba.r, rgba.g, rgba.b, rgba.a);
        }
        if (lastXrayArgs) {
          syncXray(lastXrayArgs, true);
        }
      }
    } else if (msg.type === 'welcome') {
      connected.value = true;
      renderError.value = '';
      resetLogs(msg);
      modules.welcome(msg);
      if (msg.device_name) deviceName.value = msg.device_name;
      if (msg.w && msg.h) viewport.value = { w: Number(msg.w), h: Number(msg.h) };
      resetDeviceLayout();
      if (msg.free_heap) heapKb.value = Math.round(Number(msg.free_heap) / 1024);
      const provider = getProvider(transportId.value);
      statusText.value = `${deviceName.value} · ${(port.value || provider?.shortLabel || '').replace('/dev/', '')}`;
    } else if (msg.type === 'pong') {
      connected.value = true;
      fps.value = Number(msg.fps || 0);
      heapKb.value = Math.round(Number(msg.free_heap || 0) / 1024);
      reloads.value = Number(msg.reloads || 0);
    } else if (msg.type === 'module_status') {
      lastMs.value = Number(msg.load_ms || 0);
      if (msg.free_heap) heapKb.value = Math.round(Number(msg.free_heap) / 1024);
      if (msg.ok) {
        modules.installed();
        error.value = '';
        resetDeviceLayout();
        activeSession?.queryLayout();
        if (lastXrayArgs) syncXray(lastXrayArgs, true);
      } else {
        error.value = msg.msg || 'Device load error';
      }
    } else if (msg.type === 'log') {
      recordLog(msg);
    } else if (msg.type === 'render_status') {
      if (connected.value) renderError.value = msg.error || '';
    } else if (msg.type === 'telemetry') {
      fps.value = Number(msg.fps || 0);
      heapKb.value = Math.round(Number(msg.free_heap || 0) / 1024);
      reloads.value = Number(msg.reloads || 0);
    } else if (msg.type === 'layout_error') {
      if (!error.value) error.value = LAYOUT_TIMEOUT;
    } else if (msg.type === 'layout_snapshot') {
      if (error.value === LAYOUT_TIMEOUT) error.value = '';
      deviceLayout.value = {
        w: Number(msg.w || viewport.value.w),
        h: Number(msg.h || viewport.value.h),
        nodes: Array.isArray(msg.nodes) ? msg.nodes : [],
      };
    } else if (msg.type === 'model_delta') {
      for (const fn of modelDeltaListeners) {
        try {
          fn(msg);
        } catch {
          // ignore listener error
        }
      }
    } else if (msg.type === 'transport_error') {
      modules.reset(connected.value);
      error.value = msg.error || 'Transport error';
    }
  }

  async function mountTransport(id, { interactive = false } = {}) {
    const current = ++generation;
    modules.reset();
    connected.value = false;
    resetLogs();
    renderError.value = '';
    resetDeviceLayout();
    if (activeSession) {
      const prev = activeSession;
      activeSession = null;
      await prev.disconnect();
    }
    if (generation !== current) return;
    error.value = '';
    const provider = getProvider(id);
    if (!provider) return;
    activeSession = provider.create((msg) => {
      if (generation === current) handleTransportEvent(msg);
    }, { baudRate: serialBaud.value });
    if (!provider.needsUserGesture || interactive) {
      await activeSession.connect({ interactive });
    } else {
      // Silent reconnect only for previously granted WebSerial / WebHID devices (no prompt, no error).
      await activeSession.connect({ interactive: false });
    }
  }

  function init() {
    if (typeof window === 'undefined') return;
    if (options.autoConnect !== false) {
      mountTransport(transportId.value, { interactive: false });
    }
  }

  async function selectTransport(id, { connectNow = true } = {}) {
    const provider = getProvider(id);
    if (!provider) return;
    transportId.value = provider.id;
    try {
      localStorage.setItem(STORAGE_TRANSPORT_KEY, provider.id);
    } catch {}
    await mountTransport(provider.id, { interactive: connectNow });
  }

  function setSerialBaud(baud) {
    const n = Number(baud);
    if (!n || n <= 0) return;
    serialBaud.value = n;
    try {
      localStorage.setItem(STORAGE_BAUD_KEY, String(n));
    } catch {}
  }

  async function connect() {
    if (!activeSession) {
      await mountTransport(transportId.value, { interactive: true });
    } else {
      await activeSession.connect({ interactive: true });
    }
  }

  async function disconnect() {
    ++generation;
    const prev = activeSession;
    activeSession = null;
    handleTransportEvent({ type: 'serial_status', connected: false });
    await prev?.disconnect();
  }

  function reconnect() {
    resetLogs();
    modules.reset(connected.value);
    resetDeviceLayout();
    if (activeSession) {
      activeSession.reconnect();
    } else {
      connect();
    }
  }

  function setTheme(dark, themeId = '') {
    lastTokenOverrides.clear();
    modules.theme(dark, themeId);
    if (!connected.value || !syncEnabled.value) return;
    activeSession?.setTheme(Boolean(dark), themeId || 'studio');
  }

  function setColorToken(name, r, g, b, a = 255) {
    if (!name) return;
    const rgba = { r: Number(r) & 255, g: Number(g) & 255, b: Number(b) & 255, a: Number(a) & 255 };
    lastTokenOverrides.set(name, rgba);
    if (!connected.value || !syncEnabled.value) return;
    activeSession?.setColorToken(name, rgba.r, rgba.g, rgba.b, rgba.a);
  }

  function resetColorTokens() {
    lastTokenOverrides.clear();
    if (!connected.value || !syncEnabled.value) return;
    activeSession?.resetColorTokens();
  }

  function setPlayback(paused, timeScale) {
    if (!connected.value || !syncEnabled.value) return;
    activeSession?.setPlayback(Boolean(paused), Number(timeScale || 1));
  }

  function setModelField(slot, fieldIdx, rawValue, kind = '') {
    if (!connected.value || !syncEnabled.value) return;
    activeSession?.setModelField(Number(slot), Number(fieldIdx), String(rawValue), String(kind || ''));
  }

  function queryLayout() {
    if (!connected.value) return;
    activeSession?.queryLayout();
  }

  function queryModels() {
    if (!connected.value) return;
    activeSession?.queryModels();
  }

  function setLocale(tag) {
    if (!connected.value || !syncEnabled.value) return;
    activeSession?.setLocale(String(tag || 'en-US'));
  }

  function sendPointer(kind, clientX, clientY, canvasEl, nodes = []) {
    if (!connected.value || !syncEnabled.value || !canvasEl || !activeSession) return;
    const rect = canvasEl.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    const canvasW = Number(canvasEl.style.width?.replace('px', '')) || rect.width;
    const canvasH = Number(canvasEl.style.height?.replace('px', '')) || rect.height;
    const localX = ((clientX - rect.left) / rect.width) * canvasW;
    const localY = ((clientY - rect.top) / rect.height) * canvasH;
    const tf = computeStageTransform(nodes, canvasW, canvasH);
    const devW = viewport.value.w || 128;
    const devH = viewport.value.h || 128;
    const x = Math.max(0, Math.min(devW - 1, Math.round((localX - tf.ox) * tf.sx)));
    const y = Math.max(0, Math.min(devH - 1, Math.round((localY - tf.oy) * tf.sy)));
    activeSession.sendPointer(kind, x, y);
  }

  function onModelDelta(fn) {
    modelDeltaListeners.add(fn);
    return () => modelDeltaListeners.delete(fn);
  }

  return {
    transportId,
    serialBaud,
    transports,
    connected,
    port,
    deviceName,
    viewport,
    deviceLayout,
    fps,
    heapKb,
    reloads,
    lastMs,
    syncEnabled,
    statusText,
    error,
    renderError,
    logs,
    clearLogs,
    init,
    selectTransport,
    setSerialBaud,
    connect,
    disconnect,
    reconnect,
    preflight: modules.result,
    recheck: modules.retry,
    tryUnverified: modules.tryUnverified,
    invalidateMirx: modules.invalidate,
    resumeMirx: modules.resume,
    pushMirx: modules.submit,
    updateDrawing: modules.updateDrawing,
    selectPreview: modules.preview,
    setTheme,
    setColorToken,
    resetColorTokens,
    setPlayback,
    setModelField,
    queryLayout,
    queryModels,
    setLocale,
    syncXray,
    sendPointer,
    onModelDelta,
  };
}
