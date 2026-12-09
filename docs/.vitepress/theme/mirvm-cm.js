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
    template: '#[preview(name = "${1:Default}", size = (${2:340}, ${3:220}), theme = "${4:dark}")]\npub fn ${5:preview_card}() -> Entity {\n    ui! {\n        Column (padding: 16, gap: 8) {\n            ${6}\n        }\n    }\n}${}',
    kind: 'attr',
    detail: 'Preview entry point snippet',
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

    // 2. Member dot completions (`state.rpm()`, `state.add(...)`)
    const dotMatch = before.match(/([A-Za-z_]\w*)\.([A-Za-z0-9_]*)$/);
    if (dotMatch) {
      const base = getMirvmCompletions(doc, pos, true);
      if (!base?.items?.length) return null;
      for (let i = 0; i < base.items.length; i++) {
        const item = base.items[i];
        options.push({
          label: item.label,
          type: mapCompletionType(item.kind),
          detail: item.detail,
          boost: 40 - i,
          apply: makeSnippetApply(item.insert || item.label),
        });
      }
      return { from: base.from, to: pos, options };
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

    // 4a. Interactive multi-stop snippets first (only in `'block'` context, NEVER inside widget prop lists!)
    if (uiCtx === 'block') {
      for (const snip of INTERACTIVE_SNIPPETS) {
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

    // 4b. Curated `mirvm-editor` contextual completions (filtered by UI context)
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
        const ctxBoost = (uiCtx === 'props' && item.kind === 'prop') ? 75 - i : 45 - i;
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
    }

    if (!options.length) return null;
    // Omit `validFor` so every keystroke re-ranks snippets cleanly without stale 1-char caches.
    return { from, to: pos, options };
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
  getLivePalette,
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
    const live = getLivePalette?.();
    if (live?.tokens?.length) {
      return new Map(live.tokens.map(t => [t.name, t.hex]));
    }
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
    Prec.highest(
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
    refreshSwatches() {
      view.dispatch({ effects: refreshSwatchesEffect.of(null) });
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

const WIDGET_DECL_RE = /\b(Column|Row|Stack|Button|Text|View|Image|Icon|Canvas|TabBar|PageView|ProgressBar|Slider|Switch|Checkbox|Scroll|Spacer)\s*\(/g;

/**
 * Find the 1-based line number of ANY inspected widget in source code —
 * works for widgets WITH `id`, static `Text`, AND widgets WITHOUT `id`
 * (via child text matching and structural DFS widget-kind occurrence indexing).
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
        // Walk upward a few lines to land on the enclosing `Button (` declaration if present
        for (let up = idx; up >= Math.max(0, idx - 12); up--) {
          if (/\bButton\s*\(/.test(lines[up])) return up + 1;
        }
        return idx + 1;
      }
    }
  }

  // 4. Structural source widget occurrence match by `kind` (works for id-less Row/Column/Text/Button/Canvas/etc.)
  const sourceWidgets = [];
  for (let i = 0; i < lines.length; i++) {
    WIDGET_DECL_RE.lastIndex = 0;
    let m;
    while ((m = WIDGET_DECL_RE.exec(lines[i])) !== null) {
      sourceWidgets.push({ kind: m[1], line: i + 1 });
    }
  }

  if (node.kind && sourceWidgets.length) {
    const sameKindSource = sourceWidgets.filter(w => w.kind === node.kind);
    if (sameKindSource.length) {
      // Skip the outer stage_shell root wrapper (depth <= 1) when counting occurrences
      const liveSameKind = allNodes.filter(n => n.kind === node.kind && (n.depth ?? 2) >= 2);
      const liveIdx = liveSameKind.findIndex(n => n.entity === node.entity);
      if (liveIdx >= 0) {
        return sameKindSource[Math.min(liveIdx, sameKindSource.length - 1)].line;
      }
      return sameKindSource[0].line;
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
 * Extract local `enum Name { A, B, C }` definitions from Rust source
 * so the Live State Inspector can render named enum variant pills instead of `#0/#1`.
 */
export function extractLocalEnums(source) {
  const enums = new Map();
  if (!source) return enums;
  const re = /\benum\s+([A-Za-z_]\w*)\s*\{([^}]*)\}/g;
  let m;
  while ((m = re.exec(source)) !== null) {
    const variants = [...m[2].matchAll(/\b([A-Z][A-Za-z0-9_]*)\b/g)].map(v => v[1]);
    if (variants.length) {
      enums.set(m[1], [...new Set(variants)]);
    }
  }
  return enums;
}

/**
 * Map a model struct's field names to their declared Rust type names (`fieldName -> TypeName`)
 * so the State Drawer knows which local enum belongs to which `#0/#1` field.
 */
export function extractModelFieldTypes(source) {
  const map = new Map();
  if (!source) return map;
  const structRe = /#\[model[^\]]*\]\s*(?:pub\s+)?struct\s+([A-Za-z_]\w*)\s*\{([^}]*)\}/g;
  let m;
  while ((m = structRe.exec(source)) !== null) {
    const structName = m[1];
    const body = m[2];
    const fieldRe = /(?:pub\s+)?([a-z_]\w*)\s*:\s*([A-Za-z_][A-Za-z0-9_]*)/g;
    let fm;
    while ((fm = fieldRe.exec(body)) !== null) {
      map.set(`${structName}.${fm[1]}`, fm[2]);
    }
  }
  return map;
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
