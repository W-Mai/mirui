<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { DEVICE_FRAMES } from './device-frames.js';

const props = defineProps({
  device: { type: String, required: true },
  liveFrame: { type: Object, default: null },
  showSafeArea: { type: Boolean, default: false },
  zh: Boolean,
});
const emit = defineEmits(['select', 'toggle-safe-area']);

const open = ref(false);
const triggerEl = ref(null);
const popoverEl = ref(null);
const popStyle = ref({ left: '50%', bottom: '56px' });

const STANDARD_IDS = ['free', 'esp32', 'handheld', 'bar'];
const CURVED_IDS = ['watch', 'squircle', 'vrunway', 'hrunway'];

const standardItems = computed(() =>
  STANDARD_IDS.map((id) => ({ id, frame: DEVICE_FRAMES[id] })).filter((x) => x.frame),
);
const curvedItems = computed(() =>
  CURVED_IDS.map((id) => ({ id, frame: DEVICE_FRAMES[id] })).filter((x) => x.frame),
);

const activeFrame = computed(() => {
  if (props.device === 'live' && props.liveFrame) return props.liveFrame;
  return DEVICE_FRAMES[props.device] || DEVICE_FRAMES.free;
});

const triggerShortLabel = computed(() => {
  const f = activeFrame.value;
  if (props.device === 'free') {
    return props.zh ? '自由' : 'Free';
  }
  if (props.device === 'live' && props.liveFrame) {
    const name = props.liveFrame.zh || props.liveFrame.en || (props.zh ? '真机' : 'Device');
    const shortName = name.length > 14 ? `${name.slice(0, 13)}…` : name;
    return `${shortName} ${f.w}×${f.h}`;
  }
  return f?.w ? `${f.w}×${f.h}` : (props.zh ? '设备' : 'Device');
});

function shortName(id, frame) {
  if (id === 'free') return props.zh ? '自由尺寸' : 'Free';
  if (id === 'esp32') return props.zh ? '开发板' : 'Dev Board';
  if (id === 'watch') return props.zh ? '圆形表盘' : 'Round Watch';
  if (id === 'squircle') return props.zh ? '方圆屏' : 'Squircle';
  if (id === 'vrunway') return props.zh ? '竖跑道屏' : 'V-Runway';
  if (id === 'hrunway') return props.zh ? '横跑道屏' : 'H-Runway';
  if (id === 'handheld') return props.zh ? '掌机' : 'Handheld';
  if (id === 'bar') return props.zh ? '条形屏' : 'Wide Bar';
  return props.zh ? frame.zh : frame.en;
}

function subLabel(id, frame) {
  if (id === 'free') return props.zh ? '自适应' : 'Responsive';
  const radiusTag = frame.screen > 10 ? ` R${frame.screen}` : '';
  return `${frame.w}×${frame.h}${radiusTag}`;
}

function positionPopover() {
  const btn = triggerEl.value;
  if (!btn || typeof window === 'undefined') return;
  const r = btn.getBoundingClientRect();
  const popW = 368;
  const margin = 12;
  const center = r.left + r.width * 0.5;
  const left = Math.max(margin, Math.min(window.innerWidth - popW - margin, center - popW * 0.5));
  const bottom = Math.max(margin, window.innerHeight - r.top + 10);
  popStyle.value = {
    left: `${Math.round(left)}px`,
    bottom: `${Math.round(bottom)}px`,
    width: `${Math.min(popW, window.innerWidth - margin * 2)}px`,
  };
}

function toggle() {
  open.value = !open.value;
  if (open.value) {
    nextTick(positionPopover);
  }
}

function pick(id) {
  emit('select', id);
  open.value = false;
}

function onDocPointerDown(e) {
  if (!open.value) return;
  const t = e.target;
  if (triggerEl.value?.contains(t) || popoverEl.value?.contains(t)) return;
  open.value = false;
}

function onKeyDown(e) {
  if (open.value && e.key === 'Escape') {
    open.value = false;
  }
}

function onScroll() {
  if (open.value) positionPopover();
}

onMounted(() => {
  document.addEventListener('pointerdown', onDocPointerDown, true);
  window.addEventListener('keydown', onKeyDown);
  window.addEventListener('resize', positionPopover);
  window.addEventListener('scroll', onScroll, true);
});

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocPointerDown, true);
  window.removeEventListener('keydown', onKeyDown);
  window.removeEventListener('resize', positionPopover);
  window.removeEventListener('scroll', onScroll, true);
});

