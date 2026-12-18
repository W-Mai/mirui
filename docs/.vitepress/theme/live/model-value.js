/**
 * Pure value helpers for `MirvmModelValue.vue` and `MirvmPlayground.vue`.
 *
 * Kept framework-free so integer clamping, wire mirroring, numeric stepping,
 * and composite summary badges are unit-testable with `node --test`.
 */

export const NUMERIC_TAGS = new Set(['signed', 'unsigned', 'float', 'fixed']);
export const COMPOSITE_TAGS = new Set(['struct', 'tuple', 'array', 'vec', 'cow_slice']);
export const LIVE_TEXT_TAGS = new Set(['string', 'text_document']);

/** Return the `edit_model` op kind corresponding to a reflected value tag. */
export function opKindForTag(tag) {
  switch (tag) {
    case 'signed':
    case 'unsigned':
    case 'float':
    case 'fixed':
    case 'char':
    case 'color':
      return tag;
    case 'string':
    case 'text_document':
      return 'string';
    default:
      return null;
  }
}

/** Return the formatted summary badge (`{n}`, `(n)`, or `[n]`) for a composite node. */
export function compositeBadgeText(tag, count) {
  const n = Number.isFinite(count) ? count : 0;
  if (tag === 'struct') return `{${n}}`;
  if (tag === 'tuple') return `(${n})`;
  return `[${n}]`;
}

/** Deterministic numeric step size (Shift multiplies by 10; never field-name specific). */
export function numericStepSize(tag, shiftKey = false) {
  const mult = shiftKey ? 10 : 1;
  if (tag === 'fixed' || tag === 'float') return 0.25 * mult;
  return 1 * mult;
}

/** Clamp an integer string to the reflected `[min, max]` bounds using BigInt precision. */
export function clampBigIntStr(rawStr, minBound, maxBound) {
  try {
    const trimmed = String(rawStr ?? '').trim();
    if (!trimmed) return null;
    let n = BigInt(trimmed);
    if (minBound != null) {
      const lo = BigInt(minBound);
      if (n < lo) n = lo;
    }
    if (maxBound != null) {
      const hi = BigInt(maxBound);
      if (n > hi) n = hi;
    }
    return n.toString();
  } catch {
    return null;
  }
}

/** Build the optional top-level `mirui-live` device wire delta payload for a field edit. */
export function buildTopLevelWire({ depth, slotOffset, tag, value, opKind, rawValue }) {
  if (depth !== 0 || slotOffset == null) return null;
  if (opKind === 'bool') return { slotOffset, raw: rawValue, kind: 'bool' };
  if (opKind === 'signed') {
    const w = value?.width || 'i32';
    return w === 'i64' ? null : { slotOffset, raw: rawValue, kind: w };
  }
  if (opKind === 'unsigned') {
    const w = value?.width || 'u32';
    return w === 'u64' ? null : { slotOffset, raw: rawValue, kind: w };
  }
  if (opKind === 'fixed') return { slotOffset, raw: rawValue, kind: 'fixed' };
  if (opKind === 'float' && value?.width === 'f32') {
    return { slotOffset, raw: rawValue, kind: 'f32' };
  }
  if (opKind === 'string' && tag === 'string') {
    return { slotOffset, raw: rawValue, kind: 'string' };
  }
  if (opKind === 'color') return { slotOffset, raw: rawValue, kind: 'color' };
  if (opKind === 'enum_variant' && !(value?.variants || []).some(v => v.has_payload)) {
    return { slotOffset, raw: `#${rawValue}`, kind: 'enum' };
  }
  return null;
}

/** Format the read-only display code for non-editable reflected values. */
export function formatReadOnlyValue(value) {
  const tag = value?.tag || 'unit';
  switch (tag) {
    case 'static_str':
    case 'string':
      return `"${value.value ?? ''}"`;
    case 'color':
      return value.hex8 || '#000000ff';
    case 'color_token':
      return value.name || '';
    case 'dimension':
      return value.formatted || '';
    case 'opaque':
      return value.summary || value.type_name || 'Opaque';
    case 'unit':
      return '()';
    default:
      return String(value?.value ?? '');
  }
}

/** Extract a flat `slot:slot_offset -> summary` map from a `model_tree_json()` root list for change flashing. */
export function collectFieldFingerprints(nodes, out = new Map()) {
  if (!Array.isArray(nodes)) return out;
  for (const node of nodes) {
    for (const f of node.fields || []) {
      out.set(`${node.slot}:${f.slot_offset}`, JSON.stringify(f.value));
    }
    for (const child of node.children || []) {
      if (child.kind === 'model' && child.node) {
        collectFieldFingerprints([child.node], out);
      } else if (child.kind === 'list') {
        collectFieldFingerprints(child.items || [], out);
      } else if (child.kind === 'map') {
        for (const entry of child.entries || []) {
          if (entry.node) collectFieldFingerprints([entry.node], out);
        }
      }
    }
  }
  return out;
}
