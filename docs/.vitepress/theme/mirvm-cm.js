import { Compartment, EditorState, RangeSetBuilder, StateEffect, StateField } from '@codemirror/state';
import {
  Decoration,
  EditorView,
  ViewPlugin,
  WidgetType,
  crosshairCursor,
  drawSelection,
  dropCursor,
  highlightActiveLine,
  highlightActiveLineGutter,
  keymap,
  lineNumbers,
  rectangularSelection,
} from '@codemirror/view';
import {
  HighlightStyle,
  bracketMatching,
  defaultHighlightStyle,
  foldGutter,
  foldKeymap,
  indentOnInput,
  indentUnit,
  syntaxHighlighting,
} from '@codemirror/language';
import {
  defaultKeymap,
  history,
  historyKeymap,
  indentWithTab,
} from '@codemirror/commands';
import {
  acceptCompletion,
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
  completionKeymap,
  startCompletion,
} from '@codemirror/autocomplete';
import { lintGutter, setDiagnostics } from '@codemirror/lint';
import { highlightSelectionMatches, searchKeymap } from '@codemirror/search';
import { rust } from '@codemirror/lang-rust';
import { tags as t } from '@lezer/highlight';
import { applyMirvmCompletion, getMirvmCompletions } from './mirvm-editor.js';

const FALLBACK_COLOR_TOKENS = [
  { name: 'Primary', dark: '#6f82ff', light: '#3452ff' },
  { name: 'OnPrimary', dark: '#0e0f11', light: '#ffffff' },
  { name: 'Secondary', dark: '#2b2d33', light: '#1e2024' },
  { name: 'OnSecondary', dark: '#f7f7f8', light: '#f7f7f8' },
  { name: 'Tertiary', dark: '#a78bfa', light: '#7c3aed' },
  { name: 'OnTertiary', dark: '#0e0f11', light: '#ffffff' },
  { name: 'Surface', dark: '#141518', light: '#ffffff' },
  { name: 'OnSurface', dark: '#ececee', light: '#1e2024' },
  { name: 'SurfaceVariant', dark: '#202227', light: '#f2f3f6' },
  { name: 'OnSurfaceVariant', dark: '#9fa2ac', light: '#5f6571' },
  { name: 'Success', dark: '#40c068', light: '#22984a' },
  { name: 'Error', dark: '#f05860', light: '#d83844' },
  { name: 'Outline', dark: '#434650', light: '#d4d7dd' },
  { name: 'Shadow', dark: '#000000', light: '#000000' },
];

const EXTRA_SNIPPETS = [
  {
    label: '#[preview]',
    insert: '#[preview(name = "Default", size = (340, 220), theme = "dark")]\npub fn preview_card() -> Entity {\n    ui! {\n        Column (padding: 16, gap: 8) {\n            \n        }\n    }\n}',
    kind: 'attr',
    detail: 'Preview entry point',
    boost: 25,
  },
  {
    label: 'preview',
    insert: '#[preview(name = "Variant", size = (340, 220), theme = "dark")]',
    kind: 'attr',
    detail: 'Stack #[preview] variant',
    boost: 15,
  },
];

const setFlashLineEffect = StateEffect.define();

const flashLineField = StateField.define({
  create() {
    return Decoration.none;
  },
  update(deco, tr) {
    deco = deco.map(tr.changes);
    for (const e of tr.effects) {
      if (e.is(setFlashLineEffect)) {
        if (!e.value || e.value < 1 || e.value > tr.state.doc.lines) {
          return Decoration.none;
        }
        const line = tr.state.doc.line(e.value);
        return Decoration.set([
          Decoration.line({ class: 'cm-mv-flash-line' }).range(line.from),
        ]);
      }
    }
    return deco;
  },
  provide: f => EditorView.decorations.from(f),
});

class ColorSwatchWidget extends WidgetType {
  constructor(color, from, to, rawText, isToken, onPick) {
    super();
    this.color = color;
    this.from = from;
    this.to = to;
    this.rawText = rawText;
    this.isToken = isToken;
    this.onPick = onPick;
  }