watch(open, (val) => {
  if (val) nextTick(positionPopover);
});
</script>

<template>
  <div class="mv-dev-picker-wrap">
    <button
      ref="triggerEl"
      type="button"
      class="mv-dev-trigger"
      :class="{ open, 'is-live': device === 'live' && !!liveFrame }"
      :aria-expanded="open"
      aria-haspopup="dialog"
      :title="zh ? '切换视口预设与物理形态' : 'Switch viewport preset & physical form factor'"
      @click="toggle"
    >
      <svg class="mv-dev-ico" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <template v-if="device === 'free'">
          <rect x="2.5" y="2.5" width="11" height="11" rx="2" stroke="currentColor" stroke-width="1.35" stroke-dasharray="2.5 2" />
          <path d="M9.5 11.5h2v-2" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
        </template>
        <template v-else-if="device === 'esp32'">
          <rect x="4" y="4" width="8" height="8" rx="1.4" stroke="currentColor" stroke-width="1.35" />
          <path d="M6 2v2M10 2v2M6 12v2M10 12v2M2 6h2M2 10h2M12 6h2M12 10h2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
        </template>
        <template v-else-if="device === 'watch'">
          <circle cx="8" cy="8" r="5" stroke="currentColor" stroke-width="1.4" />
          <path d="M6.2 2.2h3.6M6.2 13.8h3.6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
        </template>
        <template v-else-if="device === 'squircle'">
          <rect x="2.6" y="2.6" width="10.8" height="10.8" rx="3.2" stroke="currentColor" stroke-width="1.4" />
        </template>
        <template v-else-if="device === 'vrunway'">
          <rect x="4.5" y="1.8" width="7" height="12.4" rx="3.5" stroke="currentColor" stroke-width="1.4" />
        </template>
        <template v-else-if="device === 'hrunway'">
          <rect x="1.8" y="4.5" width="12.4" height="7" rx="3.5" stroke="currentColor" stroke-width="1.4" />
        </template>
        <template v-else-if="device === 'handheld'">
          <rect x="2" y="3.5" width="12" height="9" rx="2" stroke="currentColor" stroke-width="1.4" />
          <circle cx="4.8" cy="8" r="0.9" fill="currentColor" />
          <circle cx="11.2" cy="8" r="0.9" fill="currentColor" />
        </template>
        <template v-else-if="device === 'bar'">
          <rect x="1.5" y="5" width="13" height="6" rx="1.8" stroke="currentColor" stroke-width="1.4" />
        </template>
        <template v-else>
          <rect x="2.5" y="2.5" width="11" height="11" rx="3" stroke="currentColor" stroke-width="1.4" />
          <circle cx="11.6" cy="4.4" r="2.2" fill="#22c55e" />
        </template>
      </svg>
      <span v-if="liveFrame" class="mv-dev-live-dot" aria-hidden="true"></span>
      <span class="mv-dev-label">{{ triggerShortLabel }}</span>
      <svg class="mv-dev-caret" width="10" height="10" viewBox="0 0 12 12" fill="none" aria-hidden="true">
        <path d="M3 7.5L6 4.5L9 7.5" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
      </svg>
    </button>

    <Teleport to="body">
      <Transition name="mv-dev-pop">
        <div
          v-if="open"
          ref="popoverEl"
          class="mv-dev-popover"
          role="dialog"
          :aria-label="zh ? '视口形态预设' : 'Viewport form factors'"
          :style="popStyle"
        >
          <button
            v-if="liveFrame"
            type="button"
            class="mv-dev-live-card"
            :class="{ active: device === 'live' }"
            @click="pick('live')"
          >
            <span class="mv-dev-live-card-l">
              <span class="mv-dev-live-dot"></span>
              <strong>{{ zh ? liveFrame.zh : liveFrame.en }}</strong>
            </span>
            <span class="mv-dev-live-meta">
              {{ liveFrame.w }}×{{ liveFrame.h }} @{{ liveFrame.scaleTag }} {{ liveFrame.colorFormatLabel }}
            </span>
          </button>

          <div class="mv-dev-section-head">
            <span>{{ zh ? '标准与画布' : 'Standard & Canvas' }}</span>
          </div>
          <div class="mv-dev-grid">
            <button
              v-for="{ id, frame } in standardItems"
              :key="id"
              type="button"
              class="mv-dev-card"
              :class="{ active: device === id }"
              @click="pick(id)"
            >
              <span class="mv-dev-card-top">
                <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <template v-if="id === 'free'">
                    <rect x="2.5" y="2.5" width="11" height="11" rx="2" stroke="currentColor" stroke-width="1.35" stroke-dasharray="2.5 2" />
                    <path d="M9.5 11.5h2v-2" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
                  </template>
                  <template v-else-if="id === 'esp32'">
                    <rect x="4" y="4" width="8" height="8" rx="1.4" stroke="currentColor" stroke-width="1.35" />
                    <path d="M6 2v2M10 2v2M6 12v2M10 12v2M2 6h2M2 10h2M12 6h2M12 10h2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
                  </template>
                  <template v-else-if="id === 'handheld'">
                    <rect x="2" y="3.5" width="12" height="9" rx="2" stroke="currentColor" stroke-width="1.4" />
                    <circle cx="4.8" cy="8" r="0.9" fill="currentColor" />
                    <circle cx="11.2" cy="8" r="0.9" fill="currentColor" />
                  </template>
                  <template v-else-if="id === 'bar'">
                    <rect x="1.5" y="5" width="13" height="6" rx="1.8" stroke="currentColor" stroke-width="1.4" />
                  </template>
                </svg>
                <span class="mv-dev-card-name">{{ shortName(id, frame) }}</span>
              </span>
              <span class="mv-dev-card-sub">{{ subLabel(id, frame) }}</span>
            </button>
          </div>

          <div class="mv-dev-section-head">
            <span>{{ zh ? '圆角与异形屏' : 'Curved & Shaped' }}</span>
          </div>
          <div class="mv-dev-grid">
            <button
              v-for="{ id, frame } in curvedItems"
              :key="id"
              type="button"
              class="mv-dev-card"
              :class="{ active: device === id }"
              @click="pick(id)"
            >
              <span class="mv-dev-card-top">
                <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                  <template v-if="id === 'watch'">
                    <circle cx="8" cy="8" r="5" stroke="currentColor" stroke-width="1.4" />
                    <path d="M6.2 2.2h3.6M6.2 13.8h3.6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
                  </template>
                  <template v-else-if="id === 'squircle'">
                    <rect x="2.6" y="2.6" width="10.8" height="10.8" rx="3.2" stroke="currentColor" stroke-width="1.4" />
                  </template>
                  <template v-else-if="id === 'vrunway'">
                    <rect x="4.5" y="1.8" width="7" height="12.4" rx="3.5" stroke="currentColor" stroke-width="1.4" />
                  </template>
                  <template v-else-if="id === 'hrunway'">
                    <rect x="1.8" y="4.5" width="12.4" height="7" rx="3.5" stroke="currentColor" stroke-width="1.4" />
                  </template>
                </svg>
                <span class="mv-dev-card-name">{{ shortName(id, frame) }}</span>
              </span>
              <span class="mv-dev-card-sub">{{ subLabel(id, frame) }}</span>
            </button>
          </div>

          <div class="mv-dev-footer">
            <button
              type="button"
              class="mv-dev-toggle"
              :class="{ active: showSafeArea }"
              @click="$emit('toggle-safe-area')"
            >
              <span class="mv-dev-toggle-dot" aria-hidden="true"></span>
              <span>{{ zh ? '显示安全区参考线' : 'Show Safe-Area Guide' }}</span>
            </button>
          </div>
        </div>
      </Transition>
    </Teleport>
  </div>
