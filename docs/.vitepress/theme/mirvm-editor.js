const RUST_AND_DSL_KEYWORDS = new Set([
  'as', 'async', 'await', 'break', 'const', 'continue', 'crate', 'dyn',
  'else', 'enum', 'extern', 'false', 'fn', 'for', 'if', 'impl', 'in',
  'let', 'loop', 'match', 'mod', 'move', 'mut', 'on', 'pub', 'ref', 'return',
  'self', 'Self', 'static', 'struct', 'super', 'trait', 'true', 'type',
  'union', 'unsafe', 'use', 'walk', 'where', 'while', 'with',
  'animate', 'enter', 'exit',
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
    { label: 'ZERO', insert: 'ZERO', kind: 'token', detail: 'Zero padding on every edge' },
    { label: 'all(12)', insert: 'all(12)', kind: 'fn', detail: 'Uniform padding' },
    { label: 'hv(12, 8)', insert: 'hv(12, 8)', kind: 'fn', detail: 'Horizontal / vertical' },
    { label: 'horizontal(12)', insert: 'horizontal(12)', kind: 'fn', detail: 'Horizontal only' },
    { label: 'vertical(8)', insert: 'vertical(8)', kind: 'fn', detail: 'Vertical only' },
  ],
  Dimension: [
    { label: 'FULL', insert: 'FULL', kind: 'const', detail: '100%' },
    { label: 'HALF', insert: 'HALF', kind: 'const', detail: '50%' },
    { label: 'Auto', insert: 'Auto', kind: 'enum', detail: 'Auto size' },
    { label: 'Content', insert: 'Content', kind: 'enum', detail: 'Size of the content' },
    { label: 'ZERO', insert: 'ZERO', kind: 'const', detail: '0 px' },
  ],
  Track: [
    { label: 'fixed(80)', insert: 'fixed(80)', kind: 'fn', detail: 'Fixed pixel column track' },
    { label: 'pct(25)', insert: 'pct(25)', kind: 'fn', detail: 'Percentage column track' },
    { label: 'auto()', insert: 'auto()', kind: 'fn', detail: 'Content-sized column track' },
    { label: 'flex(1)', insert: 'flex(1)', kind: 'fn', detail: 'Proportional flex track' },
    { label: 'flex_range(120, 240)', insert: 'flex_range(120, 240)', kind: 'fn', detail: 'Bounded flex track [min, max]' },
    { label: 'adaptive(250)', insert: 'adaptive(250)', kind: 'fn', detail: 'Auto-fit equal columns >= min' },
    { label: 'adaptive_range(180, 280)', insert: 'adaptive_range(180, 280)', kind: 'fn', detail: 'Auto-fit equal columns in [min, max]' },
  ],
  AspectRatio: [
    { label: 'SQUARE', insert: 'SQUARE', kind: 'const', detail: '1:1 aspect ratio' },
    { label: 'new(16, 9)', insert: 'new(16, 9)', kind: 'fn', detail: 'Width / height aspect ratio' },
  ],
  Fixed: [
    { label: 'from(0)', insert: 'from(0)', kind: 'fn', detail: 'Semantic int / f32 to Fixed' },
    { label: 'from_f32(1.0)', insert: 'from_f32(1.0)', kind: 'fn', detail: 'Const f32 to Fixed' },
    { label: 'from_int(0)', insert: 'from_int(0)', kind: 'fn', detail: 'Const i32 to Fixed' },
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
    { label: 'rotate_y_perspective(deg, dist)', insert: 'rotate_y_perspective(14.into(), 220.into())', kind: 'fn', detail: '3D Y-axis perspective' },
    { label: 'rotate_x_perspective(deg, dist)', insert: 'rotate_x_perspective(14.into(), 220.into())', kind: 'fn', detail: '3D X-axis perspective' },
  ],
};

