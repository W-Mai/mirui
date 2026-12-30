import { COLOR_FORMAT, colorFormatLabel } from './live/wire.js';

// Dimensions are logical screen pixels. The casing and its overhang never enter VM layout.
// Insets are ordered like CSS padding, clearance includes hardware outside the body.
export const DEVICE_FRAMES = {
  free: {
    en: 'Free size (drag bottom-right handle)', zh: '自由尺寸（拖动右下角手柄缩放）',
    inset: [0, 0, 0, 0], radius: 12, screen: 12, ring: 0,
  },
  esp32: {
    en: 'Development board', zh: '开发板',
    w: 128, h: 128, inset: [16, 14, 54, 14], radius: 9, screen: 1, ring: 4,
    clearance: [0, 6], maxScale: 1.75,
  },
  watch: {
    en: 'Round watch', zh: '圆形表盘',
    w: 240, h: 240, inset: [21, 21, 21, 21], radius: 141, screen: 120, ring: 5,
    safeInsets: [35, 35, 35, 35],
    clearance: [8, 62], maxScale: 1.25,
  },
  squircle: {
    en: 'Rounded square', zh: '方圆 AMOLED',
    w: 240, h: 240, inset: [14, 14, 14, 14], radius: 42, screen: 28, ring: 4,
    safeInsets: [8, 8, 8, 8],
    clearance: [6, 6], maxScale: 1.4,
  },
  vrunway: {
    en: 'Vertical pill band', zh: '竖向跑道屏',
    w: 200, h: 360, inset: [16, 14, 16, 14], radius: 114, screen: 100, ring: 4,
    safeInsets: [47, 16, 47, 16],
    clearance: [6, 12], maxScale: 1.15,
  },
  hrunway: {
    en: 'Horizontal pill bar', zh: '横向跑道屏',
    w: 360, h: 180, inset: [14, 16, 14, 16], radius: 104, screen: 90, ring: 4,
    safeInsets: [12, 45, 12, 45],
    clearance: [10, 6], maxScale: 1.2,
  },
  handheld: {
    en: 'Handheld', zh: '掌机',
    w: 320, h: 240, inset: [19, 78, 19, 78], radius: 39, screen: 5, ring: 7,
    clearance: [0, 5], maxScale: 1.1,
  },
  bar: {
    en: 'Wide bar display', zh: '车载条形屏',
    w: 480, h: 160, inset: [15, 32, 15, 32], radius: 25, screen: 9, ring: 5,
    clearance: [0, 4], maxScale: 1.1,
  },
};

export function fitDevice(frame, width, height) {
  if (!frame?.w || width <= 0 || height <= 0) return 1;
  const [top, right, bottom, left] = frame.inset;
  const [x, y] = frame.clearance || [0, 0];
  return Math.min(frame.maxScale || 1.5,
    width / (frame.w + left + right + x * 2),
    height / (frame.h + top + bottom + y * 2));
}

const PRESET_BY_SHELL_KIND = {
  1: 'esp32',
  2: 'watch',
  3: 'handheld',
  4: 'bar',
};

function rgbaToCss(rgba) {
  if (!Array.isArray(rgba) || rgba.length !== 4 || !rgba[3]) return null;
  const [r, g, b, a] = rgba;
  return a === 255 ? `rgb(${r}, ${g}, ${b})` : `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(3)})`;
}

export const RENDER_MODE_OPTIONS = [
  { id: 'web', label: 'Canvas 2D', en: 'Canvas 2D (Browser)', zh: 'Canvas 2D（浏览器）' },
  { id: 'sw:rgba8888', label: 'SW RGBA8888', en: 'SwRenderer RGBA8888 (32-bit)', zh: 'SwRenderer RGBA8888（32 位）' },
  { id: 'sw:bgra8888', label: 'SW BGRA8888', en: 'SwRenderer BGRA8888 (32-bit)', zh: 'SwRenderer BGRA8888（32 位）' },
  { id: 'sw:rgb888', label: 'SW RGB888', en: 'SwRenderer RGB888 (24-bit)', zh: 'SwRenderer RGB888（24 位）' },
  { id: 'sw:rgb565', label: 'SW RGB565', en: 'SwRenderer RGB565 (16-bit)', zh: 'SwRenderer RGB565（16 位）' },
  { id: 'sw:rgb565_swapped', label: 'SW RGB565-BE', en: 'SwRenderer RGB565-BE (16-bit)', zh: 'SwRenderer RGB565-BE（16 位）' },
];

const RENDER_MODE_BY_COLOR_FORMAT = {
  [COLOR_FORMAT.RGBA8888]: 'sw:rgba8888',
  [COLOR_FORMAT.BGRA8888]: 'sw:bgra8888',
  [COLOR_FORMAT.RGB888]: 'sw:rgb888',
  [COLOR_FORMAT.RGB565]: 'sw:rgb565',
  [COLOR_FORMAT.RGB565_SWAPPED]: 'sw:rgb565_swapped',
};

