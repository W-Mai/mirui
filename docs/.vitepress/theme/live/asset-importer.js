/**
 * Generic client-side asset import, classification, media transcoding, and
 * canonical `mirvm.toml` manifest editing for mirui Studio.
 *
 * Zero hardware or board special-casing: every media type maps cleanly onto
 * canonical `.mirx` chunks (`IMAGE`, `VECTOR`, `FONT`, `FRAMES`, `AUDIO`) or
 * generic `[assets.ext.<name>]` extension chunks.
 */

export const ACCEPTED_ASSET_EXTENSIONS = [
  '.mirx',
  '.png',
  '.jpg',
  '.jpeg',
  '.webp',
  '.bmp',
  '.gif',
  '.avif',
  '.ico',
  '.jfif',
  '.svg',
  '.wav',
  '.mp3',
  '.ogg',
  '.flac',
  '.m4a',
  '.aac',
  '.ttf',
  '.otf',
];

export const ACCEPTED_ASSET_INPUT_ATTR = ACCEPTED_ASSET_EXTENSIONS.join(',');

const IMAGE_EXTS = new Set(['png', 'jpg', 'jpeg', 'webp', 'bmp', 'gif', 'avif', 'ico', 'jfif']);
const AUDIO_EXTS = new Set(['wav', 'mp3', 'ogg', 'flac', 'm4a', 'aac']);
const VECTOR_EXTS = new Set(['svg']);
const FONT_EXTS = new Set(['ttf', 'otf']);
const TEXT_EXTS = new Set(['rs', 'toml', 'txt', 'md']);

export const MAX_IMAGE_EDGE = 2048;
export const DEFAULT_AUDIO_TARGET_RATE = 24_000;
export const DEFAULT_FONT_PX_SIZE = 16;

