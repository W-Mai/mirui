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
  encodeShareHash,
  extractLocalEnums,
  extractModelFieldTypes,
  findSourceLineForWidget,
} from '../.vitepress/theme/mirvm-cm.js';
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
