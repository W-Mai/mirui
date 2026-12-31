import { expect, test } from 'bun:test';
import { history, redo, undo } from '@codemirror/commands';
import {
  analyzeMirvmScope,
  applyMirvmClosingBracket,
  applyMirvmCompletion,
  applyMirvmNewline,
  getMirvmCompletions,
  highlightMirvmCode,
} from '../.vitepress/theme/mirvm-editor.js';
import {
  buildMirvmCompletionSource,
  collectDslHighlightTokens,
  computeLineDiff,
  decodeShareHash,
  detectCursorUiContext,
  encodeShareHash,
  findSourceLineForWidget,
  formatMirvmSource,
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
import {
  STUDIO_STARTERS,
  clearPresetDraft,
  createStudioProject,
  deleteStudioProject,
  duplicateStudioProject,
  loadLastStudioSession,
  loadPresetDrafts,
  loadStudioPrefs,
  loadStudioProjects,
  saveLastStudioSession,
  savePresetDraft,
  saveStudioPrefs,
  setStudioLang,
  studioLang,
  updateStudioProject,
} from '../.vitepress/theme/mirvm-studio.js';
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

test('collectDslHighlightTokens highlights widgets, props, keywords, events, and reactive braces inside ui! and style!', () => {
  const src = `
const CARD: StylePreset = style! {
    padding: 12,
    bg_color: ColorToken::Surface,
};
pub fn view(state: model!(Counter)) -> Entity {
    ui! {
        Column (gap: 8) {
            walk 0..4 with idx {
                Button ("Go") on Tap {
                    if idx > 0 { state.inc(); } else { let x = 1; }
                }
            }
            Text (text_color: ColorToken::Primary, "\${state.count()}")
            Text (\${ state.count() }) // live
        }
    }
}
`;
  const tokens = collectDslHighlightTokens(src).map(tok => ({
    text: src.slice(tok.from, tok.to),
    cls: tok.cls,
  }));
  const has = (text, cls) => tokens.some(t => t.text === text && t.cls === cls);
  expect(has('padding', 'cm-dsl-prop')).toBe(true);
  expect(has('bg_color', 'cm-dsl-prop')).toBe(true);
  expect(has('ColorToken', 'cm-dsl-type')).toBe(true);
  expect(has('Surface', 'cm-dsl-enum')).toBe(true);
  expect(has('Column', 'cm-dsl-widget')).toBe(true);
  expect(has('Button', 'cm-dsl-widget')).toBe(true);
  expect(has('walk', 'cm-dsl-dsl-kw')).toBe(true);
  expect(has('with', 'cm-dsl-dsl-kw')).toBe(true);
  expect(has('on', 'cm-dsl-dsl-kw')).toBe(true);
  expect(has('Tap', 'cm-dsl-event')).toBe(true);
  expect(has('if', 'cm-dsl-kw')).toBe(true);
  expect(has('else', 'cm-dsl-kw')).toBe(true);
  expect(has('let', 'cm-dsl-kw')).toBe(true);
  expect(has('${', 'cm-dsl-reactive')).toBe(true);
  expect(has('0', 'cm-dsl-number')).toBe(true);
  expect(has('4', 'cm-dsl-number')).toBe(true);
  expect(has('// live', 'cm-dsl-comment')).toBe(true);
  // Must stay strictly sorted and non-overlapping for CodeMirror RangeSetBuilder
  const raw = collectDslHighlightTokens(src);
  for (let i = 1; i < raw.length; i++) {
    expect(raw[i].from).toBeGreaterThanOrEqual(raw[i - 1].to);
  }
});

test('keyword, local variable, and type-aware nested model / self / event completions resolve accurately', () => {
  const src = `
#[model]
pub struct Launcher {
    #[observe]
    pub volume: i32,
}
#[model]
impl Launcher {
    pub fn set_volume(&mut self, v: i32) {}
}

#[model(export)]
pub struct Telemetry {
    #[observe]
    pub rpm: i32,
    pub launcher: model!(owned Launcher),
}
#[model]
impl Telemetry {
    pub fn rev_up(&mut self) {
        let step = 200;
        self.
    }
}

#[preview(name = "HUD", size = (320, 200))]
pub fn hud(state: model!(Telemetry)) -> Entity {
    let audio = state.launcher();
    ui! {
        Column (gap: 8) {
            walk 0..4 with slot_idx {
                Button ("Key") on Key {
                    if event.p
                    el
                    let a = state.;
                    let b = state.launcher().;
                    let c = audio.;
                    let d = slot_i;
                }
            }
            let outside = slot_i;
        }
    }
}
`;
  const source = buildMirvmCompletionSource(() => null, () => true);

  // 1. `if` / `else` keyword completion works!
  const elPos = src.indexOf('\n                    el\n') + '\n                    el'.length;
  const elRes = source(new CompletionContext(EditorState.create({ doc: src }), elPos, false));
  expect(elRes?.options.map(o => o.label)).toContain('else');

  // 2. `state.` resolves strictly to Telemetry (rpm, launcher, rev_up) — NOT Launcher's volume!
  const stateDotPos = src.indexOf('let a = state.;') + 'let a = state.'.length;
  const stateDot = getMirvmCompletions(src, stateDotPos, true);
  const stateLabels = stateDot?.items.map(i => i.label) ?? [];
  expect(stateLabels).toContain('rpm()');
  expect(stateLabels).toContain('launcher()');
  expect(stateLabels).toContain('rev_up()');
  expect(stateLabels).not.toContain('volume()');

  // 3. Chained `state.launcher().` resolves to Launcher (volume, set_volume)!
  const chainPos = src.indexOf('state.launcher().;') + 'state.launcher().'.length;
  const chainDot = getMirvmCompletions(src, chainPos, true);
  const chainLabels = chainDot?.items.map(i => i.label) ?? [];
  expect(chainLabels).toContain('volume()');
  expect(chainLabels).toContain('set_volume(...)');
  expect(chainLabels).not.toContain('rpm()');

  // 4. Local `let audio = state.launcher(); audio.` infers Launcher!
  const audioPos = src.indexOf('let c = audio.;') + 'let c = audio.'.length;
  const audioDot = getMirvmCompletions(src, audioPos, true);
  expect(audioDot?.items.map(i => i.label)).toContain('volume()');

  // 5. `self.` inside `impl Telemetry` exposes raw fields (`rpm`, `launcher`) + methods (`rev_up`)!
  const selfPos = src.indexOf('self.\n') + 'self.'.length;
  const selfDot = getMirvmCompletions(src, selfPos, true);
  const selfLabels = selfDot?.items.map(i => i.label) ?? [];
  expect(selfLabels).toContain('rpm');
  expect(selfLabels).toContain('launcher');
  expect(selfLabels).toContain('rev_up()');

  // 6. `event.` inside `on Key { ... }` exposes `pressed`, `key`, `repeat`!
  const evPos = src.indexOf('if event.p') + 'if event.p'.length;
  const evDot = getMirvmCompletions(src, evPos, true);
  expect(evDot?.items.map(i => i.label)).toContain('pressed');

  // 7. `slot_idx` from `walk 0..4 with slot_idx` is in scope inside the block, NOT outside!
  const insideWalkPos = src.indexOf('let d = slot_i;') + 'let d = slot_i'.length;
  const insideScope = analyzeMirvmScope(src, insideWalkPos);
  expect(insideScope.locals.has('slot_idx')).toBe(true);
  expect(insideScope.locals.has('audio')).toBe(true);
  expect(insideScope.locals.has('state')).toBe(true);
  const insideComp = getMirvmCompletions(src, insideWalkPos, true);
  expect(insideComp?.items[0]?.label).toBe('slot_idx');

  const outsideWalkPos = src.indexOf('let outside = slot_i;') + 'let outside = slot_i'.length;
  const outsideScope = analyzeMirvmScope(src, outsideWalkPos);
  expect(outsideScope.locals.has('slot_idx')).toBe(false);
});

test('findSourceLineForWidget resolves arbitrary custom/runtime widget kinds and components without whitelist', () => {
  const src = [
    'ui! {',
    '    Column (gap: 8) {',
    '        RadarScope (width: 120, height: 120)',
    '        View (frame: (40, 40), Pulse::default())',
    '    }',
    '}',
  ].join('\n');
  const nodes = [
    { entity: 1, parent: 0, depth: 1, id: '', kind: 'Column', text: null, components: [] },
    { entity: 2, parent: 1, depth: 2, id: '', kind: 'RadarScope', text: null, components: [] },
    {
      entity: 3,
      parent: 1,
      depth: 2,
      id: '',
      kind: 'Pulse',
      text: null,
      components: [{ name: 'Pulse', internal: false, origin: 'vm' }],
    },
  ];
  expect(findSourceLineForWidget(src, nodes[1], nodes)).toBe(3);
  expect(findSourceLineForWidget(src, nodes[2], nodes)).toBe(4);
});

test('mirvm-studio manages multi-project localStorage drafts, forks, starters, and single-URL language toggle', () => {
  const mem = new Map();
  const fakeStorage = {
    getItem: k => (mem.has(k) ? mem.get(k) : null),
    setItem: (k, v) => mem.set(k, String(v)),
    removeItem: k => mem.delete(k),
  };

  expect(STUDIO_STARTERS.length).toBeGreaterThanOrEqual(2);
  expect(STUDIO_STARTERS[0].code).toContain('#[preview(');
  expect(STUDIO_STARTERS[1].code).toContain('Canvas (');

  // Create, rename, duplicate, update, and delete Studio projects
  const { project: p1 } = createStudioProject({ name: 'My HUD', code: '// v1', theme: 'minimal' }, fakeStorage);
  expect(loadStudioProjects(fakeStorage)).toHaveLength(1);
  updateStudioProject(p1.id, { name: 'My HUD v2', code: '// v2' }, fakeStorage);
  expect(loadStudioProjects(fakeStorage)[0].name).toBe('My HUD v2');
  expect(loadStudioProjects(fakeStorage)[0].code).toBe('// v2');

  const { project: p2 } = duplicateStudioProject(p1.id, ' Copy', fakeStorage);
  expect(p2?.name).toBe('My HUD v2 Copy');
  expect(loadStudioProjects(fakeStorage)).toHaveLength(2);

  deleteStudioProject(p1.id, fakeStorage);
  expect(loadStudioProjects(fakeStorage).map(p => p.id)).toEqual([p2.id]);

  // Preset draft persistence and reset
  savePresetDraft('telemetry', '// custom telemetry', fakeStorage);
  expect(loadPresetDrafts(fakeStorage).telemetry.code).toBe('// custom telemetry');
  clearPresetDraft('telemetry', fakeStorage);
  expect(loadPresetDrafts(fakeStorage).telemetry).toBeUndefined();

  // Last session restore
  saveLastStudioSession({ projectId: p2.id, presetId: 'counter' }, fakeStorage);
  expect(loadLastStudioSession(fakeStorage)).toEqual({ projectId: p2.id, presetId: 'counter' });

  // Single-URL in-place language toggle
  setStudioLang('zh');
  expect(studioLang.value).toBe('zh');
  setStudioLang('en');
  expect(studioLang.value).toBe('en');

  // Studio layout & theme preference persistence (3-col dock, split, inspector size, preview theme)
  saveStudioPrefs(
    {
      studioDock: 'bottom',
      drawerOpen: false,
      drawerTab: 'theme',
      split: 58,
      inspectorWidth: 420,
      drawerHeight: 280,
      autoReload: false,
      deviceFrame: 'watch',
      previewTheme: 'light',
      themeId: 'nord',
    },
    fakeStorage,
  );
  expect(loadStudioPrefs(fakeStorage)).toEqual({
    studioDock: 'bottom',
    drawerOpen: false,
    drawerTab: 'theme',
    split: 58,
    inspectorWidth: 420,
    drawerHeight: 280,
    autoReload: false,
    deviceFrame: 'watch',
    previewTheme: 'light',
    themeId: 'nord',
  });

  // Clearing optional fields & clamping out-of-range values
  saveStudioPrefs({ themeId: null, split: 999, inspectorWidth: 50, studioDock: 'bogus' }, fakeStorage);
  const clamped = loadStudioPrefs(fakeStorage);
  expect(clamped.themeId).toBeUndefined();
  expect(clamped.split).toBe(72);
  expect(clamped.inspectorWidth).toBe(240);
  expect(clamped.studioDock).toBeUndefined();
});

test('format maps the selected identifier through multiple edits as one undo step', () => {
  const raw = 'let title = "海🌊";\nui!{Text(title)}\nui!{View()}';
  const formatted = 'let title = "海🌊";\nui! {\n    Text (title)\n}\nui! {\n    View ()\n}';
  const anchor = raw.lastIndexOf('title');
  let state = EditorState.create({
    doc: raw, selection: { anchor, head: anchor + 5 }, extensions: [history()],
  });
  const editor = {
    get state() { return state; },
    dispatch: transaction => { state = state.update(transaction).state; },
  };
  expect(formatMirvmSource(editor, () => formatted)).toBe(true);
  expect(state.doc.toString()).toBe(formatted);
  const { from, to } = state.selection.main;
  expect(state.sliceDoc(from, to)).toBe('title');
  expect(formatMirvmSource(editor, source => source)).toBe(false);
  expect(undo(editor)).toBe(true);
  expect(state.doc.toString()).toBe(raw);
  expect(undo(editor)).toBe(false);
  expect(redo(editor)).toBe(true);
  expect(state.doc.toString()).toBe(formatted);
});

test('read-only buffers never invoke the formatter', () => {
  const state = EditorState.create({ doc: 'ui!{View()}', extensions: [EditorState.readOnly.of(true)] });
  expect(formatMirvmSource({ state }, () => { throw new Error('unexpected format'); })).toBe(false);
});

test('buildMirvmCompletionSource resolves host extension models and owned child chains without throwing', () => {
  const catalog = {
    widgets: [],
    enums: {},
    extensions: [
      {
        namespace: 'sensor_hub',
        models: [
          {
            name: 'Device',
            singleton: true,
            fields: [
              { name: 'display', ty: 'Display', owned_child: true },
              { name: 'revision', ty: 'u8', owned_child: false },
            ],
            methods: ['ping'],
          },
          {
            name: 'Display',
            singleton: false,
            fields: [
              { name: 'brightness', ty: 'u8', owned_child: false },
            ],
            methods: ['set_brightness'],
          },
        ],
        events: ['SideButton'],
        components: ['HapticFeedback'],
        functions: ['board::rev'],
      },
    ],
  };
  const source = buildMirvmCompletionSource(() => catalog);

  // Top-level member completion: `dev.` and prefix `dev.r`
  const docRoot = 'fn panel(dev: model!(Device)) {\n  let _ = dev.\n}';
  const stateRoot = EditorState.create({ doc: docRoot });
  const resRoot = source(new CompletionContext(stateRoot, docRoot.indexOf('dev.') + 4, true));
  const rootLabels = (resRoot?.options || []).map(o => o.label);
  expect(rootLabels).toContain('display()');
  expect(rootLabels).toContain('revision()');
  expect(rootLabels).toContain('ping()');
  expect(rootLabels).not.toContain('undefined()');

  const docPrefix = 'fn panel(dev: model!(Device)) {\n  let _ = dev.r\n}';
  const statePrefix = EditorState.create({ doc: docPrefix });
  const resPrefix = source(new CompletionContext(statePrefix, docPrefix.indexOf('dev.r') + 5, true));
  expect((resPrefix?.options || []).map(o => o.label)).toContain('revision()');

  // Chained owned child completion: `dev.display().b`
  const docChain = 'fn panel(dev: model!(Device)) {\n  let _ = dev.display().b\n}';
  const stateChain = EditorState.create({ doc: docChain });
  const resChain = source(new CompletionContext(stateChain, docChain.indexOf('dev.display().b') + 15, true));
  expect((resChain?.options || []).map(o => o.label)).toContain('brightness()');
});

test('getMirvmCompletions suggests Grid widget, Track constructors, AspectRatio, and layout props', () => {
  const src = `
fn panel() {
    ui! {
        Gr
        let t = Track::ad;
        let r = AspectRatio::;
    }
}
`;
  const gridPos = src.indexOf('Gr') + 2;
  expect(getMirvmCompletions(src, gridPos)?.items.map(i => i.label)).toContain('Grid');

  const trackPos = src.indexOf('Track::ad') + 'Track::ad'.length;
  expect(getMirvmCompletions(src, trackPos)?.items.map(i => i.label)).toContain('adaptive(250)');

  const arPos = src.indexOf('AspectRatio::') + 'AspectRatio::'.length;
  expect(getMirvmCompletions(src, arPos)?.items.map(i => i.label)).toContain('SQUARE');
});
