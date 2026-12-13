export const EXTRA_SPECS = {
  'audio-pipeline': {
    badge: 'BOUNDED AUDIO SUBSYSTEM',
    titleEn: 'Static scores, bounded command bus, and integer PCM synthesis',
    titleZh: '静态乐谱、有界命令总线与纯整数 PCM 混音',
    mode: 'pipeline',
    nodes: [
      { id: 'bank', tag: '01 · BANK', en: 'Static AudioBank', zh: '静态 AudioBank', sub: "&'static [AudioCue]" },
      { id: 'bus', tag: '02 · BUS', en: 'AudioPlugin + Handle', zh: 'AudioPlugin 与句柄', sub: 'AudioHandle::play' },
      { id: 'mixer', tag: '03 · MIXER', en: 'AudioMixer<V>', zh: '整数混音器', sub: 'Square · Tri · Noise' },
      { id: 'sink', tag: '04 · SINK', en: 'AudioSink Output', zh: '平台音频输出', sub: 'SDL · Web · I2S' },
    ],
    scenarios: [
      {
        en: 'Cue playback',
        zh: '播放音效 Cue',
        steps: [
          {
            node: 0,
            en: 'Declare `AudioCue` and `Score` tables in `static` memory (`AudioBank::new`) so audio assets stay in flash with zero heap allocation.',
            zh: '将 `AudioCue` 与 `Score` 乐谱表声明在 `static` 常量区（`AudioBank::new`），嵌入式端可直接驻留 Flash，零堆分配。',
            code: 'static BANK: AudioBank = AudioBank::new(CUES);',
            metric: '0 B heap · const Flash',
          },
          {
            node: 1,
            en: 'Event callbacks read `res!(optional AudioHandle)` and enqueue fixed-capacity commands without blocking the UI thread.',
            zh: '事件回调读取 `res!(optional AudioHandle)` 并写入固定容量命令环形队列，不阻塞 UI 渲染线程。',
            code: 'audio.play(CHIME); // bounded ring enqueue',
            metric: 'O(1) enqueue · 0 locks',
          },
          {
            node: 2,
            en: '`AudioMixer<V>` synthesizes Square, Triangle, and Noise voices using pure integer phase accumulators into `i16` PCM frames.',
            zh: '`AudioMixer<V>` 通过纯整数相位累加器合成方波、三角波与噪声声道，直接输出 `i16` PCM 帧。',
            code: 'mixer.fill_i16(&mut pcm_buf); // no f32/f64',
            metric: '0 FPU ops · i16 PCM',
          },
          {
            node: 3,
            en: 'Platform `AudioSink` feeds SDL2 on desktop, Web Audio in browsers (auto-unlocked on first gesture), or MCU I2S/DMA buffers.',
            zh: '平台 `AudioSink` 将 PCM 推向桌面 SDL2、浏览器 Web Audio（首次手势自动解锁）或 MCU I2S/DMA 缓冲。',
            code: 'SdlAudioSink / WebAudioSink / McuI2sSink',
            metric: 'Zero-copy buf · Auto-unlock',
          },
        ],
      },
      {
        en: 'Mute & suspend',
        zh: '静音与休眠生命周期',
        steps: [
          {
            node: 0,
            en: 'The immutable `AudioBank` stays resident in read-only memory; muting or suspending never unloads scores.',
            zh: '只读 `AudioBank` 常驻不变；静音或应用挂起时无需卸载或重建任何资产。',
            code: '// Static AudioBank remains immutable in flash',
            metric: '0 B alloc',
          },
          {
            node: 1,
            en: '`AudioStateSignal` mirrors mute and master gain reactively into UI controls while `AudioPlugin` intercepts app suspend/resume.',
            zh: '`AudioStateSignal` 将静音与主音量响应式同步到 UI 控件；应用挂起/恢复时 `AudioPlugin` 自动下发控制命令。',
            code: 'audio.set_muted(true); // notifies AudioStateSignal',
            metric: 'Reactive UI sync',
          },
          {
            node: 2,
            en: 'When muted or idle, `AudioMixer<V>` skips voice oscillators and zeroes output buffers directly.',
            zh: '静音或无活跃声道时，`AudioMixer<V>` 直接跳过振荡器运算并清零输出缓冲。',
            code: 'if active_voices == 0 { pcm.fill(0); }',
            metric: 'Idle fast-path',
          },
          {
            node: 3,
            en: 'The active `AudioSink` pauses cleanly on suspend and resumes cleanly when the app returns to foreground.',
            zh: '当前 `AudioSink` 在挂起时平滑暂停输出，返回前台后无缝续播。',
            code: 'AudioPlugin::on_suspend -> sink.pause()',
            metric: 'Lifecycle safe',
          },
        ],
      },
    ],
  },

  'sprite-stack-layers': {
    badge: 'MIRUI-SPRITE-STACK',
    titleEn: 'Layered 2.5D voxel rasterization and in-place post_tile shading',
    titleZh: '2.5D 体素堆叠分层光栅化与片上 post_tile 着色',
    mode: 'layers',
    nodes: [
      { id: 'sources', tag: '01', chip: 'MODELS', en: 'Stack Sources', zh: '堆叠模型源', sub: 'MIRX Atlas · Procedural SolidStack' },
      { id: 'viewport', tag: '02', chip: 'STAGE', en: 'StackViewport + Camera', zh: '视口与相机舞台', sub: 'FrameContent · Pose · RollMapping' },
      { id: 'tiles', tag: '03', chip: 'TILE PASS', en: 'SceneLayers + post_tile', zh: '分块光栅与后处理', sub: 'Color + Fixed Depth · In-place Stylizer' },
      { id: 'blit', tag: '04', chip: 'OUTPUT', en: 'Surface Blit & HUD', zh: '表面回写与 HUD 叠加', sub: 'Desktop 2× · Web · 128×128 MCU' },
    ],
    scenarios: [
      {
        en: '32×32 bounded tile pass',
        zh: '32×32 有界瓦片管线',
        steps: [
          {
            node: 0,
            en: 'Supply models from sparse `.mirx` atlas slices (`SpriteStackAsset`) or pure integer procedural geometry (`SolidStack`) with zero external image files.',
            zh: '模型可来自 `.mirx` 稀疏切片图集（`SpriteStackAsset`），也可由纯整数坐标程序化构建 `SolidStack`（零外部图片资产）。',
            code: 'SolidStack::new(&VOXELS) // articulated Pose',
            metric: '0 asset files · Fixed coords',
          },
          {
            node: 1,
            en: '`StackViewport` mounts inside any `ui!` tree with `Camera`, `HeightField`, and `RollMapping`, letting normal Mirui HUD widgets sit directly on top.',
            zh: '`StackViewport` 直接嵌入标准 `ui!` 布局树，组合 `Camera`、`HeightField` 与 `RollMapping`，顶层可叠加常规 Mirui HUD。',
            code: 'StackViewport(stage: stage, resolution: res) { HUD }',
            metric: '2× integer scale · Native HUD',
          },
          {
            node: 2,
            en: '`SceneLayers` rasterizes each `32×32` `SceneCanvas` tile (color + `Fixed` depth) and runs `post_tile` in place for ink outlines, cel shading, or dithering.',
            zh: '`SceneLayers` 逐块光栅化 `32×32` `SceneCanvas`（颜色 + `Fixed` 深度），随后就地执行 `post_tile` 描边、赛璐璐或抖动着色。',
            code: 'layers.with_post_tile(|tile| ink_outline(tile));',
            metric: '0 B scratch · In-place tile',
          },
          {
            node: 3,
            en: 'Completed tiles blit directly into the target `Surface` across desktop, Web Canvas, and `128×128` MCU displays with zero per-frame heap allocations.',
            zh: '瓦片按脏区直接回写目标 `Surface`，桌面、Web Canvas 与 `128×128` MCU 面板共用一套管线，每帧零堆分配。',
            code: 'app.render_dirty()?; // desktop & 128×128 MCU',
            metric: '0 frame alloc · 32×32 bounded',
          },
        ],
      },
    ],
  },

  'theming-i18n-layers': {
    badge: 'THEMING & I18N',
    titleEn: 'Semantic tokens, inherited typography, and reactive locale resolution',
    titleZh: '语义色板、排版继承与响应式国际化解析',
    mode: 'layers',
    nodes: [
      { id: 'tokens', tag: '01', chip: 'TOKENS', en: 'Semantic ColorToken', zh: '语义色彩 Token', sub: 'Surface · Primary · OnSurface · Outline' },
      { id: 'theme', tag: '02', chip: 'PALETTE', en: 'Theme + Host Sync', zh: '主题注册与宿主同步', sub: 'app.set_theme("dark" | "light")' },
      { id: 'inherit', tag: '03', chip: 'CASCADE', en: 'Typography Inheritance', zh: '父子排版继承', sub: 'font_stack · font_size · text_color' },
      { id: 'i18n', tag: '04', chip: 'LOCALE', en: 'I18n + t!("key")', zh: '多语言词表与切换', sub: 'Localized · Phrase · locale.set(...)' },
    ],
    scenarios: [
      {
        en: 'Live theme & locale switch',
        zh: '运行时切换主题与语言',
        steps: [
          {
            node: 0,
            en: 'Widgets reference semantic tokens (`ColorToken::Surface`, `Primary`, `OnPrimary`) instead of hard-coded RGB literals.',
            zh: '控件样式引用语义 Token（`ColorToken::Surface`、`Primary`、`OnPrimary`），不写死具体 RGB 颜色。',
            code: 'bg_color: ColorToken::Surface, text_color: ColorToken::OnSurface',
            metric: 'Compile-time token',
          },
          {
            node: 1,
            en: 'Calling `app.set_theme(id)` swaps the active palette resource and repaints widgets without rebuilding the entity tree.',
            zh: '调用 `app.set_theme(id)` 原子切换当前色板资源并触发重绘，无需重建控件实体树。',
            code: 'commands.set_theme(Theme::dark());',
            metric: '0 rebuilt entities',
          },
          {
            node: 2,
            en: '`font`, `font_size`, and `text_color` cascade down from parent containers (`Option<ThemedColor>` / `FontSize::Inherit`), cutting repetitive leaf attributes.',
            zh: '`font`、`font_size` 与 `text_color` 自动沿父容器向下继承，叶子文本节点无需重复声明。',
            code: 'Column(font_size: 14, text_color: ColorToken::OnSurface) { ... }',
            metric: 'Zero-alloc lookup',
          },
          {
            node: 3,
            en: '`t!("key")` binds `Text` directly to `I18n::locale_signal()`. Switching `Locale` re-measures and repaints only localized text widgets.',
            zh: '`t!("key")` 将 `Text` 直接绑定到 `I18n::locale_signal()`；切换 `Locale` 后仅重新测量与重绘受影响的文本节点。',
            code: 'locale.set(Locale::ZhCn); // updates t!(...) labels',
            metric: 'Selective relayout',
          },
        ],
      },
    ],
  },

  'mirx-container': {
    badge: 'MIRX BINARY CONTAINER',
    titleEn: 'Zero-copy chunked media container for images, fonts, and frame sequences',
    titleZh: '面向图像、字体与帧序列的零拷贝 MIRX 容器',
    mode: 'layers',
    nodes: [
      { id: 'header', tag: '01', chip: 'HEADER', en: 'Container Header & CRC', zh: '容器头与完整性校验', sub: 'Magic · Version · Chunk Table' },
      { id: 'chunks', tag: '02', chip: 'CHUNKS', en: 'Typed Media Chunks', zh: '类型化媒体块', sub: 'IMAGE · FONT · FRAMES · VECTOR' },
      { id: 'codec', tag: '03', chip: 'CODECS', en: 'Bounded Pixel & Glyph Codecs', zh: '有界像素与字形编解码', sub: 'RAW · RLE · Indexed I1–I8 · Freq' },
      { id: 'decode', tag: '04', chip: 'ZERO-COPY', en: 'Direct Flash / Slice Decode', zh: '直读 Flash 与零拷贝切片', sub: 'include_bytes! -> Texture / Font' },
    ],
    scenarios: [
      {
        en: 'Flash-resident asset decode',
        zh: 'Flash 资产零拷贝加载',
        steps: [
          {
            node: 0,
            en: 'A single `.mirx` file starts with a fixed header and compact chunk directory (`UnitIndex`), validated before any payload is touched.',
            zh: '单个 `.mirx` 文件以定长头部和紧凑块索引表（`UnitIndex`）开头，访问负载前先做结构与校验和检查。',
            code: 'let doc = mirx::Document::parse(BYTES)?;',
            metric: '0 B parse alloc',
          },
          {
            node: 1,
            en: 'One container packs `IMAGE`, `FONT` (bitmap/SDF/outline strikes), `FRAMES` sequences, and `VECTOR` scenes with explicit pixel geometry (`minimum_stride`).',
            zh: '同一容器可封装 `IMAGE`、`FONT`（位图/SDF/轮廓）、`FRAMES` 动画与 `VECTOR` 矢量块，统一走 `minimum_stride` 几何计算。',
            code: 'cargo xtask mirx inspect asset.mirx',
            metric: 'Unified tooling',
          },
          {
            node: 2,
            en: 'Indexed formats (`I1` / `I2` / `I4` / `I8`) and RLE/frequency codecs shrink flash footprint while keeping bounded decode scratch memory.',
            zh: '索引色（`I1`/`I2`/`I4`/`I8`）与 RLE/频域编码显著压缩 Flash 体积，并保证解码工作区严格有界。',
            code: 'ColorFormat::I8 + Palette -> bulk RLE decode',
            metric: 'Bounded scratch',
          },
          {
            node: 3,
            en: '`Font::from_mirx` and `Texture::from_mirx` borrow `include_bytes!` slices directly so embedded targets never duplicate ROM assets onto the heap.',
            zh: '`Font::from_mirx` 与 `Texture::from_mirx` 直接借用 `include_bytes!` 静态切片，MCU 上无需把 ROM 资产拷贝进堆内存。',
            code: 'static UI_FONT: &[u8] = include_bytes!("ui_geist.mirx");',
            metric: 'Zero ROM copy',
          },
        ],
      },
    ],
  },

  'widget-lifecycle': {
    badge: 'CUSTOM WIDGET PIPELINE',
    titleEn: 'Component declaration, View registration, event hooks, and PaintCtx',
    titleZh: '组件声明、View 注册、事件钩子与 PaintCtx 绘制周期',
    mode: 'pipeline',
    nodes: [
      { id: 'comp', tag: '01 · DATA', en: '#[component] Struct', zh: '状态组件定义', sub: 'impl Default + Props' },
      { id: 'view', tag: '02 · VIEW', en: '#[view] Registration', zh: 'View 注册与系统绑定', sub: 'priority · invalidation' },
      { id: 'event', tag: '03 · INPUT', en: 'Typed on Event', zh: '类型化事件与业务回传', sub: 'Tap · Drag · ValueChanged' },
      { id: 'paint', tag: '04 · PAINT', en: 'PaintCtx::draw', zh: 'PaintCtx 绘制提交', sub: 'DrawCommand · Clip · DPI' },
    ],
    scenarios: [
      {
        en: 'Widget frame lifecycle',
        zh: '自定义控件单帧生命周期',
        steps: [
          {
            node: 0,
            en: 'Define widget state with `#[component]` and mount it declaratively in `ui!` alongside layout and style attributes.',
            zh: '使用 `#[component]` 定义控件数据，并在 `ui!` 宏中与布局、样式属性一同声明式挂载。',
            code: 'Dial(value: Fixed::from_ratio(1, 2), frame: 48)',
            metric: 'Typed props',
          },
          {
            node: 1,
            en: '`#[view(component = Dial, priority = 80)]` registers the paint function and optional bound systems via `app.with_widget(dial_view::view())`.',
            zh: '`#[view(component = Dial, priority = 80)]` 注册绘制函数，并通过 `with_systems([...])` 绑定所属系统。',
            code: 'app.with_widget(dial_view::view());',
            metric: 'Static descriptor',
          },
          {
            node: 2,
            en: 'Pointer, wheel, and keyboard gestures dispatch to `#[event]` callbacks, which mutate state and emit typed business events (`ValueChanged`, `Toggled`).',
            zh: '指针、滚轮与键盘手势路由至 `#[event]` 回调，更新状态并向外派发 `ValueChanged`、`Toggled` 等业务事件。',
            code: 'commands.emit_event(entity, ValueChanged { old, new });',
            metric: 'Double-buffered',
          },
          {
            node: 3,
            en: 'When marked dirty, the view receives `PaintCtx` (resolved `rect`, `style`, `clip`, `scale`) and emits backend-agnostic `DrawCommand`s.',
            zh: '节点标脏后，视图收到包含已解析 `rect`、`style`、`clip` 与 `scale` 的 `PaintCtx`，发出后端无关的 `DrawCommand`。',
            code: 'paint.draw(&DrawCommand::FillPath { ... });',
            metric: 'Backend agnostic',
          },
        ],
      },
    ],
  },

  'frame-diagnostics': {
    badge: 'TIMING & BUDGET',
    titleEn: 'Frame phases, dirty-region accounting, auto-suspend, and budget guards',
    titleZh: '帧阶段计时、脏区统计、自动休眠与帧预算监控',
    mode: 'pipeline',
    nodes: [
      { id: 'clock', tag: '01 · CLOCK', en: 'MonoClock & FrameRate', zh: '单调时钟与帧率控制', sub: 'FrameRatePlugin · dt' },
      { id: 'phases', tag: '02 · TRACE', en: 'Phase Timestamps', zh: '分阶段耗时采样', sub: 'Input · Layout · Paint · Flush' },
      { id: 'budget', tag: '03 · GATE', en: 'Budget & AutoSuspend', zh: '预算门控与静止休眠', sub: 'BudgetPlugin · AutoSuspend' },
      { id: 'report', tag: '04 · REPORT', en: 'PerfReport Output', zh: '结构化性能报告', sub: 'p50/p95 · Dirty % · Cache' },
    ],
    scenarios: [
      {
        en: 'Active vs idle frame',
        zh: '活跃帧与静止帧诊断',
        steps: [
          {
            node: 0,
            en: '`MonoClock` provides monotonic nanosecond timestamps across desktop, Web, and MCU timers; `FrameRatePlugin` paces frame deadlines.',
            zh: '`MonoClock` 在桌面、Web 与 MCU 上提供单调纳秒时钟；`FrameRatePlugin` 统一管理目标帧周期与节流。',
            code: 'app.add_plugin(FrameRatePlugin::fps(60));',
            metric: 'Monotonic ns',
          },
          {
            node: 1,
            en: 'Each tick records operation wall time separately for input, reactive flush, layout, damage planning, raster paint, and surface flush.',
            zh: '每帧分别记录输入、响应式刷新、布局、脏区规划、光栅绘制与表面提交的独立耗时。',
            code: 'app.add_plugin(PerfReportPlugin::new());',
            metric: 'Per-phase μs',
          },
          {
            node: 2,
            en: '`BudgetPlugin` flags frame-budget overruns in strict order, while `AutoSuspendPlugin` puts idle apps to sleep when no dirty regions or animations remain.',
            zh: '`BudgetPlugin` 按阶段检查帧预算超限；无脏区且无活跃动画时，`AutoSuspendPlugin` 自动进入低功耗挂起态。',
            code: 'app.add_plugin(AutoSuspendPlugin::after_idle_ms(500));',
            metric: '0% idle CPU',
          },
          {
            node: 3,
            en: 'Inspect `PerfReport` and `CacheReportPlugin` counters to distinguish callback cadence from native display refresh and catch allocation regressions.',
            zh: '通过 `PerfReport` 与 `CacheReportPlugin` 区分回调频率与屏幕物理刷新率，快速定位缓存未命中或热路径分配。',
            code: 'let summary = perf.snapshot(); // wall μs + dirty %',
            metric: 'Zero-alloc probe',
          },
        ],
      },
    ],
  },

  'navigation-motion': {
    badge: 'NAVIGATION & MOTION',
    titleEn: 'Page stacks, paged swipes, FollowBounds tracking, and spring physics',
    titleZh: '页面栈切换、分页滑动、FollowBounds 追踪与弹簧物理',
    mode: 'pipeline',
    nodes: [
      { id: 'route', tag: '01 · ROUTE', en: 'NavigationPath / Page', zh: '路由栈与页索引', sub: 'push · pop · Signal<usize>' },
      { id: 'host', tag: '02 · HOST', en: 'NavigationStack / PageView', zh: '页面容器与手势托管', sub: 'Stack + Stretch default' },
      { id: 'physics', tag: '03 · MOTION', en: 'Spring / Tween / Follow', zh: '弹簧与布局跟随', sub: 'Spring · FollowBounds' },
      { id: 'render', tag: '04 · PAINT', en: 'Clipped Transform Pass', zh: '裁剪与变换合成', sub: 'Transform · Dirty rect' },
    ],
    scenarios: [
      {
        en: 'Push & follow transition',
        zh: '页面入栈与指示条跟随',
        steps: [
          {
            node: 0,
            en: 'Mutate a `NavigationPath` (`push` / `pop`) or a `PageView` page signal; routes are ordinary typed Rust enums.',
            zh: '更新 `NavigationPath`（`push` / `pop`）或 `PageView` 页码信号，路由直接用普通 Rust 枚举表达。',
            code: 'nav.push(Route::Detail(id));',
            metric: 'Typed routes',
          },
          {
            node: 1,
            en: '`NavigationStack` and `PageView` page hosts default to `FlexDirection::Stack` + `AlignItems::Stretch`, so mounted pages fill the viewport automatically.',
            zh: '`NavigationStack` 与 `PageView` 页面宿主默认采用 `Stack + Stretch`，挂载页面无需手写 `grow: 1` 即自动铺满。',
            code: 'NavigationStack(path: nav, transition: PageTransition::Slide)',
            metric: 'Auto viewport fill',
          },
          {
            node: 2,
            en: 'Springs (`Spring`) and `FollowBounds` drive smooth velocity-preserving motion across interrupts without snapping.',
            zh: '`Spring` 与 `FollowBounds` 驱动连续保速物理动画，中途打断切换目标也不会生硬跳变。',
            code: 'FollowBounds::new(selected_tab).spring(stiffness, damping)',
            metric: 'Interruptible',
          },
          {
            node: 3,
            en: 'Only the transitioning bounds emit `Transform` updates and dirty regions; once settled, animations stop ticking.',
            zh: '仅过渡中的区域产生 `Transform` 更新与局部脏区；静止收敛后动画自动停止心跳。',
            code: 'if spring.is_settled() { /* idle */ }',
            metric: 'Zero idle ticks',
          },
        ],
      },
    ],
  },

  'scroll-inertia': {
    badge: 'SCROLL & VIRTUALIZATION',
    titleEn: 'Axis-locked drag capture, momentum deceleration, and LazyList recycling',
    titleZh: '轴向锁定拖拽捕获、惯性减速与 LazyList 视口复用',
    mode: 'pipeline',
    nodes: [
      { id: 'gesture', tag: '01 · CAPTURE', en: 'Axis Drag & Wheel', zh: '轴向拖拽与滚轮捕获', sub: 'scroll_claimed guard' },
      { id: 'offset', tag: '02 · PHYSICS', en: 'ScrollOffset & Bounce', zh: '偏移积分与边界回弹', sub: 'Fixed velocity · friction' },
      { id: 'virtual', tag: '03 · WINDOW', en: 'Scroll / LazyList', zh: '视口裁剪与单元复用', sub: 'Visible slice only' },
      { id: 'paint', tag: '04 · CLIP', en: 'Clipped Dirty Blit', zh: '裁剪区局部重绘', sub: 'clip_children: true' },
    ],
    scenarios: [
      {
        en: 'Fast flick without stray tap',
        zh: '快速滑动与防误触 Tap',
        steps: [
          {
            node: 0,
            en: 'Once pointer movement exceeds the drag threshold along the scroll axis, `scroll_claimed` claims the gesture and suppresses `Tap` even across fast `PointerUp` releases.',
            zh: '指针沿滚动轴移动超过阈值后，`scroll_claimed` 接管手势并在 `PointerUp` 释放阶段保持拦截，杜绝快速甩动误触 `Tap`。',
            code: 'Scroll(gap: 6) { /* Axis-locked vertical scroll */ }',
            metric: 'Zero stray taps',
          },
          {
            node: 1,
            en: 'Fixed-point velocity integrates each tick with friction and optional elastic overscroll clamping inside `ScrollOffset`.',
            zh: '定点速度每帧按阻尼系数积分，并在 `ScrollOffset` 边界执行硬限位或弹性回弹。',
            code: 'ScrollConfig { direction: Vertical, elastic: true, .. }',
            metric: 'Pure Q24.8 Fixed',
          },
          {
            node: 2,
            en: '`LazyList` instantiates only the visible viewport cells plus overscan and recycles them on scroll—scaling to thousands of rows with constant memory.',
            zh: '`LazyList` 仅实例化当前视口可见单元格并滚动复用，上万条数据仍保持常量级实体与内存占用。',
            code: 'LazyList(items: 10_000, item_extent: Fixed::from_int(36))',
            metric: 'O(visible) memory',
          },
          {
            node: 3,
            en: '`clip_children: true` constrains hit testing and rendering strictly to the scroll viewport rectangle.',
            zh: '`clip_children: true` 将命中测试与绘制严格裁剪在滚动视口矩形内。',
            code: 'paint.clip() // viewport-clamped draw pass',
            metric: 'Viewport clipped',
          },
        ],
      },
    ],
  },

  'target-quickstart': {
    badge: 'MULTI-TARGET WORKSPACE',
    titleEn: 'One #[compose] UI crate deployed across Desktop, Web, Mobile, and MCU',
    titleZh: '一套 #[compose] 界面库直出桌面、Web、移动与嵌入式 MCU',
    mode: 'pipeline',
    nodes: [
      { id: 'shared', tag: '01 · APP CRATE', en: 'Shared no_std UI', zh: '共享 no_std 界面库', sub: '#[compose] + ui! + Model' },
      { id: 'scaffold', tag: '02 · TEMPLATE', en: 'mirui-templates', zh: '官方工程脚手架', sub: 'cargo generate (6 targets)' },
      { id: 'adapter', tag: '03 · HOST', en: 'Surface + Factory', zh: '平台 Surface 适配', sub: 'WGPU · SDL · Web · SPI' },
      { id: 'hardware', tag: '04 · DEVICE', en: 'mirui-examples', zh: '真实硬件参考工程', sub: 'ESP32-C3 · NuttX QEMU' },
    ],
    scenarios: [
      {
        en: 'From template to device',
        zh: '从模板生成到真机烧录',
        steps: [
          {
            node: 0,
            en: 'Write layout, state, and callbacks once in a `no_std + alloc` library crate using `#[compose]`, `ui!`, and `#[model]`.',
            zh: '在 `no_std + alloc` 共享库中用 `#[compose]`、`ui!` 与 `#[model]` 编写一次界面、状态与交互逻辑。',
            code: 'app.compose(app.spawn_root().id(), app_ui::build_ui());',
            metric: '100% shared UI',
          },
          {
            node: 1,
            en: 'Generate standalone or workspace projects from `W-Mai/mirui-templates` covering Desktop (WGPU / bundled static SDL2), Wasm, Android, iOS, and ESP32-C3.',
            zh: '通过 `W-Mai/mirui-templates` 一键生成桌面（WGPU / 静态内置 SDL2）、Wasm、Android、iOS 或 ESP32-C3 工程。',
            code: 'cargo generate --git .../mirui-templates.git templates/workspace',
            metric: '6 CI-verified templates',
          },
          {
            node: 2,
            en: 'Each target crate supplies only its `Surface`, `RendererFactory`, and clock/input hook—zero UI code duplication.',
            zh: '每个目标壳工程只需接入对应 `Surface`、`RendererFactory` 与时钟/输入钩子，零重复业务界面代码。',
            code: 'SdlSurface / WgpuSurface / WebCanvasSurface / FramebufSurface',
            metric: 'Thin host adapter',
          },
          {
            node: 3,
            en: 'For complete board wiring (ST7735S SPI, BLE Chord Prompter, NuttX `rv-virt:fb`), follow the hardware-verified projects in `W-Mai/mirui-examples`.',
            zh: '完整板级接线（ST7735S SPI、ESP32-C3 BLE 和弦提示器、NuttX `rv-virt:fb`）可直接参考 `W-Mai/mirui-examples`。',
            code: 'git clone https://github.com/W-Mai/mirui-examples',
            metric: 'Hardware verified',
          },
        ],
      },
    ],
  },

  'typography-pipeline': {
    badge: 'TEXTFLOW TYPOGRAPHY',
    titleEn: 'FontStack resolution, bounded shaping, and linear or curved placement',
    titleZh: '字体栈解析、有界塑形与直线/曲线排字管线',
    mode: 'pipeline',
    nodes: [
      { id: 'stack', tag: '01 · FONTS', en: 'FontStack & Fallback', zh: '字体栈与回退解析', sub: 'FontToken · MIRX strikes' },
      { id: 'shape', tag: '02 · SHAPE', en: 'TextFlow Shaping', zh: 'TextFlow 塑形与换行', sub: 'Bidi · Grapheme · Ellipsis' },
      { id: 'place', tag: '03 · PLACE', en: 'Linear or TextPath', zh: '直线或曲线排字定位', sub: 'Outputs<TextGeometry>' },
      { id: 'draw', tag: '04 · GLYPHS', en: 'Subpixel Raster / SDF', zh: '位图 / SDF 字形绘制', sub: 'Cached GlyphRun' },
    ],
    scenarios: [
      {
        en: 'Curved & wrapped text',
        zh: '换行截断与曲线排字',
        steps: [
          {
            node: 0,
            en: 'Resolve `FontStack` tokens inherited from parent styles against `FontManager` (bitmap, coverage, or SDF `.mirx` faces).',
            zh: '沿父样式继承的 `FontStack` 向 `FontManager` 解析字体面（支持位图、覆盖率与 SDF `.mirx` 字体）。',
            code: 'Text("Hello", text_align: Center, overflow: Ellipsis, max_lines: 1)',
            metric: 'Zero-alloc shorthands',
          },
          {
            node: 1,
            en: '`textflow` performs zero-dependency Unicode segmentation, bidi ordering, and line breaking into caller-owned bounded slices.',
            zh: '`textflow` 以零第三方依赖完成 Unicode 分词、双向重排与换行，写入调用方提供的有界切片。',
            code: 'ParagraphStyle::label_start().with_overflow(Ellipsis)',
            metric: 'Zero hidden heap',
          },
          {
            node: 2,
            en: 'Linear paragraphs align inside `content_rect`; `TextPath` samples arc-length tangents along a `PathStore` curve and publishes `Outputs<TextGeometry>`.',
            zh: '直线段落按对齐规则落位；`TextPath` 沿 `PathStore` 曲线按弧长采样切线并发布 `Outputs<TextGeometry>`。',
            code: 'Text("Wave", path: TextPath::new(path_id))',
            metric: 'Reusable geometry',
          },
          {
            node: 3,
            en: 'Glyph runs cache across geometry-only moves and render with crisp pixel snapping or smooth SDF anti-aliasing.',
            zh: '仅发生几何平移时直接复用字形排布缓存，按字号自动走像素对齐位图或平滑 SDF 抗锯齿绘制。',
            code: 'DrawCommand::GlyphRun { pos, glyphs, font, .. }',
            metric: 'Cached layout',
          },
        ],
      },
    ],
  },

  'dirty-fallback-layers': {
    badge: 'DIRTY PLAN & FALLBACK',
    titleEn: 'Damage planning, capability routing, offscreen isolation, and surface mirror',
    titleZh: '脏区规划、后端能力分流、离屏合成与多缓冲镜像',
    mode: 'layers',
    nodes: [
      { id: 'damage', tag: '01', chip: 'DAMAGE', en: 'Dirty-Region Planner', zh: '脏矩形合并规划', sub: 'PrevRect ∪ CurrRect' },
      { id: 'route', tag: '02', chip: 'ROUTE', en: 'Capability Negotiation', zh: '后端能力探测与分流', sub: 'Native GPU vs SwFallback' },
      { id: 'offscreen', tag: '03', chip: 'ISOLATE', en: 'Offscreen & Temporal', zh: '离屏缓冲与时域合成', sub: 'OffscreenRender · WidgetTexture' },
      { id: 'mirror', tag: '04', chip: 'PRESENT', en: 'Buffer Age & Mirror', zh: '多缓冲年龄与增量镜像', sub: 'Double/Triple buffer sync' },
    ],
    scenarios: [
      {
        en: 'Hybrid partial redraw',
        zh: '混合后端局部重绘',
        steps: [
          {
            node: 0,
            en: 'Collect visual invalidations and merge old + new bounding boxes into a bounded set of non-overlapping `PhysicalRect`s.',
            zh: '收集视觉失效节点，合并前后包围盒为一组有界且互不重叠的 `PhysicalRect`。',
            code: 'let regions = app.dirty_regions()?;',
            metric: 'Minimal redraw area',
          },
          {
            node: 1,
            en: 'Query backend capabilities: native primitives stay on GPU/2D hardware, while unsupported effects route selectively to bounded software fallback.',
            zh: '探测后端能力：原生图元留在 GPU/2D 硬件，未支持的高级特效精准分流至有界软件回退。',
            code: 'RenderRoute::Native | RenderRoute::SoftwareFallback',
            metric: 'Zero full-frame stall',
          },
          {
            node: 2,
            en: '`OffscreenRender` caches expensive subtrees into pooled `WidgetTexture`s and increments `OffscreenGeneration` only when subtree contents change.',
            zh: '`OffscreenRender` 将复杂子树缓存到池化 `WidgetTexture`，仅在子树内容变化时递增 `OffscreenGeneration`。',
            code: 'View(frame: 120) [OffscreenRender::new()] { ... }',
            metric: 'Cached subtree',
          },
          {
            node: 3,
            en: 'When swapping double/triple buffers, Mirui unions historical damage by buffer age so back buffers stay pixel-consistent.',
            zh: '双缓冲或三缓冲交换时，按 buffer age 合并历史脏区，保证后台缓冲像素完全一致。',
            code: 'surface.flush(dirty_rect)',
            metric: 'Tear-free partial flush',
          },
        ],
      },
    ],
  },

  'effects-pipeline': {
    badge: 'EFFECTS & 2.5D TRANSFORMS',
    titleEn: 'Offscreen capture, backdrop blur, drop shadow, mirror, and 3D perspective',
    titleZh: '离屏捕获、背景模糊、投影、镜像与 2.5D 透视变换',
    mode: 'layers',
    nodes: [
      { id: 'capture', tag: '01', chip: 'CAPTURE', en: 'OffscreenRender Pool', zh: '离屏纹理池捕获', sub: 'Budgeted WidgetTexture' },
      { id: 'filter', tag: '02', chip: 'FILTER', en: 'BackgroundBlur & Shadow', zh: '背景模糊与投影', sub: 'BackgroundBlur · DropShadow' },
      { id: 'warp', tag: '03', chip: '2.5D', en: 'Transform3D & Mirror', zh: '透视变换与反射镜像', sub: 'Projective quad · Mirror' },
      { id: 'mix', tag: '04', chip: 'COMPOSITE', en: 'TemporalMix & Blend', zh: '时域混合与最终合成', sub: 'TemporalMix · Opacity' },
    ],
    scenarios: [
      {
        en: 'Frosted card & 3D flip',
        zh: '毛玻璃卡片与 3D 翻转',
        steps: [
          {
            node: 0,
            en: '`OffscreenRender` isolates a widget subtree into a pooled `WidgetTexture` sized to its physical bounds within the configured pool budget.',
            zh: '`OffscreenRender` 在设定预算内将子树离屏渲染到池化 `WidgetTexture`，供后续滤镜或透视变换复用。',
            code: 'let config = AppConfig::default().with_offscreen_pool_budget(512 * 1024);',
            metric: 'Budgeted pool',
          },
          {
            node: 1,
            en: '`BackgroundBlur` samples and blurs the already-painted region behind a frosted card; `DropShadow` draws soft elevation beneath its silhouette.',
            zh: '`BackgroundBlur` 采样并模糊卡片背后的已绘像素形成毛玻璃；`DropShadow` 在轮廓下方绘制柔和投影。',
            code: 'View(...) [BackgroundBlur::new(8), DropShadow::soft()]',
            metric: 'Separable blur',
          },
          {
            node: 2,
            en: '`Transform3D` projects widgets with perspective pitch/yaw/roll (fixed-point homography) and `Mirror` reflects content with alpha fade.',
            zh: '`Transform3D` 以定点透视矩阵渲染俯仰/偏航/翻滚效果，`Mirror` 生成带渐隐遮罩的倒影。',
            code: 'Transform3D::perspective(420).rotate_y(angle)',
            metric: 'Fixed-point 3D',
          },
          {
            node: 3,
            en: '`TemporalMix` blends previous and current frames for smooth trails or motion fade, then composites back onto the main target.',
            zh: '`TemporalMix` 将上一帧与当前帧按权重混合实现拖尾或平滑过渡，最后合成回主渲染目标。',
            code: 'TemporalMix::new(Fixed::from_ratio(3, 4))',
            metric: 'Composable passes',
          },
        ],
      },
    ],
  },

  'vector-raster': {
    badge: 'VECTOR & PAINT PRIMITIVES',
    titleEn: 'Compile-time path! geometry, Paint gradients, clip paths, and scanline AA',
    titleZh: '编译期 path! 几何、渐变画笔、路径裁剪与扫描线抗锯齿',
    mode: 'pipeline',
    nodes: [
      { id: 'path', tag: '01 · PATH', en: 'const path! / Path', zh: '编译期零分配路径', sub: "Cow<'static, [PathCmd]>" },
      { id: 'paint', tag: '02 · PAINT', en: 'Paint & StrokeStyle', zh: '填充、渐变与描边', sub: 'Gradient · Cap · Join' },
      { id: 'clip', tag: '03 · CLIP', en: 'ClipPath & FillRule', zh: '路径裁剪与填充规则', sub: 'NonZero · EvenOdd · Blend' },
      { id: 'aa', tag: '04 · RASTER', en: 'Coverage AA / GPU', zh: '扫描线抗锯齿光栅化', sub: 'Q24.8 subpixel edges' },
    ],
    scenarios: [
      {
        en: 'Zero-alloc icon & chart draw',
        zh: '零分配图标与矢量绘制',
        steps: [
          {
            node: 0,
            en: '`path!("M 4 12 L 20 12 ...")` parses SVG path syntax at compile time into a `static` borrowed slice (`Cow::Borrowed`), requiring zero runtime heap allocation.',
            zh: '`path!("M 4 12 L 20 12 ...")` 在编译期解析 SVG 路径语法为 `static` 借用切片（`Cow::Borrowed`），运行时零堆分配。',
            code: 'static BOLT: Path = path!("M 13 2 L 4 14 H 11 L 10 22 L 20 10 H 13 Z");',
            metric: '0 B runtime alloc',
          },
          {
            node: 1,
            en: 'Combine solid colors or multi-stop linear/radial `Gradient` fills with `StrokeStyle` (`width`, `LineCap`, `LineJoin`, dash patterns).',
            zh: '支持纯色、多色标线性/径向 `Gradient` 填充，以及带线宽、`LineCap`、`LineJoin` 和虚线的 `StrokeStyle`。',
            code: 'Paint::linear_gradient(p0, p1, STOPS)',
            metric: 'Const color stops',
          },
          {
            node: 2,
            en: 'Select `FillRule::NonZero` or `EvenOdd`, push arbitrary `ClipPath` masks, and choose `CompositeMode` / `BlendMode` for layering.',
            zh: '按需切换 `FillRule::NonZero` / `EvenOdd`，叠加任意 `ClipPath` 裁剪蒙版与 `CompositeMode` 混合模式。',
            code: 'DrawCommand::FillPath { path, fill_rule: EvenOdd, .. }',
            metric: 'Arbitrary masks',
          },
          {
            node: 3,
            en: 'Software rasterization computes Q24.8 scanline coverage anti-aliasing (or SDF/2×2 fast paths for quads) with deterministic output across targets.',
            zh: '软件光栅器用 Q24.8 扫描线覆盖率计算抗锯齿（变换矩形走 SDF/2×2 快路径），全平台像素结果一致。',
            code: 'Icon(path: &BOLT, frame: 20, color: ColorToken::Primary)',
            metric: 'Subpixel AA',
          },
        ],
      },
    ],
  },

  'widget-catalog': {
    badge: 'BUILT-IN WIDGETS',
    titleEn: 'Layout containers, interactive controls, and virtualized lists',
    titleZh: '布局容器、交互控件与虚拟化列表体系',
    mode: 'layers',
    nodes: [
      { id: 'layout', tag: '01', chip: 'LAYOUT', en: 'Layout Containers', zh: '布局原语容器', sub: 'Column · Row · Stack · Spacer · Scroll' },
      { id: 'display', tag: '02', chip: 'DISPLAY', en: 'Content & Media', zh: '内容与媒体展示', sub: 'Text · Icon · Image · ProgressBar' },
      { id: 'controls', tag: '03', chip: 'INPUT', en: 'Interactive Controls', zh: '交互表单控件', sub: 'Button · Switch · Checkbox · Slider · TextInput' },
      { id: 'nav', tag: '04', chip: 'STRUCT', en: 'Tabs, Lists & Pages', zh: '分页、导航与长列表', sub: 'TabBar · TabPages · LazyList · NavigationStack' },
    ],
    scenarios: [
      {
        en: 'Composing built-in widgets',
        zh: '组合内置控件体系',
        steps: [
          {
            node: 0,
            en: 'Arrange trees with `Column`, `Row`, `Stack`, `Spacer`, and `Scroll` using concise shorthands (`frame`, `padding`, `gap`, `border`) and `const style!()` presets.',
            zh: '使用 `Column`、`Row`、`Stack`、`Spacer`、`Scroll` 搭配 `frame`/`padding`/`gap`/`border` 简写与 `const style!()` 快速搭骨架。',
            code: 'Row(gap: 8, align: AlignItems::Center) { Icon(...) Spacer() Button("Save") }',
            metric: 'Zero-grow roots',
          },
          {
            node: 1,
            en: 'Render typography (`Text`), compile-time vector icons (`Icon`), MIRX/texture bitmaps (`Image`), and determinate bars (`ProgressBar`).',
            zh: '用 `Text` 排字、`Icon` 绘制编译期矢量图标、`Image` 显示纹理/MIRX 图像、`ProgressBar` 展示进度。',
            code: 'Text("Ready", text_align: Center, overflow: Ellipsis, max_lines: 1)',
            metric: 'Auto intrinsic size',
          },
          {
            node: 2,
            en: 'Bind `Button`, `Switch`, `Checkbox`, `Slider`, and `TextInput` to typed `#[model]` handles via `on Tap`, `on Toggled`, and `on ValueChanged`.',
            zh: '通过 `on Tap`、`on Toggled`、`on ValueChanged` 将 `Button`、`Switch`、`Checkbox`、`Slider`、`TextInput` 直接绑定到 `#[model]`。',
            code: 'Slider(min: 0, max: 100, value: ${ v.get() }) on ValueChanged { ... }',
            metric: 'Typed events',
          },
          {
            node: 3,
            en: 'Scale to multi-screen apps with `TabBar` + `TabPages`, `NavigationStack`, `PageView`, and O(visible) `LazyList`.',
            zh: '用 `TabBar` + `TabPages`、`NavigationStack`、`PageView` 与常量内存的 `LazyList` 构建完整多页应用。',
            code: 'LazyList(items: total, item_extent: Fixed::from_int(40))',
            metric: 'Full app kit',
          },
        ],
      },
    ],
  },

  'headless-testing': {
    mode: 'pipeline',
    eyebrow: { en: 'TESTING · DETERMINISTIC', zh: '无头测试 · 确定性' },
    title: { en: 'Headless App, Input Simulation & Snapshots', zh: '无头 App、输入仿真与像素快照' },
    nodes: [
      { id: 'headless', tag: '01', chip: 'APP', en: 'App::headless(w, h)', zh: 'App::headless(w, h)', sub: 'FramebufSurface · no GPU' },
      { id: 'sim', tag: '02', chip: 'INPUT', en: 'SimulatedInput / Timeline', zh: 'SimulatedInput / 时间轴', sub: 'SimCommand · SimAction' },
      { id: 'tick', tag: '03', chip: 'LOOP', en: 'tick() + render_dirty()', zh: 'tick() + render_dirty()', sub: 'MonoClock · dirty diff' },
      { id: 'assert', tag: '04', chip: 'VERIFY', en: 'Model & Snapshot Assert', zh: '模型与像素快照断言', sub: 'ComputedRect · snapshot()' },
    ],
    scenarios: [
      {
        en: 'End-to-end UI regression test',
        zh: '端到端界面回归测试',
        steps: [
          {
            node: 0,
            en: 'Boot the exact `no_std` UI tree on `App::headless(w, h)` inside ordinary `cargo test` with no display server or GPU.',
            zh: '在普通 `cargo test` 中用 `App::headless(w, h)` 直接挂载完整的 `no_std` UI 树，无需窗口系统或 GPU。',
            code: 'let mut app = App::headless(320, 240);',
            metric: 'Zero display deps',
          },
          {
            node: 1,
            en: 'Inject synthetic pointer, drag, wheel, rotary, or key events using `SimulatedInput` or `SimTimeline` and `sim_input_system`.',
            zh: '通过 `SimulatedInput` 或 `SimTimeline` 配合 `sim_input_system` 注入点击、拖拽、滚轮、旋钮与按键序列。',
            code: 'SimCommand::at(0, InputEvent::PointerDown { ... })',
            metric: 'Deterministic timing',
          },
          {
            node: 2,
            en: 'Step `MonoClock`, call `app.tick()` and `app.render_dirty()` to exercise the exact incremental dirty-rect path used on devices.',
            zh: '推进 `MonoClock`，调用 `app.tick()` 与 `app.render_dirty()`，直接覆盖真机与浏览器的增量脏区渲染路径。',
            code: 'app.tick(); app.render_dirty()?;',
            metric: 'Matches device path',
          },
          {
            node: 3,
            en: 'Assert `#[model]` state, `ComputedRect` bounds, or raw RGBA pixels from `app.snapshot()` and `app.snapshot_widget(entity)`.',
            zh: '同时校验 `#[model]` 状态、`ComputedRect` 布局边界，或读取 `app.snapshot()` / `app.snapshot_widget()` 像素缓冲。',
            code: 'let rgba = app.snapshot()?.unwrap().pixels()?;',
            metric: 'Pixel-exact CI',
          },
        ],
      },
    ],
  },

  'logging-pipeline': {
    mode: 'pipeline',
    eyebrow: { en: 'LOGGING · COMPILE-TIME DCE', zh: '日志系统 · 编译期裁剪' },
    title: { en: 'Log Level Gates, Bridges & Sinks', zh: '编译期日志门控、桥接与输出槽' },
    nodes: [
      { id: 'macro', tag: '01', chip: 'EMIT', en: 'Compile-Time Level Gate', zh: '编译期等级门控', sub: 'log-max-level-* DCE' },
      { id: 'runtime', tag: '02', chip: 'FILTER', en: 'Runtime Atomic Gate', zh: '运行期原子等级过滤', sub: 'set_max_level(Level)' },
      { id: 'registry', tag: '03', chip: 'DISPATCH', en: 'Sink Registry', zh: '多路 Sink 注册表', sub: 'RwLock (std) · CS (no_std)' },
      { id: 'sinks', tag: '04', chip: 'OUTPUT', en: 'Platform Sinks & Bridges', zh: '平台输出槽与生态桥接', sub: 'Stderr · Web · RingBuf · log/tracing' },
    ],
    scenarios: [
      {
        en: 'Zero-cost stripped MCU logging vs desktop tracing',
        zh: 'MCU 编译期零开销裁剪与桌面生态桥接',
        steps: [
          {
            node: 0,
            en: 'Enable one `log-max-level-*` Cargo feature (`off`, `error`, `warn`, `info`, `debug`, `trace`) so stripped log calls expand to `if false` and vanish via DCE.',
            zh: '启用单个 `log-max-level-*` 特性（`off`/`error`/`warn` 等），超限日志宏在编译期展开为 `if false` 并被死代码消除，零 Flash 占用。',
            code: 'mirui = { default-features = false, features = ["log-max-level-warn"] }',
            metric: '0 B stripped calls',
          },
          {
            node: 1,
            en: 'When no static cap is selected, `set_max_level(Level::Info)` adjusts verbosity dynamically via a single relaxed `AtomicU8` load.',
            zh: '未设编译期上限时，可通过 `set_max_level(Level::Info)` 在运行期经单次 `AtomicU8` 原子读取动态调整日志等级。',
            code: 'mirui::core::log::set_max_level(Level::Debug);',
            metric: '1 relaxed load',
          },
          {
            node: 2,
            en: 'Enabled events fan out to installed `Sink` objects via `RwLock` on `std` or `critical_section` on `no_std`.',
            zh: '通过过滤的事件经注册表分发给所有已安装 `Sink`（`std` 使用 `RwLock`，`no_std` 使用 `critical_section`）。',
            code: 'mirui::core::log::install_sink(Box::new(sink));',
            metric: 'no_std safe',
          },
          {
            node: 3,
            en: 'Route output to `StderrSink`, `WebConsoleSink`, `log-nuttx-syslog`, `RingBufferSink` (for tests/UI consoles), or bridge into `log` / `tracing`.',
            zh: '内置支持 `StderrSink`、`WebConsoleSink`、`log-nuttx-syslog`、测试用 `RingBufferSink`，以及 `log-bridge` / `tracing-bridge` 生态桥接。',
            code: 'let sink = RingBufferSink::new(64);',
            metric: '6 built-in targets',
          },
        ],
      },
    ],
  },

  'dynamic-modules-pipeline': {
    badge: 'MIRCC · MIRX · MIRVM',
    titleEn: 'Dual-mode Rust DSL compilation, MIRX asset bundling, and sandboxed hot-reload',
    titleZh: '双模 Rust DSL 编译、MIRX 资产打包与沙箱化零分配热更新',
    mode: 'pipeline',
    nodes: [
      { id: 'dsl', tag: '01 · DSL', en: 'Shared Rust DSL', zh: '同源 Rust DSL', sub: '#[model] · #[compose] · ui!' },
      { id: 'mircc', tag: '02 · MIRCC', en: 'miril + mircc', zh: '前端编译与校验', sub: 'MRVM · .bind.rs · Denylist' },
      { id: 'mirx', tag: '03 · MIRX', en: 'ModulePackage', zh: '自包含 .mirx 包', sub: 'MODULE + Font/Img/Vec/I18n' },
      { id: 'mirvm', tag: '04 · MIRVM', en: 'mirvm Runtime', zh: '沙箱虚拟机执行', sub: 'Verify · Atomic Reload · 0-Alloc' },
    ],
    scenarios: [
      {
        en: 'Compile & atomic hot-reload',
        zh: '编译打包与原子热更新',
        steps: [
          {
            node: 0,
            en: 'Write `#[model(export)]`, `#[compose(export)]`, `style!`, and `ui!` once in standard Rust—compilable natively via `mirui-macros` or dynamically via `mircc`.',
            zh: '用标准 Rust 编写 `#[model(export)]`、`#[compose(export)]`、`style!` 与 `ui!`，同一份源码既可由 `mirui-macros` 静态编译，也可交由 `mircc` 动态编译。',
            code: '#[compose(export)] pub fn panel(s: model!(Telemetry)) -> Entity',
            metric: 'Dual-mode source',
          },
          {
            node: 1,
            en: '`mircc::Compiler` shares the exact `miril` parser and `mirui-schema` ABI table, enforcing the safe subset denylist and emitting `MRVM` bytecode plus typed `.bind.rs` host glue.',
            zh: '`mircc::Compiler` 与 proc-macro 共用 `miril` 前端与 `mirui-schema` ABI 表，执行安全子集黑名单检查，输出 `MRVM` 字节码与强类型 `.bind.rs`。',
            code: 'Compiler::new().with_module_name("hud").compile_str(src)?;',
            metric: 'Schema ABI hash',
          },
          {
            node: 2,
            en: '`ModulePackage` wraps verified `MRVM` bytecode alongside co-packaged `FONT`, `IMAGE`, `VECTOR`, and `I18n` overlays into one zero-copy `.mirx` file.',
            zh: '`ModulePackage` 将通过校验的 `MRVM` 字节码与专属 `FONT`、`IMAGE`、`VECTOR` 和 `I18n` 词表封装进单个零拷贝 `.mirx` 容器。',
            code: 'ModulePackage::new(mrvm).with_i18n(...).with_font(...).encode_mirx()?;',
            metric: '1 self-contained file',
          },
          {
            node: 3,
            en: '`ModuleResourcesPlugin` watches or loads `.mirx`, runs the single-pass verifier, and atomically reloads mounted `mirvm::mount(...)` subtrees while preserving live `#[model]` state.',
            zh: '`ModuleResourcesPlugin` 监听或按需加载 `.mirx`，经单遍 Verifier 校验后原子热替换 `mirvm::mount(...)` 子树，完整保留活跃 `#[model]` 状态。',
            code: 'ui! { mount("hud::panel") } // preserves live model state',
            metric: '0 steady-state alloc',
          },
        ],
      },
      {
        en: 'Sandbox defense & fault isolation',
        zh: '沙箱防线与故障隔离',
        steps: [
          {
            node: 0,
            en: 'Disallowed constructs (`unsafe`, raw pointers, `std::fs`, `std::net`, FFI) are rejected immediately during lowering before any bytecode is emitted.',
            zh: '`unsafe`、裸指针、`std::fs`/`std::net`、外部 FFI 等越权语法在 lowering 阶段即被拦截，绝不生成字节码。',
            code: 'unsafe { ... } // -> CompileError: unsafe blocks are forbidden',
            metric: 'Fail-fast denylist',
          },
          {
            node: 1,
            en: 'Bytecode sections are CRC32-checked and single-pass verified against `VerifyLimits`, deriving `CapabilityMask` from actual opcodes rather than trusting header claims.',
            zh: '加载前执行 CRC32 校验与单遍静态验证，依据真实指令推导 `CapabilityMask` 并对齐 `VerifyLimits`，绝不轻信文件头声明。',
            code: 'verify_module(bytes, &VerifyLimits { allowed_capabilities, .. })?;',
            metric: 'Derived capabilities',
          },
          {
            node: 2,
            en: 'Each module runs inside an isolated namespace with bounded execution fuel, call depth, cross-module model ownership guards, and scoped asset/i18n teardown.',
            zh: '每个模块运行在独立命名空间中，受燃料步数、调用深度、跨模块模型归属校验约束，卸载时自动回收专属字体、图像与词表。',
            code: 'VmError::FuelExhausted | VmError::CrossModuleAccessDenied',
            metric: 'Deterministic limits',
          },
          {
            node: 3,
            en: 'If a module is missing, fails verification, or traps at mount time, `mirvm::mount(...)` never panics—it rolls back cleanly or renders a `[MRVM // MOUNT FAULT]` frame.',
            zh: '当模块缺失、校验失败或挂载期异常时，`mirvm::mount(...)` 绝不 panic——热更自动回滚保留旧态，或就地绘制 `[MRVM // MOUNT FAULT]` 诊断框。',
            code: 'mirvm::mount("hud::missing") // renders fault frame, never panics',
            metric: 'Zero-panic UI',
          },
        ],
      },
    ],
  },
};
