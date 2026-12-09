<script setup>
import { computed, ref, watch } from 'vue';
import {
  clamp,
  formatRustColor,
  hslToRgb,
  hsvToRgb,
  oklchToRgb,
  parseAnyColor,
  rgbToHex,
  rgbToHsl,
  rgbToHsv,
  rgbToOklch,
} from './mirvm-color';

const props = defineProps({
  color: { type: String, required: true },
  rawText: { type: String, default: '' },
  isToken: { type: Boolean, default: false },
  tokenName: { type: String, default: '' },
  initialTarget: { type: String, default: 'literal' }, // 'theme' | 'literal'
  allowTargetSwitch: { type: Boolean, default: false },
  tokens: { type: Array, default: () => [] },
  dark: { type: Boolean, default: true },
  top: { type: Number, default: 80 },
  left: { type: Number, default: 80 },
  zh: { type: Boolean, default: true },
});

const emit = defineEmits(['pick-color', 'pick-token', 'override-token', 'close']);

const target = ref(props.initialTarget === 'theme' ? 'theme' : 'literal');
const SPACES = ['HEX', 'RGB', 'HSL', 'HSV', 'OKLCH', 'Token'];
const space = ref(props.initialTarget === 'theme' ? 'HEX' : (props.isToken ? 'Token' : 'HEX'));

const initialRgba = parseAnyColor(props.color) || { r: 52, g: 82, b: 255, a: 255 };
const initialHsv = rgbToHsv(initialRgba);

const h = ref(initialHsv.h);
const s = ref(initialHsv.s);
const v = ref(initialHsv.v);
const a = ref(initialRgba.a);
const quickText = ref(rgbToHex(initialRgba));
const quickError = ref(false);

const svBoard = ref(null);
const hueBar = ref(null);
const alphaBar = ref(null);

const rgba = computed(() => hsvToRgb({ h: h.value, s: s.value, v: v.value, a: a.value }));
const hsl = computed(() => rgbToHsl(rgba.value));
const oklch = computed(() => rgbToOklch(rgba.value));
const hexStr = computed(() => rgbToHex(rgba.value));
const rustExpr = computed(() => formatRustColor(rgba.value));
const cssPreview = computed(() => `rgba(${rgba.value.r}, ${rgba.value.g}, ${rgba.value.b}, ${(rgba.value.a / 255).toFixed(3)})`);
const pureHueCss = computed(() => `hsl(${Math.round(h.value)}, 100%, 50%)`);

function tokenColorHex(tok) {
  if (tok.hex) return tok.hex;
  return props.dark ? tok.dark : tok.light;
}

function isTokenActive(tok) {
  return props.rawText === `ColorToken::${tok.name}`
    || props.rawText === `ColorToken::custom("${tok.name}")`;
}

watch(() => [props.tokenName, props.initialTarget, props.isToken], ([_tn, nextTarget, nextIsToken]) => {
  target.value = nextTarget === 'theme' ? 'theme' : 'literal';
  if (target.value === 'literal' && nextIsToken) {
    space.value = 'Token';
  } else if (target.value === 'theme' && space.value === 'Token') {
    space.value = 'HEX';
  }
});

watch(() => props.color, nextColor => {
  const parsed = parseAnyColor(nextColor);
  if (parsed && rgbToHex(parsed) !== hexStr.value) {
    const nextHsv = rgbToHsv(parsed);
    if (nextHsv.s > 0.5 && nextHsv.v > 0.5) h.value = nextHsv.h;
    s.value = nextHsv.s;
    v.value = nextHsv.v;
    a.value = parsed.a;
    quickText.value = rgbToHex(parsed);
    quickError.value = false;
  }
});

function setTarget(next) {
  target.value = next;
  if (next === 'theme' && space.value === 'Token') {
    space.value = 'HEX';
  } else if (next === 'literal' && props.isToken) {
    space.value = 'Token';
  }
}

function emitCurrentColor() {
  quickText.value = hexStr.value;
  quickError.value = false;
  if (target.value === 'theme' && props.tokenName) {
    emit('override-token', {
      name: props.tokenName,
      rgba: rgba.value,
      hex: hexStr.value,
    });
    return;
  }
  emit('pick-color', {
    rgba: rgba.value,
    hex: hexStr.value,
    rust: rustExpr.value,
  });
}

