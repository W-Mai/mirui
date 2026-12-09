import { expect, test } from 'bun:test';
import {
  applyMirvmClosingBracket,
  applyMirvmCompletion,
  applyMirvmNewline,
  getMirvmCompletions,
  highlightMirvmCode,
} from '../.vitepress/theme/mirvm-editor.js';
import {
  buildMirvmCompletionSource,
  computeLineDiff,
  decodeShareHash,
  detectCursorUiContext,
  encodeShareHash,
  extractLocalEnums,
  extractModelFieldTypes,
  findSourceLineForWidget,
  scanSourceColorTokens,
} from '../.vitepress/theme/mirvm-cm.js';
import {
  formatRustColor,
  hslToRgb,
  hsvToRgb,
  oklchToRgb,
  parseAnyColor,
  rgbToHex,
  rgbToHsl,
  rgbToHsv,
  rgbToOklch,
} from '../.vitepress/theme/mirvm-color.js';
import { EditorState } from '@codemirror/state';
import { indentUnit } from '@codemirror/language';
import { CompletionContext } from '@codemirror/autocomplete';

test('highlightMirvmCode highlights Rust and mirui DSL tokens safely', () => {
  const html = highlightMirvmCode('#[model(export)]\npub fn panel() { ui! { Text(${ state.rpm() }) } } // note');
  expect(html).toContain('<span class="tok-attr">#[model(export)]</span>');
  expect(html).toContain('<span class="tok-kw">pub</span>');
  expect(html).toContain('<span class="tok-mac">ui!</span>');
  expect(html).toContain('<span class="tok-type">Text</span>');
  expect(html).toContain('<span class="tok-mac">${</span>');
  expect(html).toContain('<span class="tok-com">// note</span>');
});

test('getMirvmCompletions suggests ColorToken members, local enums, and model getters', () => {
  const sample = `
pub enum DriveMode { Eco, Sport, Boost }
#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
}
#[model]
impl Telemetry {
    pub fn rev(&mut self, delta: i32) {}
}
fn panel() {
    let a = ColorToken::Pr;
    let b = DriveMode::;
    let c = state.r;
}
`;

  const colorPos = sample.indexOf('ColorToken::Pr') + 'ColorToken::Pr'.length;
  const colorRes = getMirvmCompletions(sample, colorPos);
  expect(colorRes?.items.map(i => i.label)).toContain('Primary');

  const enumPos = sample.indexOf('DriveMode::') + 'DriveMode::'.length;
  const enumRes = getMirvmCompletions(sample, enumPos);
  expect(enumRes?.items.map(i => i.label)).toEqual(['Eco', 'Sport', 'Boost']);

  const memberPos = sample.indexOf('state.r') + 'state.r'.length;
  const memberRes = getMirvmCompletions(sample, memberPos);
  const memberLabels = memberRes?.items.map(i => i.label) ?? [];
  expect(memberLabels).toContain('rpm()');
  expect(memberLabels).toContain('rev(...)');
});

test('applyMirvmCompletion indents multi-line snippets to current line and positions caret', () => {
  const src = '        Column (gap: 8) {\n            But\n        }';
  const cursor = src.indexOf('But') + 3;
  const comp = getMirvmCompletions(src, cursor);
  const button = comp?.items.find(i => i.label === 'Button');
  expect(button).toBeDefined();

  const res = applyMirvmCompletion(src, comp.from, comp.to, button.insert);
  expect(res.value).toBe(
    '        Column (gap: 8) {\n'
      + '            Button (frame: (96, 30), border_radius: 8, "Click") on Tap {\n'
      + '                \n'
      + '            }\n'
      + '        }',
  );
  // Caret lands on the 16-space indented inner line before `\n            }`.
  expect(res.value.slice(res.caret, res.caret + 14)).toBe('\n            }');

  // `walk` inside nested indent aligns closing `}` to the same column.
  const walkSrc = '            wa';
  const walkComp = getMirvmCompletions(walkSrc, walkSrc.length);
  const walk = walkComp?.items.find(i => i.label === 'walk');
  expect(walk).toBeDefined();
  const walkRes = applyMirvmCompletion(walkSrc, walkComp.from, walkComp.to, walk.insert);
  expect(walkRes.value).toBe('            walk 0..8 with idx {\n                \n            }');
  expect(walkRes.value.slice(walkRes.caret)).toBe('\n            }');

  // `Text` places caret inside empty string literal `""`.
  const textSrc = '            Te';
  const textComp = getMirvmCompletions(textSrc, textSrc.length);
  const textItem = textComp?.items.find(i => i.label === 'Text');
  expect(textItem).toBeDefined();
  const textRes = applyMirvmCompletion(textSrc, textComp.from, textComp.to, textItem.insert);
  expect(textRes.value.slice(textRes.caret - 1, textRes.caret + 2)).toBe('"")');
});

