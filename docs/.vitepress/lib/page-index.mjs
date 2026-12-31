import { readdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { parse } from 'parse5';
import { pageKey, versionBase } from './versions.mjs';

function buildLlmsTxt(base, context) {
  const origin = 'https://mirui.rs' + base;
  return `# Mirui (${context.version === 'dev' ? 'development' : 'v' + context.version}, crate ${context.crateVersion})

> Possibly the most elegant declarative embedded graphics library in Rust.
> \`no_std\` + \`alloc\`, ECS-driven scene graph, reactive \`#[model]\` bindings, spring/tween motion, shaped bidirectional & path typography, and pluggable backends (software framebuffer & band strips, SDL2 CPU/GPU, WGPU, softbuffer, Web Canvas, Linux DRM/fbdev, NuttX, and terminal TUI).

- Repository: https://github.com/W-Mai/mirui (commit \`${context.source}\`)
- Live Gallery: https://mirui.rs/
- API Reference: https://docs.rs/mirui

## Authoring Cheat Sheet (Macros & Contracts)

- **\`#[model]\` / \`#[observe]\` / \`#[persist]\`**:
  Declare reactive application state on structs and \`impl\` blocks. Observed fields generate getter methods (\`task.done()\`). Always call the getter inside \`\${...}\` so the reactive scope records the dependency. Model methods return owned values.
- **\`#[compose]\` & \`ui! { ... }\`**:
  Prepare stack-held UI compositions using \`Row\`, \`Column\`, \`Stack\`, \`Grid\`, \`Spacer\`, \`Scroll\`, and \`View\`. Use \`frame: 24\` / \`frame: (w, h)\`, \`Dimension::FULL\`, \`100.pct()\` / \`24.px()\` / \`1.em()\`, \`Padding::hv(h, v)\`, integer \`grow: 1\` / \`shrink: 0\`, responsive \`@width\` (self) / \`@parent.width\` / \`@id(name).width\`, \`Track\` columns, \`DisplayContour\` / \`FollowContour\`, and zero-allocation preset tuples \`style: (StylePreset::EXPAND, CARD)\`. Pass reactive inputs with \`prop!(T)\` and models with \`model!(T)\`. Key dynamic lists with \`walk \${ list.entries() } with row by row.0 { ... }\`.
- **\`#[event]\`**:
  Define typed event callbacks (\`on Tap(my_event::callback(arg, model))\`). Parameters can request \`event!(Tap)\`, \`entity!()\`, \`model!(T)\`, \`res!(T)\`, \`query!(...)\`, and \`commands!()\`.
- **\`#[animate(component = ...)]\` & \`FollowBounds\`**:
  Drive smooth transitions from ECS systems or attach \`FollowBounds::new(id("target")).with_transition(INTERACTIVE.into())\` to let a view chase another widget's layout bounds.
- **\`#[component]\` & \`#[view(component = ...)]\`**:
  Extend \`ui!\` with custom widgets that emit \`DrawCommand::Fill\`, \`DrawCommand::FillPath\`, or \`DrawCommand::StrokePath\` against \`paint.rect()\`, and supply custom intrinsic measurement via \`View::with_intrinsic_size(|ctx: &IntrinsicSizeCtx<'_>| ...)\`.

## Tutorial (7 Runnable Checkpoints)

- [Overview (EN)](${origin}en/learn/): Build a complete task list from a bare window to WebAssembly.
- [亲手写一个任务清单 (ZH)](${origin}zh/learn/): 七章互动课程。
- [01 · Open a window](${origin}en/learn/window.html) / [打开窗口](${origin}zh/learn/window.html)
- [02 · Complete a task](${origin}en/learn/state.html) / [点亮第一枚勾选框](${origin}zh/learn/state.html)
- [03 · Add, remove, and filter](${origin}en/learn/collections.html) / [增删与筛选列表](${origin}zh/learn/collections.html)
- [04 · Reuse components and styles](${origin}en/learn/components.html) / [提炼组件与样式表](${origin}zh/learn/components.html)
- [05 · Give the interface motion](${origin}en/learn/motion.html) / [注入物理动效](${origin}zh/learn/motion.html)
- [06 · Save and restore the list](${origin}en/learn/storage.html) / [断电与重开之后](${origin}zh/learn/storage.html)
- [07 · Run it in the browser](${origin}en/learn/web.html) / [编译进浏览器画布](${origin}zh/learn/web.html)

## Common Patterns & Interface Guides

- [Common Patterns (EN)](${origin}en/learn/recipes.html) / [常用界面写法 (ZH)](${origin}zh/learn/recipes.html): Live examples for reactive thresholds, flex sizing, spring FollowBounds, custom vector views, curve text, and scrolling.
- [Quickstart & Targets](${origin}en/quickstart.html) / [环境搭建与多端工程](${origin}zh/quickstart.html): Toolchain setup for desktop SDL, ESP32-C3, Android, iOS, and multi-target workspaces.
- [Built-in Widgets](${origin}en/widgets.html) / [内置控件总览](${origin}zh/widgets.html): Layout containers (\`Grid\`, \`Track\`, \`SplitPane\`), \`Text\`, \`Icon\`, \`Image\`, \`ProgressBar\`, \`Button\`, \`Switch\`, \`Checkbox\`, \`Slider\`, \`NumberInput\`, \`Select\`, \`ColorPicker\`, \`Disclosure\`, \`Tooltip\`, \`Dialog\`, \`FloatingPanel\`, \`ContextMenu\`, \`TextInput\`, \`CodeEditor\`, \`TabBar\`, \`LazyList\`, \`Table\`, \`Popover\`, \`Scrollbar\`, \`Divider\`, \`Spinner\`, \`HelpBar\`, \`TreeGuides\`, \`ListSelection\`, \`Canvas\`, and standalone \`mirui-asset-viewport\`.
- [Reactive State & Styles](${origin}en/state-management.html) / [响应式状态与样式](${origin}zh/state-management.html): Models, \`Signal<T>\`, \`Computed<T>\`, \`StyleSheetPlugin\`, and flush boundaries.
- [Composition, Roles & Views](${origin}en/composition.html) / [组合、角色与自定义视图](${origin}zh/composition.html): \`#[compose]\`, \`Grid\` / \`Track\`, \`@width\` / \`@parent\`, \`DimensionExt\`, \`prop!(T)\`, \`res!(T)\`, \`#[system]\`, \`#[view]\`, and \`ui!(compose Name)\` niches.
- [Model Collections](${origin}en/model-collections.html) / [有界列表与键值复用](${origin}zh/model-collections.html): Bounded \`ModelList\`, \`ModelMap\`, \`ModelSet\`, and stable \`ModelItemId\` keys.
- [Events & Callbacks](${origin}en/events.html) / [手势识别与事件回调](${origin}zh/events.html): Gesture recognition, bubbling, \`FileDrop\`, \`WindowChrome\` / \`WindowControl\` / \`CursorIcon\`, and \`#[event]\` handlers.
- [Navigation & Motion](${origin}en/navigation.html) / [页面导航与物理动效](${origin}zh/navigation.html): \`FollowBounds\`, \`NavigationStack\`, \`PageView\`, springs, and tweens.
- [Scrolling](${origin}en/scrolling.html) / [滚动容器与惯性控制](${origin}zh/scrolling.html): \`ScrollOffset\`, \`ScrollConfig\`, \`DisplayContour\` / \`FollowContour\`, momentum, physical-pixel quantization, and nested scrollers.
- [Theming & I18n](${origin}en/theming-i18n.html) / [主题色板与国际化](${origin}zh/theming-i18n.html): Default \`ThemeSource::system()\`, \`ColorScheme\`, OS window chrome sync, \`Theme\`, \`ColorToken\`, automatic \`WidgetState\` overlays, and static \`I18n\` / \`Locale\` switching.

## Views, Typography, Assets & Backends

- [Building Custom Widgets](${origin}en/widget-events.html) / [自定义控件与绘制](${origin}zh/widget-events.html): Custom \`#[view]\` descriptors, input delivery, and \`TextDocument\` / \`TextEditing\` internals.
- [Effects, Blur & 3D](${origin}en/effects-3d.html) / [视觉特效与 3D 变换](${origin}zh/effects-3d.html): \`BackgroundBlur\`, \`DropShadow\`, \`DropGlow\`, \`OffscreenRender\`, \`MirrorOf\`, \`TemporalMix\`, and \`WidgetTransform3D\`.
- [Vector Drawing & Icons](${origin}en/vector-drawing.html) / [矢量绘制与图标](${origin}zh/vector-drawing.html): Compile-time \`path!\`, \`Paint\` gradients, \`FillRule\`, \`StrokePath\`, clip stacks, and \`Icon\`.
- [Typography](${origin}en/typography.html) / [字体栈与曲线排字](${origin}zh/typography.html): Shaped text, \`FontToken::FALLBACK\`, bidirectional scripts, and text along Bézier paths (\`TextPath\`).
- [Text Editing](${origin}en/text-editing.html) / [文本编辑与输入法](${origin}zh/text-editing.html): Custom text editors, selection geometry, and IME commit handling.
- [Clipboard](${origin}en/clipboard.html) / [跨平台剪贴板](${origin}zh/clipboard.html): Cross-platform clipboard integration.
- [Resources](${origin}en/resources.html) / [静态与托管资源池](${origin}zh/resources.html): \`ResourceManager\`, static/factory entries, and bounded caches.
- [MIRX Media Assets](${origin}en/mirx-media.html) / [MIRX 媒体资产与编解码](${origin}zh/mirx-media.html): Checked \`IMAGE\`, \`FONT\`, and \`FRAMES\` containers, \`gen-mirx\`, \`DecodeRequest\`, and zero-allocation playback.
- [Dynamic Modules (\`mirvm\` & \`mircc\`)](${origin}en/dynamic-modules.html) / [动态模块（\`mirvm\` 与 \`mircc\`）](${origin}zh/dynamic-modules.html): Dual-mode Rust DSL compilation, \`ModulePackage\` co-packaged assets, atomic hot-reload, sandboxed \`CapabilityMask\` verification, and live WASM playground.
- [2.5D Sprite Stack](${origin}en/sprite-stack.html) / [2.5D 堆叠精灵扩展](${origin}zh/sprite-stack.html): Layered MIRX atlases, procedural \`SolidStack\`, \`StackViewport\`, and \`SceneLayers::post_tile\`.
- [Audio & PCM Mixing](${origin}en/audio.html) / [音频系统与整数 PCM](${origin}zh/audio.html): \`AudioPlugin\`, static \`AudioBank\`, integer \`AudioMixer<V>\`, and SDL/Web/embedded sinks.
- [Shared Textures](${origin}en/shared-textures.html) / [跨线程纹理移交](${origin}zh/shared-textures.html): Cross-thread \`sync\` textures and device upload lifetimes.
- [Persistence](${origin}en/persistence.html) / [状态快照与自动落盘](${origin}zh/persistence.html): \`PersistencePlugin\`, \`#[persist]\`, and storage backends.
- [Porting Display & Input](${origin}en/porting.html) / [屏幕、输入与硬件加速移植](${origin}zh/porting.html): \`FramebufSurface\`, \`BandSurface\`, zero-copy \`PixelTransport\` DMA, custom \`Surface\` + \`FramebufferAccess\` / \`BandAccess\`, double-buffered mirroring & Age-2 ping-pong, touch/rotary/key input, \`compose_backend!\` 2D DMA engines, and \`no_std\` clocks/storage/audio.
- [Surface Sizing](${origin}en/surface-sizing.html) / [逻辑视口与缩放比](${origin}zh/surface-sizing.html): Logical viewports, HiDPI scale factors, and dynamic resizing.
- [Backend Targets](${origin}en/backend-targets.html) / [各平台后端实现](${origin}zh/backend-targets.html): Software rasterizer, SDL2, SDL-GPU, WGPU, Web Canvas, Linux DRM/fbdev, and NuttX.
- [Backend Fallback](${origin}en/backend-fallback.html) / [混合后端与软件回退](${origin}zh/backend-fallback.html): \`compose_backend!\`, partial damage redraws, and offscreen composition.
- [Terminal (TUI) Backend](${origin}en/tui-backend.html) / [终端 (TUI) 后端](${origin}zh/tui-backend.html): \`CrosstermSurface\`, \`MemoryTuiSurface\`, \`TuiRendererFactory\`, \`HalfBlock\`/\`Braille\`/\`Kitty\`/\`Sixel\` graphics, \`CellMetrics::Native\`, inline viewports, and CJK/Emoji width safety.
- [Timing Diagnostics](${origin}en/timing-diagnostics.html) / [帧耗时剖析与追踪](${origin}zh/timing-diagnostics.html): Frame-phase profiling with the \`perf\` feature.
- [Performance Tuning](${origin}en/tuning/) / [性能调优](${origin}zh/tuning/): Bottleneck diagnosis, domain guides ([UI, Layout & Rendering](${origin}en/tuning/ui-and-rendering.html), [Build, Memory & Bus](${origin}en/tuning/build-and-memory.html)), and chip/device recipes ([ESP32](${origin}en/tuning/esp32/) — [ESP32-S31](${origin}en/tuning/esp32/esp32-s31.html), [ESP32-S3](${origin}en/tuning/esp32/esp32-s3.html), [ESP32-C3](${origin}en/tuning/esp32/esp32-c3.html), [ARM Cortex-M](${origin}en/tuning/cortex-m.html), [Linux & RTOS](${origin}en/tuning/linux-rtos.html)).
- [Headless Testing & Simulation](${origin}en/testing.html) / [无头测试与输入仿真](${origin}zh/testing.html): \`App::headless\`, \`SimulatedInput\`, \`SimTimeline\`, \`App::snapshot\`, and \`App::snapshot_widget\`.
- [Automated Test Architecture](${origin}en/test-architecture.html) / [自动化测试架构与规范](${origin}zh/test-architecture.html): Four-layer test pyramid, zero-test \`src/\` rule, domain-grouped integration binaries, shared \`mirui-test-support\`, and \`cargo xtask ci test-layout\`.
- [Logging & Feature Flags](${origin}en/logging-features.html) / [日志系统与 Feature 裁剪](${origin}zh/logging-features.html): \`no_std\` logging sinks, compile-time \`log-max-level-*\` DCE, and Cargo feature footprint matrix.
- [CI Checks](${origin}en/ci.html) / [编译期契约与门禁](${origin}zh/ci.html): Compile-fail and architectural contract tests.
`;
}

export async function indexPages(directory, context) {
  const pages = {};
  const links = [];
  const base = versionBase(context.version);
  const origin = 'https://mirui.rs';
  await writeFile(join(directory, 'llms.txt'), buildLlmsTxt(base, context));
  const files = (await readdir(directory, { recursive: true })).sort();
  for (const file of files) {
    if (!file.endsWith('.html') || file === '404.html' || file.startsWith('play/') || file.startsWith('play-vm/')) continue;
    const ids = [];
    function visit(node) {
      const id = node.attrs?.find(attr => attr.name === 'id')?.value;
      if (id) ids.push(id);
      if (node.nodeName === 'a') {
        const href = node.attrs.find(attr => attr.name === 'href')?.value;
        if (href && href !== '#') links.push({ file, href });
      }
      for (const child of node.childNodes ?? []) visit(child);
    }
    visit(parse(await readFile(join(directory, file), 'utf8')));
    pages[pageKey(file)] = ids;
  }
  const broken = [];
  for (const { file, href } of links) {
    const target = new URL(href, origin + base + file);
    if (target.origin !== origin || !target.pathname.startsWith(base)) continue;
    const path = pageKey(decodeURI(target.pathname.slice(base.length)));
    const ids = pages[path] ?? pages[path + '.html'];
    const anchor = decodeURIComponent(target.hash.slice(1));
    if ((!ids && !files.includes(path)) || (ids && anchor && !ids.includes(anchor))) {
      broken.push(`${file}: ${href}`);
    }
  }
  if (broken.length) throw new Error('Broken documentation links:\n' + [...new Set(broken)].join('\n'));
  await writeFile(join(directory, 'page-index.json'), JSON.stringify({ ...context, pages }) + '\n');
}