const GENERAL_COMPLETIONS = [
  // Widgets
  { label: 'Column', insert: 'Column (gap: 8) {\n    \n}', kind: 'widget', detail: 'Vertical flex' },
  { label: 'Row', insert: 'Row (gap: 8, align: AlignItems::Center) {\n    \n}', kind: 'widget', detail: 'Horizontal flex' },
  { label: 'Grid', insert: 'Grid (columns: Track::adaptive(160), gap: 8) {\n    \n}', kind: 'widget', detail: 'Lightweight column grid' },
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
  { label: 'Track', insert: 'Track::', kind: 'type', detail: 'Grid column track' },
  { label: 'AspectRatio', insert: 'AspectRatio::', kind: 'type', detail: 'Width / height aspect ratio' },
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
  { label: 'align_self', insert: 'align_self: AlignItems::Center', kind: 'prop', detail: 'Per-item cross-axis align' },
  { label: 'justify', insert: 'justify: JustifyContent::SpaceBetween', kind: 'prop', detail: 'Main-axis justify' },
  { label: 'columns', insert: 'columns: Track::adaptive(160)', kind: 'prop', detail: 'Grid column tracks' },
  { label: 'row_height', insert: 'row_height: 48', kind: 'prop', detail: 'Grid row height' },
  { label: 'col_span', insert: 'col_span: 2', kind: 'prop', detail: 'Grid column span' },
  { label: 'inset', insert: 'inset: 12', kind: 'prop', detail: 'Absolute edge inset (all or (h, v))' },
  { label: 'right', insert: 'right: 12', kind: 'prop', detail: 'Absolute right edge offset' },
  { label: 'bottom', insert: 'bottom: 12', kind: 'prop', detail: 'Absolute bottom edge offset' },
  { label: 'aspect_ratio', insert: 'aspect_ratio: AspectRatio::new(16, 9)', kind: 'prop', detail: 'Sparse width / height ratio' },
  { label: 'font', insert: 'font: FontToken::custom("hud_mono")', kind: 'prop', detail: 'Font token' },
  { label: 'font_size', insert: 'font_size: 14', kind: 'prop', detail: 'Font size px' },
  { label: 'capacity', insert: 'capacity: 20', kind: 'prop', detail: 'Bounded Text buffer' },
  { label: 'style', insert: 'style: ', kind: 'prop', detail: 'StylePreset binding' },
  { label: 'animate', insert: 'animate: (bg_color = SNAPPY)', kind: 'prop', detail: 'Property transitions' },
  { label: 'enter', insert: 'enter: SNAPPY.slide_px(0, 12).fade()', kind: 'prop', detail: 'Starting pose on entry' },
  { label: 'exit', insert: 'exit: INTERACTIVE.fade()', kind: 'prop', detail: 'Ending pose on exit' },
  { label: 'normal_color', insert: 'normal_color: ColorToken::Primary', kind: 'prop', detail: 'Button fill' },
  { label: 'pressed_color', insert: 'pressed_color: ColorToken::Secondary', kind: 'prop', detail: 'Button pressed fill' },
  { label: 'on Tap', insert: 'on Tap {\n    \n}', kind: 'event', detail: 'Tap handler' },
  { label: 'on Key', insert: 'on Key {\n    if event.pressed {\n        \n    }\n}', kind: 'event', detail: 'Keyboard event handler' },
  { label: 'on SelectionChanged', insert: 'on SelectionChanged {\n    \n}', kind: 'event', detail: 'TabBar selection handler' },
  { label: 'on ValueChanged', insert: 'on ValueChanged {\n    \n}', kind: 'event', detail: 'Slider value handler' },
  { label: 'on Toggled', insert: 'on Toggled {\n    \n}', kind: 'event', detail: 'Switch / Checkbox handler' },
  { label: 'walk', insert: 'walk 0..8 with idx {\n    \n}', kind: 'keyword', detail: 'Range UI loop' },
  // Rust control flow & declarations
  { label: 'if', insert: 'if  {\n    \n}', kind: 'keyword', detail: 'Conditional branch' },
  { label: 'else', insert: 'else {\n    \n}', kind: 'keyword', detail: 'Else branch' },
  { label: 'else if', insert: 'else if  {\n    \n}', kind: 'keyword', detail: 'Else-if branch' },
  { label: 'match', insert: 'match  {\n    _ => ,\n}', kind: 'keyword', detail: 'Pattern match' },
  { label: 'let', insert: 'let ', kind: 'keyword', detail: 'Immutable binding' },
  { label: 'let mut', insert: 'let mut ', kind: 'keyword', detail: 'Mutable binding' },
  { label: 'for', insert: 'for item in 0..8 {\n    \n}', kind: 'keyword', detail: 'For loop' },
  { label: 'while', insert: 'while  {\n    \n}', kind: 'keyword', detail: 'While loop' },
  { label: 'loop', insert: 'loop {\n    \n}', kind: 'keyword', detail: 'Loop block' },
  { label: 'fn', insert: 'fn () {\n    \n}', kind: 'keyword', detail: 'Function declaration' },
  { label: 'pub fn', insert: 'pub fn () {\n    \n}', kind: 'keyword', detail: 'Public function' },
  { label: 'struct', insert: 'struct Name {\n    \n}', kind: 'keyword', detail: 'Struct declaration' },
  { label: 'enum', insert: 'enum Name {\n    \n}', kind: 'keyword', detail: 'Enum declaration' },
  { label: 'impl', insert: 'impl Name {\n    \n}', kind: 'keyword', detail: 'Implementation block' },
  { label: 'const', insert: 'const NAME: ', kind: 'keyword', detail: 'Constant declaration' },
  { label: 'return', insert: 'return ', kind: 'keyword', detail: 'Return from function' },
  { label: 'break', insert: 'break;', kind: 'keyword', detail: 'Exit loop' },
  { label: 'continue', insert: 'continue;', kind: 'keyword', detail: 'Next loop iteration' },
  { label: 'true', insert: 'true', kind: 'keyword', detail: 'Boolean literal' },
  { label: 'false', insert: 'false', kind: 'keyword', detail: 'Boolean literal' },
  { label: 'self', insert: 'self', kind: 'keyword', detail: 'Current receiver' },
  { label: 'Some', insert: 'Some()', kind: 'enum', detail: 'Option::Some' },
  { label: 'None', insert: 'None', kind: 'enum', detail: 'Option::None' },
  { label: 'Ok', insert: 'Ok()', kind: 'enum', detail: 'Result::Ok' },
  { label: 'Err', insert: 'Err()', kind: 'enum', detail: 'Result::Err' },
  { label: 'with', insert: 'with ', kind: 'keyword', detail: 'walk index binding' },
  { label: 'in', insert: 'in ', kind: 'keyword', detail: 'Loop iterator keyword' },
  { label: 'as', insert: 'as ', kind: 'keyword', detail: 'Primitive cast' },
];

