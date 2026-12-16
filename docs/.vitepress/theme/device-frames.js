// Dimensions are logical screen pixels. The casing and its overhang never enter VM layout.
// Insets are ordered like CSS padding, clearance includes hardware outside the body.
export const DEVICE_FRAMES = {
  free: {
    en: 'Free size (drag bottom-right handle)', zh: '自由尺寸（拖动右下角手柄缩放）',
    inset: [0, 0, 0, 0], radius: 12, screen: 12, ring: 0,
  },
  esp32: {
    en: 'ESP32-C3 · ST7735', zh: 'ESP32-C3 · ST7735',
    w: 128, h: 128, inset: [16, 14, 54, 14], radius: 9, screen: 1, ring: 4,
    clearance: [0, 6], maxScale: 1.75,
  },
  watch: {
    en: 'Round watch', zh: '圆形表盘',
    w: 240, h: 240, inset: [21, 21, 21, 21], radius: 141, screen: 120, ring: 5,
    clearance: [8, 62], maxScale: 1.25,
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
  if (!frame.w || width <= 0 || height <= 0) return 1;
  const [top, right, bottom, left] = frame.inset;
  const [x, y] = frame.clearance;
  return Math.min(frame.maxScale,
    width / (frame.w + left + right + x * 2),
    height / (frame.h + top + bottom + y * 2));
}
