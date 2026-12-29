<script setup>
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue';
import { highlightMirvmCode } from './mirvm-editor';
import {
  buildMrapiDocModel,
  filterMrapiDoc,
  renderMrapiRustStub,
} from './live/mrapi-view.js';

const props = defineProps({
  ext: { type: Object, required: true },
  zh: { type: Boolean, default: false },
  hasManifest: { type: Boolean, default: false },
  fetchingDeviceExt: { type: String, default: '' },
});

const emit = defineEmits(['sync-device', 'download', 'open-manifest', 'copied']);

const viewMode = ref('docs'); // 'docs' | 'source'
const searchQuery = ref('');
const activeCategory = ref('all');
const expandedModels = ref({});
const highlightedAnchor = ref('');
const copiedKey = ref('');
const scrollEl = ref(null);
let copiedTimer;
let flashTimer;

const docModel = computed(() =>
  buildMrapiDocModel(props.ext?.info, {
    namespace: props.ext?.namespace,
    zh: props.zh,
  }),
);

const filtered = computed(() =>
  filterMrapiDoc(docModel.value, searchQuery.value, activeCategory.value),
);

const highlightedQuickStart = computed(() =>
  highlightMirvmCode(docModel.value.quickStartCode || ''),
);

const stubText = computed(() =>
  renderMrapiRustStub(props.ext?.info, {
    namespace: props.ext?.namespace,
    path: props.ext?.path,
    zh: props.zh,
  }),
);
const stubLines = computed(() => stubText.value.replace(/\n$/, '').split('\n'));
const highlightedStub = computed(() => highlightMirvmCode(stubText.value));

function initExpandedState() {
  const next = {};
  const nonRoots = docModel.value.childModels || [];
  // Expand all when compact (<= 3); otherwise expand the first 2 so users see
  // immediate concrete examples while keeping the full module tree scannable.
  const autoOpenCount = nonRoots.length <= 3 ? nonRoots.length : 2;
  nonRoots.forEach((m, idx) => {
    next[m.name] = idx < autoOpenCount;
  });
  expandedModels.value = next;
}

watch(
  () => [props.ext?.path, props.ext?.info?.fingerprint],
  () => {
    searchQuery.value = '';
    activeCategory.value = 'all';
    initExpandedState();
  },
  { immediate: true },
);

const allChildrenExpanded = computed(() => {
  const list = filtered.value?.childModels || [];
  if (!list.length) return false;
  return list.every((m) => isModelExpanded(m.name));
});

function isModelExpanded(name) {
  if (searchQuery.value.trim()) return true;
  return Boolean(expandedModels.value[name]);
}

function toggleModel(name) {
  expandedModels.value = {
    ...expandedModels.value,
    [name]: !isModelExpanded(name),
  };
}

function toggleAllChildren() {
  const list = filtered.value?.childModels || [];
  const nextOpen = !allChildrenExpanded.value;
  const next = { ...expandedModels.value };
  for (const m of list) {
    next[m.name] = nextOpen;
  }
  expandedModels.value = next;
}