function setFromRgba(next, emitNow = true) {
  const nextHsv = rgbToHsv(next);
  if (nextHsv.s > 0.5 && nextHsv.v > 0.5) h.value = nextHsv.h;
  s.value = nextHsv.s;
  v.value = nextHsv.v;
  a.value = clamp(Math.round(next.a ?? 255), 0, 255);
  if (emitNow) emitCurrentColor();
}

function startDrag(targetRef, onPoint, event) {
  event.preventDefault();
  event.stopPropagation();
  const el = targetRef.value;
  if (!el) return;
  const update = ev => {
    const r = el.getBoundingClientRect();
    const nx = clamp((ev.clientX - r.left) / Math.max(1, r.width), 0, 1);
    const ny = clamp((ev.clientY - r.top) / Math.max(1, r.height), 0, 1);
    onPoint(nx, ny);
  };
  update(event);
  const onMove = ev => update(ev);
  const onUp = () => {
    window.removeEventListener('pointermove', onMove);
    window.removeEventListener('pointerup', onUp);
  };
  window.addEventListener('pointermove', onMove);
  window.addEventListener('pointerup', onUp);
}

function onSvDown(e) {
  startDrag(svBoard, (nx, ny) => {
    s.value = nx * 100;
    v.value = (1 - ny) * 100;
    emitCurrentColor();
  }, e);
}

function onHueDown(e) {
  startDrag(hueBar, nx => {
    h.value = nx * 360;
    emitCurrentColor();
  }, e);
}

function onAlphaDown(e) {
  startDrag(alphaBar, nx => {
    a.value = Math.round(nx * 255);
    emitCurrentColor();
  }, e);
}

function onQuickInputCommit(ev) {
  const text = (ev?.target?.value ?? quickText.value).trim();
  const parsed = parseAnyColor(text);
  if (parsed) {
    quickError.value = false;
    setFromRgba(parsed, true);
  } else {
    quickError.value = true;
  }
}

function updateRgbChannel(channel, raw) {
  const num = Number(raw);
  if (!Number.isFinite(num)) return;
  const next = { ...rgba.value, [channel]: clamp(Math.round(num), 0, 255) };
  setFromRgba(next, true);
}

function updateHslChannel(channel, raw) {
  const num = Number(raw);
  if (!Number.isFinite(num)) return;
  const curr = { ...hsl.value };
  if (channel === 'h') curr.h = ((num % 360) + 360) % 360;
  else if (channel === 's') curr.s = clamp(num, 0, 100);
  else if (channel === 'l') curr.l = clamp(num, 0, 100);
  else if (channel === 'a') curr.a = clamp(Math.round((num / 100) * 255), 0, 255);
  h.value = curr.h;
  setFromRgba(hslToRgb(curr), true);
}

function updateHsvChannel(channel, raw) {
  const num = Number(raw);
  if (!Number.isFinite(num)) return;
  if (channel === 'h') h.value = ((num % 360) + 360) % 360;
  else if (channel === 's') s.value = clamp(num, 0, 100);
  else if (channel === 'v') v.value = clamp(num, 0, 100);
  else if (channel === 'a') a.value = clamp(Math.round((num / 100) * 255), 0, 255);
  emitCurrentColor();
}

function updateOklchChannel(channel, raw) {
  const num = Number(raw);
  if (!Number.isFinite(num)) return;
  const curr = { ...oklch.value };
  if (channel === 'L') curr.L = clamp(num, 0, 1);
  else if (channel === 'C') curr.C = clamp(num, 0, 0.4);
  else if (channel === 'H') curr.H = ((num % 360) + 360) % 360;
  else if (channel === 'a') curr.a = clamp(Math.round((num / 100) * 255), 0, 255);
  setFromRgba(oklchToRgb(curr), true);
}

function pickToken(tok) {
  const hex = tokenColorHex(tok);
  const parsed = parseAnyColor(hex);
  if (parsed) {
    setFromRgba(parsed, false);
    quickText.value = rgbToHex(parsed);
  }
  if (props.allowTargetSwitch) {
    target.value = 'literal';
  }
  emit('pick-token', tok.name);
}
</script>

