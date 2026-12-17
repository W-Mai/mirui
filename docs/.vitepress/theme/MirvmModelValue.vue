<script setup>
import { computed, ref } from 'vue';

defineOptions({ name: 'MirvmModelValue' });

const props = defineProps({
  slotId: { type: Number, required: true },
  generation: { type: Number, required: true },
  label: { type: String, required: true },
  typeName: { type: String, default: '' },
  path: { type: String, required: true },
  value: { type: Object, required: true },
  editable: { type: Boolean, default: true },
  observed: { type: Boolean, default: false },
  persisted: { type: Boolean, default: false },
  slotOffset: { type: Number, default: null },
  flashed: { type: Boolean, default: false },
  removableIndex: { type: Number, default: null },
  removePath: { type: String, default: '' },
  colorTokens: { type: Array, default: () => [] },
  zh: { type: Boolean, default: false },
  depth: { type: Number, default: 0 },
});

const emit = defineEmits(['edit']);

const collapsed = ref(props.depth >= 2);
const focused = ref(false);
const draft = ref('');
const dimFocused = ref(false);
const dimDraft = ref('');

const tag = computed(() => props.value?.tag || 'unit');
const isNumeric = computed(() =>
  tag.value === 'signed' || tag.value === 'unsigned' || tag.value === 'float' || tag.value === 'fixed',
);

const isComposite = computed(() =>
  tag.value === 'struct'
  || tag.value === 'tuple'
  || tag.value === 'array'
  || tag.value === 'vec'
  || tag.value === 'cow_slice',
);

const compositeCount = computed(() => {
  const v = props.value;
  if (!v) return 0;
  if (Array.isArray(v.fields)) return v.fields.length;
  if (Array.isArray(v.elements)) return v.elements.length;
  return 0;
});

const compositeBadge = computed(() => {
  const n = compositeCount.value;
  if (tag.value === 'struct') return `{${n}}`;
  if (tag.value === 'tuple') return `(${n})`;
  return `[${n}]`;
});

const displayInputValue = computed(() => {
  if (focused.value) return draft.value;
  const v = props.value;
  if (!v) return '';
  if (tag.value === 'color') return v.hex8 || '#000000ff';
  return String(v.value ?? '');
});

const displayDimNum = computed(() => {
  if (dimFocused.value) return dimDraft.value;
  return String(props.value?.num ?? '0');
});

function buildTopLevelWire(opKind, rawValue) {
  if (props.depth !== 0 || props.slotOffset == null) return null;
  if (opKind === 'bool') return { slotOffset: props.slotOffset, raw: rawValue, kind: 'bool' };
  if (opKind === 'signed') {
    const w = props.value?.width || 'i32';
    if (w === 'i64') return null;
    return { slotOffset: props.slotOffset, raw: rawValue, kind: w };
  }
  if (opKind === 'unsigned') {
    const w = props.value?.width || 'u32';
    if (w === 'u64') return null;
    return { slotOffset: props.slotOffset, raw: rawValue, kind: w };
  }
  if (opKind === 'fixed') return { slotOffset: props.slotOffset, raw: rawValue, kind: 'fixed' };
  if (opKind === 'float' && props.value?.width === 'f32') {
    return { slotOffset: props.slotOffset, raw: rawValue, kind: 'f32' };
  }
  if (opKind === 'string' && tag.value === 'string') {
    return { slotOffset: props.slotOffset, raw: rawValue, kind: 'string' };
  }
  if (opKind === 'color') return { slotOffset: props.slotOffset, raw: rawValue, kind: 'color' };
  if (opKind === 'enum_variant' && !(props.value?.variants || []).some(v => v.has_payload)) {
    return { slotOffset: props.slotOffset, raw: `#${rawValue}`, kind: 'enum' };
  }
  return null;
}

function sendEdit(path, opKind, rawValue) {
  const str = String(rawValue ?? '');
  emit('edit', {
    slot: props.slotId,
    generation: props.generation,
    path,
    opKind,
    rawValue: str,
    topLevelWire: path === props.path ? buildTopLevelWire(opKind, str) : null,
  });
}

function forwardChildEdit(ev) {
  emit('edit', ev);
}