test('applyMirvmNewline and applyMirvmClosingBracket align closing delimiters', () => {
  const openBrace = '        Column () {}';
  const idx = openBrace.indexOf('{}') + 1;
  const split = applyMirvmNewline(openBrace, idx, idx);
  expect(split.value).toBe('        Column () {\n            \n        }');
  expect(split.value.slice(split.caret)).toBe('\n        }');

  const openParen = '        Text ()';
  const pIdx = openParen.indexOf('()') + 1;
  const splitParen = applyMirvmNewline(openParen, pIdx, pIdx);
  expect(splitParen.value).toBe('        Text (\n            \n        )');

  const dedentSrc = '        Column () {\n            ';
  const dedented = applyMirvmClosingBracket(dedentSrc, dedentSrc.length, dedentSrc.length, '}');
  expect(dedented?.value).toBe('        Column () {\n        }');
  expect(dedented?.caret).toBe(dedented?.value.length);
});

test('share hash round-trips preset and code safely', () => {
  const payload = { preset: 'counter', code: '#[preview(name = "A")]\npub fn p() {}' };
  const hash = encodeShareHash(payload);
  expect(hash.startsWith('vm=')).toBe(true);
  expect(decodeShareHash(`#${hash}`)).toEqual(payload);
  expect(decodeShareHash('#invalid')).toBeNull();
});

test('findSourceLineForWidget locates widgets with id AND without id for 2D/3D inspect jump', () => {
  const src = [
    'ui! {',
    '    Column (id: "hud") {',
    '        Text ("Hello")',
    '        Row (gap: 8) {',
    '            Button (height: 30, "Boost") on Tap {}',
    '            Text (${ state.rpm() })',
    '        }',
    '    }',
    '}',
  ].join('\n');
  const nodes = [
    { entity: 1, parent: 0, depth: 1, id: '', kind: 'Column', text: null },
    { entity: 2, parent: 1, depth: 2, id: 'hud', kind: 'Column', text: null },
    { entity: 3, parent: 2, depth: 3, id: '', kind: 'Text', text: 'Hello' },
    { entity: 4, parent: 2, depth: 3, id: '', kind: 'Row', text: null },
    { entity: 5, parent: 4, depth: 4, id: '', kind: 'Button', text: null },
    { entity: 6, parent: 5, depth: 5, id: '', kind: 'Text', text: 'Boost' },
    { entity: 7, parent: 4, depth: 4, id: '', kind: 'Text', text: '4800' },
  ];
  expect(findSourceLineForWidget(src, nodes[1], nodes)).toBe(2); // with id
  expect(findSourceLineForWidget(src, nodes[2], nodes)).toBe(3); // static Text without id
  expect(findSourceLineForWidget(src, nodes[3], nodes)).toBe(4); // id-less Row
  expect(findSourceLineForWidget(src, nodes[4], nodes)).toBe(5); // id-less Button via child Text
  expect(findSourceLineForWidget(src, nodes[6], nodes)).toBe(6); // dynamic Text without id!
});

