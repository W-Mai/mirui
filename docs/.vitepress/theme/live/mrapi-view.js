// Generic, human-friendly view-model and Rust stub renderer for decoded `.mrapi`
// extension summaries (`MirvmPlayground.inspect_extension_api_json`).
//
// Zero extension-specific or board-specific hardcoding: every hierarchy, entry
// point, quick-start snippet, inline event payload, and Rust stub is derived
// purely from the decoded `ApiDescription` metadata.

const PRIMITIVE_TYPES = new Set([
  '()', 'bool', 'char', 'str', 'String',
  'i8', 'i16', 'i32', 'i64', 'isize',
  'u8', 'u16', 'u32', 'u64', 'usize',
  'f32', 'f64',
]);

function toSnakeVar(name, fallback = 'ext') {
  const raw = String(name || '').trim();
  if (!raw) return fallback;
  const snake = raw
    .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
    .replace(/[^a-zA-Z0-9_]+/g, '_')
    .toLowerCase()
    .replace(/^_+|_+$/g, '');
  if (!snake || /^[0-9]/.test(snake)) return fallback;
  return snake;
}

/**
 * Parse a method/function signature like:
 *   `fn set_brightness(&mut self, value: u8) -> bool`
 * into structured display fields so the Docs view can render concise signatures
 * without repeating `&mut self` on every row.
 */