function jumpToChildModel(typeName) {
  activeCategory.value = 'all';
  expandedModels.value = { ...expandedModels.value, [typeName]: true };
  nextTick(() => {
    const anchor = `mrapi-model-${typeName}`;
    const escapedAnchor = typeof CSS !== 'undefined' && typeof CSS.escape === 'function'
      ? CSS.escape(anchor)
      : anchor.replace(/["\\\]]/g, '\\$&');
    const el = scrollEl.value?.querySelector?.(`[data-mrapi-anchor="${escapedAnchor}"]`);
    if (el && typeof el.scrollIntoView === 'function') {
      el.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
    highlightedAnchor.value = anchor;
    clearTimeout(flashTimer);
    flashTimer = setTimeout(() => {
      highlightedAnchor.value = '';
    }, 1300);
  });
}

function highlightInline(code) {
  return highlightMirvmCode(String(code || ''));
}

async function copySnippet(key, text, label) {
  if (!text) return;
  try {
    await navigator.clipboard?.writeText(text);
  } catch {
    // Fallback ignored in restricted headless contexts; still give visual feedback.
  }
  copiedKey.value = key;
  clearTimeout(copiedTimer);
  copiedTimer = setTimeout(() => {
    copiedKey.value = '';
  }, 1500);
  emit('copied', label || text);
}

onBeforeUnmount(() => {
  clearTimeout(copiedTimer);
  clearTimeout(flashTimer);
});
</script>

<template>
  <div class="mri-shell">
    <!-- Sticky Header -->
    <div class="mri-header">
      <div class="mri-header-top">
        <div class="mri-identity">
          <span class="mri-badge">.mrapi</span>
          <strong class="mri-ns">{{ docModel.namespace }}</strong>
          <span v-if="docModel.version != null" class="mri-pill">v{{ docModel.version }}</span>
          <span v-if="ext.deviceState === 'synced'" class="mri-pill ok">
            {{ zh ? '已与设备同步' : 'Synced' }}
          </span>
          <span v-else-if="ext.deviceState === 'outdated'" class="mri-pill warn">
            {{ zh ? '设备有更新' : 'Update available' }}
          </span>
        </div>

        <div class="mri-actions">
          <div class="mri-seg" role="tablist" :aria-label="zh ? '预览模式' : 'View mode'">
            <button
              type="button"
              role="tab"
              class="mri-seg-btn"
              :class="{ active: viewMode === 'docs' }"
              :aria-selected="viewMode === 'docs'"
              @click="viewMode = 'docs'"
            >
              {{ zh ? '文档' : 'Docs' }}
            </button>
            <button
              type="button"
              role="tab"
              class="mri-seg-btn"
              :class="{ active: viewMode === 'source' }"
              :aria-selected="viewMode === 'source'"
              @click="viewMode = 'source'"
            >
              {{ zh ? '源码 .rs' : 'Rust .rs' }}
            </button>
          </div>

          <button
            v-if="ext.deviceState === 'outdated'"
            type="button"
            class="mri-btn primary"
            :disabled="Boolean(fetchingDeviceExt)"
            @click="emit('sync-device', $event)"
          >
            {{ zh ? '同步设备' : 'Sync' }}
          </button>
          <button
            type="button"
            class="mri-btn"
            @click="emit('download')"
          >
            {{ zh ? '下载 .mrapi' : 'Download' }}
          </button>
          <button
            v-if="hasManifest"
            type="button"
            class="mri-btn"
            @click="emit('open-manifest')"
          >
            mirvm.toml
          </button>
        </div>
      </div>

      <!-- Search + Category Bar (Docs Mode) -->
      <div v-if="viewMode === 'docs'" class="mri-toolbar">
        <div class="mri-search">
          <svg class="mri-search-ico" viewBox="0 0 16 16" width="13" height="13" aria-hidden="true">
            <circle cx="7" cy="7" r="4.5" fill="none" stroke="currentColor" stroke-width="1.4" />
            <path d="M10.5 10.5L14 14" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
          </svg>
          <input
            v-model="searchQuery"
            type="text"
            class="mri-search-input"
            :placeholder="zh ? '搜索模块、字段、方法、事件或类型…' : 'Filter models, fields, methods, events, types…'"
          />
          <button
            v-if="searchQuery"
            type="button"
            class="mri-search-clear"
            :aria-label="zh ? '清空搜索' : 'Clear filter'"
            @click="searchQuery = ''"
          >×</button>
        </div>

        <div class="mri-filter-row">
          <div v-if="docModel.categories.length > 1" class="mri-cat-pills">
            <button
              type="button"
              class="mri-cat"
              :class="{ active: activeCategory === 'all' }"
              @click="activeCategory = 'all'"
            >
              {{ zh ? '全部' : 'All' }}
            </button>
            <button
              v-for="cat in docModel.categories"
              :key="cat.id"
              type="button"
              class="mri-cat"
              :class="{ active: activeCategory === cat.id }"
              @click="activeCategory = cat.id"
            >
              {{ zh ? cat.labelZh : cat.labelEn }}
              <span>{{ cat.count }}</span>
            </button>
          </div>
          <button
            v-if="(filtered?.childModels?.length || 0) > 1 && !searchQuery.trim()"
            type="button"
            class="mri-expand-all"
            @click="toggleAllChildren"
          >
            {{ allChildrenExpanded ? (zh ? '收起子模块' : 'Collapse all') : (zh ? '展开全部' : 'Expand all') }}
          </button>
        </div>
      </div>
    </div>

    <!-- Mode A: Human-Readable Interactive API Reference -->
    <div v-if="viewMode === 'docs'" ref="scrollEl" class="mri-scroll">
      <div class="mri-body">
        <!-- Quick Start Card (hidden while filtering so matches appear immediately) -->
        <section v-if="!filtered?.hasFilter && docModel.quickStartCode" class="mri-quickstart">
          <div class="mri-qs-head">
            <span class="mri-qs-title">{{ zh ? '快速接入' : 'Quick Start' }}</span>
            <button
              type="button"
              class="mri-copy-btn"
              :class="{ copied: copiedKey === 'qs' }"
              @click="copySnippet('qs', docModel.quickStartCode, zh ? '快速接入代码' : 'Quick start')"
            >
              {{ copiedKey === 'qs' ? (zh ? '已复制' : 'Copied') : (zh ? '复制示例' : 'Copy') }}
            </button>
          </div>
          <pre class="mri-code-block"><code v-html="highlightedQuickStart"></code></pre>
        </section>

        <!-- Empty Search State -->
        <div v-if="filtered && filtered.totalMatches === 0" class="mri-empty">
          <span>{{ zh ? `没有匹配 "${searchQuery}" 的接口` : `No API items matching "${searchQuery}"` }}</span>
          <button type="button" class="mri-btn" @click="searchQuery = ''; activeCategory = 'all'">
            {{ zh ? '重置筛选' : 'Reset filter' }}
          </button>
        </div>

        <!-- Root Singleton Entry Model(s) -->
        <section
          v-for="root in (filtered?.rootModels || [])"
          :key="root.name"
          class="mri-root-card"
          :data-mrapi-anchor="root.anchorId"
        >
          <div class="mri-root-head">
            <div class="mri-root-title">
              <span class="mri-entry-pill">{{ zh ? '入口模型' : 'Entry' }}</span>
              <code class="mri-decl" v-html="highlightInline(`model!(${root.name})`)"></code>
            </div>
            <button
              type="button"
              class="mri-copy-btn"
              :class="{ copied: copiedKey === `root:${root.name}` }"
              @click="copySnippet(`root:${root.name}`, `${root.varName}: model!(${root.name})`, `${root.varName}: model!(${root.name})`)"
            >
              {{ copiedKey === `root:${root.name}` ? (zh ? '已复制' : 'Copied') : (zh ? '复制参数' : 'Copy param') }}
            </button>
          </div>
          <p class="mri-root-hint">
            {{
              zh
                ? `在 #[compose] 或 #[event] 参数中声明 ${root.varName}: model!(${root.name})，即可按下方子模块路径访问状态与方法。`
                : `Inject ${root.varName}: model!(${root.name}) in any #[compose] or #[event] to access the sub-modules below.`
            }}
          </p>

          <!-- Clickable Owned Sub-Module Directory -->
          <div v-if="root.ownedChildren.length" class="mri-child-grid">
            <button
              v-for="child in root.ownedChildren"
              :key="child.name"
              type="button"
              class="mri-child-tile"
              @click="jumpToChildModel(child.ty)"
            >
              <div class="mri-tile-top">
                <code class="mri-tile-path">.{{ child.name }}</code>
                <span class="mri-tile-arrow" aria-hidden="true">↘</span>
              </div>
              <div class="mri-tile-sub">
                <span class="mri-tile-ty">{{ child.ty }}</span>
                <span class="mri-tile-stat">
                  {{ child.fieldCount }} {{ zh ? '状态' : 'state' }} / {{ child.methodCount }} {{ zh ? '方法' : 'fn' }}
                </span>
              </div>
            </button>
          </div>

          <!-- Direct state/methods on root singleton if any -->
          <div v-if="root.stateFields.length" class="mri-subblock">
            <div class="mri-sublabel">{{ zh ? '响应式状态' : 'State' }}</div>
            <div class="mri-rows">
              <button
                v-for="f in root.stateFields"
                :key="f.name"
                type="button"
                class="mri-row"
                :title="zh ? `点击复制 ${f.copySnippet}` : `Click to copy ${f.copySnippet}`"
                @click="copySnippet(`rf:${root.name}.${f.name}`, f.copySnippet, f.copySnippet)"
              >
                <span class="mri-row-left">
                  <span v-if="f.observed" class="mri-obs-dot" :title="zh ? '响应式字段 (#[observe])' : 'Observed reactive field'"></span>
                  <code class="mri-decl" v-html="highlightInline(f.declCode)"></code>
                </span>
                <span class="mri-row-right">
                  <span v-if="copiedKey === `rf:${root.name}.${f.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                  <code v-else class="mri-getter">{{ f.getterExpr }}</code>
                </span>
              </button>
            </div>
          </div>

          <div v-if="root.methods.length" class="mri-subblock">
            <div class="mri-sublabel">{{ zh ? '方法' : 'Methods' }}</div>
            <div class="mri-rows">
              <button
                v-for="fnItem in root.methods"
                :key="fnItem.name"
                type="button"
                class="mri-row"
                :title="zh ? `点击复制 ${fnItem.copySnippet}` : `Click to copy ${fnItem.copySnippet}`"
                @click="copySnippet(`rm:${root.name}.${fnItem.name}`, fnItem.copySnippet, fnItem.copySnippet)"
              >
                <code class="mri-decl mri-sig" v-html="highlightInline(fnItem.compactDecl)"></code>
                <span class="mri-row-right">
                  <span v-if="copiedKey === `rm:${root.name}.${fnItem.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                  <template v-else>
                    <span v-if="fnItem.mutates" class="mri-mut-pill">mut</span>
                    <span class="mri-copy-hint">{{ zh ? '复制' : 'Copy' }}</span>
                  </template>
                </span>
              </button>
            </div>
          </div>
        </section>

        <!-- Child / Standalone Model Cards -->
        <section v-if="filtered?.childModels?.length" class="mri-group">
          <div class="mri-group-title">
            {{
              docModel.rootModels.length
                ? (zh ? '子模块详情' : 'Sub-Modules')
                : (zh ? '模型' : 'Models')
            }}
            <span>{{ filtered.childModels.length }}</span>
          </div>

          <div
            v-for="m in filtered.childModels"
            :key="m.name"
            class="mri-card"
            :class="{
              expanded: isModelExpanded(m.name),
              flash: highlightedAnchor === m.anchorId,
            }"
            :data-mrapi-anchor="m.anchorId"
          >
            <button
              type="button"
              class="mri-card-toggle"
              :aria-expanded="isModelExpanded(m.name)"
              @click="toggleModel(m.name)"
            >
              <svg class="mri-chev" :class="{ open: isModelExpanded(m.name) }" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true">
                <path d="M4.2 2.4L7.8 6L4.2 9.6" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
              </svg>
              <code class="mri-card-path">{{ m.isOwnedChild ? m.accessPath : m.name }}</code>
              <span v-if="m.isOwnedChild" class="mri-card-type">{{ m.name }}</span>
              <span class="mri-card-counts">
                <span v-if="m.fieldCount">{{ m.fieldCount }} {{ zh ? '状态' : 'state' }}</span>
                <span v-if="m.methodCount">{{ m.methodCount }} {{ zh ? '方法' : 'fn' }}</span>
              </span>
            </button>

            <div v-if="isModelExpanded(m.name)" class="mri-card-body">
              <div v-if="m.stateFields.length" class="mri-subblock">
                <div class="mri-sublabel">
                  <span>{{ zh ? '响应式状态' : 'Reactive State' }}</span>
                  <span class="mri-sublabel-note">{{ zh ? '点击行复制读取表达式' : 'Click row to copy getter' }}</span>
                </div>
                <div class="mri-rows">
                  <button
                    v-for="f in m.stateFields"
                    :key="f.name"
                    type="button"
                    class="mri-row"
                    :title="zh ? `点击复制 ${f.copySnippet}` : `Click to copy ${f.copySnippet}`"
                    @click="copySnippet(`f:${m.name}.${f.name}`, f.copySnippet, f.copySnippet)"
                  >
                    <span class="mri-row-left">
                      <span v-if="f.observed" class="mri-obs-dot" :title="zh ? '响应式字段 (#[observe])' : 'Observed reactive field'"></span>
                      <code class="mri-decl" v-html="highlightInline(f.declCode)"></code>
                    </span>
                    <span class="mri-row-right">
                      <span v-if="copiedKey === `f:${m.name}.${f.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                      <code v-else class="mri-getter">{{ m.isOwnedChild ? `.${f.name}()` : f.getterExpr }}</code>
                    </span>
                  </button>
                </div>
              </div>

              <div v-if="m.methods.length" class="mri-subblock">
                <div class="mri-sublabel">
                  <span>{{ zh ? '方法' : 'Methods' }}</span>
                  <span class="mri-sublabel-note">{{ zh ? '点击行复制调用' : 'Click row to copy call' }}</span>
                </div>
                <div class="mri-rows">
                  <button
                    v-for="fnItem in m.methods"
                    :key="fnItem.name"
                    type="button"
                    class="mri-row"
                    :title="zh ? `点击复制 ${fnItem.copySnippet}` : `Click to copy ${fnItem.copySnippet}`"
                    @click="copySnippet(`m:${m.name}.${fnItem.name}`, fnItem.copySnippet, fnItem.copySnippet)"
                  >
                    <code class="mri-decl mri-sig" v-html="highlightInline(fnItem.compactDecl)"></code>
                    <span class="mri-row-right">
                      <span v-if="copiedKey === `m:${m.name}.${fnItem.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                      <template v-else>
                        <span v-if="fnItem.mutates" class="mri-mut-pill">mut</span>
                        <span class="mri-copy-hint">{{ zh ? '复制' : 'Copy' }}</span>
                      </template>
                    </span>
                  </button>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Events (with Inline Payload Fields) -->
        <section v-if="filtered?.events?.length" class="mri-group">
          <div class="mri-group-title">
            {{ zh ? '事件' : 'Events' }}
            <span>{{ filtered.events.length }}</span>
          </div>
          <div class="mri-card expanded">
            <div class="mri-card-body mri-card-body-solo">
              <div class="mri-rows">
                <button
                  v-for="ev in filtered.events"
                  :key="ev.name"
                  type="button"
                  class="mri-row mri-event-row"
                  :title="zh ? `点击复制 ${ev.copySnippet}` : `Click to copy ${ev.copySnippet}`"
                  @click="copySnippet(`ev:${ev.name}`, ev.copySnippet, ev.name)"
                >
                  <div class="mri-event-main">
                    <div class="mri-event-head">
                      <code class="mri-decl" v-html="highlightInline(`on ${ev.name}(ev)`)"></code>
                      <span v-if="ev.emittable" class="mri-pill">{{ zh ? '可触发' : 'emittable' }}</span>
                    </div>
                    <div v-if="ev.payloadFields.length" class="mri-event-fields">
                      <code
                        v-for="pf in ev.payloadFields"
                        :key="pf.name"
                        class="mri-field-chip"
                        v-html="highlightInline(`ev.${pf.name}: ${pf.ty}`)"
                      ></code>
                    </div>
                    <div v-else-if="ev.payload && ev.payload !== '()' && ev.payload !== ev.name" class="mri-event-fields">
                      <code class="mri-field-chip" v-html="highlightInline(ev.payload)"></code>
                    </div>
                  </div>
                  <span class="mri-row-right">
                    <span v-if="copiedKey === `ev:${ev.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                    <span v-else class="mri-copy-hint">{{ zh ? '复制' : 'Copy' }}</span>
                  </span>
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- Widgets -->
        <section v-if="filtered?.widgets?.length" class="mri-group">
          <div class="mri-group-title">
            {{ zh ? '控件' : 'Widgets' }}
            <span>{{ filtered.widgets.length }}</span>
          </div>
          <div v-for="w in filtered.widgets" :key="w.name" class="mri-card expanded">
            <div class="mri-card-static-head">
              <code class="mri-decl" v-html="highlightInline(`widget ${w.name}`)"></code>
              <span class="mri-card-counts">{{ w.props.length }} {{ zh ? '属性' : 'props' }}</span>
            </div>
            <div v-if="w.props.length" class="mri-card-body">
              <div class="mri-rows">
                <div v-for="p in w.props" :key="p.name" class="mri-row mri-row-static">
                  <code class="mri-decl" v-html="highlightInline(`${p.name}: ${p.ty}`)"></code>
                  <span v-if="p.reactive" class="mri-pill ok">$ reactive</span>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Composes -->
        <section v-if="filtered?.composes?.length" class="mri-group">
          <div class="mri-group-title">
            {{ zh ? '组件' : 'Composes' }}
            <span>{{ filtered.composes.length }}</span>
          </div>
          <div class="mri-card expanded">
            <div class="mri-card-body mri-card-body-solo">
              <div class="mri-rows">
                <button
                  v-for="c in filtered.composes"
                  :key="c.name"
                  type="button"
                  class="mri-row"
                  @click="copySnippet(`cp:${c.name}`, c.copySnippet, c.name)"
                >
                  <code class="mri-decl mri-sig" v-html="highlightInline(c.signature)"></code>
                  <span class="mri-row-right">
                    <span v-if="copiedKey === `cp:${c.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                    <span v-else class="mri-copy-hint">{{ zh ? '复制' : 'Copy' }}</span>
                  </span>
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- Standalone Types & Enums -->
        <section v-if="filtered?.types?.length" class="mri-group">
          <div class="mri-group-title">
            {{ zh ? '枚举与类型' : 'Enums & Types' }}
            <span>{{ filtered.types.length }}</span>
          </div>
          <div v-for="t in filtered.types" :key="t.name" class="mri-card expanded">
            <div class="mri-card-static-head">
              <code
                class="mri-decl"
                v-html="highlightInline(`${t.kind === 'enum' ? 'enum' : t.kind === 'struct' ? 'struct' : 'type'} ${t.name}`)"
              ></code>
              <span class="mri-pill">{{ t.kind }}</span>
            </div>
            <div v-if="t.variants.length" class="mri-card-body">
              <div class="mri-variant-chips">
                <button
                  v-for="v in t.variants"
                  :key="v"
                  type="button"
                  class="mri-vchip"
                  :title="zh ? `点击复制 ${t.name}::${String(v).split(/[( {]/)[0]}` : `Copy ${t.name}::${String(v).split(/[( {]/)[0]}`"
                  @click="copySnippet(`v:${t.name}.${v}`, `${t.name}::${String(v).split(/[( {]/)[0]}`, `${t.name}::${String(v).split(/[( {]/)[0]}`)"
                >
                  <code v-html="highlightInline(v)"></code>
                </button>
              </div>
            </div>
            <div v-else-if="t.fields.length" class="mri-card-body">
              <div class="mri-rows">
                <div v-for="f in t.fields" :key="f.name" class="mri-row mri-row-static">
                  <code class="mri-decl" v-html="highlightInline(`${f.name}: ${f.ty}`)"></code>
                </div>
              </div>
            </div>
          </div>
        </section>

        <!-- Free Functions & Constants -->
        <section v-if="filtered?.functions?.length || filtered?.consts?.length" class="mri-group">
          <div class="mri-group-title">
            {{ zh ? '函数与常量' : 'Functions & Constants' }}
            <span>{{ (filtered.functions?.length || 0) + (filtered.consts?.length || 0) }}</span>
          </div>
          <div class="mri-card expanded">
            <div class="mri-card-body mri-card-body-solo">
              <div class="mri-rows">
                <button
                  v-for="c in (filtered.consts || [])"
                  :key="`const:${c.path}::${c.name}`"
                  type="button"
                  class="mri-row"
                  @click="copySnippet(`c:${c.path}::${c.name}`, c.copySnippet, c.copySnippet)"
                >
                  <code class="mri-decl" v-html="highlightInline(c.declCode)"></code>
                  <span class="mri-row-right">
                    <span v-if="copiedKey === `c:${c.path}::${c.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                    <span v-else class="mri-copy-hint">{{ zh ? '复制' : 'Copy' }}</span>
                  </span>
                </button>
                <button
                  v-for="fnItem in (filtered.functions || [])"
                  :key="`fn:${fnItem.path}::${fnItem.name}`"
                  type="button"
                  class="mri-row"
                  @click="copySnippet(`fn:${fnItem.path}::${fnItem.name}`, fnItem.copySnippet, fnItem.copySnippet)"
                >
                  <code class="mri-decl mri-sig" v-html="highlightInline(fnItem.signature)"></code>
                  <span class="mri-row-right">
                    <span v-if="copiedKey === `fn:${fnItem.path}::${fnItem.name}`" class="mri-copied-tag">{{ zh ? '已复制' : 'Copied' }}</span>
                    <span v-else class="mri-copy-hint">{{ zh ? '复制' : 'Copy' }}</span>
                  </span>
                </button>
              </div>
            </div>
          </div>
        </section>

        <!-- Quiet Metadata Footer -->
        <footer class="mri-footer">
          <span>{{ ext.path }}</span>
          <span v-if="docModel.callableCount">{{ docModel.callableCount }} {{ zh ? '个接口' : 'callables' }}</span>
          <span v-if="ext.bytes?.length">{{ (ext.bytes.length / 1024).toFixed(1) }} KB</span>
          <button
            v-if="docModel.fingerprint"
            type="button"
            class="mri-fp-btn"
            :title="zh ? '点击复制 ABI 指纹' : 'Click to copy ABI fingerprint'"
            @click="copySnippet('fp', docModel.fingerprint, docModel.fingerprint)"
          >
            {{ copiedKey === 'fp' ? (zh ? '已复制指纹' : 'FP copied') : `FP ${docModel.fingerprint}` }}
          </button>
        </footer>
      </div>
    </div>

    <!-- Mode B: Full Syntax-Highlighted Rust Interface File (.mrapi.rs) -->
    <div v-else class="mri-source-wrap">
      <div class="mri-source-banner">
        <span>
          {{
            zh
              ? `由 ${ext.path} 自动解码生成的只读 Rust 接口声明`
              : `Read-only Rust declarations decoded from ${ext.path}`
          }}
        </span>
        <button
          type="button"
          class="mri-copy-btn"
          :class="{ copied: copiedKey === 'stub' }"
          @click="copySnippet('stub', stubText, `${docModel.namespace}.mrapi.rs`)"
        >
          {{ copiedKey === 'stub' ? (zh ? '已复制' : 'Copied') : (zh ? '复制声明' : 'Copy Rust') }}
        </button>
      </div>
      <div class="mri-source-scroll">
        <div class="mri-code-inner" :style="{ '--ln-w': Math.max(2, String(stubLines.length).length) + 'ch' }">
          <div class="mri-code-gutter" aria-hidden="true">
            <div v-for="(_, idx) in stubLines" :key="idx" class="mri-code-ln">{{ idx + 1 }}</div>
          </div>
          <pre class="mri-code-pre"><code v-html="highlightedStub"></code></pre>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mri-shell {
  width: 100%;
  height: 100%;
  min-height: 0;
  display: flex;
  flex-direction: column;
  background: var(--site-bg, var(--site-panel));
  color: var(--site-ink);
}

.mri-header {
  flex: 0 0 auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 14px;
  border-bottom: 1px solid var(--site-rule);
  background: var(--site-panel);
}

.mri-header-top {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.mri-identity {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  flex-wrap: wrap;
}

.mri-badge {
  padding: 2px 6px;
  border-radius: 5px;
  background: rgba(139, 92, 246, 0.16);
  color: #a78bfa;
  font: 650 10.5px/1.2 var(--font-mono);
}

.mri-ns {
  font: 700 14.5px/1.2 var(--font-ui, sans-serif);
  letter-spacing: -0.01em;
  color: var(--site-ink);
}

.mri-pill {
  padding: 2px 6px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  font: 600 10px/1.25 var(--font-mono);
  color: var(--site-muted);
}
.mri-pill.ok {
  color: #22c55e;
  border-color: rgba(34, 197, 94, 0.35);
  background: rgba(34, 197, 94, 0.12);
}
.mri-pill.warn {
  color: #f59e0b;
  border-color: rgba(245, 158, 11, 0.35);
  background: rgba(245, 158, 11, 0.12);
}

.mri-actions {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.mri-btn {
  height: 26px;
  padding: 0 9px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease;
}
.mri-btn:hover { border-color: var(--vp-c-brand-1); background: var(--site-hover); }
.mri-btn:disabled { opacity: 0.55; cursor: not-allowed; }
.mri-btn.primary {
  border-color: transparent;
  background: var(--vp-c-brand-1);
  color: #fff;
}
.mri-btn.primary:hover { filter: brightness(1.08); }

.mri-seg {
  display: inline-flex;
  padding: 2px;
  border-radius: 7px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
}
.mri-seg-btn {
  height: 22px;
  padding: 0 9px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--site-muted);
  font: 600 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}
.mri-seg-btn:hover { color: var(--site-ink); }
.mri-seg-btn.active {
  background: var(--site-panel);
  color: var(--site-ink);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.18);
}

.mri-toolbar {
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.mri-search {
  position: relative;
  display: flex;
  align-items: center;
}
.mri-search-ico {
  position: absolute;
  left: 9px;
  color: var(--site-muted);
  pointer-events: none;
}
.mri-search-input {
  width: 100%;
  height: 28px;
  padding: 0 26px 0 28px;
  border-radius: 7px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 500 12px/1 var(--font-ui, sans-serif);
  outline: none;
  transition: border-color 120ms ease;
}
.mri-search-input:focus { border-color: var(--vp-c-brand-1); }
.mri-search-input::placeholder { color: var(--site-muted); opacity: 0.78; }
.mri-search-clear {
  position: absolute;
  right: 6px;
  width: 18px;
  height: 18px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--site-muted);
  font-size: 14px;
  line-height: 1;
  cursor: pointer;
}
.mri-search-clear:hover { color: var(--site-ink); background: var(--site-hover); }

.mri-filter-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}
.mri-cat-pills {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex-wrap: wrap;
}
.mri-cat {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 23px;
  padding: 0 8px;
  border-radius: 999px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--site-muted);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease, border-color 120ms ease;
}
.mri-cat:hover { color: var(--site-ink); background: var(--site-hover); }
.mri-cat.active {
  background: color-mix(in srgb, var(--vp-c-brand-1) 14%, var(--site-panel-2));
  border-color: color-mix(in srgb, var(--vp-c-brand-1) 38%, transparent);
  color: var(--site-ink);
}
.mri-cat span {
  font: 600 10px/1 var(--font-mono);
  opacity: 0.72;
}

