<script setup>
import { computed, onBeforeUnmount, ref } from 'vue';

const props = defineProps({
  zh: Boolean,
  format: { type: Function, required: true },
});

const mac = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform || '');
const shortcut = mac ? 'Control+Shift+F' : 'Alt+Shift+F';
const feedback = ref('');
const label = computed(() => props.zh ? '格式化 ui!' : 'Format ui!');
const hint = computed(() => props.zh
  ? `格式化当前文件的 ui! 块 (${shortcut})`
  : `Format ui! blocks in this file (${shortcut})`);
let timer;

function run() {
  clearTimeout(timer);
  try {
    const changed = props.format();
    feedback.value = changed
      ? (props.zh ? '已格式化' : 'Formatted')
      : (props.zh ? '无改动' : 'No changes');
  } catch (error) {
    console.error('ui! formatting failed', error);
    feedback.value = props.zh ? '格式化失败' : 'Format failed';
  }
  timer = setTimeout(() => { feedback.value = ''; }, 1600);
  return true;
}

defineExpose({ run });
onBeforeUnmount(() => clearTimeout(timer));
</script>

<template>
  <button
    type="button"
    class="mv-format"
    :title="hint"
    :aria-label="label"
    :aria-keyshortcuts="shortcut"
    @mousedown.prevent
    @click="run"
  >
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-linecap="round" aria-hidden="true">
      <path d="M2 3h12M5 6.5h9M5 10h6M2 13.5h8" stroke-width="1.5" />
    </svg>
    <span aria-live="polite">{{ feedback || label }}</span>
  </button>
</template>

<style scoped>
.mv-format {
  display: inline-flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: center;
  gap: 5px;
  min-width: 12ch;
  margin: -4px -6px -4px auto;
  padding: 4px 6px;
  border-radius: 5px;
  color: var(--site-muted);
  font: inherit;
  white-space: nowrap;
  cursor: pointer;
}
.mv-format:hover, .mv-format:focus-visible {
  background: var(--site-rule);
  color: var(--site-ink);
}
</style>
