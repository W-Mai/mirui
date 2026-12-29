<script setup>
import { reactive } from 'vue';
import MirvmModelValue from './MirvmModelValue.vue';

defineOptions({ name: 'MirvmModelTree' });

const props = defineProps({
  node: { type: Object, required: true },
  colorTokens: { type: Array, default: () => [] },
  flashedFields: { type: Object, default: () => new Set() },
  zh: { type: Boolean, default: false },
  nested: { type: Boolean, default: false },
  wireSync: { type: Boolean, default: true },
});

const emit = defineEmits(['edit']);

const collapsedChildren = reactive({});
const keyDrafts = reactive({});

function isChildCollapsed(child) {
  const k = `${child.kind}:${child.child_idx}`;
  return Boolean(collapsedChildren[k]);
}

function toggleChild(child) {
  const k = `${child.kind}:${child.child_idx}`;
  collapsedChildren[k] = !collapsedChildren[k];
}

function forwardEdit(ev) {
  emit('edit', ev);
}

function onKeyInputKeydown(ev, child) {
  if (ev.isComposing) return;
  if (ev.key === 'Enter') {
    ev.preventDefault();
    pushCollection(child);
  }
}

function pushCollection(child) {
  const k = `${child.kind}:${child.child_idx}`;
  collapsedChildren[k] = false;
  const rawKey = (keyDrafts[k] ?? '').trim();
  if ((child.kind === 'map' || child.kind === 'set') && rawKey.length > 0) {
    emit('edit', {
      slot: props.node.slot,
      generation: props.node.generation,
      path: `c:${child.child_idx}`,
      opKind: 'col_push_key',
      rawValue: rawKey,
      topLevelWire: null,
    });
    keyDrafts[k] = '';
  } else {
    emit('edit', {
      slot: props.node.slot,
      generation: props.node.generation,
      path: `c:${child.child_idx}`,
      opKind: 'col_push',
      rawValue: '',
      topLevelWire: null,
    });
  }
}

function removeListItem(child, idx) {
  emit('edit', {
    slot: props.node.slot,
    generation: props.node.generation,
    path: `c:${child.child_idx}`,
    opKind: 'col_remove_idx',
    rawValue: String(idx),
    topLevelWire: null,
  });
}

function removeKeyEntry(child, rawKeyHex) {
  emit('edit', {
    slot: props.node.slot,
    generation: props.node.generation,
    path: `c:${child.child_idx}`,
    opKind: 'col_remove_key',
    rawValue: rawKeyHex,
    topLevelWire: null,
  });
}

function clearCollection(child) {
  emit('edit', {
    slot: props.node.slot,
    generation: props.node.generation,
    path: `c:${child.child_idx}`,
    opKind: 'col_clear',
    rawValue: '',
    topLevelWire: null,
  });
}
</script>