.mri-expand-all {
  border: 0;
  background: transparent;
  color: var(--site-muted);
  font: 550 11px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  padding: 3px 6px;
  border-radius: 5px;
}
.mri-expand-all:hover { color: var(--site-ink); background: var(--site-hover); }

/* Scrollable Docs Canvas */
.mri-scroll {
  flex: 1 1 0;
  min-height: 0;
  overflow-y: auto;
  padding: 14px 16px 24px;
}

.mri-body {
  max-width: 780px;
  display: flex;
  flex-direction: column;
  gap: 16px;
}

/* Quick Start */
.mri-quickstart {
  border-radius: 10px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  overflow: hidden;
}
.mri-qs-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 7px 11px;
  border-bottom: 1px solid var(--site-rule);
  background: var(--site-panel-2);
}
.mri-qs-title {
  font: 650 11px/1 var(--font-ui, sans-serif);
  color: var(--site-muted);
}
.mri-code-block {
  margin: 0;
  padding: 10px 12px;
  overflow-x: auto;
  font: 500 11.5px/1.55 var(--font-mono);
  color: var(--site-ink);
}
.mri-code-block code { font-family: inherit; }

.mri-copy-btn {
  height: 22px;
  padding: 0 8px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  color: var(--site-muted);
  font: 600 10.5px/1 var(--font-ui, sans-serif);
  cursor: pointer;
  transition: border-color 120ms ease, color 120ms ease;
}
.mri-copy-btn:hover { color: var(--site-ink); border-color: var(--vp-c-brand-1); }
.mri-copy-btn.copied { color: #22c55e; border-color: rgba(34, 197, 94, 0.45); }

.mri-empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 10px;
  padding: 28px 16px;
  border-radius: 10px;
  border: 1px dashed var(--site-rule-strong);
  color: var(--site-muted);
  font: 500 12.5px/1.4 var(--font-ui, sans-serif);
}

