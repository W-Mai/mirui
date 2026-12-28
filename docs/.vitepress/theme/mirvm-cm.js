import { diff } from '@codemirror/merge';
import { Compartment, EditorState, Prec, RangeSetBuilder, StateEffect, StateField } from '@codemirror/state';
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
  isolateHistory,
} from '@codemirror/commands';
import {
  acceptCompletion,
  autocompletion,
  closeBrackets,
  closeBracketsKeymap,
  completionKeymap,
  snippet,
  startCompletion,
} from '@codemirror/autocomplete';
import { lintGutter, setDiagnostics } from '@codemirror/lint';
import { editorOffset } from './live/diagnostics.js';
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

const INTERACTIVE_SNIPPETS = [
  {
    label: 'Button',
    template: 'Button (frame: (96, 32), border_radius: 8, "${1:Click}") on Tap {\n    ${2}\n}${}',
    kind: 'widget',
    detail: 'Interactive button snippet',
    boost: 95,
  },
  {
    label: 'Text',
    template: 'Text (font_size: ${1:14}, text_color: ColorToken::${2:OnSurface}, "${3:Hello}")${}',
    kind: 'widget',
    detail: 'Text label snippet',
    boost: 92,
  },
  {
    label: 'Column',
    template: 'Column (gap: ${1:8}) {\n    ${2}\n}${}',
    kind: 'widget',
    detail: 'Vertical flex snippet',
    boost: 90,
  },
  {
    label: 'Row',
    template: 'Row (gap: ${1:8}, align: AlignItems::Center) {\n    ${2}\n}${}',
    kind: 'widget',
    detail: 'Horizontal flex snippet',
    boost: 89,
  },
  {
    label: 'Stack',
    template: 'Stack () {\n    ${1}\n}${}',
    kind: 'widget',
    detail: 'Layered container snippet',
    boost: 86,
  },
  {
    label: 'Scroll',
    template: 'Scroll (gap: ${1:6}) {\n    ${2}\n}${}',
    kind: 'widget',
    detail: 'Scroll container snippet',
    boost: 84,
  },
  {
    label: 'TabBar',
    template: 'TabBar (id: "${1:tabs}", count: ${2:2}, height: 32) {\n    Text ("${3:One}")\n    Text ("${4:Two}")\n} on SelectionChanged {\n    ${5}\n}${}',
    kind: 'widget',
    detail: 'Horizontal tab strip snippet',
    boost: 84,
  },
  {
    label: 'PageView',
    rawInsert: 'PageView (page: ${ 0 }) on CreatePage {\n    ui! { View () }\n}',
    kind: 'widget',
    detail: 'Animated page container snippet',
    boost: 82,
  },
  {
    label: 'Canvas',
    template: 'Canvas (width: Dimension::FULL, height: ${1:120})${}',
    kind: 'widget',
    detail: '2D retained drawing surface',
    boost: 82,
  },
  {
    label: 'ProgressBar',
    rawInsert: 'ProgressBar (value: ${ 0.5 })',
    kind: 'widget',
    detail: 'Progress bar snippet',
    boost: 80,
  },
  {
    label: 'Slider',
    rawInsert: 'Slider (min: 0, max: 100, value: ${ 50 }) on ValueChanged {\n    \n}',
    kind: 'widget',
    detail: 'Range slider snippet',
    boost: 80,
  },
  {
    label: 'Switch',
    rawInsert: 'Switch (frame: (44, 24), off_color: ColorToken::Outline, on: ${ true }) on Toggled {\n    \n}',
    kind: 'widget',
    detail: 'Boolean switch snippet',
    boost: 80,
  },
  {
    label: 'Checkbox',
    rawInsert: 'Checkbox (frame: (20, 20), border_radius: 5, border: (ColorToken::Outline, 1), checked: ${ true }) on Toggled {\n    \n}',
    kind: 'widget',
    detail: 'Checkbox snippet',
    boost: 78,
  },
  {
    label: 'Icon',
    template: 'Icon (path: ${1:ICON_STAR}, color: ColorToken::${2:Primary}, width: 16, height: 16)${}',
    kind: 'widget',
    detail: 'Vector icon snippet',
    boost: 78,
  },
  {
    label: 'Image',
    template: 'Image (src: "${1:emblem_img}", frame: (${2:24}, ${3:24}))${}',
    kind: 'widget',
    detail: 'Raster / vector image snippet',
    boost: 78,
  },
  {
    label: 'View',
    template: 'View (frame: (${1:48}, ${2:48}), bg_color: ColorToken::${3:SurfaceVariant}, border_radius: 8)${}',
    kind: 'widget',
    detail: 'Primitive view snippet',
    boost: 76,
  },
  {
    label: 'ui!',
    template: 'ui! {\n    ${1}\n}${}',
    kind: 'macro',
    detail: 'Declarative UI tree snippet',
    boost: 88,
  },
  {
    label: 'style!',
    template: 'style! {\n    ${1:padding: 12,}\n}${}',
    kind: 'macro',
    detail: 'Const StylePreset snippet',
    boost: 85,
  },
  {
    label: 'walk',
    template: 'walk ${1:0..8} with ${2:idx} {\n    ${3}\n}${}',
    kind: 'keyword',
    detail: 'Range UI loop snippet',
    boost: 86,
  },
  {
    label: '#[preview]',
    template: '#[preview(name = "${1:Default}", size = (${2:340}, ${3:220}), theme = "${4:dark}")]\npub fn ${5:panel_preview}(state: model!(${6:State})) -> Entity {\n    ui! { ${7:panel}(state) }\n}${}',
    kind: 'attr',
    detail: 'Preview harness calling #[compose] UI',
    boost: 96,
  },
  {
    label: 'preview',
    template: '#[preview(name = "${1:Variant}", size = (${2:340}, ${3:220}), theme = "${4:dark}")]$' + '{}',
    kind: 'attr',
    detail: 'Stack #[preview] variant',
    boost: 88,
  },
  {
    label: 'on Tap',
    template: 'on Tap {\n    ${1}\n}${}',
    kind: 'keyword',
    detail: 'Tap event handler snippet',
    boost: 84,
  },
  {
    label: 'if',
    template: 'if ${1:cond} {\n    ${2}\n}${}',
    kind: 'keyword',
    detail: 'if branch snippet',
    boost: 87,
  },
  {
    label: 'if else',
    template: 'if ${1:cond} {\n    ${2}\n} else {\n    ${3}\n}${}',
    kind: 'keyword',
    detail: 'if / else branch snippet',
    boost: 85,
  },
  {
    label: 'else',
    template: 'else {\n    ${1}\n}${}',
    kind: 'keyword',
    detail: 'else branch snippet',
    boost: 86,
  },
  {
    label: 'match',
    template: 'match ${1:expr} {\n    ${2:_} => ${3},\n}${}',
    kind: 'keyword',
    detail: 'match expression snippet',
    boost: 84,
  },
  {
    label: 'for',
    template: 'for ${1:item} in ${2:0..8} {\n    ${3}\n}${}',
    kind: 'keyword',
    detail: 'for loop snippet',
    boost: 82,
  },
  {
    label: 'let',
    template: 'let ${1:name} = ${2:value};${}',
    kind: 'keyword',
    detail: 'Immutable binding snippet',
    boost: 83,
  },
  {
    label: 'let mut',
    template: 'let mut ${1:name} = ${2:value};${}',
    kind: 'keyword',
    detail: 'Mutable binding snippet',
    boost: 82,
  },
];

const INTERACTIVE_SNIPPET_MAP = new Map(
  INTERACTIVE_SNIPPETS.map(s => [s.label.toLowerCase(), s]),
);