  eq(other) {
    return (
      other.color === this.color
      && other.from === this.from
      && other.to === this.to
      && other.rawText === this.rawText
    );
  }

  toDOM() {
    const span = document.createElement('span');
    span.className = 'cm-mv-swatch';
    span.style.backgroundColor = this.color;
    span.title = this.isToken
      ? `${this.rawText} (${this.color}) — click to pick`
      : `${this.rawText} — click to pick`;
    span.addEventListener('mousedown', e => {
      e.preventDefault();
      e.stopPropagation();
      this.onPick?.({
        color: this.color,
        from: this.from,
        to: this.to,
        rawText: this.rawText,
        isToken: this.isToken,
        rect: span.getBoundingClientRect(),
      });
    });
    return span;
  }

  ignoreEvent() {
    return true;
  }
}

function buildSwatchPlugin(getColorMap, onPick) {
  const tokenRe = /\bColorToken::([A-Za-z_][A-Za-z0-9_]*)\b/g;
  const rgbRe = /\bColor::rgb\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})\s*\)/g;

  function buildDecos(view) {
    const map = getColorMap();
    const matches = [];
    for (const { from, to } of view.visibleRanges) {
      const text = view.state.doc.sliceString(from, to);
      tokenRe.lastIndex = 0;
      let m;
      while ((m = tokenRe.exec(text)) !== null) {
        const hex = map.get(m[1]);
        if (hex) {
          matches.push({
            pos: from + m.index,
            from: from + m.index,
            to: from + m.index + m[0].length,
            color: hex,
            rawText: m[0],
            isToken: true,
          });
        }
      }
      rgbRe.lastIndex = 0;
      while ((m = rgbRe.exec(text)) !== null) {
        const r = Math.min(255, Number(m[1]));
        const g = Math.min(255, Number(m[2]));
        const b = Math.min(255, Number(m[3]));
        const hex = `#${[r, g, b].map(v => v.toString(16).padStart(2, '0')).join('')}`;
        matches.push({
          pos: from + m.index,
          from: from + m.index,
          to: from + m.index + m[0].length,
          color: hex,
          rawText: m[0],
          isToken: false,
        });
      }
    }
    matches.sort((a, b) => a.pos - b.pos);
    const builder = new RangeSetBuilder();
    for (const item of matches) {
      builder.add(
        item.pos,
        item.pos,
        Decoration.widget({
          widget: new ColorSwatchWidget(
            item.color,
            item.from,
            item.to,
            item.rawText,
            item.isToken,
            onPick,
          ),
          side: -1,
        }),
      );
    }
    return builder.finish();
  }

  return ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.decorations = buildDecos(view);
      }

      update(update) {
        if (update.docChanged || update.viewportChanged) {
          this.decorations = buildDecos(update.view);
        }
      }
    },
    { decorations: v => v.decorations },
  );
}

/**
 * Alt+Drag horizontal numeric scrubbing extension.
 */