/* Root Entry Card */
.mri-root-card {
  border-radius: 11px;
  border: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 36%, var(--site-rule-strong));
  background: var(--site-panel);
  padding: 12px 13px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.mri-root-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}
.mri-root-title {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}
.mri-entry-pill {
  padding: 2px 7px;
  border-radius: 5px;
  background: color-mix(in srgb, var(--vp-c-brand-1) 18%, transparent);
  color: var(--vp-c-brand-1);
  font: 700 10.5px/1.3 var(--font-ui, sans-serif);
}
.mri-root-hint {
  margin: 0;
  font: 450 12px/1.5 var(--font-ui, sans-serif);
  color: var(--site-muted);
}

.mri-child-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
  gap: 7px;
}
.mri-child-tile {
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  text-align: left;
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease, transform 120ms ease;
}
.mri-child-tile:hover {
  border-color: var(--vp-c-brand-1);
  background: var(--site-hover);
  transform: translateY(-1px);
}
.mri-tile-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.mri-tile-path {
  font: 700 12px/1.2 var(--font-mono);
  color: var(--site-ink);
}
.mri-tile-arrow {
  font-size: 11px;
  color: var(--site-muted);
  opacity: 0.65;
}
.mri-child-tile:hover .mri-tile-arrow { opacity: 1; color: var(--vp-c-brand-1); }
.mri-tile-sub {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  font: 500 10.5px/1.2 var(--font-ui, sans-serif);
  color: var(--site-muted);
}
.mri-tile-ty {
  font-family: var(--font-mono);
  font-size: 10px;
  opacity: 0.78;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mri-tile-stat { flex: 0 0 auto; font-size: 10px; }

/* Section Groups */
.mri-group {
  display: flex;
  flex-direction: column;
  gap: 8px;
}
.mri-group-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font: 650 11.5px/1.2 var(--font-ui, sans-serif);
  color: var(--site-muted);
  padding: 0 2px;
}
.mri-group-title span {
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--site-panel-2);
  font: 600 10px/1.2 var(--font-mono);
}