<template>
  <div class="mvt-node" :class="{ card: !nested, nested }">
    <!-- Root card header -->
    <div v-if="!nested" class="mvt-card-head">
      <div class="mvt-card-title">
        <strong>{{ node.name }}</strong>
        <span v-if="node.exported" class="mvt-exp-badge">export</span>
      </div>
      <span class="mvt-slot-chip">slot #{{ node.slot }}</span>
    </div>

    <!-- Logical declared fields -->
    <div v-if="node.fields?.length" class="mvt-fields">
      <MirvmModelValue
        v-for="field in node.fields"
        :key="field.index"
        :slot-id="node.slot"
        :generation="node.generation"
        :label="field.name"
        :type-name="field.type_name"
        :path="field.path"
        :value="field.value"
        :editable="field.editable"
        :observed="field.observed"
        :persisted="field.persisted"
        :slot-offset="wireSync ? field.slot_offset : null"
        :flashed="flashedFields?.has?.(`${node.slot}:${field.slot_offset}`) || false"
        :color-tokens="colorTokens"
        :zh="zh"
        :depth="0"
        @edit="forwardEdit"
      />
    </div>

    <!-- Owned nested child models & reactive collections (ModelList / ModelMap / ModelSet) -->
    <div v-if="node.children?.length" class="mvt-child-groups">
      <div v-for="child in node.children" :key="`${child.kind}:${child.child_idx}`" class="mvt-child-sec">
        <!-- 1. Nested owned child model (`model!(owned Child)`) -->
        <template v-if="child.kind === 'model'">
          <div class="mvt-sec-head" @click="toggleChild(child)">
            <span class="mvt-sec-caret">{{ isChildCollapsed(child) ? '▸' : '▾' }}</span>
            <code class="mvt-sec-name">{{ child.field_name }}</code>
            <span class="mvt-sec-type">{{ child.node.name }}</span>
            <span class="mvt-slot-mini">#{{ child.node.slot }}</span>
          </div>
          <div v-if="!isChildCollapsed(child)" class="mvt-sec-body">
            <MirvmModelTree
              :node="child.node"
              :color-tokens="colorTokens"
              :flashed-fields="flashedFields"
              :zh="zh"
              :nested="true"
              :wire-sync="wireSync"
              @edit="forwardEdit"
            />
          </div>
        </template>

        <!-- 2. Reactive `ModelList<M>` -->
        <template v-else-if="child.kind === 'list'">
          <div class="mvt-sec-head">
            <button type="button" class="mvt-sec-toggle" @click="toggleChild(child)">
              <span class="mvt-sec-caret">{{ isChildCollapsed(child) ? '▸' : '▾' }}</span>
              <code class="mvt-sec-name">{{ child.field_name }}</code>
              <span class="mvt-sec-type">ModelList&lt;{{ child.item_type }}&gt;</span>
            </button>
            <div class="mvt-sec-actions">
              <span class="mvt-count">[{{ child.items.length }}]</span>
              <button
                type="button"
                class="mvt-act-btn add"
                :title="zh ? '新增默认项' : 'Add default item'"
                @click="pushCollection(child)"
              >+</button>
              <button
                v-if="child.items.length > 0"
                type="button"
                class="mvt-act-clear"
                @click="clearCollection(child)"
              >{{ zh ? '清空' : 'Clear' }}</button>
            </div>
          </div>
          <div v-if="!isChildCollapsed(child) && child.items.length" class="mvt-sec-body">
            <div v-for="(item, idx) in child.items" :key="`${item.slot}:${item.generation}`" class="mvt-item-card">
              <div class="mvt-item-head">
                <code class="mvt-item-key">[{{ idx }}]</code>
                <span class="mvt-sec-type">{{ item.name }} #{{ item.slot }}</span>
                <button
                  type="button"
                  class="mvt-act-btn del"
                  :title="zh ? '移除该项' : 'Remove item'"
                  @click="removeListItem(child, idx)"
                >×</button>
              </div>
              <MirvmModelTree
                :node="item"
                :color-tokens="colorTokens"
                :flashed-fields="flashedFields"
                :zh="zh"
                :nested="true"
                :wire-sync="false"
                @edit="forwardEdit"
              />
            </div>
          </div>
        </template>

        <!-- 3. Reactive `ModelMap<K, M>` -->
        <template v-else-if="child.kind === 'map'">
          <div class="mvt-sec-head">
            <button type="button" class="mvt-sec-toggle" @click="toggleChild(child)">
              <span class="mvt-sec-caret">{{ isChildCollapsed(child) ? '▸' : '▾' }}</span>
              <code class="mvt-sec-name">{{ child.field_name }}</code>
              <span class="mvt-sec-type">Map&lt;{{ child.key_type }}, {{ child.item_type }}&gt;</span>
            </button>
            <div class="mvt-sec-actions">
              <input
                v-model="keyDrafts[`${child.kind}:${child.child_idx}`]"
                class="mvt-key-input"
                :placeholder="zh ? '键 (可选)' : 'key…'"
                @keydown="onKeyInputKeydown($event, child)"
              />
              <span class="mvt-count">{{"{"}}{{ child.entries.length }}{{"}"}}</span>
              <button
                type="button"
                class="mvt-act-btn add"
                :title="zh ? '插入键值项' : 'Insert entry'"
                @click="pushCollection(child)"
              >+</button>
              <button
                v-if="child.entries.length > 0"
                type="button"
                class="mvt-act-clear"
                @click="clearCollection(child)"
              >{{ zh ? '清空' : 'Clear' }}</button>
            </div>
          </div>
          <div v-if="!isChildCollapsed(child) && child.entries.length" class="mvt-sec-body">
            <div v-for="entry in child.entries" :key="entry.raw_key_hex" class="mvt-item-card">
              <div class="mvt-item-head">
                <code class="mvt-item-key">{{ entry.key_label }}</code>
                <span class="mvt-sec-type">→ {{ entry.node.name }} #{{ entry.node.slot }}</span>
                <button
                  type="button"
                  class="mvt-act-btn del"
                  :title="zh ? '删除该键' : 'Remove key'"
                  @click="removeKeyEntry(child, entry.raw_key_hex)"
                >×</button>
              </div>
              <MirvmModelTree
                :node="entry.node"
                :color-tokens="colorTokens"
                :flashed-fields="flashedFields"
                :zh="zh"
                :nested="true"
                :wire-sync="false"
                @edit="forwardEdit"
              />
            </div>
          </div>
        </template>

        <!-- 4. Reactive `ModelSet<K>` -->
        <template v-else-if="child.kind === 'set'">
          <div class="mvt-sec-head">
            <button type="button" class="mvt-sec-toggle" @click="toggleChild(child)">
              <span class="mvt-sec-caret">{{ isChildCollapsed(child) ? '▸' : '▾' }}</span>
              <code class="mvt-sec-name">{{ child.field_name }}</code>
              <span class="mvt-sec-type">ModelSet&lt;{{ child.key_type }}&gt;</span>
            </button>
            <div class="mvt-sec-actions">
              <input
                v-model="keyDrafts[`${child.kind}:${child.child_idx}`]"
                class="mvt-key-input"
                :placeholder="zh ? '元素键…' : 'key…'"
                @keydown="onKeyInputKeydown($event, child)"
              />
              <span class="mvt-count">{{"{"}}{{ child.entries.length }}{{"}"}}</span>
              <button
                type="button"
                class="mvt-act-btn add"
                :title="zh ? '插入元素' : 'Insert key'"
                @click="pushCollection(child)"
              >+</button>
              <button
                v-if="child.entries.length > 0"
                type="button"
                class="mvt-act-clear"
                @click="clearCollection(child)"
              >{{ zh ? '清空' : 'Clear' }}</button>
            </div>
          </div>
          <div v-if="!isChildCollapsed(child) && child.entries.length" class="mvt-set-pills">
            <span v-for="entry in child.entries" :key="entry.raw_key_hex" class="mvt-set-pill">
              <code>{{ entry.key_label }}</code>
              <button
                type="button"
                class="mvt-pill-del"
                :title="zh ? '移除' : 'Remove'"
                @click="removeKeyEntry(child, entry.raw_key_hex)"
              >×</button>
            </span>
          </div>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.mvt-node.card {
  border: 1px solid var(--site-rule-strong);
  border-radius: 9px;
  background: var(--site-panel-2);
  padding: 8px 10px;
  display: flex;
  flex-direction: column;
  gap: 6px;
}
.mvt-node.nested {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.mvt-card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
.mvt-card-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font: 600 12px/1.2 var(--font-mono);
  color: var(--site-ink);
}
.mvt-exp-badge {
  padding: 1px 5px;
  border-radius: 4px;
  border: 1px solid color-mix(in srgb, var(--vp-c-brand-1) 45%, transparent);
  background: var(--site-blue-wash);
  font: 600 9.5px/1.3 var(--font-mono);
  color: var(--site-blue-ink);
}
.mvt-slot-chip {
  padding: 2px 7px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  font: 600 10.5px/1.4 var(--font-mono);
  color: var(--site-blue-ink);
}