const EVENT_MEMBERS = {
  SelectionChanged: [
    { label: 'new', insert: 'new', kind: 'field', detail: 'usize · new selected index', type: 'usize' },
    { label: 'old', insert: 'old', kind: 'field', detail: 'usize · previous selected index', type: 'usize' },
  ],
  ValueChanged: [
    { label: 'new', insert: 'new', kind: 'field', detail: 'Fixed · new slider value', type: 'Fixed' },
    { label: 'old', insert: 'old', kind: 'field', detail: 'Fixed · previous slider value', type: 'Fixed' },
  ],
  Toggled: [
    { label: 'now', insert: 'now', kind: 'field', detail: 'bool · new toggle state', type: 'bool' },
    { label: 'was', insert: 'was', kind: 'field', detail: 'bool · previous toggle state', type: 'bool' },
  ],
  Key: [
    { label: 'key', insert: 'key', kind: 'field', detail: 'PhysicalKey · pressed key', type: 'PhysicalKey' },
    { label: 'pressed', insert: 'pressed', kind: 'field', detail: 'bool · key down state', type: 'bool' },
    { label: 'repeat', insert: 'repeat', kind: 'field', detail: 'bool · auto-repeat flag', type: 'bool' },
  ],
  Tap: [
    { label: 'x', insert: 'x', kind: 'field', detail: 'Fixed · local tap X', type: 'Fixed' },
    { label: 'y', insert: 'y', kind: 'field', detail: 'Fixed · local tap Y', type: 'Fixed' },
  ],
  CreatePage: [
    { label: 'index', insert: 'index', kind: 'field', detail: 'usize · page index', type: 'usize' },
  ],
};

const BUILTIN_TYPE_MEMBERS = {
  Commands: [
    { label: 'set_theme(...)', insert: 'set_theme("dark")', kind: 'method', detail: 'Switch active ThemeId', ret: '()' },
    { label: 'insert(...)', insert: 'insert(entity, )', kind: 'method', detail: 'Attach component to entity', ret: '()' },
    { label: 'remove(...)', insert: 'remove(entity)', kind: 'method', detail: 'Remove component from entity', ret: '()' },
    { label: 'emit(...)', insert: 'emit(entity, )', kind: 'method', detail: 'Emit module event', ret: '()' },
    { label: 'despawn(...)', insert: 'despawn(entity)', kind: 'method', detail: 'Despawn entity', ret: '()' },
  ],
  DeltaTimeMs: [
    { label: '0', insert: '0', kind: 'field', detail: 'u32 · elapsed milliseconds', type: 'u32' },
  ],
  Canvas: [
    { label: 'clear()', insert: 'clear()', kind: 'method', detail: 'Clear draw ops', ret: '()' },
    { label: 'fill_rect(...)', insert: 'fill_rect(0, 0, 10, 10, ColorToken::Primary)', kind: 'method', detail: 'Draw filled rectangle', ret: '()' },
    { label: 'fill_circle(...)', insert: 'fill_circle(16, 16, 8, ColorToken::Primary)', kind: 'method', detail: 'Draw filled circle', ret: '()' },
    { label: 'draw_line(...)', insert: 'draw_line(0, 0, 10, 10, 1, ColorToken::Outline)', kind: 'method', detail: 'Draw line segment', ret: '()' },
  ],
  Fixed: [
    { label: 'to_int()', insert: 'to_int()', kind: 'method', detail: 'i32 · truncate to integer', ret: 'i32' },
    { label: 'to_f32()', insert: 'to_f32()', kind: 'method', detail: 'f32 · convert to float', ret: 'f32' },
    { label: 'abs()', insert: 'abs()', kind: 'method', detail: 'Fixed · absolute value', ret: 'Fixed' },
    { label: 'clamp(min, max)', insert: 'clamp(Fixed::ZERO, Fixed::ONE)', kind: 'method', detail: 'Fixed · clamp range', ret: 'Fixed' },
    { label: 'min(other)', insert: 'min()', kind: 'method', detail: 'Fixed · minimum', ret: 'Fixed' },
    { label: 'max(other)', insert: 'max()', kind: 'method', detail: 'Fixed · maximum', ret: 'Fixed' },
  ],
  Numeric: [
    { label: 'clamp(min, max)', insert: 'clamp(0, 100)', kind: 'method', detail: 'Clamp range', ret: 'i32' },
    { label: 'min(other)', insert: 'min()', kind: 'method', detail: 'Minimum', ret: 'i32' },
    { label: 'max(other)', insert: 'max()', kind: 'method', detail: 'Maximum', ret: 'i32' },
    { label: 'abs()', insert: 'abs()', kind: 'method', detail: 'Absolute value', ret: 'i32' },
    { label: 'saturating_add(rhs)', insert: 'saturating_add(1)', kind: 'method', detail: 'Saturating addition', ret: 'i32' },
    { label: 'saturating_sub(rhs)', insert: 'saturating_sub(1)', kind: 'method', detail: 'Saturating subtraction', ret: 'i32' },
    { label: 'rem_euclid(rhs)', insert: 'rem_euclid()', kind: 'method', detail: 'Euclidean remainder', ret: 'i32' },
  ],
};

