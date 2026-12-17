import {
  createMirvmEditor,
  encodeShareHash,
  findSourceLocationForWidget,
} from '../../../docs/.vitepress/theme/mirvm-cm.js';
import {
  formatRustColor,
  parseAnyColor,
  rgbToHex,
} from '../../../docs/.vitepress/theme/mirvm-color.js';

import flightPidToml from '../../../docs/examples/mirvm-playground/src/presets/flight_pid/mirvm.toml';
import flightPidLib from '../../../docs/examples/mirvm-playground/src/presets/flight_pid/lib.rs';
import flightPidControl from '../../../docs/examples/mirvm-playground/src/presets/flight_pid/control.rs';
import flightPidTerrain from '../../../docs/examples/mirvm-playground/src/presets/flight_pid/terrain.rs';
import flightPidScope from '../../../docs/examples/mirvm-playground/src/presets/flight_pid/scope.rs';
import glassThemeSource from '../../../docs/examples/mirvm-playground/src/presets/glass_theme.rs';
import orbitConsoleSource from '../../../docs/examples/mirvm-playground/src/presets/orbit_console.rs';
import telemetryHudSource from '../../../docs/examples/mirvm-playground/src/presets/telemetry_hud.rs';

const SHOWCASE_PRESETS = [
  {
    id: 'flight',
    theme: 'flight',
    label: { en: 'Flight PID', zh: '飞控 PID' },
    files: {
      'lib.rs': flightPidLib.trimEnd(),
      'control.rs': flightPidControl.trimEnd(),
      'terrain.rs': flightPidTerrain.trimEnd(),
      'scope.rs': flightPidScope.trimEnd(),
      'mirvm.toml': flightPidToml.trimEnd(),
    },
  },
  {
    id: 'glass',
    theme: 'minimal',
    label: { en: 'Glass 3D', zh: '玻璃 3D' },
    files: { 'lib.rs': glassThemeSource.trimEnd() },
  },
  {
    id: 'orbit',
    theme: 'minimal',
    label: { en: 'Orbit Canvas', zh: '轨道画布' },
    files: { 'lib.rs': orbitConsoleSource.trimEnd() },
  },
  {
    id: 'telemetry',
    theme: 'telemetry',
    label: { en: 'Telemetry HUD', zh: '遥测仪表' },
    files: { 'lib.rs': telemetryHudSource.trimEnd() },
  },
];

const COPY = {
  en: {
    reload: 'Reload',
    reset: 'Reset preset',
    studio: 'Playground Studio',
    autoOn: 'Auto-sync active (hot-reloads 280ms after edit)',
    autoOff: 'Auto-sync paused (press ⌘↵ or click Reload)',
    themeTip: 'Toggle preview light/dark theme',
    xrayTip: '2D X-Ray bounds inspector (click node to jump to code)',
    d3Tip: '3D exploded layer inspector (drag to orbit, click layer to jump to code)',
    playTip: 'Play / Pause VM animation clock',
    slowTip: 'Toggle 0.25x slow-motion time scale',
    stepTip: 'Step +16ms frame',
    booting: 'Loading mircc + mirvm WebAssembly runtime…',
    bootError: 'Could not load the mirvm WebAssembly bundle.',
    nodes: 'nodes',
    hint: 'Alt+Drag numbers · Click color swatches',
    spread: 'Z-Spread',
    resetCam: 'Reset view',
    injectToken: 'Live Theme',
    replaceCode: 'Edit Code',
    colorPlaceholder: '#6f82ff · rgb() · oklch()',
    apply: 'Apply',
    compiledOk: 'Hot-reloaded',
    compileErr: 'Compile error',
    pinTip: 'Pin current preview while switching files',
    unpinTip: 'Unpin preview (auto-follow active file)',
  },
  zh: {
    reload: '重载',
    reset: '重置示例',
    studio: '打开完整工作台',
    autoOn: '自动热重载已开启（停止输入 280ms 后编译）',
    autoOff: '自动热重载已暂停（按 ⌘↵ 或点击重载）',
    themeTip: '切换预览画布明暗主题',
    xrayTip: '2D 布局框透视（点击节点跳转源码）',
    d3Tip: '3D 分层透视（拖动旋转，点击层级跳转源码）',
    playTip: '播放 / 暂停动画时钟',
    slowTip: '切换 0.25x 慢动作时间倍率',
    stepTip: '单步推进 +16ms',
    booting: '正在加载 mircc + mirvm WebAssembly 运行时…',
    bootError: '未能加载 mirvm WebAssembly 模块。',
    nodes: '节点',
    hint: 'Alt+拖动调数值 · 点击色块调色',
    spread: '层距',
    resetCam: '复位视角',
    injectToken: '实时注入主题',
    replaceCode: '替换源码',
    colorPlaceholder: '#6f82ff · rgb() · oklch()',
    apply: '应用',
    compiledOk: '已热重载',
    compileErr: '编译错误',
    pinTip: '固定当前预览（切文件时不切画布）',
    unpinTip: '取消固定（自动跟随当前文件的 #[preview]）',
  },
};

function getSiteThemeDark() {
  const attr = document.documentElement.getAttribute('data-theme');
  if (attr === 'light') return false;
  if (attr === 'dark') return true;
  return !window.matchMedia('(prefers-color-scheme: light)').matches;
}

function getSiteLang() {
  const attr = document.documentElement.getAttribute('data-language')
    || document.documentElement.lang
    || 'en';
  return /^zh/i.test(attr) ? 'zh' : 'en';
}

function clamp(v, lo, hi) {
  return Math.max(lo, Math.min(hi, v));
}

function formatKb(bytes) {
  if (!bytes || bytes <= 0) return '0 KB';
  return `${(bytes / 1024).toFixed(1)} KB`;
}

function candidateWasmUrls() {
  const urls = [];
  try {
    const custom = new URLSearchParams(window.location.search).get('play_vm');
    if (custom) urls.push(custom);
  } catch {}
  const host = window.location.hostname;
  const isLocal = host === 'localhost' || host === '127.0.0.1';
  if (isLocal) {
    urls.push('/play-vm/mirui-mirvm-playground.js');
  }
  urls.push('/docs/dev/play-vm/mirui-mirvm-playground.js');
  if (isLocal) {
    urls.push('http://localhost:5173/docs/dev/play-vm/mirui-mirvm-playground.js');
  }
  return urls;
}

