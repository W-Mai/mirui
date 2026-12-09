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
  findSourceLineForWidget,
} from '../.vitepress/theme/mirvm-cm.js';
import { EditorState } from '@codemirror/state';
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

test('findSourceLineForWidget locates widget ids and text literals for X-Ray jump', () => {
  const src = [
    'ui! {',
    '    Column (id: "hud") {',
    '        Text ("Hello")',
    '    }',
    '}',
  ].join('\n');
  expect(findSourceLineForWidget(src, { id: 'hud', text: null })).toBe(2);
  expect(findSourceLineForWidget(src, { id: '', text: 'Hello' })).toBe(3);
  expect(findSourceLineForWidget(src, { id: 'missing', text: null })).toBeNull();
});

test('computeLineDiff reports added and removed lines', () => {
  const diff = computeLineDiff('a\nb\nc', 'a\nb2\nc\nd');
  expect(diff).toEqual([
    { kind: 'del', line: 2, text: 'b' },
    { kind: 'add', line: 2, text: 'b2' },
    { kind: 'add', line: 4, text: 'd' },
  ]);
});

test('buildMirvmCompletionSource preserves Button snippet even on exact lowercase "button" and applies 4-space indent', () => {
  const fakeCatalog = {
    widgets: [{ name: 'Button', props: ['frame', 'border_radius'] }, { name: 'Badge', props: [] }],
    common_props: ['gap', 'padding'],
    enums: { ColorToken: ['Primary', 'Surface'] },
    color_tokens: [{ name: 'Primary', dark: '#6f82ff', light: '#3452ff' }],
  };
  const source = buildMirvmCompletionSource(() => fakeCatalog, () => true);

  const doc = '        Column (gap: 8) {\n            button\n        }';
  const pos = doc.indexOf('button') + 'button'.length;
  const state = EditorState.create({ doc });
  const ctx = new CompletionContext(state, pos, false);
  const result = source(ctx);

  expect(result).not.toBeNull();
  const buttonOpt = result.options.find(o => o.label === 'Button');
  expect(buttonOpt).toBeDefined();
  expect(buttonOpt.boost).toBeGreaterThan(10);
  expect(typeof buttonOpt.apply).toBe('function');

  // Simulate CodeMirror view.dispatch to verify applied text + caret position
  let dispatched = null;
  const fakeView = {
    state,
    dispatch(tr) {
      dispatched = tr;
    },
  };
  buttonOpt.apply(fakeView, buttonOpt, result.from, result.to);
  expect(dispatched).not.toBeNull();
  const nextState = state.update(dispatched).state;
  expect(nextState.doc.toString()).toBe(
    '        Column (gap: 8) {\n'
      + '            Button (frame: (96, 30), border_radius: 8, "Click") on Tap {\n'
      + '                \n'
      + '            }\n'
      + '        }',
  );
  const caret = nextState.selection.main.head;
  expect(nextState.doc.toString().slice(caret, caret + 14)).toBe('\n            }');

  // Attribute completion `#[pre` surfaces `#[preview]` snippet
  const attrDoc = '#[pre';
  const attrState = EditorState.create({ doc: attrDoc });
  const attrResult = source(new CompletionContext(attrState, attrDoc.length, false));
  expect(attrResult?.options[0]?.label).toBe('#[preview]');
  expect(typeof attrResult?.options[0]?.apply).toBe('function');
});
