<script setup>
import { computed, ref } from 'vue';
import { useData } from 'vitepress';

const { lang } = useData();
const zh = computed(() => lang.value === 'zh-CN');

const THEMES = {
  light: {
    en: 'Theme::light()',
    zh: 'Theme::light() 浅色',
    tokens: {
      Surface: [248, 248, 250],
      OnSurface: [20, 20, 30],
      SurfaceVariant: [220, 220, 230],
      OnSurfaceVariant: [120, 120, 140],
      Primary: [0, 100, 200],
      OnPrimary: [255, 255, 255],
      Secondary: [40, 120, 160],
      OnSecondary: [255, 255, 255],
      Tertiary: [140, 80, 180],
      OnTertiary: [255, 255, 255],
      Success: [40, 160, 70],
      Error: [200, 60, 60],
      Outline: [180, 180, 200],
    },
  },
  dark: {
    en: 'Theme::dark()',
    zh: 'Theme::dark() 暗色',
    tokens: {
      Surface: [20, 20, 30],
      OnSurface: [220, 220, 230],
      SurfaceVariant: [60, 60, 80],
      OnSurfaceVariant: [120, 120, 140],
      Primary: [88, 166, 255],
      OnPrimary: [255, 255, 255],
      Secondary: [140, 200, 220],
      OnSecondary: [20, 20, 30],
      Tertiary: [200, 140, 220],
      OnTertiary: [20, 20, 30],
      Success: [63, 185, 80],
      Error: [220, 80, 80],
      Outline: [80, 80, 100],
    },
  },
  warm: {
    en: 'Custom Warm',
    zh: '自定义暖纸色板',
    tokens: {
      Surface: [250, 244, 234],
      OnSurface: [36, 28, 22],
      SurfaceVariant: [239, 229, 212],
      OnSurfaceVariant: [112, 96, 82],
      Primary: [207, 67, 43],
      OnPrimary: [255, 250, 245],
      Secondary: [174, 52, 32],
      OnSecondary: [255, 250, 245],
      Tertiary: [52, 82, 255],
      OnTertiary: [255, 255, 255],
      Success: [46, 138, 74],
      Error: [198, 48, 42],
      Outline: [212, 198, 178],
    },
  },
};

const STATES = [
  { id: 'Enabled', en: 'Enabled', zh: 'Enabled (常态)', ruleEn: 'Base token color', ruleZh: '直接使用基础令牌颜色' },
  { id: 'Hovered', en: 'Hovered', zh: 'Hovered (悬停)', ruleEn: 'blend(base, OnSurface, 0.08)', ruleZh: '向 OnSurface 混合 8%' },
  { id: 'Pressed', en: 'Pressed', zh: 'Pressed (按下)', ruleEn: 'blend(base, OnSurface, 0.12)', ruleZh: '向 OnSurface 混合 12%' },
  { id: 'Disabled', en: 'Disabled', zh: 'Disabled (禁用)', ruleEn: 'On* -> 38% toward Surface · containers -> 12% OnSurface', ruleZh: '前景 38% 退回底色 · 容器 12% 中性灰' },
  { id: 'Error', en: 'Error', zh: 'Error (错误)', ruleEn: 'blend(base, Error, 0.16)', ruleZh: '向 Error 语义色混合 16%' },
];

const FG_TOKENS = new Set(['OnSurface', 'OnSurfaceVariant', 'OnPrimary', 'OnSecondary', 'OnTertiary']);
const CONTAINER_TOKENS = new Set(['Primary', 'Secondary', 'Tertiary', 'SurfaceVariant']);

const PAIRS = [
  { name: 'Surface / OnSurface', bg: 'Surface', fg: 'OnSurface' },
  { name: 'SurfaceVariant / OnSurfaceVariant', bg: 'SurfaceVariant', fg: 'OnSurfaceVariant' },
  { name: 'Primary / OnPrimary', bg: 'Primary', fg: 'OnPrimary' },
  { name: 'Secondary / OnSecondary', bg: 'Secondary', fg: 'OnSecondary' },
  { name: 'Tertiary / OnTertiary', bg: 'Tertiary', fg: 'OnTertiary' },
  { name: 'Surface / Error', bg: 'Surface', fg: 'Error' },
];

const themeKey = ref('light');
const widgetState = ref('Enabled');