/* Collapsible & Static Cards */
.mri-card {
  border-radius: 10px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  overflow: hidden;
  transition: border-color 180ms ease, box-shadow 180ms ease;
}
.mri-card.flash {
  border-color: var(--vp-c-brand-1);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--vp-c-brand-1) 24%, transparent);
}

.mri-card-toggle {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 9px 12px;
  border: 0;
  background: transparent;
  color: var(--site-ink);
  text-align: left;
  cursor: pointer;
  transition: background-color 120ms ease;
}
.mri-card-toggle:hover { background: var(--site-hover); }
.mri-card.expanded > .mri-card-toggle {
  border-bottom: 1px solid var(--site-rule);
  background: var(--site-panel-2);
}

.mri-card-static-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 8px 12px;
  border-bottom: 1px solid var(--site-rule);
  background: var(--site-panel-2);
}

.mri-chev {
  flex: 0 0 auto;
  color: var(--site-muted);
  transition: transform 140ms ease, color 140ms ease;
}
.mri-chev.open { transform: rotate(90deg); color: var(--site-ink); }

.mri-card-path {
  font: 700 12.5px/1.2 var(--font-mono);
  color: var(--site-ink);
}
.mri-card-type {
  font: 500 11px/1.2 var(--font-mono);
  color: var(--site-muted);
}
.mri-card-counts {
  margin-left: auto;
  display: inline-flex;
  gap: 8px;
  font: 500 10.5px/1.2 var(--font-ui, sans-serif);
  color: var(--site-muted);
}