test('extractLocalEnums and extractModelFieldTypes resolve named enum pills for State drawer', () => {
  const src = `
pub enum DriveMode { Eco, Sport, Boost }
#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub mode: DriveMode,
}
`;
  expect(extractLocalEnums(src).get('DriveMode')).toEqual(['Eco', 'Sport', 'Boost']);
  expect(extractModelFieldTypes(src).get('Telemetry.mode')).toBe('DriveMode');
});

test('computeLineDiff reports added and removed lines', () => {
  const diff = computeLineDiff('a\nb\nc', 'a\nb2\nc\nd');
  expect(diff).toEqual([
    { kind: 'del', line: 2, text: 'b' },
    { kind: 'add', line: 2, text: 'b2' },
    { kind: 'add', line: 4, text: 'd' },
  ]);
});

test('buildMirvmCompletionSource serves interactive 4-space Button snippet from 1st char through exact "button"', () => {
  const fakeCatalog = {
    widgets: [{ name: 'Button', props: ['frame', 'border_radius'] }, { name: 'Badge', props: [] }],
    common_props: ['gap', 'padding'],
    enums: { ColorToken: ['Primary', 'Surface'] },
    color_tokens: [{ name: 'Primary', dark: '#6f82ff', light: '#3452ff' }],
  };
  const source = buildMirvmCompletionSource(() => fakeCatalog, () => true);

  // Verify keystroke-by-keystroke ("b", "bu", "button") never falls back to bare catalog `Button ()`
  for (const typed of ['b', 'bu', 'button']) {
    const doc = `        Column (gap: 8) {\n            ${typed}\n        }`;
    const pos = doc.indexOf(typed) + typed.length;
    const state = EditorState.create({ doc, extensions: [indentUnit.of('    ')] });
    const ctx = new CompletionContext(state, pos, false);
    const result = source(ctx);

    expect(result).not.toBeNull();
    expect(result.validFor).toBeUndefined();
    const buttonOpt = result.options.find(o => o.label === 'Button');
    expect(buttonOpt).toBeDefined();
    expect(buttonOpt.boost).toBeGreaterThan(80);
    expect(typeof buttonOpt.apply).toBe('function');

    let nextState = state;
    const fakeView = {
      get state() { return nextState; },
      dispatch(tr) { nextState = nextState.update(tr).state; },
    };
    buttonOpt.apply(fakeView, buttonOpt, result.from, result.to);
    expect(nextState.doc.toString()).toBe(
      '        Column (gap: 8) {\n'
        + '            Button (frame: (96, 32), border_radius: 8, "Click") on Tap {\n'
        + '                \n'
        + '            }\n'
        + '        }',
    );
    const sel = nextState.selection.main;
    expect(nextState.doc.sliceString(sel.from, sel.to)).toBe('Click');
  }

  // Attribute completion `#[pre` surfaces `#[preview]` snippet
  const attrDoc = '#[pre';
  const attrState = EditorState.create({ doc: attrDoc, extensions: [indentUnit.of('    ')] });
  const attrResult = source(new CompletionContext(attrState, attrDoc.length, false));
  expect(attrResult?.options[0]?.label).toBe('#[preview]');
  expect(typeof attrResult?.options[0]?.apply).toBe('function');
});

