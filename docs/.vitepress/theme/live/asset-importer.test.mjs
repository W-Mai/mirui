import test from 'node:test';
import assert from 'node:assert/strict';

import {
  canonicalAssetRoute,
  classifyImportFile,
  formatAssetConstExpr,
  formatManifestAssetStanza,
  importMediaFileToMirx,
  parseManifestAssets,
  removeAssetFromManifestToml,
  resampleFloatChannelsToPcm16,
  targetImageFormatFromRenderMode,
} from './asset-importer.js';

test('classifyImportFile routes every supported media, extension, and source type', () => {
  assert.equal(classifyImportFile('device.mrapi'), 'mrapi');
  assert.equal(classifyImportFile('sprite.mirx'), 'mirx');
  assert.equal(classifyImportFile('hero.PNG'), 'image');
  assert.equal(classifyImportFile('photo.webp'), 'image');
  assert.equal(classifyImportFile('anim.gif'), 'image');
  assert.equal(classifyImportFile('modern.avif'), 'image');
  assert.equal(classifyImportFile('chime.wav'), 'audio');
  assert.equal(classifyImportFile('bgm.mp3'), 'audio');
  assert.equal(classifyImportFile('icon.svg'), 'svg');
  assert.equal(classifyImportFile('Inter.ttf'), 'font');
  assert.equal(classifyImportFile('JetBrains.otf'), 'font');
  assert.equal(classifyImportFile('panel.rs'), 'text');
  assert.equal(classifyImportFile('mirvm.toml'), 'text');
  assert.equal(classifyImportFile('archive.zip'), 'unsupported');
});

test('canonicalAssetRoute and stanza formatting cover all canonical sections plus ext', () => {
  assert.deepEqual(canonicalAssetRoute('image'), {
    canonical: true,
    section: 'images',
    module: 'images',
    kind: 'image',
  });
  assert.deepEqual(canonicalAssetRoute('audio'), {
    canonical: true,
    section: 'audio',
    module: 'audio',
    kind: 'audio',
  });
  assert.deepEqual(canonicalAssetRoute('sprite-stack'), {
    canonical: false,
    section: 'ext',
    module: 'sprite_stack',
    kind: 'sprite-stack',
  });

  assert.equal(formatAssetConstExpr('audio', 'chime'), 'assets::audio::CHIME');
  assert.equal(formatAssetConstExpr('sprite-stack', 'jet'), 'assets::sprite_stack::JET');

  assert.equal(
    formatManifestAssetStanza({ name: 'chime', kind: 'audio', path: 'assets/chime.mirx' }),
    '\n[assets.audio.chime]\nmirx = "assets/chime.mirx"\n',
  );
  assert.equal(
    formatManifestAssetStanza({ name: 'ui', kind: 'font', path: 'assets/ui.mirx', fontSize: 18 }),
    '\n[assets.fonts.ui]\nmirx = "assets/ui.mirx"\nsize = 18\n',
  );
  assert.equal(
    formatManifestAssetStanza({ name: 'jet', kind: 'sprite-stack', path: 'assets/jet.mirx' }),
    '\n[assets.ext.jet]\nkind = "sprite-stack"\nmirx = "assets/jet.mirx"\n',
  );
});

test('parseManifestAssets and removeAssetFromManifestToml handle canonical and ext sections cleanly', () => {
  const toml = `
[module]
entry = "lib.rs"

[assets.images.hero]
mirx = "assets/hero.mirx"

[assets.fonts.sans]
mirx = "assets/sans.mirx"
size = 18

[assets.audio.chime]
mirx = "assets/chime.mirx"

[assets.ext.jet]
kind = "sprite-stack"
mirx = "assets/jet.mirx"
`;
  const parsed = parseManifestAssets(toml);
  assert.equal(parsed.length, 4);
  assert.deepEqual(
    parsed.map(p => [p.section, p.kind, p.name, p.path, p.size]),
    [
      ['images', 'image', 'hero', 'assets/hero.mirx', null],
      ['fonts', 'font', 'sans', 'assets/sans.mirx', 18],
      ['audio', 'audio', 'chime', 'assets/chime.mirx', null],
      ['ext', 'sprite-stack', 'jet', 'assets/jet.mirx', null],
    ],
  );

  const afterRemove = removeAssetFromManifestToml(toml, 'assets/chime.mirx');
  assert.equal(afterRemove.includes('assets.audio.chime'), false);
  assert.equal(afterRemove.includes('assets.images.hero'), true);
  assert.equal(afterRemove.includes('assets.ext.jet'), true);
});

