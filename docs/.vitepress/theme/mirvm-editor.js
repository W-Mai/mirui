const RUST_AND_DSL_KEYWORDS = new Set([
  'as', 'async', 'await', 'break', 'const', 'continue', 'crate', 'dyn',
  'else', 'enum', 'extern', 'false', 'fn', 'for', 'if', 'impl', 'in',
  'let', 'loop', 'match', 'mod', 'move', 'mut', 'on', 'pub', 'ref', 'return',
  'self', 'Self', 'static', 'struct', 'super', 'trait', 'true', 'type',
  'union', 'unsafe', 'use', 'walk', 'where', 'while', 'with',
  'animate', 'container', 'enter', 'exit',
]);

const MOTION_BUILTINS = new Set(['without_animation', 'with_transition']);

export function escapeHtml(s) {
  return s.replace(/[&<>]/g, c => (c === '&' ? '&amp;' : c === '<' ? '&lt;' : '&gt;'));
}

/** Highlight Rust + mirui `ui!` / `style!` DSL using the manual's `.tok-*` palette. */
export function highlightMirvmCode(src) {
  let out = '';
  let i = 0;
  const n = src.length;
  const isIdentStart = c => /[A-Za-z_]/.test(c);
  const isIdent = c => /[A-Za-z0-9_]/.test(c);

  while (i < n) {
    const c = src[i];
    const c2 = src[i + 1];

    if (c === '/' && c2 === '/') {
      let j = i + 2;
      while (j < n && src[j] !== '\n') j++;
      out += `<span class="tok-com">${escapeHtml(src.slice(i, j))}</span>`;
      i = j;
      continue;
    }
    if (c === '/' && c2 === '*') {
      let j = i + 2;
      let depth = 1;
      while (j < n && depth > 0) {
        if (src[j] === '/' && src[j + 1] === '*') { depth++; j += 2; }
        else if (src[j] === '*' && src[j + 1] === '/') { depth--; j += 2; }
        else j++;
      }
      out += `<span class="tok-com">${escapeHtml(src.slice(i, j))}</span>`;
      i = j;
      continue;
    }
    if (c === '"') {
      let j = i + 1;
      while (j < n) {
        if (src[j] === '\\') { j += 2; continue; }
        if (src[j] === '"') { j++; break; }
        j++;
      }
      out += `<span class="tok-str">${escapeHtml(src.slice(i, j))}</span>`;
      i = j;
      continue;
    }
    if (c === "'") {
      let j = i + 1;
      if (src[j] === '\\') j += 2;
      else j += 1;
      if (src[j] === "'") {
        out += `<span class="tok-str">${escapeHtml(src.slice(i, j + 1))}</span>`;
        i = j + 1;
      } else {
        out += escapeHtml(c);
        i += 1;
      }
      continue;
    }
    if (c === '#' && (c2 === '[' || c2 === '!')) {
      let j = i + 1;
      if (src[j] === '!') j++;
      if (src[j] === '[') {
        let depth = 0;
        while (j < n) {
          if (src[j] === '[') depth++;
          else if (src[j] === ']') { depth--; j++; if (depth === 0) break; continue; }
          j++;
        }
        out += `<span class="tok-attr">${escapeHtml(src.slice(i, j))}</span>`;
        i = j;
        continue;
      }
    }
    if ((c === '$' || c === '@') && c2 === '{') {
      out += `<span class="tok-mac">${escapeHtml(c + c2)}</span>`;
      i += 2;
      continue;
    }
    if (/[0-9]/.test(c)) {
      let j = i + 1;
      while (j < n && /[0-9a-fA-FxXoObB_.eE]/.test(src[j])) j++;
      out += `<span class="tok-num">${escapeHtml(src.slice(i, j))}</span>`;
      i = j;
      continue;
    }
    if (isIdentStart(c)) {
      let j = i + 1;
      while (j < n && isIdent(src[j])) j++;
      const word = src.slice(i, j);
      if (src[j] === '!') {
        out += `<span class="tok-mac">${escapeHtml(word)}!</span>`;
        i = j + 1;
      } else if (RUST_AND_DSL_KEYWORDS.has(word)) {
        out += `<span class="tok-kw">${escapeHtml(word)}</span>`;
        i = j;
      } else if (MOTION_BUILTINS.has(word)) {
        out += `<span class="tok-mac">${escapeHtml(word)}</span>`;
        i = j;
      } else if (/^[A-Z]/.test(word)) {
        out += `<span class="tok-type">${escapeHtml(word)}</span>`;
        i = j;
      } else {
        out += escapeHtml(word);
        i = j;
      }
      continue;
    }
    out += escapeHtml(c);
    i += 1;
  }
  return out;
}