export function parseSignatureParts(sig, fallbackName = '') {
  const text = String(sig || '').trim();
  const head = text.match(/^(?:pub\s+)?fn\s+([A-Za-z0-9_:]+)\s*\(/);
  if (!head) {
    return {
      name: fallbackName || text,
      receiver: null,
      paramsText: '',
      paramNames: [],
      ret: '',
      compactDecl: text,
      fullDecl: text,
    };
  }
  const name = head[1];
  const openIdx = head[0].length - 1;
  let parenDepth = 0;
  let closeIdx = -1;
  for (let i = openIdx; i < text.length; i++) {
    const ch = text[i];
    if (ch === '(') parenDepth += 1;
    else if (ch === ')') {
      parenDepth -= 1;
      if (parenDepth === 0) {
        closeIdx = i;
        break;
      }
    }
  }
  if (closeIdx < 0) {
    return {
      name,
      receiver: null,
      paramsText: '',
      paramNames: [],
      ret: '',
      compactDecl: text,
      fullDecl: text,
    };
  }
  const rawParams = text.slice(openIdx + 1, closeIdx).trim();
  const tail = text.slice(closeIdx + 1).trim();
  const retMatch = tail.match(/^->\s*(.+)$/);
  const ret = retMatch ? retMatch[1].trim() : '';

  // Split top-level comma-separated parameters (respecting `<...>` / `(...)`).
  const parts = [];
  if (rawParams) {
    let depth = 0;
    let cur = '';
    for (let i = 0; i < rawParams.length; i++) {
      const ch = rawParams[i];
      if (ch === '(' || ch === '<' || ch === '[') depth += 1;
      else if (ch === ')' || ch === '>' || ch === ']') depth = Math.max(0, depth - 1);
      if (ch === ',' && depth === 0) {
        if (cur.trim()) parts.push(cur.trim());
        cur = '';
      } else {
        cur += ch;
      }
    }
    if (cur.trim()) parts.push(cur.trim());
  }

  let receiver = null;
  if (parts.length && /^&?(?:mut\s+)?self$/.test(parts[0])) {
    receiver = parts.shift();
  }
  const paramNames = parts.map((p) => {
    const colon = p.indexOf(':');
    return (colon >= 0 ? p.slice(0, colon) : p).trim();
  });
  const paramsText = parts.join(', ');
  const retSuffix = ret && ret !== '()' ? ` -> ${ret}` : '';
  const compactDecl = `fn ${name}(${paramsText})${retSuffix}`;

  return {
    name,
    receiver,
    paramsText,
    paramNames,
    ret: ret === '()' ? '' : ret,
    compactDecl,
    fullDecl: text,
  };
}

/**
 * Derive an ergonomic, hierarchical, searchable API reference view-model from
 * the JSON returned by `inspect_extension_api_json`.
 */
export function buildMrapiDocModel(info, opts = {}) {
  const ns = String(opts.namespace || info?.namespace || 'extension');
  const zh = Boolean(opts.zh);
  const rawModels = Array.isArray(info?.models) ? info.models : [];
  const rawTypes = Array.isArray(info?.types) ? info.types : [];
  const rawEvents = Array.isArray(info?.event_list) ? info.event_list : [];
  const rawWidgets = Array.isArray(info?.widget_list) ? info.widget_list : [];
  const rawComposes = Array.isArray(info?.composes) ? info.composes : [];
  const rawFunctions = Array.isArray(info?.function_list) ? info.function_list : [];
  const rawConsts = Array.isArray(info?.consts) ? info.consts : [];

  const modelByName = new Map(rawModels.map((m) => [m.name, m]));
  const typeByName = new Map(rawTypes.map((t) => [t.name, t]));

  // Walk host singleton models -> owned child models to assign canonical access paths.
  const roots = rawModels.filter((m) => m.singleton);
  const ownedMeta = new Map(); // modelName -> { accessPath, rootName, parentName, fieldName, varName, depth }
  const orderedModelNames = [];
  const seenModels = new Set();

  function walkOwned(model, accessPath, rootName, depth, visited = new Set()) {
    if (!model || visited.has(model.name)) return;
    visited.add(model.name);
    for (const f of model.field_list || []) {
      if (!f.owned_child) continue;
      const child = modelByName.get(f.ty);
      if (!child) continue;
      const childPath = `${accessPath}.${f.name}`;
      if (!ownedMeta.has(child.name)) {
        ownedMeta.set(child.name, {
          accessPath: childPath,
          rootName,
          parentName: model.name,
          fieldName: f.name,
          varName: f.name,
          depth,
        });
      }
      if (!seenModels.has(child.name)) {
        seenModels.add(child.name);
        orderedModelNames.push(child.name);
      }
      walkOwned(child, childPath, rootName, depth + 1, visited);
    }
  }

  for (const r of roots) {
    const varName = toSnakeVar(r.name, toSnakeVar(ns, 'state'));
    if (!seenModels.has(r.name)) {
      seenModels.add(r.name);
      orderedModelNames.push(r.name);
    }
    walkOwned(r, varName, r.name, 1);
  }
  for (const m of rawModels) {
    if (!seenModels.has(m.name)) {
      seenModels.add(m.name);
      orderedModelNames.push(m.name);
    }
  }

  // Enrich models in entry-first order (singleton root -> owned children -> standalone).
  const models = orderedModelNames.map((name) => {
    const m = modelByName.get(name);
    const meta = ownedMeta.get(name) || null;
    const isRoot = Boolean(m.singleton);
    const varName = isRoot
      ? toSnakeVar(m.name, toSnakeVar(ns, 'state'))
      : (meta?.varName || toSnakeVar(m.name, 'state'));
    const accessPath = isRoot ? varName : (meta?.accessPath || varName);

    const ownedChildren = [];
    const stateFields = [];
    for (const f of m.field_list || []) {
      if (f.owned_child) {
        const target = modelByName.get(f.ty);
        ownedChildren.push({
          name: f.name,
          ty: f.ty,
          accessPath: `${accessPath}.${f.name}`,
          fieldCount: target?.field_list?.filter((cf) => !cf.owned_child).length ?? target?.fields ?? 0,
          methodCount: target?.method_list?.length ?? target?.methods ?? 0,
        });
      } else {
        stateFields.push({
          name: f.name,
          ty: f.ty,
          observed: Boolean(f.observed),
          declCode: `${f.name}: ${f.ty}`,
          getterExpr: `${accessPath}.${f.name}()`,
          copySnippet: `${accessPath}.${f.name}()`,
        });
      }
    }

    const methods = (m.method_list || []).map((fnItem) => {
      const parsed = parseSignatureParts(fnItem.signature, fnItem.name);
      const callArgs = parsed.paramNames.join(', ');
      return {
        name: fnItem.name,
        mutates: Boolean(fnItem.mutates),
        signature: fnItem.signature,
        compactDecl: parsed.compactDecl,
        paramsText: parsed.paramsText,
        ret: parsed.ret,
        receiver: parsed.receiver,
        copySnippet: `${accessPath}.${fnItem.name}(${callArgs})`,
      };
    });

    return {
      name: m.name,
      anchorId: `mrapi-model-${m.name}`,
      singleton: isRoot,
      isOwnedChild: Boolean(meta),
      parentName: meta?.parentName || null,
      fieldName: meta?.fieldName || null,
      accessPath,
      varName,
      ownedChildren,
      stateFields,
      methods,
      fieldCount: stateFields.length,
      methodCount: methods.length,
    };
  });

  // Collect all type names referenced outside event payloads so we only hide
  // pure event-only payload structs from the separate Types section.
  const nonEventTypeRefs = new Set();
  const scanTypeText = (txt) => {
    for (const tok of String(txt || '').match(/[A-Z][A-Za-z0-9_]*/g) || []) {
      if (!PRIMITIVE_TYPES.has(tok)) nonEventTypeRefs.add(tok);
    }
  };
  for (const m of models) {
    for (const f of m.stateFields) scanTypeText(f.ty);
    for (const fnItem of m.methods) scanTypeText(fnItem.signature);
  }
  for (const w of rawWidgets) {
    for (const p of w.props || []) scanTypeText(p.ty);
  }
  for (const c of rawComposes) scanTypeText(c.signature);
  for (const fnItem of rawFunctions) scanTypeText(fnItem.signature);
  for (const c of rawConsts) scanTypeText(c.ty);

  // Events with inline payload struct fields.
  const inlinedEventPayloads = new Set();
  const events = rawEvents.map((ev) => {
    const payloadType = typeByName.get(ev.payload);
    const payloadFields = (payloadType && payloadType.kind === 'struct' && Array.isArray(payloadType.fields))
      ? payloadType.fields
      : [];
    if (payloadType && payloadType.kind === 'struct' && ev.payload === ev.name && !nonEventTypeRefs.has(ev.payload)) {
      inlinedEventPayloads.add(ev.payload);
    }
    const fieldSummary = payloadFields.length
      ? `{ ${payloadFields.map((f) => `${f.name}: ${f.ty}`).join(', ')} }`
      : (ev.payload && ev.payload !== '()' && ev.payload !== ev.name ? `(${ev.payload})` : '');
    const declCode = fieldSummary
      ? `on ${ev.name}(ev) // ${fieldSummary}`
      : `on ${ev.name}(ev)`;
    return {
      name: ev.name,
      payload: ev.payload || '()',
      emittable: Boolean(ev.emittable),
      payloadFields,
      declCode,
      copySnippet: `on ${ev.name}(ev) { /* ... */ }`,
    };
  });

  // Standalone types (enums & structs not exclusively inlined into Events).
  const types = rawTypes
    .filter((t) => !inlinedEventPayloads.has(t.name))
    .map((t) => ({
      name: t.name,
      kind: t.kind || 'type',
      variants: Array.isArray(t.variants) ? t.variants : [],
      fields: Array.isArray(t.fields) ? t.fields : [],
      copySnippet: t.kind === 'enum' && t.variants?.length
        ? `${t.name}::${String(t.variants[0]).split(/[( {]/)[0]}`
        : t.name,
    }));

  const widgets = rawWidgets.map((w) => ({
    name: w.name,
    props: Array.isArray(w.props) ? w.props : [],
    copySnippet: `${w.name} ()`,
  }));

  const composes = rawComposes.map((c) => {
    const parsed = parseSignatureParts(c.signature, c.name);
    return {
      name: c.name,
      signature: c.signature,
      copySnippet: `${c.name}(${parsed.paramNames.join(', ')})`,
    };
  });

  const functions = rawFunctions.map((fnItem) => {
    const formattedSig = fnItem.path
      ? String(fnItem.signature || '').replace(/^((?:pub\s+)?fn\s+)/, `$1${fnItem.path}::`)
      : String(fnItem.signature || '');
    const parsed = parseSignatureParts(formattedSig, fnItem.name);
    const qualName = fnItem.path ? `${fnItem.path}::${fnItem.name}` : fnItem.name;
    return {
      path: fnItem.path || '',
      name: fnItem.name,
      signature: formattedSig,
      copySnippet: `${qualName}(${parsed.paramNames.join(', ')})`,
    };
  });

  const consts = rawConsts.map((c) => {
    const qualName = c.path ? `${c.path}::${c.name}` : c.name;
    return {
      path: c.path || '',
      name: c.name,
      ty: c.ty,
      declCode: `const ${qualName}: ${c.ty}`,
      copySnippet: qualName,
    };
  });

  // Build concise, accurate Quick-Start code example derived purely from metadata.
  const quickStart = buildQuickStart({ ns, models, widgets, events, composes, functions, zh });

  // Non-empty category tabs for instant navigation.
  const categories = [];
  if (models.length) categories.push({ id: 'models', labelZh: '模型', labelEn: 'Models', count: models.length });
  if (events.length) categories.push({ id: 'events', labelZh: '事件', labelEn: 'Events', count: events.length });
  if (widgets.length) categories.push({ id: 'widgets', labelZh: '控件', labelEn: 'Widgets', count: widgets.length });
  if (composes.length) categories.push({ id: 'composes', labelZh: '组件', labelEn: 'Composes', count: composes.length });
  if (types.length) categories.push({ id: 'types', labelZh: '类型', labelEn: 'Types', count: types.length });
  if (functions.length || consts.length) {
    categories.push({
      id: 'functions',
      labelZh: '函数与常量',
      labelEn: 'Functions',
      count: functions.length + consts.length,
    });
  }

  return {
    namespace: ns,
    version: info?.version ?? null,
    fingerprint: info?.fingerprint || '',
    callableCount: info?.callable_count ?? 0,
    bytes: info?.bytes ?? 0,
    useLine: quickStart.useLine,
    quickStartCode: quickStart.code,
    rootModels: models.filter((m) => m.singleton),
    childModels: models.filter((m) => !m.singleton),
    models,
    events,
    widgets,
    composes,
    types,
    functions,
    consts,
    categories,
  };
}

function buildQuickStart({ ns, models, widgets, events, composes, functions, zh }) {
  const root = models.find((m) => m.singleton) || null;
  if (root) {
    const importList = [root.name];
    if (events.length) importList.push(events[0].name);
    const useLine = importList.length === 1
      ? `use ${ns}::${importList[0]};`
      : `use ${ns}::{${importList.join(', ')}};`;

    // Pick a representative child (or the root itself) with an observed field and a method.
    const sampleModel = models.find((m) => m.isOwnedChild && m.stateFields.length && m.methods.length)
      || models.find((m) => m.stateFields.length || m.methods.length)
      || root;
    const sampleField = sampleModel.stateFields.find((f) => f.observed) || sampleModel.stateFields[0] || null;
    const sampleMethod = sampleModel.methods[0] || null;

    const lines = [useLine, '', '#[compose]', `pub fn panel(${root.varName}: model!(${root.name})) -> Entity {`];
    if (sampleField) {
      lines.push(
        zh
          ? `    // 响应式读取: \${ ${sampleField.getterExpr} } -> ${sampleField.ty}`
          : `    // Reactive read: \${ ${sampleField.getterExpr} } -> ${sampleField.ty}`,
      );
    }
    if (sampleMethod) {
      lines.push(
        zh
          ? `    // 调用方法: ${sampleMethod.copySnippet}`
          : `    // Call method: ${sampleMethod.copySnippet}`,
      );
    }
    lines.push('    ui! { Column () {} }', '}');
    return { useLine, code: lines.join('\n') };
  }

  if (widgets.length) {
    const w = widgets[0];
    const useLine = `use ${ns}::${w.name};`;
    const sampleProps = (w.props || []).slice(0, 2).map((p) => `${p.name}: /* ${p.ty} */`).join(', ');
    const code = [
      useLine,
      '',
      '#[compose]',
      'pub fn panel() -> Entity {',
      `    ui! { ${w.name} (${sampleProps}) }`,
      '}',
    ].join('\n');
    return { useLine, code };
  }

  if (composes.length) {
    const c = composes[0];
    const useLine = `use ${ns}::${c.name};`;
    const code = [useLine, '', `// ui! { ${c.copySnippet} }`].join('\n');
    return { useLine, code };
  }

  if (functions.length) {
    const f = functions[0];
    const useLine = `use ${ns}::*;`;
    const code = [useLine, '', `// ${f.signature}`].join('\n');
    return { useLine, code };
  }

  const fallbackNames = [
    ...models.slice(0, 3).map((m) => m.name),
    ...events.slice(0, 2).map((e) => e.name),
  ].filter(Boolean);
  const useLine = fallbackNames.length
    ? `use ${ns}::{${fallbackNames.join(', ')}};`
    : `use ${ns}::*;`;
  return { useLine, code: useLine };
}

/**
 * Filter a built doc model by search query and active category pill.
 */
export function filterMrapiDoc(doc, query = '', category = 'all') {
  if (!doc) return null;
  const q = String(query || '').trim().toLowerCase();
  const hit = (s) => !q || String(s || '').toLowerCase().includes(q);
  const allow = (cat) => category === 'all' || category === cat;

  const models = allow('models')
    ? doc.models
      .map((m) => {
        if (!q) return m;
        const headerHit = hit(m.name) || hit(m.accessPath) || hit(m.fieldName);
        if (headerHit) return m;
        const stateFields = m.stateFields.filter((f) => hit(f.name) || hit(f.ty) || hit(f.getterExpr));
        const methods = m.methods.filter((fnItem) => hit(fnItem.name) || hit(fnItem.signature));
        const ownedChildren = m.ownedChildren.filter((c) => hit(c.name) || hit(c.ty) || hit(c.accessPath));
        if (!stateFields.length && !methods.length && !ownedChildren.length) return null;
        return { ...m, stateFields, methods, ownedChildren };
      })
      .filter(Boolean)
    : [];

  const events = allow('events')
    ? doc.events.filter((ev) =>
      hit(ev.name)
      || hit(ev.payload)
      || ev.payloadFields.some((f) => hit(f.name) || hit(f.ty)),
    )
    : [];

  const widgets = allow('widgets')
    ? doc.widgets.filter((w) =>
      hit(w.name) || w.props.some((p) => hit(p.name) || hit(p.ty)),
    )
    : [];

  const composes = allow('composes')
    ? doc.composes.filter((c) => hit(c.name) || hit(c.signature))
    : [];

  const types = allow('types')
    ? doc.types.filter((t) =>
      hit(t.name)
      || t.variants.some(hit)
      || t.fields.some((f) => hit(f.name) || hit(f.ty)),
    )
    : [];

  const functions = allow('functions')
    ? doc.functions.filter((f) => hit(f.name) || hit(f.path) || hit(f.signature))
    : [];

  const consts = allow('functions')
    ? doc.consts.filter((c) => hit(c.name) || hit(c.path) || hit(c.ty))
    : [];

  const totalMatches = models.length + events.length + widgets.length + composes.length
    + types.length + functions.length + consts.length;

  return {
    rootModels: models.filter((m) => m.singleton),
    childModels: models.filter((m) => !m.singleton),
    models,
    events,
    widgets,
    composes,
    types,
    functions,
    consts,
    totalMatches,
    hasFilter: Boolean(q) || category !== 'all',
  };
}

/**
 * Render a clean, valid, syntax-highlightable Rust declaration file (`.mrapi.rs`)
 * mirroring `.bind.rs` / `assets.rs` for developers who prefer reading raw Rust.
 */
export function renderMrapiRustStub(info, opts = {}) {
  const doc = buildMrapiDocModel(info, opts);
  const lines = [];
  const kb = doc.bytes ? `${(doc.bytes / 1024).toFixed(1)} KB` : '';
  const metaParts = [
    `${doc.namespace}${doc.version != null ? ` v${doc.version}` : ''}`,
    doc.callableCount ? `${doc.callableCount} callables` : '',
    kb,
    doc.fingerprint ? `FP ${doc.fingerprint}` : '',
  ].filter(Boolean);
  lines.push(`//! ${metaParts.join(' | ')}`);
  lines.push(`//! Read-only interface decoded from \`${opts.path || `${doc.namespace}.mrapi`}\`.`);
  lines.push('');

  if (doc.models.length) {
    lines.push('// Models');
    for (const m of doc.models) {
      if (m.singleton) {
        lines.push('#[model(host_singleton)]');
      } else {
        if (m.isOwnedChild) lines.push(`/// Accessed via \`${m.accessPath}\`.`);
        lines.push('#[model]');
      }
      lines.push(`pub struct ${m.name} {`);
      for (const c of m.ownedChildren) {
        lines.push(`    pub ${c.name}: model!(owned ${c.ty}),`);
      }
      for (const f of m.stateFields) {
        if (f.observed) lines.push('    #[observe]');
        lines.push(`    pub ${f.name}: ${f.ty},`);
      }
      lines.push('}');
      if (m.methods.length) {
        lines.push(`impl ${m.name} {`);
        for (const fnItem of m.methods) {
          lines.push(`    pub ${fnItem.signature};`);
        }
        lines.push('}');
      }
      lines.push('');
    }
  }

  if (doc.events.length) {
    lines.push('// Events');
    for (const ev of doc.events) {
      lines.push(ev.emittable ? '#[event(emittable)]' : '#[event]');
      if (ev.payloadFields.length) {
        lines.push(`pub struct ${ev.name} {`);
        for (const f of ev.payloadFields) {
          lines.push(`    pub ${f.name}: ${f.ty},`);
        }
        lines.push('}');
      } else if (ev.payload && ev.payload !== '()' && ev.payload !== ev.name) {
        lines.push(`pub struct ${ev.name}(pub ${ev.payload});`);
      } else {
        lines.push(`pub struct ${ev.name};`);
      }
      lines.push('');
    }
  }

  if (doc.widgets.length) {
    lines.push('// Widgets');
    for (const w of doc.widgets) {
      lines.push('#[widget]');
      lines.push(`pub struct ${w.name} {`);
      for (const p of w.props) {
        const tag = p.reactive ? ' // reactive ($)' : '';
        lines.push(`    pub ${p.name}: ${p.ty},${tag}`);
      }
      lines.push('}');
      lines.push('');
    }
  }

  if (doc.composes.length) {
    lines.push('// Composes');
    for (const c of doc.composes) {
      lines.push('#[compose]');
      lines.push(`pub ${c.signature};`);
    }
    lines.push('');
  }

  if (doc.types.length) {
    lines.push('// Types');
    for (const t of doc.types) {
      if (t.kind === 'enum') {
        lines.push(`pub enum ${t.name} {`);
        for (const v of t.variants) {
          lines.push(`    ${v},`);
        }
        lines.push('}');
      } else if (t.kind === 'struct') {
        lines.push(`pub struct ${t.name} {`);
        for (const f of t.fields) {
          lines.push(`    pub ${f.name}: ${f.ty},`);
        }
        lines.push('}');
      } else {
        lines.push(`pub struct ${t.name}(/* opaque */);`);
      }
      lines.push('');
    }
  }

  if (doc.functions.length || doc.consts.length) {
    lines.push('// Functions and constants');
    for (const c of doc.consts) {
      lines.push(`pub ${c.declCode};`);
    }
    for (const f of doc.functions) {
      lines.push(`pub ${f.signature};`);
    }
    lines.push('');
  }

  return lines.join('\n').trimEnd() + '\n';
}