function opKindForCurrent() {
  switch (tag.value) {
    case 'signed': return 'signed';
    case 'unsigned': return 'unsigned';
    case 'float': return 'float';
    case 'fixed': return 'fixed';
    case 'string':
    case 'text_document': return 'string';
    case 'char': return 'char';
    case 'color': return 'color';
    default: return null;
  }
}

function clampBigIntStr(rawStr) {
  const v = props.value;
  try {
    let n = BigInt(String(rawStr).trim());
    if (v?.min != null) {
      const lo = BigInt(v.min);
      if (n < lo) n = lo;
    }
    if (v?.max != null) {
      const hi = BigInt(v.max);
      if (n > hi) n = hi;
    }
    return n.toString();
  } catch {
    return null;
  }
}

function onInputFocus() {
  focused.value = true;
  draft.value = tag.value === 'color'
    ? (props.value?.hex8 || '#000000ff')
    : String(props.value?.value ?? '');
}

function onInputChange(ev) {
  draft.value = ev.target.value;
}

function commitDraft(ev) {
  const op = opKindForCurrent();
  const raw = ev?.target?.value ?? draft.value;
  focused.value = false;
  if (!op) return;
  if (op === 'signed' || op === 'unsigned') {
    const clamped = clampBigIntStr(raw);
    if (clamped !== null) sendEdit(props.path, op, clamped);
    return;
  }
  sendEdit(props.path, op, raw);
}

function onInputKeydown(ev) {
  if (ev.key === 'Enter') {
    ev.preventDefault();
    commitDraft(ev);
    ev.target.blur();
  } else if (ev.key === 'Escape') {
    focused.value = false;
    ev.target.blur();
  }
}

function stepSize(shiftKey = false) {
  const mult = shiftKey ? 10 : 1;
  if (tag.value === 'fixed' || tag.value === 'float') return 0.25 * mult;
  if (props.label === 'rpm') return 200 * mult;
  return 1 * mult;
}

function nudgeNumeric(dir, ev) {
  if (!props.editable) return;
  const step = stepSize(ev?.shiftKey);
  if (tag.value === 'signed' || tag.value === 'unsigned') {
    try {
      const curr = BigInt(props.value.value);
      const next = curr + BigInt(Math.round(dir * step));
      const clamped = clampBigIntStr(next.toString());
      if (clamped !== null) sendEdit(props.path, tag.value, clamped);
    } catch {
      /* ignore malformed draft */
    }
    return;
  }
  const curr = Number(props.value.value);
  if (!Number.isFinite(curr)) return;
  const next = Number((curr + dir * step).toFixed(3));
  sendEdit(props.path, tag.value, String(next));
}

function startScrub(ev) {
  if (!props.editable || !isNumeric.value) return;
  ev.preventDefault();
  const startX = ev.clientX;
  const isInt = tag.value === 'signed' || tag.value === 'unsigned';
  const startBig = isInt ? BigInt(props.value.value || '0') : 0n;
  const startFloat = !isInt ? Number(props.value.value) : 0;
  if (!isInt && !Number.isFinite(startFloat)) return;
  document.body.style.cursor = 'ew-resize';
  const onMove = me => {
    const ticks = Math.round((me.clientX - startX) / 5);
    const step = stepSize(me.shiftKey);
    if (isInt) {
      const next = startBig + BigInt(Math.round(ticks * step));
      const clamped = clampBigIntStr(next.toString());
      if (clamped !== null) sendEdit(props.path, tag.value, clamped);
    } else {
      const next = Number((startFloat + ticks * step).toFixed(2));
      sendEdit(props.path, tag.value, String(next));
    }
  };
  const onUp = () => {
    document.body.style.cursor = '';
    window.removeEventListener('mousemove', onMove);
    window.removeEventListener('mouseup', onUp);
  };
  window.addEventListener('mousemove', onMove);
  window.addEventListener('mouseup', onUp);
}

function onNativeColorInput(ev) {
  const hex6 = String(ev.target.value || '#000000');
  const alphaHex = Number(props.value?.a ?? 255).toString(16).padStart(2, '0');
  sendEdit(props.path, 'color', `${hex6}${alphaHex}`);
}

function onDimensionKindChange(ev) {
  const kind = ev.target.value;
  if (kind === 'Auto' || kind === 'Content') {
    sendEdit(props.path, 'dimension', kind);
  } else {
    const num = props.value?.num ?? '0';
    sendEdit(props.path, 'dimension', `${kind}:${num}`);
  }
}