function blend(a, b, t) {
  return [
    Math.round(a[0] + (b[0] - a[0]) * t),
    Math.round(a[1] + (b[1] - a[1]) * t),
    Math.round(a[2] + (b[2] - a[2]) * t),
  ];
}

function resolveToken(tokens, tokenName, state) {
  const base = tokens[tokenName];
  if (state === 'Enabled') return base;
  if (state === 'Hovered') return blend(base, tokens.OnSurface, 0.08);
  if (state === 'Pressed') return blend(base, tokens.OnSurface, 0.12);
  if (state === 'Error') return blend(base, tokens.Error, 0.16);
  if (state === 'Disabled') {
    if (FG_TOKENS.has(tokenName)) return blend(tokens.Surface, base, 0.38);
    if (CONTAINER_TOKENS.has(tokenName)) return blend(tokens.Surface, tokens.OnSurface, 0.12);
    return base;
  }
  return base;
}

function toHex([r, g, b]) {
  return `#${[r, g, b].map(v => v.toString(16).padStart(2, '0')).join('')}`;
}

function relLuma([r, g, b]) {
  const chan = [r, g, b].map(v => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * chan[0] + 0.7152 * chan[1] + 0.0722 * chan[2];
}

function contrastRatio(c1, c2) {
  const l1 = relLuma(c1);
  const l2 = relLuma(c2);
  const ratio = (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  return ratio.toFixed(2);
}

const activeTheme = computed(() => THEMES[themeKey.value]);
const activeStateMeta = computed(() => STATES.find(s => s.id === widgetState.value) || STATES[0]);

const resolvedPairs = computed(() => {
  const tokens = activeTheme.value.tokens;
  return PAIRS.map(p => {
    const bg = resolveToken(tokens, p.bg, widgetState.value);
    const fg = resolveToken(tokens, p.fg, widgetState.value);
    const ratio = contrastRatio(bg, fg);
    return {
      ...p,
      bgHex: toHex(bg),
      fgHex: toHex(fg),
      ratio,
      grade: Number(ratio) >= 4.5 ? 'AA' : Number(ratio) >= 3.0 ? 'AA-Lg' : 'Muted',
    };
  });
});
</script>

<template>
  <section class="mirui-tool-card" :aria-label="zh ? 'ColorToken 与 WidgetState 实时叠加台' : 'ColorToken and WidgetState Inspector'">
    <header class="mirui-tool-head">
      <div class="mirui-tool-title-row">
        <span class="mirui-tool-dot" aria-hidden="true"></span>
        <strong class="mirui-tool-title">{{ zh ? 'ColorToken × WidgetState 叠加检查器' : 'ColorToken × WidgetState Inspector' }}</strong>
      </div>
      <span class="mirui-tool-meta"><code>{{ zh ? activeStateMeta.ruleZh : activeStateMeta.ruleEn }}</code></span>
    </header>

    <div class="mirui-tool-grid">
      <div class="mirui-tool-section">
        <span class="mirui-tool-label">{{ zh ? '主题色板' : 'THEME' }}</span>
        <div class="mirui-pill-row">
          <button
            v-for="(t, key) in THEMES"
            :key="key"
            type="button"
            class="mirui-pill"
            :class="{ active: themeKey === key }"
            @click="themeKey = key"
          >
            {{ zh ? t.zh : t.en }}
          </button>
        </div>
      </div>

      <div class="mirui-tool-section">
        <span class="mirui-tool-label">{{ zh ? '交互状态' : 'WIDGET STATE' }}</span>
        <div class="mirui-pill-row">
          <button
            v-for="s in STATES"
            :key="s.id"
            type="button"
            class="mirui-pill"
            :class="{ active: widgetState === s.id }"
            @click="widgetState = s.id"
          >
            {{ zh ? s.zh : s.en }}
          </button>
        </div>
      </div>
    </div>

    <div class="mirui-swatch-grid">
      <div
        v-for="pair in resolvedPairs"
        :key="pair.name"
        class="mirui-swatch-card"
        :style="{ background: pair.bgHex, color: pair.fgHex }"
      >
        <div class="mirui-swatch-top">
          <strong>{{ pair.name }}</strong>
          <span class="mirui-swatch-badge">{{ pair.ratio }}:1 · {{ pair.grade }}</span>
        </div>
        <div class="mirui-swatch-codes">
          <span>bg {{ pair.bgHex }}</span>
          <span>fg {{ pair.fgHex }}</span>
        </div>
      </div>
    </div>
  </section>
</template>