let cachedModulePromise = null;
async function loadPlaygroundWasm() {
  if (cachedModulePromise) return cachedModulePromise;
  cachedModulePromise = (async () => {
    let lastError = null;
    for (const url of candidateWasmUrls()) {
      try {
        const mod = await import(/* @vite-ignore */ url);
        if (typeof mod.default === 'function') {
          await mod.default();
        }
        if (mod.MirvmPlayground) {
          return mod;
        }
      } catch (err) {
        lastError = err;
      }
    }
    cachedModulePromise = null;
    throw lastError || new Error('mirui-mirvm-playground.js not found');
  })();
  return cachedModulePromise;
}

function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k === 'class') node.className = v;
    else if (k === 'text') node.textContent = v;
    else if (k === 'html') node.innerHTML = v;
    else if (k.startsWith('on') && typeof v === 'function') {
      node.addEventListener(k.slice(2).toLowerCase(), v);
    } else {
      node.setAttribute(k, v === true ? '' : String(v));
    }
  }
  for (const child of Array.isArray(children) ? children : [children]) {
    if (child == null) continue;
    node.append(typeof child === 'string' ? document.createTextNode(child) : child);
  }
  return node;
}

const ICONS = {
  play: '<svg width="13" height="13" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4.5 3.1a.6.6 0 0 1 .9-.52l8 4.9a.6.6 0 0 1 0 1.04l-8 4.9a.6.6 0 0 1-.9-.52V3.1Z"/></svg>',
  pause: '<svg width="13" height="13" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><rect x="3.5" y="3" width="3.2" height="10" rx="1"/><rect x="9.3" y="3" width="3.2" height="10" rx="1"/></svg>',
  reset: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 8a5.5 5.5 0 1 0 1.6-3.9L2.5 5.7"/><path d="M2.5 2.5v3.2h3.2"/></svg>',
  external: '<svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6.5 3.5h6v6M12.5 3.5 5 11"/></svg>',
  moon: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linejoin="round" aria-hidden="true"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5Z"/></svg>',
  sun: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2.5M12 19.5V22M22 12h-2.5M4.5 12H2M19.07 4.93l-1.77 1.77M6.7 17.3l-1.77 1.77M19.07 19.07l-1.77-1.77M6.7 6.7 4.93 4.93"/></svg>',
  xray: '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M2.5 5V3a.5.5 0 0 1 .5-.5h2M11 2.5h2a.5.5 0 0 1 .5.5v2M13.5 11v2a.5.5 0 0 1-.5.5h-2M5 13.5H3a.5.5 0 0 1-.5-.5v-2"/><rect x="5.2" y="5.2" width="5.6" height="5.6" rx="1"/></svg>',
  layers: '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2.2 2 5.4 8 8.6l6-3.2L8 2.2Z"/><path d="M2 8.2 8 11.4l6-3.2"/><path d="M2 11 8 14.2 14 11"/></svg>',
  snail: '<svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 12.2h9.2c1.1 0 1.8-.6 1.8-1.5 0-.8-.6-1.4-1.4-1.4H11"/><circle cx="7.4" cy="8.4" r="3.4"/><path d="M7.4 8.4a1.2 1.2 0 1 1 1.2-1.2"/><path d="M12.3 9.3 13.4 6M11 9.3 11.4 6.5"/></svg>',
  step: '<svg width="14" height="14" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M3.5 3.6a.6.6 0 0 1 .93-.5l5.8 4.4a.6.6 0 0 1 0 .96l-5.8 4.4a.6.6 0 0 1-.93-.5V3.6Z"/><rect x="11.2" y="3.2" width="1.8" height="9.6" rx=".7"/></svg>',
  pin: '<svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round" aria-hidden="true"><path d="M9.8 2.2l4 4-1.4 1.4-1.2-.4-2.5 2.5.4 1.6-1.1 1.1-2.3-2.3-2.9 2.9-.8-.8 2.9-2.9L2.6 7l1.1-1.1 1.6.4 2.5-2.5-.4-1.2L9.8 2.2z"/></svg>',
};

const DEPTH_PALETTE = ['#46e5d0', '#6f82ff', '#a78bfa', '#f59e0b', '#ec4899', '#22c55e'];

const LANDING_PREFS_KEY = 'mirui-landing-studio-prefs-v1';

function loadLandingPrefs() {
  try {
    const raw = localStorage.getItem(LANDING_PREFS_KEY);
    if (!raw) return {};
    const obj = JSON.parse(raw);
    return obj && typeof obj === 'object' ? obj : {};
  } catch {
    return {};
  }
}

function saveLandingPrefs(patch) {
  try {
    const next = { ...loadLandingPrefs(), ...patch };
    localStorage.setItem(LANDING_PREFS_KEY, JSON.stringify(next));
  } catch {}
}

