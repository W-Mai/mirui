<script setup>
import { DEVICE_FRAMES } from './device-frames.js';

const props = defineProps({ device: { type: String, required: true }, zh: Boolean });
defineEmits(['select']);
const devices = Object.keys(DEVICE_FRAMES);

function label(frame) {
  const name = props.zh ? frame.zh : frame.en;
  return frame.w ? `${name} (${frame.w}×${frame.h})` : name;
}
</script>

<template>
  <div
    class="mv-seg-group device-picker"
    role="group"
    :aria-label="zh ? '视口尺寸' : 'Viewport presets'"
    :style="{ '--index': devices.indexOf(device) }"
  >
    <button
      v-for="(frame, id) in DEVICE_FRAMES"
      :key="id"
      type="button"
      class="mv-dock-icon"
      :data-frame="id"
      :class="{ active: device === id }"
      :aria-pressed="device === id"
      :aria-label="label(frame)"
      :title="label(frame)"
      @click="$emit('select', id)"
    >
      <svg width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <template v-if="id === 'free'">
          <rect x="2.5" y="2.5" width="11" height="11" rx="2" stroke="currentColor" stroke-width="1.35" stroke-dasharray="2.5 2" />
          <path d="M9.5 11.5h2v-2" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
        </template>
        <template v-else-if="id === 'esp32'">
          <rect x="4" y="4" width="8" height="8" rx="1.4" stroke="currentColor" stroke-width="1.35" />
          <path d="M6 2v2M10 2v2M6 12v2M10 12v2M2 6h2M2 10h2M12 6h2M12 10h2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" />
        </template>
        <template v-else-if="id === 'watch'">
          <circle cx="8" cy="8" r="5" stroke="currentColor" stroke-width="1.4" />
          <path d="M6.2 2.2h3.6M6.2 13.8h3.6" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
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
    </button>
  </div>
</template>

<style scoped>
.device-picker { position: relative; }
.device-picker::before {
  content: "";
  position: absolute;
  pointer-events: none;
  width: var(--dock-key);
  inset: 2px auto 2px 2px;
  border-radius: 5px;
  background: var(--site-panel);
  box-shadow: 0 1px 2px #0002;
  transform: translateX(calc(var(--index) * (100% + var(--dock-gap))));
  transition: transform 340ms cubic-bezier(.22, .75, .18, 1);
}
.mv-dock-icon { position: relative; }
.device-picker .mv-dock-icon.active { color: var(--site-ink); background: transparent; }
@media (prefers-reduced-motion: reduce) {
  .device-picker::before { transition: none; }
}
</style>
