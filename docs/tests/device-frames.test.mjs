import { expect, test } from 'bun:test';
import { DEVICE_FRAMES, buildLiveDeviceFrame, fitDevice } from '../.vitepress/theme/device-frames.js';
import { loadStudioPrefs, saveStudioPrefs } from '../.vitepress/theme/mirvm-studio.js';
import { canvasPoint } from '../.vitepress/theme/preview-frame.js';

test('each selectable screen can be restored, including the development board', () => {
  let raw;
  const storage = { getItem: () => raw, setItem: (_, value) => { raw = value; } };
  for (const deviceFrame of Object.keys(DEVICE_FRAMES)) {
    saveStudioPrefs({ deviceFrame }, storage);
    expect(loadStudioPrefs(storage).deviceFrame).toBe(deviceFrame);
  }
  saveStudioPrefs({ deviceFrame: 'unknown' }, storage);
  expect(loadStudioPrefs(storage).deviceFrame).toBeUndefined();
});

test('fit accounts for the full casing, watch straps and controls without resizing the VM', () => {
  const { free, esp32, watch, squircle, vrunway, hrunway, handheld, bar } = DEVICE_FRAMES;
  expect(fitDevice(free, 240, 263)).toBe(1);
  expect(fitDevice(watch, 600, 203)).toBe(0.5);
  expect(fitDevice(esp32, 600, 600)).toBe(esp32.maxScale);
  expect(fitDevice(handheld, 0, 0)).toBe(1);
  for (const frame of [esp32, watch, squircle, vrunway, hrunway, handheld, bar]) {
    const [top, right, bottom, left] = frame.inset;
    const [x, y] = frame.clearance;
    for (const [w, h] of [[240, 263], [512, 758], [960, 180]]) {
      const scale = fitDevice(frame, w, h);
      expect(scale).toBeGreaterThan(0);
      expect((frame.w + left + right + x * 2) * scale).toBeLessThanOrEqual(w + 1e-6);
      expect((frame.h + top + bottom + y * 2) * scale).toBeLessThanOrEqual(h + 1e-6);
    }
  }
});

test('picking uses logical canvas coordinates at any visual zoom', () => {
  const canvas = { clientWidth: 128, clientHeight: 96 };
  for (const zoom of [0.375, 1, 1.75]) {
    canvas.getBoundingClientRect = () => ({ left: 10, top: 20, width: 128 * zoom, height: 96 * zoom });
    expect(canvasPoint(canvas, 10 + 56 * zoom, 20 + 63 * zoom))
      .toEqual({ x: 56, y: 63, width: 128, height: 96 });
  }
  canvas.getBoundingClientRect = () => ({ width: 0, height: 96 });
  expect(canvasPoint(canvas, 0, 0)).toBeNull();
});

test('renderMode preference persists valid values and rejects unknown ones', () => {
  let raw;
  const storage = { getItem: () => raw, setItem: (_, value) => { raw = value; } };
  for (const renderMode of ['web', 'sw:rgba8888', 'sw:rgb888', 'sw:rgb565', 'sw:rgb565_swapped']) {
    saveStudioPrefs({ renderMode }, storage);
    expect(loadStudioPrefs(storage).renderMode).toBe(renderMode);
  }
  saveStudioPrefs({ renderMode: 'sw:bogus' }, storage);
  expect(loadStudioPrefs(storage).renderMode).toBeUndefined();
});

test('buildLiveDeviceFrame maps parametric and preset device shells cleanly', () => {
  expect(buildLiveDeviceFrame(null, null, '')).toBeNull();
  const display = {
    w: 240,
    h: 240,
    scaleQ8: 512,
    scale: 2,
    physicalW: 480,
    physicalH: 480,
    colorFormat: 3,
    colorFormatLabel: 'RGB565',
    safeInsets: [11, 11, 11, 11],
    screenRadius: 34,
    screenInsets: [1, 1, 1, 1],
  };
  const parametric = buildLiveDeviceFrame(display, {
    kind: 5,
    bezel_insets: [12, 12, 12, 12],
    housing_radius: 36,
    ring_width: 7,
    housing_rgba: [232, 228, 216, 255],
    accent_rgba: [48, 52, 60, 255],
    fittings: 3,
  }, 'HiDPI Square DevKit');
  expect(parametric.visualKind).toBe('parametric');
  expect(parametric.scaleTag).toBe('2x');
  expect(parametric.scaleQ8).toBe(512);
  expect(parametric.colorFormatLabel).toBe('RGB565');
  expect(parametric.renderMode).toBe('sw:rgb565');
  expect(parametric.screen).toBe(34);
  expect(parametric.screenInsets).toEqual([1, 1, 1, 1]);
  expect(parametric.housingCss).toBe('rgb(232, 228, 216)');
  expect(parametric.accentCss).toBe('rgb(48, 52, 60)');
  expect(fitDevice(parametric, 400, 400)).toBeGreaterThan(0);

  const watch = buildLiveDeviceFrame(display, { kind: 2 }, 'Watch');
  expect(watch.visualKind).toBe('watch');
  expect(watch.screen).toBe(34);
  expect(watch.screenInsets).toEqual([1, 1, 1, 1]);
});