test('completions are context-aware: never suggest text_color inside child blocks, boost props inside (...)', () => {
  const fakeCatalog = {
    widgets: [{ name: 'Text', props: ['text_color', 'font_size'] }],
    common_props: ['text_color', 'bg_color', 'gap'],
    enums: { ColorToken: ['Primary', 'OnSurface'] },
    color_tokens: [],
  };
  const source = buildMirvmCompletionSource(() => fakeCatalog, () => true);

  // 1. Inside child block `{ ... }`: typing `text` MUST NOT offer `text_color`!
  const blockDoc = 'Column (gap: 8) {\n    Text (font_size: 30, "A")\n    text\n}';
  const blockPos = blockDoc.indexOf('\n    text') + '\n    text'.length;
  expect(detectCursorUiContext(blockDoc, blockPos)).toBe('block');
  const blockRes = source(new CompletionContext(EditorState.create({ doc: blockDoc }), blockPos, false));
  const blockLabels = blockRes?.options.map(o => o.label) ?? [];
  expect(blockLabels).toContain('Text');
  expect(blockLabels).not.toContain('text_color');

  // 2. Inside widget props `Text (font_size: 30, text|)`: MUST offer `text_color`, NOT `Text` widget!
  const propDoc = 'Column (gap: 8) {\n    Text (font_size: 30, text)\n}';
  const propPos = propDoc.indexOf(', text') + ', text'.length;
  expect(detectCursorUiContext(propDoc, propPos)).toBe('props');
  const propRes = source(new CompletionContext(EditorState.create({ doc: propDoc }), propPos, false));
  const propLabels = propRes?.options.map(o => o.label) ?? [];
  expect(propLabels).toContain('text_color');
  expect(propLabels).not.toContain('Text');

  // 3. Inside prop value `Text (text_color: Col|)`: MUST offer `ColorToken`, NOT `Column` widget!
  const valDoc = 'Column (gap: 8) {\n    Text (text_color: Col)\n}';
  const valPos = valDoc.indexOf(': Col') + ': Col'.length;
  expect(detectCursorUiContext(valDoc, valPos)).toBe('value');
  const valRes = source(new CompletionContext(EditorState.create({ doc: valDoc }), valPos, false));
  const valLabels = valRes?.options.map(o => o.label) ?? [];
  expect(valLabels).toContain('ColorToken');
  expect(valLabels).not.toContain('Column');
});

test('mirvm-color parses HEX/RGB/HSL/HSV/OKLCH/Rust formats and round-trips accurately', () => {
  expect(parseAnyColor('#3452ff')).toEqual({ r: 52, g: 82, b: 255, a: 255 });
  expect(parseAnyColor('#f0a')).toEqual({ r: 255, g: 0, b: 170, a: 255 });
  expect(parseAnyColor('rgb(52, 82, 255)')).toEqual({ r: 52, g: 82, b: 255, a: 255 });
  expect(parseAnyColor('Color::rgba(52, 82, 255, 128)')).toEqual({ r: 52, g: 82, b: 255, a: 128 });
  expect(formatRustColor({ r: 52, g: 82, b: 255, a: 255 })).toBe('Color::rgb(52, 82, 255)');
  expect(formatRustColor({ r: 52, g: 82, b: 255, a: 128 })).toBe('Color::rgba(52, 82, 255, 128)');

  // HSL, HSV, OKLCH round-trip within ±2 channel tolerance
  const base = { r: 64, g: 142, b: 230, a: 255 };
  for (const rt of [
    hslToRgb(rgbToHsl(base)),
    hsvToRgb(rgbToHsv(base)),
    oklchToRgb(rgbToOklch(base)),
  ]) {
    expect(Math.abs(rt.r - base.r)).toBeLessThanOrEqual(2);
    expect(Math.abs(rt.g - base.g)).toBeLessThanOrEqual(2);
    expect(Math.abs(rt.b - base.b)).toBeLessThanOrEqual(2);
  }
  expect(rgbToHex({ r: 52, g: 82, b: 255, a: 255 })).toBe('#3452ff');
  expect(parseAnyColor('oklch(0.62 0.19 255)')).not.toBeNull();
  expect(parseAnyColor('hsl(231, 100%, 60%)')).not.toBeNull();
  expect(parseAnyColor('hsv(231, 80%, 100%)')).not.toBeNull();
});

test('scanSourceColorTokens discovers builtin and custom ColorTokens with usage counts', () => {
  const src = `
    bg_color: ColorToken::Surface,
    text_color: ColorToken::Primary,
    normal_color: ColorToken::Primary,
    border: (ColorToken::custom("accent_glow"), 1),
  `;
  const scanned = scanSourceColorTokens(src);
  expect(scanned.map(t => [t.name, t.count, t.custom])).toEqual([
    ['Primary', 2, false],
    ['accent_glow', 1, true],
    ['Surface', 1, false],
  ]);
});