export function sanitizeAssetIdent(name) {
  const up = String(name || 'asset')
    .toUpperCase()
    .replace(/[^A-Z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return /^[0-9]/.test(up) ? `_${up}` : (up || 'ASSET');
}

export function sanitizeAssetStem(name) {
  const clean = String(name || 'asset')
    .replace(/^.*[\\/]/, '')
    .replace(/\.[^.]+$/, '')
    .toLowerCase()
    .replace(/[^a-z0-9_]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return /^[0-9]/.test(clean) ? `_${clean}` : (clean || 'asset');
}

export function sanitizeAssetMod(kind) {
  const clean = String(kind || 'ext')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');
  return /^[0-9]/.test(clean) ? `_${clean}` : (clean || 'ext');
}

/**
 * Classify a dropped or selected file by extension.
 * Returns one of: `'mrapi' | 'mirx' | 'image' | 'audio' | 'svg' | 'font' | 'text' | 'unsupported'`.
 */
export function classifyImportFile(fileName) {
  const raw = String(fileName || '').trim();
  const dot = raw.lastIndexOf('.');
  if (dot < 0) return 'text';
  const ext = raw.slice(dot + 1).toLowerCase();
  if (ext === 'mrapi') return 'mrapi';
  if (ext === 'mirx') return 'mirx';
  if (IMAGE_EXTS.has(ext)) return 'image';
  if (AUDIO_EXTS.has(ext)) return 'audio';
  if (VECTOR_EXTS.has(ext)) return 'svg';
  if (FONT_EXTS.has(ext)) return 'font';
  if (TEXT_EXTS.has(ext)) return 'text';
  return 'unsupported';
}

/**
 * Map a `MirxInspectInfo.detected_kind` string onto its canonical `mirvm.toml`
 * `[assets.<section>.<name>]` table and generated `assets::<module>::<CONST>` path.
 */
export function canonicalAssetRoute(detectedKind) {
  switch (String(detectedKind || '').toLowerCase()) {
    case 'image':
      return { canonical: true, section: 'images', module: 'images', kind: 'image' };
    case 'vector':
      return { canonical: true, section: 'vectors', module: 'vectors', kind: 'vector' };
    case 'font':
      return { canonical: true, section: 'fonts', module: 'fonts', kind: 'font' };
    case 'frames':
      return { canonical: true, section: 'frames', module: 'frames', kind: 'frames' };
    case 'audio':
      return { canonical: true, section: 'audio', module: 'audio', kind: 'audio' };
    default: {
      const kind = String(detectedKind || 'ext').trim() || 'ext';
      return { canonical: false, section: 'ext', module: sanitizeAssetMod(kind), kind };
    }
  }
}

export function formatAssetConstExpr(kind, name) {
  const route = canonicalAssetRoute(kind);
  return `assets::${route.module}::${sanitizeAssetIdent(name)}`;
}

export function formatAssetTomlHeader(kind, name) {
  const route = canonicalAssetRoute(kind);
  if (route.canonical) {
    return `[assets.${route.section}.${name}]`;
  }
  return `[assets.ext.${name}]`;
}

/**
 * Build the exact canonical `mirvm.toml` stanza for an imported `.mirx` asset.
 */
export function formatManifestAssetStanza({ name, kind, path, fontSize = DEFAULT_FONT_PX_SIZE }) {
  const route = canonicalAssetRoute(kind);
  if (route.canonical) {
    if (route.section === 'fonts') {
      const sz = Math.max(6, Math.min(96, Math.round(Number(fontSize) || DEFAULT_FONT_PX_SIZE)));
      return `\n[assets.fonts.${name}]\nmirx = "${path}"\nsize = ${sz}\n`;
    }
    return `\n[assets.${route.section}.${name}]\nmirx = "${path}"\n`;
  }
  return `\n[assets.ext.${name}]\nkind = "${route.kind}"\nmirx = "${path}"\n`;
}

const CANONICAL_SECTION_TO_KIND = {
  images: 'image',
  vectors: 'vector',
  fonts: 'font',
  frames: 'frames',
  audio: 'audio',
};

/**
 * Parse all canonical `[assets.images|vectors|fonts|frames|audio.*]` and
 * `[assets.ext.*]` declarations from `mirvm.toml`.
 */
export function parseManifestAssets(tomlText) {
  if (!tomlText) return [];
  const entries = [];
  let current = null;
  for (const rawLine of tomlText.split('\n')) {
    const line = rawLine.replace(/#.*$/, '').trim();
    if (!line) continue;
    const sec = line.match(/^\[([^\]]+)\]$/);
    if (sec) {
      const header = sec[1].trim();
      current = null;
      if (header.startsWith('assets.ext.')) {
        const name = header.slice('assets.ext.'.length).trim();
        if (name) {
          current = { name, section: 'ext', kind: '', path: '', size: null };
          entries.push(current);
        }
      } else if (header.startsWith('assets.')) {
        const rest = header.slice('assets.'.length);
        const dot = rest.indexOf('.');
        if (dot > 0) {
          const section = rest.slice(0, dot).trim();
          const name = rest.slice(dot + 1).trim();
          const kind = CANONICAL_SECTION_TO_KIND[section];
          if (kind && name) {
            current = { name, section, kind, path: '', size: null };
            entries.push(current);
          }
        }
      }
      continue;
    }
    if (!current) continue;
    const eq = line.indexOf('=');
    if (eq < 0) continue;
    const k = line.slice(0, eq).trim();
    const rawVal = line.slice(eq + 1).trim();
    const v = rawVal.replace(/^"|"$/g, '');
    if (k === 'kind') current.kind = v;
    else if (k === 'mirx') current.path = v.replace(/^\.\//, '');
    else if (k === 'size') {
      const parsed = Number.parseInt(rawVal, 10);
      if (Number.isFinite(parsed) && parsed > 0) current.size = parsed;
    }
  }
  return entries.filter(e => e.path);
}

/**
 * Remove any `[assets.*.<name>]` stanza whose `mirx = "..."` points to `targetPath`.
 */
export function removeAssetFromManifestToml(tomlText, targetPath) {
  if (typeof tomlText !== 'string' || !targetPath) return tomlText;
  const targetNorm = targetPath.replace(/^\.\//, '');
  const lines = tomlText.split('\n');
  const blocks = [];
  let cur = { header: null, lines: [] };
  for (const line of lines) {
    const trimmed = line.trim();
    const sec = trimmed.match(/^\[([^\]]+)\]$/);
    if (sec) {
      blocks.push(cur);
      cur = { header: sec[1].trim(), lines: [line] };
    } else {
      cur.lines.push(line);
    }
  }
  blocks.push(cur);

  let removed = false;
  const kept = blocks.filter(b => {
    if (!b.header || !b.header.startsWith('assets.')) return true;
    const matchesPath = b.lines.some(l => {
      const m = l.replace(/#.*$/, '').trim().match(/^mirx\s*=\s*"([^"]+)"$/);
      return m && m[1].replace(/^\.\//, '') === targetNorm;
    });
    if (matchesPath) {
      removed = true;
      return false;
    }
    return true;
  });
  if (!removed) return tomlText;
  return `${kept.map(b => b.lines.join('\n')).join('\n').replace(/\n{3,}/g, '\n\n').trimEnd()}\n`;
}

/**
 * Resolve the target MIRX `ColorFormat` string from the active Studio render mode.
 * E.g. `'sw:rgb565_swapped'` -> `'rgb565_swapped'`, `'web'` -> `'rgba8888'`.
 */
export function targetImageFormatFromRenderMode(renderMode) {
  const raw = String(renderMode || '').trim().toLowerCase();
  if (raw.startsWith('sw:')) {
    const fmt = raw.slice(3);
    if (['rgba8888', 'bgra8888', 'rgb888', 'rgb565', 'rgb565_swapped'].includes(fmt)) {
      return fmt;
    }
  }
  return 'rgba8888';
}

/**
 * Deterministically resample WebAudio float channel buffers (`-1.0..=1.0`) to
 * interleaved signed 16-bit PCM (`Int16Array`), downmixing >2 channels to stereo
 * and capping sample rate at `targetRate` (default 24 kHz) for MCU flash economy.
 */
export function resampleFloatChannelsToPcm16(channels, srcRate, targetRate = DEFAULT_AUDIO_TARGET_RATE) {
  if (!Array.isArray(channels) || channels.length === 0 || !channels[0]?.length) {
    throw new Error('decoded audio buffer contains no samples');
  }
  const srcFrames = channels[0].length;
  const outChannels = channels.length >= 2 ? 2 : 1;
  const clampedSrcRate = Math.max(1, Math.round(Number(srcRate) || targetRate));
  const clampedTarget = Math.max(8_000, Math.round(Number(targetRate) || DEFAULT_AUDIO_TARGET_RATE));
  const outRate = Math.max(8_000, Math.min(clampedSrcRate, clampedTarget));
  const outFrames = Math.max(1, Math.round((srcFrames * outRate) / clampedSrcRate));
  const pcm = new Int16Array(outFrames * outChannels);

  const clampSample = v => {
    const s = Math.max(-1, Math.min(1, Number.isFinite(v) ? v : 0));
    return s < 0 ? Math.round(s * 32768) : Math.round(s * 32767);
  };

  for (let i = 0; i < outFrames; i++) {
    const pos = outFrames > 1 ? (i * (srcFrames - 1)) / (outFrames - 1) : 0;
    const idx = Math.floor(pos);
    const next = Math.min(srcFrames - 1, idx + 1);
    const frac = pos - idx;
    if (outChannels === 1) {
      const chBuf = channels[0];
      const a = chBuf[idx] || 0;
      const b = chBuf[next] || 0;
      pcm[i] = clampSample(a + (b - a) * frac);
    } else if (channels.length === 2) {
      for (let c = 0; c < 2; c++) {
        const chBuf = channels[c] || channels[0];
        const a = chBuf[idx] || 0;
        const b = chBuf[next] || 0;
        pcm[i * 2 + c] = clampSample(a + (b - a) * frac);
      }
    } else {
      // Mix >2 surround channels cleanly into stereo (even -> L, odd -> R, center split equally).
      let accL = 0;
      let accR = 0;
      let countL = 0;
      let countR = 0;
      for (let c = 0; c < channels.length; c++) {
        const chBuf = channels[c];
        const v = (chBuf[idx] || 0) + ((chBuf[next] || 0) - (chBuf[idx] || 0)) * frac;
        if (c === 2) {
          accL += v * 0.707;
          accR += v * 0.707;
          countL += 0.707;
          countR += 0.707;
        } else if (c % 2 === 0) {
          accL += v;
          countL += 1;
        } else {
          accR += v;
          countR += 1;
        }
      }
      pcm[i * 2] = clampSample(countL > 0 ? accL / countL : 0);
      pcm[i * 2 + 1] = clampSample(countR > 0 ? accR / countR : 0);
    }
  }
  return { pcm, channels: outChannels, sampleRate: outRate };
}

function clampImageDimensions(srcW, srcH, maxEdge = MAX_IMAGE_EDGE) {
  const maxDim = Math.max(srcW, srcH);
  if (maxDim <= maxEdge) {
    return { width: srcW, height: srcH, resizedFrom: null };
  }
  const scale = maxEdge / maxDim;
  return {
    width: Math.max(1, Math.round(srcW * scale)),
    height: Math.max(1, Math.round(srcH * scale)),
    resizedFrom: { width: srcW, height: srcH },
  };
}

function rasterizeSourceToRgba(source, srcW, srcH, maxEdge = MAX_IMAGE_EDGE) {
  const { width, height, resizedFrom } = clampImageDimensions(srcW, srcH, maxEdge);
  let ctx;
  if (typeof OffscreenCanvas === 'function') {
    const oc = new OffscreenCanvas(width, height);
    ctx = oc.getContext('2d');
  } else {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    ctx = canvas.getContext('2d');
  }
  if (!ctx) throw new Error('2D canvas context unavailable for image import');
  ctx.imageSmoothingEnabled = true;
  ctx.imageSmoothingQuality = 'high';
  ctx.drawImage(source, 0, 0, width, height);
  const imgData = ctx.getImageData(0, 0, width, height);
  return {
    width,
    height,
    resizedFrom,
    rgba: new Uint8Array(imgData.data.buffer, imgData.data.byteOffset, imgData.data.byteLength),
  };
}

async function decodeImageViaHtmlImage(file, maxEdge = MAX_IMAGE_EDGE) {
  if (typeof Image !== 'function' || typeof URL?.createObjectURL !== 'function') {
    throw new Error('browser image decoding is unavailable');
  }
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise((resolve, reject) => {
      const el = new Image();
      el.onload = () => resolve(el);
      el.onerror = () => reject(new Error(`failed to decode image ${file?.name || ''}`));
      el.src = url;
    });
    const w = img.naturalWidth || img.width;
    const h = img.naturalHeight || img.height;
    if (!w || !h) throw new Error('decoded image has zero dimensions');
    return rasterizeSourceToRgba(img, w, h, maxEdge);
  } finally {
    URL.revokeObjectURL(url);
  }
}

async function decodeImageFileToRgba(file, maxEdge = MAX_IMAGE_EDGE) {
  if (typeof createImageBitmap === 'function') {
    try {
      const bitmap = await createImageBitmap(file);
      try {
        return rasterizeSourceToRgba(bitmap, bitmap.width, bitmap.height, maxEdge);
      } finally {
        bitmap.close?.();
      }
    } catch {
      return decodeImageViaHtmlImage(file, maxEdge);
    }
  }
  return decodeImageViaHtmlImage(file, maxEdge);
}

async function decodeAudioFileToPcm16(file, targetRate = DEFAULT_AUDIO_TARGET_RATE) {
  const AudioCtx = globalThis.AudioContext || globalThis.webkitAudioContext;
  if (typeof AudioCtx !== 'function') {
    throw new Error('WebAudio `AudioContext` is unavailable for audio transcoding');
  }
  const arrayBuf = await file.arrayBuffer();
  const ctx = new AudioCtx();
  try {
    const decoded = await ctx.decodeAudioData(arrayBuf.slice(0));
    const channels = [];
    const chCount = Math.max(1, decoded.numberOfChannels);
    for (let c = 0; c < chCount; c++) {
      channels.push(decoded.getChannelData(c));
    }
    return resampleFloatChannelsToPcm16(channels, decoded.sampleRate, targetRate);
  } finally {
    await ctx.close?.().catch(() => {});
  }
}

/**
 * Convert any supported raw media or `.mirx` file into canonical `.mirx` bytes
 * ready for `playground.put_virtual_asset(path, bytes)` and `mirvm.toml` registration.
 */
export async function importMediaFileToMirx(
  file,
  {
    wasmClass,
    renderMode = 'web',
    fontSize = DEFAULT_FONT_PX_SIZE,
    fontCharset = '',
    audioTargetRate = DEFAULT_AUDIO_TARGET_RATE,
  } = {},
) {
  const kind = classifyImportFile(file?.name);
  const stem = sanitizeAssetStem(file?.name);
  const outFileName = `${stem}.mirx`;

  if (kind === 'mirx') {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const rawName = (file.name || 'asset.mirx')
      .replace(/^.*[\\/]/, '')
      .replace(/[^a-zA-Z0-9._-]/g, '_');
    return {
      fileName: rawName.toLowerCase().endsWith('.mirx') ? rawName : `${rawName}.mirx`,
      stem: sanitizeAssetStem(rawName),
      bytes,
      sourceKind: 'mirx',
      fontSize: null,
    };
  }

  if (kind === 'image') {
    if (typeof wasmClass?.encode_image_mirx !== 'function') {
      throw new Error('WASM image encoder (`encode_image_mirx`) is not loaded');
    }
    const { width, height, rgba, resizedFrom } = await decodeImageFileToRgba(file);
    const fmt = targetImageFormatFromRenderMode(renderMode);
    const bytes = new Uint8Array(wasmClass.encode_image_mirx(rgba, width, height, fmt));
    return {
      fileName: outFileName,
      stem,
      bytes,
      sourceKind: 'image',
      fontSize: null,
      width,
      height,
      resizedFrom,
    };
  }

  if (kind === 'audio') {
    if (typeof wasmClass?.encode_audio_qoa_mirx !== 'function') {
      throw new Error('WASM QOA audio encoder (`encode_audio_qoa_mirx`) is not loaded');
    }
    const { pcm, channels, sampleRate } = await decodeAudioFileToPcm16(file, audioTargetRate);
    const bytes = new Uint8Array(wasmClass.encode_audio_qoa_mirx(pcm, channels, sampleRate));
    return { fileName: outFileName, stem, bytes, sourceKind: 'audio', fontSize: null };
  }

  if (kind === 'svg') {
    if (typeof wasmClass?.encode_svg_vector_mirx !== 'function') {
      throw new Error('WASM SVG vector compiler (`encode_svg_vector_mirx`) is not loaded');
    }
    const svgText = await file.text();
    const bytes = new Uint8Array(wasmClass.encode_svg_vector_mirx(svgText));
    return { fileName: outFileName, stem, bytes, sourceKind: 'vector', fontSize: null };
  }

  if (kind === 'font') {
    if (typeof wasmClass?.encode_ttf_font_mirx !== 'function') {
      throw new Error('WASM font baker (`encode_ttf_font_mirx`) is not loaded');
    }
    const raw = new Uint8Array(await file.arrayBuffer());
    const px = Math.max(6, Math.min(96, Math.round(Number(fontSize) || DEFAULT_FONT_PX_SIZE)));
    const bytes = new Uint8Array(wasmClass.encode_ttf_font_mirx(raw, px, String(fontCharset || '')));
    return { fileName: outFileName, stem, bytes, sourceKind: 'font', fontSize: px };
  }

  throw new Error(`unsupported media file type: ${file?.name || 'unknown'}`);
}
