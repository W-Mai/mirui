<script setup>
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { deviceSummary, nativeIssueText } from './live/diagnostics.js';
import { SHELL_KIND } from './live/wire.js';
import { miruiLiveLink } from './mirvm-live-link.js';

const props = defineProps({
  zh: { type: Boolean, default: false },
  link: { type: Object, default: () => miruiLiveLink },
  projectExtensions: { type: Array, default: () => [] },
});

const emit = defineEmits(['toggle-sync', 'import-extension']);

const menuOpen = ref(false);
const rootEl = ref(null);
const fetchingExt = ref('');
const extError = ref('');
const pinBusy = ref(false);
const pinStatus = ref('');
const BAUD_RATES = [115200, 230400, 460800, 921600];

const store = computed(() => props.link || miruiLiveLink);

const extensionRows = computed(() => {
  const remote = store.value.deviceExtensions?.value || [];
  const local = Array.isArray(props.projectExtensions) ? props.projectExtensions : [];
  return remote.map((ext) => {
    const match = local.find((item) => item?.namespace === ext.namespace);
    let state = 'missing';
    if (match) {
      const sameVer = Number(match.version) === Number(ext.version);
      const sameFp = String(match.fingerprint || '').toLowerCase() === String(ext.fingerprint || '').toLowerCase();
      state = sameVer && sameFp ? 'synced' : 'outdated';
    }
    return { ...ext, state, localPath: match?.path || null };
  });
});

async function onImportExtension(ext) {
  if (!ext?.namespace || fetchingExt.value) return;
  fetchingExt.value = ext.namespace;
  extError.value = '';
  try {
    const bytes = await store.value.queryApiDesc(ext.namespace);
    emit('import-extension', {
      namespace: ext.namespace,
      version: ext.version,
      fingerprint: ext.fingerprint,
      bytes,
    });
  } catch (err) {
    extError.value = String(err?.message || err);
  } finally {
    fetchingExt.value = '';
  }
}

