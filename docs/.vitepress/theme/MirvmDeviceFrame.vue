<script setup>
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { DEVICE_FRAMES, fitDevice } from './device-frames.js';
import { SHELL_FITTINGS } from './live/wire.js';
import { mountPreviewFrame } from './preview-frame.js';

// Exact bit-for-bit RGB565 quantization LUTs matching `rgb565_pack` + `rgb565_unpack`:
// for every 8-bit channel value v in 0..=255, floor(32 * v / 255) == v >> 3 and
// floor(64 * v / 255) == v >> 2, so SVG discrete feComponentTransfer in sRGB runs on
// the browser GPU with zero CPU readback cost.
const RGB5_TABLE = Array.from({ length: 32 }, (_, k) => (((k << 3) | (k >> 2)) / 255).toFixed(5)).join(' ');
const RGB6_TABLE = Array.from({ length: 64 }, (_, k) => (((k << 2) | (k >> 4)) / 255).toFixed(5)).join(' ');
let nextFilterSeq = 0;

const props = defineProps({
  device: { type: String, required: true },
  deviceName: { type: String, default: '' },
  liveFrame: { type: Object, default: null },
  showSafeArea: Boolean,
  zh: Boolean,
});
const emit = defineEmits(['resize']);
const rgb565FilterId = `mirui-sim-rgb565-${++nextFilterSeq}`;
const space = ref(null);
const screen = ref(null);
const bounds = ref({ width: 0, height: 0 });
let detach;
let observer;

const activeFrame = computed(() => {
  if (props.device === 'live' && props.liveFrame) return props.liveFrame;
  return DEVICE_FRAMES[props.device] || DEVICE_FRAMES.free;
});

const visualDevice = computed(() => {
  if (props.device === 'live' && props.liveFrame) {
    return props.liveFrame.visualKind || 'screen-only';
  }
  return props.device;
});

const hasScreenClip = computed(() => visualDevice.value === 'watch' || (activeFrame.value.screen || 0) > 0);
const simulateRgb565 = computed(() => props.device === 'live' && Boolean(activeFrame.value.simulateRgb565));
const fittings = computed(() => Number(activeFrame.value.fittings) || 0);
const hasSafeInsets = computed(() => {
  const s = activeFrame.value.safeInsets;
  return Array.isArray(s) && s.length === 4 && s.some((n) => n > 0);
});
const safeAreaStyle = computed(() => {
  const [t = 0, r = 0, b = 0, l = 0] = activeFrame.value.safeInsets || [];
  return { top: `${t}px`, right: `${r}px`, bottom: `${b}px`, left: `${l}px` };
});

const geometry = computed(() => {
  const frame = activeFrame.value;
  const [top, , bottom] = frame.inset;
  const style = {
    '--mv-fit-divisor': 1 / fitDevice(frame, bounds.value.width, bounds.value.height),
    '--mv-center-shift': (top - bottom) / 2 + 'px',
    '--surround': frame.inset.map(n => -n + 'px').join(' '),
    '--curve': frame.radius + 'px',
    '--corner': frame.screen + 'px',
    '--ring': frame.ring + 'px',
  };
  if (frame.housingCss) style['--live-housing'] = frame.housingCss;
  if (frame.accentCss) style['--live-accent'] = frame.accentCss;
  if (simulateRgb565.value) style['--canvas-color-filter'] = `url(#${rgb565FilterId})`;
  return style;
});

onMounted(() => {
  observer = new ResizeObserver(([entry]) => { bounds.value = entry.contentRect; });
  observer.observe(space.value);
  detach = mountPreviewFrame(screen.value, props.zh, {
    minWidth: 64, minHeight: 64,
    onResize: custom => emit('resize', custom),
  });
});

watch(() => props.zh, zh => detach?.setLocale(zh));
onBeforeUnmount(() => {
  observer?.disconnect();
  detach?.();
});
</script>