function commitDimNum(ev) {
  const raw = ev?.target?.value ?? dimDraft.value;
  dimFocused.value = false;
  const kind = props.value?.kind || 'Px';
  if (kind === 'Auto' || kind === 'Content') return;
  sendEdit(props.path, 'dimension', `${kind}:${raw}`);
}

function onDimKeydown(ev) {
  if (ev.key === 'Enter') {
    ev.preventDefault();
    commitDimNum(ev);
    ev.target.blur();
  } else if (ev.key === 'Escape') {
    dimFocused.value = false;
    ev.target.blur();
  }
}
</script>

<template>
  <div class="mvt-val-wrap" :class="{ flashed }">
    <!-- Primary row -->
    <div class="mvt-row">
      <button
        v-if="isComposite"
        type="button"
        class="mvt-caret"
        :aria-label="collapsed ? 'Expand' : 'Collapse'"
        @click="collapsed = !collapsed"
      >{{ collapsed ? '▸' : '▾' }}</button>

      <code
        class="mvt-name"
        :class="{ scrubbable: editable && isNumeric, clickable: isComposite }"
        :title="editable && isNumeric ? (zh ? '左右拖动微调数值（Shift ×10）' : 'Drag horizontally to scrub (Shift ×10)') : undefined"
        @mousedown="startScrub"
        @click="isComposite ? (collapsed = !collapsed) : null"
      >{{ label }}</code>

      <span v-if="typeName" class="mvt-type">{{ typeName }}</span>
      <span v-if="persisted" class="mvt-flag" :title="zh ? '持久化字段 (#[persist])' : 'Persisted field (#[persist])'">P</span>

      <!-- 1. Bool -->
      <button
        v-if="editable && tag === 'bool'"
        type="button"
        role="switch"
        class="mvt-switch"
        :class="{ on: Boolean(value.value) }"
        :aria-checked="Boolean(value.value)"
        @click="sendEdit(path, 'bool', value.value ? 'false' : 'true')"
      >
        <span class="mvt-switch-thumb"></span>
      </button>

      <!-- 2. Char -->
      <input
        v-else-if="editable && tag === 'char'"
        class="mvt-input char"
        maxlength="2"
        :value="displayInputValue"
        @focus="onInputFocus"
        @input="onInputChange"
        @blur="commitDraft"
        @keydown="onInputKeydown"
      />

      <!-- 3. Numeric (i8..i64, u8..u64, f32, f64, Fixed) -->
      <div v-else-if="editable && isNumeric" class="mvt-num-ctrl">
        <button
          type="button"
          class="mvt-step-btn"
          :title="zh ? '减少（Shift ×10）' : 'Decrement (Shift ×10)'"
          @click="nudgeNumeric(-1, $event)"
        >−</button>
        <input
          class="mvt-input num"
          :value="displayInputValue"
          @focus="onInputFocus"
          @input="onInputChange"
          @blur="commitDraft"
          @keydown="onInputKeydown"
        />
        <button
          type="button"
          class="mvt-step-btn"
          :title="zh ? '增加（Shift ×10）' : 'Increment (Shift ×10)'"
          @click="nudgeNumeric(1, $event)"
        >+</button>
      </div>

      <!-- 4. Mutable String & Live TextDocument -->
      <div v-else-if="editable && (tag === 'string' || tag === 'text_document')" class="mvt-str-ctrl">
        <span v-if="tag === 'text_document'" class="mvt-cap-badge" :title="`${value.len}/${value.capacity} bytes`">
          {{ value.len }}/{{ value.capacity }}
        </span>
        <input
          class="mvt-input str"
          :placeholder="zh ? '输入文本…' : 'Enter text…'"
          :value="displayInputValue"
          @focus="onInputFocus"
          @input="onInputChange"
          @blur="commitDraft"
          @keydown="onInputKeydown"
        />
      </div>

      <!-- 5. Color (Native Picker + #RRGGBBAA) -->
      <div v-else-if="editable && tag === 'color'" class="mvt-color-ctrl">
        <label class="mvt-swatch-wrap" :title="value.hex8">
          <span
            class="mvt-swatch-fill"
            :style="{ backgroundColor: `rgba(${value.r}, ${value.g}, ${value.b}, ${(value.a / 255).toFixed(3)})` }"
          ></span>
          <input
            type="color"
            class="mvt-native-color"
            :value="value.hex6"
            @input="onNativeColorInput"
          />
        </label>
        <input
          class="mvt-input hex"
          maxlength="9"
          :value="displayInputValue"
          @focus="onInputFocus"
          @input="onInputChange"
          @blur="commitDraft"
          @keydown="onInputKeydown"
        />
      </div>

      <!-- 6. ColorToken -->
      <div v-else-if="editable && tag === 'color_token' && !value.custom && colorTokens.length" class="mvt-right">
        <select
          class="mvt-select"
          :value="value.disc"
          @change="sendEdit(path, 'color_token', $event.target.value)"
        >
          <option v-for="(tokName, idx) in colorTokens" :key="tokName" :value="idx">{{ tokName }}</option>
        </select>
      </div>

      <!-- 7. Dimension -->
      <div v-else-if="editable && tag === 'dimension'" class="mvt-dim-ctrl">
        <select class="mvt-select compact" :value="value.kind" @change="onDimensionKindChange">
          <option value="Px">Px</option>
          <option value="Percent">%</option>
          <option value="Auto">Auto</option>
          <option value="Content">Content</option>
        </select>
        <input
          v-if="value.kind === 'Px' || value.kind === 'Percent'"
          class="mvt-input dim"
          :value="displayDimNum"
          @focus="dimFocused = true; dimDraft = String(value.num ?? '0')"
          @input="dimDraft = $event.target.value"
          @blur="commitDimNum"
          @keydown="onDimKeydown"
        />
      </div>

      <!-- 8. Option<T> (None <-> Some switch) -->
      <div v-else-if="editable && tag === 'option'" class="mvt-right">
        <button
          type="button"
          class="mvt-pill"
          :class="{ active: !value.is_some }"
          @click="value.is_some ? sendEdit(path, 'option_some', 'false') : null"
        >None</button>
        <button
          type="button"
          class="mvt-pill"
          :class="{ active: value.is_some }"
          @click="!value.is_some ? sendEdit(path, 'option_some', 'true') : null"
        >Some</button>
      </div>

      <!-- 9. Result<T, E> (Ok <-> Err switch) -->
      <div v-else-if="editable && tag === 'result'" class="mvt-right">
        <button
          type="button"
          class="mvt-pill"
          :class="{ active: value.is_ok }"
          @click="!value.is_ok ? sendEdit(path, 'result_ok', 'true') : null"
        >Ok</button>
        <button
          type="button"
          class="mvt-pill warn"
          :class="{ active: !value.is_ok }"
          @click="value.is_ok ? sendEdit(path, 'result_ok', 'false') : null"
        >Err</button>
      </div>

      <!-- 10. Enum (Named variant pills or selector) -->
      <div v-else-if="editable && tag === 'enum'" class="mvt-enum-ctrl">
        <template v-if="value.variants?.length && value.variants.length <= 4">
          <button
            v-for="v in value.variants"
            :key="v.disc"
            type="button"
            class="mvt-pill"
            :class="{ active: value.disc === v.disc }"
            @click="sendEdit(path, 'enum_variant', v.disc)"
          >{{ v.name }}</button>
        </template>
        <select
          v-else-if="value.variants?.length"
          class="mvt-select"
          :value="value.disc"
          @change="sendEdit(path, 'enum_variant', $event.target.value)"
        >
          <option v-for="v in value.variants" :key="v.disc" :value="v.disc">{{ v.name }}</option>
        </select>
        <template v-else>
          <button type="button" class="mvt-step-btn" @click="sendEdit(path, 'enum_variant', Math.max(0, value.disc - 1))">−</button>
          <code class="mvt-ro-code">#{{ value.disc }}</code>
          <button type="button" class="mvt-step-btn" @click="sendEdit(path, 'enum_variant', value.disc + 1)">+</button>
        </template>
      </div>

      <!-- 11. Composite Summary + Vec Actions -->
      <div v-else-if="isComposite" class="mvt-right">
        <span class="mvt-count-badge">{{ compositeBadge }}</span>
        <template v-if="editable && tag === 'vec'">
          <button
            type="button"
            class="mvt-icon-btn add"
            :title="zh ? '追加默认元素' : 'Push default element'"
            @click="collapsed = false; sendEdit(path, 'vec_push', '')"
          >+</button>
          <button
            v-if="compositeCount > 0"
            type="button"
            class="mvt-text-btn"
            :title="zh ? '清空 Vec' : 'Clear Vec'"
            @click="sendEdit(path, 'vec_clear', '')"
          >{{ zh ? '清空' : 'Clear' }}</button>
        </template>
      </div>

      <!-- 12. Read-Only Display -->
      <span v-else class="mvt-ro">
        <span
          v-if="tag === 'color'"
          class="mvt-ro-swatch"
          :style="{ backgroundColor: value.hex8 }"
        ></span>
        <code class="mvt-ro-code">{{
          tag === 'static_str' || tag === 'string'
            ? `"${value.value}"`
            : tag === 'color'
              ? value.hex8
              : tag === 'color_token'
                ? value.name
                : tag === 'dimension'
                  ? value.formatted
                  : tag === 'opaque'
                    ? (value.summary || value.type_name)
                    : tag === 'unit'
                      ? '()'
                      : String(value.value ?? '')
        }}</code>
      </span>

      <!-- Vec element remove button -->
      <button
        v-if="removableIndex !== null && removePath"
        type="button"
        class="mvt-icon-btn del"
        :title="zh ? '删除该元素' : 'Remove element'"
        @click="sendEdit(removePath, 'vec_remove', removableIndex)"
      >×</button>
    </div>

    <!-- Nested Option Some(v) payload -->
    <div v-if="tag === 'option' && value.is_some && value.value" class="mvt-children">
      <MirvmModelValue
        :slot-id="slotId"
        :generation="generation"
        label="Some"
        :type-name="value.inner_type"
        :path="value.inner_path"
        :value="value.value"
        :editable="editable"
        :color-tokens="colorTokens"
        :zh="zh"
        :depth="depth + 1"
        @edit="forwardChildEdit"
      />
    </div>

    <!-- Nested Result Ok(v) / Err(e) payload -->
    <div v-if="tag === 'result' && value.value" class="mvt-children">
      <MirvmModelValue
        :slot-id="slotId"
        :generation="generation"
        :label="value.is_ok ? 'Ok' : 'Err'"
        :type-name="value.is_ok ? value.ok_type : value.err_type"
        :path="value.inner_path"
        :value="value.value"
        :editable="editable"
        :color-tokens="colorTokens"
        :zh="zh"
        :depth="depth + 1"
        @edit="forwardChildEdit"
      />
    </div>

    <!-- Nested Enum Active Variant Payload Fields -->
    <div v-if="tag === 'enum' && value.fields?.length" class="mvt-children">
      <MirvmModelValue
        v-for="(sub, idx) in value.fields"
        :key="`${sub.path}:${idx}`"
        :slot-id="slotId"
        :generation="generation"
        :label="value.style === 'tuple' ? `.${sub.name}` : sub.name"
        :type-name="sub.type_name"
        :path="sub.path"
        :value="sub.value"
        :editable="editable && sub.editable"
        :color-tokens="colorTokens"
        :zh="zh"
        :depth="depth + 1"
        @edit="forwardChildEdit"
      />
    </div>

    <!-- Nested Struct / Tuple / Array / Vec / CowSlice Children -->
    <div v-if="isComposite && !collapsed && compositeCount > 0" class="mvt-children">
      <template v-if="tag === 'struct'">
        <MirvmModelValue
          v-for="sub in value.fields"
          :key="sub.path"
          :slot-id="slotId"
          :generation="generation"
          :label="sub.name"
          :type-name="sub.type_name"
          :path="sub.path"
          :value="sub.value"
          :editable="editable && sub.editable"
          :color-tokens="colorTokens"
          :zh="zh"
          :depth="depth + 1"
          @edit="forwardChildEdit"
        />
      </template>
      <template v-else-if="tag === 'tuple'">
        <MirvmModelValue
          v-for="sub in value.elements"
          :key="sub.path"
          :slot-id="slotId"
          :generation="generation"
          :label="`.${sub.name}`"
          :type-name="sub.type_name"
          :path="sub.path"
          :value="sub.value"
          :editable="editable && sub.editable"
          :color-tokens="colorTokens"
          :zh="zh"
          :depth="depth + 1"
          @edit="forwardChildEdit"
        />
      </template>
      <template v-else>
        <MirvmModelValue
          v-for="elem in value.elements"
          :key="elem.path"
          :slot-id="slotId"
          :generation="generation"
          :label="`[${elem.index}]`"
          :type-name="value.elem_type"
          :path="elem.path"
          :value="elem.value"
          :editable="editable && tag !== 'cow_slice'"
          :removable-index="editable && tag === 'vec' ? elem.index : null"
          :remove-path="editable && tag === 'vec' ? path : ''"
          :color-tokens="colorTokens"
          :zh="zh"
          :depth="depth + 1"
          @edit="forwardChildEdit"
        />
      </template>
    </div>
  </div>
</template>

<style scoped>
.mvt-val-wrap {
  display: flex;
  flex-direction: column;
  border-radius: 6px;
  transition: background-color 300ms ease;
}
.mvt-val-wrap.flashed > .mvt-row {
  background: rgba(64, 192, 104, 0.22);
}
.mvt-row {
  display: flex;
  align-items: center;
  gap: 5px;
  min-height: 26px;
  padding: 2px 5px;
  border-radius: 6px;
}
.mvt-row:hover {
  background: color-mix(in srgb, var(--site-hover, rgba(128, 128, 128, 0.08)) 65%, transparent);
}
.mvt-caret {
  width: 16px;
  height: 18px;
  padding: 0;
  border: none;
  background: transparent;
  color: var(--site-muted);
  font: 600 11px/1 var(--font-mono);
  cursor: pointer;
  flex: 0 0 auto;
}
.mvt-caret:hover {
  color: var(--site-ink);
}
.mvt-name {
  font: 600 11.5px/1.3 var(--font-mono);
  color: var(--site-ink);
  white-space: nowrap;
}
.mvt-name.scrubbable {
  cursor: ew-resize;
  text-decoration: underline dotted color-mix(in srgb, var(--site-muted) 55%, transparent);
  text-underline-offset: 2px;
}
.mvt-name.clickable {
  cursor: pointer;
}
.mvt-type {
  font: 500 10px/1.2 var(--font-mono);
  color: var(--site-faint);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 110px;
}
.mvt-flag {
  padding: 0 4px;
  border-radius: 4px;
  border: 1px solid var(--site-rule-strong);
  font: 600 9px/1.3 var(--font-mono);
  color: var(--site-muted);
}

.mvt-right,
.mvt-num-ctrl,
.mvt-enum-ctrl,
.mvt-color-ctrl,
.mvt-dim-ctrl {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 3px;
}
.mvt-enum-ctrl {
  flex-wrap: wrap;
  justify-content: flex-end;
}
.mvt-str-ctrl {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
  flex: 1 1 110px;
  justify-content: flex-end;
}
.mvt-cap-badge {
  font: 500 9.5px/1.2 var(--font-mono);
  color: var(--site-faint);
  white-space: nowrap;
}

.mvt-input {
  height: 22px;
  padding: 0 6px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-ink);
  font: 600 11px/1 var(--font-mono);
  outline: none;
  transition: border-color 110ms ease;
}
.mvt-input:focus {
  border-color: var(--vp-c-brand-1);
}
.mvt-input.num {
  width: 68px;
  text-align: right;
}
.mvt-input.char {
  margin-left: auto;
  width: 34px;
  text-align: center;
}
.mvt-input.str {
  width: 100%;
  max-width: 176px;
  min-width: 78px;
  text-align: left;
  font-weight: 500;
}
.mvt-input.hex {
  width: 78px;
  text-align: left;
  text-transform: lowercase;
}
.mvt-input.dim {
  width: 54px;
  text-align: right;
}

