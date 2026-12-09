/**
 * Multi-color-space conversion & universal color string parser for MirvmColorPicker.
 * Supports HEX (#rgb / #rrggbb / #rrggbbaa), RGB/RGBA, HSL/HSLA, HSV/HSB, OKLCH,
 * and Rust `Color::rgb(...)` / `Color::rgba(...)` / `Color::hex(0x...)` literals.
 */

export function clamp(v, min, max) {
  return Math.max(min, Math.min(max, v));
}

export function rgbToHex({ r, g, b, a = 255 }) {
  const rr = clamp(Math.round(r), 0, 255).toString(16).padStart(2, '0');
  const gg = clamp(Math.round(g), 0, 255).toString(16).padStart(2, '0');
  const bb = clamp(Math.round(b), 0, 255).toString(16).padStart(2, '0');
  const aa = clamp(Math.round(a), 0, 255);
  if (aa < 255) {
    return `#${rr}${gg}${bb}${aa.toString(16).padStart(2, '0')}`;
  }
  return `#${rr}${gg}${bb}`;
}

export function rgbToHsv({ r, g, b, a = 255 }) {
  const rn = clamp(r, 0, 255) / 255;
  const gn = clamp(g, 0, 255) / 255;
  const bn = clamp(b, 0, 255) / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const d = max - min;
  let h = 0;
  if (d !== 0) {
    if (max === rn) h = 60 * (((gn - bn) / d) % 6);
    else if (max === gn) h = 60 * ((bn - rn) / d + 2);
    else h = 60 * ((rn - gn) / d + 4);
  }
  if (h < 0) h += 360;
  const s = max === 0 ? 0 : (d / max) * 100;
  const v = max * 100;
  return { h, s, v, a };
}

export function hsvToRgb({ h, s, v, a = 255 }) {
  const hn = ((h % 360) + 360) % 360;
  const sn = clamp(s, 0, 100) / 100;
  const vn = clamp(v, 0, 100) / 100;
  const c = vn * sn;
  const x = c * (1 - Math.abs(((hn / 60) % 2) - 1));
  const m = vn - c;
  let r1 = 0; let g1 = 0; let b1 = 0;
  if (hn < 60) { r1 = c; g1 = x; }
  else if (hn < 120) { r1 = x; g1 = c; }
  else if (hn < 180) { g1 = c; b1 = x; }
  else if (hn < 240) { g1 = x; b1 = c; }
  else if (hn < 300) { r1 = x; b1 = c; }
  else { r1 = c; b1 = x; }
  return {
    r: Math.round((r1 + m) * 255),
    g: Math.round((g1 + m) * 255),
    b: Math.round((b1 + m) * 255),
    a: clamp(Math.round(a), 0, 255),
  };
}

export function rgbToHsl({ r, g, b, a = 255 }) {
  const rn = clamp(r, 0, 255) / 255;
  const gn = clamp(g, 0, 255) / 255;
  const bn = clamp(b, 0, 255) / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const d = max - min;
  const l = (max + min) / 2;
  let h = 0;
  let s = 0;
  if (d !== 0) {
    s = d / (1 - Math.abs(2 * l - 1));
    if (max === rn) h = 60 * (((gn - bn) / d) % 6);
    else if (max === gn) h = 60 * ((bn - rn) / d + 2);
    else h = 60 * ((rn - gn) / d + 4);
  }
  if (h < 0) h += 360;
  return { h, s: s * 100, l: l * 100, a };
}

export function hslToRgb({ h, s, l, a = 255 }) {
  const hn = ((h % 360) + 360) % 360;
  const sn = clamp(s, 0, 100) / 100;
  const ln = clamp(l, 0, 100) / 100;
  const c = (1 - Math.abs(2 * ln - 1)) * sn;
  const x = c * (1 - Math.abs(((hn / 60) % 2) - 1));
  const m = ln - c / 2;
  let r1 = 0; let g1 = 0; let b1 = 0;
  if (hn < 60) { r1 = c; g1 = x; }
  else if (hn < 120) { r1 = x; g1 = c; }
  else if (hn < 180) { g1 = c; b1 = x; }
  else if (hn < 240) { g1 = x; b1 = c; }
  else if (hn < 300) { r1 = x; b1 = c; }
  else { r1 = c; b1 = x; }
  return {
    r: Math.round((r1 + m) * 255),
    g: Math.round((g1 + m) * 255),
    b: Math.round((b1 + m) * 255),
    a: clamp(Math.round(a), 0, 255),
  };
}

