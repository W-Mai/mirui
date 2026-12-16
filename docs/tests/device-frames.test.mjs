import { expect, test } from 'bun:test';
import { DEVICE_FRAMES, fitDevice } from '../.vitepress/theme/device-frames.js';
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
  const { free, esp32, watch, handheld, bar } = DEVICE_FRAMES;
  expect(fitDevice(free, 240, 263)).toBe(1);
  expect(fitDevice(watch, 600, 203)).toBe(0.5);
  expect(fitDevice(esp32, 600, 600)).toBe(esp32.maxScale);
  expect(fitDevice(handheld, 0, 0)).toBe(1);
  for (const frame of [esp32, watch, handheld, bar]) {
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