function buildNumericScrubExtension(onScrubChange) {
  return EditorView.domEventHandlers({
    mousedown(event, view) {
      if (!event.altKey || event.button !== 0) return false;
      const pos = view.posAtCoords({ x: event.clientX, y: event.clientY });
      if (pos == null) return false;
      const line = view.state.doc.lineAt(pos);
      const rel = pos - line.from;
      const re = /-?\d+(?:\.\d+)?/g;
      let match;
      while ((match = re.exec(line.text)) !== null) {
        const start = match.index;
        const end = start + match[0].length;
        if (rel >= start && rel <= end) {
          if (start > 0 && /[A-Za-z_]/.test(line.text[start - 1])) continue;
          event.preventDefault();
          const numText = match[0];
          const isFloat = numText.includes('.');
          const decimals = isFloat ? numText.split('.')[1].length : 0;
          const initial = Number(numText);
          const docFrom = line.from + start;
          let currentLen = numText.length;
          const startX = event.clientX;
          document.body.style.cursor = 'ew-resize';

          const onMove = moveEvent => {
            const dx = moveEvent.clientX - startX;
            const step = isFloat
              ? (moveEvent.shiftKey ? 0.01 : 0.1)
              : (moveEvent.shiftKey ? 10 : 1);
            const deltaSteps = Math.round(dx / 4);
            const nextVal = initial + deltaSteps * step;
            const formatted = isFloat ? nextVal.toFixed(decimals) : String(Math.round(nextVal));
            view.dispatch({
              changes: { from: docFrom, to: docFrom + currentLen, insert: formatted },
            });
            currentLen = formatted.length;
            onScrubChange?.();
          };
          const onUp = () => {
            document.body.style.cursor = '';
            window.removeEventListener('mousemove', onMove);
            window.removeEventListener('mouseup', onUp);
          };
          window.addEventListener('mousemove', onMove);
          window.addEventListener('mouseup', onUp);
          return true;
        }
      }
      return false;
    },
  });
}

function makeHighlightStyle(dark) {
  if (dark) {
    return HighlightStyle.define([
      { tag: [t.keyword, t.modifier, t.controlKeyword], color: '#c792ea', fontWeight: '500' },
      { tag: [t.typeName, t.className, t.namespace], color: '#82aaff' },
      { tag: [t.macroName, t.meta, t.attributeName], color: '#ffcb6b' },
      { tag: [t.string, t.special(t.string)], color: '#c3e88d' },
      { tag: [t.number, t.bool, t.atom], color: '#f78c6c' },
      { tag: [t.comment, t.lineComment, t.blockComment], color: '#6b7280', fontStyle: 'italic' },
      { tag: [t.function(t.variableName), t.propertyName], color: '#89ddff' },
      { tag: [t.operator, t.punctuation], color: '#9ca3af' },
    ]);
  }
  return HighlightStyle.define([
    { tag: [t.keyword, t.modifier, t.controlKeyword], color: '#7c3aed', fontWeight: '500' },
    { tag: [t.typeName, t.className, t.namespace], color: '#0369a1' },
    { tag: [t.macroName, t.meta, t.attributeName], color: '#b45309' },
    { tag: [t.string, t.special(t.string)], color: '#15803d' },
    { tag: [t.number, t.bool, t.atom], color: '#c2410c' },
    { tag: [t.comment, t.lineComment, t.blockComment], color: '#6b7280', fontStyle: 'italic' },
    { tag: [t.function(t.variableName), t.propertyName], color: '#0f766e' },
    { tag: [t.operator, t.punctuation], color: '#64748b' },
  ]);
}