const setFlashLineEffect = StateEffect.define();
const refreshSwatchesEffect = StateEffect.define();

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
  constructor(color, from, to, rawText, isToken, tokenName, onPick) {
    super();
    this.color = color;
    this.from = from;
    this.to = to;
    this.rawText = rawText;
    this.isToken = isToken;
    this.tokenName = tokenName;
    this.onPick = onPick;
  }

  eq(other) {
    return (
      other.color === this.color
      && other.from === this.from
      && other.to === this.to
      && other.rawText === this.rawText
      && other.tokenName === this.tokenName
    );
  }

  toDOM() {
    const span = document.createElement('span');
    span.className = 'cm-mv-swatch';
    span.style.backgroundColor = this.color;
    span.title = this.isToken
      ? `${this.rawText} (${this.color}) — click to pick or inject into Theme`
      : `${this.rawText} — click to pick`;
    const openPicker = e => {
      e.preventDefault();
      e.stopPropagation();
      this.onPick?.({
        color: this.color,
        from: this.from,
        to: this.to,
        rawText: this.rawText,
        isToken: this.isToken,
        tokenName: this.tokenName,
        rect: span.getBoundingClientRect(),
      });
    };
    span.addEventListener('pointerdown', openPicker);
    span.addEventListener('mousedown', e => {
      e.preventDefault();
      e.stopPropagation();
    });
    return span;
  }

  ignoreEvent() {
    return true;
  }
}

function buildSwatchPlugin(getColorMap, onPick) {
  const customTokenRe = /\bColorToken::custom\(\s*"([^"]+)"\s*\)/g;
  const tokenRe = /\bColorToken::([A-Z][A-Za-z0-9_]*)\b/g;
  const rgbaRe = /\bColor::rgba?\(\s*(\d{1,3})\s*,\s*(\d{1,3})\s*,\s*(\d{1,3})(?:\s*,\s*(\d{1,3}))?\s*\)/g;
  const hexRe = /\bColor::hex\(\s*0x([0-9a-fA-F]{6,8})\s*\)/g;

  function buildDecos(view) {
    const map = getColorMap();
    const matches = [];
    for (const { from, to } of view.visibleRanges) {
      const text = view.state.doc.sliceString(from, to);
      customTokenRe.lastIndex = 0;
      let m;
      while ((m = customTokenRe.exec(text)) !== null) {
        const hex = map.get(m[1]) || '#8b5cf6';
        matches.push({
          pos: from + m.index,
          from: from + m.index,
          to: from + m.index + m[0].length,
          color: hex,
          rawText: m[0],
          isToken: true,
          tokenName: m[1],
        });
      }
      tokenRe.lastIndex = 0;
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
            tokenName: m[1],
          });
        }
      }
      rgbaRe.lastIndex = 0;
      while ((m = rgbaRe.exec(text)) !== null) {
        const r = Math.min(255, Number(m[1]));
        const g = Math.min(255, Number(m[2]));
        const b = Math.min(255, Number(m[3]));
        const hasA = m[4] !== undefined;
        const a = hasA ? Math.min(255, Number(m[4])) : 255;
        const hex = hasA && a < 255
          ? `#${[r, g, b, a].map(v => v.toString(16).padStart(2, '0')).join('')}`
          : `#${[r, g, b].map(v => v.toString(16).padStart(2, '0')).join('')}`;
        matches.push({
          pos: from + m.index,
          from: from + m.index,
          to: from + m.index + m[0].length,
          color: hex,
          rawText: m[0],
          isToken: false,
          tokenName: null,
        });
      }
      hexRe.lastIndex = 0;
      while ((m = hexRe.exec(text)) !== null) {
        matches.push({
          pos: from + m.index,
          from: from + m.index,
          to: from + m.index + m[0].length,
          color: `#${m[1]}`,
          rawText: m[0],
          isToken: false,
          tokenName: null,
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
            item.tokenName,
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
        const forceRefresh = update.transactions.some(tr =>
          tr.effects.some(e => e.is(refreshSwatchesEffect)),
        );
        if (update.docChanged || update.viewportChanged || forceRefresh) {
          this.decorations = buildDecos(update.view);
        }
      }
    },
    { decorations: v => v.decorations },
  );
}

const DSL_RUST_KEYWORDS = new Set([
  'as', 'async', 'await', 'break', 'const', 'continue', 'crate', 'dyn',
  'else', 'enum', 'extern', 'false', 'fn', 'for', 'if', 'impl', 'in',
  'let', 'loop', 'match', 'mod', 'move', 'mut', 'pub', 'ref', 'return',
  'self', 'Self', 'static', 'struct', 'super', 'trait', 'true', 'type',
  'unsafe', 'use', 'where', 'while',
]);

const DSL_SPECIAL_KEYWORDS = new Set(['walk', 'with', 'on']);

/**
 * Scan `ui! { ... }` and `style! { ... }` macro bodies and emit sorted,
 * non-overlapping semantic token ranges for MirUI DSL syntax highlighting.
 */