.mvt-fields {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.mvt-child-groups {
  display: flex;
  flex-direction: column;
  gap: 5px;
  margin-top: 2px;
}
.mvt-child-sec {
  border-top: 1px dashed color-mix(in srgb, var(--site-rule-strong) 75%, transparent);
  padding-top: 5px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.mvt-sec-head {
  display: flex;
  align-items: center;
  gap: 5px;
  min-height: 24px;
  padding: 1px 4px;
  border-radius: 5px;
  cursor: pointer;
}
.mvt-sec-toggle {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 0;
  border: none;
  background: transparent;
  cursor: pointer;
  min-width: 0;
}
.mvt-sec-caret {
  font: 600 11px/1 var(--font-mono);
  color: var(--site-muted);
}
.mvt-sec-name {
  font: 600 11.5px/1.3 var(--font-mono);
  color: var(--site-ink);
}
.mvt-sec-type {
  font: 500 10px/1.2 var(--font-mono);
  color: var(--site-faint);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.mvt-slot-mini {
  margin-left: auto;
  font: 600 10px/1.2 var(--font-mono);
  color: var(--site-muted);
}

.mvt-sec-actions {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 3px;
}
.mvt-count {
  padding: 1px 5px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  font: 600 10px/1.3 var(--font-mono);
  color: var(--site-muted);
}
.mvt-key-input {
  width: 66px;
  height: 20px;
  padding: 0 5px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-ink);
  font: 500 10.5px/1 var(--font-mono);
  outline: none;
}
.mvt-key-input:focus {
  border-color: var(--vp-c-brand-1);
}
.mvt-act-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 0;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-muted);
  font: 600 12px/1 var(--font-mono);
  cursor: pointer;
}
.mvt-act-btn.add:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-brand-1);
}
.mvt-act-btn.del {
  margin-left: auto;
  width: 18px;
  height: 18px;
  font-size: 11px;
}
.mvt-act-btn.del:hover {
  border-color: rgba(217, 83, 79, 0.55);
  color: #d9534f;
}
.mvt-act-clear {
  height: 20px;
  padding: 0 5px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-muted);
  font: 550 9.5px/1 var(--font-mono);
  cursor: pointer;
}
.mvt-act-clear:hover {
  border-color: rgba(217, 83, 79, 0.45);
  color: #d9534f;
}

.mvt-sec-body {
  margin-left: 8px;
  padding-left: 8px;
  border-left: 1px solid var(--site-rule-strong);
  display: flex;
  flex-direction: column;
  gap: 5px;
}
.mvt-item-card {
  border: 1px solid color-mix(in srgb, var(--site-rule-strong) 85%, transparent);
  border-radius: 7px;
  background: color-mix(in srgb, var(--site-panel) 65%, transparent);
  padding: 5px 7px;
  display: flex;
  flex-direction: column;
  gap: 3px;
}
.mvt-item-head {
  display: flex;
  align-items: center;
  gap: 5px;
}
.mvt-item-key {
  font: 600 10.5px/1.2 var(--font-mono);
  color: var(--site-blue-ink);
}

.mvt-set-pills {
  margin-left: 8px;
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}
.mvt-set-pill {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 2px 6px;
  border-radius: 6px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  font: 550 10.5px/1.2 var(--font-mono);
  color: var(--site-ink);
}
.mvt-pill-del {
  padding: 0;
  border: none;
  background: transparent;
  color: var(--site-muted);
  font: 600 11px/1 var(--font-mono);
  cursor: pointer;
}
.mvt-pill-del:hover {
  color: #d9534f;
}
</style>