function makeEditorTheme(dark) {
  return EditorView.theme(
    {
      '&': {
        height: '100%',
        fontSize: '12.5px',
        fontFamily: 'var(--vp-font-family-mono, ui-monospace, SFMono-Regular, Menlo, monospace)',
        backgroundColor: 'transparent',
        color: dark ? '#e5e7eb' : '#1f2937',
      },
      '.cm-scroller': {
        overflow: 'auto',
        lineHeight: '1.62',
      },
      '.cm-content': {
        padding: '10px 0 36px',
        caretColor: dark ? '#93c5fd' : '#2563eb',
      },
      '.cm-gutters': {
        backgroundColor: dark ? 'rgba(20, 21, 24, 0.72)' : 'rgba(248, 250, 252, 0.92)',
        color: dark ? '#64748b' : '#94a3b8',
        borderRight: `1px solid ${dark ? 'rgba(255,255,255,0.07)' : 'rgba(15,23,42,0.08)'}`,
      },
      '.cm-activeLine': {
        backgroundColor: dark ? 'rgba(148, 163, 184, 0.08)' : 'rgba(59, 130, 246, 0.06)',
      },
      '.cm-activeLineGutter': {
        backgroundColor: dark ? 'rgba(148, 163, 184, 0.14)' : 'rgba(59, 130, 246, 0.10)',
        color: dark ? '#e2e8f0' : '#1e293b',
      },
      '.cm-tooltip.cm-tooltip-autocomplete': {
        borderRadius: '10px',
        overflow: 'hidden',
        border: `1px solid ${dark ? 'rgba(255,255,255,0.14)' : 'rgba(15,23,42,0.14)'}`,
        backgroundColor: dark ? '#181a20' : '#ffffff',
        boxShadow: '0 12px 30px rgba(0,0,0,0.28)',
      },
      '.cm-tooltip-autocomplete ul li': {
        padding: '4px 10px !important',
      },
      '.cm-tooltip-autocomplete ul li[aria-selected]': {
        backgroundColor: dark ? 'rgba(111, 130, 255, 0.24)' : 'rgba(52, 82, 255, 0.12)',
        color: dark ? '#f8fafc' : '#0f172a',
      },
      '.cm-mv-flash-line': {
        backgroundColor: dark ? 'rgba(111, 130, 255, 0.28) !important' : 'rgba(52, 82, 255, 0.18) !important',
        transition: 'background-color 0.35s ease',
      },
      '.cm-mv-swatch': {
        display: 'inline-block',
        width: '10px',
        height: '10px',
        borderRadius: '3px',
        marginRight: '4px',
        verticalAlign: '-1px',
        border: `1px solid ${dark ? 'rgba(255,255,255,0.35)' : 'rgba(15,23,42,0.28)'}`,
        cursor: 'pointer',
      },
      '.cm-lintRange-error': {
        backgroundImage: 'none',
        textDecoration: 'underline wavy #ef4444',
        textUnderlineOffset: '2px',
      },
      '.cm-lintRange-warning': {
        backgroundImage: 'none',
        textDecoration: 'underline wavy #f59e0b',
        textUnderlineOffset: '2px',
      },
    },
    { dark },
  );
}

/**
 * Apply a `mirvm-editor` snippet inside CodeMirror 6, preserving the line's
 * 4-space base indentation and placing the cursor inside the primary edit slot.
 */
function makeSnippetApply(insertText) {
  return (view, _completion, from, to) => {
    const docStr = view.state.doc.toString();
    const res = applyMirvmCompletion(docStr, from, to, insertText);
    view.dispatch({
      changes: { from, to, insert: res.inserted },
      selection: { anchor: res.caret },
      scrollIntoView: true,
    });
  };
}

/**
 * Build a CodeMirror 6 completion source that preserves all curated snippets from
 * `mirvm-editor.js` (Button, Text, Column, Row, walk, etc.) at top priority,
 * then supplements with live `Mirui::description()` catalog metadata.
 */