const SCOPED_MEMBERS = {
  Transition: [
    { label: 'tween', insert: 'tween(180, &ease::OUT_CUBIC)', kind: 'fn', detail: 'Duration and easing curve' },
    { label: 'spring', insert: 'spring(300, Fixed::ZERO)', kind: 'fn', detail: 'Duration and bounce' },
  ],
  Presence: [
    { label: 'new', insert: 'new(SNAPPY)', kind: 'fn', detail: 'Start a presence pose' },
  ],
  PageTransition: [
    { label: 'slide', insert: 'slide(SMOOTH)', kind: 'fn', detail: 'Directional page slide' },
    { label: 'fade', insert: 'fade(SMOOTH)', kind: 'fn', detail: 'Page crossfade' },
    { label: 'custom', insert: 'custom(SNAPPY.slide_px(0, 12).fade(), INTERACTIVE.fade())', kind: 'fn', detail: 'Independent enter and exit poses' },
  ],
  OffscreenRender: [
    { label: 'new', insert: 'new()', kind: 'fn', detail: 'Offscreen subtree composition' },
  ],
  FlexDirection: ['Row', 'Column', 'Stack']
    .map(name => ({ label: name, insert: name, kind: 'enum', detail: 'FlexDirection' })),
  ColorToken: [
    'Surface', 'OnSurface', 'SurfaceVariant', 'OnSurfaceVariant',
    'Primary', 'OnPrimary', 'Secondary', 'OnSecondary',
    'Tertiary', 'OnTertiary', 'Success', 'Error', 'Outline',
  ].map(name => ({ label: name, insert: name, kind: 'token', detail: 'ColorToken' })),
  AlignItems: ['FlexStart', 'Center', 'FlexEnd', 'Stretch']
    .map(name => ({ label: name, insert: name, kind: 'enum', detail: 'AlignItems' })),
  JustifyContent: ['FlexStart', 'Center', 'FlexEnd', 'SpaceBetween', 'SpaceAround', 'SpaceEvenly']
    .map(name => ({ label: name, insert: name, kind: 'enum', detail: 'JustifyContent' })),
  FontToken: [
    { label: 'custom("hud_mono")', insert: 'custom("hud_mono")', kind: 'token', detail: 'Bundled font' },
    { label: 'Default', insert: 'Default', kind: 'token', detail: 'FontToken' },
    { label: 'Heading', insert: 'Heading', kind: 'token', detail: 'FontToken' },
    { label: 'Mono', insert: 'Mono', kind: 'token', detail: 'FontToken' },
  ],
  Padding: [
    { label: 'all(12)', insert: 'all(12)', kind: 'fn', detail: 'Uniform padding' },
    { label: 'hv(12, 8)', insert: 'hv(12, 8)', kind: 'fn', detail: 'Horizontal / vertical' },
    { label: 'px(12)', insert: 'px(12)', kind: 'fn', detail: 'Uniform pixel padding' },
    { label: 'hv_px(12, 8)', insert: 'hv_px(12, 8)', kind: 'fn', detail: 'Horizontal / vertical pixels' },
  ],
  Dimension: [
    { label: 'FULL', insert: 'FULL', kind: 'const', detail: '100%' },
    { label: 'HALF', insert: 'HALF', kind: 'const', detail: '50%' },
    { label: 'Auto', insert: 'Auto', kind: 'enum', detail: 'Auto size' },
    { label: 'Content', insert: 'Content', kind: 'enum', detail: 'Size of the content' },
    { label: 'ZERO', insert: 'ZERO', kind: 'const', detail: '0 px' },
  ],
  Fixed: [
    { label: 'from_int(0)', insert: 'from_int(0)', kind: 'fn', detail: 'Q24.8 Fixed' },
    { label: 'from_bits(0)', insert: 'from_bits(0)', kind: 'fn', detail: 'Raw Q24.8 bits' },
    { label: 'sin_deg(angle)', insert: 'sin_deg(angle)', kind: 'fn', detail: 'Fixed sine in degrees' },
    { label: 'cos_deg(angle)', insert: 'cos_deg(angle)', kind: 'fn', detail: 'Fixed cosine in degrees' },
    { label: 'ZERO', insert: 'ZERO', kind: 'const', detail: '0.0' },
    { label: 'HALF', insert: 'HALF', kind: 'const', detail: '0.5' },
    { label: 'ONE', insert: 'ONE', kind: 'const', detail: '1.0' },
  ],
  Theme: [
    { label: 'dark()', insert: 'dark()', kind: 'fn', detail: 'Built-in dark palette' },
    { label: 'light()', insert: 'light()', kind: 'fn', detail: 'Built-in light palette' },
  ],
  PhysicalKey: [
    'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight',
    'Enter', 'Space', 'Escape', 'Tab', 'Backspace',
    'KeyW', 'KeyA', 'KeyS', 'KeyD', 'KeyT', 'KeyR',
  ].map(name => ({ label: name, insert: name, kind: 'enum', detail: 'PhysicalKey' })),
  CompositeMode: [
    'SourceOver', 'Add', 'Screen', 'Multiply', 'Darken', 'Lighten', 'Difference',
  ].map(name => ({ label: name, insert: name, kind: 'enum', detail: 'CompositeMode' })),
  Transform3D: [
    { label: 'IDENTITY', insert: 'IDENTITY', kind: 'const', detail: 'Identity homography' },
    { label: 'rotate_y_perspective(deg, dist)', insert: 'rotate_y_perspective(Fixed::from_int(14), Fixed::from_int(220))', kind: 'fn', detail: '3D Y-axis perspective' },
    { label: 'rotate_x_perspective(deg, dist)', insert: 'rotate_x_perspective(Fixed::from_int(14), Fixed::from_int(220))', kind: 'fn', detail: '3D X-axis perspective' },
  ],
};