<template>
  <div
    class="mv-color-popover mvcp"
    :class="{ dark }"
    :style="{ top: top + 'px', left: left + 'px' }"
    @pointerdown.stop
    @mousedown.stop
  >
    <!-- Target Mode Switcher (Replace Code Token/Color vs Live Theme Token Injection) -->
    <div v-if="tokenName && allowTargetSwitch" class="mvcp-target-wrap">
      <div class="mvcp-target-bar">
        <button
          type="button"
          class="mvcp-target-btn"
          :class="{ active: target === 'literal' }"
          @click="setTarget('literal')"
        >
          {{ zh ? '替换此处代码' : 'Replace Code' }}
        </button>
        <button
          type="button"
          class="mvcp-target-btn"
          :class="{ active: target === 'theme' }"
          @click="setTarget('theme')"
        >
          {{ zh ? '注入 Theme 调色' : 'Inject Theme' }}
        </button>
      </div>
      <div v-if="target === 'theme'" class="mvcp-target-banner">
        <span>Theme</span>
        <code>ColorToken::{{ tokenName }}</code>
      </div>
    </div>
    <div v-else-if="tokenName && target === 'theme'" class="mvcp-target-banner">
      <span>Theme Inject</span>
      <code>ColorToken::{{ tokenName }}</code>
    </div>

    <!-- Header: Preview Swatch + Universal Color Input + Close -->
    <div class="mvcp-head">
      <div class="mvcp-swatch-box" :title="rustExpr">
        <div class="mvcp-swatch-fill" :style="{ background: cssPreview }"></div>
      </div>
      <input
        v-model="quickText"
        type="text"
        class="mvcp-quick"
        :class="{ err: quickError }"
        :placeholder="zh ? '#hex / rgb() / hsl() / oklch()' : '#hex / rgb() / hsl() / oklch()'"
        @keydown.enter.prevent="onQuickInputCommit"
        @blur="onQuickInputCommit"
      />
      <button type="button" class="mvcp-close" aria-label="Close" @click="emit('close')">×</button>
    </div>

    <!-- 2D Saturation / Value Board -->
    <div
      ref="svBoard"
      class="mvcp-sv"
      :style="{ backgroundColor: pureHueCss }"
      @pointerdown="onSvDown"
    >
      <div class="mvcp-sv-white"></div>
      <div class="mvcp-sv-black"></div>
      <div
        class="mvcp-sv-thumb"
        :style="{
          left: s + '%',
          top: (100 - v) + '%',
          backgroundColor: cssPreview,
        }"
      ></div>
    </div>

    <!-- Hue + Alpha Sliders -->
    <div class="mvcp-sliders">
      <div ref="hueBar" class="mvcp-slider mvcp-hue" @pointerdown="onHueDown">
        <div class="mvcp-slider-thumb" :style="{ left: (h / 360) * 100 + '%' }"></div>
      </div>
      <div ref="alphaBar" class="mvcp-slider mvcp-alpha" @pointerdown="onAlphaDown">
        <div
          class="mvcp-alpha-grad"
          :style="{ background: `linear-gradient(to right, rgba(${rgba.r},${rgba.g},${rgba.b},0), rgb(${rgba.r},${rgba.g},${rgba.b}))` }"
        ></div>
        <div class="mvcp-slider-thumb" :style="{ left: (a / 255) * 100 + '%' }"></div>
      </div>
    </div>

    <!-- Color Space Switcher -->
    <div class="mvcp-spaces" :style="{ gridTemplateColumns: `repeat(${SPACES.length}, 1fr)` }" role="tablist">
      <button
        v-for="sp in SPACES"
        :key="sp"
        type="button"
        role="tab"
        class="mvcp-sp-btn"
        :class="{ active: space === sp }"
        @click="space = sp"
      >
        {{ sp }}
      </button>
    </div>

    <!-- Space-Specific Controls -->
    <div v-if="space === 'HEX'" class="mvcp-fields mvcp-hex-row">
      <label class="mvcp-field wide">
        <span>HEX</span>
        <input
          type="text"
          :value="hexStr"
          @keydown.enter.prevent="onQuickInputCommit"
          @change="onQuickInputCommit"
        />
      </label>
      <label class="mvcp-field">
        <span>A%</span>
        <input
          type="number"
          min="0"
          max="100"
          :value="Math.round((a / 255) * 100)"
          @input="e => updateHsvChannel('a', e.target.value)"
        />
      </label>
    </div>

    <div v-else-if="space === 'RGB'" class="mvcp-fields mvcp-quad">
      <label class="mvcp-field">
        <span>R</span>
        <input type="number" min="0" max="255" :value="rgba.r" @input="e => updateRgbChannel('r', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>G</span>
        <input type="number" min="0" max="255" :value="rgba.g" @input="e => updateRgbChannel('g', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>B</span>
        <input type="number" min="0" max="255" :value="rgba.b" @input="e => updateRgbChannel('b', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>A</span>
        <input type="number" min="0" max="255" :value="rgba.a" @input="e => updateRgbChannel('a', e.target.value)" />
      </label>
    </div>

    <div v-else-if="space === 'HSL'" class="mvcp-fields mvcp-quad">
      <label class="mvcp-field">
        <span>H°</span>
        <input type="number" min="0" max="360" :value="Math.round(hsl.h)" @input="e => updateHslChannel('h', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>S%</span>
        <input type="number" min="0" max="100" :value="Math.round(hsl.s)" @input="e => updateHslChannel('s', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>L%</span>
        <input type="number" min="0" max="100" :value="Math.round(hsl.l)" @input="e => updateHslChannel('l', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>A%</span>
        <input type="number" min="0" max="100" :value="Math.round((a / 255) * 100)" @input="e => updateHslChannel('a', e.target.value)" />
      </label>
    </div>

    <div v-else-if="space === 'HSV'" class="mvcp-fields mvcp-quad">
      <label class="mvcp-field">
        <span>H°</span>
        <input type="number" min="0" max="360" :value="Math.round(h)" @input="e => updateHsvChannel('h', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>S%</span>
        <input type="number" min="0" max="100" :value="Math.round(s)" @input="e => updateHsvChannel('s', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>V%</span>
        <input type="number" min="0" max="100" :value="Math.round(v)" @input="e => updateHsvChannel('v', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>A%</span>
        <input type="number" min="0" max="100" :value="Math.round((a / 255) * 100)" @input="e => updateHsvChannel('a', e.target.value)" />
      </label>
    </div>

    <div v-else-if="space === 'OKLCH'" class="mvcp-fields mvcp-quad">
      <label class="mvcp-field">
        <span>L</span>
        <input type="number" min="0" max="1" step="0.01" :value="oklch.L.toFixed(2)" @input="e => updateOklchChannel('L', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>C</span>
        <input type="number" min="0" max="0.4" step="0.01" :value="oklch.C.toFixed(2)" @input="e => updateOklchChannel('C', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>H°</span>
        <input type="number" min="0" max="360" :value="Math.round(oklch.H)" @input="e => updateOklchChannel('H', e.target.value)" />
      </label>
      <label class="mvcp-field">
        <span>A%</span>
        <input type="number" min="0" max="100" :value="Math.round((a / 255) * 100)" @input="e => updateOklchChannel('a', e.target.value)" />
      </label>
    </div>

    <div v-else class="mvcp-tokens">
      <button
        v-for="tok in tokens"
        :key="tok.name"
        type="button"
        class="mvcp-tok"
        :class="{ active: isTokenActive(tok) }"
        @click="pickToken(tok)"
      >
        <span class="mvcp-tok-dot" :style="{ background: tokenColorHex(tok) }"></span>
        <span class="mvcp-tok-name">{{ tok.name }}</span>
        <i v-if="tok.overridden" class="mvcp-tok-ov" :title="zh ? '已注入覆盖色' : 'Overridden in Theme'"></i>
      </button>
    </div>

    <!-- Output Rust expression footer -->
    <div class="mvcp-foot">
      <code v-if="target === 'theme' && tokenName">theme.set({{ tokenName }}, {{ rustExpr }})</code>
      <code v-else>{{ space === 'Token' && isToken ? rawText : rustExpr }}</code>
    </div>
  </div>