.mvt-select {
  height: 22px;
  padding: 0 5px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-ink);
  font: 550 10.5px/1 var(--font-mono);
  outline: none;
  cursor: pointer;
}
.mvt-select:focus {
  border-color: var(--vp-c-brand-1);
}
.mvt-select.compact {
  padding: 0 4px;
}

.mvt-step-btn,
.mvt-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 21px;
  height: 21px;
  padding: 0;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-muted);
  font: 600 12px/1 var(--font-mono);
  cursor: pointer;
  flex: 0 0 auto;
  transition: background-color 110ms ease, color 110ms ease, border-color 110ms ease;
}
.mvt-step-btn:hover,
.mvt-icon-btn:hover {
  background: var(--site-hover);
  color: var(--site-ink);
}
.mvt-icon-btn.add:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-brand-1);
}
.mvt-icon-btn.del {
  width: 19px;
  height: 19px;
  font-size: 11px;
}
.mvt-icon-btn.del:hover {
  border-color: rgba(217, 83, 79, 0.55);
  color: #d9534f;
}

.mvt-text-btn {
  height: 21px;
  padding: 0 6px;
  border: 1px solid var(--site-rule-strong);
  border-radius: 5px;
  background: var(--site-panel);
  color: var(--site-muted);
  font: 550 10px/1 var(--font-mono);
  cursor: pointer;
}
.mvt-text-btn:hover {
  color: #d9534f;
  border-color: rgba(217, 83, 79, 0.45);
}