.mri-card-body {
  padding: 8px 10px 10px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.mri-card-body-solo { padding: 6px 8px; }

.mri-subblock {
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.mri-sublabel {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 2px 6px;
  font: 600 10.5px/1.2 var(--font-ui, sans-serif);
  color: var(--site-muted);
}
.mri-sublabel-note {
  font-weight: 450;
  font-size: 10px;
  opacity: 0.72;
}

.mri-rows {
  display: flex;
  flex-direction: column;
  gap: 2px;
}
.mri-row {
  width: 100%;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 5px 8px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--site-ink);
  text-align: left;
  cursor: pointer;
  transition: background-color 100ms ease;
}
.mri-row:hover { background: var(--site-hover); }
.mri-row-static { cursor: default; }
.mri-row-static:hover { background: transparent; }

.mri-row-left {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  min-width: 0;
}
.mri-obs-dot {
  width: 6px;
  height: 6px;
  border-radius: 999px;
  flex: 0 0 auto;
  background: #34d399;
}

.mri-decl {
  font: 500 12px/1.45 var(--font-mono);
  color: var(--site-ink);
  word-break: break-word;
}
.mri-sig { min-width: 0; }

.mri-row-right {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.mri-getter {
  font: 500 11px/1.2 var(--font-mono);
  color: var(--site-muted);
  opacity: 0.78;
}
.mri-row:hover .mri-getter { color: var(--vp-c-brand-1); opacity: 1; }
.mri-mut-pill {
  padding: 1px 5px;
  border-radius: 4px;
  background: rgba(245, 158, 11, 0.14);
  color: #f59e0b;
  font: 600 9.5px/1.3 var(--font-mono);
}
.mri-copy-hint {
  font: 550 10.5px/1 var(--font-ui, sans-serif);
  color: var(--vp-c-brand-1);
  opacity: 0;
  transition: opacity 100ms ease;
}
.mri-row:hover .mri-copy-hint { opacity: 1; }
.mri-copied-tag {
  font: 600 10.5px/1 var(--font-ui, sans-serif);
  color: #22c55e;
}

/* Events */
.mri-event-row { align-items: flex-start; padding: 7px 8px; }
.mri-event-main {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}
.mri-event-head {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  flex-wrap: wrap;
}
.mri-event-fields {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}
.mri-field-chip {
  padding: 2px 7px;
  border-radius: 5px;
  border: 1px solid var(--site-rule);
  background: var(--site-panel-2);
  font: 500 11px/1.3 var(--font-mono);
  color: var(--site-ink);
}

/* Enum Variant Chips */
.mri-variant-chips {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding: 2px 2px;
}
.mri-vchip {
  padding: 3px 8px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel-2);
  color: var(--site-ink);
  font: 500 11.5px/1.3 var(--font-mono);
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease;
}
.mri-vchip:hover { border-color: var(--vp-c-brand-1); background: var(--site-hover); }
.mri-vchip code { font-family: inherit; }

/* Quiet Footer */
.mri-footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  padding-top: 8px;
  border-top: 1px solid var(--site-rule);
  font: 500 10.5px/1.3 var(--font-mono);
  color: var(--site-muted);
  opacity: 0.78;
}
.mri-fp-btn {
  margin-left: auto;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  cursor: pointer;
  padding: 1px 4px;
  border-radius: 4px;
}
.mri-fp-btn:hover { background: var(--site-hover); color: var(--site-ink); opacity: 1; }

