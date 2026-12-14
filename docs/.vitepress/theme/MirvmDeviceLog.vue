<script setup>
import { computed, ref, watch } from 'vue';

const props = defineProps({
  zh: Boolean,
  records: { type: Array, required: true },
});
defineEmits(['clear']);

const open = ref(false);
const filter = ref(0);
const output = ref(null);
const following = ref(true);
const levels = ['LOG', 'ERROR', 'WARN', 'INFO', 'DEBUG', 'TRACE'];
const latest = computed(() => props.records.at(-1));
const visible = computed(() => filter.value
  ? props.records.filter(row => row.level > 0 && row.level <= filter.value)
  : props.records);

function follow() {
  following.value = true;
  if (output.value) output.value.scrollTop = output.value.scrollHeight;
}

function trackPosition({ target }) {
  following.value = target.scrollHeight - target.clientHeight - target.scrollTop < 4;
}

watch([open, filter], follow, { flush: 'post' });
watch(latest, row => {
  if (!row || following.value) follow();
}, { flush: 'post' });
</script>

<template>
  <section class="mv-device-log" :aria-label="zh ? '设备日志' : 'Device logs'">
    <div class="log-tools">
      <button type="button" class="log-toggle" :aria-expanded="open" @click="open = !open">
        <svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true" :class="{ open }">
          <path d="m6 3 5 5-5 5" stroke="currentColor" stroke-width="1.7" fill="none" stroke-linecap="round" />
        </svg>
        {{ zh ? '设备日志' : 'Device logs' }}
        <span class="log-count">{{ records.length }}</span>
        <template v-if="!open && latest">
          <span class="log-level" :data-level="latest.level">{{ levels[latest.level] || 'LOG' }}</span>
          <span class="log-preview">{{ latest.msg }}</span>
        </template>
      </button>
      <template v-if="open">
        <button v-if="!following" type="button" @click="follow">{{ zh ? '最新 ↓' : 'Latest ↓' }}</button>
        <select v-model.number="filter" :aria-label="zh ? '日志级别' : 'Log level'">
          <option :value="0">{{ zh ? '全部' : 'All levels' }}</option>
          <option :value="2">{{ zh ? '警告和错误' : 'Warnings & errors' }}</option>
          <option :value="1">{{ zh ? '错误' : 'Errors' }}</option>
        </select>
        <button type="button" :disabled="!records.length" @click="$emit('clear')">{{ zh ? '清空' : 'Clear' }}</button>
      </template>
    </div>
    <div v-if="open" ref="output" class="log-output" role="log" tabindex="0"
      :aria-label="zh ? '设备消息' : 'Device messages'" @scroll="trackPosition">
      <div v-if="!visible.length" class="log-empty">
        {{ records.length ? (zh ? '没有匹配的日志' : 'No matching logs') : (zh ? '等待设备日志' : 'Waiting for device logs') }}
      </div>
      <div v-for="row in visible" :key="row.id" class="log-line">
        <span class="log-time" :title="zh ? '本地接收时间' : 'Local time received'">{{ row.time }}</span>
        <span class="log-level" :data-level="row.level">{{ levels[row.level] || 'LOG' }}</span>
        <span class="log-text">{{ row.msg }}</span>
      </div>
    </div>
  </section>
</template>

<style scoped>
.mv-device-log {
  container-type: inline-size;
  flex: none;
  display: flex;
  flex-direction: column;
  min-width: 0;
  max-height: 38%;
  border-top: 1px solid var(--site-rule-strong);
  background: var(--code-bg, var(--site-panel));
  color: var(--site-ink);
  font: 500 12px/1.5 var(--font-mono);
}
.log-tools, .log-toggle { display: flex; align-items: center; gap: 7px; }
.log-tools {
  flex: none;
  min-width: 0;
  padding: 3px 10px 3px 5px;
  background: var(--site-panel-2);
}
.log-tools button, .log-tools select {
  font: 550 11px/1.4 var(--font-ui, sans-serif);
  border: 1px solid transparent;
  border-radius: 5px;
  height: 24px;
  padding: 0 5px;
  background: transparent;
  color: inherit;
  cursor: pointer;
  white-space: nowrap;
}
.log-tools select {
  border-color: var(--site-rule-strong);
  background: var(--site-panel);
  max-width: 40%;
  text-overflow: ellipsis;
}
.log-tools button:hover:not(:disabled) { background: var(--site-hover); }
.log-tools button:disabled { color: var(--site-muted); cursor: default; }
.log-toggle { min-width: 0; flex: 1; }
.log-toggle svg { flex: none; }
.log-toggle svg.open { transform: rotate(90deg); }
.log-count {
  padding: 0 5px;
  border-radius: 4px;
  background: var(--site-hover);
  color: var(--site-muted);
  font: 500 10px/16px var(--font-mono);
}
.log-preview {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font: 500 11px var(--font-mono);
}
.log-output {
  min-height: 0;
  height: clamp(104px, 20vh, 236px);
  overflow: auto;
  overscroll-behavior: contain;
  padding: 4px 0;
}
.log-empty { padding: 10px 12px; color: var(--site-muted); }
.log-line {
  display: grid;
  grid-template-columns: 8ch 5ch minmax(0, 1fr);
  gap: 10px;
  padding: 3px 12px;
}
.log-line:hover { background: var(--site-hover); }
.log-time { color: var(--site-muted); }
.log-level { font: 600 11px/18px var(--font-mono); color: var(--site-muted); }
.log-level[data-level="3"] { color: var(--vp-c-brand-1); }
.log-level[data-level="2"] { color: var(--vp-c-warning-1, #c58824); }
.log-level[data-level="1"] { color: var(--vp-c-danger-1, #df5656); }
.log-text { white-space: pre-wrap; overflow-wrap: anywhere; }
@container (max-width: 420px) {
  .log-tools { gap: 3px; padding-inline: 4px; }
  .log-tools select { max-width: 23%; }
  .log-line { grid-template-columns: 5ch minmax(0, 1fr); gap: 7px; padding-inline: 8px; }
  .log-time { display: none; }
}
</style>