const GENERAL_COMPLETIONS = [
  // Widgets
  { label: 'Column', insert: 'Column (gap: 8) {\n    \n}', kind: 'widget', detail: 'Vertical flex' },
  { label: 'Row', insert: 'Row (gap: 8, align: AlignItems::Center) {\n    \n}', kind: 'widget', detail: 'Horizontal flex' },
  { label: 'Stack', insert: 'Stack () {\n    \n}', kind: 'widget', detail: 'Layered container' },
  { label: 'Spacer', insert: 'Spacer ()', kind: 'widget', detail: 'Flex spacer' },
  { label: 'Text', insert: 'Text (font_size: 14, text_color: ColorToken::OnSurface, "")', kind: 'widget', detail: 'Text label' },
  { label: 'Button', insert: 'Button (frame: (96, 30), border_radius: 8, "Click") on Tap {\n    \n}', kind: 'widget', detail: 'Interactive button' },
  { label: 'Image', insert: 'Image (src: "emblem_img", frame: (22, 22))', kind: 'widget', detail: 'Raster / vector image' },
  { label: 'Icon', insert: 'Icon (path: ICON_STAR, color: ColorToken::Primary, width: 16, height: 16)', kind: 'widget', detail: 'Built-in vector icon' },
  { label: 'Canvas', insert: 'Canvas (width: Dimension::FULL, height: 120)', kind: 'widget', detail: '2D retained drawing surface' },
  { label: 'TabBar', insert: 'TabBar (id: "tabs", count: 2, height: 32) {\n    Text ("One")\n    Text ("Two")\n} on SelectionChanged {\n    \n}', kind: 'widget', detail: 'Horizontal tab strip' },
  { label: 'PageView', insert: 'PageView (page: ${ 0 }) on CreatePage {\n    ui! { View () }\n}', kind: 'widget', detail: 'Animated page container' },
  { label: 'ProgressBar', insert: 'ProgressBar (value: ${ 0.5 })', kind: 'widget', detail: 'Progress indicator' },
  { label: 'Slider', insert: 'Slider (min: 0, max: 100, value: ${ 50 })', kind: 'widget', detail: 'Range slider' },
  { label: 'Switch', insert: 'Switch (frame: (44, 24), off_color: ColorToken::Outline, on: ${ true })', kind: 'widget', detail: 'Boolean switch' },
  { label: 'Checkbox', insert: 'Checkbox (frame: (20, 20), border_radius: 5, border: (ColorToken::Outline, 1), checked: ${ true })', kind: 'widget', detail: 'Checkbox' },
  { label: 'Scroll', insert: 'Scroll (gap: 6) {\n    \n}', kind: 'widget', detail: 'Scroll container' },
  { label: 'View', insert: 'View (frame: (48, 48))', kind: 'widget', detail: 'Primitive view' },
  // Macros & attributes
  { label: 'ui!', insert: 'ui! {\n    \n}', kind: 'macro', detail: 'Declarative UI tree' },
  { label: 'style!', insert: 'style! {\n    \n}', kind: 'macro', detail: 'Const StylePreset' },
  { label: 'animated!', insert: 'animated!(SMOOTH, )', kind: 'macro', detail: 'Shared animated projection' },
  { label: 'without_animation', insert: 'without_animation(|| {\n    \n})', kind: 'fn', detail: 'Apply updates immediately' },
  { label: 'with_transition', insert: 'with_transition(SNAPPY, || {\n    \n})', kind: 'fn', detail: 'Override transitions for an action' },
  { label: 'model!', insert: 'model!(Telemetry)', kind: 'macro', detail: 'Model role handle' },
  { label: 'format_args!', insert: 'format_args!("{}", )', kind: 'macro', detail: 'Zero-alloc format' },
  { label: 't!', insert: 't!("hud.banner")', kind: 'macro', detail: 'Co-packaged i18n key' },
  { label: '#[model(export)]', insert: '#[model(export)]', kind: 'attr', detail: 'Exported reactive model' },
  { label: '#[compose(export)]', insert: '#[compose(export)]', kind: 'attr', detail: 'Exported UI entry' },
  { label: '#[observe]', insert: '#[observe]', kind: 'attr', detail: 'Reactive model field' },
  { label: '#[timer(every = 100, export)]', insert: '#[timer(every = 100, export)]', kind: 'attr', detail: 'Exported periodic timer' },
  { label: '#[component]', insert: '#[component]', kind: 'attr', detail: 'Module-local component' },
  { label: '#[system(export)]', insert: '#[system(export)]', kind: 'attr', detail: 'Exported system' },
  { label: '#[event]', insert: '#[event]', kind: 'attr', detail: 'Named event callback' },
  { label: '#[install(export)]', insert: '#[install(export)]', kind: 'attr', detail: 'Exported installer' },
  { label: '#[animate(component = Pulse, export)]', insert: '#[animate(component = Pulse, export)]', kind: 'attr', detail: 'Exported scalar motion system' },
  { label: 'query!', insert: 'query!(Entity, )', kind: 'macro', detail: 'Query role' },
  { label: 'commands!', insert: 'commands!()', kind: 'macro', detail: 'Deferred commands role' },
  { label: 'res!', insert: 'res!(DeltaTimeMs)', kind: 'macro', detail: 'Resource parameter role' },
  { label: 'commands.set_theme', insert: 'commands.set_theme("light")', kind: 'method', detail: 'Switch theme after the current delivery' },
  { label: 'entity!', insert: 'entity!()', kind: 'macro', detail: 'Current entity role' },
  { label: 'com!', insert: 'com!(entity, )', kind: 'macro', detail: 'Entity component access' },
  { label: 'motion!', insert: 'motion!()', kind: 'macro', detail: 'Current motion value' },
  // Types & tokens
  { label: 'ColorToken', insert: 'ColorToken::', kind: 'type', detail: 'Semantic color token' },
  { label: 'AlignItems', insert: 'AlignItems::', kind: 'type', detail: 'Cross-axis alignment' },
  { label: 'JustifyContent', insert: 'JustifyContent::', kind: 'type', detail: 'Main-axis justification' },
  { label: 'FontToken', insert: 'FontToken::', kind: 'type', detail: 'Font stack token' },
  { label: 'Padding', insert: 'Padding::', kind: 'type', detail: 'Box padding' },
  { label: 'Dimension', insert: 'Dimension::', kind: 'type', detail: 'Layout dimension' },
  { label: 'Fixed', insert: 'Fixed::', kind: 'type', detail: 'Q24.8 fixed-point' },
  { label: 'StylePreset', insert: 'StylePreset', kind: 'type', detail: 'Reusable style const' },
  { label: 'Entity', insert: 'Entity', kind: 'type', detail: 'Spawned UI node' },
  { label: 'Setup', insert: "Setup<'_>", kind: 'type', detail: 'Application registration context' },
  ...['DropShadow', 'DropGlow', 'BackgroundBlur', 'FollowBounds', 'TemporalMix', 'WidgetTransform3D', 'TransformOrigin']
    .map(name => ({ label: name, insert: name, kind: 'type', detail: 'Built-in enchant' })),
  ...['Transition', 'Presence', 'PageTransition', 'OffscreenRender', 'FlexDirection', 'Transform3D', 'PhysicalKey', 'Theme', 'CompositeMode']
    .map(name => ({ label: name, insert: `${name}::`, kind: 'type', detail: 'mirui built-in' })),
  ...['SNAPPY', 'SMOOTH', 'BOUNCY', 'INTERACTIVE']
    .map(name => ({ label: name, insert: name, kind: 'const', detail: 'Spring preset' })),
  ...['ICON_HOME', 'ICON_STAR', 'ICON_HEART', 'ICON_PLAY', 'ICON_PAUSE', 'ICON_CHECK', 'ICON_CROSS']
    .map(name => ({ label: name, insert: name, kind: 'const', detail: 'Built-in 24x24 vector icon' })),
  // Common DSL properties
  { label: 'frame', insert: 'frame: (332, 232)', kind: 'prop', detail: '(width, height)' },
  { label: 'width', insert: 'width: 304', kind: 'prop', detail: 'Box width' },
  { label: 'height', insert: 'height: 32', kind: 'prop', detail: 'Box height' },
  { label: 'padding', insert: 'padding: 14', kind: 'prop', detail: 'Inner padding' },
  { label: 'gap', insert: 'gap: 8', kind: 'prop', detail: 'Child spacing' },
  { label: 'bg_color', insert: 'bg_color: ColorToken::Surface', kind: 'prop', detail: 'Background fill' },
  { label: 'text_color', insert: 'text_color: ColorToken::OnSurface', kind: 'prop', detail: 'Text color' },
  { label: 'border', insert: 'border: (ColorToken::Outline, 1)', kind: 'prop', detail: '(color, width)' },
  { label: 'border_radius', insert: 'border_radius: 8', kind: 'prop', detail: 'Corner radius' },
  { label: 'align', insert: 'align: AlignItems::Center', kind: 'prop', detail: 'Cross-axis align' },
  { label: 'justify', insert: 'justify: JustifyContent::SpaceBetween', kind: 'prop', detail: 'Main-axis justify' },
  { label: 'font', insert: 'font: FontToken::custom("hud_mono")', kind: 'prop', detail: 'Font token' },
  { label: 'font_size', insert: 'font_size: 14', kind: 'prop', detail: 'Font size px' },
  { label: 'capacity', insert: 'capacity: 20', kind: 'prop', detail: 'Bounded Text buffer' },
  { label: 'style', insert: 'style: ', kind: 'prop', detail: 'StylePreset binding' },
  { label: 'animate', insert: 'animate: (bg_color = SNAPPY)', kind: 'prop', detail: 'Property transitions' },
  { label: 'enter', insert: 'enter: SNAPPY.slide_px(0, 12).fade()', kind: 'prop', detail: 'Starting pose on entry' },
  { label: 'exit', insert: 'exit: INTERACTIVE.fade()', kind: 'prop', detail: 'Ending pose on exit' },
  { label: 'container', insert: 'container: true', kind: 'prop', detail: 'Responsive layout query scope' },
  { label: 'normal_color', insert: 'normal_color: ColorToken::Primary', kind: 'prop', detail: 'Button fill' },
  { label: 'pressed_color', insert: 'pressed_color: ColorToken::Secondary', kind: 'prop', detail: 'Button pressed fill' },
  { label: 'on Tap', insert: 'on Tap {\n    \n}', kind: 'event', detail: 'Tap handler' },
  { label: 'on Key', insert: 'on Key {\n    if event.pressed {\n        \n    }\n}', kind: 'event', detail: 'Keyboard event handler' },
  { label: 'on SelectionChanged', insert: 'on SelectionChanged {\n    \n}', kind: 'event', detail: 'TabBar selection handler' },
  { label: 'on ValueChanged', insert: 'on ValueChanged {\n    \n}', kind: 'event', detail: 'Slider value handler' },
  { label: 'on Toggled', insert: 'on Toggled {\n    \n}', kind: 'event', detail: 'Switch / Checkbox handler' },
  { label: 'walk', insert: 'walk 0..8 with idx {\n    \n}', kind: 'keyword', detail: 'Range UI loop' },
];