/* Rust Stub Source View */
.mri-source-wrap {
  flex: 1 1 0;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.mri-source-banner {
  flex: 0 0 auto;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 12px;
  border-bottom: 1px solid var(--site-rule);
  background: var(--site-panel-2);
  font: 500 11px/1.3 var(--font-ui, sans-serif);
  color: var(--site-muted);
}
.mri-source-scroll {
  flex: 1 1 0;
  min-height: 0;
  overflow: auto;
  background: var(--site-bg, var(--site-panel));
}
.mri-code-inner {
  display: flex;
  align-items: flex-start;
  min-width: max-content;
  padding: 10px 0 20px;
  font: 500 12px/1.62 var(--font-mono);
}
.mri-code-gutter {
  flex: 0 0 auto;
  min-width: calc(var(--ln-w, 2ch) + 22px);
  padding: 0 12px 0 10px;
  text-align: right;
  user-select: none;
  color: var(--site-muted);
  opacity: 0.52;
  border-right: 1px solid var(--site-rule);
}
.mri-code-ln {
  height: 1.62em;
  line-height: 1.62;
}
.mri-code-pre {
  margin: 0;
  padding: 0 16px 0 14px;
  font: inherit;
  color: var(--site-ink);
  white-space: pre;
  tab-size: 4;
}
.mri-code-pre code { font: inherit; }
</style>