.mvt-pill {
  height: 21px;
  padding: 0 7px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  color: var(--site-muted);
  font: 550 10.5px/1 var(--font-mono);
  cursor: pointer;
  transition: all 120ms ease;
}
.mvt-pill:hover {
  color: var(--site-ink);
  background: var(--site-hover);
}
.mvt-pill.active {
  border-color: var(--vp-c-brand-1);
  background: var(--site-blue-wash);
  color: var(--site-blue-ink);
}
.mvt-pill.warn.active {
  border-color: rgba(217, 83, 79, 0.6);
  background: rgba(217, 83, 79, 0.14);
  color: #e06c68;
}

.mvt-switch {
  margin-left: auto;
  position: relative;
  width: 34px;
  height: 19px;
  padding: 0;
  border: 1px solid var(--site-rule-strong);
  border-radius: 999px;
  background: color-mix(in srgb, var(--site-rule-strong) 65%, transparent);
  cursor: pointer;
  transition: background-color 160ms ease, border-color 160ms ease;
}
.mvt-switch.on {
  background: var(--vp-c-brand-1);
  border-color: var(--vp-c-brand-1);
}
.mvt-switch-thumb {
  position: absolute;
  top: 2px;
  left: 2px;
  width: 13px;
  height: 13px;
  border-radius: 50%;
  background: #fff;
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.25);
  transition: transform 160ms cubic-bezier(0.22, 1, 0.36, 1);
}
.mvt-switch.on .mvt-switch-thumb {
  transform: translateX(15px);
}