async function onDownloadExtension(ext) {
  if (!ext?.namespace || fetchingExt.value) return;
  fetchingExt.value = ext.namespace;
  extError.value = '';
  try {
    const bytes = await store.value.queryApiDesc(ext.namespace);
    const blob = new Blob([bytes], { type: 'application/octet-stream' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `${ext.namespace}.mrapi`;
    a.click();
    URL.revokeObjectURL(url);
  } catch (err) {
    extError.value = String(err?.message || err);
  } finally {
    fetchingExt.value = '';
  }
}

async function onPinModule(pin) {
  if (pinBusy.value || !store.value.canPinModule?.value) return;
  pinBusy.value = true;
  pinStatus.value = '';
  try {
    const res = await store.value.pinModule(pin);
    pinStatus.value = pin
      ? (props.zh ? `已固化到设备 (${res?.bytes || 0} B)` : `Pinned to device (${res?.bytes || 0} B)`)
      : (props.zh ? '已清除设备固化模块' : 'Cleared pinned module');
  } catch (err) {
    pinStatus.value = String(err?.message || err);
  } finally {
    pinBusy.value = false;
  }
}

const check = computed(() => store.value.preflight.value);
const checkLabel = computed(() => deviceSummary(check.value, props.zh));
const blocked = computed(() => ['blocked', 'too_large', 'invalid_module'].includes(check.value.status));
const badge = computed(() => {
  if (store.value.renderError.value) return props.zh ? '绘制失败' : 'Draw failed';
  if (store.value.error.value) return props.zh ? '出错' : 'Error';
  if (blocked.value) return props.zh ? '已拦截' : 'Blocked';
  if (check.value.status === 'ready') return props.zh ? '已核对' : 'Checked';
  if (check.value.status === 'pending') return props.zh ? '待编译' : 'Edited';
  if (check.value.status === 'connecting') return props.zh ? '连接中' : 'Connecting';
  if (check.value.status === 'querying') return props.zh ? '检查中' : 'Checking';
  return props.zh ? '未确认' : 'Unverified';
});

const activeProvider = computed(() => {
  const list = store.value.transports;
  return list.find((t) => t.id === store.value.transportId.value) || list[0];
});

const transportNames = computed(() =>
  store.value.transports.map((t) => (props.zh ? t.labelZh : t.label)).join(' / '),
);

const displayScaleTag = computed(() => {
  const scale = store.value.deviceDisplay?.value?.scale;
  if (!scale || scale === 1) return '';
  return Number.isInteger(scale) ? `@${scale}x` : `@${scale.toFixed(2).replace(/0+$/, '').replace(/\.$/, '')}x`;
});

const displayMetaLine = computed(() => {
  const d = store.value.deviceDisplay?.value;
  if (!d) return '';
  const parts = [];
  if (d.scale && d.scale !== 1) {
    parts.push(props.zh
      ? `物理 ${d.physicalW}×${d.physicalH} (${displayScaleTag.value})`
      : `${d.physicalW}×${d.physicalH} px (${displayScaleTag.value})`);
  }
  if (d.colorFormatLabel) {
    parts.push(d.colorFormatLabel);
  }
  if (d.screenRadius > 0) {
    parts.push(props.zh ? `圆角 R${d.screenRadius}` : `R${d.screenRadius}`);
  }
  if (Array.isArray(d.safeInsets) && d.safeInsets.some((n) => n > 0)) {
    parts.push(props.zh ? `安全区 ${d.safeInsets.join('/')}` : `safe ${d.safeInsets.join('/')}`);
  }
  const sh = store.value.deviceShell?.value;
  if (sh && sh.kind !== SHELL_KIND.NONE) {
    const names = props.zh
      ? { 1: '开发板外壳', 2: '圆表外壳', 3: '掌机外壳', 4: '宽屏外壳', 5: '参数化外壳' }
      : { 1: 'DevBoard shell', 2: 'Watch shell', 3: 'Handheld shell', 4: 'Bar shell', 5: 'Parametric shell' };
    if (names[sh.kind]) parts.push(names[sh.kind]);
  }
  return parts.join(' / ');
});

const pillTitle = computed(() => {
  const s = store.value;
  if (s.renderError.value) return s.renderError.value;
  if (s.error.value) return s.error.value;
  if (s.connected.value) {
    const ms = s.lastMs.value ? ` (${s.lastMs.value}ms)` : '';
    const vp = s.viewport.value;
    const scaleSuffix = displayScaleTag.value ? ` ${displayScaleTag.value}` : '';
    const fmt = s.deviceDisplay?.value?.colorFormatLabel ? ` ${s.deviceDisplay.value.colorFormatLabel}` : '';
    const dim = vp?.w && vp?.h ? ` | ${vp.w}×${vp.h}${scaleSuffix}${fmt}` : '';
    return `${checkLabel.value} | ${s.statusText.value}${dim} | ${s.fps.value.toFixed(1)} fps | ${s.heapKb.value} KB free | ${s.reloads.value} reloads${ms}`;
  }
  const p = activeProvider.value;
  return props.zh
    ? `${p.labelZh} — 点击连接支持 mirui-live 协议的设备`
    : `${p.label} — click to connect any mirui-live device`;
});

function onPillClick() {
  const s = store.value;
  if (s.connected.value) {
    emit('toggle-sync');
  } else if (activeProvider.value?.needsUserGesture && activeProvider.value?.supported) {
    s.connect();
  } else {
    menuOpen.value = !menuOpen.value;
  }
}

async function onPickTransport(item) {
  if (!item.supported) return;
  menuOpen.value = false;
  await store.value.selectTransport(item.id, { connectNow: true });
}

function onBaudChange(ev) {
  store.value.setSerialBaud(Number(ev.target.value));
}

function onDocPointerDown(ev) {
  if (!menuOpen.value) return;
  if (rootEl.value && !rootEl.value.contains(ev.target)) {
    menuOpen.value = false;
  }
}

function onKeyDown(ev) {
  if (ev.key === 'Escape') menuOpen.value = false;
}

onMounted(() => {
  document.addEventListener('pointerdown', onDocPointerDown);
  document.addEventListener('keydown', onKeyDown);
});

onBeforeUnmount(() => {
  document.removeEventListener('pointerdown', onDocPointerDown);
  document.removeEventListener('keydown', onKeyDown);
});
</script>

<template>
  <div ref="rootEl" class="mv-live-wrap">
    <div class="mv-live-group" role="group">
      <button
        type="button"
        class="mv-live-pill"
        :class="{
          online: store.connected.value && store.syncEnabled.value,
          paused: store.connected.value && !store.syncEnabled.value,
          err: Boolean(store.error.value || store.renderError.value) || blocked,
          pending: store.connected.value && !blocked && check.status !== 'ready',
        }"
        :title="pillTitle"
        @click="onPillClick"
      >
        <span class="mv-live-led"></span>
        <span class="mv-live-badge">{{ activeProvider?.shortLabel }}</span>
        <span class="mv-live-name" dir="auto">{{ store.deviceName.value || (zh ? (store.connected.value ? '设备' : '连接设备') : 'Device') }}</span>
        <span v-if="store.connected.value" class="mv-live-meta" role="status">{{ badge }}</span>
      </button>

      <button
        type="button"
        class="mv-live-btn"
        :title="zh ? `选择连接方式（${transportNames}）` : `Choose transport (${transportNames})`"
        :aria-expanded="menuOpen"
        @click="menuOpen = !menuOpen"
      >
        <svg width="11" height="11" viewBox="0 0 16 16" fill="none" aria-hidden="true">
          <path d="M4 6l4 4 4-4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      </button>

      <button
        v-if="store.connected.value"
        type="button"
        class="mv-live-btn"
        :title="zh ? '重连设备并重新检查模块' : 'Reconnect and check module'"
        @click="store.reconnect()"
      >
        <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
          <path d="M13.2 8a5.2 5.2 0 1 1-1.3-3.5M13.2 2.6v2.5h-2.5" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      </button>
    </div>

    <div v-if="menuOpen" class="mv-live-pop" role="menu">
      <div class="mv-live-pop-head">
        <span>{{ zh ? 'mirui-live 协议连接' : 'mirui-live Transport' }}</span>
        <span v-if="store.connected.value" class="mv-live-pop-state online">
          {{ store.viewport.value.w }}×{{ store.viewport.value.h }}<template v-if="displayScaleTag"> {{ displayScaleTag }}</template> · {{ store.heapKb.value }}K
        </span>
      </div>

      <div v-if="store.connected.value" class="mv-live-check" :class="{ blocked }">
        <strong>{{ checkLabel }}</strong>
        <span v-if="displayMetaLine">{{ displayMetaLine }}</span>
        <span v-if="check.bytes && check.status !== 'too_large'">{{ check.bytes }} / {{ check.limit }} B</span>
        <span v-for="api in check.apis?.filter(api => api.namespace !== 'lang')" :key="api.namespace">
          {{ api.namespace }} v{{ api.version }} · {{ api.count }} {{ zh ? '项调用' : 'calls' }}
        </span>
        <span v-for="(issue, i) in check.issues?.slice(1, 4)" :key="i">{{ nativeIssueText(issue, zh) }}</span>
        <span v-if="check.error">{{ check.error }}</span>
        <button v-if="check.status === 'unsupported' && check.bytes && store.syncEnabled.value"
          type="button" class="mv-live-act" @click="store.tryUnverified()">
          {{ zh ? '仅校验大小并尝试发送一次' : 'Try once with only size checked' }}
        </button>
        <button v-else-if="!['offline', 'querying', 'unsupported'].includes(check.status)"
          type="button" class="mv-live-act" @click="store.recheck()">
          {{ zh ? '重新检查' : 'Check again' }}
        </button>
      </div>

      <div v-if="store.connected.value && extensionRows.length" class="mv-live-exts">
        <div class="mv-live-exts-head">
          <span>{{ zh ? '设备扩展 API (.mrapi)' : 'Device Extensions (.mrapi)' }}</span>
        </div>
        <div v-for="ext in extensionRows" :key="ext.namespace" class="mv-live-ext-row">
          <div class="mv-live-ext-info">
            <strong>{{ ext.namespace }} <em>v{{ ext.version }}</em></strong>
            <span class="mv-live-ext-state" :class="ext.state">
              {{ ext.state === 'synced' ? (zh ? '已同步' : 'Synced') : ext.state === 'outdated' ? (zh ? '需更新' : 'Outdated') : (zh ? '未导入' : 'Missing') }}
            </span>
          </div>
          <div class="mv-live-ext-actions">
            <button
              v-if="ext.state !== 'synced'"
              type="button"
              class="mv-live-ext-btn primary"
              :disabled="Boolean(fetchingExt)"
              @click="onImportExtension(ext)"
            >
              {{ fetchingExt === ext.namespace ? (zh ? '拉取中…' : 'Loading…') : (ext.state === 'outdated' ? (zh ? '同步' : 'Sync') : (zh ? '导入' : 'Import')) }}
            </button>
            <button
              type="button"
              class="mv-live-ext-btn"
              :disabled="Boolean(fetchingExt)"
              :title="zh ? `下载 ${ext.namespace}.mrapi` : `Download ${ext.namespace}.mrapi`"
              @click="onDownloadExtension(ext)"
            >
              {{ zh ? '下载 .mrapi' : '.mrapi' }}
            </button>
          </div>
        </div>
        <div v-if="extError" class="mv-live-err">{{ extError }}</div>
      </div>

      <div v-if="store.connected.value && store.canPinModule?.value" class="mv-live-exts">
        <div class="mv-live-exts-head">
          <span>{{ zh ? '离线固化存储' : 'Standalone Storage' }}</span>
        </div>
        <div class="mv-live-ext-row">
          <div class="mv-live-ext-actions">
            <button
              type="button"
              class="mv-live-ext-btn primary"
              :disabled="pinBusy"
              @click="onPinModule(true)"
            >
              {{ pinBusy ? (zh ? '写入中…' : 'Saving…') : (zh ? '固化当前模块到设备' : 'Pin to Device') }}
            </button>
            <button
              type="button"
              class="mv-live-ext-btn"
              :disabled="pinBusy"
              @click="onPinModule(false)"
            >
              {{ zh ? '清除固化' : 'Clear Pinned' }}
            </button>
          </div>
        </div>
        <div v-if="pinStatus" class="mv-live-ext-state">{{ pinStatus }}</div>
      </div>

      <div class="mv-live-list">
        <button
          v-for="item in store.transports"
          :key="item.id"
          type="button"
          class="mv-live-opt"
          :class="{ active: item.id === store.transportId.value, disabled: !item.supported }"
          :disabled="!item.supported"
          @click="onPickTransport(item)"
        >
          <span class="mv-live-opt-dot" :class="{ on: item.id === store.transportId.value }"></span>
          <span class="mv-live-opt-body">
            <strong>
              {{ zh ? item.labelZh : item.label }}
              <em v-if="!item.supported" class="mv-live-unavail">
                {{ zh ? '浏览器不支持' : 'Unavailable' }}
              </em>
            </strong>
            <small>{{ zh ? item.descriptionZh : item.description }}</small>
          </span>
        </button>
      </div>

      <div v-if="store.transportId.value === 'webserial'" class="mv-live-baud">
        <label for="mv-serial-baud">{{ zh ? '波特率' : 'Baud' }}</label>
        <select id="mv-serial-baud" :value="store.serialBaud.value" @change="onBaudChange">
          <option v-for="b in BAUD_RATES" :key="b" :value="b">{{ b }}</option>
        </select>
      </div>

      <div v-if="store.renderError.value" class="mv-live-err" role="alert">{{ store.renderError.value }}</div>
      <div v-if="store.error.value" class="mv-live-err">{{ store.error.value }}</div>

      <div class="mv-live-pop-foot">
        <button
          type="button"
          class="mv-live-act primary"
          @click="menuOpen = false; store.connect()"
        >
          {{ store.connected.value ? (zh ? '切换设备' : 'Switch Device') : (zh ? '连接设备' : 'Connect') }}
        </button>
        <button
          v-if="store.connected.value"
          type="button"
          class="mv-live-act"
          @click="menuOpen = false; store.disconnect()"
        >
          {{ zh ? '断开' : 'Disconnect' }}
        </button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mv-live-wrap {
  position: relative;
  display: inline-flex;
  align-items: center;
}
.mv-live-group {
  display: inline-flex;
  align-items: center;
  border-radius: 8px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  overflow: hidden;
}
.mv-live-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 9px;
  border: none;
  background: transparent;
  color: var(--site-muted);
  font: 600 11.5px/1 var(--font-mono);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mv-live-pill:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-live-pill.online { color: #2f9e44; background: rgba(47, 158, 68, 0.11); }
.mv-live-pill.pending,
.mv-live-pill.paused { color: #d97706; background: rgba(217, 119, 6, 0.11); }
.mv-live-pill.err { color: #d9534f; background: rgba(217, 83, 79, 0.12); }
.mv-live-led {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--site-muted);
  opacity: 0.65;
  flex: 0 0 auto;
}
.mv-live-pill.online .mv-live-led {
  background: #22c55e;
  opacity: 1;
  box-shadow: 0 0 7px rgba(34, 197, 94, 0.75);
}
.mv-live-pill.pending .mv-live-led,
.mv-live-pill.paused .mv-live-led { background: #f59e0b; opacity: 1; }
.mv-live-pill.err .mv-live-led { background: #d9534f; opacity: 1; }
.mv-live-name {
  max-width: 14ch;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mv-live-meta {
  font-size: 10px;
  opacity: 0.78;
}
.mv-live-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 28px;
  border: none;
  border-left: 1px solid var(--site-rule-strong);
  background: transparent;
  color: var(--site-muted);
  cursor: pointer;
}
.mv-live-btn:hover { background: var(--site-hover); color: var(--site-ink); }
.mv-live-badge {
  font-size: 9.5px;
  padding: 1px 4px;
  border-radius: 4px;
  background: rgba(128, 128, 128, 0.16);
  color: inherit;
  opacity: 0.9;
}
.mv-live-pop {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  width: min(316px, calc(100vw - 24px));
  max-height: min(680px, 75vh);
  overflow-y: auto;
  padding: 10px;
  border-radius: 11px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel, #14171f);
  box-shadow: 0 14px 34px rgba(0, 0, 0, 0.34);
  z-index: 80;
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.mv-live-check {
  display: grid;
  gap: 4px;
  font-size: 12px;
  line-height: 1.45;
  overflow-wrap: anywhere;
  white-space: normal;
  color: var(--site-ink);
}
.mv-live-check.blocked strong { color: #d9534f; }
.mv-live-check .mv-live-act { justify-self: start; padding-inline: 10px; }
.mv-live-exts {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 7px 8px;
  border-radius: 8px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
}
.mv-live-exts-head {
  font: 600 10.5px/1.2 var(--font-mono);
  color: var(--site-muted);
}
.mv-live-ext-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.mv-live-ext-info {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  font: 600 11.5px/1.2 var(--font-mono);
  color: var(--site-ink);
}
.mv-live-ext-info em {
  font-style: normal;
  font-weight: 500;
  color: var(--site-muted);
  font-size: 10px;
}
.mv-live-ext-state {
  font: 600 9.5px/1 var(--font-mono);
  padding: 2px 5px;
  border-radius: 4px;
}
.mv-live-ext-state.synced {
  color: #22c55e;
  background: rgba(34, 197, 94, 0.14);
}
.mv-live-ext-state.outdated {
  color: #f59e0b;
  background: rgba(245, 158, 11, 0.14);
}
.mv-live-ext-state.missing {
  color: var(--site-muted);
  background: rgba(128, 128, 128, 0.15);
}
.mv-live-ext-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: 0 0 auto;
}
.mv-live-ext-btn {
  height: 22px;
  padding: 0 7px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel, #14171f);
  color: var(--site-ink);
  font: 600 10px/1 var(--font-ui, sans-serif);
  cursor: pointer;
}
.mv-live-ext-btn.primary {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-1);
  color: #fff;
}
.mv-live-ext-btn:disabled {
  opacity: 0.55;
  cursor: wait;
}
.mv-live-pop-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font: 600 11px/1.2 var(--font-mono);
  color: var(--site-muted);
  padding: 0 2px;
}
.mv-live-pop-state.online {
  color: #22c55e;
}
.mv-live-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.mv-live-opt {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  width: 100%;
  padding: 7px 8px;
  border-radius: 8px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--site-ink);
  text-align: left;
  cursor: pointer;
  transition: background-color 120ms ease, border-color 120ms ease;
}
.mv-live-opt:hover:not(:disabled) {
  background: var(--site-hover);
}
.mv-live-opt.active {
  border-color: color-mix(in srgb, var(--vp-c-brand-1) 55%, var(--site-rule-strong));
  background: var(--site-blue-wash);
}
.mv-live-opt.disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
.mv-live-opt-dot {
  width: 8px;
  height: 8px;
  margin-top: 4px;
  border-radius: 999px;
  border: 1.5px solid var(--site-muted);
  flex: 0 0 auto;
}
.mv-live-opt-dot.on {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-1);
}
.mv-live-opt-body {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}
.mv-live-opt-body strong {
  display: flex;
  align-items: center;
  gap: 6px;
  font: 600 11.5px/1.25 var(--font-ui, sans-serif);
}
.mv-live-opt-body small {
  font: 450 10.5px/1.3 var(--font-ui, sans-serif);
  color: var(--site-muted);
}
.mv-live-unavail {
  font: 600 9.5px/1 var(--font-mono);
  font-style: normal;
  padding: 1px 4px;
  border-radius: 4px;
  background: rgba(217, 83, 79, 0.16);
  color: #e06c75;
}
.mv-live-baud {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 6px;
  border-radius: 7px;
  background: var(--site-panel-2);
  font: 550 11px/1 var(--font-mono);
  color: var(--site-muted);
}
.mv-live-baud select {
  background: transparent;
  color: var(--site-ink);
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  padding: 2px 6px;
  font: 600 11px/1 var(--font-mono);
}
.mv-live-err {
  font: 500 10.5px/1.3 var(--font-mono);
  color: #e06c75;
  background: rgba(217, 83, 79, 0.11);
  border-radius: 6px;
  padding: 5px 7px;
  word-break: break-word;
}
.mv-live-pop-foot {
  display: flex;
  gap: 6px;
  padding-top: 2px;
}
.mv-live-act {
  flex: 1 1 0;
  height: 27px;
  border-radius: 7px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 600 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
}
.mv-live-act.primary {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-1);
  color: #fff;
}
.mv-live-act:hover {
  filter: brightness(1.06);
}
</style>