function srgbToLinear(c) {
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

function linearToSrgb(c) {
  const clamped = clamp(c, 0, 1);
  return clamped <= 0.0031308
    ? 12.92 * clamped
    : 1.055 * Math.pow(clamped, 1 / 2.4) - 0.055;
}

export function rgbToOklch({ r, g, b, a = 255 }) {
  const lr = srgbToLinear(clamp(r, 0, 255) / 255);
  const lg = srgbToLinear(clamp(g, 0, 255) / 255);
  const lb = srgbToLinear(clamp(b, 0, 255) / 255);

  const l = Math.cbrt(0.4122214708 * lr + 0.5363325363 * lg + 0.0514459929 * lb);
  const m = Math.cbrt(0.2119034982 * lr + 0.6806995451 * lg + 0.1073969566 * lb);
  const s = Math.cbrt(0.0883024619 * lr + 0.2817188376 * lg + 0.6299787005 * lb);

  const L = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;

  const C = Math.hypot(A, B);
  let H = (Math.atan2(B, A) * 180) / Math.PI;
  if (H < 0) H += 360;
  return { L: clamp(L, 0, 1), C, H: C < 1e-4 ? 0 : H, a };
}

export function oklchToRgb({ L, C, H, a = 255 }) {
  const hRad = (((H % 360) + 360) % 360) * (Math.PI / 180);
  const okA = C * Math.cos(hRad);
  const okB = C * Math.sin(hRad);

  const l_ = L + 0.3963377774 * okA + 0.2158037573 * okB;
  const m_ = L - 0.1055613458 * okA - 0.0638541728 * okB;
  const s_ = L - 0.0894841775 * okA - 1.2914855480 * okB;

  const l = l_ * l_ * l_;
  const m = m_ * m_ * m_;
  const s = s_ * s_ * s_;

  const lr = +4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s;
  const lg = -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s;
  const lb = -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s;

  return {
    r: Math.round(linearToSrgb(lr) * 255),
    g: Math.round(linearToSrgb(lg) * 255),
    b: Math.round(linearToSrgb(lb) * 255),
    a: clamp(Math.round(a), 0, 255),
  };
}

function parseAlpha(token) {
  if (token == null || token === '') return 255;
  const t = String(token).trim();
  if (t.endsWith('%')) {
    const p = parseFloat(t);
    return Number.isFinite(p) ? clamp(Math.round((p / 100) * 255), 0, 255) : 255;
  }
  const n = parseFloat(t);
  if (!Number.isFinite(n)) return 255;
  return n <= 1 && t.includes('.') ? clamp(Math.round(n * 255), 0, 255) : clamp(Math.round(n), 0, 255);
}

/**
 * Parse virtually any color string into `{ r, g, b, a }` (0..255):
 * - `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `0xRRGGBB`
 * - `rgb(r, g, b)` / `rgba(r, g, b, a)` / `Color::rgb(...)` / `Color::rgba(...)`
 * - `hsl(h, s%, l%)` / `hsla(...)`
 * - `hsv(h, s%, v%)` / `hsb(...)`
 * - `oklch(L C H [/ a])`
 */
export function parseAnyColor(input) {
  if (!input || typeof input !== 'string') return null;
  const s = input.trim();

  // 1. Hex (#rgb, #rgba, #rrggbb, #rrggbbaa) or 0xRRGGBB / Color::hex(0x...)
  const hexMatch = s.match(/^(?:Color::hex\(\s*)?(?:#|0x)([0-9a-fA-F]{3,8})(?:\s*\))?$/);
  if (hexMatch) {
    const h = hexMatch[1];
    if (h.length === 3 || h.length === 4) {
      const r = parseInt(h[0] + h[0], 16);
      const g = parseInt(h[1] + h[1], 16);
      const b = parseInt(h[2] + h[2], 16);
      const a = h.length === 4 ? parseInt(h[3] + h[3], 16) : 255;
      return { r, g, b, a };
    }
    if (h.length === 6 || h.length === 8) {
      const r = parseInt(h.slice(0, 2), 16);
      const g = parseInt(h.slice(2, 4), 16);
      const b = parseInt(h.slice(4, 6), 16);
      const a = h.length === 8 ? parseInt(h.slice(6, 8), 16) : 255;
      return { r, g, b, a };
    }
  }

  // 2. rgb(...) / rgba(...) / Color::rgb(...) / Color::rgba(...)
  const rgbMatch = s.match(/^(?:Color::)?rgba?\(\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*([0-9.]+)(?:\s*[,/]\s*([0-9.%]+))?\s*\)$/i);
  if (rgbMatch) {
    return {
      r: clamp(Math.round(Number(rgbMatch[1])), 0, 255),
      g: clamp(Math.round(Number(rgbMatch[2])), 0, 255),
      b: clamp(Math.round(Number(rgbMatch[3])), 0, 255),
      a: parseAlpha(rgbMatch[4]),
    };
  }

  // 3. hsl(...) / hsla(...)
  const hslMatch = s.match(/^hsla?\(\s*(-?[0-9.]+)(?:deg)?\s*[,\s]\s*([0-9.]+)%?\s*[,\s]\s*([0-9.]+)%?(?:\s*[,/]\s*([0-9.%]+))?\s*\)$/i);
  if (hslMatch) {
    return hslToRgb({
      h: Number(hslMatch[1]),
      s: Number(hslMatch[2]),
      l: Number(hslMatch[3]),
      a: parseAlpha(hslMatch[4]),
    });
  }

  // 4. hsv(...) / hsb(...)
  const hsvMatch = s.match(/^hs[vb]a?\(\s*(-?[0-9.]+)(?:deg)?\s*[,\s]\s*([0-9.]+)%?\s*[,\s]\s*([0-9.]+)%?(?:\s*[,/]\s*([0-9.%]+))?\s*\)$/i);
  if (hsvMatch) {
    return hsvToRgb({
      h: Number(hsvMatch[1]),
      s: Number(hsvMatch[2]),
      v: Number(hsvMatch[3]),
      a: parseAlpha(hsvMatch[4]),
    });
  }

  // 5. oklch(L C H [/ a])
  const oklchMatch = s.match(/^oklch\(\s*([0-9.]+)(%?)\s*[,\s]\s*([0-9.]+)\s*[,\s]\s*(-?[0-9.]+)(?:deg)?(?:\s*[,/]\s*([0-9.%]+))?\s*\)$/i);
  if (oklchMatch) {
    const rawL = Number(oklchMatch[1]);
    const L = oklchMatch[2] === '%' || rawL > 1 ? rawL / 100 : rawL;
    return oklchToRgb({
      L: clamp(L, 0, 1),
      C: clamp(Number(oklchMatch[3]), 0, 0.5),
      H: Number(oklchMatch[4]),
      a: parseAlpha(oklchMatch[5]),
    });
  }

  return null;
}

/** Format an RGBA color as a valid mirui Rust color expression. */
export function formatRustColor({ r, g, b, a = 255 }) {
  const rr = clamp(Math.round(r), 0, 255);
  const gg = clamp(Math.round(g), 0, 255);
  const bb = clamp(Math.round(b), 0, 255);
  const aa = clamp(Math.round(a), 0, 255);
  if (aa < 255) return `Color::rgba(${rr}, ${gg}, ${bb}, ${aa})`;
  return `Color::rgb(${rr}, ${gg}, ${bb})`;
}
