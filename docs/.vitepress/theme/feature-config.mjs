export const TARGETS = [
  {
    id: 'esp32c3',
    preset: 'mcu_standard',
    surface: 'framebuf::FramebufSurface::builder(128, 128, flush_spi).format(mirui::render::texture::ColorFormat::RGB565Swapped).build()',
    en: 'ESP32-C3 (no_std)',
    zh: 'ESP32-C3 (裸机)',
    baseFeatures: [],
    audioFeature: 'audio',
    logDefault: 'none',
    template: 'templates/esp32c3',
    buildCmd: 'cargo build --release --target riscv32imc-unknown-none-elf',
    footprintEn: 'no_std + alloc · 128 × 128 RGB565 · 32 KiB framebuffer',
    footprintZh: 'no_std + alloc · 128 × 128 RGB565 · 32 KiB 帧缓冲',
    input: 'flush_spi',
  },
  {
    id: 'nuttx',
    preset: 'mcu_standard',
    surface: 'nuttx::NuttxFbSurface::open()?',
    en: 'Apache NuttX',
    zh: 'Apache NuttX',
    baseFeatures: ['nuttx'],
    audioFeature: 'audio',
    logDefault: 'none',
    template: null,
    buildCmd: 'cargo build --release --target riscv32imac-unknown-nuttx-elf',
    footprintEn: 'POSIX /dev/fb0 + nuttx-syslog · partial refresh',
    footprintZh: 'POSIX /dev/fb0 + nuttx-syslog · 支持局部脏区刷新',
  },
  {
    id: 'linux-fb',
    surface: 'linux::LinuxFbSurface::open()?',
    en: 'Linux fbdev',
    zh: 'Linux fbdev',
    baseFeatures: ['linux-fb'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: null,
    buildCmd: 'cargo build --release',
    footprintEn: 'mmap /dev/fb0 + evdev input · zero X11/Wayland deps',
    footprintZh: 'mmap /dev/fb0 + evdev 输入 · 零 X11/Wayland 依赖',
  },
  {
    id: 'linux-drm',
    surface: 'linux::LinuxDrmSurface::open()?',
    en: 'Linux DRM/KMS',
    zh: 'Linux DRM/KMS',
    baseFeatures: ['linux-drm'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: null,
    buildCmd: 'cargo build --release',
    footprintEn: 'KMS page-flip + VSync presentation feedback',
    footprintZh: 'KMS 翻页提交 + 硬件 VSync 呈现反馈',
  },
  {
    id: 'sdl',
    surface: 'sdl::SdlSurface::new("mirui", 800, 600)?',
    en: 'Desktop SDL2',
    zh: '桌面 SDL2',
    baseFeatures: ['sdl'],
    audioFeature: 'sdl-audio',
    logDefault: 'log-stderr',
    template: 'templates/desktop',
    buildCmd: 'cargo run --release',
    footprintEn: 'SDL2 window · CPU framebuffer',
    footprintZh: 'SDL2 窗口 · CPU 帧缓冲',
  },
  {
    id: 'wgpu',
    surface: 'wgpu_surface::WgpuSurface::new("mirui", 800, 600)?',
    factory: 'wgpu::WgpuRendererFactory',
    en: 'Desktop WGPU',
    zh: '桌面 WGPU',
    baseFeatures: ['wgpu'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: 'templates/desktop',
    buildCmd: 'cargo run --release',
    footprintEn: 'GPU shaders + 4x MSAA + winit event loop',
    footprintZh: 'GPU 着色器 + 4× MSAA + winit 事件循环',
  },
  {
    id: 'wasm',
    surface: 'web_canvas::WebCanvasSurface::new(canvas)?',
    factory: 'web_canvas::WebCanvasRendererFactory',
    en: 'WebAssembly',
    zh: 'WebAssembly',
    baseFeatures: ['web-canvas'],
    audioFeature: 'web-audio',
    logDefault: 'none',
    template: 'templates/wasm',
    buildCmd: 'trunk serve --release',
    input: 'canvas',
    footprintEn: 'HTML Canvas 2D · WebAssembly',
    footprintZh: 'HTML Canvas 2D · WebAssembly',
  },
  {
    id: 'android',
    run: 'run_android(android_app)',
    input: 'android_app',
    factory: 'wgpu::WgpuRendererFactory',
    en: 'Android',
    zh: 'Android',
    baseFeatures: ['wgpu-android'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: 'templates/android',
    buildCmd: 'cargo ndk -t arm64-v8a build --release',
    footprintEn: 'NativeActivity · WGPU',
    footprintZh: 'NativeActivity · WGPU',
  },
  {
    id: 'ios',
    run: 'run_ios()',
    factory: 'wgpu::WgpuRendererFactory',
    en: 'iOS 14+',
    zh: 'iOS 14+',
    baseFeatures: ['wgpu'],
    audioFeature: 'audio',
    logDefault: 'log-stderr',
    template: 'templates/ios',
    buildCmd: 'IPHONEOS_DEPLOYMENT_TARGET=14.0 cargo build --target aarch64-apple-ios --release',
    footprintEn: 'iOS · WGPU · Metal',
    footprintZh: 'iOS · WGPU · Metal',
  },
  {
    id: 'crossterm',
    surface: 'CrosstermSurface::open()?',
    factory: 'tui::TuiRendererFactory',
    en: 'Terminal (crossterm)',
    zh: '终端 (crossterm)',
    baseFeatures: ['crossterm'],
    audioFeature: 'audio',
    logDefault: 'none',
    template: null,
    buildCmd: 'cargo run --release',
    footprintEn: 'crossterm live TTY · HalfBlock / Braille / Kitty / Sixel · no GPU',
    footprintZh: 'crossterm 实时终端 · HalfBlock / Braille / Kitty / Sixel · 无需 GPU',
  },
  {
    id: 'tui',
    surface: 'MemoryTuiSurface::new(80, 24)',
    factory: 'tui::TuiRendererFactory',
    en: 'Headless TUI (tui)',
    zh: '无头终端 (tui)',
    baseFeatures: ['tui'],
    audioFeature: 'audio',
    logDefault: 'none',
    template: null,
    buildCmd: 'cargo test --features tui',
    footprintEn: 'zero-dep cell grid · ANSI diff snapshots · SSH / virtual TTY',
    footprintZh: '零外部依赖字符网格 · ANSI 差分快照 · SSH / 虚拟终端',
  },
];

export function supported(target, flag) {
  return target.id !== 'esp32c3' || !['sync', 'log-bridge', 'tracing-bridge'].includes(flag);
}

export function generate(target, { version, selected, log, preset, affine }) {
  const features = new Set(target.baseFeatures);
  for (const flag of selected) {
    if (supported(target, flag)) features.add(flag === 'audio' ? target.audioFeature : flag);
  }
  if (!supported(target, log)) log = 'log-max-level-warn';
  if (log !== 'default') features.add(log);
  if (target.logDefault !== 'none' && !log.endsWith('-bridge') && log !== 'log-max-level-off') {
    features.add(target.logDefault);
  }
  const source = version && version !== 'dev'
    ? `version = "${version.split('.').slice(0, 2).join('.')}"`
    : 'git = "https://github.com/W-Mai/mirui.git"';
  const parts = [source, 'default-features = false'];
  if (features.size) parts.push(`features = [${[...features].map(f => `"${f}"`).join(', ')}]`);
  const toml = `[dependencies]\nmirui = { ${parts.join(', ')} }`;

  if (preset === 'auto') preset = target.preset || 'desktop';
  const inputs = target.input ? [target.input] : [];
  const lines = ['let mut app = App::builder(surface)'];
  if (!target.factory && affine) {
    lines.push('    .affine()');
  }
  lines.push(
    `    .config(AppConfig::${preset}())`,
    '    .build();',
  );
  if (log === 'log-bridge') {
    lines.push('app.with_log(mirui::core::log::sinks::LogBridge::new());');
  } else if (log === 'tracing-bridge') {
    lines.push('app.with_log(mirui::core::log::sinks::TracingBridge::new());');
  }
  if (features.has('persistence')) {
    inputs.push('storage');
    const save = target.id === 'esp32c3' ? '' : '.autosave(200)';
    lines.push(`app.add_plugin(mirui::core::persistence::PersistencePlugin::new(storage)${save});`);
  }
  if (features.has(target.audioFeature)) {
    const sink = target.id === 'wasm' ? 'mirui::audio::WebAudioSink::new()'
      : target.id === 'sdl' ? 'mirui::audio::SdlAudioSink::new()' : 'audio_sink';
    if (sink === 'audio_sink') inputs.push(sink);
    inputs.push('AUDIO_BANK');
    lines.push(`app.add_plugin(mirui::app::plugins::AudioPlugin::new(${sink}, &AUDIO_BANK));`);
  }
  if (features.has('perf')) lines.push('app.add_plugin(mirui::app::plugins::FpsSummaryPlugin::new(120));');

  const body = target.run ? [
    'mirui::surface::wgpu_surface::wgpu_mobile_host("mirui", move |surface| {',
    ...lines.map(line => `    ${line}`),
    '    app',
    `}).${target.run};`,
  ] : [`let surface = mirui::surface::${target.surface};`, ...lines];
  const rust = ['use mirui::app::{App, AppConfig};', '', ...body].join('\n');
  const backend = target.template === 'templates/desktop' ? ` --define backend=${target.id}` : '';
  const command = target.template
    ? `cargo generate --git https://github.com/W-Mai/mirui-templates.git ${target.template} --name my-app${backend}\n# ${target.buildCmd}`
    : target.buildCmd;
  return { toml, rust, command, log, preset, inputs };
}