export function collectDslHighlightTokens(src) {
  if (!src) return [];
  const ranges = [];
  const n = src.length;
  const blocks = [];

  // 1. Find top-level `ui! { ... }` and `style! { ... }` brace spans
  let i = 0;
  let inStr = false;
  while (i < n) {
    const c = src[i];
    const c2 = src[i + 1];
    if (!inStr && c === '/' && c2 === '/') {
      while (i < n && src[i] !== '\n') i++;
      continue;
    }
    if (!inStr && c === '/' && c2 === '*') {
      i += 2;
      let d = 1;
      while (i < n && d > 0) {
        if (src[i] === '/' && src[i + 1] === '*') { d++; i += 2; }
        else if (src[i] === '*' && src[i + 1] === '/') { d--; i += 2; }
        else i++;
      }
      continue;
    }
    if (c === '"' && src[i - 1] !== '\\') {
      inStr = !inStr;
      i++;
      continue;
    }
    if (inStr) { i++; continue; }

    if ((c === 'u' || c === 's') && (i === 0 || !/[A-Za-z0-9_]/.test(src[i - 1]))) {
      const m = src.slice(i).match(/^(ui|style)!\s*\{/);
      if (m) {
        const openIdx = i + m[0].length - 1;
        let depth = 1;
        let j = openIdx + 1;
        let bStr = false;
        while (j < n && depth > 0) {
          const ch = src[j];
          const ch2 = src[j + 1];
          if (!bStr && ch === '/' && ch2 === '/') {
            while (j < n && src[j] !== '\n') j++;
            continue;
          }
          if (!bStr && ch === '/' && ch2 === '*') {
            j += 2;
            let bd = 1;
            while (j < n && bd > 0) {
              if (src[j] === '/' && src[j + 1] === '*') { bd++; j += 2; }
              else if (src[j] === '*' && src[j + 1] === '/') { bd--; j += 2; }
              else j++;
            }
            continue;
          }
          if (ch === '"' && src[j - 1] !== '\\') {
            bStr = !bStr;
            j++;
            continue;
          }
          if (!bStr) {
            if (ch === '{') depth++;
            else if (ch === '}') depth--;
          }
          j++;
        }
        blocks.push({ from: openIdx + 1, to: Math.max(openIdx + 1, j - 1), kind: m[1] });
        i = j;
        continue;
      }
    }
    i++;
  }

  // 2. Tokenize inside every `ui! { ... }` / `style! { ... }` block
  for (const blk of blocks) {
    let p = blk.from;
    const end = blk.to;
    let prevWord = '';
    let prevPunct = '';
    while (p < end) {
      const c = src[p];
      const c2 = src[p + 1];

      // Line comment
      if (c === '/' && c2 === '/') {
        let q = p + 2;
        while (q < end && src[q] !== '\n') q++;
        ranges.push({ from: p, to: q, cls: 'cm-dsl-comment' });
        p = q;
        continue;
      }
      // Block comment
      if (c === '/' && c2 === '*') {
        let q = p + 2;
        let d = 1;
        while (q < end && d > 0) {
          if (src[q] === '/' && src[q + 1] === '*') { d++; q += 2; }
          else if (src[q] === '*' && src[q + 1] === '/') { d--; q += 2; }
          else q++;
        }
        ranges.push({ from: p, to: q, cls: 'cm-dsl-comment' });
        p = q;
        continue;
      }
      // String literal
      if (c === '"') {
        let q = p + 1;
        while (q < end) {
          if (src[q] === '\\') { q += 2; continue; }
          if (src[q] === '"') { q++; break; }
          q++;
        }
        ranges.push({ from: p, to: Math.min(q, end), cls: 'cm-dsl-string' });
        prevWord = '';
        prevPunct = '';
        p = q;
        continue;
      }
      // Reactive `${` or anchor `@(` / `@{`
      if ((c === '$' && c2 === '{') || (c === '@' && (c2 === '(' || c2 === '{'))) {
        ranges.push({ from: p, to: p + 2, cls: 'cm-dsl-reactive' });
        prevWord = '';
        prevPunct = c + c2;
        p += 2;
        continue;
      }
      // Numeric literal
      if (/[0-9]/.test(c) && (p === blk.from || !/[A-Za-z0-9_]/.test(src[p - 1]))) {
        let q = p + 1;
        while (q < end && /[0-9a-fA-FxXoObB_.eE]/.test(src[q])) {
          if (src[q] === '.' && src[q + 1] === '.') break; // preserve `0..8` range operator
          q++;
        }
        ranges.push({ from: p, to: q, cls: 'cm-dsl-number' });
        prevWord = '';
        prevPunct = '';
        p = q;
        continue;
      }
      // Identifier / keyword / widget / prop / macro / enum / fn call
      if (/[A-Za-z_]/.test(c)) {
        let q = p + 1;
        while (q < end && /[A-Za-z0-9_]/.test(src[q])) q++;
        const word = src.slice(p, q);
        let ws = q;
        while (ws < end && (src[ws] === ' ' || src[ws] === '\t')) ws++;
        const nextCh = src[ws];
        const nextTwo = src.slice(ws, ws + 2);

        if (src[q] === '!') {
          ranges.push({ from: p, to: q + 1, cls: 'cm-dsl-macro' });
          prevWord = word + '!';
          prevPunct = '';
          p = q + 1;
          continue;
        }

        let cls = null;
        if (prevWord === 'on' && /^[A-Z]/.test(word)) {
          cls = 'cm-dsl-event';
        } else if (DSL_SPECIAL_KEYWORDS.has(word)) {
          cls = 'cm-dsl-dsl-kw';
        } else if (DSL_RUST_KEYWORDS.has(word)) {
          cls = 'cm-dsl-kw';
        } else if (nextCh === ':' && nextTwo !== '::') {
          cls = 'cm-dsl-prop';
        } else if (prevPunct === '::') {
          cls = /^[A-Z][A-Z0-9_]*$/.test(word) ? 'cm-dsl-const' : (/^[A-Z]/.test(word) ? 'cm-dsl-enum' : 'cm-dsl-fn');
        } else if (nextTwo === '::') {
          cls = 'cm-dsl-type';
        } else if (/^[A-Z][A-Z0-9_]{2,}$/.test(word)) {
          cls = 'cm-dsl-const';
        } else if (/^[A-Z]/.test(word)) {
          if (nextCh === '(' || nextCh === '{') {
            cls = (word === 'Some' || word === 'Ok' || word === 'Err') ? 'cm-dsl-type' : 'cm-dsl-widget';
          } else {
            cls = 'cm-dsl-type';
          }
        } else if (prevPunct === '.' && nextCh === '(') {
          cls = 'cm-dsl-fn';
        } else if (nextCh === '(') {
          cls = 'cm-dsl-fn';
        }

        if (cls) {
          ranges.push({ from: p, to: q, cls });
        }
        prevWord = word;
        prevPunct = '';
        p = q;
        continue;
      }
      // Track `::` and `.`
      if (c === ':' && c2 === ':') {
        prevPunct = '::';
        p += 2;
        continue;
      }
      if (c === '.') {
        prevPunct = '.';
        p += 1;
        continue;
      }
      if (!/\s/.test(c)) {
        prevWord = '';
        prevPunct = c;
      }
      p += 1;
    }
  }
  return ranges;
}

function buildDslHighlightPlugin() {
  const markCache = new Map();
  const getMark = cls => {
    let m = markCache.get(cls);
    if (!m) {
      m = Decoration.mark({ class: cls });
      markCache.set(cls, m);
    }
    return m;
  };

  function buildDecos(view) {
    const tokens = collectDslHighlightTokens(view.state.doc.toString());
    if (!tokens.length) return Decoration.none;
    const builder = new RangeSetBuilder();
    const vis = view.visibleRanges;
    for (const tok of tokens) {
      if (tok.from >= tok.to) continue;
      const inView = vis.some(r => tok.to > r.from && tok.from < r.to);
      if (!inView) continue;
      builder.add(tok.from, tok.to, getMark(tok.cls));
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
      /* mirui DSL syntax highlighting inside ui! { ... } & style! { ... } */
      '.cm-dsl-widget': { color: dark ? '#7dd3fc' : '#0284c7', fontWeight: '600' },
      '.cm-dsl-prop': { color: dark ? '#a5b4fc' : '#4f46e5' },
      '.cm-dsl-dsl-kw': { color: dark ? '#f472b6' : '#db2777', fontWeight: '600' },
      '.cm-dsl-kw': { color: dark ? '#c792ea' : '#7c3aed', fontWeight: '500' },
      '.cm-dsl-event': { color: dark ? '#fbbf24' : '#b45309', fontWeight: '600' },
      '.cm-dsl-reactive': { color: dark ? '#34d399' : '#059669', fontWeight: '600' },
      '.cm-dsl-type': { color: dark ? '#82aaff' : '#0369a1' },
      '.cm-dsl-enum': { color: dark ? '#67e8f9' : '#0e7490' },
      '.cm-dsl-const': { color: dark ? '#fdba74' : '#c2410c' },
      '.cm-dsl-fn': { color: dark ? '#89ddff' : '#0f766e' },
      '.cm-dsl-macro': { color: dark ? '#ffcb6b' : '#b45309', fontWeight: '500' },
      '.cm-dsl-string': { color: dark ? '#c3e88d' : '#15803d' },
      '.cm-dsl-number': { color: dark ? '#f78c6c' : '#c2410c' },
      '.cm-dsl-comment': { color: '#6b7280', fontStyle: 'italic' },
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
      /* Modern Studio Search & Replace Panel (replaces default CodeMirror 90s look) */
      '.cm-panels': {
        backgroundColor: dark ? '#16181e' : '#f8fafc',
        color: dark ? '#e5e7eb' : '#1e293b',
        borderColor: dark ? 'rgba(255,255,255,0.09)' : 'rgba(15,23,42,0.10)',
      },
      '.cm-panels-bottom': {
        borderTop: `1px solid ${dark ? 'rgba(255,255,255,0.09)' : 'rgba(15,23,42,0.10)'}`,
      },
      '.cm-panel.cm-search': {
        display: 'flex',
        flexWrap: 'wrap',
        alignItems: 'center',
        gap: '6px',
        padding: '8px 34px 8px 12px',
        fontFamily: 'var(--font-ui, system-ui, sans-serif)',
        fontSize: '12px',
      },
      '.cm-panel.cm-search br': {
        flexBasis: '100%',
        height: '0',
      },
      '.cm-panel.cm-search input.cm-textfield': {
        height: '26px',
        padding: '0 9px',
        borderRadius: '7px',
        border: `1px solid ${dark ? 'rgba(255,255,255,0.14)' : 'rgba(15,23,42,0.16)'}`,
        backgroundColor: dark ? '#0f1116' : '#ffffff',
        color: dark ? '#f1f5f9' : '#0f172a',
        fontFamily: 'var(--vp-font-family-mono, ui-monospace, monospace)',
        fontSize: '11.5px',
        outline: 'none',
        margin: '0',
        minWidth: '150px',
      },
      '.cm-panel.cm-search input.cm-textfield:focus': {
        borderColor: dark ? '#6f82ff' : '#3452ff',
        boxShadow: dark ? '0 0 0 2px rgba(111,130,255,0.22)' : '0 0 0 2px rgba(52,82,255,0.16)',
      },
      '.cm-panel.cm-search button.cm-button': {
        height: '26px',
        padding: '0 9px',
        borderRadius: '7px',
        border: `1px solid ${dark ? 'rgba(255,255,255,0.12)' : 'rgba(15,23,42,0.14)'}`,
        backgroundImage: 'none',
        backgroundColor: dark ? '#20232c' : '#ffffff',
        color: dark ? '#cbd5e1' : '#334155',
        fontFamily: 'var(--font-ui, system-ui, sans-serif)',
        fontSize: '11.5px',
        fontWeight: '500',
        textTransform: 'capitalize',
        cursor: 'pointer',
        margin: '0',
        transition: 'background-color 120ms ease, color 120ms ease, border-color 120ms ease',
      },
      '.cm-panel.cm-search button.cm-button:hover': {
        backgroundColor: dark ? '#2a2e3a' : '#f1f5f9',
        color: dark ? '#ffffff' : '#0f172a',
        borderColor: dark ? 'rgba(255,255,255,0.22)' : 'rgba(15,23,42,0.24)',
      },
      '.cm-panel.cm-search label': {
        display: 'inline-flex',
        alignItems: 'center',
        gap: '5px',
        padding: '3px 7px',
        borderRadius: '6px',
        fontSize: '11px',
        color: dark ? '#94a3b8' : '#64748b',
        cursor: 'pointer',
        margin: '0',
        userSelect: 'none',
      },
      '.cm-panel.cm-search label:hover': {
        backgroundColor: dark ? 'rgba(255,255,255,0.06)' : 'rgba(15,23,42,0.05)',
        color: dark ? '#e2e8f0' : '#0f172a',
      },
      '.cm-panel.cm-search input[type="checkbox"]': {
        accentColor: dark ? '#6f82ff' : '#3452ff',
        margin: '0',
        cursor: 'pointer',
      },
      '.cm-panel.cm-search button[name="close"]': {
        position: 'absolute',
        top: '7px',
        right: '8px',
        width: '24px',
        height: '24px',
        borderRadius: '6px',
        color: dark ? '#94a3b8' : '#64748b',
        fontSize: '16px',
        lineHeight: '1',
        display: 'inline-flex',
        alignItems: 'center',
        justifyContent: 'center',
        cursor: 'pointer',
      },
      '.cm-panel.cm-search button[name="close"]:hover': {
        backgroundColor: dark ? 'rgba(255,255,255,0.08)' : 'rgba(15,23,42,0.06)',
        color: dark ? '#f8fafc' : '#0f172a',
      },
      '.cm-searchMatch': {
        backgroundColor: dark ? 'rgba(250, 204, 21, 0.24)' : 'rgba(250, 204, 21, 0.36)',
        borderRadius: '2px',
      },
      '.cm-searchMatch-selected': {
        backgroundColor: dark ? 'rgba(111, 130, 255, 0.44)' : 'rgba(52, 82, 255, 0.28)',
        outline: `1px solid ${dark ? '#818cf8' : '#3452ff'}`,
        borderRadius: '2px',
      },
      '.cm-mv-toml-comment': {
        color: dark ? '#64748b' : '#94a3b8',
        fontStyle: 'italic',
      },
      '.cm-mv-toml-section': {
        color: dark ? '#818cf8' : '#3452ff',
        fontWeight: '600',
      },
      '.cm-mv-toml-key': {
        color: dark ? '#7dd3fc' : '#0369a1',
      },
      '.cm-mv-toml-str': {
        color: dark ? '#86efac' : '#15803d',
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

function snippetApplyFor(entry) {
  if (entry.template) return snippet(entry.template);
  return makeSnippetApply(entry.rawInsert || entry.insert || entry.label);
}

/**
 * Classify the cursor's structural position inside MirUI DSL:
 * - `'props'`: inside widget `(...)` property list or `style! { ... }` at key position
 * - `'value'`: inside widget `(...)` or `style! { ... }` after `prop:` at value position
 * - `'block'`: inside `{ ... }` child block, function body, or top-level (NEVER suggest `prop:` keys!)
 */
export function detectCursorUiContext(doc, pos) {
  let parenDepth = 0;
  let braceDepth = 0;
  let bracketDepth = 0;
  let inStr = false;

  // Scan backwards to find the nearest enclosing unclosed delimiter
  let opener = null;
  let openerIdx = -1;
  for (let i = pos - 1; i >= 0; i--) {
    const c = doc[i];
    if (c === '"' && doc[i - 1] !== '\\') {
      inStr = !inStr;
      continue;
    }
    if (inStr) continue;
    if (c === ')') parenDepth++;
    else if (c === '(') {
      if (parenDepth === 0) {
        opener = '(';
        openerIdx = i;
        break;
      }
      parenDepth--;
    } else if (c === '}') braceDepth++;
    else if (c === '{') {
      if (braceDepth === 0) {
        opener = '{';
        openerIdx = i;
        break;
      }
      braceDepth--;
    } else if (c === ']') bracketDepth++;
    else if (c === '[') {
      if (bracketDepth === 0) {
        opener = '[';
        openerIdx = i;
        break;
      }
      bracketDepth--;
    }
  }

  let inPropContainer = false;
  if (opener === '(') {
    const beforeOpen = doc.slice(Math.max(0, openerIdx - 32), openerIdx).trimEnd();
    if (/\b[A-Z][A-Za-z0-9_]*$/.test(beforeOpen)) {
      inPropContainer = true;
    }
  } else if (opener === '{') {
    const beforeOpen = doc.slice(Math.max(0, openerIdx - 24), openerIdx).trimEnd();
    if (/style!$/.test(beforeOpen)) {
      inPropContainer = true;
    }
  }

  if (!inPropContainer) return 'block';

  const tail = doc.slice(openerIdx + 1, pos);
  const lastComma = tail.lastIndexOf(',');
  const lastNewline = tail.lastIndexOf('\n');
  const segment = tail.slice(Math.max(lastComma, lastNewline) + 1);
  const withoutPaths = segment.replace(/::/g, '');
  if (withoutPaths.includes(':')) return 'value';
  return 'props';
}

/**
 * Build a CodeMirror 6 completion source that ALWAYS serves curated interactive
 * multi-stop snippets (`Button`, `Text`, `Column`, `Row`, `walk`, `#[preview]`, ...)
 * from the very first keystroke without stale 1-char caching, then supplements
 * with contextual `mirvm-editor` items and live `Mirui::description()` metadata.
 */
export function buildMirvmCompletionSource(getCatalog, getDark) {
  return context => {
    const doc = context.state.doc.toString();
    const pos = context.pos;
    const before = doc.slice(Math.max(0, pos - 64), pos);
    const catalog = getCatalog?.() || null;
    const dark = Boolean(getDark?.());
    const colorMap = new Map(
      (catalog?.color_tokens || FALLBACK_COLOR_TOKENS).map(c => [c.name, dark ? c.dark : c.light]),
    );

    const seenLabels = new Set();
    const options = [];

    // 1. Scoped enum completions (`ColorToken::`, `AlignItems::`, local enums)
    const enumMatch = before.match(/([A-Z][A-Za-z0-9_]*)::([A-Za-z0-9_]*)$/);
    if (enumMatch) {
      const enumName = enumMatch[1];
      const prefix = enumMatch[2];
      const from = pos - prefix.length;
      const base = getMirvmCompletions(doc, pos, true);
      if (base?.items?.length) {
        for (let i = 0; i < base.items.length; i++) {
          const item = base.items[i];
          const key = item.label.toLowerCase();
          if (seenLabels.has(key)) continue;
          seenLabels.add(key);
          const swatch = enumName === 'ColorToken' ? colorMap.get(item.label) : null;
          options.push({
            label: item.label,
            type: mapCompletionType(item.kind),
            detail: swatch ? `${swatch} · ${item.detail}` : item.detail,
            boost: 40 - i,
            apply: makeSnippetApply(item.insert || item.label),
          });
        }
      }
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

    // 2. Member dot completions (`state.rpm()`, `state.launcher().volume()`, `self.rpm`, `event.key`)
    const dotMatch = before.match(/([A-Za-z_][A-Za-z0-9_()]*(?:\.[A-Za-z_][A-Za-z0-9_()]*)*)\.([A-Za-z0-9_]*)$/);
    if (dotMatch) {
      const base = getMirvmCompletions(doc, pos, true);
      const from = base?.from ?? (pos - dotMatch[2].length);
      if (base?.items?.length) {
        for (let i = 0; i < base.items.length; i++) {
          const item = base.items[i];
          const key = item.label.toLowerCase();
          if (seenLabels.has(key)) continue;
          seenLabels.add(key);
          options.push({
            label: item.label,
            type: mapCompletionType(item.kind),
            detail: item.detail,
            boost: 60 - i,
            apply: makeSnippetApply(item.insert || item.label),
          });
        }
      }
      // Extension host-singleton model chain completions (`dev.display().brightness()`)
      if (catalog?.extensions?.length) {
        const chain = dotMatch[1].split('.').map(s => s.replace(/\(\)$/, ''));
        const memberPrefix = dotMatch[2].toLowerCase();
        const rootVar = chain[0];
        const bindingRe = new RegExp(`\\b${rootVar}\\s*:\\s*model!\\(\\s*(?:[A-Za-z0-9_]+::)*([A-Z][A-Za-z0-9_]*)\\s*\\)`);
        const bindHit = doc.match(bindingRe);
        if (bindHit) {
          const findExtModel = (name) => {
            for (const ext of catalog.extensions) {
              const hit = (ext.models || []).find(m => m.name === name);
              if (hit) return { ext, model: hit };
            }
            return null;
          };
          let cur = findExtModel(bindHit[1]);
          for (let ci = 1; ci < chain.length && cur; ci++) {
            const step = chain[ci];
            const childField = (cur.model.fields || []).find(
              f => typeof f === 'object' && f && f.name === step && f.owned_child,
            );
            if (!childField) {
              cur = null;
              break;
            }
            const nextName = String(childField.ty || '').split('::').pop();
            cur = findExtModel(nextName);
          }
          if (cur) {
            for (const field of cur.model.fields || []) {
              const fieldName = typeof field === 'string' ? field : field?.name;
              if (!fieldName) continue;
              const fieldTy = typeof field === 'string' ? '' : (field?.ty || '');
              const lbl = `${fieldName}()`;
              if (memberPrefix && !fieldName.toLowerCase().startsWith(memberPrefix)) continue;
              if (seenLabels.has(lbl.toLowerCase())) continue;
              seenLabels.add(lbl.toLowerCase());
              options.push({
                label: lbl,
                type: 'property',
                detail: `${cur.ext.namespace} ${fieldTy}`.trim(),
                boost: 55,
              });
            }
            for (const method of cur.model.methods || []) {
              const methodName = typeof method === 'string' ? method : method?.name;
              if (!methodName) continue;
              if (memberPrefix && !methodName.toLowerCase().startsWith(memberPrefix)) continue;
              const lbl = `${methodName}()`;
              if (seenLabels.has(lbl.toLowerCase())) continue;
              seenLabels.add(lbl.toLowerCase());
              options.push({
                label: lbl,
                type: 'method',
                detail: `${cur.ext.namespace} method`,
                boost: 50,
              });
            }
          }
        }
      }
      return options.length ? { from, to: pos, options } : null;
    }

    // 3. Attribute / `#[preview]` completions
    const attrMatch = before.match(/(#\[[A-Za-z0-9_]*)$/);
    if (attrMatch) {
      const from = pos - attrMatch[1].length;
      const previewSnip = INTERACTIVE_SNIPPET_MAP.get('#[preview]');
      if (previewSnip) {
        seenLabels.add('#[preview]');
        options.push({
          label: previewSnip.label,
          type: 'keyword',
          detail: `${previewSnip.detail} ⇥`,
          boost: 98,
          apply: snippetApplyFor(previewSnip),
        });
      }
      const base = getMirvmCompletions(doc, pos, true);
      for (const item of base?.items || []) {
        const key = item.label.toLowerCase();
        if (seenLabels.has(key)) continue;
        seenLabels.add(key);
        options.push({
          label: item.label,
          type: 'keyword',
          detail: item.detail,
          boost: 40,
          apply: makeSnippetApply(item.insert || item.label),
        });
      }
      return options.length ? { from, to: pos, options } : null;
    }

    // 4. General identifier completions: context-aware (`block` vs `props` vs `value`)
    const wordMatch = before.match(/([A-Za-z_][A-Za-z0-9_]*)$/);
    const prefix = wordMatch ? wordMatch[1].toLowerCase() : '';
    if (!prefix && !context.explicit) return null;
    const from = wordMatch ? pos - wordMatch[1].length : pos;
    const uiCtx = detectCursorUiContext(doc, pos);

    // 4a. Interactive multi-stop snippets first (block context gets widgets + control flow; value context gets control flow like `if`/`match`)
    if (uiCtx === 'block' || uiCtx === 'value') {
      for (const snip of INTERACTIVE_SNIPPETS) {
        if (uiCtx === 'value' && snip.kind !== 'keyword') continue;
        const lbl = snip.label.toLowerCase();
        if (prefix && !lbl.startsWith(prefix) && !lbl.includes(prefix)) continue;
        if (seenLabels.has(lbl)) continue;
        seenLabels.add(lbl);
        const startsBonus = prefix && lbl.startsWith(prefix) ? 10 : 0;
        options.push({
          label: snip.label,
          type: mapCompletionType(snip.kind),
          detail: `${snip.detail} ⇥`,
          boost: snip.boost + startsBonus,
          apply: snippetApplyFor(snip),
        });
      }
    }

    // 4b. Curated `mirvm-editor` contextual completions (locals, models, keywords, props, filtered by UI context)
    const base = getMirvmCompletions(doc, pos, true);
    if (base?.items?.length) {
      for (let i = 0; i < base.items.length; i++) {
        const item = base.items[i];
        // Never suggest widget `prop:` keys inside a `{ ... }` child block!
        if (uiCtx === 'block' && item.kind === 'prop') continue;
        // Inside widget prop key position (`Text (|)`), skip child-block widgets & event handlers
        if (uiCtx === 'props' && (item.kind === 'widget' || item.kind === 'event' || item.kind === 'attr')) continue;
        // Inside prop value position (`text_color: |`), skip prop keys and block widgets
        if (uiCtx === 'value' && (item.kind === 'prop' || item.kind === 'widget' || item.kind === 'event' || item.kind === 'attr')) continue;
        const key = item.label.toLowerCase();
        if (seenLabels.has(key)) continue;
        seenLabels.add(key);
        const swatch = colorMap.get(item.label);
        const hasSnippet = item.insert && (item.insert.includes('\n') || item.insert !== item.label);
        let ctxBoost = 45 - i;
        if (uiCtx === 'props' && item.kind === 'prop') ctxBoost = 75 - i;
        else if (item.kind === 'local') ctxBoost = 92 - i;
        else if (item.kind === 'keyword') ctxBoost = 68 - i;
        options.push({
          label: item.label,
          type: mapCompletionType(item.kind),
          detail: swatch ? `${swatch} · ${item.detail}` : (hasSnippet ? `${item.detail} ⇥` : item.detail),
          boost: ctxBoost,
          apply: makeSnippetApply(item.insert || item.label),
        });
      }
    }

    // 4c. Live `Mirui::description()` catalog fallback (respecting UI context)
    if (catalog) {
      if (uiCtx === 'value' || prefix.startsWith('icon_')) {
        for (const name of catalog.icons || []) {
          const key = name.toLowerCase();
          if (!key.startsWith(prefix) || seenLabels.has(key)) continue;
          seenLabels.add(key);
          options.push({ label: name, type: 'constant', detail: 'IconAsset', boost: 35 });
        }
      }
      if (uiCtx === 'block') {
        for (const w of catalog.widgets || []) {
          if (prefix && !w.name.toLowerCase().startsWith(prefix)) continue;
          const key = w.name.toLowerCase();
          if (seenLabels.has(key)) continue;
          seenLabels.add(key);
          options.push({
            label: w.name,
            type: 'class',
            detail: `widget (${(w.props || []).slice(0, 3).join(', ')})`,
            boost: 10,
            apply: makeSnippetApply(`${w.name} ()`),
          });
        }
      }
      if (uiCtx === 'props') {
        for (const p of catalog.common_props || []) {
          if (prefix && !p.toLowerCase().startsWith(prefix)) continue;
          const key = p.toLowerCase();
          if (seenLabels.has(key)) continue;
          seenLabels.add(key);
          options.push({
            label: p,
            type: 'property',
            detail: 'prop',
            boost: 25,
            apply: `${p}: `,
          });
        }
      }
      if (catalog.extensions?.length && uiCtx !== 'props') {
        for (const ext of catalog.extensions) {
          for (const m of ext.models || []) {
            if (prefix && !m.name.toLowerCase().startsWith(prefix)) continue;
            const key = m.name.toLowerCase();
            if (seenLabels.has(key)) continue;
            seenLabels.add(key);
            options.push({
              label: m.name,
              type: 'class',
              detail: `${ext.namespace} ${m.singleton ? 'singleton model' : 'model'}`,
              boost: 22,
            });
          }
          for (const c of ext.components || []) {
            if (prefix && !c.toLowerCase().startsWith(prefix)) continue;
            const key = c.toLowerCase();
            if (seenLabels.has(key)) continue;
            seenLabels.add(key);
            options.push({ label: c, type: 'class', detail: `${ext.namespace} component`, boost: 18 });
          }
          for (const ev of ext.events || []) {
            if (prefix && !ev.toLowerCase().startsWith(prefix)) continue;
            const key = ev.toLowerCase();
            if (seenLabels.has(key)) continue;
            seenLabels.add(key);
            options.push({ label: ev, type: 'class', detail: `${ext.namespace} event`, boost: 16 });
          }
          for (const fn of ext.functions || []) {
            if (prefix && !fn.toLowerCase().startsWith(prefix)) continue;
            const key = fn.toLowerCase();
            if (seenLabels.has(key)) continue;
            seenLabels.add(key);
            options.push({ label: fn, type: 'function', detail: `${ext.namespace} fn`, boost: 15 });
          }
        }
      }
    }

    if (!options.length) return null;
    // Omit `validFor` so every keystroke re-ranks snippets cleanly without stale 1-char caches.
    return { from, to: pos, options };
  };
}

function mapCompletionType(kind) {
  switch (kind) {
    case 'widget':
    case 'type': return 'class';
    case 'prop':
    case 'getter': return 'property';
    case 'enum':
    case 'token': return 'enum';
    case 'method':
    case 'fn': return 'method';
    case 'local':
    case 'field': return 'variable';
    case 'const': return 'constant';
    case 'macro':
    case 'attr':
    case 'keyword': return 'keyword';
    default: return 'text';
  }
}

function buildTomlHighlightPlugin() {
  return ViewPlugin.fromClass(
    class {
      constructor(view) {
        this.decorations = this.build(view);
      }
      update(update) {
        if (update.docChanged || update.viewportChanged) {
          this.decorations = this.build(update.view);
        }
      }
      build(view) {
        const builder = new RangeSetBuilder();
        for (const { from, to } of view.visibleRanges) {
          let pos = from;
          while (pos <= to) {
            const line = view.state.doc.lineAt(pos);
            const text = line.text;
            const spans = [];
            const trimmed = text.trimStart();
            const indent = text.length - trimmed.length;
            if (trimmed.startsWith('#')) {
              spans.push({ from: line.from + indent, to: line.to, cls: 'cm-mv-toml-comment' });
            } else if (/^\[[^\]]+\]/.test(trimmed)) {
              const endBracket = text.indexOf(']', line.from - line.from + indent);
              if (endBracket >= 0) {
                spans.push({ from: line.from + indent, to: line.from + endBracket + 1, cls: 'cm-mv-toml-section' });
              }
            } else {
              const eqIdx = text.indexOf('=');
              if (eqIdx > 0) {
                spans.push({ from: line.from + indent, to: line.from + eqIdx, cls: 'cm-mv-toml-key' });
                const strRe = /"(?:[^"\\]|\\.)*"/g;
                strRe.lastIndex = eqIdx + 1;
                let m;
                while ((m = strRe.exec(text)) !== null) {
                  spans.push({ from: line.from + m.index, to: line.from + m.index + m[0].length, cls: 'cm-mv-toml-str' });
                }
              }
              const hashIdx = text.indexOf('#');
              if (hashIdx >= 0) {
                const insideStr = spans.some(s => line.from + hashIdx >= s.from && line.from + hashIdx < s.to);
                if (!insideStr) {
                  spans.push({ from: line.from + hashIdx, to: line.to, cls: 'cm-mv-toml-comment' });
                }
              }
            }
            spans.sort((a, b) => a.from - b.from || a.to - b.to);
            let lastEnd = line.from;
            for (const s of spans) {
              if (s.from >= lastEnd && s.to > s.from) {
                builder.add(s.from, s.to, Decoration.mark({ class: s.cls }));
                lastEnd = s.to;
              }
            }
            if (line.to >= to) break;
            pos = line.to + 1;
          }
        }
        return builder.finish();
      }
    },
    { decorations: v => v.decorations },
  );
}

// Map selections, folds and decorations through just the edited ranges. Keep
// formatting separate from typing on either side in this file's undo history.
export function formatMirvmSource(view, format) {
  if (view.state.readOnly) return false;
  const source = view.state.doc.toString();
  const formatted = format(source);
  if (formatted === source) return false;
  const changes = diff(source, formatted).map(({ fromA, toA, fromB, toB }) => ({
    from: fromA, to: toA, insert: formatted.slice(fromB, toB),
  }));
  view.dispatch({
    changes,
    annotations: isolateHistory.of('full'),
    userEvent: 'input.format',
    scrollIntoView: true,
  });
  return true;
}

/**
 * Create a CodeMirror 6 instance configured for MirUI dynamic modules
 * with 4-space indentation, Tab+Enter snippet acceptance, live diagnostics,
 * inline color swatches, Alt+Drag numeric scrubbing, and per-file EditorState caching.
 */
export function createMirvmEditor({
  parent,
  doc,
  fileKey = 'lib.rs',
  dark = true,
  readOnly = false,
  getCatalog,
  getLivePalette,
  onChange,
  onCompile,
  onFormat,
  onColorPick,
  onScrub,
  onCursorLine,
}) {
  const themeCompartment = new Compartment();
  const syntaxCompartment = new Compartment();
  const readOnlyCompartment = new Compartment();
  const langCompartment = new Compartment();
  let isDark = dark;
  let currentFileKey = fileKey;
  let suppressChange = false;
  const fileStates = new Map();

  const getColorMap = () => {
    const live = getLivePalette?.();
    if (live?.tokens?.length) {
      return new Map(live.tokens.map(t => [t.name, t.hex]));
    }
    const tokens = getCatalog?.()?.color_tokens || FALLBACK_COLOR_TOKENS;
    return new Map(tokens.map(c => [c.name, isDark ? c.dark : c.light]));
  };

  function langExtensionsFor(key) {
    if (typeof key === 'string' && key.endsWith('.toml')) {
      return [buildTomlHighlightPlugin()];
    }
    const rsExts = [rust(), buildDslHighlightPlugin()];
    if (!readOnly) {
      rsExts.push(
        autocompletion({
          override: [buildMirvmCompletionSource(getCatalog, () => isDark)],
          activateOnTyping: true,
          maxRenderedOptions: 12,
          defaultKeymap: false,
        }),
        buildSwatchPlugin(getColorMap, onColorPick),
        buildNumericScrubExtension(onScrub),
      );
    }
    return rsExts;
  }

  function buildExtensions(key) {
    const exts = [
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
      langCompartment.of(langExtensionsFor(key)),
      flashLineField,
      themeCompartment.of(makeEditorTheme(isDark)),
      syntaxCompartment.of([
        syntaxHighlighting(makeHighlightStyle(isDark)),
        syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
      ]),
      readOnlyCompartment.of(EditorState.readOnly.of(readOnly)),
      Prec.highest(
        keymap.of([
          {
            key: 'Shift-Alt-f',
            // Option with a letter enters accented text on macOS.
            mac: 'Shift-Ctrl-f',
            run: () => onFormat?.() ?? false,
          },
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
          // Highest priority: Tab accepts active completion / snippet before snippet-field or indentWithTab
          {
            key: 'Tab',
            run: acceptCompletion,
          },
          ...completionKeymap,
        ]),
      ),
      keymap.of([
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...searchKeymap,
        ...historyKeymap,
        ...foldKeymap,
        indentWithTab,
      ]),
    ];

    if (!readOnly) {
      exts.push(
        lintGutter(),
        EditorView.updateListener.of(update => {
          if (update.docChanged && !suppressChange) {
            onChange?.(update.state.doc.toString(), currentFileKey);
          }
          if (update.selectionSet) {
            const line = update.state.doc.lineAt(update.state.selection.main.head).number;
            onCursorLine?.(line);
          }
        }),
      );
    }
    return exts;
  }

  const view = new EditorView({
    state: EditorState.create({ doc, extensions: buildExtensions(fileKey) }),
    parent,
  });

  let flashTimer;

  function applyThemeToActiveState() {
    view.dispatch({
      effects: [
        themeCompartment.reconfigure(makeEditorTheme(isDark)),
        syntaxCompartment.reconfigure([
          syntaxHighlighting(makeHighlightStyle(isDark)),
          syntaxHighlighting(defaultHighlightStyle, { fallback: true }),
        ]),
        refreshSwatchesEffect.of(null),
      ],
    });
  }

  return {
    view,
    getCurrentFileKey() {
      return currentFileKey;
    },
    getValue() {
      return view.state.doc.toString();
    },
    format(formatSource) {
      const changed = formatMirvmSource(view, formatSource);
      view.focus();
      return changed;
    },
    setValue(nextDoc) {
      if (view.state.doc.toString() === nextDoc) return;
      suppressChange = true;
      try {
        view.dispatch({
          changes: { from: 0, to: view.state.doc.length, insert: nextDoc },
        });
      } finally {
        suppressChange = false;
      }
    },
    switchFile(nextKey, nextDoc, opts = {}) {
      const reset = Boolean(opts.reset);
      if (!reset && currentFileKey) {
        fileStates.set(currentFileKey, {
          state: view.state,
          scrollTop: view.scrollDOM.scrollTop,
          scrollLeft: view.scrollDOM.scrollLeft,
        });
      }
      currentFileKey = nextKey;
      const cached = !reset ? fileStates.get(nextKey) : null;
      if (cached && cached.state.doc.toString() === nextDoc) {
        view.setState(cached.state);
        applyThemeToActiveState();
        const savedTop = cached.scrollTop;
        const savedLeft = cached.scrollLeft;
        requestAnimationFrame(() => {
          view.scrollDOM.scrollTop = savedTop;
          view.scrollDOM.scrollLeft = savedLeft;
        });
      } else {
        view.setState(EditorState.create({ doc: nextDoc, extensions: buildExtensions(nextKey) }));
        view.scrollDOM.scrollTop = 0;
        view.scrollDOM.scrollLeft = 0;
      }
      const line = view.state.doc.lineAt(view.state.selection.main.head).number;
      onCursorLine?.(line);
    },
    resetFiles(nextKey, nextDoc) {
      fileStates.clear();
      currentFileKey = nextKey;
      view.setState(EditorState.create({ doc: nextDoc, extensions: buildExtensions(nextKey) }));
      view.scrollDOM.scrollTop = 0;
      view.scrollDOM.scrollLeft = 0;
      onCursorLine?.(1);
    },
    replaceRange(from, to, insert) {
      view.dispatch({ changes: { from, to, insert } });
    },
    refreshSwatches() {
      view.dispatch({ effects: refreshSwatchesEffect.of(null) });
    },
    setDark(nextDark) {
      isDark = Boolean(nextDark);
      applyThemeToActiveState();
    },
    setDiagnostics(items) {
      if (readOnly) return;
      const docObj = view.state.doc;
      const cmDiags = (items || []).map(d => {
        const lineNum = Math.max(1, Math.min(docObj.lines, Number(d.line) || 1));
        const lineInfo = docObj.line(lineNum);
        const colOffset = editorOffset(lineInfo.text, d.col);
        const from = lineInfo.from + colOffset;
        let to;
        if (d.end_line && d.end_col) {
          const end = docObj.line(Math.min(docObj.lines, d.end_line));
          to = end.from + editorOffset(end.text, d.end_col);
        } else {
          const rest = lineInfo.text.slice(colOffset);
          const token = rest.match(/^[A-Za-z0-9_]+|^\S+/)?.[0];
          to = Math.min(lineInfo.to, from + Math.max(1, token?.length || rest.length));
        }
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
      const pos = line.from + editorOffset(line.text, col);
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
    requestMeasure() {
      view.requestMeasure();
    },
    destroy() {
      clearTimeout(flashTimer);
      view.destroy();
    },
  };
}

const NON_WIDGET_PASCAL_RE = /^(?:Some|None|Ok|Err|Self|Color|ColorToken|Fixed|Dimension|Padding|AlignItems|JustifyContent|FlexDirection|FontToken|Theme|Transition|Presence|PageTransition|PhysicalKey|CompositeMode|Transform3D)$/;
const ANY_PASCAL_WIDGET_RE = /\b([A-Z][A-Za-z0-9_]*)\s*(?=[({])/g;

/**
 * Find the 1-based line number of ANY inspected widget/entity in source code —
 * zero hardcoded widget-name whitelist: works for `id`, static `Text`,
 * any builtin or runtime custom `kind`, and attached component names!
 */
export function findSourceLineForWidget(source, node, allNodes = []) {
  if (!source || !node) return null;
  const lines = source.split('\n');

  // 1. Exact `id: "..."` match
  if (node.id) {
    const escaped = node.id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`\\bid\\s*:\\s*"${escaped}"`);
    const idx = lines.findIndex(l => re.test(l));
    if (idx >= 0) return idx + 1;
  }

  // 2. Exact static string literal match (e.g. "LIVE MIRVM COUNTER", "-1", "+5")
  if (node.text && node.text.length >= 1) {
    const idx = lines.findIndex(l => l.includes(`"${node.text}"`));
    if (idx >= 0) return idx + 1;
  }

  // 3. If a container/Button wraps a child Text with a static literal (e.g. Button(..., "+5")), locate its block
  if (node.entity != null && allNodes.length) {
    const childTexts = allNodes.filter(n => n.parent === node.entity && n.text);
    for (const ct of childTexts) {
      const idx = lines.findIndex(l => l.includes(`"${ct.text}"`));
      if (idx >= 0) {
        for (let up = idx; up >= Math.max(0, idx - 12); up--) {
          if (/\bButton\s*\(/.test(lines[up])) return up + 1;
        }
        return idx + 1;
      }
    }
  }

  // 4. Generic PascalCase DSL declaration match by `kind` (works for ANY builtin or custom widget/view)
  const sourceWidgets = [];
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*(?:pub\s+)?(?:struct|enum|impl|trait|fn)\b/.test(line)) continue;
    ANY_PASCAL_WIDGET_RE.lastIndex = 0;
    let m;
    while ((m = ANY_PASCAL_WIDGET_RE.exec(line)) !== null) {
      const name = m[1];
      if (NON_WIDGET_PASCAL_RE.test(name)) continue;
      // Ignore `Type::Variant(...)` or `on Tap {`
      if (m.index >= 2 && line.slice(m.index - 2, m.index) === '::') continue;
      if (/\bon\s+$/.test(line.slice(0, m.index))) continue;
      sourceWidgets.push({ kind: name, line: i + 1 });
    }
  }

  if (node.kind && sourceWidgets.length) {
    const sameKindSource = sourceWidgets.filter(w => w.kind === node.kind);
    if (sameKindSource.length) {
      const liveSameKind = allNodes.filter(n => n.kind === node.kind && (n.depth ?? 2) >= 2);
      const liveIdx = liveSameKind.findIndex(n => n.entity === node.entity);
      if (liveIdx >= 0) {
        return sameKindSource[Math.min(liveIdx, sameKindSource.length - 1)].line;
      }
      return sameKindSource[0].line;
    }
  }

  // 4b. Match any non-internal component name attached to the entity (e.g. `BackgroundBlur`, `DropShadow`, `Pulse`)
  if (Array.isArray(node.components) && node.components.length) {
    for (const comp of node.components) {
      if (comp.internal || comp.name === 'Style') continue;
      const escaped = comp.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      const re = new RegExp(`\\b${escaped}\\b`);
      const idx = lines.findIndex((l, li) => re.test(l) && !/^\s*(?:use|pub\s+struct|struct)\b/.test(l) && li >= 0);
      if (idx >= 0) return idx + 1;
    }
  }

  // 5. Fallback: walk up to nearest parent with a resolvable source line
  if (node.parent && allNodes.length) {
    const parent = allNodes.find(n => n.entity === node.parent);
    if (parent && parent !== node) {
      return findSourceLineForWidget(source, parent, allNodes);
    }
  }

  return null;
}

/**
 * Cross-file version of `findSourceLineForWidget`: searches `preferredFile`
 * first (for exact id / literal hits), then every `.rs` file in `files`.
 * Returns `{ file, line }` or `null`.
 */
export function findSourceLocationForWidget(files, node, allNodes = [], preferredFile = 'lib.rs') {
  if (!files || !node) return null;
  const rsNames = Object.keys(files).filter(k => k.endsWith('.rs'));
  const ordered = [
    ...(rsNames.includes(preferredFile) ? [preferredFile] : []),
    ...rsNames.filter(k => k !== preferredFile),
  ];
  // Pass 1: exact `id: "..."` match across all files so shared components jump to their defining file!
  if (node.id) {
    const escaped = node.id.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`\\bid\\s*:\\s*"${escaped}"`);
    for (const file of ordered) {
      const idx = (files[file] || '').split('\n').findIndex(l => re.test(l));
      if (idx >= 0) return { file, line: idx + 1 };
    }
  }
  // Pass 2: exact static string literal match across all files
  if (node.text && node.text.length >= 1) {
    for (const file of ordered) {
      const idx = (files[file] || '').split('\n').findIndex(l => l.includes(`"${node.text}"`));
      if (idx >= 0) return { file, line: idx + 1 };
    }
  }
  // Pass 3: full heuristic search in each file
  for (const file of ordered) {
    const line = findSourceLineForWidget(files[file], node, allNodes);
    if (line) return { file, line };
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
    if (parsed && (typeof parsed.code === 'string' || (parsed.files && typeof parsed.files === 'object'))) {
      return parsed;
    }
  } catch {
    return null;
  }
  return null;
}

/**
 * Scan source code for every `ColorToken::Name` and `ColorToken::custom("name")`
 * referenced in `module.rs`, returning usage counts and 1-based line numbers.
 */
export function scanSourceColorTokens(source) {
  if (!source) return [];
  const byKey = new Map();
  const lines = source.split('\n');
  const customRe = /\bColorToken::custom\(\s*"([^"]+)"\s*\)/g;
  const builtinRe = /\bColorToken::([A-Z][A-Za-z0-9_]*)\b/g;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    customRe.lastIndex = 0;
    let m;
    while ((m = customRe.exec(line)) !== null) {
      const name = m[1];
      const key = `custom:${name}`;
      const rec = byKey.get(key) || { name, custom: true, count: 0, lines: [] };
      rec.count += 1;
      if (!rec.lines.includes(i + 1)) rec.lines.push(i + 1);
      byKey.set(key, rec);
    }
    builtinRe.lastIndex = 0;
    while ((m = builtinRe.exec(line)) !== null) {
      const name = m[1];
      const key = `builtin:${name}`;
      const rec = byKey.get(key) || { name, custom: false, count: 0, lines: [] };
      rec.count += 1;
      if (!rec.lines.includes(i + 1)) rec.lines.push(i + 1);
      byKey.set(key, rec);
    }
  }
  return [...byKey.values()].sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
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