.mvt-swatch-wrap {
  position: relative;
  width: 20px;
  height: 20px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  overflow: hidden;
  cursor: pointer;
  flex: 0 0 auto;
  background-image:
    linear-gradient(45deg, rgba(128, 128, 128, 0.25) 25%, transparent 25%),
    linear-gradient(-45deg, rgba(128, 128, 128, 0.25) 25%, transparent 25%),
    linear-gradient(45deg, transparent 75%, rgba(128, 128, 128, 0.25) 75%),
    linear-gradient(-45deg, transparent 75%, rgba(128, 128, 128, 0.25) 75%);
  background-size: 8px 8px;
  background-position: 0 0, 0 4px, 4px -4px, -4px 0;
}
.mvt-swatch-fill {
  position: absolute;
  inset: 0;
}
.mvt-native-color {
  position: absolute;
  inset: -4px;
  width: 28px;
  height: 28px;
  opacity: 0;
  cursor: pointer;
}

.mvt-count-badge {
  padding: 1px 6px;
  border-radius: 5px;
  border: 1px solid var(--site-rule-strong);
  background: var(--site-panel);
  font: 600 10px/1.3 var(--font-mono);
  color: var(--site-muted);
}

.mvt-ro {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
}
.mvt-ro-swatch {
  width: 11px;
  height: 11px;
  border-radius: 3px;
  border: 1px solid rgba(128, 128, 128, 0.4);
  flex: 0 0 auto;
}
.mvt-ro-code {
  font: 500 11px/1.3 var(--font-mono);
  color: var(--site-muted);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 165px;
}

.mvt-children {
  margin-left: 11px;
  padding-left: 8px;
  border-left: 1px solid var(--site-rule-strong);
  display: flex;
  flex-direction: column;
  gap: 2px;
}
</style>