function collectLocalSymbols(source) {
  const enums = new Map();
  const enumRe = /\benum\s+([A-Za-z_]\w*)\s*\{([^}]*)\}/g;
  let m;
  while ((m = enumRe.exec(source))) {
    const variants = [...m[2].matchAll(/\b([A-Z][A-Za-z0-9_]*)\b/g)].map(v => v[1]);
    if (variants.length) enums.set(m[1], [...new Set(variants)]);
  }

  const methods = new Set();
  for (const fnMatch of source.matchAll(/\bpub\s+fn\s+([a-z_]\w*)\s*\(\s*&(?:mut\s+)?self([^)]*)\)/g)) {
    const name = fnMatch[1];
    const hasArgs = fnMatch[2].trim().replace(/^,/, '').trim().length > 0;
    methods.add(JSON.stringify({
      label: hasArgs ? `${name}(...)` : `${name}()`,
      insert: hasArgs ? `${name}()` : `${name}()`,
      kind: 'method',
      detail: 'Model method',
    }));
  }
  for (const fieldMatch of source.matchAll(/#\[observe\]\s*(?:pub\s+)?([a-z_]\w*)\s*:/g)) {
    const name = fieldMatch[1];
    methods.add(JSON.stringify({
      label: `${name}()`,
      insert: `${name}()`,
      kind: 'getter',
      detail: 'Observed getter',
    }));
  }

  const consts = [...source.matchAll(/\bconst\s+([A-Z][A-Z0-9_]*)\s*:/g)].map(c => ({
    label: c[1],
    insert: c[1],
    kind: 'const',
    detail: 'Local preset',
  }));

  return {
    enums,
    methods: [...methods].map(s => JSON.parse(s)),
    consts,
  };
}