<template>
  <div class="mv-device-wrap" :data-device="visualDevice" :class="{ 'has-screen-clip': hasScreenClip }">
    <svg class="mv-color-filters" width="0" height="0" aria-hidden="true" focusable="false">
      <defs>
        <filter :id="rgb565FilterId" color-interpolation-filters="sRGB">
          <feComponentTransfer>
            <feFuncR type="discrete" :tableValues="RGB5_TABLE" />
            <feFuncG type="discrete" :tableValues="RGB6_TABLE" />
            <feFuncB type="discrete" :tableValues="RGB5_TABLE" />
          </feComponentTransfer>
        </filter>
      </defs>
    </svg>
    <div ref="space" class="device-space">
      <div ref="screen" class="preview-frame mv-canvas-shell" :style="geometry">
        <!-- One chassis changes shape around the live screen. Only the fittings fade. -->
        <div class="chassis" aria-hidden="true">
          <div class="parts board">
            <i v-for="n in 4" :key="n" class="via"></i>
            <i class="contacts left"></i><i class="contacts right"></i>
            <span class="chip" dir="auto">{{ deviceName || 'MCU' }}</span><i class="led"></i>
            <i class="switch left"></i><i class="switch right"></i><i class="usb"></i>
          </div>
          <div class="parts watch">
            <i class="band upper"></i><i class="band lower"></i>
            <i class="crown"></i><i class="pusher"></i><i class="ticks"></i>
          </div>
          <div class="parts handheld">
            <i class="shoulder left"></i><i class="shoulder right"></i>
            <i class="pad"></i>
            <div class="keys"><i>X</i><i>Y</i><i>A</i><i>B</i></div>
            <i class="stick left"></i><i class="stick right"></i>
            <i class="grille left"></i><i class="grille right"></i>
          </div>
          <div class="parts bar">
            <i class="rocker"></i><i class="power"></i>
            <i class="grille left"></i><i class="grille right"></i>
            <i class="status"></i>
          </div>
          <div class="parts parametric">
            <i v-if="fittings & SHELL_FITTINGS.USB_BOTTOM" class="p-usb-bottom"></i>
            <i v-if="fittings & SHELL_FITTINGS.SIDE_BUTTON_RIGHT" class="p-btn-right"></i>
            <i v-if="fittings & SHELL_FITTINGS.SIDE_BUTTON_LEFT" class="p-btn-left"></i>
            <i v-if="fittings & SHELL_FITTINGS.CROWN_RIGHT" class="p-crown-right"></i>
            <i v-if="fittings & SHELL_FITTINGS.SPEAKER_BOTTOM" class="p-speaker-bottom"></i>
            <i v-if="fittings & SHELL_FITTINGS.TOP_BUTTON" class="p-btn-top"></i>
          </div>
        </div>
        <div class="mv-canvas-clip" :class="{ 'sim-rgb565': simulateRgb565 }">
          <slot />
          <div
            v-if="showSafeArea && hasSafeInsets"
            class="mv-safe-area-guide"
            :style="safeAreaStyle"
            aria-hidden="true"
          ></div>
        </div>
      </div>
    </div>
  </div>
</template>

<style>
/* Width, height and the divisor interpolate together. The ratio of two linear
   interpolations remains between the two fitted extents, even in a narrow pane. */
@property --mv-fit-divisor {
  syntax: "<number>";
  inherits: false;
  initial-value: 1;
}
@property --mv-center-shift {
  syntax: "<length>";
  inherits: false;
  initial-value: 0px;
}
</style>

