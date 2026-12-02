import { expect, test } from 'bun:test';
import { getMirvmCompletions, highlightMirvmCode } from '../.vitepress/theme/mirvm-editor.js';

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