/**
 * Compute contextual completions at `cursor` offset inside `source`.
 * Returns `{ from, to, items }` or `null` when nothing applies.
 */
export function getMirvmCompletions(source, cursor, force = false) {
  const before = source.slice(0, cursor);
  const local = collectLocalSymbols(source);

  // 1. Scoped `Type::prefix`
  const scopeMatch = before.match(/([A-Za-z_]\w*)::([A-Za-z0-9_]*)$/);
  if (scopeMatch) {
    const [, scopeName, prefix] = scopeMatch;
    const lower = prefix.toLowerCase();
    const candidates = SCOPED_MEMBERS[scopeName]
      || (local.enums.get(scopeName)?.map(v => ({
        label: v,
        insert: v,
        kind: 'enum',
        detail: scopeName,
      })) ?? []);
    const items = candidates
      .filter(item => item.label.toLowerCase().startsWith(lower))
      .slice(0, 10);
    if (!items.length) return null;
    return { from: cursor - prefix.length, to: cursor, items };
  }

  // 2. Member `expr.prefix`
  const dotMatch = before.match(/([A-Za-z_]\w*)\.([A-Za-z0-9_]*)$/);
  if (dotMatch) {
    const [, , prefix] = dotMatch;
    const lower = prefix.toLowerCase();
    const builtinMethods = [
      { label: 'clamp(min, max)', insert: 'clamp(0, 100)', kind: 'method', detail: 'Clamp range' },
      { label: 'min(other)', insert: 'min()', kind: 'method', detail: 'Minimum' },
      { label: 'max(other)', insert: 'max()', kind: 'method', detail: 'Maximum' },
      { label: 'abs()', insert: 'abs()', kind: 'method', detail: 'Absolute value' },
    ];
    const items = [...local.methods, ...builtinMethods]
      .filter(item => item.label.toLowerCase().startsWith(lower))
      .slice(0, 10);
    if (!items.length) return null;
    return { from: cursor - prefix.length, to: cursor, items };
  }

  // 3. Attribute `#[prefix`
  const attrMatch = before.match(/(#\[[A-Za-z0-9_]*)$/);
  if (attrMatch) {
    const prefix = attrMatch[1];
    const lower = prefix.toLowerCase();
    const items = GENERAL_COMPLETIONS
      .filter(item => item.kind === 'attr' && item.label.toLowerCase().startsWith(lower))
      .slice(0, 8);
    if (!items.length) return null;
    return { from: cursor - prefix.length, to: cursor, items };
  }

  // 4. General identifier / widget / prop / keyword
  const wordMatch = before.match(/([A-Za-z_][A-Za-z0-9_]*)$/);
  const prefix = wordMatch ? wordMatch[1] : '';
  if (!force && prefix.length < 2) return null;

  const lower = prefix.toLowerCase();
  const enumItems = [...local.enums.keys()].map(name => ({
    label: name,
    insert: `${name}::`,
    kind: 'enum',
    detail: 'Local enum',
  }));
  const pool = [...local.consts, ...enumItems, ...GENERAL_COMPLETIONS];
  const seen = new Set();
  const items = [];
  for (const item of pool) {
    if (seen.has(item.label)) continue;
    const lbl = item.label.toLowerCase();
    if (!lower || lbl.startsWith(lower) || lbl.includes(lower)) {
      if (item.insert === prefix && !force) continue;
      seen.add(item.label);
      items.push(item);
    }
  }
  items.sort((a, b) => {
    const aStarts = a.label.toLowerCase().startsWith(lower) ? 0 : 1;
    const bStarts = b.label.toLowerCase().startsWith(lower) ? 0 : 1;
    return aStarts - bStarts || a.label.localeCompare(b.label);
  });
  const top = items.slice(0, 9);
  if (!top.length) return null;
  return { from: cursor - prefix.length, to: cursor, items: top };
}

/**
 * Apply a completion snippet at `[from, to]` in `source`, preserving the current
 * line's leading indentation for every subsequent line of a multi-line snippet
 * and placing the caret inside the snippet's primary edit slot.
 */
export function applyMirvmCompletion(source, from, to, insert) {
  const lineStart = source.lastIndexOf('\n', from - 1) + 1;
  const baseIndent = (source.slice(lineStart, from).match(/^[ \t]*/) || [''])[0];
  const indented = insert.replace(/\n/g, `\n${baseIndent}`);
  const value = source.slice(0, from) + indented + source.slice(to);

  let caret = from + indented.length;
  const blockNeedle = `{\n${baseIndent}    \n${baseIndent}}`;
  const blockIdx = indented.indexOf(blockNeedle);
  if (blockIdx >= 0) {
    caret = from + blockIdx + 2 + baseIndent.length + 4;
  } else if (indented.endsWith('""')) {
    caret = from + indented.length - 1;
  } else if (indented.endsWith('"")')) {
    caret = from + indented.length - 2;
  } else if (indented.endsWith(', )')) {
    caret = from + indented.length - 1;
  } else if (indented.endsWith('()')) {
    caret = from + indented.length - 1;
  }

  return { value, caret, inserted: indented };
}

const MATCHING_CLOSE = { '{': '}', '(': ')', '[': ']' };
const MATCHING_OPEN = { '}': '{', ')': '(', ']': '[' };

/**
 * Insert a newline at `[start, end]`, auto-indenting after `{`, `(`, `[` and
 * splitting empty bracket pairs (`{}`, `()`, `[]`) so the closing delimiter aligns
 * with the opening line's indentation.
 */
export function applyMirvmNewline(source, start, end) {
  const lineStart = source.lastIndexOf('\n', start - 1) + 1;
  const currentLine = source.slice(lineStart, start);
  const indent = (currentLine.match(/^[ \t]*/) || [''])[0];
  const openMatch = currentLine.match(/([{(\[])\s*$/);
  const nextChar = source[end];

  if (openMatch && MATCHING_CLOSE[openMatch[1]] === nextChar) {
    const inner = `\n${indent}    `;
    const insertion = `${inner}\n${indent}`;
    return {
      value: source.slice(0, start) + insertion + source.slice(end),
      caret: start + inner.length,
    };
  }

  const extra = openMatch ? '    ' : '';
  const insertion = `\n${indent}${extra}`;
  return {
    value: source.slice(0, start) + insertion + source.slice(end),
    caret: start + insertion.length,
  };
}

/**
 * Auto-dedent a closing bracket (`}`, `)`, `]`) typed on a whitespace-only line
 * to align with its matching opening bracket's line indentation.
 */
export function applyMirvmClosingBracket(source, start, end, ch) {
  const open = MATCHING_OPEN[ch];
  if (!open || start !== end) return null;
  const lineStart = source.lastIndexOf('\n', start - 1) + 1;
  const beforeOnLine = source.slice(lineStart, start);
  if (!/^[ \t]+$/.test(beforeOnLine)) return null;

  let depth = 1;
  let inStr = false;
  for (let i = start - 1; i >= 0; i--) {
    const c = source[i];
    if (c === '"' && source[i - 1] !== '\\') {
      inStr = !inStr;
      continue;
    }
    if (inStr) continue;
    if (c === ch) depth++;
    else if (c === open) {
      depth--;
      if (depth === 0) {
        const openLineStart = source.lastIndexOf('\n', i - 1) + 1;
        const targetIndent = (source.slice(openLineStart, i).match(/^[ \t]*/) || [''])[0];
        if (targetIndent.length < beforeOnLine.length) {
          const insertion = `${targetIndent}${ch}`;
          return {
            value: source.slice(0, lineStart) + insertion + source.slice(end),
            caret: lineStart + insertion.length,
          };
        }
        return null;
      }
    }
  }
  return null;
}