export function buildMirvmCompletionSource(getCatalog, getDark) {
  return context => {
    const doc = context.state.doc.toString();
    const pos = context.pos;
    const base = getMirvmCompletions(doc, pos, context.explicit);
    const catalog = getCatalog?.() || null;
    const dark = Boolean(getDark?.());
    const colorMap = new Map(
      (catalog?.color_tokens || FALLBACK_COLOR_TOKENS).map(c => [c.name, dark ? c.dark : c.light]),
    );

    const seenLabels = new Set();
    const options = [];

    // 1. Curated contextual completions & multi-line snippets (highest priority)
    if (base?.items?.length) {
      for (let i = 0; i < base.items.length; i++) {
        const item = base.items[i];
        const lowerKey = item.label.toLowerCase();
        if (seenLabels.has(lowerKey)) continue;
        seenLabels.add(lowerKey);
        const swatch = colorMap.get(item.label);
        const hasSnippet = item.insert && (item.insert.includes('\n') || item.insert !== item.label);
        options.push({
          label: item.label,
          type: mapCompletionType(item.kind),
          detail: swatch ? `${swatch} · ${item.detail}` : (hasSnippet ? `${item.detail} ⇥` : item.detail),
          boost: 40 - i,
          apply: makeSnippetApply(item.insert || item.label),
        });
      }
    }

    const before = doc.slice(Math.max(0, pos - 64), pos);

    // 2. Scoped enum completions from live Mirui::description() (e.g. `ColorToken::`, `AlignItems::`)
    const enumMatch = before.match(/([A-Z][A-Za-z0-9_]*)::([A-Za-z0-9_]*)$/);
    if (enumMatch) {
      const enumName = enumMatch[1];
      const prefix = enumMatch[2];
      const from = pos - prefix.length;
      if (catalog?.enums?.[enumName]) {
        for (const variant of catalog.enums[enumName]) {
          if (prefix && !variant.toLowerCase().startsWith(prefix.toLowerCase())) continue;
          const lowerKey = variant.toLowerCase();
          if (seenLabels.has(lowerKey)) continue;
          seenLabels.add(lowerKey);
          const swatch = enumName === 'ColorToken' ? colorMap.get(variant) : null;
          options.push({
            label: variant,
            type: 'enum',
            detail: swatch ? `${swatch} · ${enumName}` : enumName,
            boost: 20,
          });
        }
      }
      return options.length ? { from, to: pos, options } : null;
    }

    // 3. Attribute / `#[preview]` completions
    const attrMatch = before.match(/(#\[[A-Za-z_]*)$/);
    if (attrMatch) {
      const from = pos - attrMatch[1].length;
      const snippet = EXTRA_SNIPPETS[0];
      options.unshift({
        label: snippet.label,
        type: 'keyword',
        detail: `${snippet.detail} ⇥`,
        boost: 50,
        apply: makeSnippetApply(snippet.insert),
      });
      return { from, to: pos, options };
    }

    // 4. General identifier completions: merge EXTRA_SNIPPETS + Mirui::description() catalog
    const wordMatch = before.match(/([A-Za-z_][A-Za-z0-9_]*)$/);
    const from = base ? base.from : (wordMatch ? pos - wordMatch[1].length : pos);
    const prefix = wordMatch ? wordMatch[1].toLowerCase() : '';

    if (prefix.length >= 1 || context.explicit) {
      for (const snip of EXTRA_SNIPPETS) {
        if (prefix && !snip.label.toLowerCase().includes(prefix)) continue;
        const key = snip.label.toLowerCase();
        if (seenLabels.has(key)) continue;
        seenLabels.add(key);
        options.push({
          label: snip.label,
          type: 'keyword',
          detail: `${snip.detail} ⇥`,
          boost: snip.boost,
          apply: makeSnippetApply(snip.insert),
        });
      }

      if (catalog) {
        for (const w of catalog.widgets || []) {
          if (prefix && !w.name.toLowerCase().startsWith(prefix)) continue;
          const key = w.name.toLowerCase();
          if (seenLabels.has(key)) continue;
          seenLabels.add(key);
          options.push({
            label: w.name,
            type: 'class',
            detail: `widget (${(w.props || []).slice(0, 3).join(', ')})`,
            boost: 5,
            apply: makeSnippetApply(`${w.name} ()`),
          });
        }
        for (const p of catalog.common_props || []) {
          if (prefix && !p.toLowerCase().startsWith(prefix)) continue;
          const key = p.toLowerCase();
          if (seenLabels.has(key)) continue;
          seenLabels.add(key);
          options.push({
            label: p,
            type: 'property',
            detail: 'prop',
            boost: 0,
            apply: `${p}: `,
          });
        }
      }
    }

    if (!options.length) return null;
    return { from, to: pos, options, validFor: /^[A-Za-z0-9_#[\]]*$/ };
  };
}

function mapCompletionType(kind) {
  switch (kind) {
    case 'widget': return 'class';
    case 'prop': return 'property';
    case 'enum':
    case 'token': return 'enum';
    case 'method':
    case 'fn': return 'method';
    case 'field': return 'variable';
    case 'macro':
    case 'attr':
    case 'keyword': return 'keyword';
    default: return 'text';
  }
}

/**
 * Create a CodeMirror 6 instance configured for MirUI dynamic modules
 * with 4-space indentation, Tab+Enter snippet acceptance, live diagnostics,
 * inline color swatches, and Alt+Drag numeric scrubbing.
 */
export function createMirvmEditor({
  parent,
  doc,
  dark = true,
  readOnly = false,
  getCatalog,
  onChange,
  onCompile,
  onColorPick,
  onScrub,
  onCursorLine,
}) {
  const themeCompartment = new Compartment();
  const syntaxCompartment = new Compartment();
  const readOnlyCompartment = new Compartment();
  let isDark = dark;

  const getColorMap = () => {
    const tokens = getCatalog?.()?.color_tokens || FALLBACK_COLOR_TOKENS;
    return new Map(tokens.map(c => [c.name, isDark ? c.dark : c.light]));
  };

  const extensions = [
    EditorState.tabSize.of(4),
    indentUnit.of('    '),
    lineNumbers(),
    highlightActiveLineGutter(),
    highlightActiveLine(),
    history(),
    foldGutter(),
    drawSelection(),
    dropCursor(),
    EditorState.allowMultipleSelections.of(true),
    indentOnInput(),
    bracketMatching(),
    closeBrackets(),
    rectangularSelection(),
    crosshairCursor(),
    highlightSelectionMatches(),
    rust(),
    flashLineField,
    themeCompartment.of(makeEditorTheme(dark)),
    syntaxCompartment.of([
      syntaxHighlighting(makeHighlightStyle(dark)),
      syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
    ]),
    readOnlyCompartment.of(EditorState.readOnly.of(readOnly)),
    keymap.of([
      {
        key: 'Mod-Enter',
        run: () => {
          onCompile?.();
          return true;
        },
      },
      {
        key: 'Ctrl-Space',
        run: startCompletion,
      },
      // Tab accepts active completion / snippet first, then falls back to 4-space indent
      {
        key: 'Tab',
        run: acceptCompletion,
      },
      ...completionKeymap,
      ...closeBracketsKeymap,
      ...defaultKeymap,
      ...searchKeymap,
      ...historyKeymap,
      ...foldKeymap,
      indentWithTab,
    ]),
  ];

  if (!readOnly) {
    extensions.push(
      lintGutter(),
      autocompletion({
        override: [buildMirvmCompletionSource(getCatalog, () => isDark)],
        activateOnTyping: true,
        maxRenderedOptions: 12,
        defaultKeymap: false,
      }),
      buildSwatchPlugin(getColorMap, onColorPick),
      buildNumericScrubExtension(onScrub),
      EditorView.updateListener.of(update => {
        if (update.docChanged) {
          onChange?.(update.state.doc.toString());
        }
        if (update.selectionSet) {
          const line = update.state.doc.lineAt(update.state.selection.main.head).number;
          onCursorLine?.(line);
        }
      }),
    );
  }

  const view = new EditorView({
    state: EditorState.create({ doc, extensions }),
    parent,
  });

  let flashTimer;

  return {
    view,
    getValue() {
      return view.state.doc.toString();
    },
    setValue(nextDoc) {
      if (view.state.doc.toString() === nextDoc) return;
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: nextDoc },
      });
    },
    replaceRange(from, to, insert) {
      view.dispatch({ changes: { from, to, insert } });
    },
    setDark(nextDark) {
      isDark = nextDark;
      view.dispatch({
        effects: [
          themeCompartment.reconfigure(makeEditorTheme(nextDark)),
          syntaxCompartment.reconfigure([
            syntaxHighlighting(makeHighlightStyle(nextDark)),
            syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
          ]),
        ],
      });
    },
    setDiagnostics(items) {
      if (readOnly) return;
      const docObj = view.state.doc;
      const cmDiags = (items || []).map(d => {
        const lineNum = Math.max(1, Math.min(docObj.lines, Number(d.line) || 1));
        const lineInfo = docObj.line(lineNum);
        const colOffset = Math.max(0, Math.min(lineInfo.length, (Number(d.col) || 1) - 1));
        const from = lineInfo.from + colOffset;
        const rest = lineInfo.text.slice(colOffset);
        const tokenMatch = rest.match(/^[A-Za-z0-9_]+|^\S+/);
        const to = Math.min(
          lineInfo.to,
          from + Math.max(1, tokenMatch ? tokenMatch[0].length : lineInfo.to - from),
        );
        const msg = d.help ? `${d.message}\nhelp: ${d.help}` : d.message;
        return {
          from,
          to: Math.max(from, to),
          severity: d.severity === 'warning' ? 'warning' : 'error',
          source: d.code ? `mircc[${d.code}]` : 'mircc',
          message: msg,
        };
      });
      view.dispatch(setDiagnostics(view.state, cmDiags));
    },
    jumpToLine(lineNum, col = 1) {
      const clamped = Math.max(1, Math.min(view.state.doc.lines, Number(lineNum) || 1));
      const line = view.state.doc.line(clamped);
      const pos = line.from + Math.max(0, Math.min(line.length, (Number(col) || 1) - 1));
      view.dispatch({
        selection: { anchor: pos },
        effects: [
          EditorView.scrollIntoView(pos, { y: 'center' }),
          setFlashLineEffect.of(clamped),
        ],
      });
      view.focus();
      clearTimeout(flashTimer);
      flashTimer = setTimeout(() => {
        view.dispatch({ effects: setFlashLineEffect.of(null) });
      }, 1400);
    },
    destroy() {
      clearTimeout(flashTimer);
      view.destroy();
    },
  };
}

/**
 * Find the 1-based line number of a widget `id: "..."` or text literal in source code
 * for Canvas -> Code bidirectional X-Ray jump.
 */
export function findSourceLineForWidget(source, { id, text }) {
  const lines = source.split('\n');
  if (id) {
    const escaped = id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`\\bid\\s*:\\s*"${escaped}"`);
    const idx = lines.findIndex(l => re.test(l));
    if (idx >= 0) return idx + 1;
  }
  if (text && text.length >= 2) {
    const idx = lines.findIndex(l => l.includes(`"${text}"`));
    if (idx >= 0) return idx + 1;
  }
  return null;
}