const NUMERIC_TYPES = new Set(['i8', 'i16', 'i32', 'i64', 'isize', 'u8', 'u16', 'u32', 'u64', 'usize', 'f32', 'f64']);

function findMatchingDelim(src, openIdx, openCh, closeCh) {
  let depth = 0;
  let inStr = false;
  for (let i = openIdx; i < src.length; i++) {
    const c = src[i];
    const c2 = src[i + 1];
    if (!inStr && c === '/' && c2 === '/') {
      while (i < src.length && src[i] !== '\n') i++;
      continue;
    }
    if (!inStr && c === '/' && c2 === '*') {
      i += 2;
      while (i < src.length && !(src[i] === '*' && src[i + 1] === '/')) i++;
      i++;
      continue;
    }
    if (c === '"' && src[i - 1] !== '\\') {
      inStr = !inStr;
      continue;
    }
    if (inStr) continue;
    if (c === openCh) depth++;
    else if (c === closeCh) {
      depth--;
      if (depth === 0) return i;
    }
  }
  return src.length - 1;
}

function findMatchingBrace(src, openIdx) {
  return findMatchingDelim(src, openIdx, '{', '}');
}

function findMatchingParen(src, openIdx) {
  return findMatchingDelim(src, openIdx, '(', ')');
}

function normalizeRustType(raw) {
  if (!raw) return '';
  let t = raw.trim();
  const modelOwned = t.match(/^model!\s*\(\s*(?:owned\s+)?([A-Za-z_]\w*)\s*\)$/);
  if (modelOwned) return modelOwned[1];
  const resRole = t.match(/^res!\s*\(\s*(?:mut\s+)?([A-Za-z_]\w*)\s*\)$/);
  if (resRole) return resRole[1];
  if (/^commands!\s*\(/.test(t)) return 'Commands';
  if (/^entity!\s*\(/.test(t)) return 'Entity';
  if (/^motion!\s*\(/.test(t)) return 'Fixed';
  if (/^query!\s*\(/.test(t)) return 'Query';
  t = t.replace(/^&(?:mut\s+)?/, '').replace(/<[^>]*>$/, '').trim();
  return t;
}

function splitTopLevelParams(paramStr) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < paramStr.length; i++) {
    const c = paramStr[i];
    if (c === '(' || c === '<' || c === '[' || c === '{') depth++;
    else if (c === ')' || c === '>' || c === ']' || c === '}') depth = Math.max(0, depth - 1);
    else if (c === ',' && depth === 0) {
      parts.push(paramStr.slice(start, i).trim());
      start = i + 1;
    }
  }
  const tail = paramStr.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

function parseStructSchemas(source) {
  const structs = new Map();
  const structRe = /((?:#\[[^\]]*\]\s*)*)(?:pub\s+)?struct\s+([A-Za-z_]\w*)\s*\{/g;
  let m;
  while ((m = structRe.exec(source))) {
    const attrs = m[1] || '';
    const name = m[2];
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBrace(source, openIdx);
    const body = source.slice(openIdx + 1, closeIdx);
    const isModel = /#\[model\b/.test(attrs);
    const isComponent = /#\[component\b/.test(attrs);
    const fields = [];
    const fieldRe = /((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?([a-z_]\w*)\s*:\s*([^,\n}]+)/g;
    let fm;
    while ((fm = fieldRe.exec(body))) {
      const fAttrs = fm[1] || '';
      const fName = fm[2];
      const rawType = fm[3].trim();
      const observed = /#\[observe\b/.test(fAttrs);
      const ownedModel = /model!\s*\(\s*owned\s+([A-Za-z_]\w*)\s*\)/.exec(rawType);
      fields.push({
        name: fName,
        rawType,
        type: normalizeRustType(rawType),
        observed,
        ownedModel: ownedModel ? ownedModel[1] : null,
      });
    }
    structs.set(name, { name, isModel, isComponent, fields, methods: [], assocFns: [] });
  }
  return structs;
}

function parseImplBlocks(source, structs) {
  const implSpans = [];
  const implRe = /(?:#\[[^\]]*\]\s*)*impl(?:<[^>]*>)?\s+([A-Za-z_]\w*)\s*\{/g;
  let m;
  while ((m = implRe.exec(source))) {
    const typeName = m[1];
    const openIdx = m.index + m[0].length - 1;
    const closeIdx = findMatchingBrace(source, openIdx);
    const body = source.slice(openIdx + 1, closeIdx);
    implSpans.push({ typeName, start: openIdx, end: closeIdx });
    let schema = structs.get(typeName);
    if (!schema) {
      schema = { name: typeName, isModel: false, isComponent: false, fields: [], methods: [], assocFns: [] };
      structs.set(typeName, schema);
    }
    const fnRe = /(?:pub(?:\([^)]*\))?\s+)?fn\s+([a-z_]\w*)\s*\(/g;
    let fm;
    while ((fm = fnRe.exec(body))) {
      const fnName = fm[1];
      const openParen = fm.index + fm[0].length - 1;
      const closeParen = findMatchingParen(body, openParen);
      const paramsRaw = body.slice(openParen + 1, closeParen).trim();
      const afterParen = body.slice(closeParen + 1);
      const retMatch = afterParen.match(/^\s*->\s*([^{\n;]+)/);
      const retType = normalizeRustType(retMatch ? retMatch[1] : '');
      const params = splitTopLevelParams(paramsRaw);
      const firstParam = params[0] || '';
      const isSelfMethod = /^&(?:mut\s+)?self\b|^mut\s+self\b|^self\b/.test(firstParam);
      if (isSelfMethod) {
        const extraArgs = params.slice(1);
        const hasArgs = extraArgs.length > 0;
        schema.methods.push({
          name: fnName,
          hasArgs,
          argsSummary: extraArgs.map(a => a.split(':')[0].trim()).join(', '),
          ret: retType || '()',
          isMut: /&mut\s+self/.test(firstParam),
        });
      } else {
        const hasArgs = params.length > 0;
        schema.assocFns.push({
          name: fnName,
          hasArgs,
          ret: retType || typeName,
        });
      }
    }
  }
  return implSpans;
}

function resolveExprType(expr, scope) {
  const cleaned = (expr || '').trim().replace(/^&(?:mut\s+)?/, '');
  if (!cleaned) return null;

  // Numeric/bool/string literals
  if (cleaned === 'true' || cleaned === 'false') return 'bool';
  if (/^-?\d+\.\d+$/.test(cleaned)) return 'f32';
  if (/^-?\d+$/.test(cleaned)) return 'i32';
  if (/^"/.test(cleaned)) return '&str';

  // Scoped constructor / enum `ColorToken::Primary` or `Fixed::from_int(...)`
  const scoped = cleaned.match(/^([A-Z][A-Za-z0-9_]*)::/);
  if (scoped) return scoped[1];

  // Split chained dot access: e.g. `state.launcher().volume()` or `self.launcher`
  const parts = [];
  let cur = '';
  let parenDepth = 0;
  for (let i = 0; i < cleaned.length; i++) {
    const c = cleaned[i];
    if (c === '(') parenDepth++;
    else if (c === ')') parenDepth = Math.max(0, parenDepth - 1);
    if (c === '.' && parenDepth === 0) {
      if (cur.trim()) parts.push(cur.trim());
      cur = '';
    } else {
      cur += c;
    }
  }
  if (cur.trim()) parts.push(cur.trim());
  if (!parts.length) return null;

  const headName = parts[0].replace(/\(.*\)$/, '').trim();
  let currentType = null;
  let isModelHandle = false;

  if (headName === 'self' && scope.enclosingImpl) {
    currentType = scope.enclosingImpl;
  } else if (scope.locals.has(headName)) {
    const loc = scope.locals.get(headName);
    currentType = loc.type;
    isModelHandle = Boolean(loc.isModel);
  } else if (scope.freeFns.has(headName)) {
    currentType = scope.freeFns.get(headName).ret;
  } else if (scope.consts.has(headName)) {
    currentType = scope.consts.get(headName).type;
  }
  if (!currentType) return null;

  for (let i = 1; i < parts.length; i++) {
    const seg = parts[i];
    const isCall = /\)$/.test(seg);
    const memberName = seg.replace(/\(.*\)$/, '').trim();
    const schema = scope.structs.get(currentType);
    if (schema) {
      if (isCall) {
        const meth = schema.methods.find(m => m.name === memberName);
        if (meth && meth.ret && meth.ret !== '()') {
          currentType = meth.ret;
          isModelHandle = Boolean(scope.structs.get(currentType)?.isModel);
          continue;
        }
        const fld = schema.fields.find(f => f.name === memberName && (f.observed || f.ownedModel || schema.isModel));
        if (fld) {
          currentType = fld.ownedModel || fld.type;
          isModelHandle = Boolean(fld.ownedModel || scope.structs.get(currentType)?.isModel);
          continue;
        }
      } else {
        const fld = schema.fields.find(f => f.name === memberName);
        if (fld) {
          currentType = fld.ownedModel || fld.type;
          isModelHandle = Boolean(fld.ownedModel);
          continue;
        }
      }
    }
    if (currentType.startsWith('Event:')) {
      const evMembers = EVENT_MEMBERS[currentType.slice(6)] || [];
      const em = evMembers.find(e => e.label === memberName);
      if (em?.type) {
        currentType = em.type;
        continue;
      }
    }
    return null;
  }

  return { type: currentType, isModel: isModelHandle };
}

/**
 * Analyze Rust + MirUI declarations and active lexical scope at `cursor` offset.
 */
export function analyzeMirvmScope(source, cursor = source.length) {
  const enums = new Map();
  const enumRe = /\benum\s+([A-Za-z_]\w*)\s*\{([^}]*)\}/g;
  let m;
  while ((m = enumRe.exec(source))) {
    const variants = [...m[2].matchAll(/\b([A-Z][A-Za-z0-9_]*)\b/g)].map(v => v[1]);
    if (variants.length) enums.set(m[1], [...new Set(variants)]);
  }

  const structs = parseStructSchemas(source);
  const implSpans = parseImplBlocks(source, structs);

  const consts = new Map();
  for (const c of source.matchAll(/\bconst\s+([A-Z][A-Z0-9_]*)\s*:\s*([^=;\n]+)/g)) {
    consts.set(c[1], {
      label: c[1],
      insert: c[1],
      kind: 'const',
      type: normalizeRustType(c[2]),
      detail: `const · ${normalizeRustType(c[2]) || 'Local preset'}`,
    });
  }

  const freeFns = new Map();
  const freeFnRe = /(?:^|\n)\s*(?:pub(?:\([^)]*\))?\s+)?fn\s+([a-z_]\w*)\s*\(/g;
  while ((m = freeFnRe.exec(source))) {
    const name = m[1];
    const openParen = m.index + m[0].length - 1;
    const closeParen = findMatchingParen(source, openParen);
    const params = splitTopLevelParams(source.slice(openParen + 1, closeParen).trim());
    const hasArgs = params.length > 0;
    const retMatch = source.slice(closeParen + 1).match(/^\s*->\s*([^{\n;]+)/);
    const ret = normalizeRustType(retMatch ? retMatch[1] : '');
    freeFns.set(name, {
      label: hasArgs ? `${name}(...)` : `${name}()`,
      insert: `${name}()`,
      kind: 'fn',
      ret: ret || '()',
      detail: ret ? `fn -> ${ret}` : 'Local fn',
    });
  }

  // Determine enclosing impl block at cursor
  const enclosingImpl = implSpans.find(sp => cursor > sp.start && cursor <= sp.end)?.typeName || null;

  // Walk lexical blocks up to `cursor` to collect live local variables, params, walk vars, and `on Event` bindings
  const before = source.slice(0, cursor);
  const scopeStack = [{ vars: new Map(), eventName: null }];

  const addVar = (name, info) => {
    if (!name || name === '_' || RUST_AND_DSL_KEYWORDS.has(name)) return;
    scopeStack[scopeStack.length - 1].vars.set(name, info);
  };

  const buildCurrentLocals = () => {
    const merged = new Map();
    for (const frame of scopeStack) {
      for (const [k, v] of frame.vars) merged.set(k, v);
    }
    return merged;
  };

  let inStr = false;
  let i = 0;
  let pendingBlockBindings = [];
  let pendingEvent = null;

  const tempScope = {
    structs,
    enums,
    consts,
    freeFns,
    enclosingImpl,
    get locals() {
      return buildCurrentLocals();
    },
  };

  while (i < before.length) {
    const c = before[i];
    const c2 = before[i + 1];
    if (!inStr && c === '/' && c2 === '/') {
      while (i < before.length && before[i] !== '\n') i++;
      continue;
    }
    if (!inStr && c === '/' && c2 === '*') {
      i += 2;
      while (i < before.length && !(before[i] === '*' && before[i + 1] === '/')) i++;
      i += 2;
      continue;
    }
    if (c === '"' && before[i - 1] !== '\\') {
      inStr = !inStr;
      i++;
      continue;
    }
    if (inStr) {
      i++;
      continue;
    }

    if (c === '{') {
      const frame = { vars: new Map(), eventName: pendingEvent };
      for (const [k, v] of pendingBlockBindings) frame.vars.set(k, v);
      if (pendingEvent) {
        frame.vars.set('event', {
          name: 'event',
          type: `Event:${pendingEvent}`,
          detail: `on ${pendingEvent} event`,
          isModel: false,
        });
      }
      pendingBlockBindings = [];
      pendingEvent = null;
      scopeStack.push(frame);
      i++;
      continue;
    }
    if (c === '}') {
      if (scopeStack.length > 1) scopeStack.pop();
      i++;
      continue;
    }

    // Check keywords starting at word boundary
    if (/[A-Za-z_]/.test(c) && (i === 0 || !/[A-Za-z0-9_]/.test(before[i - 1]))) {
      const rest = before.slice(i);

      // 1. `fn name(params...)` (balanced parens so `state: model!(Telemetry)` parses intact!)
      const fnM = rest.match(/^fn\s+[a-z_]\w*\s*\(/);
      if (fnM) {
        pendingBlockBindings = [];
        const openParen = i + fnM[0].length - 1;
        const closeParen = findMatchingParen(before, openParen);
        const paramSlice = before.slice(openParen + 1, closeParen);
        const params = splitTopLevelParams(paramSlice);
        for (const p of params) {
          if (/^&(?:mut\s+)?self\b|^mut\s+self\b|^self\b/.test(p)) {
            if (enclosingImpl) {
              pendingBlockBindings.push([
                'self',
                { name: 'self', type: enclosingImpl, detail: `self (${enclosingImpl})`, isModel: false, isSelf: true },
              ]);
            }
            continue;
          }
          const pm = p.match(/^(?:mut\s+)?([a-z_]\w*)\s*:\s*(.+)$/);
          if (pm) {
            const pName = pm[1];
            const rawTy = pm[2].trim();
            const isModel = /^model!\s*\(/.test(rawTy);
            const normTy = normalizeRustType(rawTy);
            pendingBlockBindings.push([
              pName,
              {
                name: pName,
                type: normTy,
                detail: isModel ? `model!(${normTy})` : `param · ${normTy}`,
                isModel,
              },
            ]);
          }
        }
        i = Math.max(i + fnM[0].length, closeParen + 1);
        continue;
      }

      // 2. `let [mut] name [: Type] = rhs;`
      const letM = rest.match(/^let\s+(?:mut\s+)?([a-z_]\w*)(?:\s*:\s*([^=;\n]+))?(?:\s*=\s*([^;\n]+))?/);
      if (letM) {
        const varName = letM[1];
        const explicitRaw = letM[2]?.trim() || '';
        const rhs = letM[3]?.trim() || '';
        let type = normalizeRustType(explicitRaw);
        let isModel = /^model!\s*\(/.test(explicitRaw);
        if (!type && rhs) {
          const inferred = resolveExprType(rhs, tempScope);
          if (typeof inferred === 'string') {
            type = inferred;
          } else if (inferred?.type) {
            type = inferred.type;
            isModel = Boolean(inferred.isModel);
          }
        }
        addVar(varName, {
          name: varName,
          type: type || 'local',
          detail: type ? `let · ${type}` : 'local variable',
          isModel,
        });
        i += letM[0].length;
        continue;
      }

      // 3. `walk <expr> with <ident>`
      const walkM = rest.match(/^walk\s+[^\{;\n]+?\bwith\s+([a-z_]\w*)/);
      if (walkM) {
        pendingBlockBindings.push([
          walkM[1],
          { name: walkM[1], type: 'usize', detail: 'walk index · usize', isModel: false },
        ]);
        i += walkM[0].length;
        continue;
      }

      // 4. `for <ident> in <expr>`
      const forM = rest.match(/^for\s+([a-z_]\w*)\s+in\b/);
      if (forM) {
        pendingBlockBindings.push([
          forM[1],
          { name: forM[1], type: 'i32', detail: 'for loop var', isModel: false },
        ]);
        i += forM[0].length;
        continue;
      }

      // 5. `if let Some(ident) = ...`
      const ifLetM = rest.match(/^if\s+let\s+(?:Some|Ok)\(\s*(?:mut\s+)?([a-z_]\w*)\s*\)/);
      if (ifLetM) {
        pendingBlockBindings.push([
          ifLetM[1],
          { name: ifLetM[1], type: 'local', detail: 'if let binding', isModel: false },
        ]);
        i += ifLetM[0].length;
        continue;
      }

      // 6. `on <EventName>`
      const onM = rest.match(/^on\s+([A-Z][A-Za-z0-9_]*)\b/);
      if (onM) {
        pendingEvent = onM[1];
        i += onM[0].length;
        continue;
      }
    }

    // 7. Closure `|a, b| {`
    if (c === '|' && before[i - 1] !== '|' && before[i + 1] !== '|') {
      const clM = before.slice(i).match(/^\|([a-zA-Z0-9_,\s:]+)\|\s*(?=\{)/);
      if (clM) {
        for (const p of splitTopLevelParams(clM[1])) {
          const pm = p.match(/^(?:mut\s+)?([a-z_]\w*)(?:\s*:\s*(.+))?$/);
          if (pm) {
            const ty = normalizeRustType(pm[2] || '') || 'local';
            pendingBlockBindings.push([
              pm[1],
              { name: pm[1], type: ty, detail: `closure · ${ty}`, isModel: false },
            ]);
          }
        }
        i += clM[0].length;
        continue;
      }
    }

    i++;
  }

  const locals = buildCurrentLocals();

  // Build fallback flat method list for unresolved receivers
  const allMethods = [];
  const seenFlat = new Set();
  for (const schema of structs.values()) {
    for (const meth of schema.methods) {
      const label = meth.hasArgs ? `${meth.name}(...)` : `${meth.name}()`;
      if (seenFlat.has(label)) continue;
      seenFlat.add(label);
      allMethods.push({
        label,
        insert: `${meth.name}()`,
        kind: 'method',
        detail: `${schema.name}::${meth.name}${meth.ret && meth.ret !== '()' ? ` -> ${meth.ret}` : ''}`,
      });
    }
    for (const fld of schema.fields) {
      if (!fld.observed && !fld.ownedModel) continue;
      const label = `${fld.name}()`;
      if (seenFlat.has(label)) continue;
      seenFlat.add(label);
      allMethods.push({
        label,
        insert: `${fld.name}()`,
        kind: 'getter',
        detail: `${schema.name} · ${fld.ownedModel || fld.type}`,
      });
    }
  }

  return {
    enums,
    structs,
    consts,
    freeFns,
    locals,
    enclosingImpl,
    methods: allMethods,
  };
}

function membersForResolvedType(resolved, receiverExpr, scope) {
  if (!resolved) return null;
  const typeName = typeof resolved === 'string' ? resolved : resolved.type;
  const isSelf = receiverExpr.trim() === 'self';

  if (typeName.startsWith('Event:')) {
    return EVENT_MEMBERS[typeName.slice(6)] || [];
  }
  if (BUILTIN_TYPE_MEMBERS[typeName]) {
    return BUILTIN_TYPE_MEMBERS[typeName];
  }
  if (NUMERIC_TYPES.has(typeName)) {
    return BUILTIN_TYPE_MEMBERS.Numeric;
  }

  const schema = scope.structs.get(typeName);
  if (!schema) return null;

  const out = [];
  const seen = new Set();

  if (isSelf || !schema.isModel) {
    // Inside `impl Model` (`self.`) or on a plain/component struct, expose raw fields!
    for (const f of schema.fields) {
      if (seen.has(f.name)) continue;
      seen.add(f.name);
      out.push({
        label: f.name,
        insert: f.name,
        kind: 'field',
        detail: `${schema.name}.${f.name}: ${f.ownedModel ? `owned ${f.ownedModel}` : f.type}`,
      });
    }
  }

  if (schema.isModel && !isSelf) {
    // On a `model!(M)` handle, expose observed getters & owned sub-model getters (`field()`)
    for (const f of schema.fields) {
      if (!f.observed && !f.ownedModel) continue;
      const label = `${f.name}()`;
      if (seen.has(label)) continue;
      seen.add(label);
      out.push({
        label,
        insert: `${f.name}()`,
        kind: 'getter',
        detail: f.ownedModel ? `owned model -> ${f.ownedModel}` : `observed -> ${f.type}`,
      });
    }
  }

  for (const meth of schema.methods) {
    const label = meth.hasArgs ? `${meth.name}(...)` : `${meth.name}()`;
    if (seen.has(label)) continue;
    seen.add(label);
    out.push({
      label,
      insert: `${meth.name}()`,
      kind: 'method',
      detail: `${schema.name}${meth.argsSummary ? `(${meth.argsSummary})` : '()'} -> ${meth.ret}`,
    });
  }

  return out;
}

/**
 * Compute contextual completions at `cursor` offset inside `source`.
 * Returns `{ from, to, items }` or `null` when nothing applies.
 */
export function getMirvmCompletions(source, cursor, force = false) {
  const before = source.slice(0, cursor);
  const scope = analyzeMirvmScope(source, cursor);

  // 1. Scoped `Type::prefix`
  const scopeMatch = before.match(/([A-Za-z_]\w*)::([A-Za-z0-9_]*)$/);
  if (scopeMatch) {
    const [, scopeName, prefix] = scopeMatch;
    const lower = prefix.toLowerCase();
    let candidates = SCOPED_MEMBERS[scopeName]
      || (scope.enums.get(scopeName)?.map(v => ({
        label: v,
        insert: v,
        kind: 'enum',
        detail: scopeName,
      })) ?? null);
    if (!candidates && scope.structs.has(scopeName)) {
      const schema = scope.structs.get(scopeName);
      candidates = schema.assocFns.map(f => ({
        label: f.hasArgs ? `${f.name}(...)` : `${f.name}()`,
        insert: `${f.name}()`,
        kind: 'fn',
        detail: `${scopeName}::${f.name} -> ${f.ret}`,
      }));
    }
    const items = (candidates || [])
      .filter(item => item.label.toLowerCase().startsWith(lower))
      .slice(0, 12);
    if (!items.length) return null;
    return { from: cursor - prefix.length, to: cursor, items };
  }

  // 2. Member `expr.prefix` (supports chained expressions like `state.launcher().`, `self.`, `event.`)
  const dotMatch = before.match(/([A-Za-z_][A-Za-z0-9_()]*(?:\.[A-Za-z_][A-Za-z0-9_()]*)*)\.([A-Za-z0-9_]*)$/);
  if (dotMatch) {
    const [, receiverExpr, prefix] = dotMatch;
    const lower = prefix.toLowerCase();
    const resolved = resolveExprType(receiverExpr, scope);
    const typedMembers = membersForResolvedType(resolved, receiverExpr, scope);
    const candidates = typedMembers && typedMembers.length
      ? typedMembers
      : [...scope.methods, ...BUILTIN_TYPE_MEMBERS.Numeric];
    const items = candidates
      .filter(item => item.label.toLowerCase().startsWith(lower))
      .slice(0, 14);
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
      .slice(0, 10);
    if (!items.length) return null;
    return { from: cursor - prefix.length, to: cursor, items };
  }

  // 4. General identifier / local variable / keyword / widget / prop
  const wordMatch = before.match(/([A-Za-z_][A-Za-z0-9_]*)$/);
  const prefix = wordMatch ? wordMatch[1] : '';
  if (!force && prefix.length < 2) return null;

  const lower = prefix.toLowerCase();
  const localVarItems = [...scope.locals.values()].map(v => ({
    label: v.name,
    insert: v.name,
    kind: 'local',
    detail: v.detail,
  }));
  const localFnItems = [...scope.freeFns.values()];
  const constItems = [...scope.consts.values()];
  const enumItems = [...scope.enums.keys()].map(name => ({
    label: name,
    insert: `${name}::`,
    kind: 'enum',
    detail: 'Local enum',
  }));
  const structItems = [...scope.structs.values()].map(s => ({
    label: s.name,
    insert: s.name,
    kind: 'type',
    detail: s.isModel ? 'Local #[model]' : (s.isComponent ? 'Local #[component]' : 'Local struct'),
  }));
  const pool = [
    ...localVarItems,
    ...constItems,
    ...localFnItems,
    ...enumItems,
    ...structItems,
    ...GENERAL_COMPLETIONS,
  ];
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
  const kindRank = k => (k === 'local' ? 0 : k === 'keyword' ? 1 : k === 'const' || k === 'fn' ? 2 : 3);
  items.sort((a, b) => {
    const aStarts = a.label.toLowerCase().startsWith(lower) ? 0 : 1;
    const bStarts = b.label.toLowerCase().startsWith(lower) ? 0 : 1;
    if (aStarts !== bStarts) return aStarts - bStarts;
    const aExact = a.label.toLowerCase() === lower ? 0 : 1;
    const bExact = b.label.toLowerCase() === lower ? 0 : 1;
    if (aExact !== bExact) return aExact - bExact;
    const kr = kindRank(a.kind) - kindRank(b.kind);
    if (kr !== 0) return kr;
    return a.label.localeCompare(b.label);
  });
  const top = items.slice(0, 14);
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