</template>

<style scoped>
.mvcp {
  --cp-bg: #ffffff;
  --cp-bg-2: #f4f5f8;
  --cp-border: rgba(15, 23, 42, 0.14);
  --cp-rule: rgba(15, 23, 42, 0.09);
  --cp-ink: #0f172a;
  --cp-muted: #64748b;
  --cp-hover: rgba(15, 23, 42, 0.06);
  position: fixed;
  z-index: 320;
  width: 300px;
  padding: 10px;
  border-radius: 12px;
  border: 1px solid var(--cp-border);
  background: var(--cp-bg);
  color: var(--cp-ink);
  box-shadow: 0 20px 46px rgba(0, 0, 0, 0.24), 0 0 0 1px rgba(15, 23, 42, 0.05);
  display: flex;
  flex-direction: column;
  gap: 9px;
  user-select: none;
}
.mvcp.dark {
  --cp-bg: #181a20;
  --cp-bg-2: #22252e;
  --cp-border: rgba(255, 255, 255, 0.14);
  --cp-rule: rgba(255, 255, 255, 0.09);
  --cp-ink: #f1f5f9;
  --cp-muted: #94a3b8;
  --cp-hover: rgba(255, 255, 255, 0.08);
  box-shadow: 0 22px 52px rgba(0, 0, 0, 0.56), 0 0 0 1px rgba(255, 255, 255, 0.06);
}
.mvcp-target-wrap { display: flex; flex-direction: column; gap: 6px; }
.mvcp-target-bar {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 2px;
  padding: 2px;
  border-radius: 7px;
  background: var(--cp-bg-2);
  border: 1px solid var(--cp-rule);
}
.mvcp-target-btn {
  height: 22px;
  padding: 0 6px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--cp-muted);
  font: 600 10px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  transition: background-color 110ms ease, color 110ms ease;
}
.mvcp-target-btn.active { background: var(--cp-bg); color: var(--vp-c-brand-1); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.14); }
.mvcp-target-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 4px 8px;
  border-radius: 7px;
  background: color-mix(in srgb, var(--vp-c-brand-1) 12%, var(--cp-bg-2));
  border: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 30%, transparent);
  font: 600 10.5px/1.2 var(--font-mono);
  color: var(--vp-c-brand-1);
}
.mvcp-head { display: flex; align-items: center; gap: 7px; }
.mvcp-swatch-box {
  width: 24px;
  height: 24px;
  border-radius: 6px;
  overflow: hidden;
  flex: 0 0 auto;
  border: 1px solid var(--cp-border);
  background: repeating-conic-gradient(#80808030 0% 25%, transparent 0% 50%) 50% / 8px 8px;
}
.mvcp-swatch-fill { width: 100%; height: 100%; }
.mvcp-quick {
  flex: 1 1 0;
  min-width: 0;
  height: 24px;
  padding: 0 7px;
  border-radius: 6px;
  border: 1px solid var(--cp-border);
  background: var(--cp-bg-2);
  color: var(--cp-ink);
  font: 550 11px/1 var(--font-mono);
  outline: none;
  user-select: text;
}
.mvcp-quick:focus { border-color: var(--vp-c-brand-1); }
.mvcp-quick.err { border-color: #ef4444; }
.mvcp-close {
  width: 22px;
  height: 22px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--cp-muted);
  font-size: 16px;
  line-height: 1;
  cursor: pointer;
}
.mvcp-close:hover { background: var(--cp-hover); color: var(--cp-ink); }

.mvcp-sv {
  position: relative;
  width: 100%;
  height: 128px;
  border-radius: 8px;
  overflow: hidden;
  cursor: crosshair;
  border: 1px solid rgba(128, 128, 128, 0.25);
  touch-action: none;
}
.mvcp-sv-white { position: absolute; inset: 0; background: linear-gradient(to right, #fff, transparent); }
.mvcp-sv-black { position: absolute; inset: 0; background: linear-gradient(to top, #000, transparent); }
.mvcp-sv-thumb {
  position: absolute;
  width: 13px;
  height: 13px;
  border-radius: 50%;
  border: 2px solid #fff;
  box-shadow: 0 0 0 1px rgba(0, 0, 0, 0.45), 0 2px 5px rgba(0, 0, 0, 0.35);
  transform: translate(-50%, -50%);
  pointer-events: none;
}

.mvcp-sliders { display: flex; flex-direction: column; gap: 7px; }
.mvcp-slider {
  position: relative;
  height: 12px;
  border-radius: 999px;
  cursor: ew-resize;
  border: 1px solid rgba(128, 128, 128, 0.25);
  touch-action: none;
}
.mvcp-hue {
  background: linear-gradient(to right, #ff0000 0%, #ffff00 17%, #00ff00 33%, #00ffff 50%, #0000ff 67%, #ff00ff 83%, #ff0000 100%);
}
.mvcp-alpha {
  background: repeating-conic-gradient(#80808035 0% 25%, transparent 0% 50%) 50% / 8px 8px;
  overflow: hidden;
}
.mvcp-alpha-grad { position: absolute; inset: 0; }
.mvcp-slider-thumb {
  position: absolute;
  top: 50%;
  width: 12px;
  height: 12px;
  border-radius: 50%;
  background: #fff;
  border: 1.5px solid rgba(0, 0, 0, 0.45);
  box-shadow: 0 1px 4px rgba(0, 0, 0, 0.3);
  transform: translate(-50%, -50%);
  pointer-events: none;
}

.mvcp-spaces {
  display: grid;
  grid-template-columns: repeat(6, 1fr);
  gap: 2px;
  padding: 2px;
  border-radius: 7px;
  background: var(--cp-bg-2);
  border: 1px solid var(--cp-rule);
}
.mvcp-sp-btn {
  height: 21px;
  padding: 0;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--cp-muted);
  font: 600 9.5px/1 var(--font-mono);
  cursor: pointer;
  transition: background-color 110ms ease, color 110ms ease;
}
.mvcp-sp-btn:hover { color: var(--cp-ink); }
.mvcp-sp-btn.active { background: var(--cp-bg); color: var(--vp-c-brand-1); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.16); }

.mvcp-fields { display: grid; gap: 5px; }
.mvcp-hex-row { grid-template-columns: 1fr 64px; }
.mvcp-quad { grid-template-columns: repeat(4, minmax(0, 1fr)); }
.mvcp-field { display: flex; flex-direction: column; gap: 2px; }
.mvcp-field span { font: 600 9.5px/1 var(--font-mono); color: var(--cp-muted); text-align: center; }
.mvcp-field input {
  width: 100%;
  height: 24px;
  padding: 0 4px;
  border-radius: 5px;
  border: 1px solid var(--cp-border);
  background: var(--cp-bg-2);
  color: var(--cp-ink);
  font: 600 11px/1 var(--font-mono);
  text-align: center;
  outline: none;
  user-select: text;
}
.mvcp-field input:focus { border-color: var(--vp-c-brand-1); }

.mvcp-tokens {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 4px;
  max-height: 132px;
  overflow-y: auto;
}
.mvcp-tok {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 4px 6px;
  border-radius: 6px;
  border: 1px solid transparent;
  background: var(--cp-bg-2);
  color: var(--cp-ink);
  font: 550 10.5px/1.2 var(--font-mono);
  cursor: pointer;
  text-align: left;
}
.mvcp-tok:hover { border-color: var(--vp-c-brand-1); }
.mvcp-tok.active { border-color: var(--vp-c-brand-1); background: color-mix(in srgb, var(--vp-c-brand-1) 16%, var(--cp-bg-2)); color: var(--cp-ink); }
.mvcp-tok-dot { width: 10px; height: 10px; border-radius: 3px; flex: 0 0 auto; border: 1px solid rgba(128, 128, 128, 0.35); }
.mvcp-tok-name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.mvcp-tok-ov { margin-left: auto; width: 5px; height: 5px; border-radius: 50%; background: var(--vp-c-brand-1); flex: 0 0 auto; }

.mvcp-foot {
  padding-top: 6px;
  border-top: 1px solid var(--cp-rule);
  font: 500 10px/1.35 var(--font-mono);
  color: var(--cp-muted);
  text-align: center;
  white-space: normal;
  word-break: break-word;
}
</style>