export function mountLandingLiveStudio(root, options = {}) {
  if (!root) return null;

  const savedPrefs = loadLandingPrefs();
  let lang = getSiteLang();
  let siteDark = getSiteThemeDark();
  let hasExplicitPreviewTheme = typeof savedPrefs.previewDark === 'boolean';
  let previewDark = hasExplicitPreviewTheme ? savedPrefs.previewDark : siteDark;
  const savedPresetIdx = SHOWCASE_PRESETS.findIndex((p) => p.id === savedPrefs.presetId);
  let activePresetIdx = savedPresetIdx >= 0 ? savedPresetIdx : 0;
  let currentFiles = { ...SHOWCASE_PRESETS[activePresetIdx].files };
  let activeFile = Object.keys(currentFiles)[0] || 'lib.rs';
  let pinnedVariantIdx = null;
  let lastDiagnostics = [];
  let autoSync = typeof savedPrefs.autoSync === 'boolean' ? savedPrefs.autoSync : true;
  let paused = false;
  let slowMo = false;
  let xrayActive = false;
  let d3Active = false;
  let d3RotX = 52;
  let d3RotY = -28;
  let d3Zoom = 0.88;
  let d3Spread = 22;

  let playground = null;
  let cmEditor = null;
  let catalog = null;
  let livePalette = null;
  let variants = [];
  let activeVariantIdx = 0;
  let layoutNodes = [];
  let viewportW = 500;
  let viewportH = 300;
  let mirxBytes = 0;
  let frameUs = 0;
  let nodeCount = 0;
  let lastCompileMs = 0;
  let compileError = null;
  let isVisible = false;
  let booted = false;
  let destroyed = false;
  let rafId = 0;
  let debounceTimer = 0;
  let statsTimer = 0;
  let hoveredNode = null;
  let activeColorCtx = null;

  const t = (key) => (COPY[lang] || COPY.en)[key] || key;

  root.innerHTML = '';
  const shell = el('div', { class: 'ls-shell' });

  // ── Header Bar ───────────────────────────────────────────────────────
  const presetTabsEl = el('div', { class: 'ls-presets', role: 'tablist', 'aria-label': 'Live examples' });
  const presetButtons = SHOWCASE_PRESETS.map((preset, idx) => {
    const btn = el('button', {
      type: 'button',
      class: `ls-preset-pill${idx === activePresetIdx ? ' is-active' : ''}`,
      role: 'tab',
      'aria-selected': idx === activePresetIdx ? 'true' : 'false',
      text: preset.label[lang],
      onClick: () => selectPreset(idx),
    });
    presetTabsEl.append(btn);
    return btn;
  });

  const autoBtn = el('button', {
    type: 'button',
    class: 'ls-sync-toggle is-live',
    title: t('autoOn'),
    'aria-pressed': 'true',
    onClick: () => {
      autoSync = !autoSync;
      saveLandingPrefs({ autoSync });
      syncToolbarState();
      if (autoSync && playground) scheduleCompile(0);
    },
  }, [
    el('span', { class: 'ls-sync-dot' }),
    el('span', { class: 'ls-sync-icon', html: ICONS.pause }),
  ]);

  const reloadLabel = el('span', { text: t('reload') });
  const reloadBtn = el('button', {
    type: 'button',
    class: 'ls-reload-btn',
    onClick: () => compileNow(true),
  }, [reloadLabel, el('kbd', { text: '⌘↵' })]);

  const syncGroup = el('div', { class: 'ls-sync-group' }, [autoBtn, reloadBtn]);

  const resetBtn = el('button', {
    type: 'button',
    class: 'ls-icon-btn',
    title: t('reset'),
    'aria-label': t('reset'),
    html: ICONS.reset,
    onClick: () => resetPreset(),
  });

  const studioLabel = el('span', { text: t('studio') });
  const studioLink = el('a', {
    class: 'ls-studio-cta',
    href: '/playground/?preset=flight',
    target: '_blank',
    rel: 'noopener',
  }, [studioLabel, el('span', { html: ICONS.external })]);

  const headerRight = el('div', { class: 'ls-header-actions' }, [
    syncGroup,
    resetBtn,
    studioLink,
  ]);

  const headerBar = el('header', { class: 'ls-header' }, [
    presetTabsEl,
    headerRight,
  ]);

  // ── Body Split (Editor Left | Stage Right) ───────────────────────────
  const fileTabsBar = el('div', { class: 'ls-file-bar', role: 'tablist', hidden: true });
  const editorHost = el('div', { class: 'ls-cm-host' });
  const diagTray = el('div', { class: 'ls-diag-tray', hidden: true });
  const editorPane = el('div', { class: 'ls-editor-pane' }, [fileTabsBar, editorHost, diagTray]);

  // Variant strip (SwiftUI per-file preview follow + Pin)
  const variantStrip = el('div', { class: 'ls-variant-strip', role: 'tablist' });

  // Live Canvas + Overlays
  const canvas = el('canvas', {
    class: 'ls-canvas',
    width: '500',
    height: '300',
    tabindex: '0',
  });
  const xraySvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  xraySvg.setAttribute('class', 'ls-xray-svg');
  xraySvg.setAttribute('hidden', '');

  const canvasBox = el('div', { class: 'ls-canvas-box' }, [canvas, xraySvg]);

  // 3D Exploded Layer Inspector overlay (uinspy-style)
  const d3Scene = el('div', { class: 'ls-3d-scene' });
  const d3Viewport = el('div', { class: 'ls-3d-viewport', hidden: true }, [d3Scene]);
  const d3SpreadVal = el('span', { class: 'ls-3d-val', text: `${d3Spread}px` });
  const d3SpreadInput = el('input', {
    type: 'range',
    min: '8',
    max: '46',
    value: String(d3Spread),
    class: 'ls-3d-range',
    onInput: (e) => {
      d3Spread = Number(e.target.value);
      d3SpreadVal.textContent = `${d3Spread}px`;
      render3DLayers();
    },
  });
  const d3SpreadLabel = el('span', { class: 'ls-3d-lbl', text: t('spread') });
  const d3ResetBtn = el('button', {
    type: 'button',
    class: 'ls-3d-reset',
    text: t('resetCam'),
    onClick: () => {
      d3RotX = 52;
      d3RotY = -28;
      d3Zoom = 0.88;
      d3Spread = 22;
      d3SpreadInput.value = '22';
      d3SpreadVal.textContent = '22px';
      apply3DCamera();
      render3DLayers();
    },
  });
  const d3Hud = el('div', { class: 'ls-3d-hud', hidden: true }, [
    d3SpreadLabel,
    d3SpreadInput,
    d3SpreadVal,
    d3ResetBtn,
  ]);

  const inspectReadout = el('div', { class: 'ls-inspect-readout', hidden: true });
  const bootMask = el('div', { class: 'ls-boot-mask' }, [
    el('span', { class: 'ls-spinner', 'aria-hidden': 'true' }),
    el('span', { class: 'ls-boot-text', text: t('booting') }),
  ]);

  const stageArea = el('div', { class: 'ls-stage-area' }, [
    canvasBox,
    d3Viewport,
    d3Hud,
    inspectReadout,
    bootMask,
  ]);

  // Floating Stage Dock
  const themeBtn = el('button', {
    type: 'button',
    class: 'ls-dock-btn',
    title: t('themeTip'),
    'aria-label': t('themeTip'),
    html: ICONS.moon,
    onClick: () => {
      previewDark = !previewDark;
      hasExplicitPreviewTheme = true;
      saveLandingPrefs({ previewDark });
      if (playground) {
        playground.set_dark(previewDark);
        refreshLivePalette();
      }
      syncToolbarState();
    },
  });
  const xrayBtn = el('button', {
    type: 'button',
    class: 'ls-dock-btn',
    title: t('xrayTip'),
    'aria-label': t('xrayTip'),
    'aria-pressed': 'false',
    html: ICONS.xray,
    onClick: () => {
      xrayActive = !xrayActive;
      if (xrayActive) d3Active = false;
      syncInspectMode();
    },
  });
  const d3Btn = el('button', {
    type: 'button',
    class: 'ls-dock-btn',
    title: t('d3Tip'),
    'aria-label': t('d3Tip'),
    'aria-pressed': 'false',
    html: ICONS.layers,
    onClick: () => {
      d3Active = !d3Active;
      if (d3Active) xrayActive = false;
      syncInspectMode();
    },
  });
  const playBtn = el('button', {
    type: 'button',
    class: 'ls-dock-btn',
    title: t('playTip'),
    'aria-label': t('playTip'),
    html: ICONS.pause,
    onClick: () => {
      paused = !paused;
      if (playground) playground.set_paused(paused);
      syncToolbarState();
    },
  });
  const slowBtn = el('button', {
    type: 'button',
    class: 'ls-dock-btn',
    title: t('slowTip'),
    'aria-label': t('slowTip'),
    'aria-pressed': 'false',
    html: ICONS.snail,
    onClick: () => {
      slowMo = !slowMo;
      if (playground) playground.set_time_scale(slowMo ? 0.25 : 1.0);
      syncToolbarState();
    },
  });
  const stepBtn = el('button', {
    type: 'button',
    class: 'ls-dock-btn',
    title: t('stepTip'),
    'aria-label': t('stepTip'),
    html: ICONS.step,
    onClick: () => {
      if (!playground) return;
      if (!paused) {
        paused = true;
        playground.set_paused(true);
        syncToolbarState();
      }
      playground.step_frame_ms(16);
      refreshLayoutTree();
    },
  });

  const stageDock = el('div', { class: 'ls-stage-dock' }, [
    themeBtn,
    el('span', { class: 'ls-dock-sep' }),
    xrayBtn,
    d3Btn,
    el('span', { class: 'ls-dock-sep' }),
    playBtn,
    slowBtn,
    stepBtn,
  ]);

  const stagePane = el('div', { class: 'ls-stage-pane' }, [
    variantStrip,
    stageArea,
    stageDock,
  ]);

  const splitBody = el('div', { class: 'ls-body' }, [editorPane, stagePane]);

  // ── Footer Status & MCU Budget Telemetry ─────────────────────────────
  const statusDot = el('span', { class: 'ls-status-dot' });
  const metricsText = el('span', { class: 'ls-metrics-text', text: 'mircc + mirvm' });
  const allocPill = el('span', { class: 'ls-alloc-pill', text: '0 B/f steady' });
  const hintText = el('span', { class: 'ls-hint-text', text: t('hint') });
  const footerBar = el('footer', { class: 'ls-footer' }, [
    el('div', { class: 'ls-footer-left' }, [statusDot, metricsText, allocPill]),
    hintText,
  ]);

  // ── Lightweight Color Swatch Popover ─────────────────────────────────
  const colorPopover = el('div', { class: 'ls-color-popover', hidden: true });
  const colorSwatchPreview = el('span', { class: 'ls-cp-preview' });
  const colorNativeInput = el('input', { type: 'color', class: 'ls-cp-native' });
  const colorTextInput = el('input', {
    type: 'text',
    class: 'ls-cp-text',
    placeholder: t('colorPlaceholder'),
  });
  const colorModeTag = el('span', { class: 'ls-cp-mode' });
  const colorApplyBtn = el('button', {
    type: 'button',
    class: 'ls-cp-apply',
    text: t('apply'),
  });
  const colorCloseBtn = el('button', {
    type: 'button',
    class: 'ls-cp-close',
    text: '×',
    onClick: () => closeColorPopover(),
  });
  colorPopover.append(
    el('div', { class: 'ls-cp-head' }, [colorModeTag, colorCloseBtn]),
    el('div', { class: 'ls-cp-row' }, [colorSwatchPreview, colorNativeInput, colorTextInput, colorApplyBtn]),
  );

  shell.append(headerBar, splitBody, footerBar, colorPopover);
  root.append(shell);

  // ── Color Popover Logic ──────────────────────────────────────────────
  function closeColorPopover() {
    activeColorCtx = null;
    colorPopover.hidden = true;
  }

  function applyColorValue(raw) {
    if (!activeColorCtx) return;
    const rgba = parseAnyColor(raw);
    if (!rgba) return;
    const hex = rgbToHex(rgba);
    colorSwatchPreview.style.background = hex;
    colorNativeInput.value = hex.slice(0, 7);

    if (activeColorCtx.kind === 'token' && activeColorCtx.tokenName && playground) {
      playground.set_theme_token(activeColorCtx.tokenName, rgba.r, rgba.g, rgba.b, rgba.a);
      refreshLivePalette();
      cmEditor?.refreshSwatches();
    } else if (cmEditor && activeColorCtx.from != null && activeColorCtx.to != null) {
      const replacement = formatRustColor(rgba);
      cmEditor.replaceRange(activeColorCtx.from, activeColorCtx.to, replacement);
      activeColorCtx.to = activeColorCtx.from + replacement.length;
    }
  }

  colorNativeInput.addEventListener('input', () => {
    colorTextInput.value = colorNativeInput.value;
    applyColorValue(colorNativeInput.value);
  });
  colorApplyBtn.addEventListener('click', () => {
    applyColorValue(colorTextInput.value);
  });
  colorTextInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      applyColorValue(colorTextInput.value);
    } else if (e.key === 'Escape') {
      closeColorPopover();
    }
  });

  function onDocPointerDown(e) {
    if (!colorPopover.hidden && !colorPopover.contains(e.target) && !e.target.closest?.('.cm-color-swatch')) {
      closeColorPopover();
    }
  }
  document.addEventListener('pointerdown', onDocPointerDown);

  function openColorPopover(info) {
    activeColorCtx = { ...info };
    const hex = (info.hex || '#6f82ff').slice(0, 7);
    colorSwatchPreview.style.background = hex;
    colorNativeInput.value = /^#[0-9a-f]{6}$/i.test(hex) ? hex : '#6f82ff';
    colorTextInput.value = hex;
    colorModeTag.textContent = info.kind === 'token'
      ? `${t('injectToken')} · ${info.tokenName}`
      : t('replaceCode');

    const shellRect = shell.getBoundingClientRect();
    const x = clamp((info.rect?.left ?? shellRect.left + 80) - shellRect.left, 12, Math.max(12, shellRect.width - 270));
    const y = clamp((info.rect?.bottom ?? shellRect.top + 80) - shellRect.top + 8, 48, Math.max(48, shellRect.height - 96));
    colorPopover.style.left = `${x}px`;
    colorPopover.style.top = `${y}px`;
    colorPopover.hidden = false;
  }

  // ── CodeMirror Initialization ────────────────────────────────────────
  function isCurrentMultiFile() {
    return Object.keys(currentFiles).length > 1 || Boolean(currentFiles['mirvm.toml']);
  }

  function renderFileTabs() {
    const keys = Object.keys(currentFiles);
    fileTabsBar.innerHTML = '';
    if (keys.length <= 1) {
      fileTabsBar.hidden = true;
      return;
    }
    fileTabsBar.hidden = false;
    const errFiles = new Set(lastDiagnostics.map((d) => d.file || 'lib.rs'));
    for (const fname of keys) {
      const btn = el('button', {
        type: 'button',
        role: 'tab',
        class: `ls-file-tab${fname === activeFile ? ' is-active' : ''}${errFiles.has(fname) ? ' has-err' : ''}`,
        'aria-selected': fname === activeFile ? 'true' : 'false',
        text: fname,
        onClick: () => selectFile(fname),
      });
      fileTabsBar.append(btn);
    }
  }

  function syncActiveDiagnostics() {
    if (!cmEditor) return;
    if (!lastDiagnostics.length) {
      cmEditor.setDiagnostics([]);
      return;
    }
    cmEditor.setDiagnostics(lastDiagnostics.filter((d) => (d.file || 'lib.rs') === activeFile));
  }

  function selectFile(fname, opts = {}) {
    if (currentFiles[fname] === undefined) return;
    if (activeFile !== fname) {
      activeFile = fname;
      cmEditor?.switchFile(fname, currentFiles[fname] ?? '');
      syncActiveDiagnostics();
    }
    renderFileTabs();
    if (!opts.skipFollow && pinnedVariantIdx == null && playground && variants.length) {
      const fileIdx = variants.findIndex((v) => (v.source_file || 'lib.rs') === fname);
      if (fileIdx >= 0 && (variants[activeVariantIdx]?.source_file || 'lib.rs') !== fname) {
        selectVariant(fileIdx);
      } else {
        renderVariantStrip();
      }
    } else {
      renderVariantStrip();
    }
  }

  cmEditor = createMirvmEditor({
    parent: editorHost,
    doc: currentFiles[activeFile] || '',
    fileKey: activeFile,
    dark: siteDark,
    getCatalog: () => catalog,
    getLivePalette: () => livePalette,
    onChange: (nextCode, fileKey) => {
      const target = fileKey || activeFile;
      currentFiles[target] = nextCode;
      updateStudioLink();
      if (autoSync && playground) {
        scheduleCompile(280);
      }
    },
    onCompile: () => compileNow(true),
    onColorPick: (info) => openColorPopover(info),
    onScrub: (nextCode) => {
      currentFiles[activeFile] = nextCode;
      updateStudioLink();
      if (playground) scheduleCompile(35);
    },
  });
  renderFileTabs();

  function updateStudioLink() {
    const preset = SHOWCASE_PRESETS[activePresetIdx];
    const baseFiles = preset.files;
    const isModified = Object.keys(currentFiles).some((k) => currentFiles[k] !== baseFiles[k]);
    if (!isModified) {
      studioLink.href = `/playground/?preset=${encodeURIComponent(preset.id)}`;
    } else {
      const payload = isCurrentMultiFile()
        ? { preset: preset.id, files: currentFiles, activeFile }
        : { preset: preset.id, code: currentFiles['lib.rs'] || '' };
      const hash = encodeShareHash(payload);
      studioLink.href = `/playground/#${hash}`;
    }
  }
  updateStudioLink();

  function syncToolbarState() {
    autoBtn.classList.toggle('is-live', autoSync);
    autoBtn.setAttribute('aria-pressed', autoSync ? 'true' : 'false');
    autoBtn.title = autoSync ? t('autoOn') : t('autoOff');
    autoBtn.querySelector('.ls-sync-icon').innerHTML = autoSync ? ICONS.pause : ICONS.play;

    themeBtn.innerHTML = previewDark ? ICONS.moon : ICONS.sun;
    playBtn.innerHTML = paused ? ICONS.play : ICONS.pause;
    playBtn.classList.toggle('is-active', paused);
    slowBtn.classList.toggle('is-active', slowMo);
    slowBtn.setAttribute('aria-pressed', slowMo ? 'true' : 'false');
    xrayBtn.classList.toggle('is-active', xrayActive);
    xrayBtn.setAttribute('aria-pressed', xrayActive ? 'true' : 'false');
    d3Btn.classList.toggle('is-active', d3Active);
    d3Btn.setAttribute('aria-pressed', d3Active ? 'true' : 'false');
  }

  function updateFooterMetrics() {
    statusDot.className = `ls-status-dot ${compileError ? 'is-err' : playground ? 'is-ok' : ''}`;
    if (compileError) {
      metricsText.textContent = `${t('compileErr')} · ${formatKb(mirxBytes)}`;
    } else if (playground) {
      const us = frameUs > 0 ? `${Math.round(frameUs)} µs/f` : `${Math.round(lastCompileMs)} ms`;
      metricsText.textContent = `${formatKb(mirxBytes)} .mirx · ${us} · ${nodeCount} ${t('nodes')}`;
    } else {
      metricsText.textContent = 'mircc + mirvm';
    }
  }

  function refreshLivePalette() {
    if (!playground) return;
    try {
      livePalette = JSON.parse(playground.active_theme_palette_json());
    } catch {
      livePalette = null;
    }
  }

  function applyCanvasSize(w, h) {
    viewportW = clamp(Math.round(w || 500), 180, 620);
    viewportH = clamp(Math.round(h || 300), 160, 420);
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const pw = Math.round(viewportW * dpr);
    const ph = Math.round(viewportH * dpr);
    if (canvas.width !== pw || canvas.height !== ph) {
      canvas.width = pw;
      canvas.height = ph;
    }
    canvasBox.style.width = `min(${viewportW}px, 100%)`;
    canvasBox.style.aspectRatio = `${viewportW} / ${viewportH}`;
    canvasBox.style.height = 'auto';
    xraySvg.setAttribute('viewBox', `0 0 ${viewportW} ${viewportH}`);
  }

  function renderVariantStrip() {
    variantStrip.innerHTML = '';
    if (!variants.length) {
      variantStrip.hidden = true;
      return;
    }
    variantStrip.hidden = false;
    const multi = isCurrentMultiFile();
    let displayFile = null;
    let items = variants.map((v, idx) => ({ v, idx }));
    if (multi) {
      if (pinnedVariantIdx != null && variants[pinnedVariantIdx]) {
        displayFile = variants[pinnedVariantIdx].source_file || 'lib.rs';
      } else {
        const activeMatches = items.filter((it) => (it.v.source_file || 'lib.rs') === activeFile);
        displayFile = activeMatches.length
          ? activeFile
          : (variants[activeVariantIdx]?.source_file || variants[0]?.source_file || 'lib.rs');
      }
      const filtered = items.filter((it) => (it.v.source_file || 'lib.rs') === displayFile);
      if (filtered.length) items = filtered;
      variantStrip.append(
        el('span', {
          class: `ls-variant-source${pinnedVariantIdx != null ? ' is-pinned' : ''}`,
          text: displayFile,
        }),
      );
    }
    items.forEach(({ v, idx }) => {
      const btn = el('button', {
        type: 'button',
        role: 'tab',
        class: `ls-variant-tab${idx === activeVariantIdx ? ' is-active' : ''}`,
        'aria-selected': idx === activeVariantIdx ? 'true' : 'false',
        onClick: () => selectVariant(idx),
      }, [
        el('span', { text: v.name || `Preview ${idx + 1}` }),
        el('small', { text: `${v.width}×${v.height}` }),
      ]);
      variantStrip.append(btn);
    });
    if (multi) {
      const pinBtn = el('button', {
        type: 'button',
        class: `ls-pin-btn${pinnedVariantIdx != null ? ' is-active' : ''}`,
        title: pinnedVariantIdx != null ? t('unpinTip') : t('pinTip'),
        'aria-pressed': pinnedVariantIdx != null ? 'true' : 'false',
        html: ICONS.pin,
        onClick: () => {
          if (pinnedVariantIdx != null) {
            pinnedVariantIdx = null;
            const fileIdx = variants.findIndex((v) => (v.source_file || 'lib.rs') === activeFile);
            if (fileIdx >= 0 && fileIdx !== activeVariantIdx) {
              selectVariant(fileIdx);
              return;
            }
          } else {
            pinnedVariantIdx = activeVariantIdx;
          }
          renderVariantStrip();
        },
      });
      variantStrip.append(pinBtn);
    }
  }

  function selectVariant(idx) {
    if (!playground || !variants[idx]) return;
    activeVariantIdx = idx;
    const v = variants[idx];
    applyCanvasSize(v.width, v.height);
    if (v.theme === 'light') previewDark = false;
    else if (v.theme === 'dark') previewDark = true;
    hasExplicitPreviewTheme = true;
    saveLandingPrefs({ previewDark });
    playground.select_preview(idx);
    playground.set_dark(previewDark);
    refreshLivePalette();
    cmEditor?.refreshSwatches();
    renderVariantStrip();
    syncToolbarState();
    setTimeout(() => refreshLayoutTree(), 60);
  }

  function scheduleCompile(delayMs) {
    clearTimeout(debounceTimer);
    debounceTimer = setTimeout(() => compileNow(false), delayMs);
  }

  function compileNow(userTriggered) {
    clearTimeout(debounceTimer);
    if (!playground) return;
    const preset = SHOWCASE_PRESETS[activePresetIdx];
    let report = null;
    try {
      const raw = isCurrentMultiFile() && typeof playground.compile_and_reload_project === 'function'
        ? playground.compile_and_reload_project(JSON.stringify(currentFiles), preset.theme || 'minimal')
        : playground.compile_and_reload(currentFiles['lib.rs'] || '', preset.theme || 'minimal');
      report = JSON.parse(raw);
    } catch (err) {
      compileError = String(err);
      updateFooterMetrics();
      return;
    }

    lastCompileMs = report.elapsed_ms || 0;
    if (report.ok) {
      compileError = null;
      lastDiagnostics = [];
      mirxBytes = report.mirx_bytes || 0;
      cmEditor?.setDiagnostics([]);
      diagTray.hidden = true;
      diagTray.innerHTML = '';
      renderFileTabs();

      const nextVariants = Array.isArray(report.previews) ? report.previews : [];
      const changedCount = nextVariants.length !== variants.length;
      variants = nextVariants;
      if (pinnedVariantIdx != null && !variants[pinnedVariantIdx]) {
        pinnedVariantIdx = null;
      }
      if (variants.length) {
        if (activeVariantIdx >= variants.length || changedCount) {
          const fileIdx = variants.findIndex((v) => (v.source_file || 'lib.rs') === activeFile);
          activeVariantIdx = fileIdx >= 0 ? fileIdx : 0;
        }
        const v = variants[activeVariantIdx];
        applyCanvasSize(v.width, v.height);
        if (userTriggered || changedCount) {
          if (!hasExplicitPreviewTheme) {
            if (v.theme === 'light') previewDark = false;
            else if (v.theme === 'dark') previewDark = true;
          }
          playground.select_preview(activeVariantIdx);
          playground.set_dark(previewDark);
        }
      }
      renderVariantStrip();
      refreshLivePalette();
      cmEditor?.refreshSwatches();
      syncToolbarState();
      refreshStats();
      refreshLayoutTree();
    } else {
      compileError = report.error || 'Compilation failed';
      const diags = Array.isArray(report.diagnostics) ? report.diagnostics : [];
      lastDiagnostics = diags;
      syncActiveDiagnostics();
      renderFileTabs();
      renderDiagnostics(diags, compileError);
      updateFooterMetrics();
    }
  }

  function renderDiagnostics(diags, fallbackMsg) {
    diagTray.innerHTML = '';
    const items = diags.length
      ? diags.slice(0, 3)
      : [{ file: activeFile, line: 1, col: 1, message: fallbackMsg }];
    items.forEach((d) => {
      const loc = isCurrentMultiFile() && d.file
        ? `${d.file}:L${d.line || 1}:${d.col || 1}`
        : `L${d.line || 1}:${d.col || 1}`;
      const row = el('button', {
        type: 'button',
        class: 'ls-diag-row',
        onClick: () => {
          if (d.file && currentFiles[d.file] !== undefined) {
            selectFile(d.file, { skipFollow: true });
          }
          cmEditor?.jumpToLine(d.line || 1, d.col || 1);
        },
      }, [
        el('span', { class: 'ls-diag-loc', text: loc }),
        el('span', { class: 'ls-diag-msg', text: d.message || fallbackMsg }),
      ]);
      diagTray.append(row);
    });
    diagTray.hidden = false;
  }

  function refreshStats() {
    if (!playground) return;
    try {
      const s = JSON.parse(playground.frame_stats_json());
      frameUs = s.last_frame_us || 0;
      nodeCount = s.entity_count || 0;
      updateFooterMetrics();
    } catch {}
  }

  function refreshLayoutTree() {
    if (!playground) return;
    try {
      const parsed = JSON.parse(playground.layout_tree_json());
      layoutNodes = Array.isArray(parsed)
        ? parsed
        : Array.isArray(parsed?.nodes)
          ? parsed.nodes
          : [];
    } catch {
      layoutNodes = [];
    }
    if (xrayActive) renderXrayOverlay();
    if (d3Active) render3DLayers();
  }

  // ── 2D X-Ray Wireframe Overlay ───────────────────────────────────────
  function renderXrayOverlay() {
    xraySvg.innerHTML = '';
    if (!xrayActive || !layoutNodes.length) return;
    const ns = 'http://www.w3.org/2000/svg';
    const sorted = [...layoutNodes]
      .filter((n) => n.w > 1 && n.h > 1)
      .sort((a, b) => (a.depth ?? 0) - (b.depth ?? 0));

    for (const node of sorted) {
      const color = DEPTH_PALETTE[(node.depth ?? 0) % DEPTH_PALETTE.length];
      const rect = document.createElementNS(ns, 'rect');
      rect.setAttribute('x', String(node.x));
      rect.setAttribute('y', String(node.y));
      rect.setAttribute('width', String(node.w));
      rect.setAttribute('height', String(node.h));
      rect.setAttribute('fill', hoveredNode?.entity === node.entity ? `${color}33` : 'transparent');
      rect.setAttribute('stroke', color);
      rect.setAttribute('stroke-width', hoveredNode?.entity === node.entity ? '1.8' : '0.9');
      rect.setAttribute('stroke-opacity', hoveredNode?.entity === node.entity ? '1' : '0.68');
      rect.style.cursor = 'pointer';
      rect.addEventListener('mouseenter', () => {
        hoveredNode = node;
        showInspectReadout(node);
        renderXrayOverlay();
      });
      rect.addEventListener('mouseleave', () => {
        hoveredNode = null;
        inspectReadout.hidden = true;
        renderXrayOverlay();
      });
      rect.addEventListener('click', (e) => {
        e.stopPropagation();
        jumpToNodeSource(node);
      });
      xraySvg.appendChild(rect);
    }
  }

  // ── 3D Exploded Layer Inspector (uinspy-style) ───────────────────────
  function apply3DCamera() {
    const areaW = stageArea.clientWidth || viewportW;
    const fit3D = Math.min(1, (areaW - 56) / Math.max(viewportW, 1));
    d3Scene.style.transform = `scale(${(d3Zoom * fit3D).toFixed(3)}) rotateX(${d3RotX.toFixed(1)}deg) rotateZ(${d3RotY.toFixed(1)}deg)`;
  }

  function render3DLayers() {
    if (!d3Active) return;
    d3Scene.innerHTML = '';
    d3Scene.style.width = `${viewportW}px`;
    d3Scene.style.height = `${viewportH}px`;
    apply3DCamera();

    // Base live pixel snapshot plate at z = 0
    let dataUrl = '';
    try {
      dataUrl = canvas.toDataURL('image/png');
    } catch {}
    const basePlate = el('div', { class: 'ls-3d-base' });
    if (dataUrl) {
      basePlate.style.backgroundImage = `url("${dataUrl}")`;
    }
    d3Scene.append(basePlate);

    const visible = layoutNodes.filter((n) => n.w > 2 && n.h > 2 && (n.depth ?? 0) >= 1);
    for (const node of visible) {
      const depth = node.depth ?? 1;
      const color = DEPTH_PALETTE[depth % DEPTH_PALETTE.length];
      const z = depth * d3Spread;
      const layer = el('div', {
        class: `ls-3d-layer${hoveredNode?.entity === node.entity ? ' is-hover' : ''}`,
      });
      layer.style.left = `${node.x}px`;
      layer.style.top = `${node.y}px`;
      layer.style.width = `${node.w}px`;
      layer.style.height = `${node.h}px`;
      layer.style.transform = `translateZ(${z}px)`;
      layer.style.borderColor = color;
      layer.style.background = `${color}16`;

      const tag = node.id ? `${node.kind} #${node.id}` : node.kind;
      if (node.w >= 54 && node.h >= 18) {
        layer.append(el('span', { class: 'ls-3d-tag', text: tag }));
      }
      layer.addEventListener('mouseenter', () => {
        hoveredNode = node;
        showInspectReadout(node);
        layer.classList.add('is-hover');
      });
      layer.addEventListener('mouseleave', () => {
        hoveredNode = null;
        inspectReadout.hidden = true;
        layer.classList.remove('is-hover');
      });
      layer.addEventListener('click', (e) => {
        e.stopPropagation();
        jumpToNodeSource(node);
      });
      d3Scene.append(layer);
    }
  }

  // Orbit drag & zoom on 3D viewport
  let d3Dragging = false;
  let d3Moved = false;
  let d3StartX = 0;
  let d3StartY = 0;
  let d3StartRotX = d3RotX;
  let d3StartRotY = d3RotY;

  d3Viewport.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    d3Dragging = true;
    d3Moved = false;
    d3StartX = e.clientX;
    d3StartY = e.clientY;
    d3StartRotX = d3RotX;
    d3StartRotY = d3RotY;
  });
  window.addEventListener('pointermove', (e) => {
    if (!d3Dragging) return;
    const dx = e.clientX - d3StartX;
    const dy = e.clientY - d3StartY;
    if (Math.abs(dx) + Math.abs(dy) > 3) d3Moved = true;
    d3RotY = clamp(d3StartRotY - dx * 0.45, -85, 85);
    d3RotX = clamp(d3StartRotX - dy * 0.4, 8, 82);
    apply3DCamera();
  });
  window.addEventListener('pointerup', () => {
    d3Dragging = false;
  });
  d3Viewport.addEventListener('wheel', (e) => {
    if (!d3Active) return;
    e.preventDefault();
    d3Zoom = clamp(d3Zoom - e.deltaY * 0.001, 0.45, 1.55);
    apply3DCamera();
  }, { passive: false });

  function showInspectReadout(node) {
    const label = node.id ? `${node.kind} #${node.id}` : node.kind;
    const comps = Array.isArray(node.components)
      ? node.components.filter((c) => !c.internal).map((c) => c.name).slice(0, 3).join(' · ')
      : '';
    inspectReadout.textContent = `${label} · ${Math.round(node.w)}×${Math.round(node.h)}${comps ? ` · ${comps}` : ''}`;
    inspectReadout.hidden = false;
  }

  function jumpToNodeSource(node) {
    if (d3Moved) return;
    const loc = findSourceLocationForWidget(currentFiles, node, layoutNodes, activeFile);
    if (loc && cmEditor) {
      selectFile(loc.file, { skipFollow: true });
      cmEditor.jumpToLine(loc.line, 1);
    }
  }

  function syncInspectMode() {
    xraySvg.toggleAttribute('hidden', !xrayActive);
    d3Viewport.hidden = !d3Active;
    d3Hud.hidden = !d3Active;
    canvasBox.classList.toggle('is-hidden-for-3d', d3Active);
    if (!xrayActive && !d3Active) {
      hoveredNode = null;
      inspectReadout.hidden = true;
    } else {
      refreshLayoutTree();
    }
    syncToolbarState();
  }

  // ── Preset Switching & Reset ─────────────────────────────────────────
  function selectPreset(idx) {
    if (idx < 0 || idx >= SHOWCASE_PRESETS.length) return;
    activePresetIdx = idx;
    const preset = SHOWCASE_PRESETS[idx];
    saveLandingPrefs({ presetId: preset.id });
    currentFiles = { ...preset.files };
    activeFile = Object.keys(currentFiles)[0] || 'lib.rs';
    activeVariantIdx = 0;
    pinnedVariantIdx = null;
    lastDiagnostics = [];
    cmEditor?.resetFiles(activeFile, currentFiles[activeFile] || '');
    renderFileTabs();
    presetButtons.forEach((btn, i) => {
      btn.classList.toggle('is-active', i === idx);
      btn.setAttribute('aria-selected', i === idx ? 'true' : 'false');
    });
    updateStudioLink();
    if (playground) {
      compileNow(true);
    }
  }

  function resetPreset() {
    const preset = SHOWCASE_PRESETS[activePresetIdx];
    currentFiles = { ...preset.files };
    activeFile = Object.keys(currentFiles)[0] || 'lib.rs';
    pinnedVariantIdx = null;
    lastDiagnostics = [];
    cmEditor?.resetFiles(activeFile, currentFiles[activeFile] || '');
    renderFileTabs();
    playground?.reset_theme_tokens?.();
    updateStudioLink();
    if (playground) compileNow(true);
  }

  // ── Animation Loop ───────────────────────────────────────────────────
  function tickFrame() {
    rafId = 0;
    if (destroyed || !playground || !isVisible) return;
    try {
      playground.tick();
    } catch {}
    rafId = requestAnimationFrame(tickFrame);
  }

  function startLoop() {
    if (!rafId && playground && isVisible && !destroyed) {
      rafId = requestAnimationFrame(tickFrame);
    }
  }

  // ── Lazy WASM Boot ───────────────────────────────────────────────────
  async function bootRuntime() {
    if (booted || destroyed) return;
    booted = true;
    try {
      const mod = await loadPlaygroundWasm();
      if (destroyed) return;
      try {
        catalog = JSON.parse(mod.MirvmPlayground.api_catalog_json());
      } catch {
        catalog = null;
      }
      applyCanvasSize(500, 300);
      playground = new mod.MirvmPlayground(canvas, previewDark);
      playground.set_locale(lang === 'zh');
      compileNow(true);
      bootMask.hidden = true;
      startLoop();
      statsTimer = setInterval(() => {
        if (isVisible && playground) {
          refreshStats();
          if (xrayActive) refreshLayoutTree();
        }
      }, 650);
    } catch (err) {
      bootMask.innerHTML = '';
      bootMask.append(el('span', { class: 'ls-boot-err', text: `${t('bootError')} (${err?.message || err})` }));
    }
  }

  const io = new IntersectionObserver(
    (entries) => {
      const entry = entries[0];
      if (!entry) return;
      isVisible = entry.isIntersecting;
      if (isVisible) {
        if (!booted) bootRuntime();
        else startLoop();
      } else if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
    },
    { rootMargin: '500px 0px' },
  );
  io.observe(shell);

  // ── Sync Theme & Language With Main Website ──────────────────────────
  function syncThemeFromHost() {
    const nextDark = getSiteThemeDark();
    if (nextDark === siteDark) return;
    siteDark = nextDark;
    cmEditor?.setDark(siteDark);
    previewDark = siteDark;
    hasExplicitPreviewTheme = true;
    saveLandingPrefs({ previewDark });
    if (playground) {
      playground.set_dark(previewDark);
      refreshLivePalette();
      cmEditor?.refreshSwatches();
    }
    syncToolbarState();
  }

  const themeObserver = new MutationObserver(() => syncThemeFromHost());
  themeObserver.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-theme', 'class'],
  });

  function syncLanguageFromHost() {
    const nextLang = getSiteLang();
    if (nextLang === lang) return;
    lang = nextLang;
    presetButtons.forEach((btn, i) => {
      btn.textContent = SHOWCASE_PRESETS[i].label[lang];
    });
    reloadLabel.textContent = t('reload');
    resetBtn.title = t('reset');
    resetBtn.setAttribute('aria-label', t('reset'));
    studioLabel.textContent = t('studio');
    themeBtn.title = t('themeTip');
    xrayBtn.title = t('xrayTip');
    d3Btn.title = t('d3Tip');
    playBtn.title = t('playTip');
    slowBtn.title = t('slowTip');
    stepBtn.title = t('stepTip');
    hintText.textContent = t('hint');
    d3SpreadLabel.textContent = t('spread');
    d3ResetBtn.textContent = t('resetCam');
    colorTextInput.placeholder = t('colorPlaceholder');
    colorApplyBtn.textContent = t('apply');
    playground?.set_locale(lang === 'zh');
    syncToolbarState();
    updateFooterMetrics();
  }

  document.addEventListener('mirui-language-change', syncLanguageFromHost);
  syncToolbarState();

  return {
    destroy() {
      destroyed = true;
      if (rafId) cancelAnimationFrame(rafId);
      clearTimeout(debounceTimer);
      clearInterval(statsTimer);
      io.disconnect();
      themeObserver.disconnect();
      document.removeEventListener('pointerdown', onDocPointerDown);
      document.removeEventListener('mirui-language-change', syncLanguageFromHost);
      cmEditor?.destroy();
      try {
        playground?.free?.();
      } catch {}
    },
  };
}

// Auto-mount if `#live-studio-root` exists on the page
if (typeof document !== 'undefined') {
  const autoMount = () => {
    const target = document.getElementById('live-studio-root');
    if (target && !target.dataset.lsMounted) {
      target.dataset.lsMounted = '1';
      window.__miruiLiveStudio = mountLandingLiveStudio(target);
    }
  };
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', autoMount, { once: true });
  } else {
    autoMount();
  }
}