<style scoped>
.mv-device-wrap {
  --morph: 540ms cubic-bezier(.42, 0, .18, 1);
  --housing: #dbe2eb;
  --frame-lip: #929ca9;
  --housing-edge: #687383;
  --frame-shadow: #15253138;
  --pcb: #e1e9eb;
  --contact: #af7933;
  --metal-edge: inset 0 1px 0 #ffffff45, inset 0 -1px 0 #0009, 0 1px 2px #0009;
  display: flex;
  flex: 1 1 0;
  min-height: 0;
  padding: 20px 20px 62px;
  overflow: hidden;
  transition: opacity 220ms ease, transform 240ms ease;
}
:root[data-theme="dark"] .mv-device-wrap {
  --housing: #343c49;
  --frame-lip: #111317;
  --housing-edge: #080a0e;
  --frame-shadow: #0007;
  --pcb: #101820;
  --contact: #c8a265;
}
.mv-device-wrap.mv-stage-hidden { opacity: 0; transform: scale(.96); pointer-events: none; }
.device-space {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
}
[data-device="free"] { overflow: auto; }
[data-device="free"] .device-space { align-items: safe center; }
.mv-canvas-shell {
  flex: none;
  margin: 0;
  width: var(--preview-width, 100%);
  transform: scale(calc(1 / var(--mv-fit-divisor))) translateY(var(--mv-center-shift));
  isolation: isolate;
  transition: width var(--morph), height var(--morph),
    --mv-fit-divisor var(--morph), --mv-center-shift var(--morph);
}
[data-device="free"] .mv-canvas-shell { width: min(100%, var(--preview-width, 100%)); }
.chassis {
  position: absolute;
  z-index: 0;
  inset: var(--surround);
  pointer-events: none;
  border-radius: var(--curve);
  background: var(--housing);
  box-shadow: inset 0 1px 1px #fff5, inset 0 -2px 2px #050609b0,
    0 0 0 1px var(--housing-edge), 0 5px 0 -1px var(--frame-lip), 0 18px 32px -10px var(--frame-shadow);
  transition: inset var(--morph), border-radius var(--morph),
    background-color var(--morph), box-shadow var(--morph);
}
.chassis::before {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: inherit;
  background: linear-gradient(150deg, #ffffff12, transparent 46%, #0002);
}
[data-device="free"] .chassis,
[data-device="screen-only"] .chassis { background: transparent; box-shadow: none; }
[data-device="parametric"] .chassis {
  background: var(--live-housing, var(--housing));
}
.mv-canvas-clip {
  position: relative;
  width: 100%;
  height: 100%;
  border-radius: var(--corner);
  background: #06080b;
  box-shadow: 0 0 0 var(--ring) #06080b, 0 0 0 calc(var(--ring) + 1px) #ffffff20;
  transition: border-radius var(--morph), box-shadow var(--morph);
}
[data-device="free"] .mv-canvas-clip,
[data-device="screen-only"] .mv-canvas-clip {
  background: var(--site-panel);
  box-shadow: 0 0 0 1px var(--site-rule-strong), 0 9px 24px -12px #0004;
}
/* Clip curved glass screens (round watch, rounded-square AMOLED) to the physical radius. */
.has-screen-clip:not([data-device="free"]) .mv-canvas-clip { overflow: hidden; }
.has-screen-clip:not([data-device="free"]) .mv-canvas-clip :slotted(canvas) { border-radius: 0; }
.mv-safe-area-guide {
  position: absolute;
  pointer-events: none;
  border: 1px dashed rgba(34, 197, 94, 0.72);
  border-radius: 4px;
  box-shadow: inset 0 0 0 1px rgba(34, 197, 94, 0.16);
  z-index: 4;
}
.mv-color-filters {
  position: absolute;
  width: 0;
  height: 0;
  pointer-events: none;
}
.mv-canvas-clip :slotted(canvas) {
  display: block;
  width: 100%;
  height: 100%;
  border-radius: inherit;
  background: transparent;
  box-shadow: none;
}
.mv-canvas-clip.sim-rgb565 :slotted(canvas) {
  filter: var(--canvas-color-filter, none);
}
.parts {
  position: absolute;
  inset: 0;
  border-radius: inherit;
  opacity: 0;
  transition: opacity 135ms ease-out;
}
.parts > *, .keys i { position: absolute; display: block; font-style: normal; box-sizing: border-box; }
[data-device="esp32"] .board, [data-device="watch"] .watch,
[data-device="handheld"] .handheld, [data-device="bar"] .bar,
[data-device="parametric"] .parametric {
  opacity: 1;
  transition: opacity 235ms ease-out 245ms;
}
/* Parametric connected-device exterior fittings */
.p-usb-bottom {
  bottom: -4px; left: 50%; width: 28px; height: 8px;
  transform: translateX(-50%);
  border-radius: 0 0 4px 4px;
  background: var(--live-accent, #3b424d);
  box-shadow: var(--metal-edge);
}
.p-btn-right {
  right: -5px; top: 34%; width: 5px; height: 34px;
  border-radius: 0 3px 3px 0;
  background: var(--live-accent, #3b424d);
  box-shadow: var(--metal-edge);
}
.p-btn-left {
  left: -5px; top: 34%; width: 5px; height: 34px;
  border-radius: 3px 0 0 3px;
  background: var(--live-accent, #3b424d);
  box-shadow: var(--metal-edge);
}
.p-crown-right {
  right: -7px; top: calc(50% - 18px); width: 7px; height: 36px;
  border-radius: 0 4px 4px 0;
  background: repeating-linear-gradient(0deg, #0004 0 1px, transparent 1px 3px), var(--live-accent, #8b95a3);
  box-shadow: var(--metal-edge);
}
.p-speaker-bottom {
  bottom: 4px; left: 50%; width: 42px; height: 4px;
  transform: translateX(-50%);
  border-radius: 2px;
  background: repeating-linear-gradient(90deg, #0006 0 2px, transparent 2px 5px);
}
.p-btn-top {
  top: -5px; right: 24%; width: 32px; height: 5px;
  border-radius: 3px 3px 0 0;
  background: var(--live-accent, #3b424d);
  box-shadow: var(--metal-edge);
}
.mv-canvas-shell :deep(.device-grip) {
  transition: top var(--morph), left var(--morph), opacity 160ms, transform 180ms;
}
.mv-device-wrap:not([data-device="free"]) .mv-canvas-shell:not(:hover):not(:focus-within) :deep(.device-grip) {
  opacity: 0;
}
[data-device="watch"] .mv-canvas-shell { --gx: 85.355%; --gy: 85.355%; }
.mv-canvas-shell :deep(.frame-dimensions) { white-space: nowrap; }

/* LCD module and development board */
[data-device="esp32"] .chassis { background-color: var(--pcb); }
.board { color: var(--contact); }
.via {
  width: 8px; height: 8px; border-radius: 50%;
  background: #080a0c; box-shadow: inset 0 0 0 1.5px currentColor, 0 0 0 1px #0007;
}
.via:nth-child(-n+2) { top: 4px; }
.via:nth-child(n+3) { bottom: 4px; }
.via:nth-child(odd) { left: 4px; }
.via:nth-child(even) { right: 4px; }
.contacts {
  top: 18px; bottom: 20px; width: 5px;
  background: radial-gradient(circle, #0c0d0e 1px, currentColor 1.3px 2px, transparent 2.4px) 0 0 / 5px 10px no-repeat round;
}
.contacts.left { left: 3px; }
.contacts.right { right: 3px; }
.chip {
  bottom: 13px; left: 15px;
  box-sizing: border-box;
  width: calc(100% - 92px);
  padding: 12px 3px 10px;
  text-align: center;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  border-radius: 3px;
  background: linear-gradient(140deg, #dae0e5, #9ca6af 60%, #bfc7cc);
  box-shadow: var(--metal-edge);
  color: #37424b;
  font: 600 8px/1 var(--font-mono, monospace);
  letter-spacing: .35px;
}
.led {
  right: 66px; bottom: 34px; height: 3px; width: 5px;
  background: #9cffcc; box-shadow: 0 0 5px #20f99b;
}
.switch {
  bottom: 19px; height: 17px; width: 17px; border-radius: 3px;
  box-shadow: var(--metal-edge);
  background: radial-gradient(circle, #14171d 4px, #080b10 5px, #666d78 5.5px, #444c58 6px);
}
.switch.left { right: 42px; }
.switch.right { right: 17px; }
.usb {
  bottom: -5px; left: 50%; width: 33px; height: 12px;
  transform: translateX(-50%);
  border-radius: 4px;
  background: var(--metal);
  box-shadow: var(--metal-edge);
}
.usb::after { content: ""; position: absolute; inset: 6px 4px 1px; border-radius: 4px; background: #111319; }

/* Watch band, machined rim, knurled crown */
.band {
  left: 24%; width: 52%; height: 93px;
  background: repeating-linear-gradient(90deg, #0003 0 1px, transparent 1px 3px),
    linear-gradient(90deg, #fff1, transparent 15% 85%, #fff1),
    color-mix(in srgb, var(--strap), var(--case-1) 52%);
  box-shadow: inset 4px 0 5px #0003, inset -4px 0 5px #0003;
  clip-path: polygon(8% 0, 92% 0, 100% 100%, 0 100%);
  mask-image: linear-gradient(transparent, #000 57%);
}
.band.upper { top: -62px; }
.band.lower { bottom: -62px; transform: rotate(180deg); }
.crown, .pusher {
  background: repeating-linear-gradient(0deg, #0004 0 1px, transparent 1px 3px), var(--metal);
  box-shadow: var(--metal-edge);
  border-radius: 4px;
}
.crown { right: -8px; top: calc(50% - 24px); width: 15px; height: 48px; }
.pusher { right: 2px; top: calc(50% + 40px); width: 12px; height: 28px; transform: rotate(21deg); }
[data-device="watch"] .chassis {
  background-color: var(--case-2);
  box-shadow: inset 0 2px 2px var(--case-hi), inset 0 -3px 3px #0006,
    0 0 0 1px var(--case-3), 0 20px 36px -14px #0009;
}
.watch::before {
  content: "";
  position: absolute; inset: 1px; border-radius: inherit; z-index: 1;
  background: linear-gradient(135deg, var(--case-1), var(--case-2) 55%, var(--case-3));
  box-shadow: inset 0 0 0 1px var(--case-hi), inset 0 -2px 3px #0006;
}
.ticks {
  z-index: 2;
  inset: 7px;
  border-radius: inherit;
  background: repeating-conic-gradient(color-mix(in srgb, var(--site-ink) 65%, transparent) 0deg 1deg, transparent 1deg 30deg),
    repeating-conic-gradient(color-mix(in srgb, var(--site-ink) 28%, transparent) 0deg .5deg, transparent .5deg 6deg);
  mask-image: radial-gradient(closest-side, transparent calc(100% - 5px), black calc(100% - 4px));
}

/* Handheld controls are trim, never hit targets. */
.shoulder, .rocker, .power {
  background: linear-gradient(#404753, #14171f);
  box-shadow: var(--metal-edge);
  border-radius: 5px 5px 0 0;
}
.shoulder { top: -5px; width: 46px; height: 6px; }
.shoulder.left { left: 34px; }
.shoulder.right { right: 34px; }
.pad, .keys { top: 49px; width: 54px; height: 54px; }
.pad { left: 10px; filter: drop-shadow(0 2px 2px #090b10); }
.pad::before, .pad::after { content: ""; position: absolute; }
.pad::before {
  inset: 2px;
  clip-path: polygon(32% 0, 68% 0, 68% 32%, 100% 32%, 100% 68%, 68% 68%, 68% 100%, 32% 100%, 32% 68%, 0 68%, 0 32%, 32% 32%);
  background: radial-gradient(circle, #101216 0 4px, transparent 6px), linear-gradient(140deg, #363c46, #101216);
}
.pad::after {
  inset: 6px;
  background: linear-gradient(#858b96 0 0) center top / 2px 6px,
    linear-gradient(#858b96 0 0) center bottom / 2px 6px,
    linear-gradient(#858b96 0 0) left center / 6px 2px,
    linear-gradient(#858b96 0 0) right center / 6px 2px;
  background-repeat: no-repeat;
}
.keys { right: 10px; }
.keys i {
  height: 19px; width: 19px;
  border-radius: 50%;
  font: 650 9px/19px system-ui, sans-serif;
  text-align: center;
  background: linear-gradient(145deg, #373d48, #13161b);
  box-shadow: var(--metal-edge), 0 0 0 1.5px #16191d;
}
.keys i:nth-child(1) { left: 17.5px; top: 0; color: #9fc2ff; }
.keys i:nth-child(2) { left: 0; top: 17.5px; color: #86e0be; }
.keys i:nth-child(3) { right: 0; top: 17.5px; color: #ff9491; }
.keys i:nth-child(4) { left: 17.5px; bottom: 0; color: #f6d588; }
.stick {
  width: 40px; height: 40px; bottom: 95px; border-radius: 50%;
  background: radial-gradient(circle at 45% 40%, #292d34, #13171d 52%, #373c45 63%, #15191f 68%);
  box-shadow: var(--metal-edge), 0 4px 7px #0006, 0 0 0 4px #181c22, 0 0 0 5px #ffffff24;
}
.stick.left { left: 17px; }
.stick.right { right: 17px; }
.handheld .grille {
  bottom: 30px; width: 27px; height: 12px;
  background: repeating-linear-gradient(90deg, #191b24 0 3px, transparent 3px 6px);
  border-radius: 4px;
}
.handheld .grille.left { left: 24px; transform: skewY(15deg); }
.handheld .grille.right { right: 24px; transform: skewY(-15deg); }

/* Wide instrument display */
[data-device="bar"] .chassis {
  background-color: var(--case-2);
  box-shadow: inset 0 0 0 2px #888f9b, inset 0 0 0 4px var(--case-1),
    0 0 0 1px var(--housing-edge), 0 5px 0 -1px var(--frame-lip), 0 18px 32px -10px var(--frame-shadow);
}
.rocker, .power { top: -4px; height: 5px; }
.rocker { right: 83px; width: 49px; }
.power { right: 40px; width: 25px; }
.bar .grille {
  top: 28%; height: 44%; width: 10px;
  background: radial-gradient(circle, #08090b 1.2px, transparent 1.6px) 0 0 / 5px 5px;
  mask-image: linear-gradient(transparent, #000 16% 84%, transparent);
}
.bar .grille.left { left: 10px; }
.bar .grille.right { right: 10px; }
.status {
  bottom: 7px; right: 40px; width: 13px; height: 2px;
  border-radius: 2px; background: #b9d4ff; box-shadow: 0 0 4px #6195f5;
}

.mv-studio.resizing .mv-canvas-shell,
.mv-studio.resizing .mv-canvas-clip,
.mv-studio.resizing .chassis { transition: none; }
@media (prefers-reduced-motion: reduce) {
  .mv-device-wrap, .mv-canvas-shell, .chassis, .mv-canvas-clip, .parts,
  .mv-canvas-shell :deep(.device-grip) { transition: none !important; }
}
</style>