</template>

<style scoped>
.mv-dev-picker-wrap {
  display: inline-flex;
  align-items: center;
  flex: 0 0 auto;
}
.mv-dev-trigger {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  border-radius: 6px;
  border: 1px solid transparent;
  background: color-mix(in srgb, var(--site-rule-strong) 34%, transparent);
  color: var(--site-ink);
  font: 600 10.5px/1 var(--font-mono, monospace);
  cursor: pointer;
  white-space: nowrap;
  transition: background-color 140ms ease, border-color 140ms ease, color 140ms ease;
}
.mv-dev-trigger:hover {
  background: var(--site-hover);
  border-color: var(--site-rule-strong);
}
.mv-dev-trigger.open {
  border-color: color-mix(in srgb, var(--site-blue, #6f82ff) 52%, transparent);
  background: color-mix(in srgb, var(--site-blue, #6f82ff) 14%, transparent);
}
.mv-dev-trigger.is-live {
  border-color: rgba(34, 197, 94, 0.45);
}
.mv-dev-ico { flex: 0 0 auto; color: var(--site-muted); }
.mv-dev-trigger.open .mv-dev-ico { color: var(--site-blue-ink, #8c9aff); }
.mv-dev-label { letter-spacing: -0.01em; }
.mv-dev-caret { opacity: 0.65; transition: transform 180ms ease; }
.mv-dev-trigger.open .mv-dev-caret { transform: rotate(180deg); opacity: 1; }
.mv-dev-live-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: #22c55e;
  box-shadow: 0 0 0 2px rgba(34, 197, 94, 0.22);
  flex: 0 0 auto;
}
</style>

<style>
.mv-dev-popover {
  position: fixed;
  z-index: 60;
  padding: 10px 11px;
  border-radius: 12px;
  border: 1px solid var(--site-rule-strong);
  background: color-mix(in srgb, var(--site-panel) 94%, transparent);
  backdrop-filter: blur(14px);
  box-shadow: 0 14px 36px rgba(0, 0, 0, 0.28);
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.mv-dev-live-card {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  width: 100%;
  padding: 7px 9px;
  border-radius: 8px;
  border: 1px solid rgba(34, 197, 94, 0.35);
  background: rgba(34, 197, 94, 0.10);
  color: var(--site-ink);
  font-size: 11px;
  cursor: pointer;
  text-align: left;
}
.mv-dev-live-card.active {
  border-color: #22c55e;
  background: rgba(34, 197, 94, 0.18);
}
.mv-dev-live-card-l {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}
.mv-dev-live-meta {
  font: 500 10px/1 var(--font-mono, monospace);
  color: var(--site-muted);
  white-space: nowrap;
}
.mv-dev-section-head {
  font: 600 9.5px/1 var(--font-sans, sans-serif);
  text-transform: uppercase;
  letter-spacing: 0.06em;
  color: var(--site-faint, var(--site-muted));
  padding-top: 2px;
}
.mv-dev-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 5px;
}
.mv-dev-card {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 3px;
  padding: 7px 9px;
  border-radius: 8px;
  border: 1px solid var(--site-rule);
  background: color-mix(in srgb, var(--site-panel-2, var(--site-panel)) 72%, transparent);
  color: var(--site-ink);
  cursor: pointer;
  text-align: left;
  transition: border-color 140ms ease, background-color 140ms ease;
}
.mv-dev-card:hover {
  border-color: var(--site-rule-strong);
  background: var(--site-hover);
}
.mv-dev-card.active {
  border-color: color-mix(in srgb, var(--site-blue, #6f82ff) 55%, transparent);
  background: color-mix(in srgb, var(--site-blue, #6f82ff) 14%, transparent);
}
.mv-dev-card-top {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11px;
  font-weight: 600;
}
.mv-dev-card.active .mv-dev-card-top {
  color: var(--site-blue-ink, #8c9aff);
}
.mv-dev-card-sub {
  font: 500 9.5px/1 var(--font-mono, monospace);
  color: var(--site-muted);
}
.mv-dev-footer {
  border-top: 1px solid var(--site-rule);
  padding-top: 7px;
  display: flex;
  align-items: center;
}
.mv-dev-toggle {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 9px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: transparent;
  color: var(--site-muted);
  font-size: 10.5px;
  font-weight: 500;
  cursor: pointer;
  transition: border-color 140ms ease, background-color 140ms ease, color 140ms ease;
}
.mv-dev-toggle:hover {
  color: var(--site-ink);
  background: var(--site-hover);
}
.mv-dev-toggle.active {
  border-color: rgba(34, 197, 94, 0.5);
  background: rgba(34, 197, 94, 0.14);
  color: var(--site-ink);
}
.mv-dev-toggle-dot {
  width: 6px;
  height: 6px;
  border-radius: 2px;
  border: 1px dashed currentColor;
}
.mv-dev-pop-enter-active,
.mv-dev-pop-leave-active {
  transition: opacity 150ms ease, transform 170ms cubic-bezier(.22, .75, .18, 1);
}
.mv-dev-pop-enter-from,
.mv-dev-pop-leave-to {
  opacity: 0;
  transform: translateY(6px) scale(0.98);
}
</style>