test('resampleFloatChannelsToPcm16 caps sample rate and converts float PCM accurately', () => {
  const srcRate = 48_000;
  const srcFrames = 480;
  const ch0 = new Float32Array(srcFrames);
  for (let i = 0; i < srcFrames; i++) {
    ch0[i] = Math.sin((2 * Math.PI * 1000 * i) / srcRate) * 0.5;
  }
  const { pcm, channels, sampleRate } = resampleFloatChannelsToPcm16([ch0], srcRate, 24_000);
  assert.equal(channels, 1);
  assert.equal(sampleRate, 24_000);
  assert.equal(pcm.length, 240);
  const peak = pcm.reduce((m, v) => Math.max(m, Math.abs(v)), 0);
  assert.ok(peak > 15_000 && peak < 17_000, `unexpected peak ${peak}`);

  // Low sample rates (< 8 kHz) upsample to 8 kHz QOA minimum; >2 channels downmix to stereo.
  const low = resampleFloatChannelsToPcm16([new Float32Array(40).fill(0.25)], 4_000, 24_000);
  assert.equal(low.sampleRate, 8_000);
  assert.equal(low.channels, 1);

  const surround = resampleFloatChannelsToPcm16(
    [
      new Float32Array(16).fill(0.0),
      new Float32Array(16).fill(0.0),
      new Float32Array(16).fill(0.8), // center channel must contribute to both L and R
    ],
    24_000,
    24_000,
  );
  assert.equal(surround.channels, 2);
  assert.ok(surround.pcm[0] > 4_000 && surround.pcm[1] > 4_000);
});

test('targetImageFormatFromRenderMode derives format without board hardcoding', () => {
  assert.equal(targetImageFormatFromRenderMode('web'), 'rgba8888');
  assert.equal(targetImageFormatFromRenderMode('sw:rgb565_swapped'), 'rgb565_swapped');
  assert.equal(targetImageFormatFromRenderMode('sw:rgb565'), 'rgb565');
  assert.equal(targetImageFormatFromRenderMode('sw:bgra8888'), 'bgra8888');
});

test('importMediaFileToMirx routes SVG and TTF files through WASM bakers', async () => {
  const mockWasm = {
    encode_svg_vector_mirx(svg) {
      assert.ok(svg.includes('<svg'));
      return new Uint8Array([0x4d, 0x49, 0x52, 0x58, 1]);
    },
    encode_ttf_font_mirx(raw, px, charset) {
      assert.equal(raw.length, 4);
      assert.equal(px, 20);
      assert.equal(charset, 'AB');
      return new Uint8Array([0x4d, 0x49, 0x52, 0x58, 2]);
    },
  };
  const svgFile = {
    name: 'Bolt Icon.svg',
    async text() {
      return '<svg><path d="M0 0 L10 10"/></svg>';
    },
  };
  const svgOut = await importMediaFileToMirx(svgFile, { wasmClass: mockWasm });
  assert.equal(svgOut.fileName, 'bolt_icon.mirx');
  assert.equal(svgOut.sourceKind, 'vector');
  assert.deepEqual(Array.from(svgOut.bytes), [0x4d, 0x49, 0x52, 0x58, 1]);

  const ttfFile = {
    name: 'Mono-Regular.ttf',
    async arrayBuffer() {
      return new Uint8Array([1, 2, 3, 4]).buffer;
    },
  };
  const ttfOut = await importMediaFileToMirx(ttfFile, {
    wasmClass: mockWasm,
    fontSize: 20,
    fontCharset: 'AB',
  });
  assert.equal(ttfOut.fileName, 'mono_regular.mirx');
  assert.equal(ttfOut.sourceKind, 'font');
  assert.equal(ttfOut.fontSize, 20);
  assert.deepEqual(Array.from(ttfOut.bytes), [0x4d, 0x49, 0x52, 0x58, 2]);
});