export function renderModeForColorFormat(code) {
  return RENDER_MODE_BY_COLOR_FORMAT[code] || 'sw:rgba8888';
}

// Build a dynamic device frame descriptor from a connected `mirui-live` device's
// `Welcome` display + shell telemetry.
export function buildLiveDeviceFrame(display, shell, deviceName = '') {
  if (!display || !display.w || !display.h) return null;
  const label = (deviceName || '').trim();
  const scale = Number(display.scale) || 1;
  const scaleQ8 = Number.isInteger(display.scaleQ8) && display.scaleQ8 > 0
    ? display.scaleQ8
    : Math.max(256, Math.round(scale * 256));
  const scaleTag = Number.isInteger(scale) ? `${scale}x` : `${Number(scale.toFixed(2))}x`;
  const colorFormat = Number.isInteger(display.colorFormat) ? display.colorFormat : COLOR_FORMAT.RGBA8888;
  const formatLabel = display.colorFormatLabel || colorFormatLabel(colorFormat);
  const renderMode = renderModeForColorFormat(colorFormat);
  const rotation = Number.isInteger(display.rotation) && display.rotation >= 0 && display.rotation <= 3
    ? display.rotation
    : 0;
  const safeInsets = Array.isArray(display.safeInsets) && display.safeInsets.length === 4
    ? display.safeInsets
    : [0, 0, 0, 0];
  const screenRadius = Math.max(0, Number(display.screenRadius) || 0);
  const screenInsets = Array.isArray(display.screenInsets) && display.screenInsets.length === 4
    ? display.screenInsets.map((n) => Math.max(0, Number(n) || 0))
    : [0, 0, 0, 0];
  const kind = shell?.kind ?? 0;
  const presetId = PRESET_BY_SHELL_KIND[kind];
  if (presetId) {
    const base = DEVICE_FRAMES[presetId];
    const hasCustomInset = Array.isArray(shell?.bezel_insets) && shell.bezel_insets.some((n) => n > 0);
    return {
      ...base,
      en: label || base.en,
      zh: label || base.zh,
      w: display.w,
      h: display.h,
      scale,
      scaleQ8,
      scaleTag,
      physicalW: display.physicalW || Math.round(display.w * scale),
      physicalH: display.physicalH || Math.round(display.h * scale),
      colorFormat,
      colorFormatLabel: formatLabel,
      renderMode,
      rotation,
      safeInsets,
      screenInsets,
      screen: screenRadius || base.screen,
      inset: hasCustomInset ? shell.bezel_insets : base.inset,
      radius: shell?.housing_radius || base.radius,
      ring: shell?.ring_width ?? base.ring,
      housingCss: rgbaToCss(shell?.housing_rgba),
      accentCss: rgbaToCss(shell?.accent_rgba),
      fittings: Number(shell?.fittings) || 0,
      visualKind: presetId,
    };
  }
  if (kind === 5 && shell) {
    const fittings = Number(shell.fittings) || 0;
    const inset = Array.isArray(shell.bezel_insets) && shell.bezel_insets.length === 4
      ? shell.bezel_insets
      : [14, 14, 14, 14];
    const extraX = (fittings & ((1 << 1) | (1 << 2) | (1 << 3))) ? 10 : 0;
    const extraY = (fittings & ((1 << 0) | (1 << 5))) ? 8 : 0;
    return {
      en: label || 'Connected device',
      zh: label || '已连接设备',
      w: display.w,
      h: display.h,
      scale,
      scaleQ8,
      scaleTag,
      physicalW: display.physicalW || Math.round(display.w * scale),
      physicalH: display.physicalH || Math.round(display.h * scale),
      colorFormat,
      colorFormatLabel: formatLabel,
      renderMode,
      rotation,
      safeInsets,
      screenInsets,
      inset,
      radius: Number(shell.housing_radius) || Math.max(screenRadius + Math.min(...inset), 16),
      screen: screenRadius,
      ring: Number(shell.ring_width) || 0,
      housingCss: rgbaToCss(shell.housing_rgba),
      accentCss: rgbaToCss(shell.accent_rgba),
      fittings,
      clearance: [extraX, extraY],
      maxScale: 1.5,
      visualKind: 'parametric',
    };
  }
  return {
    en: label || 'Connected device',
    zh: label || '已连接设备',
    w: display.w,
    h: display.h,
    scale,
    scaleQ8,
    scaleTag,
    physicalW: display.physicalW || Math.round(display.w * scale),
    physicalH: display.physicalH || Math.round(display.h * scale),
    colorFormat,
    colorFormatLabel: formatLabel,
    renderMode,
    safeInsets,
    screenInsets,
    inset: [0, 0, 0, 0],
    radius: screenRadius,
    screen: screenRadius,
    ring: 0,
    housingCss: null,
    accentCss: null,
    fittings: 0,
    clearance: [0, 0],
    maxScale: 1.5,
    visualKind: 'screen-only',
  };
}