/**
 * Encode `{ preset, code }` into a URL-safe hash string (`vm=...`).
 */
export function encodeShareHash(payload) {
  const json = JSON.stringify(payload);
  const bytes = new TextEncoder().encode(json);
  let bin = '';
  for (let i = 0; i < bytes.length; i++) bin += String.fromCharCode(bytes[i]);
  const b64 = btoa(bin).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  return `vm=${b64}`;
}

/**
 * Decode a `#vm=...` URL hash back into `{ preset, code }`, or `null` if invalid.
 */
export function decodeShareHash(hash) {
  if (!hash) return null;
  const cleaned = hash.startsWith('#') ? hash.slice(1) : hash;
  const match = cleaned.match(/(?:^|&)vm=([A-Za-z0-9_-]+)/);
  if (!match) return null;
  try {
    const b64 = match[1].replace(/-/g, '+').replace(/_/g, '/');
    const pad = b64.length % 4 === 0 ? '' : '='.repeat(4 - (b64.length % 4));
    const bin = atob(b64 + pad);
    const bytes = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    const parsed = JSON.parse(new TextDecoder().decode(bytes));
    if (parsed && typeof parsed.code === 'string') return parsed;
  } catch {
    return null;
  }
  return null;
}

/**
 * Compute a lightweight line-by-line diff summary between preset base and edited source.
 */
export function computeLineDiff(baseText, currentText) {
  const a = baseText.split('\n');
  const b = currentText.split('\n');
  const max = Math.max(a.length, b.length);
  const hunks = [];
  for (let i = 0; i < max; i++) {
    if (a[i] !== b[i]) {
      if (a[i] !== undefined) hunks.push({ kind: 'del', line: i + 1, text: a[i] });
      if (b[i] !== undefined) hunks.push({ kind: 'add', line: i + 1, text: b[i] });
    }
  }
  return hunks;
}
