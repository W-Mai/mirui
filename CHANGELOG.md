# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.66.0] - 2027-01-01

### Added

- **Desktop foundation widgets, overlays & `mirui-asset-viewport` (`mirui::ui::widgets`, `extensions/asset-viewport`, `mirui-schema`, `miril`, `gallery`)**:
  - Added `Disclosure`, `Tooltip` (with hover-delay idle wakeup and inherited overlay typography), `Dialog`, `FloatingPanel`, `Select`, `NumberInput`, `ColorPicker`, and `ContextMenu` with full reactive `#[property]` DSL bindings, fallback-aware inline text helpers, region hover cursors, and `DeferredCommands` helpers.
  - Added the standalone opt-in `mirui-asset-viewport` extension crate (`AssetViewport`, `SharedCanvasCamera`, `AssetViewportPlugin`) for interactive zoom/pan/grid/ruler/marquee asset viewports.
  - Added the **Material Studio** (`material_studio_demo`) mixed-widget Gallery showcase demonstrating system light/dark theme switching, reactive DSL controls, Undo/Redo, custom intrinsic leaf views, and desktop overlays.
- **System color scheme, custom window chrome & desktop backend parity (`mirui::ui::theme`, `mirui::surface`, `mirui::input`, `mirui::app`)**:
  - Added `ColorScheme`, `ThemeSource::system()` / `ThemeSource::system_pair(...)`, live OS theme detection and `InputEvent::ColorSchemeChanged` tracking, and automatic window chrome theme synchronization (`Surface::set_window_theme`) across `winit` (`Softbuffer`, `Wgpu`, `WgpuHost`, `MobileWgpu`), macOS `SdlSurface` / `SdlGpuSurface`, `WebCanvasSurface` (`prefers-color-scheme`), and `CrosstermSurface` (OSC 11 / `$COLORFGBG`).
  - Added `WindowChrome`, `WindowControl` (`Close`, `Minimize`, `Maximize`, `Fullscreen`, `TitleBarDoubleClick` honoring macOS `AppleActionOnDoubleClick`), `WindowDragRegion`, `CursorIcon` / `HoverCursor`, `FileDrop` events, and `WgpuHost`, aligning windowing and clipboard capabilities across `softbuffer`, `wgpu`, `sdl`, `sdl-gpu`, and `web-canvas`.
- **Demand-linked `Grid`, responsive `@parent`, `DimensionExt` & non-rectangular display contours (`mirui::ui::layout`, `mirui::surface`, `miril`, `mircc`, `mirvm`)**:
  - Added demand-linked `Grid` + `Track` (`px`, `percent`, `fr`, `auto`, `auto_fit`) sharing the track solver kernel with `Table`, plus `align_self`, `right` / `bottom` / `inset`, sparse `AspectRatio`, const-folded `DimensionExt` (`100.pct()`, `24.px()`, `1.em()`), and unified responsive `style` / `class` / `$` / `@` bindings across layout properties.
  - Added `DisplayContour`, `FollowContour` (with straight-band scroll-blit reuse), `ConcentricRadius`, default safe-area root, `IgnoreSafeArea`, `SafeAreaPadding`, separated physical `screen_insets`, `Surface::screen_radius`, and OLED dark theme support.
- **Runtime TTF fonts, custom leaf intrinsic sizing & text editing ergonomics (`mirui::render::font`, `mirui::ui`, `mirui::ui::widgets::text_editing`)**:
  - Added paged-atlas `RuntimeTtfFontProvider` behind `runtime-ttf` with `RuntimeTtfBytes::from_owner` and zero-copy POSIX `RuntimeTtfBytes::from_file_mmap`, scoped `FontProvider::with_raster`, and `PixelGrid` parity.
  - Added safe `View::with_intrinsic_size` and `IntrinsicSizeCtx` for external custom leaf widgets, `SuppressFocusRing` for custom focusable editors, built-in `Primary+Z` / `Primary+Shift+Z` / `Primary+Y` Undo/Redo in `TextEditing` (with history-aware coalescing and multi-patch batch restoration), blur-on-blank-click, and decoupled `TextInput` `focus_border_color` / `selection_color` / `preedit_underline_color`.
- **Hardware 2D blitters, double-buffered Age-1 scroll blits & ESP32-S31 silicon benchmarks (`mirui::render::sw`, `mirui::surface`, `xtask`, `docs/`)**:
  - Added the `PixelBlitter` hardware 2D blitter hook (`fill_rect` / `copy_rect` / `blend_rect`), `TexturePixelsMut::alpha_mode`, Age-1 previous-framebuffer scroll blitting via `PixelTransport::transfer_slice` + `texture_scroll_from_prev` (with Age-2 fallback), opt-in `SdfGlyphCache`, crisp quad lines, and 32-bit RGB565 SWAR spans.
  - Added real-silicon **ESP32-S31** `mirui-bench` profiles (**E-523** Embedded Crisp / **C-1352** Compact Crisp, 100% golden `fbHash` verified), versioned golden hash preservation (`byVersion`) in `xtask bench`, and bilingual ESP32-S31 tuning guides covering 250 MHz Octal PSRAM, hardware 2D PPA / `DMA_AXI`, and Core 1 QSPI `RAMWRC` multi-band flushing.
- **Dynamic modules, Live-Link v1, AOT diagnostics & Gallery (`mircc`, `mirvm`, `mirx`, `extensions/live`, `gallery`, `docs/`)**:
  - Added the canonical `mirx` QOA `AUDIO` chunk with zero-alloc clip streaming and spectrum signal, WASM image/audio/SVG/TTF bakers, `PinModule` standalone storage, multi-level power management (`KeepAwake`) and system display rotation (`DisplayChanged`), host singleton model bindings + stateful `.mrapi` stubs, differential `.mirx` upload with Castagnoli CRC-32C digests and hot-reload asset reuse, and decoupled AOT `device` diagnostics (`#[model(inspect)]`, perf/trace/layout/node/logs/crash/screenshot).
  - Added the shared `mirui-live` CLI (`mircc live` and standalone binary) with ADB-style `devices --probe` discovery, `mircc preview` physical display geometry / `--device` sync / animated 2D↔3D `Explode3DView`, extended `#[preview]` physical display metadata, and illustrated Gallery demos (**Marble Workshop**, **Shell Town**, **Pixel Loom**, **Moss Study**, **Tidal Atlas**, **Echo Walker**, plus updates across **Pixel Flight** and **Marble Play**).
- **LLM index & community showcase (`gallery/web`, `docs/`, `README*`)**:
  - Published `https://mirui.rs/llm.txt` alongside `https://mirui.rs/docs/llms.txt` and expanded the `Built with mirui` showcase to 14 projects, adding [`FrostMiKu/su`](https://github.com/FrostMiKu/su) (`Su / 溯`).

### Changed

- **Breaking** — Switched `@width` / `@height` to query the widget's own resolved size, added `@parent.width` / `@parent.height` for direct parent queries, and removed `container: true` (`LayoutContainer`).
- **Breaking** — Changed `App::new` and `App::builder` default theme to `ThemeSource::system()`, following the OS light/dark color scheme on desktop/web/TUI hosts while defaulting to `"dark"` on embedded/headless targets.
- **Breaking** — Unified the layout solver onto `SnapshotTree` (removing the legacy `LayoutNode` track and splitting `layout/{mod,sync,local_fast}` with `LayoutInputStamp` and `LocalLeafPolicy`), and reset the pre-1.0 Live-Link wire protocol and manifest version to `v1` (failing fast on mismatch).
- **Rendering, GPU, layout & VM performance (`mirui`, `mirvm`, `mirui-schema`, `mirui-sprite-stack`)**:
  - Accelerated software rasterization and scrolling with axis-aligned quad blit fast paths, hoisted SWAR RGB565 DDA blending, Q32.32 affine and accelerated projective quad stepping, physical-pixel wheel/trackpad scroll quantization with a subpixel accumulator, `SingleLineReflow`, batched `RasterStrike` / `SdfGlyphCache` runs, passthrough occlusion pruning, and small integer rounded-rect fills.
  - Batched `wgpu` CPU-staged uploads, coalesced instanced fills/borders/glyphs, and cached bind groups; optimized `mirui-sprite-stack` 3D perspective rasterization, greedy terrain meshing, and RGB565 output; deduplicated cross-crate `NativeProfile` tables and `instantiate_installed` thunks.

### Fixed

- Fixed macOS IME commits swallowed by `winit 0.30` (non-marked `insertText`, KVO/reattach safety), SDL/SDL-GPU IME caret mapping, composing-key suppression, and empty preedit draining, fractional HiDPI scale handling, and symmetric half-leading distribution in `Text` vertical centering.
- Fixed `FontToken::FALLBACK` lookup in inline/overlay widgets, inherited overlay typography in `Tooltip`, idle desktop wakeup for `Tooltip` hover delays, multi-patch `TextDocument::apply_batch` Undo/Redo selection restoration, automatic `ThemeSource::system_pair` activation when custom themes are registered after `AppBuilder::build()`, and retired-model Undo guards.
- Fixed `Grid` `Em`/`Percent` sizing, `AspectRatio` wrap/container bounds, redundant `fast_leaf` double-clamping, `FollowContour` scroll/corner bounds and root `screen_insets`, Age-2 scroll cancellation, `LiveHost` atomic framebuffer freeze during RLE screenshot paging, AOT diagnostics zero-alloc / MTU framing / log wrap safety, `mirui-sprite-stack` RGB565 raster guards, and `no_std + gallery` pure-`Fixed` builds.

## [0.65.0] - 2026-12-28

### Added

- **Headless TUI backend, Crossterm surface & online terminal Gallery (`mirui::surface::tui`, `mirui::render::backends::tui`, `gallery/web`)**:
  - Added the `#![no_std]` + `alloc` `tui` core (`TerminalFontProvider`, 20-byte `DoubleCellGrid`, `AnsiDiffEncoder`, `TuiRenderer`, `MemoryTuiSurface` with `set_color`, HalfBlock / Braille / Kitty graphics protocols, and inline viewport) alongside the desktop `crossterm` backend (`CrosstermSurface` and PTY input).
  - Added `VtInputDecoder` (UTF-8, ECMA-48 CSI / SS3 / CSI-u, SGR-1006 mouse, and bounded split bracketed paste), 4 interactive TUI Gallery demos (`tui_workbench`, `tui_ops`, `tui_agent`, `tui_editor`), and a live bundled xterm.js terminal stage in `gallery/web` reusing the unified `.stage` frame, `Fit` full-stage grid sizing, and symmetric GUI/TUI View Transitions.
- **Built-in virtualized `CodeEditor` & rich text primitives (`mirui::ui::widgets::code_editor`, `mirui::text`, `mirui::render`, `mirx`)**:
  - Added `CodeEditor` with soft wrap, 8 built-in syntax lexers, 64-line lexer state checkpoints (64× lower RAM on 100k-line files), inline diagnostics, autocomplete popovers, split view, `ScrollConfig.keyboard`, and 100k-line `code_editor` / `code_editor_compact` Gallery demos.
  - Added pluggable `TextDocument`, `IndexedTextBuffer`, `InlineHistory`, `TabSize`, `TextInputCaret`, `TextStyle`, 7-byte `GlyphStyle`, `TextSpan` (with `UnderlineStyle::Curly` preflight), the symbolic `FontProvider` seam, and `mirx` scene style/overlay support.
- **Desktop/TUI widgets, keyboard focus & post-children overlay pass (`mirui::ui`, `mirui::input`, `gallery`)**:
  - Added `KeyboardFocusPlugin`, `Keymap` / `HelpBar`, `Dimension::Em`, `ColorToken::Focus`, `Outline`, CSS border-box inset, post-children overlay rendering, and `PaintPhase::AfterChildren`.
  - Added `Scrollbar`, `Divider`, `Table`, `ListSelection`, `Popover`, `SplitPane`, `TreeView` (with connected tree guides), `Spinner`, widget recipes, and the flagship cross-backend **Ops Workbench Studio** (`workbench`).
- **Micro-MCU SRAM band rendering, unified `PixelTransport` & zero-heap fonts (`mirui::surface`, `mirui::render`, `mirui::text`, `mirui::app`)**:
  - Added unified `PixelTransport`, `BandSurface` strip rendering, `FramebufSurface` DMA, `DoubleBuffered` Age-2, `BandStripIter`, `SwBandRenderer`, and `SwRenderer` `target_origin` with pre-flatten off-band path/stroke culling.
  - Added `StaticBitmapFont` + `FontProviderStorage` for zero-heap Flash-resident fonts, `TextEngine::SIMPLE` backed by `textflow-rs 0.5`, `SwQuality::CRISP`, `SwRasterizer::with_rects_only`, and `AppBuilder` `ResolveFonts` typestate DCE.
- **`no_std` benchmark suite, silicon telemetry & formal verification (`benchmarks/mirui-bench`, `xtask`, `proofs/`)**:
  - Created `mirui-bench` (`#![no_std]`, 24 workloads across Compact/Embedded/Rich tiers, `ScoreCard v1`, `BenchSurface`, `BenchHybridRenderer` wired with `compose_backend!`, `MemoryProfiler`, pure-Rust ELF32 footprint parser, golden PNG & FNV-64 banded hash verification, and same-source `mirvm` parity).
  - Refreshed real ESP32-S3 and ESP32-C3 silicon captures (SRAM band rendering, `SnapshotTree`, `TextEngine::SIMPLE`, Embedded Crisp) and added 12+ new Kani proofs plus widened Miri coverage across band culling, quad spans, arc cursors, pixel transport, `SnapshotTree`, `mirx` CMAP, raster joins, `LayoutInsets`/`Em`, `IndexedTextBuffer`, `SplitPane`/`Popover`, `DoubleCellGrid`, and `CodeEditor` checkpoints.
- **Ring-bound bilingual manual, live GUI/TUI split view & community showcase (`docs/`, `README*`, `gallery/web`)**:
  - Redesigned the bilingual documentation into a ring-bound manual featuring live GUI + terminal split-view workbenches with shared selections/notes/telemetry, orthographic handheld tilt diagrams, bilingual guide index, motion-preference controls, redesigned benchmark telemetry cockpit, and refreshed homepage platform targets.
  - Expanded the `Built with mirui` showcase to 13 open-source projects, adding `AIGO-RS`, `ESP32-S3 Five-UI`, and `ESP32-S3 1.85C`.

### Changed

- **Breaking** — Unified wall and simulation clocks onto `mirui::core::time` (process wall/profiling clock) and instance-local `ecs::MonoClock::manual()` / `AppBuilder::manual_clock()`, removing `mirui::core::time::mock`.
- **Breaking** — Enforced `AppBuilder` `ResolveFonts` typestate DCE, flattened retained `LayoutSnapshot` into `SnapshotTree` (64-byte `SnapshotNode`), split `PropertyAnimationPool` into demand-driven field and style drivers, split `SwRasterizer` into 7 static-dispatch ops with lazy-boxed `SwScratch`, updated `mirx` scene style/overlay and prebuilt `.mrvm` schema ABI, and switched internal maps to `FxBuildHasher` (dropping `foldhash`).
- **Performance, stack & memory footprint (`mirui`, `mirx`, `textflow-rs`)**:
  - Upgraded to `textflow-rs 0.5.0` with `has_kerning` fast paths, unpinned `FontProvider` vtables, switched paint traversal to an iterative walk (cutting bare-metal peak stack under 5 KiB), added zero-heap `ThemeCatalog` builtins and demand-driven `WidgetTexture` / `TextInput` / input drivers, added affine scanline quad rasterization, Kani-verified 5-bit RGB565 blending, analytic circle-border and 1:1 RGB565 glyph fast paths, fixed-box intrinsic leaf local text relayout, and `mirx` CMAP binary search.

### Fixed

- Fixed Linux `target_os = "linux"` test `cfg` gating for `wayland_clipboard_contracts` (`validate_mime` / `ClipboardResponse::reject`), ensuring Linux Miri verification compiles cleanly.
- Closed the `frame.render_region` perf span before `frame.flush` inside `present_frame`, restoring strict render-before-flush trace ordering.
- Hardened stroke join normals, `NonZero` outline fills, and round inner-join cusp clamping; fixed `path.rs` non-wasm `dead_code` cfg gating, field animation driver installation on mount, conservative MCU `CodeEditor` `LineCache` / `ShapeScratch` sizing, `VtInputDecoder` split escape/paste handling, `BandSurface` gating for readback benchmarks, `surface_size_probe` builder wiring, and `xtask release` retry/timeout and tarball trimming.

## [0.64.0] - 2026-12-23

### Added

- **Multi-layer overlays, safe areas & application lifecycle (`mirui::app`, `mirui::ui`, `mirui::surface`, `mirui::ecs`)**:
  - Added same-display multi-layer overlay management (`AppLayer::{Bottom, Main, Top, System}`, `AppLayers`, `App::{root, detach_root, detach_layer, despawn_root, despawn_layer}`) with reused stage storage for steady-state layer toggles.
  - Added `FpsLimit` (`From<u32>`, `From<Option<u32>>`, `From<NonZeroU32>`), `AppBuilder::{max_fps, sleep}`, `App::{set_max_fps, max_fps}`, `DeferredCommands::{exit_app, request_exit, suspend, resume}`, and `ecs::FixedTimestep` zero-allocation fixed-step accumulator with sub-millisecond precision and spike clamping.
  - Added `RespectSafeArea` modes and edge masks, `SafeAreaSignal`, `HostCapabilities`, `WindowModeControl`, `ScalePolicy`, `PresentFilter`, `PresentationSurfaceBuilder`, and `WakeLockSurfaceBuilder` (`keep_screen_on`), alongside `FramebufSurface` zero-heap borrowed buffers, input forwarding, and fallible flush.
- **Spatial focus navigation, drag-and-drop & multi-pointer/gamepad input (`mirui::input`, `mirui::ui`)**:
  - Added spatial 2D directional focus navigation, `FocusScope` modal traps, declarative `InitialFocus` for `ui!` modals, and high-level `App` focus methods.
  - Added the `Draggable` / `DropTarget` drag-and-drop protocol with `DragEnter`, `DragOver`, `DragLeave`, `Dropped`, auto-imported `DropSelectors` in `ui!`, and split-signal `DragDropSignal`.
  - Added concurrent multi-pointer gesture routing with targeted multi-touch pairing, zero-allocation `KeyboardState` and `InputDeviceSignal` resources, zero-allocation `GamepadPlugin` (SDL2 and Web Gamepad backends), and outer captures in responsive layout bindings.
- **Image slicing, tiling, node opacity & indexed textures (`mirui::render`, `mirui::ui`)**:
  - Added `BlitOptions`, `Blit` `src_rect` cropping, `ImageMode::Repeat` tiling, CSS-order `NineSlice`, and `PaintCtx::{blit, blit_with}` across `SwRenderer`, `wgpu`, `sdl_gpu`, and `web_canvas`.
  - Decoupled `NodeOpacity` from `OffscreenRender` with alpha propagation through `PaintCtx`.
  - Added zero-copy `Texture::repaletted` (`Decoded` and indexed palettes) with stack-LUT I4/I8 fast software blits, plus unified `Frames` / `LiveFrames` MIRX loaders.
- **Audio mixing & storage/persistence (`mirui::audio`, `mirui::core::storage`, `mirui::core::persistence`)**:
  - Added `MixBus` routing, reactive `bus_gains` on `AudioState` / `AudioStateSignal`, live gain control, voice priority stealing, sidechain ducking, unified `AudioCommand::{Play, Tone}`, and native `CpalAudioSink` behind the `cpal-audio` feature.
  - Added `PersistenceHandle` (compile-time scoped via `HandleSaveTarget`), single-allocation `SharedStorage`, OS data-directory helpers, `FileStorageOptions` / `FileStorageOpen`, and corrupt-store quarantine.
- **Sprite-stack 3D rendering (`mirui-sprite-stack`)**:
  - Added 3D `Camera` roll, unit-explicit `Camera` (`*_deg`) / `FrameCamera` (`*_rad`), `CameraPoint`, `WorldRay` viewport ray/plane picking, and public `ViewProjection` projection/unprojection APIs.
  - Added anisotropic `Pose` scale, rigid `Pose::compose`, `StackVisual` visibility/tint (`StageCommands::set_visible`), depth-tested blending (`BlendMode::Add`), `DepthSegment`, `TexturedQuad`, and a translucent pass.
  - Added stack-safe footprint caching, a steep-face rasterizer, opt-in `OrthoShell` (`OrthoShellLevel`), and explicit `Sync` `ParallelWorkspaces` for multi-threaded desktop band rendering.
- **MIRX streaming, custom codecs & Studio tooling (`mirx`, `mircc`, `mirvm`, `xtask`, `docs/`)**:
  - Added `mirx` `ReadAt` `StreamReader`, `Texture::plan_mirx_region`, configurable `SourceMirxLoader` options, custom `CodingId` bands, and stateful `UnitCodec` hooks.
  - Added `mircc` extension inspectors, ext-pack container validation, bundled `ui_geist.mirx` font for standalone crates.io installs, upgraded preview device frames with 540 ms chassis morphing, and Studio HUD refinements.
  - Added `mirui-test-support`, the `cargo xtask ci test-layout` CI/release gate, bilingual automated test architecture and performance tuning guides with a 3-level collapsible docs sidebar, and a zero-overhead formal verification suite (`cargo xtask verify [verus|miri|kani]`) covering `Fixed`, Flexbox layout, the 6-layer dirty-region pipeline, the 6-layer software renderer, and all 6 `mirx` layers.

### Changed

- **Breaking** — Unified `AppBuilder` and `AppConfig` with automatic default system/clock installation, replaced `FrameRateCapPlugin` with `FpsLimit` + `AppBuilder::{max_fps, sleep}` + `App::{set_max_fps, max_fps}`, introduced `DefaultRenderer`, non-generic `Plugin`, and cache visitors, returned `&mut App` from runtime setters, and replaced direct `App.root` field access with `App::root()` and layer lifecycle methods (`AppLayer` / `AppLayers` moved to `mirui::ui::layers`, `RenderViewport` moved to `mirui::surface`).
- **Breaking** — Decoupled `mirui` `Paint`, `LineCap`, `LineJoin`, and indexed `Texture` from `mirx` types, converged `mirx` container reader DCE, extension traits, view naming, and symmetric `Document` API, unified `from_mirx` entry points, and removed mismatched `ColorFormat` native manifest aliases.
- **Breaking** — Introduced surface capability traits and unified platform surface builders (`ScalePolicy::ByteBudget`, tuple `Virtual` constructors, `WakeLockSurfaceBuilder`, `GamepadPlugin::{headless, platform}`).
- **Breaking** — Moved `NodeOpacity` off `OffscreenRender`, standardized `NineSlice` to CSS top/right/bottom/left order, folded `tile_size` into `ImageMode::Repeat`, made `MixBus::new` fallible, and unified `AudioCommand::{Play, Tone}`.
- **Breaking** — Tightened `mirui-sprite-stack` APIs with unit-explicit camera fields, typed `CameraPoint` / `OrthoShellLevel` / `DepthSegment` / `TexturedQuad`, and `pub(crate)` `Tint`.
- **Rendering, layout, text, memory & MCU performance (`mirui`, `mirx`, `mircc`, `mirui-sprite-stack`)**:
  - Added O(dirty) fixed-box leaf layout, monotonic ancestor `subtree_bounds` expansion, deferred display bindings under `Hidden` subtrees with wake-on-unhide, collapsed redundant frame flushes, and preserved hit geometry across size-preserving local leaf updates.
  - Added an analytic arc scanline rasterizer (32-bit half-plane bounds, sector bounding boxes, multiply-only radial AA), span blending in `fill_aa_band`, RGB565 / RGB565Swapped binary glyph span fast paths, 1:1 and 2:2 RGB565 same-format fast blits, and pure 32-bit arithmetic across `blit_fast` and `mirui-sprite-stack` quad rasterizers (eliminating `i128` / `i64` software-division overhead on RV32IMC).
  - Combined in-place text updates (`TextLayoutOps::update_in_place`), added O(E) gap-free tail truncation in `TextLayoutCache::compact_outputs`, cached resolved font stacks by revision, added single-face typeface and MIRX glyph-ordinal fast paths, eliminated soft-float Q24.8 conversions, added font-only MIRX open, gated `complex-scripts`, and shrank resident widget, layout, change-queue, and text cache memory.
  - Deduplicated event monomorphizations, gated unused observers, relocated all inline unit tests into per-crate `tests/unit/` directories, switched `[profile.dist]` to size-optimized fat LTO (`opt-level = "s"` with hot crates at `opt-level = 3`), and upgraded `hashbrown`, `sdl2`, `drm`, `signal-hook`, `x11rb`, and `pollster`.

### Fixed

- Fixed Flexbox grow/shrink distribution defects, multi-line cross-size measurement for `FlexWrap::Wrap` containers, `FlexWrap::Wrap` root `Dimension::Content`, and `Fixed::ceil` upper-bound overflow.
- Fixed software renderer edge/overflow defects discovered under formal verification (`rounded_rect_coverage` Q24.8 squaring overflow for `r >= 2048` and negative radii, quad fixed-point overflow, preserved color alpha on quad and transformed paths, `overwrite_rect` target bounds clamping, degenerate-size / out-of-bounds clip guards across blit paths, and `partial::{dirty_rect, extract_region}` empty/short-buffer guards).
- Fixed 12 untrusted-wire, overflow, DoS, iterator, and 32-bit portability defects across `mirx` layers (empty-region loops, nested `GroupBegin` skip-target validation, `GlyphPose` `i32::MIN` tangent overflow, font table `usize` overflow and zero-alignment guard, `FrameMap` / `FrameTiming` / `FrameSelector` / `FrameDelta` edge cases, and 32-bit chunk/coding table bounds), forwarded caller `PayloadLimits` on `Reader::open_with`, and removed a reachable `unreachable!` panic in `MirxFramesError`.
- Fixed suspend/quit flush ordering, Web visibility/fullscreen/audio/wheel edge cases, Android Back, `PointerCancel`, `MonoClock` drift, Linux/NuttX `scale != 1` logical dimensions and additive `linux-fb` + `linux-drm` feature builds, `SlowSurface` forwarding, `RootBuilder` `#[must_use]`, and `Runner` drop lifecycle.
- Fixed `mirui-sprite-stack` near-plane clipping, overflow-guarded depth interpolation, saturating sprite bounds, `OrthoShell` peak memory budgets, `VoxelScratch` zero-axis validation, and MCU stack usage on unstyled draws.
- Fixed `FocusScope` trapping across blocked/hidden/detached controls, drag cancellation leaks, multi-pointer scroll-claimed cleanup, WebAudio ducking/voice reaping, `PersistenceHandle` borrow safety across restore callbacks, and `mircc` preview resize/morph overdraw and 4× watch strap tuck.

## [0.63.0] - 2026-12-20

### Added

- **Built-in native desktop preview & `.mirx` Asset Studio (`mircc preview`)**:
  - Added the `mircc preview` subcommand with interactive desktop windowing on macOS, Windows, and Linux GNU plus headless `--snapshot` PNG export across all targets (including static musl builds) for live `.rs`, `mirvm.toml`, and `.mirx` inputs.
  - Built the interactive Studio HUD with frosted stage dock, Preview Matrix switcher, abstract device form factors, spring-animated stage transitions, dark/light theme sync, keycap hints, state-preserving file hot reload, and native desktop audio playback (macOS AudioToolbox, Windows winmm, Linux runtime ALSA).
  - Added the `.mirx` Asset Studio for `IMAGE`, `FONT`, `VECTOR`, `FRAMES`, and `AUDIO` chunks with aspect-safe zoom/pan/trackpad gestures, contact-sheet overview, pixel grid, eyedropper, and RGB565/RGBA PNG export.
  - Added the animated State sidebar backed by `mirvm::inspect` for live editing of scalar, `String` (with IME and Esc revert), `Color`, `Option`, `Enum`, struct, tuple, and collection fields.
- **Softbuffer desktop surface & presentation pipeline (`mirui::surface::softbuffer`, `mirui::preview`)**:
  - Added `SoftbufferSurface`, `SoftbufferConfig`, and `SoftbufferHost` behind the `softbuffer` feature with monitor-refresh pacing via `FrameRateCapPlugin`, pointer cursor switching, macOS triple-buffered `IOSurface` presentation, multi-rectangle `DamageRects` tracking (up to 8 disjoint rects), and strided RGBA-to-BGRA/XRGB packing.
  - Extended `mirui::preview::save_png` to support `RGB565` framebuffers via `TexturePixelsMut::copy_region_from`.
- **Pointer buttons, trackpad gestures & targeted invalidation (`mirui::input`, `mirui::ui`, `mirui::render`)**:
  - Added `PointerButton` on pointer press/release events, `InputEvent::Pinch` for trackpad magnification, and entity-local node events `PointerDown`, `PointerMove`, `PointerUp`, `PointerCancel`, `Wheel`, and `Magnify`.
  - Added `Commands::invalidate_local_rect` for sub-entity partial damage, `PaintCtx::replay_transformed` for zero-allocation transformed `SceneOp` replay, `TexturePixelsMut::copy_region_from`, and `Renderer::recycle_sampled_target` for readback buffer pooling.
- **Dynamic model reflection & Web Playground recursive inspector (`mirvm`, `mircc`, `extensions/live`, `docs/`)**:
  - Added `mirvm::inspect`, `SectionKind::ModelTypes`, and strippable `ModelTypesSchema` reflection metadata in `MRVM` modules for recursive runtime inspection and mutation of nested models, enums, structs, tuples, and collections.
  - Upgraded the Web Playground State drawer to a recursive `mirvm::inspect` tree editor with live `String`, `Color`, and `Enum` editing and `mirui-live` zero-allocation field sync.

### Changed

- **Breaking** — Added `button: PointerButton` to `InputEvent::PointerDown` and `InputEvent::PointerUp`.
- **Breaking** — `query!(mut T)` now yields `Mut<'w, T>` guards that lazily mark component revisions changed only on actual mutable dereference.
- **Breaking** — Removed the board-specific `--cfg mirui_esp32c3` `link_section` placement attribute in favor of firmware linker scripts.
- **Breaking** — Unified `mirvm` dynamic model and component storage onto `VmFieldStorage` alongside `SectionKind::ModelTypes` reflection metadata.
- **Software renderer, layout, text & runtime performance (`mirui::render::sw`, `mirui::ui`, `mirui::text`, `mirui::ecs`, `mirui::app`)**:
  - Accelerated software rasterization with integer `rounded_row_spans` for rounded rectangles, capsules, and circles (plus a 4-corner-symmetric fast path for `r <= 16`), active-edge-table (AET) scanline polygon rasterization, RGB565 span blending, fast 1×/2×/DDA/rounded blits, tiled single-sweep RGBA8888 IIR blur with in-place 2×2 HiDPI downsampling and pooled readbacks, exact 1:1 1/2/4/8-bpp coverage glyph blitting, and solid glyph cell fast paths.
  - Added opaque ancestor `Style` occlusion culling and opaque root clear skipping, separated geometry and paint-only invalidation tiers across `ecs`, `render_system`, and `hit_test`, staged single-pass text layouts while preserving `PaintOnly` on unchanged-size text updates, and settled idle input, lifecycle, and reactive passes in O(1).
  - Split cold layout/render/app paths for 32 KiB instruction caches, gated inner-loop trace spans behind the `perf` feature, skipped per-glyph `AtlasMap` re-validation in `mirx`, and switched OpenType coverage/class lookups to binary search.
- Removed manual soft-wrap line breaks from workspace `README.md` files.

### Fixed

- Kept `Transform::classify()` exact for pure translations and scaled/clamped rounded quad radii consistently in `SwRenderer`.
- Expanded partial damage intersecting `BackgroundBlur` to its full blur sample bounds to eliminate edge ghosting during animated transitions.
- Ignored hidden reactive branches during preview overlay hit-testing so pointer events reach the guest canvas reliably.
- Fixed indexed-texture eyedropper/PNG pixel decoding, nested-`App` `OwnerGuard` handling during `text_input::flush`, and Web Playground theme isolation when switching projects.
- Fixed child scroll offset sign in opaque ancestor occlusion culling, packed `LayoutEntry` width and staged state into 8 bytes to preserve embedded text cache budgets, pre-allocated `LayoutSnapshot.visual_dirty_updates` for zero-allocation first paint-only frames, and restored unconditional pre-tick event notification flushes and idle surface geometry sync.

## [0.62.0] - 2026-12-17

### Added

- **Application builder, presets & step outcomes (`mirui::app`, `mirui::render`)**:
  - Added `App::builder(backend) -> AppBuilder` and `AppConfig` (`AppConfig::mcu_standard()`, `AppConfig::desktop()`, `AppConfigError`), plus runtime setters `App::set_fonts` and `App::set_text_layout_limits`.
  - Added `SwRendererFactory::affine()` to omit projective rasterization from affine-only firmware.
  - Added `App::try_step(&mut self) -> Result<StepOutcome, RenderError>`, `StepOutcome` (`Idle`, `Presented`, `Quit`), and `App::update_tick(&mut self) -> bool`.
- **Streaming storage snapshots, resource overlays & scoped log subscriptions (`mirui::core`)**:
  - Added `mirui::core::storage::{StreamingStorage, Reader, Writer}` and `StorageError::UnexpectedEof` with atomic replacement and pinned snapshots readable across replacement/removal (`MemoryStorage`, `FileStorage`, and `impl<S: StreamingStorage> AssetReader for storage::Reader<S>`).
  - Added `mirui::core::resource::{SharedBytes, ResourceLayer}`, `ResourceManager::overlay()`, and `LoadContext::take_mapping()` for zero-copy mapped byte sharing and scoped resident overrides.
  - Added `mirui::core::log::{subscribe, Subscription}` for scoped process-wide log listeners alongside application sinks.
- **Authoring macros & widgets (`mirui-macros`, `mirui`, `miril`)**:
  - Added `#[component(require(...))]` same-entity companion component requirements and constrained properties with compile-time cycle diagnostics.
  - Re-exported built-in icon constants (`mirui::ui::icons::*`) in `mirui::prelude`, added mount-time `id:` expressions and literal forward references in `ui!`, and made `Icon.color` reactive.
- **Dynamic module profiles, preflight, audio & formatting (`mirvm`, `mircc`, `mirx`)**:
  - Added `mirvm::VmLimits::{mcu_standard(), desktop()}` (with `predecode_instructions` and `asset_bytes`), `NativeProfile`, `ModuleResourcesPlugin::from_profile`, `VmRuntime::from_profile`, `VmRuntime::check_native_imports`, `Module::native_issues` (`NativeSupport`, `NativeIssue`, `NativeMismatch`), transactional two-phase `VmRuntime::activate_reload`, `VmRuntime::take_last_trap`, `ModuleLoader::with_max_source_bytes`, and native slice projections / borrowed UTF-8 strings.
  - Added `mirvm/audio` and `mircc/audio` features exposing `mirui_audio` to dynamic modules, plus `mirvm` `mirx-api` and `native-catalog` features for MCU Flash trimming.
  - Added `mircc::format_ui_macros`, `mircc fmt [--check] [--stdin]`, `mircc link` (firmware `native_profile!` linker), `mircc completions`, `Compiler::with_native_uses` / `CompileOutput::native_uses`, and executable/instruction/section byte breakdowns + `--json` output in `mircc inspect` (including `.mrapi` and generated `device.rs` profiles).
  - Migrated the `mircc` CLI to `clap` + `clap_complete` (behind the optional `cli` feature so library/WASM builds stay dependency-free), unified `compile`/`pack`/`check` into the compiler-first default entry (`mircc [--check] <input.rs|mirvm.toml|dir>`), enabled `audio` by default for the CLI, and added cross-platform release packaging via `cargo-dist` + `publish-extras.yml` (Homebrew `W-Mai/homebrew-cellar`, Scoop `W-Mai/scoop-bucket`, npm `mircc` & `@mirui-rs/mircc` via OIDC, PyPI `mircc` binary wheels via OIDC, GHCR `ghcr.io/w-mai/mircc`, shell/PowerShell/MSI installers, and `cargo-binstall` metadata).
  - Added `mirx::scene::VectorView::decoded_bytes()`.
- **Live-Link streaming flash staging, preflight & device logs (`extensions/live`)**:
  - Added `LivePreview` dedicated preview host with checkpoint/rebuild, `LiveHost::attach_with_profile`, `LiveHost::with_module_storage` streaming uploads into `StreamingStorage`, `LiveLimits::mcu_256k()` (64 KiB payload + 24 KiB heap reserve), session-scoped `TransferId` with cumulative ACKs and selective suffix replay, `QueryCaps` / `CapsManifest` / `DeviceManifest` + `preflight` feature, `RenderStatus` (`0x8b`) + `LivePollReport::step`, and best-effort byte-budgeted device log mirroring.
- **Playground Studio & documentation (`docs/`)**:
  - Added multi-file **Pace** watch (`Watch` / `Compact` / landscape `Split`) and Web Audio **Chimes** presets, `Format ui!` Wasm formatter button/shortcut, animated hardware device frames, Device Logs console, live device preflight diagnostics mapped to source ranges, and host-supplied preset packs + `#toolbar-extra` slot on `MirvmPlayground.vue`.
  - Restructured English and Chinese documentation symmetrically under `docs/en/` and `docs/zh/`, added versionless `mirui.rs` routes (`/playground/`, `/zh/`, `/en/`, `/docs/latest/`, `/llms.txt`) with a smart root `/404.html` fallback, and expanded the `Built with mirui` showcase to 10 projects with dual-row animated README marquee SVGs.

### Changed

- **Breaking** — Reorganize the `mircc` CLI onto `clap` + `clap_complete`: compiling and bundling is now the default action (`mircc [--check] <input.rs|mirvm.toml|dir>`, replacing `compile`/`pack`/`check`), `native-profile` is renamed to `mircc link`, output flags unify to `-o`/`--out`, `--mrvm`, and `--bind`, and `mircc` enables `audio` by default.

- **Breaking** — Unify nanosecond timing accessors and fields from `*_nanos` to `*_ns` across `FrameTimings` (`phase_ns`, `phase_wall_ns`, `input_ns`, `systems_ns`, `layout_ns`, `render_ns`, `flush_ns`, `seed_prev_ns`), `TimingSample` (`wall_ns`, `thread_cpu_ns`), `PhaseStatistics` (`avg_ns`, `min_ns`, `max_ns`, `p99_ns`, `jitter_ns`), and `OperationSummary` (`wall_ns`, `thread_cpu_ns`, `partial_thread_cpu_ns`, `phase_ns`), aligning with `BudgetViolation`, `FpsSummary`, and `SpanRecord`.
- **Breaking** — Rename `TransformOrigin::CENTRE` to `TransformOrigin::CENTER` to align with American English spelling across `mirui` APIs (`AlignItems::Center`, `JustifyContent::Center`, `TextAlign::Center`).
- **Breaking** — Remove `app.with_default_widgets()` from application setup. Apps start with Children and Style, and typed UI construction installs other built-in Views on first use. Keep `app.with_default_systems()` for the standard runtime systems. Explicitly register Views before raw ECS insertion or when passing generic route data directly to `UiScope::spawn`.
- **Breaking** — Replace `App::with_factory`, `App::with_fonts`, `App::with_text_layout_limits`, `App::try_with_text_layout_limits`, `App::with_text_layout_capacity`, `App::with_path_capacity`, `App::with_offscreen_pool_budget`, and `App::with_event_capacity` with `App::builder(backend)` + `AppConfig` (and runtime `App::set_fonts` / `App::set_text_layout_limits`).
- **Breaking** — Change `TextMeasure::{width, height}` from `i32` to `Fixed`, and restrict internal text layout/paint/glyph/sampler helpers (`TextLayoutCache`, `TextLayoutHandle`, `TextLayout`, bitmap/SDF samplers) out of the public API.
- **Breaking** — Remove `mirvm::ModuleBytes` in favor of `mirui::core::resource::SharedBytes` (`Module::from_mirx(impl Into<SharedBytes>)`), update `mirui::api::ModuleAsset::{decode, install, unload}` to accept `SharedBytes`, `&mut AssetBudget`, and `ModuleAssetId`, and replace `mirx::frames::FramesPlaybackPlan::to_owned()` with generic `retain<B: AsRef<[u8]>> -> Result<OwnedFramesPlaybackPlan<B>, FrameDecodeError>`.
- **Breaking** — `LiveHost::attach` and `LiveHost::attach_with_profile` now return `&mut VmRuntime`; `mirvm` default features are now `["builtins", "mirx-api", "native-catalog"]`, and `mirui-live` default features are `["device", "mirvm?/mirx-api"]`.
- Built-in layout containers (`Column`, `Row`, `Stack`, `Spacer`, `Scroll`, `View`) use typed `LayoutBuilder` without marker components; sparse ECS component indices pack into one word on 32-bit targets; `miril` and `mirui-macros` update `xrune` from `1.10` to `1.11`.
- The static image plugin path, style class matching and lazy list layout now let release builds omit unused loading and layout code.
- ESP32-C3 builds with `--cfg mirui_esp32c3` and debug assertions disabled place the shared ECS component and resource lookups in instruction RAM.

### Fixed

- `mirui-macros`: keep static `ui!(compose)` parameters non-reactive via explicit `ForwardProp` markers instead of `#[property]`, preserving declared-input validation while rejecting reactive `${ ... }` writes at compile time.

## [0.61.2] - 2026-12-12

### Added

- **Protocol-only Web Live-Link in Playground Studio (`docs/.vitepress/theme/`)**:
  - Added browser-native `mirui-live` v2 transports (**Web Serial**, **WebHID**, and **Web Bluetooth / BLE NUS**) directly in the official `mirui` Playground Studio (`live/{cobs,wire,client,store}.js`, `live/transports/{webserial,webhid,webble}.js`, `MirvmLiveLinkControl.vue`) with zero vendor/chip detection and zero native bridge requirement.
  - Wired live `.mirx` hot-reload, preview switching, theme/color-token overrides, playback speed, 2D X-Ray / 3D Inspector hover highlighting, remote pointer injection, and bidirectional `ModelDelta` sync against any `mirui-live` v2 device.

### Changed

- **Modular miruistic refactor of `mirui-live` (`extensions/live`)**:
  - Replaced monolithic `HostMsg`/`DeviceMsg` enums with trait-based `WireMessage<'a>` codecs organized into focused domain modules (`wire/{cobs,io,link,types,geometry,session,module,appearance,mirror}.rs`) and a blanket `LiveLink` impl for `Box<L>`.
  - Split `LiveHost` into composable domain services (`device/{channel,session,appearance,mirror,transfer}.rs`) with extensible `DeviceHandler` hooks and `mirui_schema::color::color_token_by_name` lookup.
  - Replaced hardcoded `DynamicLink`/`TransportEndpoint` enums with `BoxedLink` and an extensible `TransportRegistry` / `TransportScheme` (`SerialScheme`, `TcpScheme`).
- **Lower hot-reload memory peak (`mirvm`)**:
  - Kept `FastModule` instruction/metadata buffers as `Vec` instead of calling `.into_boxed_slice()` (`shrink_to_fit`), avoiding duplicate contiguous allocations and heap fragmentation spikes during hot-reload on constrained MCUs.

### Fixed

- **`mirui-live` device target switching (`extensions/live/src/device/transfer.rs`)**:
  - Saved and despawned the previous root entity before calling `app.spawn_root()` and `app.reload_module_token()` when switching to a module with a different `#[preview]` / `#[compose]` entry, fixing `VM function or compose entry not found` reload failures.

## [0.61.1] - 2026-12-11

### Added

- **`mirui-live` official extension crate (`extensions/live`)**:
  - Added transport-agnostic live hot-reload and bidirectional mirroring extension gated by features: pure `#![no_std]` zero-alloc `core` wire protocol (`--no-default-features`), `#![no_std]` + `alloc` device runtime (`device`, default), and `std` host client + transports (`host`).
  - **Wire & transport layer (`mirui_live::wire`)**: canonical streaming COBS + CRC16/CRC32 framing with overflow-safe `CobsStreamDecoder`, `ByteStream` / `PacketStream` / `LiveLink` / `CobsLink` / `PacketLink` abstractions (UART, USB-CDC, TCP, SPI, BLE, UDP), `Hello`/`Welcome` capability negotiation, sequence-numbered ACKs, and compact zero-copy `HostMsg` / `DeviceMsg` / `WireVal` codecs.
  - **Device runtime & bidirectional mirroring (`mirui_live::device`)**: `LiveHost<L>` attaches to any `mirui::app::App` with `LiveXray` ECS resource, sequential chunk validation, stalled-transfer watchdog timeout, static-edit hot-reload with `Model` preservation, real ECS layout tree snapshots (`QueryLayout` -> `LayoutSnapshot`), live device-to-host VM `Model` delta pushing (`ModelDelta`), and physical pointer mirroring (`DevicePointer`).
  - **Host client & built-in transports (`mirui_live::host`)**: `HostClient<L>` with negotiated sliding-window uploads, `OutOfOrder` rewind, `SerialLink` (configurable baud + USB-CDC/UART auto-discovery), `TcpLink` (`TCP_NODELAY`), and `TransportEndpoint` URI parsing (`serial://...`, `tcp://...`).
  - Included `mirui-live` in `xtask` version bumping, crates.io publishing, and `riscv32imc-unknown-none-elf` clippy checks.

## [0.61.0] - 2026-12-10

### Added

- **First-class `#[preview]` macro & discovery (`mirui-macros`, `miril`, `mircc`, `mirvm`)**:
  - `#[preview(name = "...", size = (w, h), theme = "...", locale = "...")]` attaches stackable preview variants to compose functions, composes with `App` and polymorphic `SimAnchor` (`Entity` or `&str` ID) for zero-`World` simulation tests, and optionally registers native release previews through `linkme`.
  - `mircc` exports declared previews into `MRVM` `SectionKind::Previews` with source file metadata, structured diagnostics, `mircc previews` inspection, and `--strip-previews` for firmware size trimming.
- **Public `mirui::ecs::DeferredCommands` & parameterized `#[mirui::native(commands(...))]`**:
  - `DeferredCommands` is exported at `mirui::ecs::DeferredCommands` for external command extensions.
  - `#[mirui::native(commands(accessor))]` and parameterized `#[mirui::native(commands(accessor(arg: Ty, ...)))]` generate command sub-handle descriptors and thunks automatically, replacing hand-written `__native_commands_*` glue in `mirui-sprite-stack` and test fixtures.
- **Self-contained `ModuleAsset` extension bus & multi-file `mirvm.toml` bundling**:
  - `mirui::api::ModuleAsset`, `ModuleResourcesPlugin::with_asset::<A>()`, and `VmRuntime::with_asset::<A>()` decode extension binary assets packed as `BundleAssetKind::Ext` inside `.mirx` bundles, with `SpriteStackAsset` wired through the standard asset bus.
  - `mircc` multi-file projects parse `[assets.ext.*]` in `mirvm.toml` and emit read-only typed `mod assets;` constants.
- **Playground Studio (`/playground/`) & documentation**:
  - Added dedicated `/playground/` Studio, compact homepage live editor, and main-site Flight PID live studio backed by browser WebAssembly `mircc` + `mirvm`.
  - Studio features multi-file virtual projects with animated collapsible/resizable file explorer, per-file `#[preview]` follow/pin, real `.mirx` container chunk inspection and thumbnail rendering, generic `.mirx` upload with `localStorage` persistence, in-place delete confirmation with 6-second undo, 2D/3D layer inspection, live `Model` / `Theme` `ColorToken` injection, custom multi-space ColorPicker, DSL syntax highlighting, scope-aware completions and Tab snippets, Telemetry `v1 Street ⇄ v2 Track` live OTA hot-swap toggle, and a global hot-reload state-preservation status indicator.
  - Added `mircc` + `mirvm` architecture documentation and `docs/assets/readme-mirvm.svg` to `README.md`, plus a full Chinese `README.zh-CN.md` tracked by `cargo xtask bump`.

### Changed

- **Compiler & VM performance (`miril`, `mircc`, `mirvm`, `mirui`)**:
  - Cached prelude definitions, scopes, impl tables, and O(1) `ApiIndex` lookups across `miril` and `mircc`.
  - Added canonical 1-slot ops, doubling repeat init, local slot sorting, `LocalRef` folding, copy propagation, and bytecode peephole passes in `mircc`.
  - Added load-time predecoded superinstructions, flattened `FastModule` buffers, frame-local stack slices, scoped borrow arenas for `put_ref`, and reused `BorrowedResource` marker handles in `mirvm`.
  - Eliminated O(N²) slot scans and skipped signal allocation for unobserved fields in reactive `#[model]` codegen.
- **Breaking:** `#[mirui::native(commands(...))]` uses identifier syntax (`commands(text_input)`, `commands(stage(stage: &StackStageHandle))`); string-literal `commands("...")` syntax is removed.

### Fixed

- `BackgroundBlur` now executes before `Style` and crops blur output to rounded bounds.
- `mirui-sprite-stack` gates `StackLods` widget helpers behind `#[cfg(feature = "widget")]` so `default-features = false` build-script consumers compile with zero `dead_code` warnings.
- Fixed CodeMirror theme desynchronization on dark/light reload, 3D inspect click-to-source navigation, and `480×160` bar viewport frame persistence in Playground Studio.

## [0.60.0] - 2026-12-09

### Added

- **Typed dynamic language (`miril`, `mircc`, `mirvm`, `mirui-schema`)**: `mircc` now compiles dynamic Rust modules unconditionally through a full typed frontend (`miril::infer`) and slot-model bytecode generator (`mircc::codegen`) backed by `mirui`'s declarative `NativeApi` catalog (`#[mirui::native]`, `#[mirui::api]`, `mirui::native_manifest!`).
  - Supports generics, traits, inherent and described trait `impl` blocks (including `ModelCodec`), argument and return `impl Trait`, type-erased generic `Signal<T>` for user value types, closures, zero-allocation iterator chains (`iter`, `enumerate`, `map`, `filter`, `zip`, `chain`, `flatten`, `Option` iteration, returned `impl Iterator`), `const` items, `macro_rules!` expansion, `include_bytes!`, `Cow<'static, [T]>` slices, and per-call-kind monomorphized `&Component` / `&mut Component` / `&Style` helper functions.
  - Supports typed `#[view]` declarations with reactive `Local`/`Global` query and model observation, module-local `#[component]` + `#[view]` custom widgets directly inside `ui!`, cross-module role imports (`#[animate]`, `ui!(compose ...)`, `#[view]`), `#[system]` (including `optional` query items, staged `commands.set::<prop::P>`, parameterized command chains, and described `commands.emit`), `#[event]`, `#[paint]`, `#[animate]` (including component-field `animate:` transitions and early `return`), `#[install]`, `#[timer]`, `#[component]`, `#[niche]`, `model!(owned ModelList<M>)` / `ModelListHandle<M>` (all 14 list operations, reactive `walk` via `BindListWalk`, byte-for-byte `#[persist]`, and hot-reload state preservation), `model!(owned ModelMap<K, M>)` and `model!(owned ModelSet<K>)` (full collection operations, reactive `walk`, byte-for-byte `#[persist]`, and hot-reload preservation), and `#[compose]` (described native `#[compose(export)]` calls with owned/ref/`Into`/`model!`/`prop!(T)` forwarding and upfront `Caps::IO` enforcement, `TabBar`, `Canvas`, `Image`, `MirrorOf`, `LazyList` `on CreateCell` with live `ListItem` scroll rebinding, `NavigationStack` `on CreatePage` with generic `NavigationPath<R>`, `InputFallback` `on Key` / `on TextCommitted`, `LayoutNotification` `on SizeChanged`, reactive `format!` / `t!` / `tr!` i18n, and built-in `ICON_*` assets).
  - Supports borrowed non-`Clone` resources (`FontManager`, `PathStore`) with `NativeAbi::put_ref` reference returns, indexed-color (`I1`/`I2`/`I4`/`I8`) MIRX images in `ModulePackage` and the bundle loader, and `NativeApi` descriptions for `mirx` font/asset types, `mirui` `Font` MIRX constructors, `StylePreset`/`Style` impls, `TextPath`, `font_stack`, text/path geometry, `MonoClock`/`FrameTimings` resources, `BubbleControl`/`KEY_*` constants, clipboard types/events (`SelectionState::new`), `Slider`/`Checkbox`/`Switch` builders, `MirxTextureOptions`, easing functions, `AudioStateSignal`, `DimPoint`, and `mirui-sprite-stack` (`StackStage`, `StackViewport`, `StageCommands`, terrain/visual types).
- `ProgressBar` exposes `track_color` and `fill_color` properties (`prop::ProgressTrackColor`, `prop::ProgressFillColor`) and native builders (`ProgressBar::new`, `with_track_color`, `with_fill_color`).
- `ModuleResourcesPlugin::with_native_api<N: NativeApi>` and `VmRuntime::with_native_api<N: NativeApi>` register host and extension APIs alongside `Compiler::with_api` / `Compiler::with_api_file` and `mircc --extension <api.mrapi>`.
- Dynamic modules accept `ui!(compose Name)` declarations with `@@slot` placeholders and `@slot` fills.
- Dynamic modules accept `model!(owned TextDocument)` fields, `TextEditing::new` / `TextEditing::default` attachments, document reads and edits, and `query!(TextEditing)` access.
- `ui::widgets` exports `NavigationError`, `NavigationPath`, `NavigationStack`, `PageDirection`, `PageTransition` and `PageView`.
- `Text` implements `Default`, `NavigationStack::new` constructs a stack from a path handle, and builders gain `SliderBuilder::value`, `SwitchBuilder::on`, `TabBarBuilder::selected` and `ImageBuilder::{color, viewbox, scale}`.
- `mirui-schema` defines the declarative `NativeApi` catalog schema alongside tables for icons, system slots, composite modes, built-in font tokens, physical keys, play modes, easing names, layout, state and input enums, and the string forms of paragraph, page transition and presence properties. `AnimTransitionSpec` and `PresenceSpec` implement `Display` and `FromStr`.
- `$` arguments to local compositions stay live in dynamic modules, static style values can be computed from runtime composition parameters, and `Motion::from` is available.
- `ThemeId` and `ThemeInfo` accept strings owned at run time through `from_owned`.
- Dynamic modules accept the `TextInput` attributes `lines`, `placeholder_color`, `cursor_color` and `focus_border_color`.

### Changed

- **Breaking:** removed the legacy role-lowering pipeline (`mircc/src/lower/` blueprint/expression/typeck passes), the dual-parse `mircc::graph` shell and stale `subset.rs` bans (`macro_rules!`, `impl Trait`, and `fn`/`impl` lifetimes), 24 dead legacy `BlueprintOp` and 68 dead legacy `Op` variants (including `Op::{BuiltinCompLoadField, BuiltinCompStoreField, ReadBuiltinRes}`), `mirvm/src/ecs_bridge.rs`, legacy `builtins.rs` default registries, `HostModelBridge`, `Compiler::with_new_pipeline`, `mircc --new-pipeline`, and the legacy `ExtensionSchema` / `Compiler::with_extension` / `ModuleResourcesPlugin::with_extension` bridge in favor of the single-parse typed frontend (`mircc::frontend`) and `#[mirui::native]` / `NativeApi`.
- **Breaking:** `ProgressBar.value`, its builder method, `prop::ProgressValue` and the `ProgressBar::ValueChanged` payload use `Fixed` instead of `f32`. Builder calls (`ProgressBar::build().value(0.6)`) and `ui!` attributes accept `f32` via `Into<Fixed>`; struct literals can write `0.6.into()`.
- **Breaking:** dynamic modules accept only native spellings. Widget attribute aliases, `Start` / `End` alignment names, `Dimension::AUTO`, `Color::hex`, instance `sin_deg` / `cos_deg`, methods and fields absent from the native types, `res!` expressions, `model!(mut T)`, `Theme::*` static calls, app-source events attached directly to widgets in `ui!`, and `commands.set_palette` are compile errors.
- **Breaking:** dynamic modules bind events and payload fields by their native names; `TextEditing::Changed` / `TextEditing::Submitted` replace the bare selectors.
- **Breaking:** `#[system]` and `#[timer]` in dynamic modules accept only ECS and model roles, plain functions accept values only, and `com!` reads in `#[compose]` `let` statements. The bytecode verifier rejects value parameters on system and timer descriptors.
- **Breaking:** compose calls in dynamic modules take positional arguments only, without children blocks or capitalised calls.
- **Breaking:** dynamic modules reject the `TextInput` `text:` / `value:` attributes and the `ev.text()` callback method; share a `TextDocument` through `TextEditing::new`.
- **Breaking:** the image composite mode property is named `composite`.
- **Breaking:** the schema ABI fingerprint covers wire enums, icon names and property string forms; compiled `MRVM` modules need rebuilding.
- **Breaking:** `miril::module::SystemSlot` and `mirvm::val::builtin_token_from_u8` are removed; `miril::ui::UiNodeIr::Walk` holds a boxed `WalkNodeIr`.
- `mircc` applies the declaration rules of the native macros to `com!`, `animated!`, `matches!`, binding roles, the `#[system]`, `#[timer]`, `#[animate]`, `#[event]`, `#[install]`, `#[compose]` and `#[model]` attributes, and `ui!` attributes, with matching diagnostics and source positions.
- `mircc` reports `ui!` attributes, `class:` and capacity values, compose-call attachments and float literals in component fields that it cannot apply, instead of dropping or accepting them.
- Integer constants for unsigned properties are converted at compile time in dynamic modules; negative values become 0.
- `commands.set_theme` in a dynamic module applies after the callback succeeds.
- `cargo xtask schema check` rejects restated schema tables.
- **Breaking:** dynamic modules read `prop!` values with `.get()` or `${ name }`; bare use is rejected.
- **Breaking:** dynamic query bindings offer `get(entity)` and by-value `for row in query`; `get_mut`, `iter`, `iter_mut`, `len`, `is_empty` and iteration by reference are rejected, and the `QueryMeasure` opcode is removed.
- **Breaking:** `mircc` rejects float literals on style values whose native setters take none, events on widgets that do not declare them, and declaration attributes on the wrong item kind.
- `ui!` reports `gap`, `id`, `style`, `class` and `capacity` binding errors with the same messages in native and dynamic builds.
- **Breaking:** dynamic modules reject reactive `walk` `by` keys other than the loop variable, and a reactive `walk` directly inside a reactive `walk` body, cached `if` branch or reactive `match` arm.
- **Breaking:** a dynamic module imports a host model with `use`; an undeclared `model!` name is rejected.
- **Breaking:** dynamic modules reject type errors that were previously compiled, including `i32 * Fixed` and assigning `&str` to a `String`.
- **Breaking:** `ThemeId`, `ThemeInfo` and `ThemeError` are no longer `Copy`; `ThemeInfo::name` / `description` are `Cow<'static, str>`, `Theme::info` and `Theme::id` return references, and `ThemeCatalog::get` takes `impl AsRef<str>`.
- **Breaking:** dynamic modules reject a component property written twice, as native builds do.
- **Breaking:** `miril::ui::WidgetAttrIr` and `AttrExprIr` are removed, and `WidgetNodeIr` no longer has `id`, `style_preset` or `classes`.
- **Breaking:** a widget that repeats `id` or `paragraph` is a compile error in native and dynamic builds.
- **Breaking:** `View::dynamic` moved off inherent `impl View` to `mirui::ui::view::dynamic_view`.
- **Breaking:** merged `mirui-sprite-stack-format` into `mirui-sprite-stack::format`; build scripts and tools depend on `mirui-sprite-stack` with `default-features = false` (`mirx` only).
- Updated bilingual dynamic-module guides (`docs/dynamic-modules.md`, `docs/zh/dynamic-modules.md`) for the typed pipeline and `NativeApi` extensions.

### Fixed

- Avoid leaking module-literal strings through `Box::leak` in `Cow<'static, str>::read` and deduplicate `&'static str` / `&'static [T]` native interop allocations in process-global `no_std + alloc` interners.
- Reborrow active `World` scopes across pure native calls inside `$` effects so `locale()` and `Phrase::get()` work without re-entrancy panics.
- Lower byte strings (`include_bytes!` / `b"..."`) directly into THIR without `syn` token expansion, eliminating multi-GB compile-time memory spikes on large embedded assets.
- Trap cleanly on `Fixed::abs(Fixed::MIN)` overflow in VM bytecode and match native `ui!` for `InputFallback` (`Key`, `TextCommitted`), `InputNotification`, and `LayoutNotification` (`SizeChanged`) event installation.
- Reactive bindings compile for TabBar, Slider, Checkbox and Switch attributes, `Icon` path and `Image` composite mode.
- Projective paths rendered through the bounded software fallback match direct rendering pixel for pixel.
- `style!` no longer expands to a redundant struct update when every button or transform field is declared.
- Dynamic `Signal::update` follows `FnOnce(&mut T)`, `get` is typed by the element, `get_untracked` does not subscribe, and `set` notifies on unchanged values.
- `ui!` `Scroll` in a dynamic module defaults to `elastic: false`.
- Dynamic modules apply `wrap`, `position`, `clip_children`, `shrink`, `pressed_text_color`, paragraph overrides and presets, implied absolute position and border width, text capacities, and style values computed from compose parameters.
- Class rules no longer override fields written on a dynamic widget or in its style preset.
- Dynamic modules accept every `PhysicalKey` variant and every `mirui::anim::ease` constant.
- `on ValueChanged` binds on `ProgressBar` in dynamic modules.
- Dynamic `query!(mut T)` rows obtained with `get` are mutable.
- Playground presets compile as native Rust and through the default typed `mircc` pipeline with zero legacy blueprints, and editor completion lists only native symbols.
- The porting guide samples compile, its low-power loop stays awake during animation, and widget, event and recipe pages match the implementation.
- A dynamic `set_theme` value registers in `ThemeCatalog` under its own id, so the host reads its id, name and description and `set_theme("<id>")` switches back to it.
- Reactive `walk` rows in dynamic modules are placed as in native builds.
- Compile errors for declarations and for constructs outside the dynamic subset carry a source position.
- Reactive `walk` rows and rebuilt `match` arms stay where they are written, between the preceding and following siblings.
- A widget leaving with a transition that only hides it keeps its position among its siblings.
- `mircc` reports expressions with type errors, with their line and column.
- In dynamic modules, a widget placed by `left` / `top` stays absolute when one of its classes sets `position`.
- In dynamic modules, an authored `[IgnoreHitTest]` is kept on a widget that handles events, and a `Spacer` with an `on Key` handler takes part in hit testing as in native builds.
- A `$` binding on a `TextInput` style field reports that the field does not support it.
- Declare `CapabilityMask::ECS_SYSTEMS` when lowering `Op::ReadModelBinding` in model initializers and setup paths.
- Reclaim owned payloads on last-handle drop for erased `Signal<T>`, on local component overwrite/removal/despawn and discarded command batches, and on 0-child `#[compose(export)]` anchors across mount, unmount and reload.
- Enforce bounded decoded RGBA8888 budgets (128 KiB per image, 512 KiB per bundle) for raw and encoded MIRX images, and make `ModelMap` existing-key replacement and whole-model `ModelCodec` assignments atomic.
- Enforce `macro_rules!` expansion depth, step and token budgets with zero-progress repetition detection, `Copy`/`Clone` lowering on `query.get(e).copied()` / `.cloned()`, `Handle` writes in `LocalCompStoreField`, and per-module macro scoping with logical directory resolution for inline `mod` blocks.

### Performance

- Move dynamic component checks off the hot native paint walk (`PreparedPaint::matching_views`), eliminating per-entity copy overhead when no dynamic views are registered.
- Store small erased `Signal<T>` payloads inline (`SignalSlots <= 8`) with zero-allocation `Signal::with` / `with_untracked` / `update` borrow paths, add stack-backed `[Val; 16]` `NativeAbi` buffers and `KeyBuf`, pre-index `ModelCollectionMeta` for O(log C) lookup, and verify Section 21 collection schemas in O(N).

## [0.59.0] - 2026-12-02

### Added

- **Dynamic modules stack (`mirui-schema`, `miril`, `mirvm`, `mircc`)**: Write `#[model(export)]`, `#[compose(export)]`, `#[timer]`, `style!`, and `ui!` once in Rust to compile either natively via `mirui-macros` or dynamically into verified `MRVM` bytecode inside `.mirx` containers (`ChunkType::MODULE`).
  - `mirui-schema`: `#![no_std]` canonical ID tables for built-in widgets, styles, properties, events, easings, color tokens, and host `ExtensionSchema` descriptors with deterministic 64-bit `schema_abi_fingerprint()`.
  - `miril`: Shared `syn` + `xrune` DSL frontend used by both `mirui-macros` and `mircc` so AOT and VM semantics stay aligned.
  - `mirvm`: `#![no_std]` zero-steady-state-allocation bytecode VM, CRC32 + single-pass verifier with opcode-derived `CapabilityMask`, cross-module isolation, bounded fuel/call depth, `ModulePackage` co-packaged asset bundler (`FONT`, `IMAGE`, `VECTOR`, `I18n`), `ModuleResourcesPlugin`, atomic state-preserving hot-reload, and non-panicking `mirvm::mount` (with high-contrast `[MRVM // MOUNT FAULT]` frame) / fallible `mirvm::try_mount`.
  - `mircc`: Reusable chainable `mircc::Compiler` API + `mircc` CLI (`compile`, `check`, `inspect`) enforcing a fail-fast safe Rust subset denylist and emitting typed `.bind.rs` host bindings.
- **Core UI & embedding seams**: Add `ColorToken::custom(...)`, dynamic `FontToken::custom(...)`, `OwnedMirxFontProvider` O(1) lookup, scoped `I18n` overlay layers, bounded zero-alloc runtime `Text` writes, dynamic `LayoutBinding` closures, `Cow<'static, str>` `NamedId`/`NicheMap`/`Placeholder`, automatic `#[allow(dead_code)]` on `#[model(export)]`/`#[compose(export)]`, and host embedding seams for input capture, manual clock, transparent root, and non-blocking `App::step()`.
- **Layout & rendering**: Clamp auto-width `Text` and compressible containers to parent bounds; upgrade `DropShadow` and `DropGlow` to 3-pass Gaussian alpha blur and Q8 IIR.
- **Gallery, documentation & live WASM playgrounds**:
  - Add native `mirvm_hot_reload_demo` studio and interactive browser-compiled `mircc → .mirx → mirvm` WASM playground (`docs/dynamic-modules.md` & `docs/zh/dynamic-modules.md`) with fullscreen FLIP expand, resizable preview frame, fluid `@(id(...).width)` responsive presets, and Rust/DSL syntax highlighting + contextual autocomplete.
  - Add bilingual reference guides for built-in widgets, effects/3D, vector drawing, testing, logging/features, and dynamic modules, plus interactive `ArchFlow` diagrams, `FeatureConfigurator`, `ThemeTokenStudio`, 12 Common Patterns recipes, and config-driven showcase marquee cards (`HachimoDock`, `cardputer-zero-pixel-flight`, `mirui-kit`, `mirui-atk-dnesp32s3`, `Howff`).

### Fixed

- Use `mirui::core::time::clock_now_ns()` as single-source clock in `mirvm` and encapsulate OS file watching behind a zero-sized `file_watcher` boundary on `no_std` and `wasm32`.
- Keep quad `None` on projective prepared-output blits and enable `WebCanvas` `ProjectiveFallback` for live 3D manual previews.
- Fix `OwnedMirxFontProvider` O(1) indexing, `ColorToken` equality, `Plugin::on_tick`, `scroll_claimed` / button interactions, and cache-bust `page-index.json` fetches in `VersionBar` for reliable EN/ZH locale switching on newly added manual pages.

## [0.58.0] - 2026-12-01

### Added

- Declare reusable widget styles with `style!` (including `const style!()`), compose presets with tuple syntax, and apply built-in `StylePreset` constants (`FILL`, `FILL_W`, `FILL_H`, `CENTER`, `EXPAND`, `OVERLAY`) through `ui!` or the Button and Text builders.
- Inherit font stacks, font sizes, and text colours through UI parents for layout and painting.
- Bind reusable styles to reactive values and restore defaults for fields withdrawn by a binding.
- Register stylesheet classes at startup or runtime and select them with static or reactive class lists.
- Add `FlexDirection::Stack`, `Stack`, `Spacer`, `Dimension::FULL`, `const` `Padding` constructors (`Padding::all`, `Padding::hv`), `StyleBuilder::border_color`, and `Fixed` comparisons with `i32`.
- Add `frame:`, `padding:`, `border:`, `text_align:`, `text_wrap:`, `overflow:`, and `max_lines:` shorthands plus implicit `Position::Absolute` for `left:` / `top:` in `ui!` and `style!`, and add `const` `ParagraphStyle` builders (`label_start`, `label_end`, `with_*`).
- Hug container content bottom-up with per-axis upward flex propagation, and default `App::spawn_root()`, `NavigationStack`, and `PageView` page hosts to `FlexDirection::Stack` with `AlignItems::Stretch`.
- Expose face axis and side in `SolidStack::draw_faces` and add a `post_tile` color-pass hook to `SceneLayers` in `mirui-sprite-stack`.
- Add Continuum, a fixed-point 12-world SpriteStack highway demo with desktop and Compact modes, 8 depth styles, camera and settings drawers, and audio cues; overhaul Flux Run harbors, districts, and gameplay.
- Add the versioned interactive manual with runnable chapter previews and bilingual English/Chinese reference guides covering porting, layout, MIRX, SpriteStack, audio, theming, and i18n.

### Performance

- Reuse cached text measurement and layout across geometry-only changes.
- Preserve unchanged style fields when a class rule changes.
- Reuse the Effect ownership index to share ancestry checks when revealing retained UI.
- Reuse Parent storage during Effect ordering and resolve each dequeued Effect's ownership and role together.
- Enqueue reactive graph notifications in one subscriber pass using reserved consumer capacity.
- Compute each pending Effect's ordering key once per batch sort.
- Read attachment lifetimes only for matching View registration slots.
- Deduplicate pending Effects through the live Effect record.
- Find automatic widget consumers in one graph pass during subtree retirement.
- Skip queued View attachment checks already completed during widget construction.

### Fixed

- Flux Run autoplay approaches ramp-side cores through a route wide enough for towing.
- Preserve `scroll_claimed` across `PointerUp` so fast scroll drags do not trigger a `Tap` gesture.
- Fix `AlignItems::Stretch` cross-axis sizing and allow style presets on generic components in `ui!`.
- Render closed voxel surfaces and make near-plane edge clipping direction-independent in `mirui-sprite-stack`.
- Vertically center the footer label in `curve_text_compact`.

## [0.57.0] - 2026-11-23

### Performance

- Draw Pixel Flight exhaust with the same tapered pixel flame and bounded glow on desktop, Web and Compact.
- Reuse lattice coordinates and scanline distance terms in Pixel Flight exhaust shading.
- Reuse sampled sprite layer storage and retain only the required sample offsets in SpriteStack viewports.
- Store bounded sprite sample offsets at full subpixel precision in half the space.
- Store Pixel Flight radar bearings and coverage flags in two bytes per cell without changing instrument precision.
- Reuse ray spacing and scale across orthographic terrain rows in SpriteStack.
- Decode MIRX RLE literals and repeated single-byte blocks with bulk writes.

### Added

- Add Flux Run, an endless SpriteStack salvage game with manual controls, automatic piloting and a full-screen Compact autoplay mode.
- Generate Flux Run navigation lanes, warehouse obstacles and bridge positions from the harbor seed, with a larger playable area in each of the first 4 harbors.
- Recover cargo through either shore gate in the expanded Flux Run harbors.
- Render Flux Run harbors with weathered paving, road markings, cargo stacks, roof vents and quay beacons in both themes.
- Travel through the Flux Run exit gate to enter the next harbor with an animated camera move.
- Select eight fixed compass views, a skiff follow camera or an overhead survey in Flux Run.
- Expand Flux Run from a single quay to connected platforms as difficulty increases. Raised bridges span the channels, and the exit opens after all five cores are recovered.
- Attach `FrameContent` to prepare procedural viewport layers from an observed Model. SpriteStack draws stage members with the prepared layers and depth effects.
- Share runtime-generated sprite stack assets across viewports and bind sampled materials through `StackVisual::from_model`.
- Render Pixel Flight and its minimap from a shared ECS stage. The stage owns aircraft and terrain membership, and the flight Model supplies camera and simulation state.

- Queue typed extension operations with `DeferredOperation` in the existing ECS command batch. Operations can return a commit error, and event callbacks can reserve their payload capacity with `CommandCapacity::enqueue`.
- Create, attach and transfer ECS entities across bounded `StackStage` groups. `StackVisual` accepts static geometry and pose or follows observed model values, and its subscriptions are released when the entity leaves the stage or is destroyed.
- `StackViewport(stage: ...)` shares ECS stage members between independent cameras and redraws the viewports that use a changed stage.
- `StackVisual` can replace an indexed sprite's palette and blend visible colors toward white. Palette replacement preserves source alpha across detail levels.
- Passing Lane binds vehicle visuals and both cameras to its race Model. Stage members backed by a live height field update their viewports when the ground changes.
- A model-bound `StackVisual` follows edits to its selected height field and releases the previous field's subscription when the model selects another source.
- Removing a model-list item retires its stage-spawned entity and detaches visuals bound to that item from existing entities.

- SpriteStack viewports accept an attached overlay component with reactive inputs and in-frame composition.

- Pixel Flight registers its hint font alongside the host's fonts and passes unused keys to other App handlers.
- Pixel Flight uses the displayed frame placement for pointer steering at fractional view sizes. Camera, aircraft and instrument calculations are shared across scene regions.
- Copy ready texture regions between pixel formats with `TexturePixelsMut::copy_region_from`.
- SpriteStack viewports own output frames and render procedural scene layers supplied by an attached component.
- Pixel Flight Compact blends exhaust into bounded scene regions before Mirui converts them to the output format.

- Desktop examples in the workspace use optimized SpriteStack rasterization in development builds.

- Pixel Flight and Passing Lane share SpriteStack's frame rendering, object projection and depth buffer. Game-directed cameras support additional scene objects, sampled models, procedural terrain shading and bounded RGB565 rendering.

- Passing Lane starts both cars automatically, updates traffic at up to 120 Hz and counts overtakes in motion. Pause, resume and road lift controls sit below the two camera views.
- SpriteStack skips upright, axis-aligned sprite layers outside the current drawing band and uses the camera scale directly for orthographic projection.

- Pixel Flight changes the cockpit and terrain lighting in place. Switching between day, sunset and night reuses the rendered frame, cockpit layers and drawing workspace.

- Render Pixel Flight through an independent scene viewport. The simulation publishes aircraft transforms once per tick, and additional cameras share the same terrain and aircraft. Ground shadows reuse each placed aircraft’s projection across terrain samples. Terrain rendering shares the cell address for height and material and reads material only for exposed spans.
- Clip sprite scene depth spans once and write packed pixels at the selected row stride.

- Share Pixel Flight's generated terrain between the flight simulation and scene instances. Height fields accept a coordinate mapping for indexed maps with custom axes and sampling rules.
- Read optional sparse sprite levels from MIRX with shared base coordinates, ordered layers and original palette indices or RGBA values.

- Composite a color into a writable texture with `TexturePixelsMut::composite_pixel`.

- Render I1, I2, I4 and I8 MIRX textures with their original palettes. Software rendering samples packed indices, and GPU uploads resolve the requested regions to color. Read-only pixel views expose the sample encoding, palette and bit offset.

- The `mirui-pixel-flight` package builds full and coarse aircraft geometry from a single indexed MIRX atlas and provides the desktop and compact scenes. The gallery's `pixel-flight` feature selects its desktop examples.

- Add the standalone `mirui-sprite-stack` extension with an atlas descriptor and a reactive widget. Applications opt in with a Cargo dependency. Format tools can disable the widget feature.

- Project aircraft cells from a shared grid origin in Pixel Flight.

- Clip projected Pixel Flight trails to each drawing region before sampling segments.

- Skip color interpolation on fog-free Pixel Flight terrain and cloud spans.

- Reuse terrain depth to identify uncovered Pixel Flight pixels and fill the remaining sky directly.

- Project aircraft layer bounds from static model geometry and skip clipped voxel ranges during compact Pixel Flight rendering.

- Draw one- and two-pixel aircraft footprints directly from their sample extrema in Pixel Flight.

- Skip aircraft shadow tests on Pixel Flight terrain scanlines outside projected shadow bounds.

- Skip fully covered rows in the Pixel Flight sky pass and compute each sky gradient once per scanline.

- Composite compact cockpit instruments across full-width bands and resolve overlapping aircraft samples once per pixel.

- Render unrotated compact Pixel Flight views in full-height strips and pack visible rows directly into the RGB565 texture.

- Select compile-time aircraft LOD by projected cell size in Pixel Flight while retaining native scene resolution and layered animation.

- Share Pixel Flight terrain shadow centers, cloud inputs and water phases across native drawing regions.

- Reject fully clipped Pixel Flight digit groups before decimal conversion and glyph expansion.

- Prepare fixed radar geometry when Pixel Flight cockpit dimensions change and share heading values across instrument regions.

- Skip Pixel Flight warp noise and density evaluation on rows outside conservative flame density support.

- Reuse constant Pixel Flight aircraft sample coordinates before per-offset projection arithmetic.

- Skip Pixel Flight body shading when flame density is zero while preserving weighted glow visibility.

- Skip zero density and halo terms in Pixel Flight flame puff accumulation.

- Process coincident Pixel Flight aircraft subsamples once while preserving depth, fade and outline output.

- Limit Pixel Flight terrain coverage to the current drawing region and skip ray segments below it.

- Project Pixel Flight terrain heights on demand and reuse adjacent-column results within each ray.

- Skip transparent Pixel Flight cockpit rows and reuse decoded rows during fractional composition.

- Bound native Pixel Flight flame shading to existing row support and skip samples with zero density and glow.

- Reuse prepared Pixel Flight flame weights, support squares and shading coefficients across pixels.

- Skip aircraft layers outside native Pixel Flight drawing regions using frame-local projected sample bounds.

- Reject Pixel Flight voxel sample loops outside each native drawing region without changing sample density or rounding.

- Prepare Pixel Flight aircraft projection, lighting and sample offsets once per frame across native drawing regions.

- Restrict native Pixel Flight source production to mapped samples and their outline halo.

- Skip Pixel Flight background production behind fully opaque cockpit regions while preserving fractional edges and flame depth queries.

- Share Pixel Flight cockpit projection, layer placement and lighting across native output regions.

- Interpolate byte color channels with exact bounded integer weights and reuse Color::lerp in Pixel Flight.

- Skip fully covered terrain columns in Pixel Flight without changing scene pixels or depth.

- Reject off-region aircraft samples and cockpit instrument work before projection and shading in Pixel Flight.

- Keep the pixel face to the Gallery games. `PlayFontPlugin` now gives the samples Geist (OFL) for Latin text and figures with MiSans behind it for Chinese, and the 13 games use the new `GameFontPlugin` with Fusion Pixel.

- Add `FontToken::FALLBACK`: a font registered under it backs every text stack, so a Latin face can lean on a CJK face without each style listing the fallback. An unregistered `FALLBACK` costs nothing and resolves no face.

- Give the board of every Gallery game most of the screen, translate every game into English and Chinese, and make them feel like finished games. Controls shrink to one slim strip or column of symbol buttons, rules and level maps move behind header icons, and duplicated read-outs go. Boards grow, for example Twin Beacons from 124 to 213 px, Orbital Mission's map to 480×254, Lumen Lab to 378×272 and Echo Walker's cells to 50 px. Pieces slide, roll or swing to their new cells, refused moves nudge and say why, Lumen draws its beam along the path, Logic Circuit sends a flipped input wire by wire, Module Factory slides items along belts, Tidal Atlas drops tiles in and pops each harvest's points, and levels end on a card whose stars pop in one by one with a one-tap next level. Every game takes keyboard shortcuts, and with `persistence` Lumen Lab, Pocket Post, Moss Study, Logic Circuit, Module Factory, Pixel Loom, Marble Play and Tidal Atlas's best total are saved too. Twin Beacons and Folding Ark move by tap or swipe; Echo Walker moves by swipe or tap and replays a soloed tape on the board. The pixel game face adds ☰ ⓘ 苔 藓 袋 刻 独 非 力 珠 音 鼓 (920 characters).

- Add `Phrase` and `tr!(en: "...", zh: "...")` for words written inline in English and Chinese. A `Text` built from one, or a `${ tr!(...) }` binding, follows `I18n::set_locale`; `i18n::locale()` reads the observed locale and `Locale::from_tag("zh-CN")` parses a language tag. Bounded text bindings now format before they borrow the World, so a `Display` impl that reads it (`tr!`, `t!`) no longer panics. The Web Gallery passes the page language to every canvas and follows its language toggle (`set_locale`); `game_audit` takes `LOCALE=zh`.

- Grow the short Gallery games into full ones. Lumen Lab has 15 puzzles in three sets (adjustable and fixed reflectors, lamps the beam must light first), each with exactly one solution proven by a test; hints point at the first misaligned reflector in the beam and the picker is a tile grid with stars. Pocket Post runs a six-shift day from 晨班 to 夜班, with more parcels, faster dispatch and more of them on the rails; a shift with no wrong delivery earns a star. Logic Circuit is a 12-task course: the board, NAND only (other gates refused) and three inputs; a failed check names the first wrong row. Module Factory has 8 orders, adding walls, a maze priced for the shortest route, a second line against the clock and two lines merging into one inspector; each order has its own run limit and new modules connect to the adjacent module they should feed. Orbital Mission has 8 missions, up to a three-leg flight planned before contact is lost; the map draws the planned path and node marks, the flight pauses at a goal, and won missions are saved. Every picker marks finished levels with ★ and a win offers the next one.

- Rewrite the on-screen text of every Gallery game as plain game lines: what to do or what happened, without talk of seeds, storage, random state or disclaimers. Twin Beacons shows where beacon B goes for each arrow, Folding Ark shows the chapter rule and seals collected, each expedition chapter has its own briefing, and hints show arrows. Tidal Atlas no longer counts the last island twice in the voyage total. Marble Play shows its refusals on the status line. Pixel Loom templates and Moss Study seeds can be picked by tapping their previews. The pixel game face adds 奇 燃 剪 粘 贴 (908 characters).

- Make `ui::branch::is_hidden_in_tree` public: whether an entity or any of its ancestors is hidden, so nothing of it is drawn or hit.

- Fix UI logic in the Gallery games. Logic Circuit's gate picker did nothing when the board had no free spot or a wire would loop, and stayed open; a new gate now looks for any free spot a drag could reach, and a refused gate or wire closes the picker and says why on the status line (`没有空位放新门，先拖开一个。`, `这条线会让信号绕回自己，换一个输入端。`). Module Factory kept its Run button lit while the line drew more power than its budget allowed, so a tap did nothing; the button now looks idle, `PWR 13/9` turns orange and the status line asks to remove modules. Picking the level already in play on the Twin Beacons and Folding Ark maps left the map open; it now closes it. The level switch button of the three expeditions and Atlas Restoration's UNDO look idle when they have nothing to do. Orbital Mission centres its burn delay in its dial. Pocket Post draws its parcel tags as pixel letters (`B` used to read like `P`) and slides new parcels out of the IN chute instead of over its label.

- `game_audit` tours name each control, tap only the ones a tap can reach (not those under a dialog), report controls that never change the screen and tiny ones, can save every step (`TRACE=1`) and can close and reopen a game to compare what it restored (`RELOAD=1`).

- Add `Font::with_pixel_grid(step)` for pixel fonts baked at whole multiples of their design size. Every size a text asks of such a face snaps to the nearest multiple of `step` (ties go down, nothing goes below one step), for layout and drawing alike, so each font pixel lands on whole screen pixels instead of being resampled; `Font::ppem_for` reports the size a text will get. Faces that draw at any size keep the size they are given (`FontProvider::snap_ppem` defaults to it).

- Let `line_height:` set the distance between baselines of a `Text` or a `Button` label in `ui!`. The attribute used to be accepted and dropped. `ParagraphStyle::with_line_height` does the same in code. `ui!` now rejects any other attribute `Text` has no use for, where it used to drop it without a word.

- Draw the Gallery games in Fusion Pixel 10 px, the Ark Pixel based CJK pixel face, at 10, 20 and 30 px with one-bit strikes (363 KB in place of 1.5 MB). Its line metrics hug the ink, so a 10 px label needs an 11 px line. The face draws the symbols the games had lost: buttons read `▶ 运行`, `Ⅱ 暂停`, `↺ 撤销`, `↻ 重来`, `＋ 节点` and `旋转 ↻`, Orbital Mission shows `Δv`, completed levels show `★★☆`, Lumen Lab marks solved puzzles with `★` and Logic Circuit passing rows with `☑`, and Tidal Atlas has its words back. Logic Circuit's gate names fit their gates and its truth table no longer runs into its header, Module Factory's order details wrap beside their titles, and Orbital Mission's record readouts and Pocket Post's summary use the 20 px strike. `game_audit` tours also list texts that overflow their boxes or overlap each other.

- Keep the spacing of text drawn at a size its font has no strike for. The software renderer used to round every glyph of a scaled strike to whole pixels twice, once for its place along the line and once for its side bearing, and to stretch its bitmap to whole pixels, so small text drawn from a larger strike came out unevenly spaced (`SYNC RO UTE`, `Ham burger`) and a full stop could read as a comma. A scaled glyph now samples its strike at its exact position and size, and a strike drawn smaller keeps the weight of its stems. Glyphs drawn at their strike's own size are unchanged. The browser canvas rasterizes glyph runs with the same renderer and gets the same fix.

- Draw a rounded border by visiting its ring instead of every pixel of its box. Pixels wholly inside the inner rounded rect and outside its corners are skipped; the result is the same to the byte. A 460 × 199 board border with a 10 pixel radius took 0.77 ms and now takes 0.03 ms, which halves the frame time of Marble Play.

- Return from `FileStorage::write` and `remove` before the operating system syncs the file to the device. The new bytes are written to a temporary file and renamed over the store on the caller's thread as before, so success still means the next open reads them and a failure still leaves the store untouched; the `fsync` of the store and its directory now runs on a background thread, and dropping the storage waits for it. The Gallery games save their progress through this storage and used to stall a frame for 10 to 340 ms on each save on a real disk; the slowest frame is now under 4 ms.

- Add `pressed_text_color` to `Button` (`pressed_text_color: X` in `ui!`, `.pressed_text_color(X)` on the builder, `Button::with_pressed_text_color`). While the button is pressed its label takes this color instead of its own, so a light label stays readable on a light pressed background. `None`, the default, keeps the previous behaviour.

- Report a bounded text that does not fit its capacity. `capacity: N` text whose new content is longer than `N` bytes keeps its previous content, as before, and now logs a warning naming the entity and the capacity instead of failing silently.

- Fix rendering bugs in the Gallery games. Logic Circuit drew each gate's name under its header band in the band's own color, so only the type showed; the name and type now sit in the gate body. Pixel Loom's clipboard message overlapped the header rule and the preview panel and now sits in the header. Echo Walker's subtitle ran into its title. Orbital Mission showed its radius, speed and burn values without labels. Marble Play's beat dots stopped while the marbles were still, such as on the Edit page, and jumped when anything else moved; a new beat now repaints the board. Buttons in every game that turn to a light color when pressed now show their label in the game's dark ink instead of letting it vanish. Counters read `NET · 1 / 6 GATES` and `ORDER 01 · 0 / 8` instead of `1:6` and `0:8`, and a single hit reads `1 HIT`.

- Add a `game_audit` Gallery tool that plays demos with seeded random taps and drags on a simulated clock, reports frame times, and compares each incrementally painted frame with a full repaint to catch regions that change without being marked dirty. `TOUR=<steps>` instead taps every control on screen in turn, the least tapped first, and saves each new screen it reaches.

- Let `paragraph:` style the label of a `Button` in `ui!`, statically or bound with `${...}`, as it does for `Text`. A button without it keeps the centred `ParagraphStyle::label()`.

- Fail a test when a Gallery game string uses a character the game face cannot draw; `＋1 s` used to read `1 s` and Tidal Atlas lost words in its tips. Module Factory's order cards set their title on the left, beside the detail it overlapped, and Orbital Mission's record page labels its charts and numbers and says when it is waiting for the first samples.

- Use fixed-point flight simulation, projection, terrain generation and flame composition in Pixel Flight; retain subpixel camera filter and projection coefficients with wider fixed-point precision.

- Add a text area to `TextInput`: `lines: 4` (or `.lines(4)`) shows 4 rows. Unlike a field, which keeps to one line and sends `Submitted` on Return, a text area wraps at its width, takes Return and pasted text as line breaks, scrolls up and down to the line of its caret, and moves the caret by line with the Up and Down arrows and to the ends of the line with Home and End (Shift extends the selection). A tap picks the line under it and the stop nearest along. Lines start at the top of the padding, and an area with no height of its own is as tall as its rows. A field behaves as before, and leaves the vertical arrows alone. The Text input demo shows both.

- Let a `TextInput` take the padding its author writes. Each side reads `padding` as the layout does, in pixels or as a share of the box; a side left unwritten keeps the default (the sides keep clear of the corner, top and bottom two pixels), and writing zero puts the text flush. The line is centred in the box the padding leaves. An input with no height of its own is now as tall as its line and the padding above and below it (six pixels each when unwritten), where it had none. The geometry also has a top aligned mode for lines of a text area; no widget lays out more than one line yet.

- Keep the line of a `TextInput` clear of the corners of its field. The line is now centred between the top and the bottom instead of resting on the top edge, and it starts three fifths of the corner radius from the side, so text no longer runs into the arc of a rounded or pill shaped input; the focus border uses the corner radius instead of drawing a square over a round field. A square input keeps its two pixel inset.

- Give the small state and persistence samples of the Gallery a calmer look: a graphite palette of tonal greys with one teal action color and no purple, and the clean typeface of the other demos, in place of the default theme and the 8-bit pixel face, sentence case labels instead of capitals, one radius scale (a pill for a single line control or field, 18 for a card or panel, 12 for the rows inside it), steppers and toolbars raised in one pill tray instead of loose buttons, list rows with a color dot instead of blocks of color, a neutral decrement with one accent, label sizes that follow the height of the control they sit in (about a third of it, and a large `+` and `-` in a stepper), and `n × n` and `-` where the old face drew a question mark for the glyphs it lacked. The same look now covers the other small API samples (sliders, scroll, tabs, lazy list, animation, builder form, theme swap and the widget workbench, whose three themes are graphite amber, paper rose and deep sea), with rounded checkboxes and a light thumb on every slider and switch. The graphics samples (blur filter, clip path, composite modes, fill rules, gradients, icons, shapes, stroke styles, transform and custom view) follow too: sentence case titles with a caption, labelled samples (stroke styles now name each row), a teal, blue and amber gradient in place of blue to violet, and a recolor palette without violet. They stay as small as before, flat fills only. The Shapes demo is now a vintage tri-compax chronograph: a case with crown and pushers, a railway minute track with lume batons, three sub-dials for small seconds, up to 30 minutes and up to 12 hours, dauphine hands for hours and minutes, a sweeping chronograph hand and the eye mark under the 12, running from 10:08:36 in real time. Tap it to change the dial (ivory, black, green). It paints with plain fills, lines and arcs, without allocating. The flip, gesture, animation and effect samples (book, card and image flips, pinch and rotate, spatial animation, butterfly, particles, three-body, life, subpixel, effect panels and the two offscreen samples) get the same treatment, with the rainbow particles, rings and bars moved to the teal, amber, coral and slate palette. The butterfly, the three-body field and the particle field are rewritten on the high level API: the butterfly is a pose wound up by three looping `Tween` motions (`#[animate]`) and painted from named outlines with a few lines per part (two-lobed wings with veins, spots and an eye spot, a banking body, antennae and a shadow); the three-body field and the particles are a `#[model]` stepped by a `#[timer]`, repainted by a view that watches the model's `frame`, with comet tails, springs that glow with their strain and bodies bouncing off a ring. `PlayPainter` gains `disc`, `fill_path`, `stroke_path` and `transformed`, and the plane vector it works with moves to `gallery::play::plane`. The render showcase, the i18n sample, cover flow and the vector mandala drop their blue, violet and white-border looks for the same palette, and the render showcase's cards and backdrop no longer assume a dark theme.

- Show where to play a solo, on the display and in the workspace page. A bar the song leaves without words now shows a box of the pentatonic scale on the guitar neck where its lyrics would be: the strings as on a tab with the first on top, five frets across with the lowest fret written big and the same box an octave up under it, every other fret on a lighter cell, and the notes of the chord that sounds lit, its root in the accent color. A section picks the box with `--- Solo | pos:3 ---` (1 to 5, up the neck from the box named for the scale's home note) and the scale with `scale:pent` (the major pentatonic of the key, whose first box is the relative minor at the fifth fret in C) or `scale:minor` (the minor pentatonic of the key itself). The boxes come from one Rust module shared by both surfaces. The bundled practice song now ends with a 4 bar solo in the first box.

- Make the strumming rhythm of the Chord Prompter readable at a glance, on the 128×128 display and in the workspace page. The beat row counts the bar with numbers and a plus between beats, and every other beat sits on a lighter cell instead of thin lines. The strings run as on a tab, low E at the bottom: a down stroke, from the sixth string to the first, is an arrow pointing up with a wide shaft; an up stroke points down with a thin shaft; strokes over some of the strings are shorter and sit over those strings. Strokes to come are bright, played ones dim, and the one at the needle takes the accent. The display draws the arrows with plain fills, so the arrow-head sprite atlas is gone.

- Polish the Chord Prompter workspace page and make its control bar liquid glass: Geist type, a quieter topbar with a status pill and segmented tools, round beat markers, a playhead through the bar strip, a range slider with a glass thumb and a tinted glass play button. The control bar is clear glass with a lit rim, a pointer-following highlight and, in Chromium, an SVG displacement lens that bends the beat lines and strum cursor running under it; other browsers keep the material without the bend. It falls back to a plain panel under reduced transparency.

- Show the Chord Prompter workspace's bars as a lead sheet, as the display does: each chord stands over the first letter or character of its words, and the accented words the song brackets are underlined, instead of the whole lyric of the playing chord. The parser sends each lyric cut at its accents with the score, so the page never looks for them in the text; a bar with many chords shrinks to fit the strip, and the hover preview of a bar uses the same sheet.

- Make the Chord Prompter display easier to read on a 128×128 screen without a touch panel: each chord starts over the first letter or character of its lyric, the chord that sounds stays on the needle until the next one pushes it aside, and the top row shows play, pause or stop, the section or the bar a queued jump leads to, the beat at the needle, the bar counter and the connection. A delayed start counts the beats in large digits, an incoming song grows a bar along the top edge, and the end of the song arrives on the chord row. colors come from the theme and are lifted to a legible contrast.

- Send a damaged area to the display once: drop damage that lies inside an area scrolled whole, and a scrolled area that damage around it has already sent. The Chord Prompter at 128×128 no longer sends its lyric area twice on the frames that change a beat or a bar.

- Steer Chord Prompter playback from the keyboard and page-turn pedals: arrow and page keys choose the bar that comes next while playing and move by a bar while paused, Shift moves by section, Home returns to the start, Escape cancels a chosen jump and minus and plus change the tempo; Space keeps working after a control was clicked.

- Tap a Chord Prompter bar card to play it next, or swipe the bars to step; the coming card shows a chosen jump, the cards behind keep the bars that were played, and the timeline shows the destination and section starts.

- Replace a queued prompter jump with the newest one, and a queued tempo or rhythm change with a newer one for the same tick; apply controls received during a delayed start at that start; cancel a queued jump with seek argument `0xFFFFFFFF`.

- Show a queued jump destination on the prompter display's next page and keep the played bar on its previous page; project the browser view across a confirmed jump until a status sample shows it.

- Count in one bar before prompter playback, step the tempo with buttons, and apply valid song-sheet edits to the browser preview as you type from the same place in the song.
- Add Pixel Flight with three camera views, layered aircraft, procedural terrain, cockpit instruments and flight controls.
- Add a bounded Pixel Flight Compact profile for small screens, preserving the three camera views and flight effects across viewport changes.
- Add automatic flight presentation with timed camera changes, pause/resume handling and a parameter-controlled embedded entry.
- Reuse scene workspaces across flight rendering passes and keep color-only frames free of depth and masking buffers.
- Store Compact cockpit layers as lossless MIRX RLE rows while retaining procedural artwork and live instrument rendering.
- Preserve flight projection, terrain samples and depth while drawing through bounded image regions.
- Keep flight output revisions monotonic across palette and viewport rebuilds to avoid stale native texture uploads.
- Render Pixel Flight Compact at native 128×128 in RGB565 using bounded inverse-roll tiles and direct flame composition without warm allocations.
- Preserve the complete rotated flight viewport across all roll quadrants.
- Keep fixed aircraft histories out of flight Model construction temporaries and share immutable aircraft projection maps to reduce initialization stack usage.
- Record native flight terrain, aircraft, cockpit and flame stages in existing performance traces.
- Use 32-bit integer division for bounded `Fixed` operands on native 32-bit targets, preserving wide fallback and existing 64-bit and WebAssembly paths.

### Fixed

- Spawn Flux Run cores on flat ground away from bridge ramps.
- Use neutral gray for the Flux Run basin in both themes.
- Fit the Flux Run camera to the viewport, keep HUD labels legible, and align keyboard and touch steering with the screen.
- Keep the Flux Run viewport fixed across title, play, pause and results.
- Render the Flux Run harbor and skiff with layered materials and a sharper desktop viewport.
- Keep populated SpriteStack stages tied to the App that owns their member entities.
- Release SpriteStack viewport frames when their stage registration retires. Stage members remain transferable by the game.
- Clear retired live height fields from SpriteStack viewports while keeping the entity's visual binding available for a replacement field.
- Refresh the rendered frame and reactive inputs when a SpriteStack viewport attachment is replaced or removed.

### Removed

- Remove the standalone SpriteStack scene container and manual viewport submission. Use ECS stage commands for membership and Model bindings for camera tracking.

## [0.56.0] - 2026-11-12

- Support observed `ImageSource` Model fields by providing exact equality for fixed-point paths and identity-based texture sources.

- Accept owned textures and existing shared texture handles in `ImageSource` and `Image`, using normal image preparation and drawing with identity-based source updates. The handle variant makes `ImageSource` local by default and transferable with `sync`.

- Add `App::take_widget_output` to transfer independent completed widget textures with their geometry and budget ownership, preserving consumer, history and backend access checks.

- Retain CPU output memory-budget receipts inside their textures so pixel ownership and accounting share the same lifetime.

- Resolve parent component storage once per subtree-membership query used by retained-branch wakeups.

- Reuse typed component storage during reactive ancestor checks and Effect ordering to avoid repeated component-type lookups.

- Separate lifecycle preparation, reactive maintenance and editor-session reconciliation in bounded batch traces when `perf` is enabled.

- Prefer CPU production for pending sources of CPU consumers, retaining completed native outputs and reusable native storage when CPU replacement lacks spare capacity.

- Protect remaining widget output capacity while prioritizing native consumer targets; preserve producer-first dependency invalidation and View execution.

- Separate software/native offscreen production, SDL image upload and target readback/writeback in performance traces; record logical pixel payloads and native call results within the existing byte budget.

- Initialize producer synchronization during trace registration to keep lazy platform-lock allocation out of recording calls.

- Record offscreen storage decisions and SDL target-workspace rejection in the existing bounded performance trace, including full entity identity, history slots and explicit unknown sizes.

- Index owned Effects by World and full entity identity for teardown, preserving destruction order, reentrant cleanup and allocation-free first-model binding.

- Reuse prepared reactive graph buffers within physical capacity and amortize metadata growth while retaining logical admission limits and transactional owner reservations.

- Clear small dependency columns through inline source slots without allocation; retain complete scanning for larger columns and compact retired source entries before overflow.

- Maintain the unowned Effect count across registration, model binding and disposal to avoid rescanning effects during consumer reservation.

- Skip dependency-column scans for consumers known to have no subscriptions, preserving pending work and generation checks.

- Restore the prompter's known score association after reconnecting and reset closed connection state when returning to the page.

- Synchronize the prompter on demand and every five seconds during steady playback; suspend periodic status reads while paused or hidden, confirm control and section boundaries, and preserve delayed starts and continuous browser projection.

- Include prepared software blits in the existing `sw.blit` trace category and document layout and idle-render phase attribution.

- Rasterize prompter arrowheads into a budgeted texture atlas and borrow its regions during drawing; preserve layered alpha, palette updates and vector fallback for unsupported transforms or insufficient cache capacity.

- Draw physically aligned software lines through the rectangle fast path with unchanged stroke alpha; retain rasterization for fractional edges and path masks.

- Follow complete lyric reading windows and reveal wrapped rows before their display interval, using the actual lyric viewport height.

- Use integer-multiple bitmap text sizes and larger beat and strum symbols in the embedded prompter.

- Remove duplicate header lyric previews from the embedded prompter; retain the right-aligned bar counter and scrolling lyric context.

- Display complete prompter bars with native 24px lyrics and chords, source accents, a right-aligned bar counter and beat-group markers; retain horizontal pre-reading and wrap and vertically scroll long content without a fragment-length display limit. Align chord, beat and strum onsets with a fixed central needle.

- Restore fixed sibling paint displaced by framebuffer scroll transfers, including translucent overlays.

- Retain lyric accent spans and expose borrowed complete-bar chord groups without duplicating score text.

- Scroll past, current and upcoming prompter bars at a uniform horizontal speed with active chord fragments and browser center enlargement; separate embedded connection feedback from chord content.

- Preview the pointed bar and its successor from the prompter timeline with pointer and keyboard input.

- Resize Chord Prompter from 128×128 upward using retained widgets, native MIRX font strikes and layout-responsive visibility; default to 320×240.

- Keep prompter play, fullscreen and editor icons consistent with their actual control state.

- Link the chord Demo and fullscreen prompter, share Gallery theme tokens, and preserve editor drafts during navigation.

- Add fullscreen chord playback with a bottom glass controller, a right editor and acknowledged upload progress; use native bitmap strikes and an independent BLE connection indicator on small displays.

- Distinguish picked strings from strumming arrows and show each attack's string range.

- Add a browser BLE console for bounded song-sheet uploads and beat-aligned chord prompter controls.

- Bundle a pixel font for chord prompting and reject unsupported uploaded lyrics before replacing the active score.

### Added

- Chord prompting logic imports bounded song sheets with section rhythms, split chords and UTF-8 lyrics, and schedules beat-aligned controls from a monotonic playback position.
- Chord Prompter displays current and upcoming chords and lyrics, beat indicators and strumming guidance, with play, pause, stop, tempo and section controls in compact and desktop layouts.
- Chord Prompter accepts ordered device controls and bounded, checked score uploads with source identity checks, retry acknowledgements and explicit beat targets.

## [0.55.0] - 2026-11-09

### Added

- Workspace builds support `--profile release-opt` for optimization level 3 with the existing release settings.
- Glass Light Toggle demonstrates a draggable illuminated glass switch, pixel moon/sun morphing and spring motion across light and dark scenes.
- Glass Light Toggle generates its contours and pixel masks at compile time and registers its input and animation through a shared View descriptor.
- `commands.scroll_into` reveals descendant widgets with minimal movement; `commands.scroll_to` aligns a descendant or positions one container after layout. Requests respect input ownership, retained identity and configured scroll axes.
- Scroll commands address unrealized fixed-extent list rows by index or stable Model member identity, preserving identity across reordering and rejecting replaced sources and callbacks.
- `ScrollConfig::with_transition` animates programmatic positioning with shared spring or tween motion, including nested destination planning, input takeover and scroll completion notifications.
- Model observations support `Clone + Eq` fields and derived values, including owned text. Field comparisons retain reusable storage and skip cloning unchanged values.
- `scroll_offset` accepts static and reactive values on existing scrollable nodes, including inputs forwarded through compositions. Position changes take over only the affected input motion; identical feedback preserves it.

### Fixed

- SDL-GPU renders supported linear path gradients with cached geometry and bounded vertex-color batches, retaining exact fallback for unsupported paint cases.
- SDL-GPU samples supported centered radial path gradients natively with palettes in the existing image cache budget, preserving padded regions and independent image filtering.
- SDL-GPU rejects radial palette ranges that exceed fixed-point intermediate precision before creating native storage.
- SDL-GPU reuses exact radial palette symmetries and contiguous row copies during initialization without additional image storage.
- SDL-GPU retains command clipping across multisampled window frames and restores driver state when frames complete or abort.
- Software linear gradients reuse exact colors within constant scanlines while preserving fractional and projective sampling.
- Centered radial gradients reuse exact row distances during axis-aligned software drawing without increasing sampler storage.
- Centered radial parameter division uses its square-root bound to avoid wide arithmetic while preserving exact fixed-point truncation.
- Axis-aligned radial drawing prepares constant Pad cutoffs once per command within the existing sampler size.
- Gradient colors use exact integer channel interpolation and normalized offset conversion without double-precision arithmetic.
- Software path shading prepares target layout after clipping and reuses the checked pixel range across scanlines.
- Gradient path shading skips zero-effective-alpha writes before target offset calculation and blending.
- Opaque-target software blending computes paired RGB channels with the existing per-channel rounding across pixel formats.
- Software pixel writes store byte-format channels directly without integer packing, preserving format byte order and RGB565 quantization.
- Software paths batch exact constant-coverage spans and share fixed-color blending for solid and scanline-constant gradients without intermediate pixel buffers.
- Fractional nearest-neighbor image upscaling groups repeated source samples through the existing span blender and skips rows with zero effective opacity.
- Gradient stop interpolation uses exact bounded 32-bit division within normalized intervals.
- Gradient stop traversal reuses converted interval boundaries without preparing additional storage.
- Axis-aligned radial gradients use exact integer multiplication for pixel coordinates while retaining fractional sampling and fixed-point overflow behavior.
- Path rasterization accumulates interval boundaries in the existing scanline scratch, preserving exact subpixel coverage and fill rules.
- Fixed-point square roots use exact integer square-root operations without repeated wide division during gradient sampling.
- Standard-library builds validate floating-point square-root candidates against exact integer bounds before accepting them; other cases retain integer square roots.
- Centered radial gradients skip unused focal-circle calculations while preserving the general sampler's fixed-point results.
- Padded radial samples beyond the outer endpoint skip square roots and interpolation without changing sampled colors.
- Software RGBA scaling reuses checked row ranges for nearest sampling, alpha and fractional edge coverage while retaining one-to-one copies and generic format/mask paths.
- Software RGBA upscaling copies repeated opaque scanlines within a draw, preserving independent blending for transparent rows and existing storage budgets.
- Glass Light Toggle uses aligned image and primitive routes when its transforms preserve those shapes.
- Paint batches reuse visibility checks during damage collection and drawing while preparing clipping only when needed.
- Damage collection and paint acknowledgment skip scroll bookkeeping when neither current nor previously painted scroll state exists.
- One-to-one software RGBA conversions reuse checked row ranges without per-pixel whole-image indexing.
- Software primitive submission reuses route validation within one prepared draw call while retaining independent submission and texture checks.
- Damage collection retires inactive layout participants without preparing idle state or creating unused plans.
- Nearby detail, configuration and save readers bind their existing positions reactively instead of polling animation systems.
- Followed bounds use registered layout preparation and reuse completed layout for position-only settling.
- Model List and Map reconciliation records each merge's declared change value instead of notifying all named watches; observed values retain independent equality checks.
- Paragraph separators do not produce fallback glyphs. LF, CR and CRLF preserve empty lines and original caret offsets through the shared text layout cache.
- Text editing crosses CRLF pairs together during keyboard navigation, selection extension and deletion.
- Typed scroll-offset updates invalidate painting without changing layout. Nearby detail, configuration and save readers use these updates for programmatic scrolling.
- Nearby save lists account for complete row heights and spacing, with independent background and modal viewport capacities.

## [0.54.0] - 2026-11-06

### Added

- `Prop<T>` and `prop!(T)` composition parameters carry static values or shared reactive getters across ordinary and Niche compositions without intermediate signals. Both call forms accept `${expression}` inputs.
- Image sources support reactive bindings and typed property updates without replacing the component or its paint configuration.
- Surfaces expose optional logical content-size control with actual-size feedback, coalesced requests and owner-lifetime checks. SDL, desktop WGPU, Web canvas hosts and surface wrappers use their existing viewport paths.
- Nearby includes responsive favorites, platform artwork, game browsing, search, metadata, animated connection flows and current-game entry.
- Nearby provides system controls, Wi-Fi editing, game configuration and save-management panels with pixel fonts, three palettes, sound cues and scoped keyboard/pointer focus.
- Nearby configuration editing supports game/core/frontend drafts, source inspection, exact-draft path previews, save/discard/conflict handling and parent-focus restoration.
- Nearby save management supports stable record identities, bounded reading, previews, backup/restore/delete flows and read-only session information.
- Nearby simulation controls provide connection, Wi-Fi, configuration and save-operation outcomes in a left dock while preserving the application viewport. Simulated operations do not access host networks or system files.

### Changed

- The optional `sync` feature replaces `sync-cache` and enables transferable textures, pixel guards, byte sources and cache value handles. Native target payloads require `Send + Sync`; backend device operations keep their thread constraints, and default builds retain local ownership.
- Resource resolution returns shared cache value handles, preserving values across replacement and eviction without a second reference-counted allocation.
- Shared resource preparation serializes budget reservations, retains pending readers and completed buffers, and uses bounded waiters for cache and mirror contention. Cancellation and failures retain their original storage ownership.
- Byte-source open/read futures reuse pinned storage with exclusive polling and unwind cleanup. Immutable mappings and prepared pixel guards retain their source storage across shutdown.
- Thread-bound backend resources use typed transferable tokens with owner-thread access, deferred destruction and storage charges retained through worker release and closure.
- SDL native targets keep raw textures on their creating thread. WGPU native storage retains its device context, validity state and readback workspace through queued draws and worker reads.
- Nearby shares search/Wi-Fi key surfaces and software text input, follows loading edges, adapts lists to available height and preserves retained catalog layers during navigation.
- Nearby uses J for the connection entry and K for settings or search controls, with matching on-screen hints.

### Fixed

- Nearby's source viewer includes its split settings, save, Wi-Fi, input and layout modules; source coverage checks include nested module directories.
- Size callbacks installed during layout notification delivery remain registered and participate in subsequent settling without moving pending listener indices.
- Reactive walks own conditional, empty and multiple-root members and retire their subscriptions with their nodes. Root-replacing nested control flow requires a widget parent.
- Reactive Niche text inputs initialize their declared component fields before attachment.
- Nearby text helpers preserve reactive inputs across composition boundaries; search bindings subscribe through the query getter even when the result branch stays unchanged.
- Nearby retains catalog locations, menu selection and connected roles, isolates modal shortcuts, cancels interrupted holds and reopens connection pages without duplicate widget IDs.
- Nearby game actions remain inside their modal panel, including all seven actions and source-preserving nested returns.
- Nearby detail reading reverses immediately from a clamped boundary. Failed settings loads expose one retry action rather than an empty-core notice.
- Nearby save restoration preserves the deleted target's original identity, kind, slot, path and title; repeated restoration does not duplicate it.
- Nearby configuration facts distinguish configured, explicit load and startup save slots, preserving frontend auto-indexing and state-file suffixes across previews and returns.
- Texture preparation separates geometry validity from pixel readiness, allowing retained CPU regions and pinned uploads after native device closure while rejecting unavailable regions.
- Thread-bound resource tokens reject subtype retagging, and failed native-target admission releases unpublished owner-thread storage and its reservation.
- SDL retained-frame composition restores viewport, clipping and scaling after copying to the window without an additional target switch.

## [0.53.0] - 2026-10-29

### Added

- Report accepted submission cadence separately from operation callbacks and display feedback.

- Export Web traces without querying unsupported native process IDs, and identify source-local process labels explicitly.

- Honor direct trace-capture CPU sampling at App operation boundaries without requiring a report plugin.

- Drive the offscreen demo's mode interval from animation time instead of accumulated rendering cost.

- Skip operation trace-scope construction when detailed capture is disabled.

- Close operation traces before publishing statistics and sample coarse-scope endpoints before appending diagnostic records.

- Associate DRM page-flip waits and completion timestamps with their native pending requests, retaining separate kernel and callback clocks.

- Associate SDL and WGPU submission calls with diagnostic scopes; link synchronous GPU readback waits to their actual submissions without inferring display completion.

- Timing reports distinguish tick, update and draw operations, preserve missing phase measurements, and run after business hooks and platform maintenance. Phase budget statistics filter the existing sample ring by operation and phase set.

### Changed

- App timing collection requires reporter, capture or explicit `request_timings` demand. Releasing demand invalidates samples and clears the retained statistics window. `Plugin::post_render` receives `Option<u64>` so unmeasured duration is distinct from zero.
- Trace exports distinguish recorder draining, aggregation, encoding, sink and report costs, retain their operation association, and terminate observation without recursive export records.
- Performance reporters optionally measure thread CPU time at coarse operation, submission and wait boundaries. Trace metadata maps logical tracks to available native thread IDs, and summaries identify instrumented operations.
- Timing traces associate operations, submission attempts and waits, and keep native feedback timestamps separate from callback observation time. Backends can retain capture-scoped tokens on existing requests without changing the Surface protocol.
- Trace captures use bounded storage and reusable export buffers, record thread and capture identity, and report dropped or incomplete records. Report callbacks borrow stage and system statistics.
- Frame timing sums are named `phase_wall_nanos`. Summary reports distinguish render callback cadence from recorded phase wall times and leave display rate unavailable without display feedback.
- SDL-GPU submits the completed command queue before presentation and reports submission failures through the existing frame error path. Performance traces distinguish target switches, state restoration, retained-frame composition, queue submission and presentation.

### Performance

- Skip trace guard construction while capture is inactive, preserving runtime capture activation.
- Build node View membership from the existing type-presence bitset, skipping absent View types without scanning the complete registry.
- Reuse prepared View membership during output-plan coverage measurement while preserving target-specific geometry checks.
- Acknowledge successful output consumers directly from their dependency bindings, skipping unrelated layout entities without additional storage.
- Skip timing clock reads and statistics publication when no timing consumer is active.
- Align damage rectangles once when inserting them into the bounded region set.
- Check existing measurement reuse eligibility before component membership, avoiding lookups whose results cannot change the reuse decision.
- Prepare inline output measurements and workspace without computing unused screen-space subtree bounds; offscreen captures retain full geometry measurement.
- Reuse parent component storage across output damage summaries and visible-damage ancestry scans instead of resolving its type for each ancestor.
- Skip repeated visual-damage scans in output summaries when unchanged membership, topology and authored visibility exclude every member from the requested sources.
- Append frame timing samples in place without copying or clearing the retained statistics window.
- Reuse cache statistics snapshot storage across frames and release it when no inspectable caches remain.
- Skip retention traversal setup for empty reactive paint-request queues and computed registries.
- Skip repeated layout-marker scans in output summaries when unchanged topology and authored visibility exclude all contributing layout damage.
- Skip output propagation without consumer bindings while retaining producer maintenance and demand cleanup.
- Reuse registered input attachment plans when preparing event dispatch capacity, excluding paint-only View descriptors from the scan.
- Prepare output invalidation summaries only when a live source still needs to consume them in the current propagation pass.
- Reuse layout-damage membership summaries across repeated marker writes while preserving write revisions for geometry preparation.
- Reuse retained preorder subtree spans when skipping hidden, clipped or cached branches during painting, hit geometry updates and output preparation.
- Reuse unchanged text measurements and paragraph layouts during incremental layout. Font-provider revisions, changed width constraints and retired cache entries trigger preparation through the existing text cache.
- Reuse output invalidation summaries while source membership, visibility, topology and damage revisions are unchanged. Dependency propagation shares each summary pass and invalidates each source/output once per propagation wave.

## [0.52.0] - 2026-10-26

### Added

- Named byte providers support mapped, immediate and asynchronous random reads through shared bounded block caches. Associated futures and owned read buffers preserve source lifetimes during cancellation.
- `Loader::for_source` connects decoders to byte providers. Loaders retain typed state across pending reads, resume when woken, and transfer opened sources into resource values without reopening.
- `ProbeLoader` and `add_probed_loader` provide explicit metadata-only loading. `ResourceManager::reload` refreshes resources with generation checks while retaining the last successful value.
- Resource completion wakes desktop, Web and mobile event loops. Shared sources notify each waiting App; publication remains on the owning thread.
- MIRX image sources support mapped RAW pixels and asynchronous regional reads for nonmapped RAW and encoded images. Bounded metadata scans and checksum verification reuse resident parsing and decoding rules.
- `ImageResourcesPlugin::with_decode_budget` limits shared decoded pixels, pending reads, pinned leases and decoding workspace. Static and mapped images retain direct pixel access.
- `Texture::pixels_in` borrows checked regions without copying. `TextureRegion` preserves source coordinates and row stride while exposing local pixel views.
- `Texture::poll_pixels_in` prepares regional native readback; `poll_read_pixels` prepares a contiguous complete view. Pinned cache leases remain valid across eviction and share the admitted CPU budget.
- `PreparedDraw` retains routed commands and source leases. `poll_upload` and `poll_complete` support third-party renderers without requiring an internal GPU backend.
- `Renderer::poll_draw_request` combines routing, preparation and submission with the caller's task context and optional text-run identity.
- `PaintCtx::poll_draw` supports pending-resource fallbacks. Strict drawing retains damage until retry, and nested scene replay preserves readiness notifications.
- `FramebufSurface::with_redraw_strategy` selects adaptive or bounding-box dirty painting.

### Changed

- The default ASCII font is embedded as MIRX and uses the common font provider and raster paths. Explicit font sizes scale metrics and glyphs; the default remains 8 px. Gallery layouts use explicit sizes.
- `Font::default()` replaces the bitmap constructor, and `Font::provider` replaces `FontBackend`. Raw bitmap exports and mono-only rendering paths are removed.
- `Renderer` and `RenderEngine` prepare source leases before submitting `PreparedDraw`. Immediate drawing uses `draw_request` or `draw_text_run`; composed backends and scene replay retain concrete routes and text-run identity.
- `BackendTarget::read_pixels_into` accepts a checked source region and a destination with an independent row stride. Full reads use the complete descriptor region.
- SDL-GPU, WGPU and Web Canvas texture caches upload prepared regions and track valid coverage under their existing budgets. Native GPU sampling does not require CPU readback.
- `ui!` initializes ordinary components through `Default` and assigns public properties, preserving private state and rejecting duplicate properties.

### Fixed

- Geometry preparation releases retained lookup plans when the last output consumer leaves, and rebuilds them when demand returns.
- SDL-GPU rectangle outlines retain their original geometry during partial redraws and restore clipping after submission.
- Hiding a cached conditional branch retires captured and queued input before the branch can be selected again.
- Image resource subscriptions follow component ownership and source replacement, releasing obsolete demand and dependencies.
- Resource loaders execute outside manager borrows, reject superseded results and guard same-token reentry. Token subscriptions survive replacement, and metadata caches track resource revisions.
- Empty texture regions validate geometry without accessing devices. Failed or unwound readbacks preserve reusable storage without exposing partial pixels.
- Dirty-frame traces separate drawing from surface submission and diagnostic reporting.

### Performance

- FollowBounds caches dependency plans and skips unchanged resolved-state writes. Layout geometry shares sparse lookup paths and common ancestor calculations; caches retire with their owners and respond to memory pressure.
- Stable layout trees refresh values and intrinsic measurements without repeating child membership checks. Independent absolute leaves use local solving and preparation; structural or unresolved changes retain complete solving.
- Keyed rows skip unchanged child-order writes. Hidden conditional branches defer display bindings while preserving structural maintenance and business effects.
- Reactive cleanup skips unchanged owner partitions. Parked branches share reachability traversal, and lifecycle retirement consumes queued changes without scanning inactive registrations.
- Output dependencies reuse source membership and dirty-source summaries. Texture measurement skips scans when tracked revisions are unchanged.
- Dirty collection skips unused text, geometry, relation and offscreen preparation. Scroll mapping is skipped when no framebuffer transfers are planned.
- View binding preparation reuses validated readiness and component lookup positions. Paint membership survives visual-only frames, and prepared geometry resets once at paint-batch entry.
- Widget state resolution skips ancestor traversal when no user states exist. Frame acknowledgement reuses visibility already resolved during painting.
- Render scopes normalize requests once, update owned requests in place and borrow transforms. Identity transforms, exact translations and unit-scale coordinates avoid unnecessary matrix arithmetic.
- Software rendering directly borrows resident CPU image pixels, prepared pixel views and successful preparation results. Asynchronous and native sources retain regional preparation.
- Software image submission avoids reconstructing requests for ordinary sampling, and sampling footprints avoid unused iteration state.
- Software rectangle fills reuse clipped bounds and row addresses, borrow replicated rows once, and traverse disjoint edge ranges after filling the opaque interior.
- Software routing shares capability checks with submission and separates primitive and image stack usage. Exact-size A1 glyphs avoid bilinear interpolation.
- SDL-GPU reuses clip state within owned frames while preserving target restoration and fallback clipping.

## [0.51.0] - 2026-10-21

### Fixed

- Paint matching storage reserves capacity for retained hidden nodes, avoiding allocation when existing pages and panels become visible.

- SDL GPU initialization reads driver metadata without converting unneeded pixel-format identifiers into binding enums.

- Fixed-point multiplication preserves representable results without overflowing partial products.

- Transform property updates preserve existing component identity and leave unchanged values unpublished.

- Three Body impulses no longer mark unrelated velocity components as changed.

- Fractional image sampling preserves source coordinates without overflowing intermediate fixed-point arithmetic for large textures.

- Three Body motion uses transform invalidation and preserves pending content changes.

- Software integer image blits share pixel-write alpha blending and RGB565 decoding across specialized and generic paths.

- The embedded Three Body demo uses borderless image bodies.

- Software image blits and rectangle borders preserve fractional pixel coverage, including subpixel-sized images and clipped source rectangles.

### Performance

- View descriptors resolve their component type during construction instead of calling a type getter during matching.

- Type-level component presence checks reuse the shared storage lookup.

- Packed pixel writes use fixed-length stores for each color format.

- Physical redraw grouping stops scanning entries beyond each candidate's vertical bounds.

- Component membership checks validate entity identity without borrowing component values.

- Empty reactive flushes retain subscription cleanup and capacity preparation without installing a mutable execution window.

- Timer and bounds-following systems skip scheduling while their driving component storage is empty.

- Identity projective composition bypasses the matrix multiplication workspace.

- Frame-clock updates reuse resource storage without queuing deferred resource replacements.

- Texture-backed images report destination coverage through the existing paint measurement path without resolving source pixels.

- Typed component presence checks reuse the existing type-erased membership lookup.

- Fractional image edges reuse one sampling cursor across disjoint row spans.

- Locale refresh skips parameter and command preparation when no text components are present.

- Software rendering keeps projective drawing and complex route validation outside the plain submission body.

- Paint batches skip repeated component-table queries for widget types without instances.

- Damage preparation updates existing pending state without replacing component instances.

- Solid paint coverage skips empty exclusion geometry during construction and pixel alignment.

- Temporarily borrowed resources return to their existing map slots without repeating insertion.

- Reactive flushing skips empty dispatch preparation after retiring stale subscriptions and only prepares effect ordering for multiple pending effects.

- Partial redraw groups nearby physical regions within a bounded extra-area budget while preserving disjoint painting and precise logical damage queries.

- Fractional image edges reuse vertical pixel coverage across each scanline and skip rounded coverage calculations for square images.

- Partial paint traversal rejects out-of-region leaves using already prepared coverage before repeating node setup.

- Text editing systems skip execution when no editors are present and resume automatically when an editor is attached.

- Fractional 1:1 image blits reuse format-specialized writes for fully covered interiors, and square borders skip transparent interiors.

- Typed query construction reuses the aggregate parameter change budget and skips budget scans for read-only queries.

- Axis-aligned transform bounds use per-axis endpoints while preserving mirrored and fractional geometry.

- Paint batches reuse per-node offscreen configuration across damage collection and partial regions, preserving output fallback decisions.

- Partial-frame regions share output preparation and return reusable workspaces on drawing failure.

- Dirty region insertion checks rectangular unions directly without area arithmetic, retaining precise coverage and bounded overflow handling.

- Text preparation skips inactive component types and unrequested output publication without retaining additional state.

- Paint traversal prepares descendant clipping and scroll transfer state once per parent and skips descendant preparation for leaf nodes.

- Unit-scale viewport bounds map directly from physical pixels to logical coordinates without fixed-point division.

- Typed component reads share their checked access implementation across call sites without retaining additional state.

- Software square borders draw disjoint edge bands through the shared scanline filler without scanning transparent interiors.

- Mutable component and resource access share table probes, and component storage creation reuses a common entry path without allocating on hits.

- Component and resource reads share type-independent table lookup code while retaining checked downcasts and entity generation validation.

- Paint batches resolve inherited widget state once per visible node and reuse it across partial regions without additional allocation containers.

- Paint batches reuse node visibility and follow-clip eligibility across partial regions, refreshing both at each preparation boundary.

- Software rectangle fills reuse packed scanlines for opaque subpixel interiors while retaining antialiased edges and physical clipping.

- Projective matrix composition returns the other operand directly for identity transforms, avoiding redundant arithmetic in clipped drawing scopes.

- Damage collection, App drawing, and successful frame acknowledgement share local paint preparation; every new collection invalidates prior query results.

- Full and partial App frames reuse prepared two-dimensional transforms and local paint coverage through successful submission.

- Paint preparation reuses View membership across measurement and drawing without changing registry priority order or limiting the number of registered Views.

- Successful partial-frame submission reuses prepared paint coverage when advancing the painted baseline; failed submissions and manual confirmation retain independent handling.

- Partial rendering reuses observed local paint coverage across regions in the same frame, with preallocated storage and conservative handling of global measurements and offscreen outputs.

- Drawing, damage collection, and painted-bound confirmation inherit ancestor visibility during tree traversal instead of repeatedly walking parent chains.

- Widget transform preparation skips centered composition for translations and matrix multiplication for identity transforms.

- Input geometry preparation skips tree traversal when no hit targets or scroll viewports are installed and resumes when those components are added.

- Software clearing and opaque rectangle fills share packed scanline writes across all pixel formats, preserving stride padding and replacement alpha without temporary allocations.

### Added

- Single-sample SDL GPU surfaces retain a render-target texture between presents, repaint the bounding damage region, and recreate storage after resize or renderer reset. Multisampled windows preserve their configured MSAA.

- `Key::physical` identifies keyboard positions independently of text layout on SDL, WGPU, Web, and Linux evdev. Focused editors separate physical controls from committed text, and Escape is delivered as a key instead of closing the window.
- Echo Walker, Pocket Post, Twin Beacons, Folding Ark, and Atlas Restoration use physical keyboard controls without requiring an active text-input session.
- The Android host library provides read-only clipboard snapshot URIs with independent MIME representations and file lifetimes.
- Android host clipboard operations preserve ClipData item grouping, reject malformed text, and read typed streams with cancellation and complete-result validation.
- Android WGPU and SDL surfaces share asynchronous clipboard transfers with exactly-once receipts and suspension cancellation.
- Android host library builds reuse the enclosing application's Gradle plugin configuration.

- macOS SDL software and GPU windows route native clipboard menu actions through window-scoped SDL events.

- macOS WGPU windows deliver native clipboard and Select All menu actions through the host event loop and detach their responder registration when the window retires.

- Native clipboard inputs support payload-free paste requests and Select All through the existing component capabilities.

- iOS clipboard transfer preserves native items and MIME representations across mobile WGPU, software upload, and SDL surfaces, including binary payloads, URI items, and oriented images.

- Linux Wayland clipboard transfer shares native input seats and the host event loop across SDL and WGPU, preserves MIME representations, and cancels stale reads and window-bound transfers.

### Breaking

- `DrawRequest` carries an optional physical write boundary. `RendererFactory::mirror_buffers` receives the accepted physical redraw regions separately from logical damage and scroll transfers.

- `Canvas::clear` and `Painter::clear` accept physical regions and replace pixels without blending or logical scaling on software, SDL-GPU, WGPU, and Web Canvas backends.

- Apple SDL and WGPU builds require macOS 11 or iOS 14 or newer for native clipboard type mapping.

- `RendererFactory` implements the existing `InspectCaches` protocol. App cache snapshots include both surface-owned and factory-owned caches.

- Native WGPU target edits require the configured edit budget and reuse a bounded CPU plane across region edits and composite fallbacks.

- SDL GPU region edits use the configured projective fallback storage and reject insufficient capacity before callbacks. Region edits and projected draws share readback, alpha conversion and replacement.

- Native renderers implement `can_reuse_target` to check writable storage compatibility without binding or modifying contents. Composed renderers forward the check to their target backend.

- Native output reservations validate writable target reuse and source readiness, preserve retained history during device changes, and reject inconsistent backend allocations.

- `Texture` and read-only pixel guards are thread-local. Read-only guards borrow direct CPU storage or a source-owned readback cache.

- `TargetPlan::readback_bytes` reports backend staging requirements separately from native storage and drawing workspace.

- Native target scopes and binding hooks accept `TargetUpdate::Rebuild` or `Incremental` to initialize a complete image or preserve successful contents.

- `Renderer` implementations declare `TargetState`; native targets use binding and restoration hooks, while software renderers use `()`. Composed renderers preserve their concrete engines inside target scopes.

- Texture storage is internal; writable pixel access no longer copies read-only storage.
- `iir_blur_inplace` and `mix_inplace` accept pixel borrows instead of textures.
- Texture pixel storage and geometry fields are private. Read through `TexturePixels`, write through `TexturePixelsMut`, and use metadata getters and checked `with_stride` for padded CPU data.
- `Texture` no longer implements `Clone`. Cache handles share resources without copying pixels; frame and widget snapshots return independent owned copies.
- `Texture::new`, `from_ref`, `from_static`, `owned`, and `from_vec` return `Result<Texture, RenderError>`, rejecting empty dimensions and insufficient pixel storage before use. Owned allocations report capacity failures through the same error path.

### Changed

- The no_std Three Body demo uses borderless 16×16 images without decorative rings or header text.

- Widget output plans reuse stable local measurements, refresh consumers when source geometry changes, and recalculate peak workspace requirements.

- Widget output plans retain dependency structure across content changes and retry failed batch preparation without repainting successful outputs.

- Retained layout trees skip parked-branch maintenance while structure is unchanged and retire nodes whose layout components are removed.

- FollowBounds publishes changed subtree geometry in dependency order without republishing unrelated branches for each follower.

- Dirty-region queries reuse successfully prepared layout until layout inputs change, without consuming pending paint damage.

- Output dependency propagation shares source checks across consumers while retaining per-consumer invalidation and consumption tracking.

- Linux X11 SDL and WGPU surfaces share asynchronous multi-format clipboard transfer, incremental selection delivery, snapshot validation, and cancellable connected socket waits.

- Windows SDL and WGPU surfaces share native multi-format clipboard transfer for Unicode text, HTML, RTF, PNG, file lists, and registered MIME data. Writes validate all representations before clearing; reads copy one native snapshot and use system image codecs.

- Web native paste imports file payloads through the acknowledged clipboard queue, preserves the original target selection, and rejects incomplete transfers without partial edits.

- macOS SDL and WGPU surfaces share native multi-item clipboard transfer for text, HTML, RTF, images, URI items and custom MIME data. Invalid writes preserve existing clipboard contents; reads verify the pasteboard generation. Native access stays on the main thread.

- SDL GPU coverage text shares uploaded font surfaces and retains ordered run geometry across translation and color changes. Geometry and raster fallback entries share the existing text cache budget; full glyph signatures guard cache hits.

- SDL GPU text caches and staging buffers belong to the renderer factory, follow device generations, and release their storage on memory trimming.

- SDL-GPU retains bounded tessellated path meshes across translation and color changes, verifies complete geometry signatures on cache hits, and exposes geometry limits and cache statistics through the renderer factory.
- SDL-GPU rounded primitives and lines avoid temporary heap paths; cached dashed strokes skip outline expansion.

- Widget outputs automatically select native targets within the existing output and backend workspace budgets, retain software fallback and history, and never replay failed View callbacks. Projected paths reuse bounded software rendering on SDL-GPU and native WGPU.

- SDL-GPU and native WGPU check complete target fallback capacity before native production and prepare reusable WGPU edit storage before drawing.

- SDL-GPU and native WGPU route transformed lines and arcs through bounded software fallback, preserving affine rasterization and projected stroke geometry.

- WGPU fallback writeback preserves specific texture-source errors.

- View path clips use bounded software scopes when native clipping is unavailable. Region translation preserves affine drawing and clip transforms without replaying View callbacks.

- SDL-GPU and native WGPU target readback write directly into destination pixel regions without an intermediate CPU texture, preserving clipped offsets and row padding.

- Native output production reuses budgeted binding workspace independently of View paint workspace, with capacity checks before target writes.

- SDL-GPU blits sample compatible same-device native textures directly with premultiplied opacity. Other sources reuse pixel readback and upload caching; active or unfinished targets are rejected before cache lookup.

- WGPU blits sample same-device native textures directly and use the existing upload cache for other sources. Rectangle and projective sampling preserve premultiplied alpha; active or incomplete sources are rejected before cache lookup.

- `Texture::backend_target()` exposes checked read-only native storage to backend consumers without readback. Invalid native storage with a valid CPU copy remains usable through pixel uploads; incomplete contents and access conflicts are rejected.

- Native texture storage retains its source, prepares CPU pixels on demand and reuses readback capacity. Output writes share existing publication and history slots; failed writes and reads do not expose incomplete pixels. Native upload identities remain distinct across resource replacement.

- WGPU supports source-owned RGBA8 native targets, retained multisample attachments, incremental drawing and nested target restoration. Offscreen scopes reuse frame workspace without clearing the window; invalid device state blocks subsequent drawing and presentation.

- WGPU readback reuses staging buffers and mapping state, writes checked pixel destinations, and discards failed mappings before retrying. Factory memory trimming releases retained readback storage.

- SDL-GPU supports source-owned RGBA8 native targets, incremental drawing, nested state restoration and alpha-aware software fallback. Invalid or abandoned target scopes prevent unsafe device reuse.

- SDL-GPU surfaces and upload caches share device ownership and resource invalidation. Driver borrows exclude source preparation, software fallback and region-edit callbacks.

- Native output storage has a backend extension contract with checked plane geometry, explicit alpha encoding, allocation requirements and source-owned pixel readback.
- Independent target scopes use target-local coordinates through region and projective wrappers, preserving parent transforms after restoration.

- Widget output pixels and paint workspaces share reserved and allocated memory accounting. Live write and workspace leases retain their charge until storage is released; owned textures report their full backing capacity to caches.
- Output clearing, history comparisons and owned snapshots use checked pixel borrows. Failed output preparation returns its reserved slot without publishing pixels; snapshots preserve the source alpha mode.
- GPU uploads use checked source pixel borrows and retain upload errors through submission and flush. Packed RGBA uploads avoid a temporary CPU copy in WGPU; Web Canvas shares the common texture cache key.
- Target readback copies and software scopes use checked writable pixels. Software scopes flush before accepting their result.
- `PaintCtx::read_pixels` retains source-read failures and borrows pixels independently of the paint context. Temporal, reflection, shadow and glow effects read sources before modifying their reusable workspace.
- Software raster batches use exclusive pixel borrows for fills, paths, glyphs, blits and blur. Write failures propagate through submission or `Canvas::flush`; blending retains the existing pixel arithmetic.
- Framebuffer region edits, readback, buffer synchronization and scroll transfers use checked pixel borrows and advance destination upload revisions. Read-only targets are rejected without copying storage.
- Software Blit sampling borrows validated source pixels before rasterization. Source-read failures propagate through renderer submission and software fallback without accepting the frame.
- Resource managers and handles accept non-`Clone` values and share their existing reference-counted storage.
- Render plane layouts reject empty dimensions and support checked construction in constant expressions. Texture storage validation shares the plane layout calculation and accepts omitted padding after the last pixel.

### Fixed

- iOS mobile hosts bind native windows to the active application scene before creating or restoring WGPU and software-upload surfaces.

- iOS mobile hosts retain the native window and displayed frame during temporary inactivity, including clipboard permission prompts, and resume input without rebuilding unchanged rendering resources.

- Web Canvas restores path clip scopes after drawing errors and renderer retirement, and rejects replacement clears inside command clips.

- Linux SDL software and GPU surfaces skip native clipboard handles on unsupported video drivers, including KMSDRM.

- App frame write scopes preserve background sampling and target readback.

- App redraws reconstruct their owned pixels before painting, preventing retained alpha and fractional viewport edges from accumulating across frames. Physical clear, drawing, submission, and buffer synchronization share non-overlapping regions while preserving scroll transfers.

- X11 clipboard requests share one deadline across setup, timestamp acquisition, and data transfer; expired operations cannot deliver successful results.
- X11 clipboard reads use XFixes ownership notifications and final server confirmation to read sources without TIMESTAMP support and reject replacement during multi-format transfers.

- SDL GPU validates offscreen scopes against the bound native target, allowing renderers that convert texture formats to complete nested rendering and readback.

- Web release optimization enables only the required WebAssembly extensions, preventing compact imports from making the gallery fail to load in browsers.

- Lumen Lab clips light paths and scan markers to the board, preventing stale beams outside the playfield.

- The reactive effect demo releases its observer when its widget subtree is removed.

- The reactive branch demo fits all layouts at its default size and scrolls when the viewport is shortened.

- WGPU keyboard text reaches App callbacks without an active editor while retired IME commits retain their original session.

- Web canvas keyboard input delivers character shortcuts to App callbacks without duplicating DOM editor text.

- Software fallback preserves rounded fills under affine transforms, including scaled blur groups and clipped scene replay.

- Read-only output history does not reserve native binding workspace. Software production reclaims unused binding storage without disturbing pending native writes.

- Output memory trimming preserves borrowed pixels and their budget charge instead of conflicting with active readers.

- WGPU readback validates source regions and buffer sizes, propagates mapping failures, and stops waiting when device polling fails.
- SDL GPU factory memory trimming releases tessellation scratch buffers.
- SDL GPU and WGPU reject failed path tessellation instead of submitting partial meshes. Failed meshes release their contents while retaining reusable buffer capacity.
- Fully clipped fallback scopes remain empty operations without allocating or validating a zero-sized texture.

## [0.50.0] - 2026-10-15

### Breaking

- WGPU surface constructors return initialization errors; render pipelines use the configured attachment sample count instead of a global constant.
- Surface frame hooks return `Result<(), RenderError>`; `begin_flush` runs before drawing and `abort_flush` releases unfinished frames. Buffer synchronization uses `RendererFactory::mirror_buffers`; surface presentation owns buffer rotation.
- `Renderer::flush` and `Canvas::flush` return `Result<(), RenderError>`. Drawing submission is explicit; dropping a WGPU renderer no longer submits or presents a frame.

### Added

- `WgpuConfig` selects presentation mode, power preference, frame latency, and MSAA for desktop and mobile surfaces. Software-upload hosts expose device and presentation settings through their GPU configuration.
- `App::snapshot()` captures a complete rendered frame through the active renderer's readback interface, preserving pixel format and stride without adding an offscreen widget or a capture queue.
- `SdlGpuConfig` selects accelerated drivers, GL multisampling, vsync, resizable windows, or desktop fullscreen. SDL GPU construction returns errors for unsupported requests and reports the selected renderer.

### Fixed

- SDL GPU uses actual logical and physical window dimensions, updates geometry before resized-window input, and presents once at the end of each frame.

### Performance

- Frame-rate caps apply to idle and failed ticks. Mobile event loops schedule logical updates independently of platform redraws.
- Idle swapchain surfaces skip drawing and presentation; exposure and content-loss requests remain pending until successful submission. Software upload backends reuse retained pixels for presentation retries.
- MIRX font rendering reuses the selected representation's validated atlas map instead of reopening and scanning it for each glyph.
- SDL renderers enable command batching by default, including explicit OpenGL driver selection. Explicit SDL hint or environment settings retain priority.
- SDL GPU reuses image uploads across rectangle and quad draws using the shared texture revision policy. SDL and WGPU factories expose bounded image-upload cache budgets.
- FollowBounds position animations reuse prepared layout trees; size changes retain normal layout invalidation.

## [0.49.1] - 2026-10-15

### Fixed

- SDL GPU text caches preserve glyph coverage and color at transparent edges, avoiding dark fringes when composited or filtered.

- SDL GPU posed glyphs retain their texel scale with region-clamped filtering. Empty text clips skip drawing instead of disabling clipping.

- Standard-error logging writes directly to the output stream without allocating a test capture buffer.

## [0.49.0] - 2026-10-14

### Added

- `PageTransition::with_direction` configures forward or backward slides without adding container properties. Navigation stacks retain automatic push/pop direction when no override is supplied.

- Nearby demonstrates local room creation, joining and session states with reactive pages, bounds-following selection, and Chinese pixel typography.

- Nearby provides menu and in-game entry, explicit local confirmation and simulated peer progress, recoverable failure cases, and game/system exit outcomes.

- Nearby animates page changes and keeps session progress on the mounted page, with page-local selection outlines and keyboard actions.

- Nearby uses independently resizable flex dimensions and consistent typography across initial canvas sizes.

- Nearby distinguishes forward navigation from returns and provides a resizable 640×480 native launcher with SDL and WGPU backends.

- `App::dirty_regions()` borrows pending redraw and scroll-transfer coverage. Single-region and multi-region queries preserve pending drawing, including changes made between queries and rendering.

- `DirtyRegions::affected_regions()` iterates redraw and scroll-transfer coverage without allocating or consuming the plan.

- `TweenConfig` separates duration and easing from running animation state. Static `Easing` descriptors provide stable curve identity for built-in and custom tweens.

- `anim::Transition` configures shared tween or spring motion for page effects and `FollowBounds::with_transition`, accepting `TweenConfig` and spring presets directly. Unchanged tween targets retain progress; redirected springs retain velocity.

- `FollowBounds` positions a widget around another widget's border or content bounds without occupying flex space, with cross-parent transforms, source clipping, and invalid-target recovery.

- `Outputs<LayoutGeometry>` exposes prepared widget bounds, resolved content bounds, screen transforms, and ancestor clipping through component-declared dependencies.

- Page Studio demonstrates nested navigation, retained controls and scroll position, application-selected pages, independent effect and Tween/Spring selection, easing and spring presets, and an animated bounds-following outline in the Gallery and native launcher.

- `PageTransition` adds tween- or spring-driven slide and group-fade transitions to page containers, with bounded pending navigation, viewport clipping, and input isolation. Unavailable fade buffers complete the switch without animation.

- `NavigationStack` retains visited page subtrees, restores them on return, and constructs destinations through typed callbacks.

- `PageView` mounts application-selected pages through typed construction callbacks and releases replaced subtrees without replacing the application root.

- `NavigationPath<R>` provides bounded observable navigation state with distinct entry identities and allocation-free prepared mutations.

- Editor Lab has a native example entry point for SDL and WGPU.

- Interaction Lab's shared setup is available on `no_std` targets with typed input handlers and feedback.

- Typography Lab's shared setup is available on `no_std` targets, including its bundled fonts and text geometry views.

- Life's shared setup is available on `no_std` targets and installs its view, update system, and timer.

- Model codecs return `EncodeOutcome::Encoded` or `Deferred` to distinguish complete archives from postponed saves. Deferred saves retain pending changes and existing failure protection without writing partial output.

- Atlas Restoration restores its Model before UI composition and saves completed drawing strokes through a reusable codec buffer.

- Persistence saves accept Model handles, Signal instances, resource borrows, and non-Model keys. Dynamic registration is available during application setup, composition, and deferred callbacks; ambiguous source registrations require an explicit key.

- Reader Settings demonstrates persistent Model preferences, reactive controls and preview, and session-only state.

- Model field archives support owned lists, maps, and sets with deterministic encoding, capacity checks, and whole-root restoration. Collection restoration retires old member identities and preserves collection observers and effect handlers.

- `commands.persistence()` queues Model saves, restores, pending saves, and IO enablement after callback borrows end. Requests retain weak instance identities and use the shared command capacity.

- `Persistence::status` reports Model registration, pending saves, operation failures, and automatic-overwrite protection without storage access or allocation.

- `App::persistence()` saves and restores registered Models by handle. Restoration publishes observations across static owned trees without replaying effects, preserves child identities, and protects invalid records from automatic overwrite.

- `PersistencePlugin::codec` selects a complete archive codec by its associated Model type. Instances share the configured codec, duplicate configurations retain the first, and nested Models use their root's format.

- Persistent Models restore declared fields before observation is initialized and register weak save endpoints automatically. Instance keys, disabled IO, duplicate-key rejection, and failed-restore protection are supported.

- Model archive codecs separate encoding, restoration preparation, and application. Weak save endpoints validate root lifetimes and confirm candidates only after successful storage writes.

- Persistent Model roots track save candidates across child and collection mutations without allocating. Ordinary Models retain zero-sized persistence state.

- Model persistence declarations generate typed field codecs, root key metadata, and prepared restores for static owned fields. Feature selection uses the mirui dependency without requiring a matching application feature.

- Persistence errors distinguish unavailable encoding or restoration capacity from storage backend failures.

- Web native clipboard menu actions use component capabilities; paste preserves string MIME representations and avoids duplicate hidden-input insertion. Unsupported file pastes leave the component unchanged.

- Pixel Loom copies, cuts, and pastes indexed frames through component clipboard capabilities. Imports validate dimensions, palette, and pixels before one undoable edit; stale results cannot modify a changed selection.

- Web clipboard writes support a single item with multiple MIME representations, including binary custom formats. Unsupported multi-item writes are rejected without discarding data.

- Ctrl/Command+X and V use the focused component's cut and paste capabilities. Key handlers can intercept these defaults; target changes and repeated keys cannot redirect or duplicate them.

- Clipboard paste commands replace the target selection or insert at its caret after checking the original editing context. Web reads retain MIME representations; SDL surfaces read text. Editor Lab includes a Paste button.

- Clipboard cut commands delete the captured selection only after a successful platform write. Changed selections, sources, and composition contexts preserve current content; TextEditing retires stale input-method sessions after accepting the edit. Editor Lab includes a Cut button.

- Ctrl/Command+A and Ctrl/Command+C invoke focused component selection capabilities after Key handlers without redirecting the target. Copy preserves active composition. SDL, WGPU, and Web forward shortcut metadata without inserting duplicate characters.

- Clipboard copy commands capture editor-local selections and report platform acknowledgment, empty selections, or errors. Web and SDL surfaces support text writes; custom components export immutable, capacity-bounded clipboard data through typed requests.

- Selection commands target text and custom components through typed request callbacks. TextEditing supplies select-all behavior, and Editor Lab includes a selection toolbar.

- Web Canvas routes DOM composition and text commits through editor sessions, converts native selection offsets, and positions the input-method anchor at the caret.

- WGPU desktop and mobile surfaces share native editor sessions, retain captured input ownership, and update soft-keyboard visibility through the Surface protocol.

- Native text-input sessions carry preedit, commit and cancellation to their original editor. SDL software and GPU surfaces update the system input method and caret area between individual input events.

- Software input methods use App-owned sessions, deferred preedit/commit/cancel/key commands, and typed provider callbacks. Editor Lab includes an on-screen keyboard and source switching.

- TextEditing keeps composition previews separate from shared document content. TextInput renders preedit selections and underlines with configurable `preedit_capacity`; composition lifecycle notifications use direct, non-consumable delivery.

- `PointerFocus` preserves editor focus during toolbar and on-screen keyboard activation, with nearest-ancestor overrides.

- TextEditing positions the caret from taps using prepared visual geometry, including scrolled and transformed editors.

- TextInput displays focused selections using prepared text geometry, including reversed selections and horizontally scrolled content.

- Editor Lab demonstrates custom search, command, and shared-document editors using TextEditing and ordinary Component/View attachment.

- `TextEditing` handles committed text, keyboard navigation, deletion, and submission through its nonpainting View, with independent selection and content notifications for local and shared documents.

- `TextEditing` binds local or shared documents with independent, validated selections and nonpainting document observation. `TextSelection` is exported from `ui::widgets`.

- `TextDocument` provides observable UTF-8 document data with prepared byte capacity, atomic range replacement, and owned Model nesting. Documents keep content separate from editor selection and composition.

- `TextEditing` extends selections with Shift+Left, Shift+Right, Shift+Home, and Shift+End while retaining the selection anchor.

- `TextEditing::Submitted` reports accepted Return presses; `SelectionChanged` reports directed UTF-8 selection offsets after input edits.

- `TextInput` accepts explicit byte capacities through `capacity` and its builder. `TextEditing` provides fallible capacity preparation; small local documents use inline storage and larger buffers are prepared before allocation-free editing.

- `TextEditing` supports validated UTF-8 selections and atomic text replacement without allocating. Editing failures preserve content and selection; text storage is private and change notifications report byte lengths as `u32`.

- Interaction Lab displays scroll position and active motion through scroll notifications.

- `ScrollStarted`, `ScrollChanged`, and `ScrollEnded` report content movement across pointer, wheel, rotary, and programmatic changes, including inertia completion and cancellation.

- `ScrollBounds` exposes the last successful layout's viewport and content extents through component queries. Configuration changes refresh the snapshot; failed layouts retain the published value.

- `Pressed`, `Released`, and `PressCancelled` report captured press lifecycles with frozen ancestor routing and explicit cancellation reasons.

- `HoverChanged` reports ordered node and ancestor hover transitions, combining mouse and pen paths without adding hit targets or visual feedback.

- `FocusChanged` reports node focus transitions across input, event callbacks, systems, and timers, with ordered loss/gain delivery and retained-identity checks.

- `Key` events carry optional modifier and auto-repeat metadata through native input, simulation, and typed callbacks. Linux keyboard auto-repeat is delivered as pressed input.

- `HostFocusChanged` and `HostVisibilityChanged` report platform state independently of App suspension across SDL, WGPU, and Web surfaces. Losing focus or visibility cancels active input before notification.

- Slider exposes `DragCancelled` separately from normal drag completion, preserving the last value on cancellation.

- `ViewportChanged` and `SafeAreaChanged` App notifications report old and new surface geometry before subsequent input dispatch.

- View `attach` accepts typed event callbacks for initialization, sharing prepared callbacks across matching entities and committing commands before subsequent attachments.

- View `input` accepts typed event callbacks for gestures, keys, and character input, sharing prepared callbacks across matching widget instances.

- `commands.emit_always` queues notifications independently of listener presence. `commands.emit` skips notifications without a matching entity listener at command commit time.

- `LazyList.items` accepts a row count or a registered ModelList/ModelMap. Collection-backed cells observe membership and expose stable member IDs through `ListItem.id()`.

- Model lists and maps aggregate direct member effects through `on_effect`, carrying stable item IDs and borrowing the same payload after individual delivery. Collection consumers persist across member removal, loading, reconciliation, and owned-field replacement.

- Model effect extractors accept `Option<E>` for a single optional event as well as fixed-capacity arrays.

- State Todo uses a Model collection with task insertion, keyed reordering, completion icons, completed-task removal, and a derived remaining count.

- Model sets load and reconcile owned values with duplicate-aware limits and recoverable input. Reconciliation retains equal stored values and publishes only membership changes.

- Model lists and maps reconcile input by business key while preserving matching identities, subscriptions, and effect routes. Duplicate keys are rejected before merging and missing members are retired. Lists adopt input order; maps retain sorted key order and use their existing keys without a separate extractor.

- Model lists and maps load owned iterators with recoverable batch errors, retained collection limits, and explicit nested capacity preparation. Loading retires old member identities; rejected preflight preserves the previous dataset and returns consumed and remaining input without cloning. Map loads reject duplicate keys before installation.

- `ModelSet` provides observable membership, sorted borrowed traversal, duplicate-free imports, and explicit capacity limits. Duplicate insertion and absent removal do not publish changes; owned fields share parent transactions without per-value Models.

- `ModelMap` provides sorted business keys, borrowed lookup, stable member identities, same-key replacement, and duplicate-checked input imports. Owned Map fields use the Model transaction and observation system; registered iteration permits item updates while guarding structural changes.

- `ModelList` stores ordered Model data with runtime capacity, stable item IDs, and capacity-bounded edits. Owned list fields share parent transactions, separate structural observations from item changes, and reject structural changes during registered iteration. Arrays, vectors, and iterators transfer data without requiring item clones; explicit reservation prepares data and observation storage.

### Changed

- Tween retargeting preserves progress for unchanged targets and configurations. Zero-duration tweens finish immediately, and looping tweens retain elapsed time and ping-pong direction across multiple periods.

- `App::dirty_region` and the low-level dirty-region collectors return `Result`, distinguishing layout failures from an empty redraw plan.

- Low-level layout callers use `render_system::try_update_layout`; the error-discarding `update_layout` entry is removed.

- Resource parameters carry their application's identity in short-lived borrows. Callback and composition helpers use explicit reborrowing without allocating parameter storage.

- State Todo saves its Model collection, including owning titles, completion, order, and sample-label progression.

- Reactive flushing tolerates callbacks that retire other queued effects, including keyed-row replacement during collection restoration.

- Tidal Atlas and Echo Walker use Model persistence codecs for replay saves, retaining their archive format and restoring before UI observation is installed.

- Folding Ark and Twin Beacons register game archives through Model codecs without separate persistence watches or captured save callbacks.

- `App::add_model` returns a pending builder. Call `.finish()` to register the Model; `.with_key(...)` configures a persistent instance before any storage access.

- Storage operations report errors and distinguish unchanged writes. File and browser storage constructors return errors instead of silently replacing unavailable or corrupt data with empty state. Persistence callbacks propagate restore failures and retain retryable saves.

- Persistence auto-saving uses `autosave(interval)`, accepting integer milliseconds or `core::time::Duration` without truncating submillisecond or long intervals.

- `TextInput` composes the `TextEditing` capability for document storage, keyboard input, selection, focus, and cursor state. Editing notifications are sourced from `TextEditing`; native keyboard requests inspect that component directly.

- View initialization follows component attachment identities, initializes chained components and late registrations, and prevents stale input callbacks from reaching replacement instances.

- Web keyboard events marked as composing remain with the input method instead of triggering editor commands or shortcuts.

- `TextCommitted` replaces character input with complete UTF-8 fragments. SDL moves native text without truncating it; WGPU commits remain intact, and TextInput applies each fragment atomically through borrowed callback commands.

- Text, Button labels, and TextInput use `capacity` for their UTF-8 byte limit. Component methods use `capacity`, `with_capacity`, and `set_capacity` without a `text_` prefix.

- Scroll geometry is read through `query!(ScrollBounds)` instead of the public `scroll_bounds(World, Entity)` function.

- Pointer boundary events clear hover and cursor feedback without changing drag capture or synthesizing off-screen movement.

- Raw pointer events carry an explicit device category. Gesture and scroll capture distinguish pointers by category and slot, preserving mouse, touch, pen, and unknown sources through backends and simulation.

- Native and simulated input deliver recognized gestures, notifications, and reactive updates before handling the next raw input.

- Simulated input root fallback installation is internal to App; explicit root overrides remain available.

- Root geometry and tap tracking use typed resources and queries instead of public World-based helpers.

- `Text::resolve` and `Localized` resolution accept an optional borrowed `I18n` instead of World.

- Theme operations use App methods and typed callback resources or commands; World-based theme helpers are no longer public.

- Custom persistence callbacks operate on captured state and byte slices without receiving World. Signal registration no longer requires a World argument.

- `LazyList` uses `items` instead of `item_count`. Replacing its data source or creation callback retires the old cell pool; membership changes reuse cells and cancel input only when their bindings change.

- Effect consumers register on Model instances with `model.on_effect(handler)` and borrow each event. The App registration entry point has been removed.

### Fixed

- Initially hidden branches prepare repaint traversal storage during layout setup, avoiding allocation when retained content first becomes visible.

- Animated transforms invalidate descendant paint, and page fades invalidate their composited output, keeping partial redraws consistent with complete frames.

- Scrolling transparent containers repaints moved content when rounded clipping, fractional offsets, or large displacements prevent framebuffer transfers.

- Unbounded resizable Gallery canvases use a compact initial size instead of filling the available workspace.

- Hiding and deleting subtrees retain individual painted regions, including border gaps and overflowing descendants. Successful erasure clears hidden paint baselines.

- Scroll transfers preserve disconnected painted fragments instead of expanding them into a single bounding rectangle. Ordinary damage, retained invalidation and overlays share the same ordered mapping.

- Border redraws preserve untouched centers, and transparent layout containers no longer enlarge damage to their entire layout bounds. Painted coverage is committed only after successful drawing.

- Dirty-region normalization preserves gaps between intersecting rectangles and produces non-overlapping redraw areas with reusable planning storage.

- Hidden and deleted subtrees retain their painted damage without forcing viewport-wide invalidation during scrolling.

- Dirty rendering repaints changed content at its transferred location during nested scrolling and records previous bounds within the painted clip.

- Scroll transfers use the last successfully painted offsets and source windows, including nested scrolling. Removed the input-side `ScrollDelta` accumulator.

- Interrupted drawing requires a complete redraw before framebuffer pixels can be reused. Full and partial frames synchronize rotating buffers through the same renderer factory.

- Painted widget bounds are recorded after successful full or partial renders, including scroll-transferred descendants. Position updates and damage collection no longer overwrite the rendered baseline.

- Page Studio keeps navigation actions within the page padding and sizes artwork to the remaining content space.

- Slider fill clipping uses the component transform during page transitions.

- TextInput content clipping uses the component transform for text, placeholders, selections, carets, and preedit underlines.

- Spring motion preserves its overshoot before settling and remains at rest after completion, including page transitions and bounds following.

- Snapshot and rendering benchmark tools stop on layout failures instead of drawing from an incomplete layout.

- Projective snapshot tools provide a fixed animation timestep to their scheduled systems.

- Web Canvas uses physical-pixel scissors for partial redraws, preventing blended seams along fractional clipping edges.

- Empty logical regions remain empty when converted to physical pixels at fractional coordinates.

- Offscreen captures reuse software path and clip storage across frames and release it on memory warnings or when capture demand ends.

- Layout preparation reserves visual-dirty markers for initially hidden branches, avoiding marker-table growth on their first reveal.

- Pointer hit geometry uses the same scrolled pivots and combined affine/projective transforms as drawing and text editing.

- Output dependencies honor each consuming View's visual or layout invalidation policy, including publication, source invalidation, and registry removal.

- Springs retain fractional integration state across frames, allowing small ranges and near-target reversals to settle without stalling.

- Returning from a Gallery demo restores the homepage's featured selection instead of leaving the opened demo between unrelated preview cards.

- Persistence retains operation errors when a clean Model needs no write or a restore finds no record. Acknowledged writes and applied restorations clear those errors.

- Failed file writes and removals preserve the confirmed cache; Gallery game saves no longer acknowledge revisions before storage succeeds.

- Deferred entity deletion removes attached descendants, node bindings, and IDs, preserves the active App root, and repaints the vacated display.

- Clipboard completion notifications retain their originating item identity and do not reach reused list cells.

- Software input-method keys invoke the same component selection defaults as platform keys without recursively entering the input method.

- Selection requests reject replaced providers, changed component attachments, and rebound retained rows before accepting callback results.

- Editor Lab source includes the on-screen keyboard implementation.

- Text editors extend selections during pointer drags and preserve the selected range on release.

- Web runners deliver queued input within browser interactions without running an extra system or render frame.

- Widget attachments become ready before subsequent input and notification delivery.

- Editor Lab preserves explicitly attached editor appearance and document state.

- Default event command storage supports editor attachment and input payload alignment on WebAssembly.

- Gallery preview generation accepts the registered demo set without a hard-coded image count.

- Text editing revalidates retained item identity after document effects, preventing stale caret updates and notifications when an edited row is rebound.

- Temporarily borrowed framework resources retain their registry slots, avoiding hash table allocation when resources are restored during rendering and callbacks.

- Web and WGPU preserve active pointer identities without native ID truncation or mouse/touch collisions. Web cancels presses on lost pointer capture without duplicating normal release.

- SDL GPU delivers key releases through the same keyboard mapping as the SDL software surface.

- Pointer and wheel input refresh stale layout and hit geometry before dispatch, preserving pending paint damage and reusing unchanged geometry between inputs.

- Pointer movement coalescing preserves event order across button, touch, wheel, and text input in WGPU surfaces.

- Queued notifications stop after retained cells change data bindings, including callbacks remaining in an active dispatch.

- Persistence flushes retain their registry allocation and restore the registry if a save callback unwinds.

- Hidden collection cells remain idle after the data becomes empty and resume their bindings when members return.

- Input callback snapshots stop when a retained ancestor is rebound, including nested cells and repeated reuse of the same entity.

- Retiring a reused list cell discards its unread gestures from the active dispatch batch as well as queued input, while preserving later input and buffer capacity.

- Reactive list rows can initialize nested reactive properties during construction without rejecting an explicit World reborrow. Direct ambient reentry remains guarded.

- Event callbacks revalidate declared Model bindings before parameter access. Removed collection members and active collection iteration conflicts skip the callback without running its body or applying commands.

- Model-bound systems and timers skip execution when any declared binding is retired or conflicts with collection iteration. Skipped timers advance their schedules without replaying the missed invocation.

- View queries that only read their current entity invalidate local consumers instead of every instance of the same widget. Cross-entity reads and iteration retain descriptor-wide invalidation; font and text cache replacement still refresh all dependent Views.

### Performance

- Bounds following reuses prepared layout during visual motion and treats clipping changes as paint invalidation rather than layout changes.

- Transformed subtrees retain unchanged offscreen content; descendant edits invalidate containing captures without rebuilding moved captures unnecessarily.

- Widget effect cleanup no longer allocates a temporary list of effect IDs.

- Simulated input borrows scheduled events from a shared command table without allocating or cloning events during playback.

- Reactive `walk` consumes iterators directly and retains row buffers. Keyed collection reordering preserves entities and item bindings without allocating temporary row tables.

### Removed

- World-based effect cleanup and ancestor-disabled checks are internal to widget retirement and input dispatch.

- Raw `ui::despawn_subtree` is internal; author callbacks use `commands.despawn`.

- Removed the World-based `widgets::set_transform` helper. Typed `prop::Transform` updates preserve layout and invalidate changed visual output.

## [0.48.0] - 2026-10-10

### Added

- Owned Model fields use `model!(owned Child)` and register with their parent. Parent and child mutations share a tree transaction, publish observations before effects, and preserve field-bound subscriptions and consumers across replacement or swaps. Owned construction and warm updates require no framework heap allocation. State Todo binds rows directly to owned item models and derives its remaining count in the parent.
- `View::with_systems` accepts owned arrays of Model-bound systems and borrowed templates. App registration validates each system's owner and transfers systems to the scheduler without retaining another list in the View registry.
- `Outputs<TextGeometry>` provides prepared text layouts, font metrics, local caret and selection geometry, and screen-space hit testing. Text painting and geometry readers borrow the same retained layout and path-placement storage.
- `paint.request_frame()` schedules a visual update after successful output publication or main-target drawing. Failed drawing cancels its own requests; completed outputs retain theirs across downstream failures.
- **Component output dependencies.** `#[depends_on(T)]` declares current-output sources, and `#[retain_previous(T)]` requests owner history. View registration activates declarations; source edits, component removal, and entity retirement reconcile requests without changing explicit offscreen settings or consumer transforms. Mirror, shadow, glow, and temporal effects use these declarations.
- **Borrowed widget outputs.** `Outputs<WidgetTexture>` exposes completed pixels through `get(entity)` and owner-retained history through `previous(entity)`. Results publish after successful rendering, reuse pixel storage, and reject requests beyond the total stored and in-progress pixel budget before allocating pixels. Ordinary outputs use one slot; `TemporalMix` retains its own successful output across drawing batches.
- **Automatic LazyList cells.** `CreateCell` constructs retained cells through event blocks, typed callbacks, and builders. The observed `ListItem.index()` updates reactive content during reuse. Lists manage their own pools, support horizontal and vertical extents, suspend inactive cell bindings, and cancel stale cell interactions. Gallery lists and snapshot tools use the same lifecycle.
- **Layout size events.** `SizeChanged` supports event blocks, typed callbacks, and widget builders through the shared executor. Logical size changes update reactive properties in the same frame, without adding hit targets or consuming business notification storage. Layout feedback is bounded and warns on non-convergence. Curve Text updates its Model and reactive path ranges through size events; World-based layout callback APIs are removed.
- **Forward widget identities.** Static sibling declarations support forward `id(...)` references without changing component initialization or child order. Effect panels declare shadow and glow attachments with their source identities during composition.
- **Default event storage.** App prepares a small bounded notification and deferred-command preset on demand, with explicit typed overrides for larger payloads and batches.
- **Read-only View queries.** Paint callbacks use shared typed queries with point fetches, iteration, optional items, and presence filters. Static component-type dependencies drive visual or layout invalidation without per-fetch subscriptions.
- **Composition resource access.** `res!` expressions provide short-lived required, optional, and mutable resource access inside compositions, with immediate resource installation and removal through the existing application storage.
- **Node event callbacks.** Event blocks, typed inline callbacks, and named factories share source validation, prepared execution, and deferred commands. Widget builders install typed event bindings after their components are attached.
- **Resource setup API.** `App::add_resource` installs values immediately through the existing World resource storage, retaining same-type replacement and deferred resource changes inside callbacks.
- **App event callbacks.** Named callbacks handle lifecycle notifications and input fallback through the shared executor. Typed event capacities declare notification and deferred-command storage; rejected configuration changes and bindings log warnings without failing application construction.
- **Typed command capacities.** Const operation-count declarations calculate deferred payload sizes, mixed-alignment storage, and apply-function layout without exposing byte limits or allocating a type catalog.
- **Typed authoring roles.** `model!`, `res!`, `query!`, `component!`, and capability roles give generated callbacks typed access without exposing `World`, generated handles, or explicit lifetimes.
- **Deferred authoring commands.** `commands!()` records component, resource, entity, and UI property changes for ordered application after callback borrows end, while retaining command storage across runs.
- **Typed query point fetches.** `query!(...)` supports `get(entity)` with generation, driver, component, and filter validation. Read-only fetches share borrows; mutable fetches enforce exclusive row lifetimes and reuse component-change records.
- **Event type contracts.** Payloads declare routing, source capabilities, and validated selector options. Widget sources remain tied to their component type, and notification results exclude propagation control.
- **Typed gesture payloads.** All eight gesture payloads, recognizer carrier variants, and component selectors share one declaration. Tap selectors validate counts from 1 through 255; other gestures reject tap-count options.
- **Typed input and lifecycle payloads.** Keyboard and character payloads support entity and App source capabilities; wheel and rotary payloads are App-only. Lifecycle notifications are distinct from raw suspend, resume, and quit requests.
- **Typed widget notification selectors.** Slider, Switch, Checkbox, ProgressBar, TabBar, and TextInput expose payload-specific selector constants with widget source constraints.
- **Named event callback factories.** `#[event]` generates `callback(...)` with registered Model and Copy value arguments, invocation-time resource/query access, read-only typed payloads, entity capability checks, and deferred commands.
- **Attached event sources.** The internal event installer checks generic node sources against installed components while retaining compile-time source constraints for typed widget contexts. Both contexts share callback execution and generation checks.
- **Deferred widget notifications.** Typed command callbacks record owning widget payloads and submit them after parameter borrows end. Submission validates the source and storage owner, returns structured errors, and reuses bounded command and notification storage.
- **System submission errors.** Scheduling returns deferred command failures with the system name, preserves completed updates, and stops the remaining systems in the batch without panicking.
- **Timer submission errors.** Completed callbacks advance or end their schedule even when deferred commands fail. Failures return through the system scheduler without automatically repeating completed actions.

### Changed

- View descriptor assembly and raw hook types use hidden macro support. `#[view]` and Niche declarations retain component filtering, optional painting, observations, and widget-scoped systems.

- Caret overlays declare `TextGeometry` dependencies and use typed View parameters. World-based text geometry constructors are removed; cache replacement and trimming invalidate published geometry.
- TextInput prepares its displayed text before painting and shares retained layout data with glyph and caret drawing. Placeholder changes, font replacement, and cache resets invalidate the prepared result; layout failures are reported before drawing.
- Path glyph and caret placement is prepared after layout. Painting and geometry queries read completed placement without cache mutation; replacing the layout cache invalidates retained path frames.
- TemporalMix uses typed View parameters and the shared pixel workspace. Blending requests further frames only until convergence, including quantized channel values, while frozen and unavailable outputs remain idle.
- Shadow and glow rendering use typed View parameters and the shared, budgeted pixel workspace. Published widget textures include logical geometry; effects retain their size at reduced source resolution and their position inside nested captures.
- Mirror rendering uses typed View parameters and a reusable pixel workspace. Output pixels and the reflection workspace share one byte budget; fixed-size updates reuse storage without per-paint allocation.
- Widget outputs are prepared in dependency order, including nested captures and dependencies inside captured subtrees. Full and dirty rendering share prepared results across damage regions. Cyclic dependencies skip affected output callbacks; successful consumers acknowledge published versions without an extra redraw. All widget outputs use local transparent RGBA pixels; `OffscreenAlphaMode` and parent-target initialization are removed.
- Wheel displacement uses logical pixels across Web, WGPU, SDL, and integer device adapters. Web honors pixel, line, and page units; pixel deltas follow CSS or window scaling once. Subpixel motion is retained through backend conversion, and wheel input keeps platform momentum without additional inertia.
- LazyList reuses list and cell snapshots across updates. Hidden-cell storage is prepared during creation; warmed scrolling and property updates reuse capacity. Callback-driven deletions remain generation-checked, and recursive updates cannot replace an active batch.
- Structural World access for generated reactive bindings, branches, and lists is confined to hidden macro support; `core::reactive::with_world` and `with_world_scope` are no longer public authoring APIs.
- Built-in systems retain their `name::system()` registration descriptors; raw World callbacks are crate-private.
- Composition scopes no longer expose `new` or `world_mut`, and raw widget builders are removed from the ordinary UI module and prelude. `App::compose`, generated UI, and Niche construction share the same internal implementation.
- Kinetic Console, Widgets, and Compact Widgets construct their simulation timelines through resource compositions instead of World parameters. Widgets uses named targets and shares its composition, theme timer, and input sequence across desktop and embedded setup.
- Generated layout property callbacks are confined to macro support. Layout dependency descriptors and the dependency capacity remain available from `mirui::ui`.
- State List derives its scroll extent from retained children, including row spacing and padding, and clips overflow to the list viewport. Its composition no longer writes scroll configuration through a World callback.
- Root attachment runs when the root builder completes. Selecting an existing root does not repeat attachment hooks or traverse descendants for initialization.
- Typed widget builders construct through `App::compose` with nested child scopes, component tuples, reactive property bindings, and typed events. Static components finish before attachment, property initialization, and callback installation. The builder form and SDL GPU example use Model-bound controls without direct World access.
- `#[compose]` creates stack-held composition factories. Application entry points execute them through `app.compose(parent, panel(arguments))`; direct child and Niche syntax remains unchanged. Parameters are retained until execution, and Model validation and resource access run in the construction scope.
- Declarative construction connects parents and registers final widget IDs before View attachment and reactive initialization. Tree, conditional, list, and Niche construction share the same node-finalization path.
- `App::compose` returns the composition output while retaining reactive ownership and dirty-storage preparation. Backend examples construct their roots through App.
- Per-node widget attachment reuses registration-time hook snapshots instead of allocating a hook list on each invocation.
- **Text paint dependencies.** Text Views query their layout handle and optional path and borrow font, layout, theme, and path resources while retaining glyph placement, clipping, and text-run identity. Unchanged layout handles do not publish query changes.
- **TextInput paint dependencies.** Input Views query placeholder data and borrow layout, font, theme, and cursor resources. Font-stack resolution accepts its manager directly while retaining fallback validation and cache behavior.
- **Image paint dependencies.** Image Views query their optional resource lease and borrow texture-manager and theme resources while preserving cached lease identity and borrowed vector and pixel data.
- **Showcase theme setup.** Palette installation uses the App theme-registration API without exposing World to its callers.
- **Drawing prelude.** Drawing commands and paint-context types remain in `prelude::draw`; backend traits and low-level View descriptors use their explicit render and UI paths.
- **Backend parity composition.** The calibration scene uses a typed paint View, an App-managed root, and declarative transform attachment.
- **Authoring prelude.** `World` is available through `mirui::ecs::World` rather than the default prelude. Generated authoring adapters resolve their internal ECS types without caller imports.
- **Widget notification delivery.** Slider, Switch, Checkbox, ProgressBar, TabBar, and TextInput enqueue typed notifications for delivery after the input route releases its borrows. Unsubscribed widget events do not require notification storage.
- **Event payload access.** Event blocks read fields through `event`; callback parameters provide component queries and resource access without a World callback.
- **Game keyboard bindings.** Atlas Restoration, Echo Walker, Pocket Post, Twin Beacons, and Folding Ark use named Model-bound App callbacks; focused text editing takes precedence over their character shortcuts. Twin Beacons and Folding Ark borrow their installed hint services through typed resource parameters.
- **App input and notification routing.** Keyboard editing and scroll handling precede App fallback without duplicate dispatch. Lifecycle notifications follow completed hooks in the same FIFO as widget notifications, and startup and quit run once across loop entrypoints.
- **Notification service ownership.** The runtime retains a private notification service, prepares capacity in place, and exposes no service handle for generic resource replacement.
- **Unified authoring callbacks.** Components, compositions, views, systems, events, timers, and animations share one role model with compile-time diagnostics for unsupported access and alias conflicts.
- **Unified paint context.** View callbacks use one `paint!()` capability for geometry, style, drawing, scene replay, clipping, and render-error propagation.
- **Optional View resources.** `res!(optional T)` supplies a read-only `Option<&T>` on each paint invocation, preserving callbacks when the resource is absent and sharing resource role parsing with systems and events.
- **Tap matching.** Ordinary Tap handlers match every click; counted handlers match only their configured multiplicity. Matching handlers run in declaration order until consumed, using the original target's count frozen before callbacks.
- **Optional widget paint.** Behavior-only Views register systems and lifecycle hooks without a paint callback. Paint priority is independent of registration and gesture order.
- **Niche paint traversal.** `ui!(compose ...)` descriptors retain component filters and tree attachment without generating an empty paint callback.
- **Behavior-only widget declarations.** Empty `#[view]` functions omit generated paint callbacks while retaining widget capabilities and registration-scoped systems. TabPages and LazyList use the same declaration as painting widgets.
- **Automatic view invalidation.** Mutable component queries and observed model sources drive visual or layout invalidation through declared view dependencies.
- **Gallery authoring examples.** Built-in demos and games use typed roles, bound model instances, attribute timers, and typed animation components.
- **Text input cursor API.** `CursorBlinkPhase` and `cursor_blink_system` use `ui::widgets::text_input` as their sole public path.

### Fixed

- State Todo builds its rows with `walk` and displays completion with the built-in check icon.
- Child-list mutations invalidate layout, so retained keyed rows move to their updated positions during incremental rendering.
- Orbital Mission's complete source view includes its test module.
- Changing an empty path registry's capacity preserves retired IDs and enforces the new live-path limit when reusing slots.

- Offscreen capture, composition, culling, and dirty regions share visual bounds, including unclipped children and shadow or glow overflow. Fractional output dimensions round outward; transforms retain the layout pivot, and changed output mappings clear incompatible history.
- Unclipped children remain visible when their parent's layout rectangle is outside the redraw region. Transformed widget culling includes border and text ink bounds.
- RGBA integer-scale blits preserve straight-alpha colors when compositing into transparent targets.
- Offscreen textures become readable only after successful rendering. Source preparation no longer writes to the parent target, and a failed subtree leaves completed sources intact.
- Mutable component access records entity changes so registered View bindings follow the final component value.
- Pointer and wheel scrolling share elastic resistance, content-velocity tracking, and released motion. Continuous input controls the content at both resting and moving boundaries.
- SDL surfaces enable native macOS trackpad momentum when using sdl2-compat.
- Scroll repainting preserves stationary borders and rounded backgrounds during elastic movement. Fractional movement repaints immediately unless it maps to whole physical pixels suitable for framebuffer reuse.
- Scroll input invalidates visual geometry without forcing unchanged layouts to rebuild. Clipped retained rows consume their dirty markers instead of repeatedly scheduling layout work.
- Pointer-release inertia uses recent timestamped movement, ignores stale motion after a pause, and remains independent of list cell size.
- SDL software and GPU backends preserve precise wheel deltas. Wheel input updates scroll offsets directly without adding a second inertia curve.
- LazyList capacity changes preserve the entity of each retained cell instead of remapping indices by pool size. Unused cells are hidden and reused when needed.
- LazyList preserves partially visible rows at fixed-point boundaries, separates overscan from the visible index, and hides rows outside the data viewport during elastic scrolling. Tail positions no longer move backward to fill the retained pool, and row positions use checked content geometry.
- Widgets input simulation targets its own named controls rather than the first controls of each type in the application.
- Orbit Console preserves its caller's parent background and paints its own shell.
- CompactCurveText keeps animation state on each animated Text and follows its current path.
- Subpixel bars use their own parent container's live bounds instead of a shared arena resource.
- LazyList constructs and lays out cells in the first valid layout pass. Data shrink suspends expired cell bindings before they read removed items.
- Pointer hit testing respects clipping containers and transformed viewport bounds used by rendering.
- Static component attachments are available during widget initialization, including attachments on layout Views. Reactive captures are prepared before attachment values can move Models, while static bounded content is seeded before consuming ordinary captures.
- Offscreen texture lookups retain source-specific pixel formats when transparent RGBA and opaque RGB565 buffers share a cache.
- Texture-reference invalidation tracks the full source identity and initializes new references even when pixel revisions match.
- **Reactive World windows.** Ambient structural access checks the window's World identity independently of the current model owner, preventing foreign composition scopes from inheriting another World's mutable access.

- **Gesture parent cycles.** Shared bounded branch checks validate cycles before focus and tap tracking, preserve hidden and disabled behavior, and stop at stale entity generations.
- **Simulated tap dispatch.** Scheduled input and timelines update focus before callbacks and use the actual tick time for tap-count tracking. Hidden gesture targets leave focus unchanged.
- **Shared event captures.** Named callback factories accept optional Model bindings and other shared values while validating registered Model owners through one capture contract.
- **Input feedback View filters.** Cursor and rotary overlays declare their component filters and invocation-time feedback resources through typed Views. Overlay marker changes participate in visual invalidation, and paint ordering is checked independently of registration order.
- **Composition Model ownership.** Declared Model parameters are validated against the supplied UI scope before the function body executes, including nested optional roles. Foreign and ended registrations are rejected without preceding authored side effects or added validation allocations.
- **Tap count installation.** `on Tap(n)` validates its `u32` count once during handler installation. Invalid counts log a warning and skip the binding without panicking, blocking valid handlers, or installing an unused input target.
- **Gesture batch storage.** App and simulated input reuse separate read and write buffers instead of collecting a temporary Vec for each dispatch batch. Callback-created events remain outside the current batch, and unwinding retains reusable storage.
- **Disabled gesture routes.** Typed gesture selection rejects disabled nodes and ancestors before selecting internal or authored callbacks, without suppressing business notifications.
- **Retired event listeners.** Installation and route selection release stale entity listeners and their bounded slots without changing frozen routes or allocating retirement storage.
- **Event callback paths.** Generated callback factories preserve `self::` and `super::` paths in payloads, model and resource roles, queries, value parameters, return types, and const arguments.
- **System, timer, and View paths.** Generated factories preserve relative role types, access metadata, generic bounds, View hooks, and schedule expressions. Generic paint adapters forward type and const arguments explicitly.
- **Rotary target validation.** Retired scroll targets and targets without a scroll offset are ignored without marking recycled entities dirty.
- **Native key release events.** SDL and WGPU forward both states of supported editing keys without repeating character input or quit requests on release.
- **Lifecycle requests during simulation.** Active input simulation suppresses real interaction without discarding suspend, resume, or quit requests.

## [0.47.0] - 2026-09-29

### Added

- **Bounded text content.** `Text` and `Button` accept `text_capacity` for reactive labels, format into reserved UTF-8 storage, retain valid content on overflow, and report invalid first values before rendering.
- **Bounded text-layout storage.** `App::with_text_layout_capacity` reserves retained layouts, measurements, output buffers, and shaping workspace before layout; declared capacities and the total byte budget are enforced on later frames.
- **Composable text-layout requirements.** UI modules declare their own bounded layout requirements; `App` combines them before the first layout pass and reports capacity failures without replacing the active cache.
- **Web Canvas text resource counters.** Bounded `Text` runs carry stable widget identity through renderer scopes; the Web Canvas factory reports successful glyph uploads and cached pixel bytes. Packed RGBA uploads reuse source bytes without an extra Rust pixel copy.
- **Reusable Web text raster storage.** Web Canvas retains bounded text rasters in preallocated RGBA and offscreen-canvas slots. The prepared extent follows viewport scaling.
- **Web text scratch resource accounting.** Bounded raster preparation checks the old and replacement pools together and reports current and peak managed resources, including partial failed preparations.
- **Registered model calls.** `#[model]` forwards model methods through instance handles returned by `App::add_model`; multiple instances of one type remain independent, and handles reject access after their registration ends.
- **Model-local helpers.** `#[model(local)]` keeps implementation-only methods on the raw model without generating handle forwarding, while preserving ordinary Rust signatures.
- **Fallible model commands.** Mutable model methods returning `Result<Change, E>` preserve typed errors through generated handles; rejected commands publish no observations or revisions and discard pending effects without allocating.
- **Cross-module model declarations.** Qualified `#[model] impl` paths target models declared in another module; conditional observers and effect extractors keep their generated storage and accessors under the same configuration.
- **Owner-scoped reactive dependencies.** Registered effects and computed values clear old Signal/model edges when a branch changes and reuse reserved graph storage for the new edges.
- **View dependency ownership.** Explicit `watch(...)` bindings use independent owner-scoped graph consumers, preserving other Views on the same entity when one binding is removed.
- **Retained reactive `if` branches.** `ui!` builds each `if` branch once and switches visibility without recreating its widgets; multiple roots retain source order and local state.
- **Retained reactive `match` arms.** A match without value bindings builds its arms once and switches visibility while retaining widget state. A match with any bound-value pattern keeps structural rebuild behavior and manages all top-level roots.
- **Bound model declarations.** `#[component(bind(...))]` stores model handles in named fields, while `#[compose(bind(...))]` maps named parameters to shared handles. Bound component cloning shares instances without requiring the model data to implement `Clone`.
- **Shared bound UI callbacks.** `#[compose(bind(...))]` shares named model handles across generated `ui!` event and reactive callbacks, allowing multiple controls to reference one instance without explicit handle clones.
- **Bound child composition.** Direct `ui!(child(model))` calls and child compositions inside widget trees share named bound handles, including qualified `mirui::ui!` and local `crate::ui!` calls, without changing the move behavior of other arguments.
- **Scoped component reads.** `com!(entity, T)` reads a component from the active composition or event context without subscribing to changes.
- **Reactive audio state access.** `AudioHandle::state_signal()` exposes the shared audio state for reactive UI properties without a World resource lookup.
- **Observed model fields.** `#[observe]` on small model fields generates tracked handle getters; model updates compare field values and notify only changed sources after releasing the model borrow.
- **Derived model observations.** Zero-argument `#[observe]` getters in a model impl expose independently tracked results and notify only when the computed value changes.
- **Named model revisions.** `#[model(change = ..., watch(...))]` maps returned change masks to independently tracked revision getters without suppressing ordinary observed-field updates.
- **Typed model effects.** `#[effects]` drains fixed arrays after model commands; `App::on_effect` registers one consumer per event type and model instance, and callbacks run after the model borrow is released.
- **Model effect transaction boundary.** Effect consumers may read committed models but cannot start nested model writes; an unwinding callback restores the access scope without poisoning the committed model.
- **Instance-bound systems.** `#[system(bind(...))]` captures specific model handles at registration and reads `Copy` resources for each invocation; existing static systems remain available.
- **Selected component lifecycle records.** `World` coalesces structural changes for watched component types and retains queue capacity across drains.
- **Observed View bindings.** Filtered Views can subscribe to model sources per entity and registration; component replacement, removal, and despawn release old bindings before the next paint.
- **Typed model Views.** `#[view(component = T)]` declares the primary entity filter separately from paint parameters, maps component fields to temporary read-only model borrows, and subscribes to explicit observed sources.
- **Model View lifecycle.** Observed model subscriptions reserve visual notification capacity when bound, coalesce repeated entity notifications, and release bindings after component removal or App disposal.
- **Slider value updates.** Input gestures and property projections share value clamping, change detection, and visual invalidation; programmatic updates do not emit gesture events.
- **Switch value updates.** Tap and property changes share animation seeding and change classification; tap callbacks run after invalidation and may remove the control safely.
- **Checkbox checked-state binding.** `Checkbox.checked` accepts reactive values and shares one update path with taps; programmatic changes do not emit toggle events.
- **Callback-safe control updates.** TabBar and TextInput invalidate before dispatching change callbacks, allowing callbacks to remove their control without a stale write afterward.
- **Reactive widget projections.** Audio output state is exposed as a compact signal, while `ui!` supports reactive visibility and progress values without frame-by-frame widget synchronization.
- **Reactive geometry and borders.** `ui!` accepts reactive `left`, `top`, `border_color`, and `border_width` values with layout or visual invalidation matched to each property.
- **Reactive slider and switch values.** `ui!` binds `Slider.value` and `Switch.on` to model state without emitting input events; externally changed switches retain their animation.
- **Shared audio controls.** `App::audio()` returns a cloneable `AudioHandle` for the plugin's single fixed-capacity bus. Host controls and demos use the same mute and output state; handles stop accepting commands after the App is dropped.

### Changed

- **System construction.** `System::run` stores a `SystemCallback`; use `System::new` for static functions and `System::bound` for callbacks tied to registered model instances. Direct `System` struct literals are no longer supported.
- **Owned reactive cleanup.** `core::reactive::cleanup_effects_for` now takes `&World` before the entity so effect and widget cleanup stays within the owning application.
- **Macro-bound Gallery games.** Game demos separate composition, rendering, input, persistence, systems, and domain state while registering generated Views directly and routing controls through bound model commands.
- **Reactive Todo example.** One observed model owns the three item states and derives the remaining count; row taps update the bound instance.
- **Marble collision checks.** Distant rails, pads, and ball pairs are rejected by squared distance before fixed-point square root; near-contact thresholds and response remain unchanged.

### Fixed

- **Initial pointer state.** Preallocated pointer state begins outside the viewport, preventing hover feedback before the first pointer event.
- **Gallery game interaction boundaries.** Drag transactions finish after layout replacement, expedition overlays block underlying edits, message-only updates avoid canvas invalidation, and unchanged persistent state skips serialization.
- **Marble Play slider notifications.** BPM, gravity, and bounce controls skip model change notifications when different input values resolve to the current setting.
- **Marble Play scene cards.** Tap targets match the painted cards; gaps and margins no longer select a scene. Play/Edit gestures and Settings controls stay in their respective panels.
- **Resource replacement.** Updating an existing World resource reuses its allocated slot, including per-frame timing resources.
- **Switch initialization.** The layout-dependent initialization pass visits Switch components without allocating a temporary entity list each frame.
- **Web text scratch retry.** Failed scratch preparation stops rebuilding the same invalid request each frame, backs off transient failures, and releases reconstructible pools on memory warnings.
- **Marble Play Inspector text.** Audio-enabled Inspector controls reserve enough measurement and layout slots for the first pitch and timbre changes within the embedded text budget.
- **Hidden subtree first reveal.** Apps reserve dirty-traversal capacity for their constructed entities so opening an initially hidden panel does not grow the traversal stack.
- **Web bounded-text raster reuse.** A changed text run redraws in its own retained slot instead of evicting another run; resource counters distinguish run replacement and glyph-cache fallback causes.
- **Single-handler gesture dispatch.** Internal widget gestures keep their handler snapshot on the stack when one View matches, avoiding an allocation on the first Slider update.
- **Pointer event storage.** Apps initialize cursor and gesture-event capacity before input; pointer events update the retained cursor instead of replacing its World resource.
- **First page-switch rendering.** Dirty plans reserve space for both tracked regions and exact invalidations, while software renderers reserve scanline coverage for the current viewport width before drawing.
- **First app tap storage.** `App::with_factory` initializes multi-tap tracking with its other input resources, so the first Tap does not allocate the tracker during dispatch.
- **Dirty component storage.** Apps reserve slots for constructed entities before visibility updates, so cached page switches do not grow the dirty store.
- **Software arc storage.** Direct and affine arcs reuse the renderer's path commands instead of allocating a temporary path per draw.
- **Web Canvas clipping.** Clipped draws reuse their known transform instead of creating a DOM matrix for each clip.
- **First retained text branch switch.** Initial layout reserves component storage for text handles in hidden branches, avoiding allocation when those branches first become visible.
- **Software line drawing.** Straight lines use stack-backed path commands instead of allocating a temporary path for each draw.
- **First dirty-frame allocations.** App initialization reserves the fixed dirty-region slots and previous-frame plan storage, so ordinary dirty rendering does not allocate those buffers on first use.
- **Text layout failures.** Full and dirty rendering stop before drawing or flushing when text preparation exceeds capacity; `App::last_text_layout_failure()` reports the widget, stage, and capacity details for a retry.
- **Hidden roots.** Hiding an app root retires its text layouts, rejects stale hit targets, and clears the previous frame to the active theme surface color.
- **Cached branch layout storage.** Hidden branches retain their layout nodes, while initial layout reserves geometry and hit-test capacity for their first reveal.
- **Retained layout snapshots.** Visibility and viewport changes preserve reusable layout storage while refreshing computed geometry, hit testing, and dirty rendering.
- **Inactive text layouts.** Hidden, detached, and previous-root text layouts and measurements are retired before the next layout tree is built; visible owners keep their cached handles.
- **Bound callback capture.** Generated `ui!` callbacks share a bound model for free references and implicit named references in standard `format!` and `format_args!` calls. Same-named fields, local variables, escaped braces, and pattern bindings do not create an unused capture; explicit named format arguments follow their value expressions.
- **Fixed-size Web Canvas input.** Backend viewports retain the declared logical dimensions when quantized display scaling cannot reconstruct them from backing pixels, keeping hit testing aligned with pointer events.
- **Reactive form branch IDs.** Retained submit buttons use distinct lookup IDs, allowing Gallery previews to build both conditional branches without an identity collision.
- **Declarative root order.** Top-level widgets attach in source order relative to slots, compose calls, and cached condition branches.
- **Reactive notification allocations.** Effect queues reserve capacity at registration, while shared signals propagate to computed values and flush processes pending effects and widget invalidations without copying subscriber lists or allocating temporary vectors.
- **Model observer scheduling.** A command that changes several sources read by one effect queues that effect once per flush; repeated widget notifications also coalesce until consumed.
- **Computed ownership.** Computed values created inside an App keep that owner, reject reads from another App or after its disposal, and cannot mutate models during evaluation. Ownerless computed values cannot read registered models.
- **Computed propagation storage.** Model changes propagate through registered computed values to effects without cloning subscriber lists or allocating during the update and flush.
- **Model View subscriptions.** Subscription cancellation stores a weak owner and source identity instead of an allocated closure, so repeated bindings reuse their retained source storage.
- **Model rendering boundary.** Manually registered Views reject model writes while painting, matching generated Views, and restore write access after an interrupted render.
- **Model registration lifetime.** Dropping an App or removing a model registration invalidates its handles even when another owner retains the underlying storage.
- **Audio control state.** Rejected mute and master-gain commands leave the reported bus state unchanged; sink failures remain visible until a successful output restart.
- **Text layout handles.** Cache slots retire when their generation is exhausted instead of wrapping and potentially accepting stale handles.
- **Subtree dirty traversal.** Marking and clearing a subtree reuse retained traversal storage after the first walk, including after an interrupted walk.
- **Reactive identity exhaustion.** Slots retire when their generation reaches its limit instead of panicking or reusing an old identity.
- **Reactive work isolation.** Signal-driven effects and widget invalidations stay with their owning World, including when worlds reuse the same entity identifiers.
- **Absent component access.** `World::get_mut` and `World::remove` no longer create storage for component types that have not been inserted.
- **Reactive scope recovery.** Nested composition, gesture dispatch, and tracked evaluation restore their owner and consumer context after unwinding.
- **Reactive effect ownership.** Widget effects are reclaimed only by their owning World, and reused reactive identities reject stale notifications.
- **Marble Play state display.** Page controls, pad properties, counts, and settings follow a compact model projection without a hand-written widget synchronization pass; collision hit counts update with visual-only physics changes.
- **Web Gallery viewport input.** Retained layout geometry is invalidated when the browser viewport or safe area changes, keeping pointer hit testing aligned after resize.
- **Web Gallery audio controls.** External and in-canvas mute state stay synchronized, browser audio activation reports its pending state, and remembered preferences wait for a trusted interaction before playback.

## [0.46.3] - 2026-09-21

### Added

- **Interactive homepage build walkthrough.** A keyboard-, pointer-, and touch-operated card stack connects typed composition, responsive constraints, and renderer routing with motion-aware transitions.
- **Homepage getting-started path.** Navigation and hero actions lead to crate installation, API documentation, and the `mirui-templates` generator commands for SDL, WebAssembly, workspace, Android, iOS, and ESP32-C3 projects.
- **mirui.rs homepage.** A responsive Play catalog combines one live Web Canvas, layered featured-demo navigation, category tabs, source inspection, theme and language controls, and build-generated previews for the complete 71-demo registry. Selecting a card opens the live demo in a focused presentation without a separate Gallery page.
- **Demo-owned Gallery sizes.** Optional minimum and maximum width and height contracts define responsive canvases, while equal bounds retain a fixed logical viewport and uniformly scale rendering and input to the displayed canvas.
- **Bounded audio runtime.** Feature-gated command queues, static cue banks, parameterized tones, fixed-voice integer mixing, lifecycle-aware plugins, Web Audio scheduling, SDL callbacks, and a caller-owned embedded output seam add sound without enabling heap growth in the real-time path.
- **Marble Play sequencer.** Per-pad pitch and timbre controls, a continuous 55–160 BPM transport, quantized collision voices, pad-wide polyphony control, output compression, and user-recorded loops turn physical contacts into a bounded rhythm instrument without a permanent backing track.
- **Transactional pointer cancellation.** Surface cancellation and application suspension terminate active pointer work through `PointerCancel` and `DragCancel`; cancelled scroll gestures stop without seeding inertial motion.
- **Marble Play demo.** A bounded fixed-point physics toy combines live marble simulation, transactional pad editing, scene presets, semantic controls, and allocation-stable visual feedback in a 480 × 320 Gallery surface.
- **Lumen Lab demo.** Five bounded mirror-routing puzzles combine integer ray tracing, fixed-capacity undo, modal level selection, hints, and an optional allocation-free light chase in a 480 × 320 Gallery surface.
- **Pixel Loom demo.** A four-frame pixel editor combines nibble-packed artwork, transactional mirrored strokes, fixed-capacity undo, three templates, onion skinning, and allocation-stable playback in a 480 × 320 Gallery surface.
- **Moss Study demo.** A finite B3/S23 cellular garden combines age-aware rendering, transactional brushes, rotatable glider stamps, deterministic seeds, fixed-capacity undo, and bounded evolution timing in a 480 × 320 Gallery surface.
- **Pocket Post demo.** Three bounded parcels follow fixed-point routes whose switch decisions lock at junction crossings, with deterministic manifests, fixed-step dispatch, capped streak scoring, keyboard controls, and modal shift summaries in a 480 × 320 Gallery surface.
- **Logic Circuit demo.** Three finite combinational-logic tasks provide transactional wiring, atomic cycle rejection, bounded undo and trace rings, exhaustive truth-table verification, and cancellable gate movement in a 480 × 320 Gallery surface.
- **Module Factory demo.** Three finite production orders combine transactional grid editing, bounded undo and telemetry rings, conservative material transfer, explicit backpressure, and fixed-step processing in a 480 × 320 Gallery surface.
- **Orbital Mission demo.** Three fixed-step trajectory tasks combine bounded maneuver planning, caller-owned prediction, finite trail and telemetry rings, and explicit sampling windows in a 480 × 320 Gallery surface.
- **Tidal Atlas demo.** Four deterministic islands combine terrain-aware placement, forecast scoring, seasonal tides, inherited doctrines, and fixed-capacity undo in a 480 × 320 Gallery surface.
- **Echo Walker demo.** Twelve generated rooms combine recorded routes, periodic gates, persistent fragments, and fixed-capacity undo in a 480 × 320 Gallery surface.
- **Twin Beacons demo.** Thirty-six paired-grid puzzles combine synchronized movement, direction mappings, keyed doors, fixed-capacity replay, exact bounded hints, and an independent versioned save in a 480 × 320 Gallery surface.
- **Folding Ark demo.** Thirty-six compact folding puzzles combine one-cell and two-cell poses, fragile floors, bridge switches, seals, fixed-capacity replay, exact bounded hints, and an independent versioned save in a 480 × 320 Gallery surface.
- **Atlas Restoration demo.** Thirty-six nonograms combine sizes from 5 × 5 through 10 × 10, givens, continuous strokes, fixed-capacity undo, clues, checks, hints, and an independent versioned save in a 480 × 320 Gallery surface.
- **MIRX grayscale font generation.** `cargo xtask gen-mirx font --format gray` recognizes the current `icu` coverage artifact name when moving the generated file to its requested output path.
- **Afterhours replay persistence.** Tidal Atlas and Echo Walker record bounded command logs with a versioned wire header, CRC-32 validation, caller-provided encoding storage, atomic semantic replay, and Gallery persistence adapters.
- **Declarative drag cancellation.** `on DragCancel` handlers participate in the typed `ui!` gesture syntax for transactional interactions.

### Fixed

- **Gallery game covers.** The complete preview surface now opens its game while preserving the arrow affordance and independent source action.
- **Gallery featured-demo carousel.** Previous, live and next cards now travel directly between measured physical slots while a new side preview enters from outside the stack. Static and live content exchange only after reaching identical bounds, avoiding both a hard handoff and a second positional transition. Decorative hero labels no longer enter browser text selection.
- **Gallery focus transitions.** Live demos return to the originating hero or catalog card, preserve the homepage scroll position, and keep a stable viewport width throughout the reciprocal transition.
- **Gallery source layout and themes.** The source panel now reserves responsive desktop or mobile space and recenters the canvas within the remainder; navigation contrast and the light-theme background grid remain visible in both themes.
- **Desktop Gallery navigation.** The header menu now collapses and restores the desktop navigator, with active demos refitted to the resulting stage space.
- **Gallery backend example gating.** SDL-only diagnostic examples declare their required feature so pure WGPU and Web Canvas example matrices compile without unrelated SDL imports.

## [0.46.2] - 2026-09-20

### Fixed

- **Mobile control gestures.** Fractional-density displays preserve the layout coordinate extent during hit testing; touch jitter uses radial device-independent slop, the threshold-crossing sample reaches drag handlers, and horizontal sliders retain their drag axis inside scrollable layouts.
- **WGPU bitmap text.** One-bit coverage atlases use nearest sampling while antialiased coverage and signed-distance fonts retain filtered sampling.
- **WGPU path gradients.** Linear and two-circle radial path fills evaluate MIRX units, transforms, spread modes, and bounded stops in the fragment shader without a software readback pass.

## [0.46.1] - 2026-09-20

### Added

- **Signal Scope demo.** A responsive fixed-point oscilloscope combines live controls, deterministic dual-channel animation, and lossless LZ4-compressed MIRX artwork across native and Web Gallery targets.
- **Surface safe areas.** Mobile surfaces publish logical system insets, and application roots apply them as minimum content padding with an explicit fullscreen opt-out.
- **Native text editing.** Focused editable widgets control the mobile software keyboard, and fixed-capacity text input accepts UTF-8 scalar input without hidden allocation.
- **Memory pressure hooks.** Native memory warnings release reconstructible renderer and layout caches while preserving application state and notify plugins through `Plugin::on_memory_warning`.

### Changed

- **Native-density software presentation.** Mobile software rendering selects the highest device-density framebuffer admitted by a 32 MiB default budget and avoids filtered presentation at exact native size.

### Fixed

- **Mobile lifecycle recovery.** Android and iOS hosts ignore stale window events, retain WGPU device identity across ordinary suspension, recreate software presenters after same-size resume, and recover boundedly from outdated or lost WGPU surfaces.
- **Mobile input identity.** Opaque native touch identifiers map to stable compact pointer slots until each contact ends instead of being truncated to one byte.
- **iOS drawable geometry.** Full-surface rendering and logical safe-area insets use one physical coordinate model across resize and density changes.

## [0.46.0] - 2026-09-18

### Added

- **Native mobile hosts.** Android NativeActivity and iOS application loops retain mirui state across suspend and resume, route touch and keyboard input through WGPU surfaces, and use single-sample mobile pipelines without an extra full-screen multisample attachment.
- **Bounded mobile software presentation.** A caller-configured software surface retains one RGBA framebuffer, uploads dirty regions through WGPU, rejects framebuffer sizes above its explicit memory budget, and preserves the last admitted buffer when a resize exceeds that budget.

## [0.45.0] - 2026-09-18

### Added

- **Declarative retained scrolling.** `Scroll` creates a clipped column with the required input components, and zero `ScrollConfig` dimensions derive their extent from retained descendants without a demo-side synchronization system.
- **Semantic button labels and input targets.** `Button("Label", ...)` creates a centered label with built-in control metrics; `HitTarget` controls event targeting while `InteractionFeedback` independently opts semantic controls into hover and press visuals.
- **Layout-responsive DSL.** `@width`, `@height`, and named `@id(...).width` / `height` dependencies derive typed widget properties, including flex direction and text paragraphs, from computed geometry; `container: true` defines the nearest responsive scope, aliases expose concise local names, and undeclared or oversized dependency sets fail at compile time.
- **Inspectable themes.** `ThemeInfo`, `ThemeId`, `ThemeCatalog`, `App::theme`, and the theme editing APIs expose borrowed identity and safe token mutation; `App::set_theme` accepts an owned palette, `ThemeId`, or static ID through one entry point.
- **Unified image sources.** `Image` accepts texture tokens, borrowed/owned vector `Path` values, or typed `IconAsset` constants through `ImageSource` and renders static vector images without transformed command buffers.
- `TouchAction` gives widgets compile-time-typed control over pointer-drag arbitration with ancestor scrollers while leaving wheel and rotary input unchanged.
- **Typed widget properties.** `WidgetMut::set` routes imperative and reactive updates through monomorphized property markers; text-path subscriptions and damage classification no longer live on `World`.
- **Reactive custom-view rendering.** `render_key: ${ ... }` declares the reactive identity of custom drawing and repaints the widget without forcing layout or exposing manual effect wiring in composition code.
- **Compact widget workbench.** A native Gallery entry automates separate endless-list, controls, and live-theme tabs, with dedicated square, portrait, and landscape arrangements instead of scaling the desktop composition.
- **Control label and text input APIs.** `Text::label` and `ParagraphStyle::label` create centered single-line control captions; `TextInputEvent::Changed` reports allocation-free content mutations through builders and `ui!` handlers.
- **Explicit Gallery scaling policy.** `DemoEntry::allow_upscale` keeps pixel-sized demos at their native dimensions while responsive showcases can fill available stage space.
- **Transformed scene replay.** `ViewCtx::replay_transformed_with_rgba` and `replay_transformed_with_scratch` apply one shared root transform to borrowed scene operations while retaining caller-owned replay storage.

### Changed

- **Retained hit-test geometry.** Layout and visual-dirty passes publish reusable input geometry for explicit controls and scroll viewports; pointer dispatch no longer rebuilds layout or allocates temporary traversal buffers per query.
- **Declarative Curve Text layout.** Compact control height and typography derive from the live stage width in `ui!`, while the path window uses one explicit geometry binding instead of polling layout from the animation system.
- **Responsive subpixel study.** Pixel-snapped and Q24.8 motion use semantic theme roles, elapsed frame time, and a bounded live arena that adapts independently across portrait and landscape canvases.
- **Responsive simulation and composite studies.** The life field uses bounded square-cell geometry, semantic presentation surfaces, reusable simulation buffers, and a native compact variant that reflows its controls around portrait, square, and landscape canvases. Composite samples retain their raw blend inputs inside themed cards that reflow across portrait and landscape canvases.
- **Responsive effect pipeline study.** Reflection, temporal mix, background blur, shadow, and glow panels inherit the active palette, retain bounded sampling geometry across portrait and landscape canvases, and animate the blur overlay without relayout.
- **Responsive cached and projective studies.** Offscreen panels inherit the active theme and remain centered without changing their fixed buffer budgets, while Cover Flow resizes cards and preserves valid perspective across portrait and landscape canvases.
- **Semantic responsive Gallery demos.** Scroll, nested scroll, text input, slider, composite, effects, and gesture examples use dedicated text widgets, bounded fluid layouts, and shared control-label styling across phone and desktop viewports.
- **Responsive component examples.** Named slots, theme switching, virtual lists, custom views, the icon catalog, and the hand-written builder example use bounded phone/desktop layouts and expose their intended component structure directly.
- **Responsive stroke study.** Stroke Styles scales and centers its static path catalog inside the live custom-view bounds.
- **Responsive motion examples.** Tween, spring, elastic, and tab navigation demos use semantic labels, bounded stages, and layouts that remain legible across phone and desktop viewports.
- **Declarative transform examples.** Affine, projective image, flip-card, book, and subpixel demos attach animation state directly through `ui!` trees, use elapsed frame time for projective motion, and adapt themed presentation to phone and desktop stages.
- **Gallery physics and effects.** The three-body field uses semantic image nodes on a restrained orbital stage, while the live effects panel groups mirror, temporal, blur, shadow, and glow pipelines into readable capability cards.
- **Gallery motion studies.** Particle, butterfly, and shape demos use responsive capability cards, semantic text nodes, theme color roles, deterministic composition, and static vector geometry while preserving their live rendering paths.
- **Gallery vector studies.** Clip, fill-rule, stroke, and gradient demos keep fixed geometry and gradient stops in static storage, resolve presentation colors through the active theme, scale logical canvases into live bounds, and avoid per-frame path allocation.
- **Responsive retained scenes.** Blur Filter and Render Showcase fit their static scene geometry into live component bounds and size caller-owned effect workspaces from the active viewport.
- **Gallery gesture and glass studies.** Pinch + Rotate uses a themed live-transform target with compact status telemetry, while the fixed-size glass demo keeps its blur sample legible at native pixel density.
- **Gallery theme roles.** Scroll, gesture, layout, interaction, typography, curve-text, Kinetic Console, Orbit Console, and tab examples use semantic palette roles for surfaces, accents, and foregrounds so their contrast adapts to the active light or dark theme.
- **Reactive button colors.** `Button(normal_color: ${ ... })` binds selected and application state directly to the button surface without imperative component mutation.
- **Semantic responsive state demos.** Gallery state, persistence, form, keyed collection, and localization examples use their corresponding text and input components in one layout that contracts for phones and remains bounded on desktop.
- **Responsive Gallery stage.** Portrait phones open landscape demos in a fitted portrait viewport, the demo selector collapses into a drawer, and the orientation control animates between the current width and height.
- **Allocation-stable vector mandala.** The animated vector demo decodes its embedded MIRX emblem once and reuses its scene operation storage across frames.

### Fixed

- **Typed property invalidation.** Property implementations classify unchanged, visual-only, and layout changes once; imperative setters, reactive bindings, and layout-responsive expressions now preserve the same damage scope.
- **Gallery retained-node updates.** Curve paths invalidate their drawing target through the binding API, while Interaction and Typography labs retain entity handles instead of resolving string IDs during live updates and rendering.
- **Stable MIRX geometry costs.** VECTOR glyph and projective-matrix wire sizes come from their owning types, while Typography Lab describes projective fallback as caller-budgeted instead of presenting one demo allocation as a format limit.
- **Stable position updates.** Writing an unchanged absolute position no longer marks the widget dirty on every system tick.
- **Responsive dependency integrity.** Widget IDs reject conflicting entity registrations, named and container dependencies follow legal rebinding and reparenting, and acyclic binding chains reconcile according to their dependency count instead of a fixed three-pass limit.
- **Text content-box layout.** Linear text measures, wraps, aligns, and renders inside widget padding, keeping compact control labels centered without changing path-text placement.
- **Showcase palette selection.** Showcase demos retain their navy, cyan, blue, violet, and amber presentation through dedicated light and dark theme IDs; the Web gallery selects the active canvas palette by ID instead of replacing it with the generic application theme.
- **Mobile Lab scrolling and text containment.** Layout, Typography, Curve Text, and Interaction Labs expose bounded vertical documents across phone orientations; long labels wrap or ellipsize, curved paths scale to the live stage, non-elastic inertia remains inside its extent, and large scroll jumps repaint the viewport instead of shifting from an empty source region.
- **Responsive gesture study.** Pinch and Rotate reflows through portrait and landscape canvases, and the Web runner no longer overwrites the Gallery shell's mobile canvas sizing.
- **Dynamic label alignment.** Gesture status updates retain their centered paragraph style instead of replacing the complete text component.
- **Transformed border invalidation.** Visual dirty bounds include the outward half of styled borders, preventing animated scale and rotation from leaving edge pixels behind.
- **Centered icon content.** Explicit icon sizes and animated scale remain centered inside their layout rectangles instead of growing from the top-left corner.
- **Gallery viewport containment.** The mobile shell no longer pans the whole document, fixed-size 128 × 128 demos remain unscaled, and desktop canvas resizing can grow vertically into the stage's internal scroll area.

## [0.44.0] - 2026-09-16

### Added

- **Path placement offsets.** `TextPath::with_offset` applies a fixed-point leading inset inside the selected range; wrapping, alignment, ellipsis, glyphs, and carets share the remaining path length.
- **Kinetic Type gallery demo.** Three retained cubic baselines morph continuously through signal-bound path revisions, with mixed-script curved text and interactive amplitude, speed, direction, and braking controls. The 128 × 128 embedded profile streams a repeated bitmap glyph run over a fixed wave with bounded runtime storage.
- **SDL GPU byte-swapped RGB565.** Axis-aligned and quad blits upload the format through a row-wise locked texture write; partial final-row padding is handled without an intermediate buffer.
- **Texture content revisions.** `Texture::with_cache_revision` keeps GPU uploads cached for unchanged offscreen generations and invalidates them after a redraw; untracked mutable buffers can remain transient.
- **Borrowed projective fallback storage.** SDL GPU and Web Canvas renderer factories accept a `ProjectiveFallback` backed by a caller-owned fixed buffer.
- **Borrowed render planes.** `PlaneLayout` and `AlignedPlane` validate address alignment, row stride, and checked byte capacity before a caller-owned buffer becomes a render target.
- **Physical render regions.** `PhysicalRect` carries clipped integer pixels across surface flush, readback, mirror, scroll, and fallback boundaries; exact fallback storage supports explicit address and row-stride alignment.
- **Render request model.** `DrawRequest` carries a borrowed command, clip, and shared projection; `RenderRoute` and `RenderError` describe exact execution and bounded failure outcomes.
- **WGPU route inspection.** `Renderer::route` classifies existing WGPU native paths and reports typed rejection for unsupported clip, blur, stroke, paint, composite, and transform semantics.
- **Backend render routes.** Software, SDL GPU, and Web Canvas expose `Renderer::route` classification for native draws and bounded projective fallback. Unsupported opacity, stroke, texture format, gradient, and quad semantics return typed errors; affine Web quad images use a direct Canvas transform.
- **Exact fallback regions.** `RenderRoute` carries the clipped physical origin, dimensions, and row stride needed to execute a bounded fallback without reconstructing its target layout.
- **Scene replay scratch.** `replay_scene_with_scratch` accepts caller-owned group and route slots; retained exact fallback routes are executed directly while overflow remains allocation-free and recomputes only the excess routes.
- **Scoped fallback replay.** `Renderer::render_scope` replays ordered commands through a region-local software renderer while callers keep global coordinates; explicit quads and nested render errors retain their original semantics.
- **Fallback scope planning.** Pixel backends convert logical scope bounds into clipped physical RGBA regions and reject missing or undersized workspace before target access.
- **Scene fallback scopes.** Projective path-clip groups retain one caller-bounded plan and replay their ordered children through a single target edit.
- **Scene replay metrics.** Optional caller-owned metrics report native and fallback commands, route reclassification, fallback scopes, planned bytes, and frame/route/scope/RGBA workspace high-water marks without heap storage.
- **Kinetic Console demo.** A 128 × 128 signal-driven instrument uses ID-addressed simulated input, flexible layout, and bounded primitive drawing for embedded targets.
- **Non-interactive roots.** App-owned roots no longer receive direct pointer hits or inherited hover and press state; interactive descendants retain bubbling and visual feedback.
- **Slider invalidation.** Value changes reuse the current layout snapshot, and unchanged pointer positions skip repaint.
- **Kinetic Console motion.** Intensity changes keep orbit and wave animation live; pause and resume use relative-time deceleration and acceleration while retaining phase across an extended hold interval.
- **Nested clip fallback.** Scene replay absorbs descendant fallback work into the nearest path-clip scope and reuses caller-owned frame storage for planning and execution.
- **Projective software strokes.** Solid paths, lines, and arcs retain full stroke geometry through homography; primitive arcs reuse renderer-owned command storage across frames.
- **Projective gradient paint.** Software and exact fallback paths inverse-map covered pixels into linear or radial paint space under homography, including gradient strokes.
- **Scene group isolation.** Blur and overlapping group opacity render into caller-owned RGBA storage, then composite once through the active backend; nested scopes reuse caller-owned frame, route, and plan slices without a recursive fixed-depth limit.

### Changed

- **Dirty invalidation API.** `World::invalidate_rect`, `World::mark_subtree_dirty`, and `World::clear_subtree_dirty` keep region and subtree invalidation under the state owner.

### Fixed

- **Curved text frame pacing.** Path placement cache generations now advance on every full or dirty render plan, preventing animated offsets from filling the embedded cache and triggering periodic recovery frames.
- **WGPU drawable recovery.** Failed frames re-arm window event pumping so a temporarily unavailable drawable cannot leave the native runner in a retry loop.
- **Animated curved text.** Fixed-range baselines invalidate visual geometry without rerunning intrinsic layout, exact repaint regions use a fixed-capacity frame queue, stale path revisions replace their cache entries, curve measurement retains a stable minimum subdivision topology across morph frames, tangents interpolate continuously, measured segment lengths eliminate repeated wide-integer normalization, native bitmap coverage avoids per-glyph inverse transforms across built-in and MIRX atlas fonts, the embedded marquee coalesces repaint into its clipped stage, and MIRX font metrics avoid repeated representation selection.
- **Backend curves, stable software glyph sampling, and scaled Web effects.** WGPU and SDL GPU submit solid strokes as one joined mesh, SDL GPU preserves integrated coverage for one-pixel strokes, software stroking applies requested joins only at semantic path commands, software glyph transforms retain high-precision inverse sampling across large viewport coordinates, and Web scene effects size reusable RGBA scratch storage for physical output pixels.
- **Embedded performance tracing.** `no_std` span recording remains disabled until a performance reporter enables it, avoiding hardware-clock reads and critical-section writes in ordinary frames.
- **Software projective paths.** Solid path fills and path clips project each flattened curve sample into the target, retain fill rules, and reuse the renderer's geometry and clip-mask storage.
- **Scene text effect bounds.** Blur extents and group-overlap checks resolve linear and posed glyph ink at the active output scale instead of rejecting text or substituting the full clip.
- **Readback preparation failures.** Deferred WGPU submission errors now stop target sampling, target edits, background blur, and capture before stale pixels can be consumed.
- **Image resource leases.** Attached image widgets reuse resolved textures without touching the LRU on every frame; token, registration, removal, loader, and fallback changes invalidate the lease before its next draw.
- **Gradient paths across pixel backends.** WGPU and SDL GPU preserve linear and radial path fills and strokes through clipped, budgeted exact fallback. Web Canvas keeps equivalent Pad fills native and uses the same fallback for repeat, reflect, and gradient strokes.
- **Composed renderer admission.** Checked draws reject transformed geometry, projected quads, path clips, blur, and invalid texture storage before the Canvas router can discard those semantics.
- **WGPU image composites.** Darken, Lighten, and Difference image draws use a clipped, budgeted target readback and exact software blend; ordinary native image draws remain unchanged.
- **VECTOR gradient stops.** Encoding, preflight, and decoding reject empty, descending, or out-of-range stop sequences before publishing output; software sampling uses the same validity rule.
- **Projective animation edge-on frames.** Image Flip, Flip Card, and Book Flip avoid singular zero-width projection frames during rotation.
- **Web Canvas image quads.** Rounded, composited, and perspective image quads use the configured bounded fallback instead of being rejected by the affine Canvas path.
- **SDL GPU image composites.** Rounded, non-native composite, affine-transformed, and perspective-quad image blits use the configured bounded fallback; ordinary image uploads remain native.
- **Software projective submission.** Checked projected draws perform one preflight; route inspection and submission report the same unsupported-geometry result.
- **Software projected images.** Quad and projective image blits preserve rounded corners, opacity, and composite modes through direct inverse sampling without an offscreen allocation.
- **Web Canvas quad image failures.** Texture upload, affine image draws, and triangle mesh draws report checked backend failures instead of leaving an incomplete frame without an error.
- **Image texture filtering.** WGPU and Web Canvas blits use nearest-neighbor sampling like Software and SDL GPU; glyph coverage and SDF sampling remain interpolated.
- **GPU texture upload invalidation.** Borrowed and mutable texture buffers bypass pointer-keyed upload caches by default; static storage and explicitly revised buffers retain cached uploads.
- **RGB565 color expansion.** Normal and byte-swapped pixels expand their channel bits to the full 8-bit range; the Gallery parity view compares padded RGB565 rows with an RGBA reference.
- **Scene blur strength and coverage.** The filter radius maps to the shared IIR decay at physical resolution, and the edited region includes edge bleed. Render Showcase displays blurred and crisp content side by side.
- **SDL GPU and desktop WGPU scene blur.** Checked blur submissions read back the clipped target region, apply the shared IIR filter, and replace the edited pixels. A configured byte budget rejects oversized regions before readback.
- **Web scene blur.** Scene replay uses the shared IIR target edit for Web Canvas blur with a configured fallback budget; Render Showcase and Blur Filter draw under checked rendering, and borrowed scene operations retain failures in the view context.
- **Physical readback bounds.** Web Canvas, SDL GPU, and WGPU clip target reads to whole physical pixels at fractional display scales.
- **WGPU target pixels.** Readback returns straight RGBA from the premultiplied render target; target edits replace clipped pixels, including alpha, without blending them over the previous contents.
- **Target edits.** Empty regions return `Ok(false)`; failed sampling or pixel writeback returns a typed error instead of being reported as an empty region.
- **Software scrolling.** Framebuffer shifts traverse rows in memmove order without allocating a row index vector.
- **Scroll target failures.** Unsupported target shifts return a render error and mark the affected subtree for repaint instead of panicking.
- **Background blur readback.** Empty target regions remain optional; unsupported or failed target sampling reaches the frame caller as a typed render error.
- **Offscreen readback.** Failed target reads invalidate the unfinished buffer instead of reusing stale pixels; GPU readback copies clipped pixels by row and destination offset.
- **SDL GPU checked draws.** Native shapes, images, path meshes, and glyph batches report failed SDL draw, texture creation, or upload operations through the checked renderer entry.
- **Projective fallback I/O errors.** SDL GPU and Web Canvas report failed target readback or upload as backend failures rather than unsupported geometry; Web Canvas rejects a mismatched readback length before copying it.
- **WGPU frame acquisition.** Checked draws report swapchain acquisition failure instead of succeeding without drawing; projective geometry is validated before acquiring the frame.
- **WGPU deferred draw failures.** Checked image and glyph draws report source upload, atlas decoding, uniform, and instance-buffer failures instead of silently dropping the affected command.
- **Offscreen pixel ownership.** SDL GPU, WGPU, and Web Canvas move readback bytes into textures without a second full-size allocation and copy; SDL GPU reports texture-upload and copy failures from target edits.
- **GPU path fill rules.** WGPU and SDL GPU preserve even-odd and non-zero winding through path tessellation, including transformed fills.
- **Checked texture storage.** Blit requests validate dimensions, row stride, and the final row's byte capacity before Software, WGPU, SDL GPU, Web Canvas, or scene capture reads the source.
- **WGPU transient images.** Axis-aligned and projected blits share the same texture upload path; transient buffers bypass pointer-keyed caching, while static cache keys include row stride.
- **WGPU image uploads.** RGB565 byte orders upload through the same checked texture path as RGBA; malformed row storage is rejected before a checked draw, and translucent projected images use premultiplied blending.
- **WGPU rounded images.** Axis-aligned and projected image blits apply destination-space corner masks with pixel-width antialiasing.
- **Web Canvas Pad gradients.** Checked path fills preserve object-bounding-box geometry, focal circles, and paint transforms through the Canvas paint coordinate system.
- **Scene capture errors.** Checked capture rejects blur and projective draws that cannot be represented, instead of recording blur as an unrelated group end.
- **Software radial gradients.** Path fills and strokes evaluate focal position, focal radius, object bounds, and paint transforms; uncovered two-circle regions remain transparent.
- **Software linear gradients.** Path fills and strokes apply object bounds, paint transforms, draw transforms, and stop alpha in one fixed-point sampler; checked draws reject invalid stops and degenerate axes.
- **HiDPI stroke clipping.** Transformed software strokes apply the physical clip once instead of scaling it twice.
- **Gradient spread.** Software repeat and reflect wrapping use constant-time fixed-point arithmetic for large negative coordinates.
- **Software render scratch.** The default renderer factory retains path geometry, scanline, stroke, and clip-mask buffers between frames.
- **Projected quad validation.** WGPU rejects degenerate or near-plane-crossing fill, border, and image quads before checked submission.
- **Web Canvas path dashes.** Dashed strokes retain their pattern alongside native cap, join, and miter styling.
- **GPU path strokes.** WGPU and SDL GPU use the shared fixed-point stroke outline for cap, join, miter and dash geometry; WGPU path meshes reuse tessellation storage.
- **WGPU uniform arena rollover.** Completed render passes are submitted before dynamic uniform offsets are reused, preserving draws beyond the fixed arena capacity.
- **WGPU projected fills.** Projective quad vertices use their own 20-byte layout, keeping animated Flip Card geometry within the card bounds.
- **Software path strokes.** Open stroke contours join matching rail endpoints, square and round caps extend outward, and dashed closed paths do not repeat an edge at the seam.
- **Text box overflow.** Explicitly sized text clips to its transformed bounds while intrinsic text retains glyph overhang; Typography Lab constrains card content and includes a U+2026 fallback for one-line mixed-script ellipsis.
- **SDL GPU path text.** Cached non-coverage glyphs use the sampled baseline rather than the line top as their pose origin.
- **Typography Lab caret input.** Tapping or dragging the path sample moves its highlighted caret using the path hit-test geometry.
- **Web Canvas path text.** Posed glyph textures use the sampled baseline as their origin, matching caret geometry and the other renderers. Typography Lab draws baseline guides beneath the text with shorter unselected caret marks.
- **Dirty-region text culling.** Zero-size layout wrappers retain visible child glyphs during partial repaint.
- **Web Canvas frame persistence.** Stable backing stores use dirty-region repaint; the first frame and backing-store changes receive a full repaint.
- **Projective glyph fallback bounds.** Linear and posed text size their bounded software target from projected glyph ink instead of the full clip, reducing readback and storage for small runs.
- **Scene replay preflight.** Affine and projective commands use backend route inspection before any scene draw; `ReplayError::Render` carries unsupported and resource errors without partially painting the scene.
- **SDL event compatibility.** Software and SDL GPU surfaces discard unrecognized window subevents before converting the event queue, preserving interactive demos with SDL2 compatibility libraries.
- **Text hit-path interaction.** Hover and press state is applied to the deepest hit widget and its ancestors, so text inside an interactive container preserves the container's visual response.
- **Projective demo rendering.** SDL GPU and Web Canvas render projected fills, borders, and plain images through bounded software fallback, sizing the target from clipped visual bounds.
- **Projective widget dispatch.** Widget homographies travel only through renderer scope; leaf commands no longer also carry a pre-projected quad, and descendant clips use transformed screen-space bounds.
- **Web release builds.** `cargo xtask wasm-build` normalizes the inherited no-color setting for current Trunk releases.
- **Atomic projective scene replay.** Renderers preflight command support, invertibility and near-plane geometry before drawing, so invalid projective groups fail without partially updating the target.
- **Scene group bounds.** Nested affine transforms and miter stroke extents contribute to filter extents and sibling-overlap checks. Projective groups and unresolved glyph ink bounds report explicit errors where exact bounds are required instead of being treated as zero-size or disjoint.
- **Text filter diagnostics.** A scene needing unresolved glyph ink bounds reports a missing rendering capability instead of blaming valid text geometry.
- **Borrowed plane uploads.** Textures borrowed from mutable aligned planes bypass pointer-keyed GPU upload caches so changed bytes are not mistaken for unchanged content.
- **Transparent projective fallback.** Software source-over keeps straight RGBA on transparent targets, and projected fallback preserves the target alpha instead of forcing modified pixels opaque.
- **Transparent composite modes.** Software blits account for destination alpha in non-source-over color blending while retaining opaque-target output.
- **Web Canvas glyph edges.** Cached software-rendered glyph pixels retain their straight RGBA colors when uploaded to Canvas image data.
- **Web Canvas draw errors.** Checked glyph and image draws report failed uploads or Canvas image operations instead of silently omitting the command.
- **Texture upload layout.** Web Canvas and WGPU share stride-aware RGBA conversion, including both RGB565 byte orders and rows with padding.
- **Hybrid path fill rules.** Composed renderers forward the requested even-odd or non-zero fill rule instead of substituting even-odd for every path.
- **Input feedback rendering.** Cursor and rotary overlays submit checked draw requests and retain backend failures in the UI render context.
- **Flip demo entity traversal.** Flip Card, Image Flip, Book Flip, and Cover Flow update existing component IDs without allocating a temporary entity list each frame.
- **Rotated bitmap glyph edges.** Software rendering bilinearly filters transformed 1-bit glyph coverage against a transparent atlas border while keeping untransformed pixel fonts on the exact raster path.
- **Interactive Gallery input.** Interaction Lab no longer installs a looping simulated pointer and rotary timeline over live user input.
- **Reactive text configuration.** Signal-driven content updates preserve the existing paragraph policy, including horizontal and vertical alignment.
- **Text box alignment.** `ParagraphStyle` supports explicit vertical alignment, and centered labels use shaped line width and measured text height instead of manual spacing or fixed offsets.
- **Thai stacked-mark shaping.** The Gallery Thai font subset includes the base and tone-mark variants required by `ตั้ง`, with zero-advance vowel and tone placement preserved through MIRX shaping.
- **Gallery SDF contours.** The bundled MiSans distance fields are generated from outline distance and non-zero winding, reducing curve stepping at large sizes.
- **Gallery HiDPI font quality.** The MiSans bundle includes exact A8 coverage at 11, 14, 22 and 28 ppem, and selects its 64 ppem distance field from 40 ppem upward.
- **HiDPI font representation selection.** Raster backends select coverage or SDF storage at physical output ppem while preserving logical shaping metrics, advances, bearings, and placement.
- **SDF edge quality across display scales.** A8 distance fields use one analytic bilinear sample and derivative per output pixel; Gallery fonts select exact small-size coverage or bounded 24/64 ppem SDF representations, while SDL GPU, WGPU, and Web Canvas cache glyph runs at physical display resolution.
- **MIRX font spacing below design size.** Glyph advances and bearings remain in requested-size logical pixels while coverage and SDF rasters scale from their representation size, preventing small text from receiving the size ratio twice.

### Changed

- **Target edit callbacks.** `Renderer::modify_target_region` callbacks return `Result`, allowing software subtree and effect failures to reach the frame caller before GPU writeback.
- **Hybrid renderer target ownership.** `compose_backend!` keeps one renderer as the output target and routes selected command classes through `RenderEngine<Target>` fields that borrow it sequentially. Routed submissions execute inside explicit begin/end barriers; Canvas helpers and renderer-wide target operations remain attached to the shared target.
- **Renderer submission API.** `Renderer` exposes one result-bearing `submit` entry for affine and projective draws; native execution and projective validation remain backend-private, while `route` supports non-mutating scope planning.
- **Visual-only transforms.** `set_transform` invalidates old and new paint bounds while reusing the existing flex and text layout snapshot; the three-body animation no longer rewrites absolute layout positions every frame.
- **Sparse dirty redraws.** Changed regions retain separate display flush rectangles; overlapping physical pixels coalesce, dense regions use one tree walk, and sparse regions avoid redrawing the gaps between them.
- **Scroll dirty planning.** Overlay repaint regions stream directly into the plan, and previous-frame rectangles reuse layout snapshot storage.
- **Frame buffer reuse.** Layout snapshots, three-body entity scratch, and dirty-region plans retain their storage across frames; unchanged text metrics skip a redundant layout pass.
- **Scene replay workspace.** Group state uses a fixed caller-owned frame slice instead of allocating a vector for each preflight and draw pass. The default replay path supports seven nested groups; deeper scenes can supply a larger slice and receive a typed capacity error before drawing.
- **Scene child bounds.** Filter extents and sibling-overlap checks traverse direct child bounds without allocating a rectangle list during scene replay.
- **Blur Filter scene storage.** Both shape sets and the filter scope use one static borrowed scene; rendering no longer builds paths or a scene vector every frame.
- **Software draw submission.** Unprojected identity and translated commands enter the direct raster path without an extra backend route call; exceptional transforms retain checked preflight.
- **Projective fallback planning.** SDL GPU and Web Canvas reuse one checked ROI plan for each submitted projective draw instead of planning again during execution.
- **Checked Gallery draws.** Gallery custom views and offscreen blits propagate backend failures to the frame caller; path-clip examples unwind their clip scope after a failed draw.
- **Checked built-in views.** Widgets submit drawing through `ViewCtx::draw`, so affine and projective backend failures reach the frame caller without a second renderer wrapper around normal draws.
- **UI render outcomes.** `App::render`, `render_dirty`, and `snapshot_widget` return typed render failures; projective widget errors stop the tree walk, and failed frames mark their subtree for repaint.
- **Checked scene draws.** Scene replay submits draw requests through a result-bearing renderer entry, preserving typed execution errors after route preflight.
- **Posed glyph run API.** Borrowed posed glyphs are available as `render::PosedGlyphs` and `render::glyph_run::PosedGlyphs`; the command module no longer defines the type.
- **Open path stroke scratch.** Software stroke rendering retains separate left and right rail buffers within a renderer, avoiding a rail clone for each open path.
- **Software stroke segment storage.** Flattened subpaths and dashed runs use reusable segment buffers with range records instead of allocating a vector for each subpath.
- **Projective path-text interaction.** `PathTextGeometry` resolves retained widget transforms and scroll offsets, projects caret and selection geometry through the same homography as rendering, and reports invalid near-plane projections; Typography Lab includes curved mixed-direction text, projective glyphs, backend paths, and explicit memory costs.

- **Bounded projective fallback.** SDL GPU and Web Canvas use an explicitly supplied fixed-capacity RGBA target for projective commands; clipped byte requirements, missing storage, and insufficient storage are reported during preflight before drawing.
- **Text on paths.** Retained path bindings constrain and place independent paragraph lines on consecutive subpaths, preserve caller-owned bounded frame storage, expose transformed caret hit testing and selection ribbons, and render posed glyph runs across software, SDL GPU, WGPU, and Web Canvas backends.
- **Canonical text layout workspace.** Mirui delegates bidi resolution, shaping, line breaking and private scratch growth to `textflow-rs` while retaining caller-owned final output, stable layout handles and one shared cache-memory budget.
- **Consolidated component demos.** TabBar selection history is signal-driven in the retained TabBar scenario; the Widgets form includes Button, Checkbox, ProgressBar and Image coverage alongside Slider and Switch.
- **Nested declarative composition.** Lowercase `#[compose]` functions can appear directly inside `ui!` trees, receive the surrounding node as parent and accept positional arguments.
- **Interaction Lab.** A signal-owned showcase combines tap counts, long press, drag, dynamic event suppression, input focus, user states, business-value controls and cursor feedback.
- **Layout Lab.** A single responsive composition demonstrates content sizing, growth limits, wrapping, bordered surfaces, absolute overlays, image placement, collection walking and conditional branches.
- **Responsive Orbit Console.** Named composition sections use flex growth, wrapping and live render rectangles across compact portrait, compact landscape, tablet, desktop and wide viewports.
- **Declarative text configuration.** `ui!` routes `font_stack` into inherited text styling and applies `paragraph` to the constructed `Text`, preserving fallback and shaping policy in declarative widget trees.
- **Consistent accelerated text caches.** SDL GPU and Web Canvas rasterize fractional-DPR bounds after scaling, key entries by semantic font identity and revision, composite opacity outside cached pixels and retain affine glyph transforms.
- **Direct WGPU glyph rendering.** Coverage and signed-distance glyphs use cached R8 font surfaces, positioned affine quads and GPU edge reconstruction without rasterizing complete runs through an intermediate RGBA texture.
- **Instanced WGPU glyph batches.** Coverage and signed-distance atlas draws upload one 40-byte affine frame per glyph and generate quad corners in the vertex shader.
- **Native posed 2D text.** SDL GPU batches consecutive coverage glyphs against cached scalar atlases, while Web Canvas applies each canonical glyph frame through its local transform stack.
- **TextFlow 0.2.2 integration.** Word wrapping retains word-first grapheme fallback through `WordOrGrapheme`; Arabic and Thai script providers assign bounded feature masks without internal glyph storage.
- **Explicit MIRX font construction.** `Font::from_mirx` and `Font::from_mirx_with_storage` require a nonzero logical ppem; raster representation sizes no longer determine the font resource size, and the free MIRX font constructors have been removed.
- **Mark-aware OpenType kerning.** Pair positioning honors `IgnoreMarks` through GDEF glyph classes and reports unsupported lookup semantics instead of silently approximating them.
- **Authoritative glyph-run rendering.** `Text` sends shaped glyph IDs, origins, offsets, fallback faces, and raster bounds through a dedicated `GlyphRun` command; software, SDL GPU, WGPU, and Web Canvas consume those positions without measuring the source string again.
- **Bounded paragraph layout.** Ordered font stacks participate in cluster-level fallback, and `max_lines` constrains retained lines, runs, glyphs, carets, rendered content, and measured height through one layout result.
- **Shaped text layout.** Text content size, constrained wrapping, line height and rendered line positions share a bounded frame cache driven by font metrics and glyph advances; `App::with_text_layout_limits` selects explicit text, glyph, line, fallback and resident-memory ceilings.
- **Paragraph-owned text policy.** `Text` combines plain or localized content with `ParagraphStyle`, including wrapping, alignment, overflow, line metrics, spacing, direction, language, shaping policy, and a bounded borrowed-or-owned feature set.
- **Glyph-ID runtime fonts.** `FontProvider` exposes stable face and glyph identities, requested-size advances, pair kerning, validated borrowed raster surfaces, and caller-buffer shaping. `Style` resolves an ordered `FontStack`, and custom font-token lookup no longer formats a heap string during layout or rendering.
- **No redundant MIRX container metadata.** Successful open proves MIRX 1.0 with zero file flags; Reader version/flag queries, Document metadata storage, and the legacy parser error have been removed.
- **Current MIRX container semantics.** Reader and document opening now reject unsupported minor versions and nonzero file flags; compatibility normalization and future-read-only states have been removed.
- **Canonical MIRX coding identity.** Open profile identifiers live under `mirx::coding::CodingId`; duplicate crate-root and `media` paths have been removed.
- **Canonical MIRX access errors.** Typed access errors live with their payload domains; IMAGE access uses `ImageAccessError`; duplicate crate-root exports and the misleading `ImageDecodeError` name have been removed.
- **Canonical MIRX value paths.** Shared color and geometry values live under `mirx::types`; VECTOR paths live under `mirx::scene`; duplicate crate-root exports have been removed.
- **Canonical MIRX alignment path.** `ByteAlignment` and `InvalidByteAlignment` live under `mirx::types`; duplicate crate-root exports have been removed.
- **Canonical MIRX reader support paths.** Reader options, limits, findings, iterators, and payload validation diagnostics live under `mirx::reader`; duplicate crate-root exports have been removed.
- **Canonical MIRX read errors.** `ReadError` lives under `mirx::reader`; the duplicate crate-root export has been removed.
- **Canonical MIRX document errors.** Open, edit, callback, and encode failures live under `mirx::document`; duplicate crate-root exports have been removed.
- **Canonical MIRX document options.** Open, encode, layout, and raw-type policies live under `mirx::document`; duplicate crate-root exports have been removed.
- **Canonical MIRX raw authoring paths.** Raw payload inputs, rewrite policies, assumptions, and removed-chunk metadata live under `mirx::document`; duplicate crate-root exports have been removed.
- **Canonical MIRX document query paths.** Document iterators and payload provenance live under `mirx::document`; duplicate crate-root exports have been removed.
- **Private MIRX checksums.** Container and payload checksums are handled by validated readers and writers instead of a crate-root checksum function.
- **Scoped MIRX descriptor edits.** Chunk flags are checked by `DocumentChunkMut::set_flags`; granular raw type, policy, and payload setters are no longer public.
- **Atomic MIRX extension authoring.** `extension::Extension` carries type, flags, payload ownership, and rewrite policy through insertion and replacement as one validated value.
- **Namespaced MIRX source policies.** `extension::SourcePolicy` grants rewrite capabilities to matching source chunks through `OpenOptions::with_source_policies`.
- **Lean MIRX removal contract.** `Document::remove` returns success without duplicating descriptor state; `remove_to_vec` remains the payload-recovery operation.
- **Explicit MIRX typed edit guards.** `edit_font`, `edit_vector`, `edit_meta`, and `edit_palette` return owned working values; `commit()` applies the validated replacement and dropping a guard discards it.
- **Private MIRX VECTOR wire machinery.** Scene values and errors remain public while operation tags, payload headers, codecs, and their implementation modules are internal.
- **Typed MIRX views hide the generic media container.** IMAGE, FONT, and FRAMES views expose semantic queries, validation, and decode operations without returning section directories.
- **Canonical MIRX coding namespace.** Coding records, validated tables, profile identifiers, codecs, and decode plans use `mirx::coding`; duplicate `mirx::media` paths are private.
- **Canonical MIRX unit namespace.** Unit selection and byte-range index values use `mirx::image`; duplicate `mirx::media` paths are private.
- **Canonical MIRX integrity policy.** The shared `DataIntegrity` authoring value uses `mirx::types`; the duplicate `mirx::media` path is private.
- **Private MIRX media plumbing.** Section directories, payload headers, integrity tables, and glyph-to-section binding remain behind typed IMAGE, FONT, and FRAMES views; shared payload validation failures use `mirx::types::PayloadError`.
- **Canonical MIRX VECTOR paths.** Scene values, paint primitives, codec errors, and access errors live under `mirx::scene`; duplicate crate-root exports have been removed.
- **Canonical MIRX FONT paths.** Font values, views, representation selection, and access errors live under `mirx::font`; duplicate crate-root exports have been removed.
- **Private MIRX payload plumbing.** Typed payload codecs are exposed through their domain modules; the internal `payload` assembly module is no longer public.
- **Canonical MIRX PALETTE paths.** Ordered palette values, borrowed color tables, iterators, and codec errors live under `mirx::palette`; duplicate crate-root and `payload` paths have been removed.
- **Canonical MIRX META paths.** Ordered metadata values, views, iterators, and codec errors live under `mirx::meta`; duplicate crate-root and `payload::meta` paths have been removed.
- **Canonical MIRX FRAMES paths.** Frame sequence, encoding, playback, and selection types live under `mirx::frames`; duplicate crate-root and `payload::frames` paths have been removed.
- **Canonical MIRX IMAGE paths.** `ColorFormat`, `ImageAsset`, `ImageAssetEncodeError`, `ImageEncodeError`, `ImagePayloadError`, and `ImageView` live under `mirx::image`; duplicate crate-root exports have been removed.
- **Checked typed authoring.** `Document::new_flat` and typed `Document::push_*` operations replace the panic-based `FlatImageInput`, `ImageChunkInput`, `encode_flat`, `encode_chunk_image`, `encode_chunk_generic`, and tuple-based `encode_chunks` surface.
- **Semantic MIRX reader metadata.** `Reader` exposes the validated layout while wire headers, version fields, file flags, byte lengths, magic bytes, and numeric chunk constants remain internal.
- **Chunk-bound MIRX projections.** `Document::get` returns the subject for IMAGE, FONT, VECTOR, META, PALETTE, and FRAMES access; document-level ID accessors have been removed, and VECTOR decoding is available directly from both chunk handle families.
- **Checked VECTOR generation.** `cargo xtask gen-mirx vector` routes encoded scenes through `Document` admission before writing the container.
- **One checked MIRX read path.** `Reader::open` is the container entry point; the weaker `MirxFile`, `parse`, `peek_header`, `parse_flat`, and `parse_chunk` facades and their temporary container views have been removed.
- **Glyph-ID FONT payloads.** FONT faces map Unicode scalars to `GlyphId`, optionally map sparse glyph IDs to raster ordinals, separate face-unit advances from representation-major raster offsets, and carry either compact advances or bounded shaping data. The codepoint-ordinal and representation-local metrics layout has been removed.
- **Validated shaping indexes.** FONT admission rejects malformed Unicode cmap tables and any scalar-to-glyph disagreement between `CMAP_INDEX` and the embedded shaping face.
- **Shared atlas maps.** `image::AtlasMap` provides checked native and wire rectangle views for `ATLAS_MAPS` sections without allocation or domain-specific metadata.
- **Direct FONT atlas binding.** Derived cells store no map bytes; atlas representations accept validated `image::AtlasMap` values and use the shared atlas parser and encoder.
- **Explicit FONT atlas ranges.** Representation records identify `ATLAS_MAPS` regions by record offset and count; canonical omission, full-map sharing, cardinality and unused-record checks are enforced during face admission.
- **Precise MIRX font scaling.** Face-unit advances and line metrics scale directly from stored Q24.8 values without quantizing the intermediate size ratio.
- **Semantic MIRX grouped IMAGE authoring.** `EncodedImageAsset::from_groups` accepts borrowed `UnitGroup` values, deduplicates coding profiles, chooses canonical compact selection and range tables, and emits aligned shared DATA without caller-authored wire records.
- **Encoded FONT raster storage.** FONT authoring and ownership consume encoded surface plans directly, preserving generated group tables, indexes, aligned DATA and integrity coverage without assuming one contiguous source slice; `GlyphSurfaceAsset::data` has been removed.
- **Semantic MIRX FRAMES authoring.** `FramesAsset::new` accepts borrowed `UnitGroup` values and per-frame group counts, sharing canonical coding, index and aligned DATA construction with IMAGE authoring.
- **Private MIRX group storage.** Group records, sparse-map encodings and stored range-index constructors are internal; typed readers expose validated semantic groups, selections and ranges. Group storage failures are reported through `EncodedGroupError`.
- **Private MIRX FONT record storage.** Record lengths, byte serializers and section-ordinal builders are internal; `FontAsset` and `GlyphSurfaceAsset` provide semantic authoring while typed views retain read-only record projections.
- **Private MIRX IMAGE record storage.** Surface, plane-memory and atlas record lengths and serializers are internal; semantic descriptors, builders and maps remain available to typed readers and asset writers.
- **Private MIRX FRAMES record storage.** Frame-map, timing, composition and keyframe writer sidecars, record lengths and byte emitters are internal; `FramesAsset` accepts semantic counts, durations, composition overrides and keyframe ordinals.
- **Semantic MIRX FRAMES errors.** Frame map, timing, composition and keyframe errors describe validation failures without hidden record-writer capacity variants.
- **Infallible fixed FONT records.** Internal FACE, CMAP and raster-metrics emitters return fixed byte arrays; their public validation errors no longer include writer-capacity variants.
- **Checked fixed FONT records.** Internal representation emitters return validated fixed byte arrays and glyph-surface emitters are infallible; public record errors no longer contain writer-capacity variants.
- **Infallible fixed IMAGE records.** Internal surface and plane-memory emitters return fixed byte arrays; their public decode errors no longer include writer-capacity variants.
- **Checked encoded-group records.** Internal group emitters return validated fixed byte arrays; semantic group errors no longer include writer-capacity variants.
- **Semantic coding-table errors.** Public coding-table errors describe stored data and size arithmetic without internal writer-capacity states.
- **Semantic MIRX unit-table errors.** Unit index and selection errors describe malformed values and size arithmetic without internal writer-capacity states.
- **Semantic MIRX integrity errors.** Integrity failures describe stored ranges, coverage and size arithmetic without test-fixture writer-capacity states.

### Added

- **Retained path identity.** Bounded generational `PathStore` slots keep static command slices borrowed, edit mutable paths transactionally, publish compact revisions and reject stale or immutable handles without duplicating path geometry.
- **Reactive paragraph binding.** `ui!` accepts Signal-backed `Text` paragraph styles so wrapping, alignment, overflow and shaping controls update the authoritative layout input.
- **Typography Lab.** A responsive Gallery surface renders Latin ligatures and kerning, CJK metrics, Arabic joining and marks, Thai mark placement, mixed-direction fallback, and the coverage-to-SDF size ladder from borrowed MIRX font assets. Signal-backed controls change ppem, width, wrapping, alignment and overflow through the shared paragraph layout. Live caret overlays and a magnified packed-sample view expose the positioned layout and selected raster path.
- **Borrowed MIRX OpenType layout.** MIRX typefaces apply GSUB single, multiple, ligature, and chaining-context substitutions plus GPOS pair, cursive, mark-to-base, mark-to-ligature, and mark-to-mark positioning directly from bounded shaping tables into caller-owned glyph storage. LangSys selection, GDEF mark filtering, Arabic joining, and Thai decomposition retain explicit capability errors for unsupported semantics.
- **MIRX text shaping source.** `text::mirx::MirxGlyphSource` exposes stable font and glyph identities, face metrics, cmap lookup, compact advances, shaping-table advances, and legacy pair kerning without copying FONT payload bytes. `typeface(ppem)` normalizes metrics, advances and positioning to Q24.8 pixels through the same checked scale path used by raster glyph placement.
- **Canonical empty FONT glyphs.** Atlas glyph maps use one all-zero record for a glyph with no raster samples and reject every other zero-width or zero-height rectangle.

### Removed

- **Duplicate Gallery scenarios.** Layout, Typography and Interaction Labs replace 21 single-capability demos; Slider/Switch, TabBar selection and static component coverage now live in retained component scenarios.
- **Raw MIRX fixed-point byte access.** `mirx::types::Fixed` keeps little-endian conversion inside MIRX; semantic integer, ratio and floating-point conversions remain public.
- **Internal font and text-layout helpers.** Applications configure `FontManager` and `TextLayoutLimits`; `App` owns default font resolution while layout caches, handles and measurements remain implementation state.

## [0.43.0] - 2026-09-07

### Fixed

- **Scoped version bumps.** `cargo xtask bump` updates workspace members and explicit auxiliary crates without traversing local experiments or vendored manifests.
- **Web gallery clock and default route.** The Web host installs the shared monotonic clock before demo setup, animated systems consume the framework delta-time resource, and an empty or unknown route opens Orbit Console.

### Added

- **GitHub Pages Web gallery.** A release Trunk build publishes the interactive gallery through the official Pages artifact flow with repository-aware asset paths, serialized deployments, and Orbit Console as the default homepage.
- **Orbit Console showcase.** A 1024 × 640 interactive gallery scene combines the declarative widget tree, SDF text, fixed-point paths, gradients, custom render views, animation, mode selection, focus cycling, intensity control, and pause/resume state. A headless PNG renderer captures the same tree in a deterministic state for README imagery.
- **Validated MIRX access capabilities.** RAW surfaces report direct borrowing and, for known linear storage, whole, row, and exact-region access; prepared encoded groups report scalar whole/region reconstruction only after every coding profile is admitted; tiled groups expose independent units; preflighted FRAMES playback reports whole-frame presentation and bounded random seeking. Progressive and direct-upload access remain explicitly unsupported.
- **Caller-owned MIRX font residency.** `MirxFontStorage` reconstructs encoded glyph surfaces once into an explicitly supplied persistent arena while reusing temporary group and codec workspace buffers. The resulting provider returns stable raster borrows with caller-selected base, plane, width, height, and stride constraints; RAW surfaces remain zero-copy.
- **Explicit MIRX decode memory contracts.** `DecodeRequest` separates reconstruction, compute, and direct-upload intent from CPU, memory-mapped Flash, coherent shared, non-coherent shared, and device-only placement. Image and frame playback plans report encoded-address alignment, output, reusable workspace and restore-snapshot alignment, and required cache synchronization while rejecting unsupported execution or inaccessible buffers before preflight. mirui texture and frame adapters retain the same contract; managed texture loading accepts only CPU-owned output and workspace.
- **Preflighted MIRX frame playback.** `FramesPlaybackPlan` validates every frame representation and reports exact reusable group, canvas, codec-workspace, and disposal-backup storage. mirui's `MirxFramesPlan` binds those caller-owned buffers once and presents each requested frame as a borrowed render texture while preserving bounded temporal state.
- **Deployable MIRX frame reports.** `cargo xtask gen-mirx frames` accepts input/output/workspace placement, output base, plane, width, height and stride constraints, workspace alignment, and finite or unbounded play count. Its report includes coding choices, loss policy, compression ratio, recovery and encoded-address bounds, cache actions, mirui compatibility, exact playback buffers, group slots, and physical plane layouts.
- **MIRX frame timeline lookup.** `FrameTimeline::locate` maps absolute ticks to frame, play ordinal, and in-frame offset across canonical variable durations. Finite timelines use an exclusive end boundary; unbounded timelines retain `u64` play ordinals. mirui sessions expose the same lookup through `present_at` without an allocated cumulative table.
- **Executable MIRX frame playback example.** `mirx_frames_snapshot` builds a compressed variable-duration sequence, binds fixed 64-byte-aligned playback storage, resolves presentation ticks, and writes a three-frame contact sheet from one reused canvas.
- **Bounded MIRX frame residuals.** `FrameDelta` stores lossless previous-unit residuals with compact run and repeating-pattern tokens. Frame sessions reconstruct packed, indexed, alpha and YUV units through caller-owned aligned canvas/workspace storage, with bounded recovery seeks, complete preflight and no hidden allocation.
- **Portable frame-residual execution.** Validated FrameDelta blocks dispatch through a public allocation-free kernel seam. A target-gated `wide::u8x16` implementation accelerates eligible literal, repeated, and patterned residuals on x86-64, AArch64, and wasm32 from one source path. Plan-time short-stream selection and scalar tails preserve compact execution and bit-exact modulo-256 reconstruction; unsupported targets do not include the vector dependency.
- **Bounded frame candidate selection.** `FrameSelector` chooses among omitted, keyframe, sparse and residual representations using complete wire bytes, recovery distance, loss policy, decode work and workspace limits. Deterministic ties improve recovery and runtime cost, while explicit admission reasons support generator reports without allocation.
- **Sectioned FRAMES authoring.** `FramesEncoder` measures whole-frame and sparse-tile RAW, RLE, native-pixel, LZ4, frequency and previous-frame residual storage, chooses compact cell and byte-range indexes, writes aligned shared DATA and coding records, binds indexed color tables, stores per-frame duration overrides, indexes independent recovery frames, and returns deterministic per-frame decisions. Tight packed, indexed and YUV input sizes reuse derived plane strides.
- **Checked FRAMES containers and generation.** `FramesView`, `FramesAsset`, and `FramesError` expose the sectioned format without a parallel atlas container API. `Reader`, `Document`, and mutable chunk handles share that contract. Document output places declared input-aligned DATA at valid file addresses, while `cargo xtask gen-mirx frames` converts ordered source images, reports selected representations, and reopens the completed container before writing it.
- **Frequency-coded frame candidates.** Reversible and explicitly admitted quantized frequency profiles participate in whole-frame selection across packed color and YUV planes. Quantized frames are reconstructed into authoring history before later omission or residual decisions, keeping encoder and decoder predictors identical.

- **MIRX frequency image coding.** Reversible and quantized 8×8 integer transform profiles use canonical coefficient streams, reversible RGB decorrelation, deterministic quality steps and exact alpha/index reconstruction. Container preflight charges coefficient work, while unit, whole-image and renderer paths retain caller-owned aligned output and bounded reusable workspace.

- **Lossless MIRX texture loading.** `Texture::plan_mirx` preflights RAW, native pixel, RLE and LZ4 IMAGE storage into exact caller-owned group, output and workspace requirements. `Texture::from_mirx_with`, `MirxLoader` and `ResourceManager::add_mirx_bytes_with` retain RAW zero-copy access, cache decoded output, and apply explicit width, stride, plane and base-address alignment constraints.

- **MIRX image generation.** `cargo xtask gen-mirx image` converts common image inputs through ICU with explicit sample format, RAW/native-pixel/RLE/LZ4/frequency coding, quantized quality and RAW row alignment. Generated bytes are reopened and profile-preflighted through `mirx::Reader`; deployment reports use a shared decode-memory contract for physical output geometry, buffer placement, cache actions, workspace alignment, and stored versus actual input address alignment.

- **Complete FONT face authoring and access.** `FontView` binds shared Unicode ordinals, representation-specific metrics and maps, and referenced RAW or encoded scalar surfaces. `FontAsset` provides validation-first borrowed encoding, while owned `Font` preserves coding and integrity structures for transactional document edits.

- **MIRX font rendering.** `MirxFontProvider` opens one complete FONT face and selects metrics and glyph storage through the same representation. The software renderer consumes signed 24.8 advances and bearings, explicit atlas regions, physical row strides, empty glyph cells, and logical-size selection independent of viewport scale.

- **Shared raster preflight budgets.** Group, unit and work counters accumulate across encoded surfaces, with separately scheduled DATA integrity. `PayloadLimits` exposes `max_raster_groups`, `max_raster_units` and `max_raster_work`; defaults and option footprints are unchanged.

- **Joined FONT metadata tables.** Shared Unicode ordinals bind exact representation-specific metrics and complete atlas maps. Size selection returns matching geometry and measurements, with checked map sharing, omitted fixed-cell maps and constant-time borrowed lookup after admission.

- **Encoded glyph region plans.** Referenced scalar glyph storage reuses image coding, coverage and exact-region reconstruction with caller-owned buffers. Per-glyph plans preserve packed sample origins, indexed integrity and independent output alignment without retaining glyph-map metadata or allocating decoded storage.

- **Shared encoded-section validation.** Coding and group bodies reuse one binding path independent of resource directory selection. Whole-surface preflight and reconstruction account for every DATA body they verify; local requests retain partition-scoped integrity and exact checksum budgets.

- **Borrowed FONT representation tables.** Direct scalar-surface binding derives depth and decoded cost from shared records, with explicit representation-count bounds before parsing. Native and wire tables share identity validation and size ranking, returning inline records and selection results without allocation.

- **Typed RAW glyph binding.** `FontView::glyphs` binds matching cell or atlas maps to validated sample storage without allocation or an implicit repeated DATA scan.

- **Shared glyph surface records.** Fixed 24-byte records retain cell/atlas geometry and direct media-section references without repeating byte ranges. Checked storage states exclude conflicting RAW/encoded fields, and directory binding validates reference kinds and flags without allocation.

- **Compact FONT representation records.** Fixed 20-byte records retain class-dependent size semantics and shared surface/map ranges. Surface-derived sample depth and tight decoded cost are not duplicated; native binding rejects stale hints and typed parsing enforces canonical Coverage defaults.

- **Joined glyph lookup.** Shared Unicode, metric and RAW sample tables require equal cardinality before access. Character and ordinal lookup return paired measurements and raster samples without allocation or metadata-lifetime coupling, preserving missing characters and empty glyph regions.

- **Borrowed RAW glyph storage.** GlyphMajor cells share checked stride, allocation and alignment rules; Atlas2D glyphs retain exact sub-byte regions. Constant-time lookup and caller-owned cropped transfer reuse image layouts without sample allocation or map-lifetime coupling.

- **Selected-region IMAGE decoding.** Exact cropped requests reuse scalar plans and caller-owned aligned output. Complete intersecting units share bounded staging, while checksum partition coalescing reports actual verification bytes separately from selected coded bytes. All input and buffer checks precede final writes.

- **Typed DATA verification costs.** Encoded unit and region operations report exact checksum work; indexed coverage selects intersecting partitions, whole-DATA coverage charges every DATA body, and empty requests perform no checksum work.

- **Bounded IMAGE spatial queries.** Borrowed region iterators select complete units with sparse rank jumps, explicit traversal bounds and preserved planar coordinates. Narrow and sparse requests avoid expanded unit tables and scans across unrelated cells or empty rows.

- **Exact IMAGE region output.** Checked cropped plans preserve sample metadata and reject split chroma boundaries. RAW transfer and decoded-unit intersections share precise sub-byte placement, caller-owned aligned storage and validation-before-write semantics.

- **Prepared whole-image scalar decoding.** Complete syntax and DATA preflight produce explicit output and reusable unit-workspace requirements. RAW/PIXEL/RLE/LZ4 groups reconstruct all planes with checked addresses, deterministic padding and no hidden allocation; work budgets include validation and execution.

- **Decoded IMAGE unit placement.** Caller-owned unit buffers copy selected samples back to checked whole-surface layouts with original plane coordinates. Sub-byte neighbours, absent planes and physical padding remain unchanged, with no allocation or color conversion.

- **Compact FONT glyph maps.** Fixed GlyphMajor cells derive regions without stored map entries; Atlas2D maps borrow native or little-endian rectangles. Checked bounds, empty/shared regions, exact caller-buffer emission and constant-time ordinal access require no allocation.

- **Borrowed FONT metric tables.** Representation-specific signed 24.8 line and glyph records retain fractional and large bearings, explicit line spacing and shared glyph ordinals. Checked record writes, unaligned table reads and constant-time indexed access allocate nothing.

- **Indexed IMAGE integrity authoring.** Caller-defined DATA partitions produce checked range/CRC records with canonical offsets, bounded preflight and allocation-free emission. Local unit verification excludes disjoint ranges, while complete Reader/Document validation checks every partition.

- **RAW units in grouped images.** Exact selected-plane samples share the bounded scalar preflight and caller-owned strided output path with compressed units. Mixed RAW/PIXEL/RLE/LZ4 groups retain independent alignment and coding choices without decoded staging allocations.

- **Grouped encoded IMAGE authoring.** Borrowed coding, group and index tables support planar and tiled storage with shared profiles, sparse selections and aligned variable ranges. Canonical emission and typed document admission share reader validation without temporary payloads or expanded unit tables.

- **Typed encoded IMAGE insertion and replacement.** Canonical assets pass shared scalar syntax and resource checks before allocation. Exact replacements keep storage without allocation, misaligned source payloads are repaired, and output-span budgets bound padding before encoding.

- **Encoded IMAGE document access and relocation.** Borrowed image references preserve storage semantics, checked descriptor inference enforces payload limits, and file planning retains declared group input alignment. Encoded primary hints keep logical geometry without inventing a decoded stride.

- **Reader access to encoded IMAGE payloads.** Typed chunk reads distinguish RAW samples from encoded metadata. Critical opening and explicit validation enforce coding syntax, integrity, resource limits and file-relative input alignment without decoding allocation.

- **Bounded encoded IMAGE preflight.** Static coverage, scalar profile admission, exact unit syntax and complete DATA integrity are checked without decoded output or group-table allocation. Explicit group/unit/work bounds and per-unit decoded limits preserve streaming-sized memory requirements and report failing unit locations.

- **Constant-space encoded group validation.** Shared canonical checks cover static geometry, DATA/index consumption and file alignment without a stored group table. Conservative parsing charges and geometric budgets bound repeated resolution; cached caller workspace remains available for repeated access.

- **Explicit IMAGE storage references.** One metadata parse selects verified RAW surfaces or encoded metadata without allocation or parser fallback. Common surface and palette access retains distinct integrity, alignment and decode contracts.

- **Single-stream IMAGE authoring.** Borrowed encoded bytes and coding records support exact sizing, checked caller-buffer writes and canonical comparison. Default groups and indexes are omitted; palettes and input alignment remain explicit, with shared RAW/encoded directory and checksum emission.

- **Exact aligned unit indexes.** Fixed and checkpointed u16/u32 length forms separate coded bytes from inter-unit padding. Shared group alignment determines starts without per-unit offset/size pairs; bounded lookup, bidirectional iteration and checked encoding remain allocation-free.

- **Strided LZ4 plane decoding.** Logical history spans selected packed, indexed, alpha and YUV planes without reading physical padding. Bounded row cursors decode into aligned caller memory, preserve source regions and defer packed-tail normalization until all history reads finish.

- **Caller-workspace LZ4 encoding.** Explicit fixed hash tables support exact sizing and checked block encoding without allocation or automatic growth. Shared counting/emission preserves output on errors and produces deterministic bytes for each input and table size.

- **Checked LZ4 block decoding.** Independent blocks use exact-length preflight, validated backward references and caller output as history. Block-end constraints, capacity checks and shared parser replay preserve output on errors without allocation.

- **RLE plane decoding.** A shared sequential-output cursor maps decoded bytes into selected packed, indexed, alpha, and YUV plane rows. Element boundaries may cross rows and planes; output alignment and canonical padding require no staging allocation.

- **Bounded element RLE.** Byte and 2/3/4-byte element streams support exact-size literal/run selection, checked caller-buffer encoding, and immutable decode preflight. Default parameters are omitted, and failures preserve output without hidden allocation.

- **Strided pixel unit decoding.** Profile preflight and checked unit geometry drive direct decoding into caller-aligned plane rows. Padding is initialized deterministically, errors preserve output, and borrowed decoded units retain source regions without retaining encoded storage.

- **Lossless pixel sample coding.** Independent RGB888/RGBA8888 streams support color-cache references, channel deltas, and runs. Exact sizing, checked encoding, and validated decode plans use caller-owned output without allocation; errors preserve destination bytes.

- **Decoded-unit memory plans.** Shared surface/unit planning derives selected-plane allocations, byte strides, offsets, and buffer alignment without heap allocation. Unit planes retain source origins and original plane indices, including odd chroma edges and sub-byte regions.

- **Encoded IMAGE inspection.** Borrowed metadata reading and caller-workspace group preparation validate single-stream defaults, static coverage, canonical DATA/index placement, palettes, and file alignment. Prepared groups expose unit-local integrity checks without decoding or hidden allocation.

- **Bounded image coverage.** Exact per-plane coverage and overlap checks support sparse groups with different tile sizes and joint/planar coordinates. Explicit operation budgets bound validation work without allocating a coverage bitmap; selected-cell range queries avoid prefix scans.

- **Shared group records.** Checked 36-byte records resolve coding, plane geometry, sparse selection, and compact byte indexes into borrowed image units. Index lengths and fixed unit sizes are derived; metadata read/write and resolution use caller-owned storage without allocation.

- **Borrowed image units.** `image::UnitGroup` combines shared coding, regular geometry, sparse selection, and encoded ranges into `DecodeUnitRef` values without allocation. Joint and independent plane groups retain exact chroma boundaries, reference rules, and separate offset/address alignment checks.

- **Sparse unit selection.** Borrowed full, sorted-list, and checkpointed-bitmap maps connect stored-unit ordinals with grid cells. Bidirectional lookup and iterator skips avoid scanning earlier cells; caller-buffer encoding validates order, bounds, and bitmap padding without allocation.

- **Indexed DATA integrity.** Media payloads can replace the whole-DATA checksum with disjoint range checksums. `validate_data_range` verifies only intersecting indexed coverage and reports actual checksum bytes; metadata opening validates the complete coverage map without scanning DATA. RAW access accepts either integrity form.

- **Shared image tile geometry.** `SurfaceDescriptor::tile_grid`, `image::Region`, and `TileGrid` derive regular regions without per-tile metadata. Joint YUV grids partition chroma samples without overlapping interior boundaries, and edge tiles retain odd logical dimensions. Lookup and bidirectional iterator skips are allocation-free and constant-time.

- **Compact unit-range indexes.** `image::UnitIndex` exposes fixed, offset-table, and checkpointed-length byte ranges without allocation. `UnitIndexEncoding` provides checked caller-buffer encoding; sequential iteration and bounded random lookup share the validated range contract.

- **Semantic unit maps.** `UnitIndex::ranges` borrows validated DATA-relative Rust ranges, and `UnitSelection::cells` borrows ordered grid-cell ordinals. Typed group construction no longer requires callers to materialize little-endian index bodies first.

- **Borrowed coding tables.** `coding::CodingRecord` and `CodingTable` provide profile identity, revision, parameter slices, and constant-time ordinal lookup without allocation.

- **Borrowed RAW plane rows.** `SurfacePlane::row` and `rows` expose logical sample rows without stride padding, allocation-only rows, or hidden copies. Indexed and planar layouts share exact-size, double-ended iteration with constant-time skips; unknown physical storage flags are rejected.

- **Shared FONT codepoint tables.** `FontCodepoints` validates sorted little-endian Unicode scalar records and exposes glyph-ordinal lookup and exact-size, double-ended iteration without allocation or aligned typed slices.

- **Caller-owned RAW surface transfer.** `SurfaceView::copy_into` copies logical samples into a checked `SurfaceMemoryPlan` without allocation or color conversion. Destination padding and unused sub-byte row bits are initialized deterministically; output failures are atomic, and indexed color tables retain their source storage.

- **Sectioned IMAGE container integration.** `Reader` and `Document` expose borrowed `SurfaceView` values for packed, indexed, and planar YUV images. `ImageSource` unifies typed append and replacement. Canonical encoding, no-op comparisons, primary layout hints, and DATA placement share the surface contract. Lossless FLAT conversion retains original plane storage and rejects unrepresentable color, layout, or alignment requirements.

- **Borrowed decoded surface access.** `SurfaceView` exposes the same plane geometry, stride, storage extent, and color-table access for sectioned RAW images, caller-owned planes, and packed FLAT or atlas images. Plane descriptors are stored inline; pixel and palette bytes retain their original storage. Canonical RAW encoding and exact payload comparison share one allocation-free emitter and omit derived default plane records.
- **Sectioned IMAGE surface, memory, and RAW access.** Open `SampleLayout` values cover packed, indexed, alpha, luma, planar YUV, and interleaved YUV surfaces. `SurfaceDescriptor` and `PlaneMemoryLayout` separate logical geometry from allocation extent, stride, DATA offset, byte length, and address alignment. `SurfaceDescriptor::memory_plan` applies per-plane dimension, stride, offset, and alignment constraints; `BufferRequirements` validates the actual caller-buffer address before decoding. `RawImageView` validates the complete section set and borrows canonical or explicitly padded planes without allocation. `RawImageAsset` provides exact sizing, validation-first caller-buffer encoding, deterministic padding, and an allocating convenience method. Tight RAW layouts omit physical plane records, indexed color tables remain separate from sample planes, and YUV color descriptions require explicit matrix, range, and chroma siting.
- **Sectioned MIRX payload foundation.** Typed IMAGE, FONT, and FRAMES views validate and borrow common media headers, ordered section directories, CRC boundaries, and open coding identifiers. File-relative DATA alignment and actual runtime addresses are checked independently without allocation.
- **Validated MIRX font representation selection.** `FontRepresentation` models fixed-size coverage, ranged signed-distance, and application-defined glyph samples. `FontRepresentations::select` applies deterministic size matching, explicit kind preferences, and opt-in nearest fallback without allocation or file-order dependence. Selection retains one inline metadata value without borrowing the source table.
- **MIRX `Reader` and `Document` APIs.** `Reader` provides strict, zero-allocation FLAT/CHUNK inspection, lazy chunk iteration, primary resolution, compliance findings, and bounded known-payload validation. `Document` provides source-backed copy-on-write editing with stable session-local chunk identities, ordered insert/remove/reorder operations, primary selection, raw capability policies, deterministic encoding, and byte-identical no-op finish.
- **`DocumentChunkMut` for existing chunk edits.** `Document::get_mut` returns an exclusive handle for descriptor, raw payload, typed replacement, and transactional callback edits while keeping collection changes on `Document`.
- **Typed MIRX payload operations.** IMAGE, FONT, VECTOR, META, PALETTE, and FRAMES provide checked construction, append, and replacement. FONT, VECTOR, META, PALETTE, and FRAMES also provide transactional callback editing. Borrowed IMAGE, META, PALETTE, and FRAMES views keep runtime inspection allocation-free.
- **Guarded `cargo xtask mirx` commands.** `inspect`, `validate`, `extract`, `insert`, `replace`, `remove`, `move`, `set-primary`, and `clear-primary` cover host-side container inspection and raw editing. Optional type and CRC guards protect index-based scripts; file replacement uses a flushed sibling temporary and atomic rename.

### Changed

- **Fixed-point raw storage is private.** `Fixed` and `Fixed64` use semantic constructors, comparisons, and sign predicates. MIRX wire codecs use explicit little-endian byte conversion, and cross-crate conversion preserves every fixed-point bit without exposing raw integer construction to applications. CHA rejects raw fixed APIs and tuple-field access outside an exact internal storage allowlist.
- **MIRX alignment values are validated at construction.** `ByteAlignment` replaces unvalidated address-alignment integers across IMAGE, FONT, FRAMES, decode requests, memory plans, media records, and mirui adapters. Zero and non-power-of-two values cannot enter later planning or encoding stages.
- **FRAMES playback binds named storage.** `FramesPlaybackPlan::bind(PlaybackStorage { .. })` validates group slots, canvas, codec workspace, and disposal backup before creating a session. `FramesView` exposes `group_workspace_len`; direct session shortcuts are removed, and low-level frame selection records remain under `payload::frames` instead of the crate root.
- **IMAGE unit-index naming is explicit.** `EncodedImageAsset::with_unit_index` and `unit_index` distinguish compact per-unit ranges from unrelated collection indexes.

- **FONT payloads use the sectioned media layout.** Multiple coverage and signed-distance representations share one face instead of separate representation chunks. Glyph sample storage uses the IMAGE stride, alignment, integrity, and coding contracts; runtime-specific grayscale and SDF payload readers are removed.

- **Compact media headers and separate integrity coverage.** The 8-byte media header stores identity, section count, and metadata CRC. Metadata inspection skips DATA bodies; explicit DATA validation and RAW access verify the data checksum. Plane records own alignment requirements, and decoded buffer bounds are derived from geometry rather than duplicated in the header.

- **Compact media section directory.** Each entry stores kind, flags, offset, and size in 12 bytes. `MediaSectionDescriptor::size` exposes the stored byte count; typed schemas and surface geometry validate interpreted lengths without a duplicated decoded-size field.
- **Primary display hints use 16-bit sample layouts.** `PrimaryHints` accepts and exposes `SampleLayout`; the CHUNK header stores the complete identifier without increasing its 44-byte size. `SampleLayout::NONE` denotes a primary without a fixed pixel layout. The MIRX command-line inspector and explicit hint parser retain YUV and custom layout identifiers.
- **`ColorFormat` exposes canonical pixel-layout helpers.** `bits_per_pixel()` defines main-plane pixel depth, and `minimum_stride(width)` derives the smallest valid byte stride from it for byte-aligned and packed formats.
- **MIRX authoring APIs use compact Rust naming and fluent configuration.** Empty CHUNK documents use `Document::new` or `Default`; raw inputs and policies use `new(...).with_*`; typed append defaults to empty flags with explicit `push_*_with_flags` variants; allocating FONT and VECTOR access uses `decode_font` and `decode_vector`; ordered payload collections use `push`, `replace`, and `remove` vocabulary.

### Fixed

- Zero-width RAW surface transfer skips empty rows regardless of logical height.

## [0.42.0] - 2026-07-12

### Added — breaking

- **`Paint` enum replaces `Color` in `FillPath` / `StrokePath`.** Both `SceneOp` and `DrawCommand` now carry `paint: Paint` instead of `color: Color`. `Paint::Color` wraps the old solid colour; `Paint::LinearGradient` and `Paint::RadialGradient` carry full gradient definitions (start/end/center/focal/radius, stops, spread mode, gradient units, transform). mirx gains `Paint`, `LinearGradient`, `RadialGradient`, `GradientStop`, `SpreadMode` (Pad/Reflect/Repeat), `GradientUnits` (UserSpaceOnUse/ObjectBoundingBox) wire types with codec encode/decode. `Canvas::fill_path` / `stroke_path` signatures take `&Paint`. **Wire-breaking**: old mirui readers reject v0.42 VECTOR chunks containing gradient-bearing ops via `UnknownTag`; v0.41 chunks with solid-colour ops decode unchanged.
- **`FillRule::NonZero` support.** `Canvas::fill_path` and `DrawCommand::FillPath` carry a `fill_rule: FillRule` parameter (EvenOdd / NonZero). The scanline rasterizer tracks winding direction per subpath. Previously only EvenOdd was implemented; NonZero was silently coerced to EvenOdd.
- **`PushClip` / `PopClip` scene ops.** Path-based clipping: push a clip mask (arbitrary Path + FillRule + Transform), draw subsequent ops clipped to that mask, then pop. `SwRenderer` rasterises the clip path into a full-screen alpha mask (`clip_stack: Vec<ClipMask>`) and `fill_rect` / `stroke_rect` / `blit` / `draw_label` / `fill_path` / `stroke_path` all multiply per-pixel alpha by the mask. `GroupBegin.clip` accepts a `ResourceRef::Inline(Path)` for group clips; `PushClip` / `PopClip` are the standalone form. `ResourceRef::Inline` is a new variant carrying an owned `Path` for inline clip paths without a token lookup.
- **Gradient sampler in the software rasterizer.** `fill_path_transformed` and `stroke_path_transformed` sample `LinearGradient` / `RadialGradient` per pixel. `ObjectBoundingBox` units map normalised [0,1] coords onto the path's bbox; `UserSpaceOnUse` uses physical pixel coords. `SpreadMode` (Pad/Reflect/Repeat) applies to the gradient parameter `t` before stop interpolation. `sample_stops` does linear RGBA interpolation between adjacent stops.
- **Stroke cap / join / miter_limit / dash_array.** `Canvas::stroke_path` takes `line_cap` (Butt/Round/Square), `line_join` (Miter/Round/Bevel), `miter_limit`, and `dash: &[Fixed]`. `offset_polygon_into` expands its signature; `compute_join_points` handles round joins via arc tessellation, `append_open_ribbon` handles round/square caps. `apply_dash_pattern` splits subpaths into dashed segments before stroking.
- **`Border` / `Line` / `Arc` under rotate transform.** `SwRenderer::draw_transformed` now has arms for these three variants (previously only `Fill` / `FillPath` / `StrokePath` / `Blit` were handled under non-axis-aligned transforms). Border delegates to `stroke_path_transformed` on a rounded-rect path; Line and Arc build their paths and stroke.
- **`Color::scale_alpha` helper.** Premultiplies a `Color`'s alpha by a coverage factor — used by gradient sampling and clip mask blending.
- **`ApplyBlur` draw command.** `DrawCommand::ApplyBlur { alpha, region }` triggers an IIR exponential blur over the target. `replay` emits it at `GroupEnd` when the group has `filter: Some("blur:R:R")`. The blur is bounded to `region` (the union bbox of the group's direct children); only that area is affected.
- **`scene!` macro: gradient paint, `stroke_path`, `push_clip` / `pop_clip`, `filter` / `disjoint` group options, `fill_rule` keyword.** `fill_path` and the new `stroke_path` statement accept a paint expression — either 4 bytes (solid) or a braced gradient body `{ linear sx sy ex ey stops [off r g b a ...] spread pad units object_bbox }` / `{ radial cx cy r fx fy fr stops [...] ... }`. `fill_path` takes an optional `fill_rule evenodd|nonzero`. `stroke_path` takes `cap butt|round|square`, `join miter|round|bevel`, `miter <n>`, `dash [a b ...]`. `group` options extended with `filter "blur:4:4"` and `disjoint`.
- **`render_showcase` demo.** A single `const SCENE: &[SceneOp] = scene! { ... }` exercising gradient fill + dash stroke, radial gradient, circular clip, blur filter group, EvenOdd vs NonZero stars, three stroke cap/join variants, and six rotated rects.

### Changed — breaking

- **`LinearGradient.stops` / `RadialGradient.stops`: `Vec<GradientStop>` → `Cow<'static, [GradientStop]>`.** Allows `scene!` to emit `Cow::Borrowed(&[...])` so gradient-bearing scenes can still be `const`. Runtime builders use `Cow::Owned(vec![...])`. Codec read wraps in `Cow::Owned`; write uses `.iter()`.
- **`StrokePath.dash`: `Vec<Fixed>` → `Cow<'static, [Fixed]>`.** Same rationale as stops.
- **`DrawCommand::ApplyBlur` gains `region: Rect` field.** Callers must pass the blur region; `replay` computes it from the group's child bbox. `SwRenderer` converts to physical coords and passes to `iir_blur_inplace`; `WebCanvasRenderer` creates a region-sized offscreen, `drawImage` with source rect, blurs, clears only the region, draws back.
- **`iir_blur_inplace` signature: `(&mut Texture, Fixed)` → `(&mut Texture, Fixed, Rect)`.** The region is intersected with the screen; row/column passes only scan inside it. Existing callers (`background_blur` / `drop_shadow` widgets) pass a full-buffer region.

### Changed

- **`SwRenderer` honors `clip_stack` in all dispatch paths.** Previously only `fill_path_transformed` / `stroke_path_transformed` read the clip mask; `fill_rect_inner`, `stroke_rect_inner`, `blit_dda` / `blit_composite_dda`, `draw_label_inner` (mono / SDF / gray glyphs) now multiply per-pixel alpha by the mask value. `draw_line` / `draw_arc` go through `stroke_path` (Canvas default impl) which already honored the mask.
- **`WebCanvasRenderer` implements `PushClip` / `PopClip` / `ApplyBlur`.** Previously these were no-ops. `PushClip` does `ctx.save()` + `set_transform(dpr×tf)` + `build_path` + `ctx.clip(fill_rule)`; the clip stays on the canvas state stack across subsequent commands. `PopClip` does `ctx.restore()`. `ApplyBlur` creates an offscreen canvas, `set_filter("blur(r)")`, `drawImage` the main canvas onto it (browser-native blur), then clears + draws back. `PushClip` / `PopClip` / `ApplyBlur` early-return before `draw`'s `save` / `restore` wrapper so the clip state persists.
- **`WebCanvasRenderer` honors `GradientUnits::ObjectBoundingBox`.** `set_paint_style` / `set_stroke_style` take an `Option<Rect>` bbox; `map_point` / `map_scalar_grad` map normalised [0,1] coords onto the path bbox before calling `create_linear_gradient` / `create_radial_gradient`. `fill_path` / `stroke_path` compute `path.bbox()` and pass it down.
- **Label under rotate silently skips.** `SwRenderer::draw_transformed` for `DrawCommand::Label` returns early instead of `unimplemented!()` panicking. `no_std`-compatible; rotated glyph rasterization is not implemented.

### Migration

- **`FillPath` / `StrokePath` callers** — replace `color: Color` with `paint: Paint::Color(color.into())` for solid fills. For gradients, construct `Paint::LinearGradient(LinearGradient { ... })` / `Paint::RadialGradient(RadialGradient { ... })`.
- **`Canvas::fill_path` / `stroke_path` trait method signatures** — implementors must take `&Paint` instead of `&Color`, and `fill_path` adds a `fill_rule: FillRule` parameter.
- **`LinearGradient.stops` / `RadialGradient.stops` / `StrokePath.dash`** — `Vec` → `Cow<'static, [...]>`. `vec![...].into()` or `Cow::Owned(vec![...])` for runtime; `Cow::Borrowed(&[...])` for const.
- **`DrawCommand::ApplyBlur`** — add `region: Rect` field. Use the group's child bbox or a full-screen rect for whole-canvas blur.
- **`iir_blur_inplace`** — add `region: Rect` argument. Pass `Rect::new(0, 0, w, h)` for whole-buffer blur.
- **v0.41 mirx VECTOR chunks** decode unchanged on v0.42 (solid-colour FillPath / StrokePath map to `Paint::Color`). The reverse is not true: v0.42 chunks containing gradient ops or PushClip/PopClip fail to decode on v0.41.

## [0.41.0] - 2026-07-09

### Added — breaking

- **`StrokePath` variant on `SceneOp` and `DrawCommand`.** Strokes an arbitrary path with a `width` + `LineCap` (Butt / Round / Square) + `LineJoin` (Miter / Round / Bevel) + `miter_limit`. `mirx` gains a wire type (`TAG_STROKE_PATH = 0x0A`) with full codec encode/decode; `LineCap` / `LineJoin` become wire enums re-exported from `mirx`. mirui mirrors the variant in `SceneOp`, `DrawCommand`, the `From` impls in `mirx_convert`, `replay::replay_scene` (dispatches through `DrawCommand::StrokePath` to `SwRenderer::stroke_path_inner` / `stroke_path_transformed`), `scene::bbox::op_bbox` (expands path bbox by `width/2`), and `scene::record::record_command` (maps back to `SceneOp::StrokePath` for live recording). `compose_backend!` macro gets a `StrokePath` arm routing to `Canvas::stroke_path`. **Wire-breaking**: old mirui readers reject v0.41 VECTOR chunks containing StrokePath ops via `UnknownTag`; new mirui reads v0.40 chunks unchanged.
- **`LineCap` + `LineJoin` wire types** at `mirx::{LineCap, LineJoin}`, re-exported through `mirui::render::command`.

### Changed

- **`SwRenderer::draw_transformed` covers `StrokePath` under non-axis-aligned transforms.** Previously fell through to `_ => unimplemented!()`; now delegates to `stroke_path_transformed` (existing offset-polygon stroker). Note: the current raster only implements butt cap + miter/bevel join — `LineCap::Round` / `Square` and `LineJoin::Round` are accepted on the wire but degrade to butt/miter visually until the raster is extended.
- **`cargo xtask gen-mirx font` and `bundle` are now shims over the `icu` tool.** The 760-line SDF/gray rasterizer and 68-line font bundler previously lived in `xtask/src/gen_mirx/`; they now live in `icu_lib::endecoder::mirui::font_bake` and are driven through `icu bake-font` / `icu merge-fonts`. The xtask entrypoint keeps its old CLI shape (`--ttf X --charset Y --size N --out foo.mirx`) and translates to the icu command, prints it (`→ icu bake-font …`), runs it, then renames the auto-named output back to the caller-specified `--out` path. `icu` must be on `PATH`; missing binary prints an install hint (`cargo install icu_tool`). Old build scripts keep working; new workflows should call `icu` directly.
- **`ttf-parser` dropped from `xtask/Cargo.toml`.** The workspace no longer pulls it as a build-time dep; the TTF parser now lives in `icu_lib` and `icu_tool`.
- **`run_cmd` in `xtask/src/main.rs` is `pub(crate)`.** Lets `gen_mirx/font` and `gen_mirx/bundle` shims share the same `→ cmd args` echo + spawn pattern as the rest of xtask.

### Migration

- **StrokePath is additive on the read path** — v0.40 mirx VECTOR chunks decode unchanged on v0.41. The reverse is not true: v0.41 chunks containing StrokePath ops fail to decode on v0.40 with `UnknownTag(0x0A)`.
- **Canvas trait method signatures are unchanged** — `fill_path` / `stroke_path` still take `&Color`. StrokePath carries its paint as `Color` on `DrawCommand::StrokePath`; a richer `Paint` enum (gradient/pattern) lands in a later minor.
- **`cargo xtask gen-mirx font/bundle` callers** need `icu` on `PATH`. CI scripts that bake fixtures should `cargo install icu_tool` once before invoking.

## [0.40.0] - 2026-07-06

### Added

- **`DropShadow` widget** at `mirui::ui::widgets::DropShadow`. Samples another entity's alpha via `texture_of(source)`, blurs it, tints with a `ThemedColor`, blits at a configurable `(dx, dy)` offset with `SourceOver` composite. Builder covers `with_blur_radius` / `with_offset` / `with_color` / `with_opacity`. Auto-attach installs `OffscreenRender` + `OffscreenAlphaMode::clear_transparent` on the source and `WidgetTextureRef` on the effect entity, so callers pass an `Entity` and the plumbing is handled.
- **`DropGlow` widget** — same pipeline as `DropShadow` but with `Screen` composite and no offset, radiating a halo around the source. Same builder shape minus offset.
- **`BackgroundBlur.spread` field + `with_spread(px)` builder.** Grows the sample rect symmetrically beyond `radius` so a translucent widget bleeds its blur into surrounding pixels — matches the CSS `filter: drop-shadow(spread)` inflation semantics, gives frosted-glass panes a softer edge.
- **`Rect::inflate(amount)` helper** at `mirui::types::Rect`. Returns a rect grown by `amount` on every side (x/y shift by `-amount`, w/h grow by `2 * amount`). Used by every effect widget that needs padding around a sample region for blur edge-bleed.
- **`web_canvas` `Blit.radius` rounded-rect clip.** Was `unimplemented!()` panic before; now builds a `Path2D` from four arcs, `ctx.clip()`, draws, and restores. Any rounded blit on the wasm backend now renders instead of aborting the frame.

### Changed

- **`animate!` macro returns `ecs::System` directly.** Previously `X::system()` handed back a raw `fn(&mut World)`, forcing every call site to wrap it in `ecs::System::new("name", ecs::run_order::ANIMATION, X::system())`. The macro now embeds `stringify!(X)` as the system name and `run_order::ANIMATION` as the slot, so `app.add_system(X::system())` works identically to `#[system]`-generated systems.
- **Gallery: five demos drop the `System::new` wrapper.** `animation`, `icon`, `sdf_zoom`, `spatial_anim`, `effect_glass` all stop importing `crate::ecs` just to reach `System::new`.

### Fixed

- **`BackgroundBlur` double-translate on sample-then-blit.** `sample_target_region` returns a texture whose coordinates already have `ctx.transform` baked in (screen space), but the subsequent `Blit` passed `ctx.transform` back through, and `SwRenderer::dispatch_blit` applies `offset_point(pos, tx, ty)` on top — every translate accumulated. Barely noticeable on desktop, catastrophic on wasm where `dpr` amplifies the delta. `BackgroundBlur` now blits with `Transform::IDENTITY` + `quad: None` since the sample already sits at its final screen position.
- **`BackgroundBlur` edge bleed.** IIR Gaussian blur reads transparent-black past the sample buffer's edges, biting a dark halo into the widget's corners. The sample rect is now inflated by `(radius + spread)` so the halo stays inside padding and only the widget interior gets composited back.
- **`web_canvas` transient-texture stale-cache.** `sample_target_region` allocates a fresh `Vec` per frame; when it drops, the allocator hands the same heap slot back, so `TextureKey` — which hashes `(ptr, len, w, h, format)` — collides across frames and the pool returns the previous frame's already-uploaded `OffscreenCanvas`. The sampled bytes get silently discarded and blur freezes on frame-one pixels. Fix: sampled textures are now marked `.with_transient(true)` and the blit path skips `TexturePool` for them, uploading a one-shot `OffscreenCanvas` per frame. Same bug shape wgpu caught earlier on commit `1a8f20c4`.

### Notes

- **Breaking:** any code that manually wrapped `animate!`-derived systems in `ecs::System::new(...)` needs the wrapper removed — the macro's `system()` now emits the wrapped form.

## [0.39.2] - 2026-07-05

### Added

- **`UiScope` bundle** at `mirui::ui::UiScope`. One `<'w>` value carries the two handles every `ui!` invocation needs — the mutable `World` and the `Entity` to parent under. Later releases can grow the bundle with theme, clock, id-map, or animation handles without changing a single user-visible function signature; that extension path is the reason the type exists.
- **`#[compose]` proc-macro attribute** injects `cx: &mut UiScope<'_>` as the first parameter of the annotated function. Users write their own business arguments; framework infrastructure stays out of the signature they read. The attribute rejects non-function items, `async fn`, generic fn, and explicit `cx` parameters at expansion time.
- **`ui!` header is now optional.** Without `:( parent: p world: w :)` the macro reads `cx.world_mut()` / `cx.parent()` from the enclosing scope — usually the `cx` a `#[compose]` fn just injected. The explicit-header form still parses and takes precedence, so tests and one-off snapshots that build their own world / parent keep working.
- **`ui!(func(args))` fn-call form** rewrites a free-fn call to `func(cx, args)`, so `#[compose]` fns compose without threading `cx` at every call site. Only free-fn paths whose last segment starts with a lowercase letter (or `_`) route to this form — uppercase names (`Card(...)`, `Column(...)`) stay on the DSL parsing path.
- **`ui!(compose Name { body })` declaration form** replaces `mold!(Name { body })`. Same `@@slot` / `@slot` semantics, same fallback + despawn behaviour, same compile-time slot typo check. The `compose` keyword disambiguates declaration from spawn at the proc-macro level (token input is identical without it).
- **`ui!(compose Name)` expression form** replaces `mold!(Name)`. Expands to `<Name>::__view()`.
- **`App::compose(parent, f)`** wraps the world and a parent entity in a fresh `UiScope` and hands it to the given closure. Pairs with `#[compose]` — one verb, one concept.
- **`HandlerCtx::compose(|cx| ...)`** mirrors `App::compose` for `on EventKind` bodies. Handlers can't share the `cx` with their enclosing `#[compose]` fn (the handler runs later, under a different borrow), so an explicit entry point lets users opt into a UI scope rooted at the handler's widget entity.

### Changed

- **Gallery: all 55 non-`niche` demos migrated** to `#[compose]` + header-less `ui!`. `build_widgets` drops its `(world, parent)` parameters; `setup_app` calls `app.compose(parent, build_widgets)`. The remaining 5 demos with viewport parameters (`cover_flow` / `life` / `three_body` / `widgets` / `persistence_counter`) wrap the call in a small closure: `app.compose(parent, |cx| build_widgets(cx, w, h))`.
- **`ui!(compose ...)` body scope unified with `ui!` anon.** Declaration bodies used `world` / `entity` as implicit handles while anon bodies read `cx.world_mut()` / `cx.parent()`. The mismatch meant `ui!(func())` inside a `compose` body's `${ ... }` block failed. Mold codegen now drives the body through the same `cx: &mut UiScope` shape, so `${ ... }` blocks see a consistent `cx` binding.

### Removed

- **`mold!` macro removed.** Both forms route through `ui!` now: `ui!(compose Name { body })` for declaration, `ui!(compose Name)` for expression. The `mold` re-export is gone from the crate root and prelude.

### Notes

- The change is **breaking** for v0.39.0 / v0.39.1 users who wrote `mold!(Card { ... })` or `mold!(Card)`. Migration is textual: `mold!(...)` → `ui!(compose ...)`. No semantic change to slot / fallback / despawn behaviour.

## [0.39.1] - 2026-07-03

### Added

- **`mold!(Type)` expression form.** `mold!` now takes an identifier alone and expands to `<Type>::__view()`, so registration sites read as one uniform idiom: `app.with_widget(mold!(Card))` / `reg.insert(mold!(Card))`. The generated `pub fn card_view()` free function is gone; `__view` / `__attach` / `__render` sit on the type as inherent methods (doc-hidden except `__view`), no snake_case naming convention leaks through the public surface.
- **Compile-time `@name` slot typo detection.** `mold!` decl emits a doc-hidden `__slot_<name>()` inherent method per declared slot. `ui!` at the fill site emits one `let _ = <Widget>::__slot_<name>;` sanity call, so `@bdy` on a `Card` becomes `rustc: no associated item __slot_bdy found for struct Card; help: there is an associated function __slot_body with a similar name`, no runtime panic. Non-mold widget types that want to opt into the same check add matching inherent methods.
- **`mold!` docstring** covering the two forms, `@@` vs `@` sigil semantics, typo behaviour, and the `Default` bound on parameterised molds. Fills the empty entry the crate had on docs.rs.

### Breaking

- **`mold!` decl no longer emits `pub fn <name>_view()`.** Call sites should use the `mold!(Type)` expression form instead of `card_view()`. Non-mold code paths (hand-written `View::new(...).with_attach(...)`) are unaffected.
- **`ui!`'s `@name` fill inside a Component widget requires `__slot_<name>`.** Hand-written widget types that expose a `NicheMap` and want `ui!` callers to fill slots must add `impl MyWidget { pub fn __slot_<name>() {} }` for every valid slot; otherwise the caller sees a rustc error. Every mold-generated widget already emits these methods.

## [0.39.0] - 2026-07-03

### Added

- **`mold!` macro — declare a composite widget with named slots the call site fills by name.** `mold!(Card { <body> })` generates a component struct, an attach function, and a `View` wired to a no-op render callback. The body is a full DSL tree — widgets, layouts, `walk`, `if`, `match`, and code blocks all work inside a mold. Wrapping a slot with another widget (`View { @@header }`) puts the slot inside the wrapper's tree, so slot content inherits the wrapper's styling. The generated attach fn expands the body under the entity that carries the mold's component, registers each declared slot in a `NicheMap`, and threads any fallback children through the slot entity.
- **`@@name` niche declaration sigil inside mold bodies** — the double-`@` form marks a slot the mold exposes. `@@name` accepts an optional block whose children become the slot's fallback content; unfilled slots keep that fallback, filled slots replace it. `@name { ... }` at the call site drops the existing children through `despawn_subtree` and expands the caller's tree.
- **`${ ... }` code block splice inside `ui!`.** The block captures Rust between the sigil and the matching brace verbatim and pastes it back at the current position in the generated code. Both statement position (inside a widget body) and top-level position work.
- **Parameterised molds — `mold!(Name(field: Ty, ...) { <body> })`.** Fields become typed struct members; the attach fn clones them off the component and binds them as locals with the same names the caller wrote, so any attribute expression in the mold body can reference them directly. Call sites pass values through the standard `Component { field: value }` path. Parameter types must implement `Default` (the same constraint every built-in widget already lives under).

### Fixed

- **`gallery`'s niche demo previously rendered as three collapsed rectangles.** The hand-written `Card` widget declared `header` / `body` / `footer` niches but spawned bare slot entities with no layout wrapper. Replaced with a `mold!` template whose body wraps each slot in a styled `View`: primary-tinted header strip, surface-variant body panel with column layout, right-justified footer row. The demo call sites now show one Card with all three slots filled and one Card that only fills body — the header slot keeps the mold's `@@header { "(untitled)" }` fallback content.
- **`xrune-fmt` 1.9.2 collapse of single-statement `on Tap { ... }` bodies** hadn't been applied to eight gallery demo files. Ran the formatter over them.

## [0.38.0] - 2026-07-02

### Added

- **`mirui::core::log` — structured event stream with `format!`-compatible macros.** Five level macros (`error!` / `warn!` / `info!` / `debug!` / `trace!`) accept the same syntax as `format!` / `println!` — positional / named args, precision, hex, `Debug`, any `core::fmt::*` trait — and reach every installed `Sink` via a single `dispatch` fan-out. Filter miss short-circuits the entire `format_args!` expression, so `debug!("x={:?}", expensive())` skips `expensive()` when the level is gated out.
- **`Sink` trait + registry.** `emit(&Event)`, `emit_span(&SpanRecord)` (default no-op so log-only sinks pay nothing), `enabled(level, target)`, `flush()`. std registry lives behind `OnceLock<RwLock<Vec<Box<dyn Sink>>>>`; no_std uses `critical_section` around a `static mut Vec`.
- **Built-in sinks.** `StderrSink` (std, `eprintln!` per event), `RingBufferSink` (std, drop-oldest ring for tests and log-panel widgets), `LogBridge` (feature `log-bridge`, forwards to the `log` crate), `TracingBridge` (feature `tracing-bridge`, dispatches to `tracing::{level}!`), `WebConsoleSink` (feature `log-web-console`, `web_sys::console`), `NuttxSyslogSink` (feature `log-nuttx-syslog`, routes through `syslog(3)` to avoid `write()` blocking on `/dev/console`).
- **Platform-appropriate default sink.** `App::with_factory` installs one sink automatically per target: wasm → `WebConsoleSink`, NuttX → `NuttxSyslogSink`, other std → `StderrSink`. `default = ["quad-aa", "log-stderr"]`; `web-canvas` implies `log-web-console`; `nuttx` implies `log-nuttx-syslog`.
- **Compile-time max level features.** `log-max-level-{off,error,warn,info,debug,trace}` (mutually exclusive) gate the macros through a `const STATIC_MAX_LEVEL` — LLVM strips the entire log call site for levels above the cap, so release ESP builds ship zero bytes for filtered events.
- **`App::with_log(sink)` builder shortcut** for user sinks.
- **`Sink::emit_span(&SpanRecord)`** hooks `trace_span!` / `#[trace_fn]` guards into the log dispatch layer without disturbing the existing perf ring buffer. Sinks that only care about log events keep costing nothing (default `{}`); sinks that want spans override the one method.
- **`mirui::core::time` — canonical monotonic-clock entry.** std auto-anchors a process-wide `OnceLock<Instant>` on first read (so `mirui::info!` picks up real uptime without any plugin), no_std keeps the fn-ptr `set_clock` hook. Every downstream reader (`core::perf::now_ns`, `core::log::dispatch`, `ecs::MonoClock`, `App::clock_ns`) delegates here. `is_clock_installed` / `try_clock_now_ns` / `clock_now_ns` / `set_clock` are the public surface.
- **`MonoClock::from_time_source()`** convenience constructor for `MonoClock::new(core::time::clock_now_ns)`.
- **`core::time::mock` (std / test only).** `install()` returns an RAII guard that serialises tests against a shared mutex and routes every clock read through a mock buffer for the guard's lifetime.
- **`tests/time_plumbing.rs` integration suite** covering std auto-anchor monotonicity, mock override + restore, and clock installation invariant.

### Fixed

- **wgpu `BackgroundBlur` was frozen at the first frame.** `TextureKey { ptr, len, w, h, format }` hashed the sample buffer pointer; each frame's readback `Vec` dropped and the allocator handed the next frame the same heap slot, so the cache returned the previous frame's GPU texture. `Texture` gained a `transient: bool` field; `sample_target_region` marks its output transient and the wgpu blit path splits into a one-shot upload path that bypasses the pool for those textures.
- **wgpu framebuffer readback returned B/R-swapped bytes on macOS Metal, DX, and most GLES swapchains.** Swapchains resolve to `Bgra8Unorm`; the readback path now inspects `SurfaceConfiguration.format` and swaps byte 0 with byte 2 for BGRA formats during row-strip. `BackgroundBlur` / `MirrorOf` / `TemporalMix` and user code driving `sample_target_region` all see canonical RGBA.
- **`mirui::info!` on wasm silently dispatched to zero sinks.** `App::with_factory`'s auto-install only covered stderr and NuttX syslog; `gallery-web` (which uses `default-features = false`) never installed a sink. Fixed via `web-canvas` implying `log-web-console` and a wasm branch in the default-sink lookup.
- **std log events reported `time_ns = 0` for the first entry** because `core::perf`'s std imp anchored a thread-local `EPOCH` lazily inside `Instant::now`, making the first `elapsed()` ~0. `core::log::clock_now_ns` now delegates to the process-wide `core::time` epoch and the `App::clock_ns` fallback returns uptime even without a `MonoClock` plugin installed.

### Removed

- **`core::perf::set_clock`.** Board plugins must call `core::time::set_clock` instead. mirui-examples' `SystimerClockPlugin` migrated in the same release cycle.
- **`ecs::time::mock`.** Migrated ~30 call sites (`input/event/sim.rs`, `core/timer/mod.rs`, `tests/timer_macro.rs`) to `core::time::mock`. The new `install()` also acquires the serial mutex internally so tests no longer chain `mock::lock()` + `mock::install()`.
- **Legacy NuttX log macros** (`__mirui_nuttx_error!` / `warn!` / `info!` / `debug!`) and their `src/surface/nuttx/log.rs` module. `NuttxSyslogSink` catches the same syslog channel through the standard `mirui::info!` surface.

### Internal

- **Nine `eprintln!` sites migrated to `mirui::info!` / `warn!`.** `fps_summary`, `budget`, `cache_report`, `perf_report`, `linux/surface`, `linux/drm`, `core/persistence` all fan out through the dispatch layer. Plugin default sink bodies collapsed from a `#[cfg(feature = "std")]` / `#[cfg(not)]` pair to a single unconditional fn once `crate::info!` became no_std-safe.
- **`src/core/log/sinks/ringbuf.rs` deduplicated** — the file was already gated at `sinks/mod.rs` level, so every `#[cfg(not(feature = "std"))]` arm inside was dead code.
- **`src/render/backends/wgpu/mod.rs`**: `WgpuSurface` usage flag now `RENDER_ATTACHMENT | COPY_SRC | COPY_DST` (readback + write-back need both); `Renderer::prepare_readback(&mut self, &Rect)` trait method (default no-op) submits pending draws before `copy_texture_to_buffer` sees this frame's pixels; `Frame.has_committed_pass` flips subsequent render passes to `LoadOp::Load`; `modify_target_region` routes through `blit_inner` instead of `queue.write_texture` so MSAA resolve carries the modified pixels forward.

## [0.37.1] - 2026-07-01

### Added

- **wgpu / sdl_gpu / web_canvas backends implement `Renderer::sample_target_region` and `modify_target_region`.** BackgroundBlur, MirrorOf, and TemporalMix render on desktop wgpu, hardware-accelerated SDL2, and the browser canvas the same way they render under `SwRenderer`.
- **`Renderer::prepare_readback(&mut self, &Rect)` trait method (default no-op).** wgpu overrides it to submit pending DrawOps before `copy_texture_to_buffer` reads the swapchain texture. Eager backends skip the flush.
- **`Texture::transient` flag + `Texture::with_transient()` builder.** GPU backends that hash pixel-buffer pointers to deduplicate uploads treat transient textures as one-shot and skip the pool.

### Fixed

- **wgpu BackgroundBlur was frozen at frame-1 pixels.** `sample_target_region` returns a fresh owned `Vec` each frame; the allocator was handing every frame the same heap slot, so `TextureKey { ptr, len, w, h, format }` collided and returned the previous frame's GPU texture. `sample_target_region` marks its output transient; `blit_inner` splits into a one-shot upload path for transient inputs and a pooled path for reusable textures.
- **wgpu framebuffer readback returned B/R-inverted bytes on macOS Metal, DX, and most GLES swapchains.** Swapchains resolve to `Bgra8Unorm`, so `copy_texture_to_buffer` produces B,G,R,A order, but the mirui `Texture` API is canonical RGBA8888. `wgpu_readback_rgba8` now inspects `SurfaceConfiguration.format` and swaps byte 0 with byte 2 for BGRA formats during row-strip.
- **wgpu `modify_target_region` routes through the standard blit pipeline** instead of `queue.write_texture`. Direct writes only touched the resolve target; the next pass's `LoadOp::Load` on the MSAA attachment would re-resolve stale multisample contents over the modified pixels.

### Internal

- **`WgpuSurface` usage flag adds `COPY_SRC | COPY_DST`** — required for `copy_texture_to_buffer` (readback) and the write-back path.
- **`WgpuRenderer::Frame` tracks `has_committed_pass`** — the second and later render passes in a frame use `LoadOp::Load` instead of `LoadOp::Clear` so partial-flush picks up already-drawn content.

## [0.37.0] - 2026-06-30

### Added

- **`CompositeMode` enum + 7 blend modes for `DrawCommand::Blit`** — `SourceOver` (default, identical to v0.36.0), `Add`, `Screen`, `Multiply`, `Darken`, `Lighten`, `Difference`. Per-channel formulas are spelled out in the variant rustdoc; the enum carries a `blend_channel(src, dst)` helper that returns the per-channel value at `src.a == 255` (callers and backends fold `src.a` back via the standard non-premul `out = m·src.a + dst·(1−src.a)` weight). Algebraic and exact-pixel unit tests cover every mode in `core::render::command` and `render::backends::sw`.
- **`Blit.radius: Fixed` for rounded-corner blits** — `SwRenderer` clips blits through `rounded_rect_coverage`'s SDF mask, so a single `Blit` cell can render with rounded edges without a separate clip mask. `radius == ZERO` keeps the v0.36.0 fast path bit-exact.
- **`Image` widget exposes `composite` + `radius`** — `Image::with_composite(mode)` / `Image::with_radius(r)` plus matching `ImageBuilder` methods, and `composite:` / `radius:` attributes in the `ui!` DSL. Defaults stay `SourceOver` / `ZERO` so existing `Image` callers keep their previous render.
- **`SceneOp::Blit` carries `radius` + `composite`** — vector-scene record / replay / codec all thread the new fields; the codec adds a `FIELD_COMPOSITE` bit and a 7-value mapping. `SourceOver` + `radius=ZERO` defaults encode to zero extra bytes, so existing recorded scenes keep their byte counts.
- **`scene! { blit ... }` macro and `gen-mirx vector blit` accept `radius N` / `composite Add|Screen|Multiply|Darken|Lighten|Difference`** as trailing optional tokens. Default values omit the tokens and produce identical byte output to v0.36.0.
- **`gallery::demos::composite` + `composite_demo` example** lay out one cell per composite mode (720 × 240, 7 cells side-by-side) blitting the thumbs-up texture over a mid-grey backdrop for a visual diff. Registered as `composite` under "Effects" in the web gallery.

### Changed

- **BREAKING: `DrawCommand::Blit` gains `radius: Fixed` and `composite: CompositeMode`.** Pattern matches and struct literals must specify both. Migration: append `radius: Fixed::ZERO, composite: CompositeMode::SourceOver` for v0.36.0-equivalent behaviour. All 17 framework / scene / macro / test callers are already updated.
- **BREAKING: `SceneOp::Blit` gains the same two fields.** Wire-format-compatible at default values (zero-byte encoding), but the in-memory enum literal needs both fields. `CodecError::BadComposite` rejects unknown composite indices on decode.
- **BREAKING: `Canvas::blit` signature gains `radius: Fixed` and `composite: CompositeMode` parameters.** Custom `Canvas` impls (third-party backends, the `compose_backend!` wrappers, gallery demo logging wrappers, `compose_backend_basic` test fixtures) extend their `blit` method signature to match. `mirui::prelude::draw` re-exports `CompositeMode`.

### Backend support

| backend | composite modes | `Blit.radius` |
|---|---|---|
| `SwRenderer` | full 7 modes, per-pixel reference implementation | yes (SDF mask) |
| `wgpu` | 6 of 7 via native `BlendState`s (premultiplied shader output) — `Difference` `unimplemented!()` (needs fragment-fetch-dst) | not yet |
| `web_canvas` | full 7 via `globalCompositeOperation` (W3C strings) | not yet |
| `sdl_gpu` | 3 of 7 via SDL2 native `BlendMode` (`SourceOver` / `Add` / `Multiply`) — `Screen` / `Darken` / `Lighten` / `Difference` `unimplemented!()` (need `SDL_ComposeCustomBlendMode` factor combinations the safe `sdl2` crate doesn't surface) | not yet |

`Darken` / `Lighten` on `wgpu` and `Multiply` on `sdl_gpu` are bit-exact at `src.a == 255` and diverge from the `SwRenderer` reference at partial alpha (notably, `src.a == 0` writes `0` on GPU instead of preserving `dst`). Callers that need bit-exact partial-alpha output for these modes should drive `SwRenderer`.

### Internal

- **`compose_backend!` macro `blit` METHODS entry tracks the new signature**; the generated forwarder threads `radius` and `composite` to the routed backend automatically. Trybuild expected-output fixtures regenerated to track the new argument count in the compile-error stream.
- **`PipelineKey` (wgpu) gains a `composite: CompositeMode` slot**, lazy-creating one pipeline per `(shader, format, composite)` triple. Non-blit shaders fold `composite` to `SourceOver` so they keep sharing a single pipeline regardless of the caller's argument.
- **`Texture::composite_pixel_int(x, y, color, src_a, mode)`** is the composite-aware sibling of `blend_pixel_int`. `SourceOver` short-circuits back to `blend_pixel_int` so the existing fast path stays bit-exact; the other 6 modes go through the per-channel `blend_channel` formula and the standard fold-back weight.
- **`ui!` macro emits all components through one path now** — the special-case `Image` arm that omitted `..Default::default()` is gone, every component literal gets the default-rest spread. `Image` ships a `Default` impl to feed the spread.

## [0.36.0] - 2026-06-30

### Added

- **`App::suspend()` / `App::resume()` / `App::is_suspended()` for OS-suspend lifecycle.** Suspend latches a `suspended` flag and fans out `Plugin::on_suspend` to every plugin; resume mirrors the path through `on_resume`. Duplicate calls no-op. While suspended, `App::tick` still fans out `on_event` (so plugins can request resume), skips widget dispatch, fires `on_quit` and returns `true` on `InputEvent::Quit`, and `std::thread::sleep(50 ms)` when `poll_event` returns `None` so the host loop doesn't pin a CPU core. Embedded backends that block in `poll_event` aren't affected.
- **`Plugin::on_start` / `on_suspend` / `on_resume` default-impl hooks.** `on_start` fires once on the first `App::run` after every plugin's `build` has settled; `on_suspend` / `on_resume` track `App::suspend` / `resume`. All three default to no-op so existing plugins compile unchanged.
- **`InputEvent::AppSuspend` / `InputEvent::AppResume` variants.** Backends that can detect OS suspend signals feed them through the same input queue; the framebuffer surface continues to ignore them. Exhaustive `match InputEvent` callers gain two arms — see Changed.
- **`SuspendRequest` plugin → App bridge.** Small `enum { Suspend, Resume }` World resource at `mirui::app::lifecycle::SuspendRequest`. Plugins write it from `on_event` (where they only hold `&mut World`); `App::tick` drains it at frame end and inside the suspended branch, calling `App::suspend` / `App::resume` accordingly. Three trigger paths now share one state machine: host loop calls `app.suspend()` directly, plugins write `SuspendRequest` from `on_event`, or a backend emits `AppSuspend` / `AppResume` which a plugin (e.g. `AutoSuspendPlugin`) forwards through `SuspendRequest`.
- **`AutoSuspendPlugin` in `mirui::app::plugins`.** Consumes `InputEvent::AppSuspend` / `AppResume` from `on_event` and writes `SuspendRequest` into the World. Returns `true` so widgets don't also see lifecycle events. Plug it in to react to OS signals automatically; omit it to keep suspend strictly host-driven.
- **SDL backend emits lifecycle events on focus change.** `WindowEvent::FocusLost` / `Hidden` / `Minimized` translate to `InputEvent::AppSuspend`; `FocusGained` / `Shown` / `Restored` translate to `InputEvent::AppResume`. Combine with `AutoSuspendPlugin` for alt-tab / minimize → suspended UI without writing glue code.
- **`core::storage::Storage` trait + three backends.** `Storage` is a small `&str → &[u8]` KV trait every persistence backend implements. `MemoryStorage` (always available) keeps the framework testable without filesystems. `FileStorage` (std-only) writes one binary file through `write tmp + rename` so a crash or torn write never leaves a half-written state on disk. `LocalStorageStorage` (`web-canvas`, wasm target) namespaces keys under a caller-supplied prefix and round-trips bytes through a small hex codec; constructor returns `None` when the host page rejects storage (private browsing, sandboxed iframe) so callers can degrade to `MemoryStorage`. Shared `core::storage::kv` codec packs / unpacks the on-disk `BTreeMap<String, Vec<u8>>` so future backends (ESP NVS, IndexedDB) only need to hand it a map.
- **`StorageHandle = Box<dyn Storage>` type alias + `Storage::into_handle()` provided method.** Call sites read `backend.into_handle()` instead of `Box::new(backend) as Box<dyn Storage>`. `StorageHandle` itself implements `Storage` so `PersistencePlugin::new(handle)` accepts it without further boxing.
- **`core::persistence::PersistencePlugin` (gated by `persistence` feature).** Typed save / restore on top of `Storage`. Builder chain matches the runtime API on `PersistenceRegistry`:
  ```rust
  PersistencePlugin::new(storage)
      .signal("count", count.clone())
      .resource::<Config>("config")
      .bytes("custom", save_fn, restore_fn)
      .autosave_every_ms(5000)
  ```
  `signal` / `resource` round-trip through postcard with a one-byte `VALUE_VERSION` prefix for forward migration; missing-key, version-mismatch, and decode failures silently keep the in-memory default so a corrupt or migrated payload never panics the app. `bytes(...)` is an escape hatch that writes verbatim with no framing so external on-disk layouts can be matched exactly. Saves fire on `on_suspend` (checkpoint before sleep), `on_quit` (final flush), and an opt-in `post_render` autosave throttle. `autosave_every_ms` set without a `MonoClock` resource available emits a one-line `eprintln!` warning at `build` time so the throttle going silent is observable; `on_suspend` / `on_quit` flushes don't need the clock and fire either way.
- **`PersistenceRegistry` World resource for runtime registration.** Live `registry.signal(world, key, sig)` / `resource(...)` / `bytes(...)` endpoints stay reachable after `App::add_plugin` so late-spawned widgets, route-scoped state, and dialog state can register against the same registry the plugin owns. Each register call pulls any existing stored bytes into the target immediately so late arrivals catch up to disk in the same call. `registry.save_all()` flushes every tracked item; `save(key)` flushes one; `remove(key)` drops persisted bytes without un-registering the item (next save repopulates).
- **`persistence_counter` gallery demo.** Wires a `Signal<i32>` through `PersistencePlugin` against `MemoryStorage` so the counter survives mid-process `App::suspend` / `resume` cycles. Swap in `FileStorage` (desktop) or `LocalStorageStorage` (wasm) for cross-restart persistence with no demo-side change. Registers as `persistence_counter` under "State" in the web gallery; autosave runs every 2 s so the `post_render` throttle path gets exercised too.
- **`lifecycle_suspend` host-loop demo** (`gallery/examples/tools/lifecycle_suspend.rs`). Standalone — doesn't go through `gallery::run`. Renders current state + tick counter + on_suspend / on_resume fire counts through reactive `Signal`s. ENTER toggles `app.suspend()` / `resume()` directly; alt-tab or minimize threads the same path through `AutoSuspendPlugin` + the SDL backend's focus-event translation.
- **`World::remove_resource`** alongside `insert_resource` / `resource_mut`, used by `PersistencePlugin`'s flush-and-stamp split-borrow dance.

### Changed

- **`InputEvent` is no longer exhaustively matchable forward-compatibly.** Two new variants land in 0.36.0 (`AppSuspend`, `AppResume`); callers doing `match event { InputEvent::Foo => ... }` without a wildcard arm gain two new arms. Routine `if let` / `matches!` and the bundled widget dispatch paths are unaffected.

## [0.35.0] - 2026-06-27

### Added

- **`Locale` + `I18n` resource + `t!` macro for translation tables.** `Locale::{EnUs, ZhCn, Custom(&'static str)}` names the active locale; `I18n::new(locale).with_translations(&'static [(Locale, key, val)])` installs a flat translation table. `I18n.translate(key)` looks up the active locale (with `Locale::EnUs` fallback for missing entries) and reads through `Signal::get()` so reactive bindings re-fire on `set_locale`. `t!("welcome")` returns a `Localized { key }` handle; `Localized::resolve(&world)` returns `Option<&'static str>` and `impl Display` resolves through `core::reactive::with_world` so `text: ${ t!("welcome") }` works in reactive bindings without extra plumbing. The bundled `localized_text_system` (registered by `with_default_systems`) marks any `Text::Localized` entity `Dirty` on locale change so static-text labels repaint automatically.
- **`App::with_i18n(I18n)` builder.** `with_factory` inserts `I18n::default()` (EnUs, empty table) so every app has a translator even when `with_i18n` isn't called.
- **`i18n_demo` in the gallery** demonstrates an EnUs / ZhCn toggle with `text: t!("...")` on every `View`. Bundled `misans_sdf_24.mirx` atlas now includes the demo's CJK glyphs so the labels render on real hardware. The demo registers as `i18n` under "Basics" in the web gallery.
- **`mirui::gallery::demos::widgets::build_sim_timeline(&World) -> Option<SimTimeline>`** lifts the desktop-only `SimTimeline` construction out of `setup_app` so embedded callers can drive the same scripted input on real hardware. Returns `None` when the expected widgets aren't installed so callers can `if let Some(t) = ... insert_resource(t)` without guard checks.

### Changed

- **`Text` widget is now an enum.** `Text(Vec<u8>)` becomes `enum Text { Owned(Cow<'static, str>), Localized(Localized) }`. `text.bytes()` accessor is gone; `text.resolve(&world) -> Cow<'_, str>` returns the rendered string (the `Localized` arm looks up the active `I18n` resource and falls back to the key itself when unresolved). `From<&'static str>` borrows for zero alloc on literals; `From<String>` and `From<Cow<'static, str>>` cover owning sources. Non-static `&str` no longer converts implicitly — callers passing a borrowed reference clone explicitly through `String::from`. `WidgetBuilder::text` now takes `impl Into<Text>` so `text: t!("welcome")` and `text: "hello"` both work through the same method.
- **`DrawCommand::Label.text` and `Canvas::draw_label` take `&str` instead of `&[u8]`.** Producers drop their `.as_bytes()` calls; the sw backend's `draw_label` iterates `text.chars()` directly without the previous per-draw `Vec<char>` allocation. `compose_backend!` macro template tracks the new signature, so third-party `Canvas` implementations must update their `draw_label` parameter and the trybuild fixtures' `Dummy::draw_label` shape. The scene codec's record path drops its `from_utf8` validation because the source is already UTF-8; `RecordError::BadUtf8` stays declared as an unreachable variant so the result type isn't a breaking change.
- **`SceneOp::FillPath.path` holds a `Path` directly instead of a bare `Cow<'static, [PathCmd]>`.** The wire format is unchanged because `Path.cmds` already carries the same `Cow`, but `SceneOp::FillPath { path: Cow::Borrowed(...) }` becomes `SceneOp::FillPath { path: Path::from_static(...) }`; record / replay / codec routes through the `Path` carrier consistently.
- **`raster::scanline_fill` takes caller-owned `acc` and `crossings` scratch buffers.** Adds two `&mut Vec<...>` parameters between `FillRule` and the emit closure; `SwRenderer` carries `scanline_acc` / `scanline_crossings` fields so every fill reuses one allocation pair within a renderer's lifetime. External callers (the xtask font baker, the raster test fixture) pass their own local Vecs.
- **`raster::offset_polygon_into` takes caller-owned `normals` and `rail` scratch.** Adds `normals_scratch: &mut Vec<Point>` and `rail_scratch: &mut Vec<Point>` parameters; `compute_normals` / `build_ring` / `build_open_rail` become `_into` variants that clear and refill the caller's buffer instead of returning owned `Vec<Point>`. Closed paths stay zero-alloc; open paths still pay a one-off `clone()` of the left rail because `append_open_ribbon` needs both rails alive at once.
- **`raster::flatten` / `offset_polygon` replaced by `flatten_into` / `offset_polygon_into`.** Both write into a caller-owned destination so the sw backend can reuse `flatten_buf` and the stroke outline across every draw within one frame. Direct callers (the xtask font baker) construct local destination buffers themselves.
- **`Text::Owned` holds `Cow<'static, str>` instead of `Vec<u8>`.** Static literals through `text: "Hello"` (or `WidgetBuilder::text`) now stay `Cow::Borrowed` end-to-end with zero allocation. Owning sources still go through `String` or `Cow::Owned`.
- **`FontToken::cache_key()` returns `Cow::Borrowed` for the three builtin tokens.** `Default` / `Heading` / `Mono` map to fixed `"font:default"` / `"font:heading"` / `"font:mono"` literals; only `Custom(name)` still allocates a `format!`'d `String`. Eliminates one alloc per `Text` widget per frame on the default ESP path.

### Internal

- **sdl_gpu and wgpu tessellators accept an `Option<&Transform>`** that folds into `to_lyon_path`'s point closure, so the four pre-rebuild helpers (`scale_path` / `scale_path_with_tf` in sdl_gpu, `translate_path` / `transform_path` in wgpu) are gone. The previously documented per-frame `Vec<PathCmd>` allocation on transformed `FillPath` draws now lives only inside the tessellator's own vertex buffer, not a separate path copy.
- **sw `FillPath` translate composes into the transform** instead of materialising a translated `Path`. The translate branch builds `Transform::translate(tx, ty)`, composes it onto the viewport transform, and routes through `fill_path_transformed_inner` — the same flatten-with-transform path the cmd-transformed branch already used.

### Resolved

- **`FillPath` under a non-axis-aligned transform no longer allocates per frame** (the 0.34.0 known limitation). The sw rasterizer flattens with the composed transform in place, sdl_gpu / wgpu fold the transform into the tessellator's point emit, and the sw stroke / scanline paths reuse renderer-owned scratch buffers across draws.

## [0.34.0] - 2026-06-26

### Added

- **`Icon` widget for vector icons.** `Icon { path: Path, color: ThemedColor, size: Dimension, viewbox: Fixed, scale: Fixed }` renders a path under the FillPath pipeline. `path` is a `Path` whose internal `Cow` is borrowed for `'static` icons emitted by `path!` or the builtin set, so cloning a static icon costs no allocation. `size` accepts `Px / Percent / Auto / Content` (default `Auto` → laid-out width), `viewbox` defaults to 24, and the render fn composes `viewBox → size` scale with the unitless `scale` factor. The split keeps animation off `size`: drive `scale` through `mirui_macros::animate!` and the `Dimension::Percent` / `Auto` variant on `size` survives across motion frames. `#[non_exhaustive]` keeps future fields backward compatible.
- **`path!` macro accepts an unquoted SVG-style command sequence and returns a `Path`.** `path!(M 4 12 L 12 4 H 20 V 20 Z)` parses at expansion time and emits a `Path` constructed from a `&'static [PathCmd]` slice — the `Cow` stays `Borrowed`, so a `const ICON: Path = path!(...)` lives in `.rodata` and clones for free. A string-literal form `path!("M 4 12 H 20 Z")` is accepted as an alias for paths copy-pasted from SVG. Supports uppercase absolute (M/L/H/V/Q/C/Z), lowercase relative (m/l/h/v/q/c/z), implicit lineto after M/m per SVG 1.1 §8.3.2, Z restoring the current point to the subpath start, and elliptical arcs (A/a) via endpoint→center conversion (Appendix B.2.4) plus cubic-Bezier approximation with handle `(4/3)·tan(θ/4)` split into ≤90° segments.
- **`FillPath` accepts scale transforms across `sw`, `sdl_gpu`, `wgpu`.** Each backend's `draw_transformed` previously hit `unimplemented!` on non-axis-aligned transforms for path fills; now the cmd transform composes with the viewport scale and the rasterizer consumes the result. `web_canvas` already routed the full cmd transform through the Canvas 2D world matrix and needs no change.
- **`mirui::ui::icons` ships 20 hand-drawn builtin icons** as `pub static ICON_*: Path` constants — `HOME / CHECK / CROSS / PLUS / MINUS`, the four `ARROW_*` and `CHEVRON_*` directions, `STAR / HEART / CIRCLE / SQUARE`, plus `PLAY / PAUSE / STOP`. Every icon is a 24×24 closed-contour fill so it goes straight through `FillPath`. The `gallery::demos::icon` demo lays them out in a 5×4 grid plus an animation row that drives five icons through a local `animate!`-generated component (heart beat via `Tween` PingPong, breathing circle via `Spring` SMOOTH repeat, bouncing star + plus via `Spring` BOUNCY repeat, beating play). Registers as `icon` under "Effects" in the web gallery.

### Changed

- **`Path.cmds` is `Cow<'static, [PathCmd]>`.** `Path::from_static(&'static [PathCmd])` borrows a const slice with zero allocation — the `path!` macro and Icon's `path` field exercise this. `Path::from_owned(Vec<PathCmd>)` wraps runtime-built paths. Builder methods (`move_to` / `line_to` / etc.) keep their old signatures by routing through `Cow::to_mut`. Field access patterns that worked on `Vec` (slicing, `.iter()`, indexing) continue to work via `Deref`; explicit `for cmd in &path.cmds` becomes `path.cmds.iter()`.
- **`path!` macro returns a `Path` instead of a `&'static [PathCmd]` slice.** Callers that destructured the old shape (`const P: &[PathCmd] = path!(...)`) become `const P: Path = path!(...)`, and the underlying slice is reachable through `P.cmds`. The semicolon-separated token form (`path! { M 0 0; L 4 0; Z }`) is replaced by the new unquoted command sequence; the string-literal form is still accepted.

### Known limitations

- **`FillPath` under a non-axis-aligned transform allocates one `Vec<PathCmd>` per frame** through the backend's `scale_path` helper (`sw`, `sdl_gpu`, `wgpu`). Existing widgets only triggered the transformed path occasionally, but the Icon widget now hits it on every render — heavy icon counts can amplify the cost. The icon set ships at 24×24 with small command counts to keep per-icon overhead bounded, but the alloc-free render goal is not met yet.

## [0.33.2] - 2026-06-25

### Added

- **`DrawCommand::Blit.opa` now reaches pixels on the software backend.** The blit dispatch routes `opa < 255` through the per-pixel DDA, multiplying `effective_a = (src_a * opa) / 255` into the existing blend ladder. `opa == 255` stays on the per-format fast path with byte-identical output to before.
- **GPU and Canvas backends consume `Blit.opa` on both axis and quad paths.** sdl_gpu sets `set_alpha_mod` for the axis path and encodes opa into per-vertex `SDL_Color.a` for the `SDL_RenderGeometry` quad path. wgpu's `BlitUniform` gains an `alpha: vec4<f32>` slot (std140-padded to 48 bytes); `BlitQuadVertex` gains an f32 alpha attribute (stride 20 → 24); both shaders multiply `textureSample.a` by the alpha factor. web_canvas brackets `drawImage` with `globalAlpha` save and restore, including the perspective-mesh subdivision used for quad blits.
- **`OffscreenRender.opacity` plus `with_opacity(u8)` builder** apply group opacity at the boundary where the cached subtree blits onto the outer surface, instead of inside each child draw. The opacity multiplies into the cache's outer `DrawCommand::Blit.opa`, so it reaches all four backends through the same code path. Default 255 keeps the opaque fast path bit-exact. The struct is `#[non_exhaustive]`.
- **`vector_mandala` orbits six thumbs-up images on a 4-point quad** at opa 140 / 160 / 180 / 200 / 220 / 240. The skewed (non-axis-aligned) quad threads every backend's quad blit path through the demo, so visual checks cover the new plumbing without a separate test surface.

## [0.33.1] - 2026-06-25

### Added

- **Group opacity in vector scenes** — `SceneOp::GroupBegin`'s `opacity` slot used to round-trip through the codec but get dropped at replay. Replay now maintains a `GroupFrame { transform, alpha }` stack that multiplies the group alpha into every leaf op's `opa` field (u16 intermediate, no overflow at deep nesting). `opacity == 255` and absent `opacity` skip alpha math; `opacity == 0` walks the group depth to the matching `GroupEnd` so nothing reaches the renderer; `0 < N < 255` checks `disjoint_hint` first, then runs `bbox::pairwise_disjoint` if the hint is absent. Overlapping children at non-trivial opacity return `ReplayError::GroupOpacityNeedsOffscreen` rather than rendering with seams.
- **`Scene::group_alpha_multiply`** as a sibling of `Scene::group_opacity`. Both encode the same wire bytes; the names mark intent at the call site. `group_opacity` is strict SVG `<g opacity>` semantics (would need an offscreen layer for overlapping children) and runs the bbox check at close time so disjoint subtrees auto-set the wire hint. `group_alpha_multiply` is "multiply N into each child's alpha" — what concentric petals or stacked-ring motifs want, where children are intentionally independently transparent.
- **`scene!` macro `group ... opacity N` token** — folds an opacity byte into the group header alongside the existing `translate / rotate / scale` chain. `group opacity 200` (alone) or `group translate 5 5 opacity 128` (mixed) both parse.
- **`gen-mirx vector` group accepts optional opacity and disjoint args** — `group <tx> <ty> [<opacity>] [disjoint]`. The literal `disjoint` token sets the wire hint so authors who know their children don't overlap can skip the runtime check.
- **`SceneOp::GroupBegin.disjoint_hint`** — sixth slot bit (`SLOT_DISJOINT_HINT = 1 << 5`) on the GROUP encoding, no payload byte (presence in `slot_bits` is the value). Lets encoders that can statically prove pairwise-disjoint direct children short-circuit replay's bbox check.
- **`SceneOp::Blit.opa` and `DrawCommand::Blit.opa`** — Blit was the only `DrawCommand` variant without per-op alpha; both now carry it. Codec uses `FIELD_ALPHA = 1 << 3`, written only when `opa != 255`, so the common opaque case stays the same byte count. Backend pixel-loop alpha multiply for Blit is staged separately; the field plumbing lands first so the field surface is stable.
- **`Fixed::from_f32` / `Fixed::to_f32` / `Fixed64::from_f32` / `Fixed64::to_f32` are `const fn`** — they were stable-Rust-const-compatible all along (plain integer multiply / cast / divide). Marking them `const` lets a caller write `Fixed::from_f32(1.5)` directly in a `const` initializer instead of falling back to `Fixed::from_raw(384)` with a hand-rolled shift, which was an active source of silent format / scale drift in demos. `Fixed64::to_fixed` stays runtime because it routes through `Ord::clamp`.
- **`vector_mandala` demo's petal layers** spell their scales as `Fixed::from_f32(1.5)` etc. instead of raw Q24.8 magic numbers, and wrap each petal in `group_alpha_multiply` so the layered translucence actually composites correctly.

## [0.33.0] - 2026-06-24

### Added

- **Vector scene persistence** — a new `chunk_type::VECTOR` mirx chunk + `Scene` op stream that captures `DrawCommand` field-for-field, so a recorded frame round-trips losslessly. The codec covers nine ops (`GroupBegin` / `GroupEnd` plus `FillRect` / `Border` / `Label` / `Line` / `Arc` / `Blit` / `FillPath`), per-payload CRC32, VarUInt-prefixed variable ops, `field_bits` per draw op for optional transform/quad/radius, and back-patched u32 `skip_offset` on GroupEnd so an old reader meeting an unknown slot can skip the whole subtree. Decoders bounds-check every length, validate skip_offsets forward and in-bounds, reject unbalanced groups, reject non-default scale or unknown flag bits, and skip the reserved `0x40..=0x7F` extension-op range content-blind.
- **`scene!` and `path!` macros** that emit `&'static [SceneOp]` / `&[PathCmd]` usable in `const` / `static`. `scene!` covers all nine ops including `border`, `fill_path { M..L..Q..C..Z } rgba opa`, `label "tok" x y rgba opa "text"`, and `blit "tok" px py sx sy`. The `group` arm accepts a `translate <x> <y> rotate <deg> scale <sx> <sy>` chain that the proc-macro folds at expansion time into a single `Transform` matrix literal — `Fixed::from_f32` and `rotate_deg`/`compose` aren't `const`, so the chain is computed in f64 and rounded into 24.8 fixed-point raws.
- **`Scene` carries `encode` / `decode` / `replay` / `record` / `record_stream` as inherent methods** alongside a closure-based `group` / `group_opacity` builder that auto-balances `GroupEnd` so callers can't produce an unbalanced op stream.
- **`SceneRenderer` adapts the `Renderer` trait into Scene capture** — any draw stream that goes through `&mut dyn Renderer` (widgets, View dispatch, `ui!` tree, custom drivers) can be redirected from the screen into a recordable op stream. Errors accumulate on a `Vec<RecordError>` field rather than aborting mid-frame, because `Renderer::draw` can't return `Result` and bailing part-way through a group would desync the caller's `GroupBegin`/`GroupEnd` balance. Lives in `render::backends::scene` alongside `sw`.
- **`cargo xtask gen-mirx vector --in scene.txt --out scene.mirx`** packs a text scene description into a VECTOR chunk. Grammar covers rect / border / line / arc / label / blit / group / endgroup; `fill_path` stays macro-only because the path sub-grammar is awkward in a flat line-oriented file.
- **`vector_mandala` gallery demo** — a 512×512 spinning mandala authored as `scene!` rect petals plus a `fill_path` emblem, animated by feeding live elapsed time into nested `Transform::translate ∘ rotate` group transforms across three concentric layers of ten petals each. The centre emblem renders from a hard-coded `EMBLEM_MIRX: &[u8]` byte array decoded through `mirx::parse_chunk` + `Scene::decode` every frame, so the demo doubles as proof that a standalone mirx binary buffer is enough to render — no source ops needed at runtime.
- **`mirx` accepts `chunk_type::VECTOR` as a critical chunk** alongside IMAGE / FONT / META. The container stays a pure passthrough; payload parsing lives in the consumer crate, the same way FONT does.

## [0.32.3] - 2026-06-21

### Added

- **Multi-representation font bundles** — one `.mirx` can hold several FONT chunks (e.g. a 10px and 12px pixel table plus a 24px SDF). `MultiFontProvider` parses them all and routes each glyph lookup by size through `select_font_chunk`: a pixel table while the request fits the largest baked size, the resizable SDF beyond it. To the caller it stays one `Font` with a size knob; the sub-tables are an enum (no per-representation heap allocation).
- **`gen-mirx bundle a.mirx b.mirx --out c.mirx`** merges single-font atlases into one bundle. Since every FONT payload already carries its `FontChunkHeader` prefix, the merge is a pure container join — no re-rasterization.
- **mirx multi-chunk writer** — `encode_chunks` writes several chunks into one file; `ChunkFile::chunk_payloads` enumerates every payload of a type so a reader can pick among same-typed chunks.
- A `multi_font` gallery demo lays a row of glyphs at ascending sizes from a single bundle, showing the pixel→SDF handoff per glyph.

## [0.32.2] - 2026-06-21

### Added

- **Grayscale / pixel-font rendering** — `GlyphKind::Grayscale` carries a pre-rasterized coverage bitmap (`bpp` bits per pixel, MSB-first, `w × h` row-major) where the stored value is the alpha directly. No distance math or resampling, so it stays crisp for fixed-size small text where an SDF undersamples thin stems. The software label path blits it through `read_packed`, and the glyph cell carries a baked baseline so it lands on the integer pixel grid.
- **`GrayFontProvider`** reads a coverage atlas from a `Grayscale`-kind `FontChunkHeader` payload, sharing the SDF atlas header and metric layout and borrowing the packed coverage from the `&'static` slice.
- **`gen-mirx font --format gray`** bakes a coverage table at 1/2/4/8 bpp (1-bit suits crisp pixel fonts); `FontChunkKind` now distinguishes grayscale from SDF by the prefix, and the SDF reader rejects a non-SDF prefix instead of misparsing it.
- An `atlas_font` gallery demo renders three lines — 10px and 12px 1-bit pixel tables plus a 24px SDF — side by side, and a render byte-hash regression gate covers the coverage blit path.

## [0.32.1] - 2026-06-20

### Added

- **SDF text rendering** — `GlyphKind::Sdf` carries a signed-distance atlas slice; the software label path bilinear-samples it and turns the distance into one-pixel-wide anti-aliased coverage. One source atlas resamples to any target size, so a larger `Font.size` grows the glyph smoothly without re-baking. `SdfFontProvider` reads an atlas from a `chunk_type::FONT` payload behind a `FontChunkHeader` prefix (kind / format / source size), borrowing the distance buffer straight from the `&'static` slice so it stays in flash.
- **`cargo xtask gen-mirx font`** — bakes an SDF atlas from a TTF/OTF and a charset: rasterizes each outline with a non-zero scanline fill, runs a Euclidean distance transform clamped to `spread`, and quantizes against that spread so the encoder is the exact inverse of the runtime decoder.
- **UTF-8 label decoding** — the label path decodes its byte stream as UTF-8 so a multi-byte CJK sequence maps to one codepoint; invalid bytes fall back to U+FFFD.
- **`FontProvider::glyph` takes a `requested_size`** so a provider can pick a representation by size; single-table providers ignore it.
- A `sdf_zoom` gallery demo sweeps `Font.size` to grow text from a single 24px atlas, plus off-screen SDF snapshot tools and a render byte-hash regression gate.

## [0.32.0] - 2026-06-18

### Added

- **`GlyphKind`** — `Glyph` carries a rasterization-scheme tag the renderer matches on instead of assuming a single bitmap path. `Mono` (8x8 bitmap rows, MSB-first) is the rendering variant; the enum is `#[non_exhaustive]` so further schemes stay non-breaking.
- **`FillRule`** — `scanline_fill` takes an explicit `EvenOdd` / `NonZero` winding rule instead of hard-coding even-odd, the control glyph outlines and overlapping subpaths need.
- **`FontToken` in the prelude** — application code writes `font: FontToken::Heading` without reaching for `render::font`; a `font_token` gallery demo exercises the lookup.

### Changed

- **Fonts resolve through `FontManager`** (a `ResourceManager<Font>`) keyed by a `FontToken` cache string, sharing the per-key LRU, lazy factories, and two-stage probe images already use. The token threads through `Style`, the label draw command, the builder, and every backend (sw, sdl_gpu, web_canvas, wgpu). `FontBackend::Custom` holds an `Rc` so `Font` is `Clone`; the manager's fallback is the bundled 8x8 bitmap, so an unregistered token never leaves a widget without a font.

## [0.31.0] - 2026-06-18

src/ collapses from 18 top-level directories to 9 — `types` / `ecs` /
`anim` / `core` / `render` / `ui` / `input` / `surface` / `app`, plus
the optional `gallery` feature. `mirui::prelude` becomes tiered so
the common path stays short while less common surfaces have their
own glob.

### Changed

- **Module layout** (breaking) — `draw` → `render` (with concrete
  backends under `render::backends/` and `wgpu_render` losing its
  redundant suffix); `widget` → `ui`, `components` → `ui::widgets`,
  `layout` → `ui::layout`; `cache` / `resource` / `perf` / `timer` /
  `state` → `core/`, with `state` renamed to `reactive` to match its
  actual contents (Signal / Computed / Effect); `event` + `feedback`
  → `input/`; `app.rs` + `plugin.rs` + `plugins/` → `app/`.
  `surface/` is unchanged.
- **`prelude` is tiered** — `prelude::*` keeps the application-code
  surface and now also exports `Surface`, `RendererFactory`,
  `MonoClock`, `Component`, `IntoBundle`, `Signal` / `Effect` /
  `Computed`, and the `animate` / `system` / `timer` / `trace_fn` /
  `trace_span` macros. Three sub-preludes carry the rarer surfaces:
  - `prelude::backend` — `Surface`, `FramebufferAccess`,
    `SwRendererFactory`, `ColorFormat`, `Texture`, `InputEvent`.
  - `prelude::plugin` — `Plugin`, `FpsSummaryPlugin`,
    `InputFeedbackPlugin`, `FrameStats` / `FrameTimings`, `System` /
    `SystemScheduler` / `SystemSlot`, and the `perf` namespace.
  - `prelude::draw` — `Canvas`, `DrawCommand`, `Renderer`, `Path`,
    `View` / `ViewCtx` / `ViewRegistry`.
- **`StdInstantClockPlugin` is reachable on its own path**
  (`mirui::app::plugins::StdInstantClockPlugin`) and is deliberately
  not in any prelude, so the prelude itself stays unconditional.
- **Internal `core` module shadows `std::core`** — first-party code
  refers to the standard library through `::core::cell::RefCell`
  (with the leading `::`); `crate::core::*` is the local module path.
- **`RendererFactory`** moves from `app::RendererFactory` to
  `render::factory::RendererFactory`. `app::RendererFactory`
  re-exports it.

### Removed

- `mirui::draw`, `mirui::widget`, `mirui::components`, `mirui::layout`,
  `mirui::cache`, `mirui::resource`, `mirui::perf`, `mirui::timer`,
  `mirui::state`, `mirui::event`, `mirui::feedback`, `mirui::plugin`,
  `mirui::plugins` are gone. Use the new paths.

## [0.30.0] - 2026-06-17

A token-based image resource system lands. `Image` widgets reference
textures by `&str` token and `ImageResourcesPlugin` resolves them through
a `ResourceManager<Texture<'static>>`; the manager backs into the same
generic cache the offscreen pool uses, so user code can register static
textures, MIRX byte blobs, or custom loaders behind one API. Companion
binary format `mirx` gets its first reader/writer pair (FLAT and CHUNK
layouts, IEEE CRC32 header guard) and is published as a sibling crate so
host tools can share the on-disk schema.

The hot path is allocator-free on a cache hit: cached values are
`Rc<Texture>`, lookups query the index by borrowed `&str` (no `Cow::Owned`
roundtrip), and World maps switch from foldhash to FxHash for cheaper
TypeId hashing. Adds finer `trace_span!` landmarks around image render
and cache acquire so a Perfetto profile reads the per-Image fanout
without re-instrumenting.

### Added

- **`mirx` crate** — sibling workspace member shipping the binary image
  format mirui consumes via `Texture::from_mirx`. FLAT layout for a
  single image, CHUNK layout for multi-image archives. IEEE CRC32 over
  the file header rejects truncation and bit-flips; the inner image
  header validates reserved bytes, dimension overflow, and `extra <= main`
  data sizing. Zero-copy: parsed `data`/`extra` slices borrow the input.
- **`ResourceManager<T>`** — generic resource store backed by an
  `LruCache<Cow<'static,str>, Rc<T>>` plus a probe sidecar for cheap
  metadata-only queries. Builder API (`with_static` / `with_factory` /
  `with_loader` / `with_probes`) keeps the store inert when not used.
- **`ImageResourcesPlugin`** — installs a `ResourceManager<Texture<'static>>`
  into the World with a 256 KiB value budget, 1024-entry probe budget,
  a magenta-on-black checkerboard fallback for missing tokens, and a
  built-in `"thumbs_up"` registration. `::empty()` opts out of the
  built-in asset.
- **`Image::new(token)` token API** — `Image` holds a
  `Cow<'static, str>` source token; `image_render` resolves through
  `ResourceManager` so widgets render the current asset for that token
  without compile-time pinning.
- **`Loader<T>` trait + `MirxLoader<F>`** — loaders return `NotMine` to
  let the manager keep walking the chain or `Failed(&'static str)` to
  hard-fail. `Fn(&str) -> Result<T, LoadError>` is a blanket `Loader<T>`,
  so simple registrations can be plain closures. `MirxLoader` wraps a
  fetch closure that maps tokens to `&'static [u8]` mirx bytes.
- **`add_mirx_bytes(token, bytes)`** — sugar for the common case:
  registers a probe (eager) and a value factory (lazy) for one mirx blob.
- **`HasProbe` trait** — opt-in cheap-metadata projection so layout
  systems can read pixel dimensions without decoding the value.
- **Perf tooling** — `gallery/examples/tools/perf_bench` reports
  per-stage wall time for image-heavy / image-light / no-image scenes;
  `trace_span!` landmarks added on the image render and cache acquire
  paths so chrome-trace dumps surface the per-Image fanout directly.

### Changed

- **`Lookup::get` / `Lookup::remove` accept borrowed key types**
  (breaking) — the trait methods are now generic over `Q` where
  `K: Borrow<Q>` and `Q: Hash + Eq + ?Sized`. `Cache::acquire` /
  `Cache::drop` / `WithFactory::acquire` propagate the borrow form, so a
  `LruCache<Cow<'static,str>, V>` can be queried with `&str` directly.
  `Cache::evict_one` and the `Entry`/`VacantEntry::insert` helpers gain
  a `K: Hash + Eq` requirement to support the new index API.
- **World maps use `FxBuildHasher`** — `World::storages` and
  `World::resources` are `HashMap<TypeId, _, FxBuildHasher>`. TypeId
  hashing on the per-entity render walk gets noticeably cheaper on
  architectures without fast 64-bit ops.
- **Resource cache stores `Rc<T>`** — values cache holds `Rc<T>`, so a
  cache hit is a refcount bump instead of a struct memcpy + fresh
  `Rc::new` allocation. `HasSize` is implemented for `Rc<T>` by
  delegation; the cache budget tracks the inner `T` size.
- **`MirrorOf` accepts a primary attribute** — `ui!` lets `MirrorOf`
  take a positional `source` argument like `Text`/`Image` already do.
- **`effect_glass` rewrite** — the demo's slide phase clock is now an
  `animate!(GlassX, Tween::…)` component instead of a hand-rolled system
  + per-entity phase struct. The slide range derives from the canvas
  width as it always should have.

### Removed

- **`OrdLookup` / `LruBTreeCache`** (breaking) — the `BTreeMap`-backed
  Lookup impl had no internal callers and could not unify its `Q: Ord`
  query bound with the new `Q: Hash + Eq` trait method shape. Use
  `LruCache` (HashLookup) or `LruLinearCache` (LinearLookup) instead.

## [0.29.3] - 2026-06-14

### Fixed

- **Business-event handlers can capture state** — `on Toggled` / `on ValueChanged` and the other widget business events stored a bare function pointer, so a handler body could not capture a `Signal`. Switch / Checkbox / Slider / ProgressBar / TabBar handlers now hold a `BusinessCallback` (function pointer or capturing closure), and a `ui!` handler body is emitted as a closure.
- **Reactive `text` works on `Text` and component widgets** — a reactive `text` (`Text (${ … })`) was consumed by the static text path before the reactive check, so it showed the initial value and never updated. The reactive check now runs first, and the text component is seeded before the reactive effect's first run so the initial value is not clobbered by the empty default.

## [0.29.2] - 2026-06-14

### Added

- **Keyed reactive `walk`** — `walk $items with x by x.id { … }` reconciles list rows by key instead of by position. When the list reorders, a row keeps its entity (and any per-widget state) and just moves, rather than being rebuilt in place; vanished keys are despawned and new keys are built. Rows are matched by key equality. A `walk` without the `by` clause keeps the existing index-based behaviour. Requires xrune 1.9.

## [0.29.1] - 2026-06-14

### Fixed

- **Cross-compiles on no-atomic targets again** — a cycle-warning stub used `AtomicBool::swap`, which `riscv32imc-unknown-none-elf` (RV32IMC, no atomic extension) does not provide, breaking the build on such targets. The stub was never wired up and is removed; a future log facade can reintroduce the warning without an atomic read-modify-write.

## [0.29.0] - 2026-06-14

A reactive state layer lands: signals, computed values, and effects drive
widget attributes and structure declaratively from the `ui!` macro. A `$`
sigil marks a value or control-flow head as reactive; when the signals it
reads change, the bound attribute updates and `if` / `match` / `walk`
re-evaluate in place. Six State demos showcase the layer, plus a Conway's
Game of Life demo.

### Added

- **Reactive primitives** — `Signal<T>` holds state with subscription tracking; `Computed<T>` derives a value lazily and recomputes only when its inputs change; `Effect` re-runs a closure when the signals it read change. `flush_signal_dirty` drains the dirty set once per frame.
- **Reactive attributes** — an attribute value prefixed with `$` binds through a per-widget effect: `text: $signal` reads and formats on change, `bg_color: ${ pick(state.get()) }` runs a block. Supported on `text`, `bg_color`, `text_color`, `width`, `height`.
- **Reactive control flow** — `if $cond { … }` / `elif` / `else`, `match $expr { … }`, and `walk $items with x { … }` rebuild their subtree when the head's signals change. `if`/`match` swap a single-root branch in place; `walk` reconciles its rows by index — new tail rows are built and appended, dropped tail rows are despawned, surviving rows keep their entity and position.
- **`if` / `elif` / `else` in `ui!`** — conditional branches gain an `elif <cond>` chain (a single keyword) and a terminal `else`.
- **State demos** — reactive counter, computed, effect, form, todo, and a scrollable list that walks a `Vec` of structs; each runs in the web gallery and on the desktop backends.
- **Conway's Game of Life demo** — a per-cell grid stepped by a branchless update, rendered through theme tokens.
- **`despawn_subtree`** — recursively despawns an entity and its descendants, unlinking from the parent's `Children`, clearing id maps, and marking the vacated region dirty.

### Changed

- **`GestureHandler.on_gesture` is a `GestureCallback`** (breaking) — the field changed from a bare `fn(&mut World, Entity, &GestureEvent) -> bool` to a `GestureCallback` enum so handlers can be plain function pointers or closures that capture state. Construct with `GestureHandler::from_fn(f)` for a function pointer; the `ui!` `on` clause builds a capturing closure. Code that set `on_gesture` to a `fn` directly must switch to `from_fn`.

## [0.28.3] - 2026-06-11

The web gallery becomes an interactive showcase: each demo's source is
shown beside the canvas with a focus view and copy button, the canvas
stage is drag-resizable, demos switch in place without a page reload,
the source panel is a slide-out drawer, and a topbar toggle switches the
page and the running app between light and dark together (following
`prefers-color-scheme` on load). Every demo adapts to the live canvas
size at runtime. Alongside, four runtime correctness fixes for resize and
backgrounded-tab behaviour.

### Added

- **Demo source view** — `demo_source(slug)` / `demo_source_focus(slug)` expose each demo's `.rs` text; the page renders it with a hand-rolled Rust highlighter, a copy button, and an eye toggle between the focused `ui!` region (delimited by `//~focus` markers, dedented) and the full file.
- **Resizable canvas stage** — a corner drag-ring resizes the canvas; the surface re-reads the size each frame and re-lays-out. A reset control restores the registered size.
- **In-place demo switching** — `switch_demo(slug)` rebuilds the running app around the same canvas instead of navigating, so sidebar scroll and filter survive; `history.pushState`/`popstate` keep the URL and back/forward in sync. `App::into_backend` reclaims the surface; `Runner::drive_animation_frame` drives a swappable app cell that skips frames during the swap.
- **Light/dark theme toggle** — `set_theme(dark)` switches the running app; the page shell switches in step and the initial mode follows `prefers-color-scheme`.
- **Slide-out source drawer** — the source panel docks as a right-edge handle on desktop and a bottom sheet on narrow screens, as a fixed overlay that never reflows the stage.

### Changed

- **Size-relative demos** — demos adapt to any canvas size: flex demos fill their growing root; absolute-positioned and canvas-render demos recompute geometry each frame from the root's laid-out rect via the new `root_viewport` helper; aspect-locked demos fill while keeping a centred square.
- **Per-frame dt is bounded at the source** — `sync_delta_time_ms` clamps the frame delta to `MAX_FRAME_DT_MS` (100) where it is born, so a stalled clock can no longer hand the motion integrators a step large enough to diverge the semi-implicit Euler update and overflow the fixed-point multiply.

### Fixed

- **Widgets track resize** — slider fill, switch knob, and the lazy-list visible window derive from the current `ComputedRect` instead of a size captured at first layout. The slider fill edge meets the knob centre at any track width; the lazy-list row count follows the live height.
- **Pointer coordinates are CSS-space** — the web canvas reads `client_x/y - rect` instead of `offset_x/y`, which diverges from the CSS box after a resize, so taps and drags hit the correct position across the whole widened surface.
- **`DisplayInfo` refreshes each frame** — `App::tick` re-reads the backend size so hover/cursor hit-tests track the live surface instead of the size captured at construction.

## [0.28.2] - 2026-06-10

`World::spawn` now takes a bundle and unfolds it into per-component
inserts; the former no-arg spawn is `World::spawn_empty`. A bundle is any
`#[derive(Component)]` type, a tuple of components, or a widget builder —
`world.spawn(Slider::new(0, 100))`, `world.spawn((Slider::new(0, 100),
Style { .. }))`, and `world.spawn(Slider::build(0, 100).style(..).on_change(h))`
all work, as does `spawn_children` for closure-built subtrees. Each
built-in widget gains a chained `X::build(..)` entry that defers into
`world.spawn`, giving non-macro users the same ergonomics the `ui!` macro
lowers to.

The `ui!` macro and gallery demos move to the modern surface: `Column`/
`Row` widget kinds replace `View(direction: ..)`, widgets spawn as
first-class kinds (`Slider(min:.., max:..)`) instead of
`View(..)[Slider::new(..)]` enchants, and gesture logic uses inline
`on Tap`/`on DragMove`/`on Pinch` clauses (cross-entity handlers reach
their target via `find_by_id`). Childless nodes drop their `{}`.

### Added

- **`IntoBundle` + `World::spawn(bundle)`** — spawns an entity and unfolds the bundle into individual component inserts. `#[derive(Component)]` opts a `'static` type into single-component spawning; tuples and widget builders implement `IntoBundle` too. `World::spawn_empty` is the former no-arg spawn.
- **`X::build(..)` widget builders** — every built-in widget (Slider, Switch, Checkbox, Button, ProgressBar, TabBar, TextInput, Image, Text) has a chained builder with `.style()` / per-field setters / `.on_change()` that finalizes via `world.spawn`.
- **`spawn_children`** — builds a subtree through a closure that owns the world's borrow for its duration.
- **`#[derive(Component)]`** — re-exported from the crate root.

### Changed

- **`World::spawn` signature** — was `fn spawn(&mut self) -> Entity`, now `fn spawn<B: IntoBundle>(&mut self, bundle: B) -> Entity`. The no-arg form is `spawn_empty`.
- **Gallery demos** — `View(direction: FlexDirection::Column/Row, ..)` becomes the `Column(..)`/`Row(..)` widget kinds; `View(..)[Widget::new(..)]` enchants become widget-kind nodes; gesture handlers become inline `on` clauses. Childless nodes are formatted without `{}` (xrune-fmt 1.6.0). A `builder_form` demo shows the non-macro spawn path.
- **`Style` is a `Component`** — spawns standalone and inside tuples.

### Tooling

- **`xrune-fmt` check covers `src/gallery/demos`** — `cargo xtask ci` now formats-checks the demo modules, not just examples.

## [0.28.1] - 2026-06-09

`App::spawn_root()` creates the root widget, applies a default
fill-viewport style (`grow: Fixed::ONE`, `ColorToken::Surface`,
`FlexDirection::Column`), and registers it via `set_root` in one call,
returning a `RootBuilder` whose chainable `.bg_color()` / `.layout()`
override the defaults. Gallery demo bodies no longer patch the
caller-supplied parent's `Style` — root styling now lives at the spawn
site.

The web gallery builds and serves with [trunk](https://trunkrs.dev):
a `<link data-trunk rel="rust">` plus `Trunk.toml` replace the manual
`wasm-bindgen` + `python -m http.server` steps, and `register_demos!`
generates the sidebar and routes from one table covering all 46 demos.

### Added

- **`App::spawn_root() -> RootBuilder`** — spawns the root, applies a default fill-viewport style, and registers it via `set_root`. `RootBuilder` chains `.bg_color()` / `.layout()` to override defaults; `.id()` finalizes. Available on `no_std`.

### Changed

- **Gallery demo bodies** — `build_widgets` no longer sets the root's `Style`; callers obtain a styled root from `App::spawn_root()`. Demos that previously hand-built children with `WidgetBuilder` + manual `Parent`/`Children` wiring (app_demo, click, rounded, text, image) are rewritten as pure `ui!` trees.

### Fixed

- **Button releases `Tap` / `DragEnd` to user handlers** — `button`'s internal gesture handler returned `true` on `Tap`/`DragEnd`, which stopped bubble dispatch and prevented a user-attached `GestureHandler` from ever firing. It now returns `false` so user handlers run; the `pressed` state toggle and `Dirty` insert still happen.
- **`web-canvas` no longer panics on offscreen effects** — `WebCanvasRenderer` now overrides `sample_target_region` / `modify_target_region` to return `None` / `false` instead of inheriting the default `unimplemented!()` panic. `BackgroundBlur` / `MirrorOf` / `TemporalMix` degrade gracefully on the web backend rather than freezing the frame loop.

### Internal

- `gallery-web` migrated to trunk: `index.html` carries `data-trunk rel="rust"` with `--all-features` wired into `data-wasm-opt-params` (rustc emits bulk-memory ops for wasm32 that binaryen validates against only when told). `Trunk.toml` pins dist/serve/watch. `cargo xtask wasm-build` shells out to `trunk build --release`; new `cargo xtask web-serve` runs `trunk serve`.
- `register_demos!` macro in `gallery/src/lib.rs` emits a `DEMOS` table (slug / label / category / size / setup fn) plus `lookup_demo` and a wasm-bindgen `nav_html()`; the web sidebar groups all 46 demos by category.

## [0.28.0] - 2026-06-09

In-place demo body layout and an `effect_glass` companion to
`effect_panels`.

### Changed

- **Demo body contract (BREAKING)** — `mirui::gallery::demos::*::build_widgets` signs as `(world, parent[, ...])` and returns `()`; mutates `parent.Style` in place. `setup_app(app, parent)` returns `()`.
- **`mirui::gallery::demos::effect` (BREAKING)** — renamed to `effect_panels`.

### Added

- **`mirui::gallery::demos::effect_glass`** — `MirrorOf` + animated `BackgroundBlur` over a 4-tile grid (128×128 viewport).
- **`gallery/examples/effect_glass_demo.rs`** — desktop runner for `effect_glass`.

### Removed

- **`mirui::gallery::demos::attach_to_parent`** — no callers after the demo body contract change.

### Internal

- `gallery/web/src/lib.rs` rewired to `setup_app(app, parent)`.
- `gallery/src/lib.rs` re-exports `mirui` plus `ActiveSurface` / `ActiveFactory`.
- `tests/gallery_demos.rs` covers `effect_panels` and `effect_glass` smoke tests.
- `tests/gallery_demo_render_snapshot.rs` renders 41 demos and asserts ≥ 3 distinct quantized colours per frame; four demos carry `#[ignore]` because their first frame depends on multi-frame state evolution.
- Six `unused import` warnings under `no_std` builds resolved by gating `Theme`, `ease`, `SimAction` / `SimTimeline` / `sim_timeline_system`, and `alloc::vec` behind `#[cfg(feature = "std")]`.

## [0.27.5] - 2026-06-08

`mirui::gallery` ships behind a new opt-in `gallery` feature: 40 demo
bodies live as `pub fn build_widgets(world, parent) -> Entity` plus an
optional `setup_app(app, parent) -> Entity` that brings the matching
plugins, themes, and SimTimelines. Any backend — desktop SDL, the
Linux fbdev / DRM paths, or the bare-metal ESP32-C3 build — can mount
the same demo widget tree by calling `setup_app`.

`on` body return semantics gain explicit shapes through a new
`HandlerReturn` trait: a body ending in `()` defaults to Prevent, a
trailing `bool` keeps the existing convention, and the new
`BubbleControl::{Prevent, Allow}` enum names the choice. The
underlying handler context aggregates `world` / `entity` / `event`
into a single `HandlerCtx<'a, E>` so handler bodies access fields
through `ctx.world`, `ctx.entity`, `ctx.event`. `on EventKind(cb)`
callback-form receives `&mut HandlerCtx<E>` accordingly.

### Added

- **`mirui::gallery` module + `gallery` cargo feature** — gated re-export of 40 widget-tree demos under `mirui::gallery::demos::*`. Each demo carries a build_widgets signature usable in `no_std` plus a `setup_app` helper available under `feature = "std"`.
- **`mirui::event::HandlerCtx<'a, E>`** — a `&mut World`, `Entity`, and `&E` aggregate that `on` body and callback handlers receive instead of three separate parameters.
- **`mirui::event::HandlerReturn` trait** — implemented for `()` (returns Prevent), `bool` (current Prevent / Allow convention), and the new `BubbleControl` enum.
- **`mirui::event::BubbleControl::{Prevent, Allow}`** — a named enum for `on` body returns; equivalent to returning `true` / `false` but reads at the call site.
- **`gallery/examples/backends/` and `gallery/examples/tools/`** — backend-specific demos (`compose_backend`, `linux_drm`, `linux_fb`, `sdl_gpu`, `sdl_smoke`, `wgpu_smoke`, `compose_backend_dsl`) and developer tooling (`perf_bench`, `perf_collect`, snapshot regressions, `widget_demo`, `zorder_baseline`, `hello_sdl`, `sim_input_demo`, `layout_demo`) move to subdirectories with explicit `[[example]]` entries in `gallery/Cargo.toml`.
- **`tests/gallery_demos.rs`** — 38 demos under one aggregate smoke plus dedicated `custom_view_demo_smoke` and `widgets_demo_smoke` for the registry-aware and viewport-aware paths.

### Changed

- **`on` body context aggregation (BREAKING)** — `__world`, `__entity`, `__event` identifiers are gone. Handler bodies access state through `ctx.world`, `ctx.entity`, `ctx.event` instead.
- **`on EventKind(cb)` callback-form signature (BREAKING)** — callbacks take `&mut HandlerCtx<E>` and return a `HandlerReturn`-compatible value, replacing the previous `(world, entity, event)` triple.
- **`gallery/src/demos/` directory removed** — every demo body that used to live there now resides at `mirui::gallery::demos::xxx`. The `gallery::run` runner stays in `gallery/src/lib.rs`; demos are imported from the mirui crate. `linux_fb_demo` and `linux_drm_demo` route through `mirui::gallery::demos::hello::setup_app`.
- **`xtask cmd_lint`** — `xrune-fmt --check` walks `gallery/examples/` recursively so files under `backends/` and `tools/` stay in the format gate.

### Internal

- Demo bodies kept `no_std` + `alloc`-friendly: `setup_app` is `cfg(feature = "std")`, `build_widgets` is not. `widgets::build_widgets` takes `(world, parent, view_w, view_h)` so the host backend's display size flows through without a `Setup` parameter.
- `gallery/Cargo.toml` enables `mirui` features `["quad-aa", "gallery"]` so every cargo example sees the demos module.
- xrune dependency stays at `1.5.2`.

## [0.27.4] - 2026-06-08

`TabBar` joins the dual-channel pattern with `SelectionChanged` business events; `Button` and `TextInput` move their internal handlers off the user `GestureHandler` slot. `ui!` `on EventKind` accepts a callback-form (`on Tap(cb)` / `on Tap(2, cb)`) so handlers can stay one line when there's no inline body.

### Added

- **`TabBarEvent::SelectionChanged { new: u8, old: u8 }`** + `TabBarHandler` — fires from `tabbar_handler` after a Tap moves `selected`. Same-tab re-tap doesn't emit. Indicator tween starts from the handler itself; `tab_pages_system` keeps a `detect_programmatic_selection_changes` pass for callers that mutate `TabBar.selected` directly.
- **`ui! { TabBar (...) on SelectionChanged { ... } {} }`** — handler bodies see `new` and `old` auto-destructured from the variant. Qualified `on TabBar::SelectionChanged` works too.
- **Callback-form `on EventKind(cb)`** — the trailing arg in `on EventKind(args, cb)` may be a callable expression instead of a `{ ... }` body. Combinations: `on Tap(cb)` (bare callback), `on Tap(2, cb)` (count=2 callback). Body-form and callback-form coexist on the same widget.
- **`gallery/examples/tabbar_selection_demo.rs`** — typed-widget TabBar with on SelectionChanged callback updating a live label.

### Changed

- **`Button` and `TextInput` move to `View::with_internal_gesture`** — `button_handler` and `textinput_gesture_handler` no longer install a user-facing `GestureHandler` component. A user that attaches their own `GestureHandler` on these widgets no longer overwrites the press / focus-on-tap behaviour. `text_input_attach` still installs `Focusable` and `KeyHandler` on the focus channel.
- **TabBar internal handler moves to `View::with_internal_gesture`** — same pattern as Slider / Switch / Checkbox / ProgressBar in v0.27.2 / v0.27.3.

### Internal

- xrune dependency: `1.5.2` (1.5.0 yanked previously). `DsOn.body` is `Option<syn::Block>` to support callback-form parsing; the macro side handles the optional body.

## [0.27.3] - 2026-06-08

`Switch`, `Checkbox`, and `ProgressBar` join Slider on the dual-channel
gesture path. `on Toggled { ... }` and `on ValueChanged { ... }` route
through dedicated handler components (`SwitchHandler`, `CheckboxHandler`,
`ProgressBarHandler`) instead of the generic `GestureHandler`.

### Added

- **`SwitchEvent::Toggled { now }`** + `SwitchHandler` — fires after `switch_handler` flips `Switch.on`.
- **`CheckboxEvent::Toggled { now }`** + `CheckboxHandler` — fires after `checkbox_handler` flips `Checkbox.checked`.
- **`ProgressBarEvent::ValueChanged { new: f32, old: f32 }`** + `ProgressBarHandler` — fires when a Tap or DragMove moves `ProgressBar.value` (only when the new value differs from the old).
- **`ui! { Switch (...) on Toggled { ... } {} }`** and the same for Checkbox / ProgressBar — `now`, `new`, `old` auto-destructured into the body's scope. Qualified forms (`on Switch::Toggled` etc.) work too.
- **`gallery/examples/toggle_demo.rs`** — Switch + Checkbox in modifier-chain form with shared stats resource and live label.

### Changed

- **`switch_handler`, `checkbox_handler`, `progress_bar_handler`** moved to `View::with_internal_gesture`. A user `world.insert(entity, GestureHandler { ... })` on these components no longer overwrites the toggle / value-update behaviour.

## [0.27.2] - 2026-06-07

`Slider` gets a business-event channel: `on ValueChanged { ... }`,
`on DragStarted { ... }`, `on DragEnded { ... }` route through the new
`SliderHandler` instead of `GestureHandler`. A user-attached
`GestureHandler` on the same Slider entity no longer replaces the
slider's internal drag/tap behaviour, thanks to a dual-channel
`bubble_dispatch`.

### Added

- **`View::with_internal_gesture(fn)`** — register a component-internal gesture handler. `bubble_dispatch_at` walks each entity through the View-registered internal channel first, then the user `GestureHandler`. Internal handlers that return `true` consume the event; `false` lets the user handler on the same entity also see it.
- **`SliderEvent` enum** — `ValueChanged { new, old }`, `DragStarted`, `DragEnded`. Bound to the `SliderHandler` component.
- **`SliderHandler { on_event: fn(&mut World, Entity, &SliderEvent) -> bool }`** — user-attached component that receives slider business events.
- **`ui! { Slider (...) on ValueChanged { ... } {} }`** — handler bodies see `new` and `old` auto-destructured from the variant. `on Slider::ValueChanged` qualified form is also accepted.
- **`gallery/examples/slider_value_changed_demo.rs`** — typed-widget Slider with all three business events wired to a label that reports the live value, change count, and drag transitions.

### Changed

- **`Slider` no longer attaches a `GestureHandler`** — `slider_handler` lives on the View's internal gesture channel. A user that previously attached a `GestureHandler` on a Slider entity to override the drag behaviour will see both run now (internal first; user handler only fires if internal returns `false`). The `slider_attach` fn is kept as a placeholder for future motion seeding.
- **`mirui-macros` widget+EventKind table** — `FIRST_PARTY_BUSINESS_EVENTS` registers `(widget, event)` pairs that route `on EventKind` clauses to a business handler. Slider's three events populate the table; the dispatch fn synthesis splits handlers across the gesture channel and the business channel.

## [0.27.1] - 2026-06-07

`ui!` widgets accept `on EventKind { body }` for inline gesture handlers, with two unambiguous positions: between attrs and children body (Form C), or as a modifier chain after the widget (Form B). The seven `GestureEvent` variants are routed by name; multi-tap is supported on `Tap` via a new `MultiTapTracker` resource with a 300ms window.

### Added

- **`Widget() on EventKind { body } { children }`** (Form C, inline) — `on` lives between attrs and children body. Multiple `on` clauses stack on the same widget.
- **`Widget() {} on EventKind { body }`** (Form B, modifier chain) — `on` follows a fully-parsed widget. Inside a nested body, `on` attaches to the nearest preceding sibling widget. Multiple `on` clauses chain.
- **Mixed Form B + Form C on the same widget** — all `on` clauses collect into one dispatch fn, regardless of their position.
- **`on Tap(n)` multi-tap** — `n` ∈ {1, 2, 3} routes by `MultiTapTracker::current_count`. `on Tap` and `on Tap(2)` coexist on the same widget; the dispatch fn picks the matching arm at fire time.
- **`MultiTapTracker` resource** — `bubble_dispatch_at` lazy-inserts the resource on the first Tap. The 300ms window is `MULTI_TAP_WINDOW_MS`. `now_ms == 0` is the "no clock available" sentinel and never accumulates count.
- **`bubble_dispatch_at(world, event, now_ms)`** — clock-aware dispatch; `bubble_dispatch` delegates to it with `now_ms = 0`. The real input loop in `App::run` uses the live monotonic clock.
- **Auto-destructured fields** in handler bodies — `x`, `y`, `dx`, `dy`, `vx`, `vy`, `scale_delta`, `angle`, `target` are all in scope as appropriate for the matched event variant. `__world: &mut World` and `__entity: Entity` are also bound.
- **trybuild fixtures** for ui! diagnostics: `on_form_a_inside_body.rs` (rejects `Widget() { on EventKind {} }` with a clear error), `on_non_tap_with_args.rs`, `on_qualified_path.rs`, `on_unknown_event.rs`.
- **`gallery/examples/on_handlers_demo.rs`** — four colour-coded boxes with `on Tap` / `on Tap(2)` / `on Tap(3)` / `on LongPress` in modifier-chain form, a label above counts each kind.

### Notes

- Bodies default to `true` (consume the event); explicit `return false` lets `bubble_dispatch` keep walking.
- On Component widgets (`Button`, `Slider`, etc.) the user `on EventKind` dispatch fn replaces the component's internal `GestureHandler` — same single-handler ECS semantics that already governed manual `world.insert(GestureHandler { ... })`.
- `on Path::EventKind` qualified form parses but raises a compile error pointing users at the unqualified form. Non-Tap events with parameters (`on LongPress(500)` etc.) compile-error too.

### Internal

- xrune dependency: `1.5.1` (1.5.0 yanked). `DsRune::inscribe_widget` now takes `on_handlers: &[DsOn]` for the on-clauses attached to the widget; `DsRune::inscribe_on` is removed.

## [0.27.0] - 2026-06-07

Typed widget DSL — `ui!` widget names are now first-class component constructors. `Button (...) { Text("Click") }` expands directly into the right `world.insert(__w, Button { ... })` (and inserts a child Text node), no more enchant block boilerplate to wire up the actual widget kind. The whole gallery + esp32c3-animation moves over; lowercase widget names still parse for now (Layout fallback) but are slated for hard rejection in a follow-up.

### Added

- **Typed widget syntax** — capitalised ui! names map to component types:
  - Built-ins: `Button`, `Checkbox`, `Slider`, `Switch`, `ProgressBar`, `TabBar`, `TextInput`, `Image`, `Text`, `LazyList`, `MirrorOf`, `BackgroundBlur`, `TemporalMix`.
  - Reserved layout names `View / Row / Column` stay as pure layout containers; `Row` / `Column` auto-set `FlexDirection`.
  - Anything else capitalised expands the same way and lets rustc check the type — user-defined components opt in by registering a `View` and (typically) impl'ing `Default`.
- **Component widgets accept positional arg for a primary attr** — `Text("hello")`, `Image(&IMG_THUMBS_UP)`. Widgets without a registered primary attr reject positional args at compile time.
- **Named niche slots** — `@name { children }` inside a component widget routes children into a `NicheMap`-registered anchor entity. Components publish a `NicheMap` from their `auto_attach`; ui! resolves the anchor at fill time.
- **`id` references** — `id: "foo"` attr registers a `NamedId` marker on the entity and an entry in the new `IdMap` resource. `id("foo")` (or unquoted `id(foo)`) inside any other attr value expands to a `World::find_by_id` lookup hoisted to the surrounding scope, so a sibling can refer to a marked entity by name.
  - `IdMap` is auto-inserted by `App::new`, available everywhere; `World::find_by_id(&'static str) -> Option<Entity>` is the read API.
- **`match` syntax** — `ui! { match expr { Pat => { children } ... } }` inserts only the winning arm's children. Composable with niche / walk / if.
- **Empty children blocks may be omitted** — `Image (texture: &IMG)` (no `{}`) parses as a Widget with no children. `if` / `walk` / `@niche` / `match` still require their bodies.
- **Multi-attr root header is multi-line and accepts trailing commas** — `:( parent: root, world: w, :)` and the existing newline form both parse; mashing them onto a single line errors out at parse time.
- **Off-screen renderer tests** — new `tests/typed_widget_visual.rs`, `tests/theme_swap_visual.rs`, `tests/typed_widget.rs`, `tests/niche.rs`, `tests/match_syntax.rs`, plus `gallery/examples/theme_swap_snapshot.rs` for ad-hoc PPM/PNG dumps.
- **trybuild fixtures** for ui! diagnostics: `unknown_attr_typo`, `id_must_be_string`, `root_header_oneline`, `positional_on_unsupported`, `button_no_text_attr`.

### Fixed

- **`App::render` now wraps its full-screen flush in `begin_flush` / `end_flush`** — previously the first frame after `App::run` only called `Surface::flush`, which on SDL leaves `pending_present` pinned without calling `canvas.copy + canvas.present`. Standalone SDL demos that didn't pull in `InputFeedbackPlugin` (which keeps the dirty path firing every frame) showed a black window until the user moused over a widget. The `App::render_dirty` non-empty branch had the right wrapper already; this brings the full-render path in line.
- Fuzzy hint for unknown ui! attrs — typing `txt:` now suggests `text:` via Levenshtein-2 lookup against the known attr list.

### Changed

- **`Button` no longer accepts `text:` attr** — the label belongs in a child Text node now: `Button (...) { Text("Click") }`. The legacy `text:` writes the string into `WidgetBuilder::text` on Layout-kind widgets only; on Component widgets it routes to the struct's `text` field, which Button doesn't have, so the old form fails to compile with a clear error.
- **`Text` is a tuple struct** (`Text(Vec<u8>)`); the macro special-cases `Text(text: "x")` and `Text("x")` to emit `Text(b"x".to_vec())` instead of named-struct init.
- **`TextInput`'s `text_color` / `placeholder_color` / `cursor_color` / `focus_border_color` route to the struct field**, not the WidgetBuilder, when the widget is a TextInput.
- **`Slider` and `TabBar` gain `Default` impls** so the macro's `..Default::default()` spread can fill in unset fields. Defaults are sentinels (`Slider` → `(0..1)`, `TabBar` → `count: 0`); always overridden in practice by the call site.
- `parse_attrs` returns a `ParsedAttrs` struct rather than a tuple (avoids clippy `type_complexity`).

### BREAKING

- Demos that wrote `dark_btn (...) [Button::new()...]` must rewrite to `Button (...) [...] { Text("...") }`. The codemod that ran during this development cycle handled the gallery + mirui-examples sweep; user code on the legacy syntax keeps compiling on the lowercase Layout fallback path until a later release tightens that.
- xrune's `DsAttr.name` becomes `Option<syn::Ident>` (positional args have `name = None`). Every `DsRune` impl gains `inscribe_niche` and `inscribe_match`. xrune workspace depends on `xrune = "1.4"` (see xrune CHANGELOG).
- `mirui-macros` Cargo.toml requires `syn` with `visit-mut` feature.

## [0.26.1] - 2026-06-05

Apache NuttX RTOS backend — `feature = "nuttx"` runs mirui against `/dev/fbN` framebuffer + `/dev/inputN` touchscreen + optional `/dev/kbdN` keyboard, verified on ESP32-C3 (ST7735 SPI LCD) and qemu virtio-gpu. The framebuffer pointer comes straight from `FBIOGET_PLANEINFO` with no mmap. `PointerState` and the DPI scale heuristic are shared with the Linux backends via a small cross-platform refactor.

### Added

- **`feature = "nuttx"`** — opt-in NuttX backend on `libc` 0.2, gated on `target_os = "nuttx"`. `NuttxFbSurface::open(NuttxConfig)` wires the framebuffer, touchscreen, optional keyboard, and a SIGTERM/SIGINT quit handler.
  - Framebuffer via `FBIOGET_VIDEOINFO` / `FBIOGET_PLANEINFO` (direct pointer, RGB565 / RGB888 / BGRA8888 / RGBA8888).
  - `NuttxConfig::use_paninfo` controls per-frame `FBIOPAN_DISPLAY`; `None` auto-detects (virtio-gpu / DRM-style fb pan, SPI LCD doesn't).
  - Multi-touch via the shared `PointerState`; optional `/dev/kbdN` keyboard mapping X11 keysyms.
  - Diagnostics go through NuttX `syslog(3)` (libstd's stderr blocks on USB-Serial/JTAG consoles).
  - `NuttxConfig`: `fb_path`, `touch_path`, `keyboard_path`, `display_index`, `overscan_inset_percent`, `scale`, `use_paninfo`.
- **NuttX target CI gate** — compiles the `nuttx` feature for `riscv32imac-unknown-nuttx-elf`.

### Fixed

- `framebuffer()` view extents are validated against `fblen` at open, so an overscan offset can't build an out-of-bounds slice.
- `flush` clamps rect endpoints to display bounds instead of only the width/height.

### Changed

- **`PointerState` + `InputAxis`** moved to a cross-platform `surface/input_state.rs` (and the DPI heuristic to `surface/scale.rs`) so the NuttX backend reuses them verbatim.

## [0.26.0] - 2026-06-03

Linux DRM/KMS backend — `feature = "linux-drm"` runs mirui directly against `/dev/dri/cardN` with a connector + CRTC + N dumb buffers, page-flipping via legacy `drmModePageFlip` on every `frame_end`. Companion N-buffer dirty mirror in core: `Surface` exposes multiple framebuffer slots and mirui copies each frame's dirty rects + scroll shifts into the inactive slots so the next rotation finds them ready. A handful of fixes ride along — `hit_test` no longer routes taps through scrolled-off rows, the cursor leaves no smear on a scrolled overlay, and `SimAction::drag` emits at least one `PointerMove` on low-tick-rate hosts.

### Added

- **`feature = "linux-drm"`** — opt-in DRM/KMS backend on `drm` 0.14, `drm-ffi` 0.10, `evdev` 0.13, `libc` 0.2, and `signal-hook` 0.3. Mutually exclusive with `linux-fb` at compile time. Drives the full legacy modeset (`acquire_master_lock` → connector + mode + CRTC selection → dumb buffer × N → `add_framebuffer` → `set_crtc`), mmaps each dumb buffer for the surface's lifetime, shares the evdev pump and DPI scale heuristic with `linux-fb`, and rejects `simpledrm` / `simple-framebuffer` / `efifb` upfront so callers fall through to the fbdev path.
  - **Page-flip + vblank wait** — `advance()` queues a non-blocking `drmModePageFlip` with `PageFlipFlags::EVENT`; `frame_end()` polls the drm fd to drain the event before the next paint. An open-time probe gates the path so old simpledrm-style drivers fall back to `set_crtc` + `wait_vblank`.
  - **Paravirtual scale + dirty notification** — `virtio_gpu` / `vmwgfx` / `qxl` report bogus mm panel sizes; `LinuxDrmConfig::scale = AutoDpi { .. }` is downgraded to `Fixed(1.0)` for those drivers (caller `Fixed(_)` honoured regardless). `flush()` issues `MODE_DIRTYFB` so paravirtual cards sync the dumb buffer to the host (`EOPNOTSUPP` on real hardware is a non-error).
  - **`LinuxDrmConfig`** — `card_path`, `connector_filter` (matches `xrandr` / `kmsprint`-style names like `HDMI-A-1`), `mode` (`Some((w, h))` matches by exact dimensions), `input_path`, `overscan_inset_percent`, `scale`, `buffer_count` (default 2).
- **N-buffer dirty mirror core** — `Surface::buffer_count()` (default 1, skips the mirror loop). `FramebufferAccess::all_buffers()` returns every slot with idx 0 = active; `FramebufferAccess::advance()` rotates to the next slot. `RendererFactory::mirror_and_advance(backend, plan, transform)` is default no-op; `SwRendererFactory` overrides it to copy each frame's dirty rects + scroll shifts into every inactive slot before rotating. The shared mirror primitives live in `src/surface/mirror.rs`.
- **`Surface::frame_end()`** — per-tick hook after `render` / `render_dirty`, called even on empty frames so vblank-bound backends can wait. Default empty.
- **`ColorFormat::BGRA8888`** — byte 0 = B, byte 3 = A. `LinuxFbSurface::format_from_var` picks it when `var.red.offset > var.blue.offset` (the BGRX layout signal); `LinuxDrmSurface` pins it for `DRM_FORMAT_XRGB8888`. Cross-backend conversions wired through `sdl_gpu` (`PixelFormatEnum::BGRA32`) and the wgpu / web-canvas byte swap. Fast paths in `src/draw/sw/{rect_fill, blit_fast, blend}/` aren't mirrored yet, so BGRA frames go through the slow path; RGB565 panels are unaffected.
- **`gallery::demos::widgets` viewport scaling** — `DemoSize::for_viewport(view_w, view_h)` reads `backend.display_info()` so the demo fills any aspect ratio. `scale = min(w, h) / 128` keys row + tabbar heights to the shorter axis.
- **`gallery/examples/linux_drm_demo.rs`** — runs the shared `hello` scene on the DRM backend.
- **Env var overrides** — `MIRUI_OVERSCAN_INSET=<n>`, `MIRUI_DRM_CARD=/dev/dri/cardN`, `MIRUI_DRM_CONNECTOR=HDMI-A-1`, `MIRUI_DRM_BUFFERS=<n>`, `MIRUI_DRM_MODE=WxH`, `MIRUI_SIM_OFF=1` (skip widgets demo's auto-cycle).

### Fixed

- **`hit_test` no longer routes taps to scrolled-off rows.** A row scrolled past the top of its container had its post-shift rect drift outside the container's layout rect, and last-hit-wins traversal then let it steal taps from siblings outside the scroll — most visible as a `TabBar` above a `LazyList` where the list's first screen kept eating taps that should have hit the tab. `hit_test` now walks the parent chain and rejects any candidate whose probe falls outside an ancestor scroll container's visible viewport.
- **Cursor leaves no smear on a scrolled overlay.** When the cursor moved between frames *and* sat above a scrolling container, the in-place self-blit on the scroll area carried the previous-frame cursor pixels by `(dx, dy)`, leaving a strip the existing overlay-rect repaint didn't cover. The dirty walker now records each out-of-scroll `PrevRect` and a post-walk pass folds `prev ∩ shift.area` translated by the shift back into the dirty bounds.
- **`SimAction::drag` emits at least one `PointerMove` on low-tick-rate hosts.** A 100ms drag on a 16-30ms tick went `action_started=false → true → elapsed ≥ duration` in two iterations and skipped the move branch entirely; the gesture recogniser then classified the result as a `Tap`. `SimTimeline::drag_move_emitted` now gates the final `PointerUp`: if no move ever fired, the catch-up tick clamps `t` to 1.0 and emits the move first.
- **N=2 buffer-role rotation in `LinuxDrmSurface::advance`.** `advance()` was page-flipping the slot mirui *was about to paint* instead of the one it *just finished* painting; the bug was masked on virtio_gpu by paravirtual scanout latency but surfaced as per-frame tearing on real hardware. The rotation now reads `front_idx` before incrementing.
- **`LinuxDrmSurface::open` page_flip probe could hang.** The probe called blocking `receive_events()` without gating on POLLIN, so a driver that returned `Ok` from `page_flip` but never delivered the event parked `open()` forever. Probe now gates on POLLIN and treats poll-timeout as `page_flip_supported = false`.

### Changed

- **`linux-fb` and `linux-drm` are mutually exclusive at compile time.** Both backends drive the same panel — fbdev via mmap on `/dev/fb0`, DRM via master on `/dev/dri/card0`. `compile_error!` fires at lib compile time on Linux when both features are set.

### Internal

- `mirui::surface::linux::input` and `mirui::surface::linux::scale` extracted from `surface.rs` (943 → 227 lines). Both gate on `any(linux-fb, linux-drm)`, so the DRM backend reuses the evdev pump and DPI heuristic verbatim.
- `mirror::blit_region` format / stride / dimensions checks promoted from `debug_assert_eq!` to `assert_eq!` so any backend with mismatched per-slot dimensions panics loudly instead of silently corrupting buffers.
- `SwRendererFactory::mirror_and_advance` runs shift-on-inactives before blit-from-active, matching `render_dirty`'s active-target order; the reverse smears the just-blitted dirty pixels.
- `LinuxDrmSurface::flush` is a no-op when `buffer_count > 1`; `set_crtc` in `advance` is what re-points scanout, so `dirty_framebuffer` on the new active wakes the host on a slot it isn't displaying.
- `App::needs_full_first_frame` — first persistent-path tick on a multi-buffer backend renders the full screen so every inactive slot starts from a known-complete image; cleared afterward.
- `drm-ffi` 0.10 added to the `linux-drm` feature for `wait_vblank`.

## [0.25.3] - 2026-06-01

Experimental Linux fbdev backend — `feature = "linux-fb"` runs mirui directly against `/dev/fb0` and `/dev/input/event*` on Linux, bypassing X11 / Wayland for SBCs and embedded panels. Ships with full input (keyboard / mouse / wheel / SIGINT-as-Quit), auto DPI scale from physical-mm hints, and an opt-in HDMI overscan inset. Two long-standing per-frame allocation leaks in the perf-instrumentation path are also fixed.

### Added

- **`feature = "linux-fb"`** — opt-in Linux backend on `memmap2` 0.9, `evdev` 0.13, `libc` 0.2, and `signal-hook` 0.3. Fbdev resolution and pixel format come from `FBIOGET_VSCREENINFO`; the renderer writes through `&mut self.mmap[..]` directly and respects `line_length` so padded scanlines on driver-aligned panels render correctly.
  - **Input** — USB tablet / touchscreen (`EV_ABS` + multi-touch slot tracking), USB mouse (`EV_REL` accumulated into a clamped cursor position), scroll wheel (`REL_WHEEL` / `REL_HWHEEL` coalesced per `SYN_REPORT`), and a keyboard fd that maps eight editing keys (`KEY_BACKSPACE` / `KEY_LEFT` / `KEY_RETURN` / ...) to mirui's SDL-style codes; unmapped scancodes pass through raw.
  - **Quit signal** — `signal-hook` registers a flag for `SIGINT` / `SIGTERM`; `poll_event` turns the next tick into `InputEvent::Quit` so demos exit cleanly without `SIGKILL`.
  - **Auto DPI scale** — `LinuxConfig::scale` defaults to `ScaleMode::AutoDpi { baseline_dpi: 96 }`. Reads `var.width` / `var.height` (mm), computes panel DPI, divides by `baseline_dpi`, quantises to quarter-steps, and clamps to `[1.0, 4.0]`. Drivers reporting 0 mm (qemu ramfb, EFI fb, simple-framebuffer) fall back to `Fixed::ONE`. `ScaleMode::Fixed(Fixed)` overrides for known-broken drivers.
  - **HDMI overscan inset** — `LinuxConfig::overscan_inset_percent` (capped at 25%) lets `gallery::run` shrink the rendered view symmetrically when an HDMI panel eats the panel's outer rim. `framebuffer()` exposes a sub-slice with `tex.stride = line_length` so the renderer never touches the unsafe border.
- **`gallery::demos::hello`** — minimal LinuxFb-friendly scene (single card + text). Hoisted out of `linux_fb_demo` so other backends can run the same body.
- **`gallery::demos::widgets`** — port of the ESP32-C3 widgets showcase (`LazyList` + `Slider` + `Switch` + `TabBar` + theme cycling) scaled for desktop / fb-class panels.
- **`mirui::plugins::FrameRateCapPlugin`** — sleeps in `post_render` to a target FPS read from `MonoClock`. Native backends in `gallery::run` install it at default 120 Hz (override via `MIRUI_FPS_CAP=<n>`, `0` opts out for benchmarks). Needed because every native backend skips `present` / `flush` on idle frames, which is also where vsync would have waited — the tick loop otherwise runs at 60 000+ fps and tears against the host compositor.
- **`FpsSummary::wall_ns`** — wall-clock span over the reporting window (`MonoClock`-based) so sinks can compute the visible FPS (`frames * 1e9 / wall_ns`) separately from the per-frame work rate (`1e9 / avg_frame_ns`). Mixed idle / active frames inside a window made the latter swing wildly without context.

### Fixed

- **`App::snapshot_system_perf` no longer allocates per frame when no plugin reads it.** Each tick used to build a fresh `Vec<SystemStat>` + `Box<SystemPerfSnapshot>` regardless of consumer. With `PerfReportPlugin` absent the snapshot was thrown away every frame, but musl / glibc returned the freed memory to size-class arenas rather than the OS. Vsync-free backends (linux-fb, headless benches) hit OOM in 3-4 minutes. `PerfReportPlugin::build` now inserts the resource as an opt-in flag; `snapshot_system_perf` early-returns without it, and reuses the resource's `Vec` via `clear() + push()` when present.
- **`trace_span!` / `#[trace_fn]` no longer leak `PerfEvent`s when no plugin drains them.** `Guard::drop` pushed a `PerfEvent` into a thread-local `Vec` regardless of whether anyone called `drain_events`. Without `PerfReportPlugin` the `Vec` grew via doubling (40 → 80 → 160 → 320 MB allocations confirmed via backtrace sampling) until OOM. `perf::set_enabled(bool)` now gates both `enter()` and `Guard::drop`; `PerfReportPlugin::build` flips it on. The `no_std` ring-buffer path is unchanged.
- **Text widgets without an explicit size now contribute a fallback intrinsic measurement to layout.** A flex parent could otherwise hand `Text` `width = 0`, which the render walker culled via strict-less-than `rects_intersect`, and a covering parent `fill_rect` then erased the previous frame's glyphs — visible as text disappearing where the cursor passed. `build_layout_tree` and `build_rects` apply a local `LayoutNode` measurement (`Px(text.bytes.len × CHAR_W + 4, CHAR_H + 4)`) when both axes are `Auto` / `Content` and `flex_grow == 0`. ECS state is untouched.
- **Web-canvas backend** — perspective-warped quads now draw rounded corners through `Path::rounded_quad`'s cubic-bezier approximation. Canvas 2D has no homography, so the affine `setTransform + roundRect` fast path does not apply.

### Changed

- **`mirui::surface::linux::LinuxFbSurface` writes directly to mmap** — the previous staging `Vec<u8>` + per-band `memcpy` was the source of partial-flush coherence bugs. `framebuffer()` now hands the renderer `&mut self.mmap[..]` straight, with `tex.stride = line_length`. `flush()` becomes a no-op. Side-effect: the R↔B byte swap path is also gone, so BGRX fbdev drivers (qemu ramfb, most modern PC fbs) render with reversed colour until the planned `BGRA8888` `ColorFormat` lands. RGB565 drivers (Pi 4 HDMI) are unaffected.

### Internal

- `gallery` / `gallery-web` / `xtask` / `.cha/plugin-src` workspace members bumped from 0.25.1 to 0.25.2 (the 0.25.2 release commit had only touched `mirui` + `mirui-macros`), then to 0.25.3 alongside the rest of the workspace.

## [0.25.2] - 2026-05-31

Experimental web-canvas backend — `feature = "web-canvas"` runs mirui in `wasm32-unknown-unknown` against an HTML `<canvas>` 2D context. `App::tick` is driven from `requestAnimationFrame`, DOM pointer / wheel / touch / keyboard events are bridged into the input queue, and texture uploads are cached per-canvas through `OffscreenCanvas`.

### Added

- **`feature = "web-canvas"`** — opt-in browser backend on `web-sys` 0.3.99, `js-sys` 0.3.99, `wasm-bindgen` 0.2.122, `wasm-bindgen-futures` 0.4.72, and `web-time` 1.
  - `mirui::surface::web_canvas::WebCanvasSurface` wraps a DOM `<canvas>`, sizes the backing store to `logical × devicePixelRatio` (fractional DPR preserved), captures the pointer on `pointerdown` so drags survive crossing the canvas edge, and unregisters every DOM listener through `Drop`.
  - `mirui::draw::web_canvas::WebCanvasRendererFactory` paints fills / strokes / blits / text via Canvas 2D. Quad blit subdivides the source rect into an 8 × 8 affine triangle mesh — Canvas 2D has no homography, so subdivision approximates the projective warp.
  - `Runner::start_animation_frame()` (under `cfg(target_arch = "wasm32", feature = "web-canvas")`) drives the run-loop from `requestAnimationFrame` and returns to the wasm-bindgen entry so the browser keeps owning frames.
- **`gallery-web` crate** — `?demo=<name>` query parameter selects which `gallery::demos::*::build` runs (`dsl` is the default).
- **`gallery::demos::*`** — demo bodies hoisted out of `examples/` so the same `build(setup)` feeds both the native cargo examples and the wasm crate.
- **`xtask wasm-check`** — `cargo check --target wasm32-unknown-unknown --no-default-features --features web-canvas --lib`. Skips silently when the rustup target is missing.
- **`xtask wasm-build`** — release build of `gallery-web` plus a `wasm-bindgen --target web` post-process into `gallery/web/pkg/`.

### Changed

- `web_time::Instant` replaces `std::time::Instant` in `StdInstantClockPlugin` and the perf path. Native re-exports `std::time`; wasm32 reads `performance.now()`.

### Limitations

- Effect widgets that read or modify the framebuffer — `BackgroundBlur`, `MirrorOf`, `TemporalMix` — are unimplemented on Canvas 2D. `gallery-web` does not route the `effect` demo.
- `RGB565` / `RGB565Swapped` textures fall through to a no-op blit.
- A non-trivial 2D `WidgetTransform` outside a quad path is multiplied as `dpr × widget_tf` once per command. Quad branches paint under a DPR-only matrix because the four points already encode every parent transform.

## [0.25.1] - 2026-05-31

wgpu desktop backend (experimental) — new `feature = "wgpu"` runs mirui on Vulkan / Metal / DX12 / OpenGL ES through a winit window, with one render pass per frame, a uniform ring buffer for batched draws, and shared bind groups whose binding 1 carries a dynamic offset.

### Added

- **`feature = "wgpu"`** — opt-in cross-platform GPU backend on `wgpu` 29 and `winit` 0.30.
  - `mirui::surface::wgpu_surface::WgpuSurface` + `mirui::draw::wgpu_render::WgpuRendererFactory`.
  - 4× MSAA, perspective-correct quad blit (`Transform3D::from_quad` recovers the homography), rounded-rect SDF for both axis-aligned and 2.5D quad widgets, glyph atlas, lyon-tessellated paths.
  - `Mailbox > Immediate > Fifo` present-mode preference; `Fifo` is the universal fallback.
  - Per-draw `set_scissor_rect` derived from each command's logical clip, clamped to the swapchain extent.
- **`gallery::run`** picks the backend at compile time: `--features wgpu` > `--features sdl-gpu` > `--features sdl` (default).
- **`gallery/examples/wgpu_smoke.rs`** — minimal hello window for the wgpu path.

### Changed

- `mirui::cache::Cache` backs the wgpu render-pipeline cache. `Count(N)` is the right knob for "admit everything, never evict"; `MaxSize::Disabled` means "no insertion at all" and is no longer used for that purpose.
- `gallery::run` requires a `Send + 'static` builder closure so wgpu shares one demo entrypoint with sdl / sdl-gpu.

### Fixed

- `Canvas::clear(area, color)` honours `area`. The wgpu impl was overwriting the whole display, defeating dirty-region renderers that called `clear` with a sub-rect.

### Limitations on the wgpu backend

- macOS trackpad two-finger scroll feels less responsive than on the sdl backend.
- Pinch and rotation gestures are not delivered as input events.
- `ColorFormat::RGB565` / `RGB565Swapped` textures are skipped by `Canvas::blit`; convert to `RGB888` / `RGBA8888` first.

## [0.25.0] - 2026-05-30

Main loop refactor for non-blocking event loops (browsers, custom embedded schedulers).

### Added

- `App::tick(&mut self) -> bool` — runs one frame; returns `true` after `Quit` + `on_quit` hooks.
- `Runner<B, F>` + `App::into_runner()` — `Runner::run_blocking()` (native, `-> !`) is the existing `App::run` with `process::exit` on quit; on no_std it spins after quit. `Runner::start_animation_frame()` (wasm) is a stub that the WebAssembly canvas backend will wire to `requestAnimationFrame`.

### Changed

- `App::run` body now wraps `App::tick` — pure refactor, no semantic change.
- `cargo xtask bump <level>` now also rewrites the `mirui-macros` pin in the root Cargo.toml and the `mirui = "X.Y"` literals in README, `docs/quickstart.md`, and the crate-root rustdoc.

## [0.24.0] - 2026-05-29

Onboarding pass: a long-form Quickstart guide, the [`W-Mai/mirui-templates`](https://github.com/W-Mai/mirui-templates) cargo-generate template repo, and infrastructure to keep the two repos pinned to matching mirui versions on every release.

### Added

- **`docs/quickstart.md`**: 6-section walkthrough — toolchain prerequisites, the desktop SDL hello (Cargo.toml + main.rs verbatim, verified to build on a fresh project), the ESP32-C3 path (delegates to `mirui-examples` for BSP wiring rather than duplicate a recipe that bit-rots with esp-hal releases), the Cargo workspace layout that shares UI code across multiple targets, the cargo-generate shortcut, and a "where to go next" pointer set.
- **Crate-level rustdoc Quick Start** (`src/lib.rs`): the docs.rs landing page now shows the SDL hello inline and links at `docs/quickstart.md` for embedded, the workspace template, and the multi-target recipe. Maps the public modules so users can find `app` / `ecs` / `widget` / `draw` / `surface` / etc. without hunting through the sidebar.
- **`cargo xtask templates-bump`**: walks `../mirui-templates/templates/` for `cargo-generate.toml` files and rewrites the `[placeholders.mirui-version]` default to match mirui's current major.minor. Designed to commit the change locally and let the maintainer review and push, the same pattern `mirui-examples` uses for its `Cargo.lock` bumps. Auto-invoked from `cargo xtask release` after the crates.io publish step. Importantly, it leaves `{{mirui-version}}` placeholders inside template `Cargo.toml` files alone — those are substituted by cargo-generate at generation time.

### Changed

- **`cargo xtask bump <level>`**: now also rewrites the `mirui-macros` dependency pin in the root Cargo.toml and the `mirui = { version = "X.Y", ... }` literals in README, `docs/quickstart.md`, and the crate-root rustdoc. Previous releases needed those edits made by hand; the bump is now a single command. Path-only deps (e.g. `mirui-macros = { path = "../mirui-macros" }` in `gallery/Cargo.toml`) without a `version = "..."` field are left alone.
- **README Quick Start**: bumped pinned version to `0.24`, declared the `sdl` feature explicitly (recent versions stopped linking SDL2 by default), reshaped the inline `ui!` example to use a column container around `header`/`content`/`footer` (the xrune `:( :)` block accepts a single root widget below it, so siblings need a parent), and switched to the multi-line `:( parent: ... world: ... :)` form (the comma-separated single-line variant the previous README carried did not actually parse).
- **Quickstart mirui pin literals**: README, `docs/quickstart.md`, and the crate-level rustdoc all now pin `mirui = "0.24"` matching this release.
- **Crate-root doctest** (`src/lib.rs`): switched from `ignore` to `no_run` so `cargo test --doc` actually compiles the snippet on default features. Uses `FramebufSurface` with a no-op flush callback to exercise the prelude, `App::new`, `WidgetBuilder`, `ui!` macro syntax, `set_root`, and `run` end-to-end at type-check time.

### Removed

- **`mirui-macros = "0.23"` from Quick Start examples**: the mirui crate already re-exports the proc-macros it ships (`ui!`, `system`, `animate!`, `timer!`, `trace_span!`, `trace_fn`, `compose_backend!`). Declaring `mirui-macros` directly was redundant and gave a reader two version pins to keep in sync. Verified by building a fresh project with only `mirui = { version = "0.24", features = ["sdl"] }` declared.

## [0.23.2] - 2026-05-29

### Fixed

- **`fill_axis_aligned` Blend fallback now uses the caller's folded `opa`** (`src/draw/sw/rect_fill.rs`): regression in v0.23.0 wrote alpha ≈ `color.a` instead of `color.a × opa / 255` on alpha-aware buffers. Effect widgets (`MirrorOf` / `TemporalMix` / `BackgroundBlur`) sampling the buffer saw a thicker silhouette than intended. Default Opaque path unaffected.
- **`SimAction::rotate_smooth` ceil-divides `total_ms` by `|ticks|`** (`src/event/sim.rs`): floor division could retire early when `total_ms` was not divisible by `|ticks|`. The per-detent step now rounds up so the effective duration is `≥ total_ms`, with at most `|ticks| − 1` ms of overshoot. Doc updated to mark the value as approximate.
- **Offscreen buffers promote to RGBA8888 when alpha matters** (`src/widget/render_system.rs`): on RGB565 backends, an entity with `OffscreenAlphaMode::clear_transparent()` previously produced an opaque-black halo around the silhouette because the buffer had no alpha channel. The offscreen format is now overridden to RGBA8888 in this case; framebuffer rendering and offscreen entities without `clear_transparent` keep their native format.

## [0.23.1] - 2026-05-29

`SimAction::rotate_smooth` distributes encoder detents by an ease curve instead of fixed intervals, letting tests reproduce realistic accelerate / decelerate patterns rather than the always-equal tempo of `SimAction::rotate`.

### Added

- **`SimAction::rotate_smooth(ticks, total_ms, ease_fn)`** (`src/event/sim.rs`): distributes `ticks` detents across `total_ms` according to `ease_fn(elapsed / total_ms) ∈ [0, 1]`. `ease::linear` reproduces the legacy fixed-tempo path; `ease_in_out_cubic` and similar back-loaded curves emit detents slowly at start, accelerate through the middle, and decelerate near the end. The `Rotary` events themselves are unchanged — only their wall-clock distribution shifts.

### Changed

- **`RotateAction.ease_fn: Option<fn(Fixed) -> Fixed>`** (`src/event/sim.rs`): `None` keeps `SimAction::rotate(...)` running on the existing fixed-tempo path; `Some` is populated by `SimAction::rotate_smooth(...)`.

### Breaking

- **`RotateAction` gains a public `ease_fn` field** (`src/event/sim.rs`): callers constructing the struct via literal must add `ease_fn: None` for the legacy fixed-tempo behaviour, or switch to `SimAction::rotate(...)` / `SimAction::rotate_smooth(...)`. Pattern-match destructuring should add `..` to remain forward-compatible.

## [0.23.0] - 2026-05-29

Alpha-aware software rasterisation. Offscreen buffers can now signal that their alpha channel matters downstream, and `SwRenderer` writes accumulate `dst.a` via non-premultiplied source-over instead of clobbering it to 255. Unblocks effect widgets (DropShadow and similar) that read the buffer's alpha as a silhouette mask.

### Added

- **`AlphaMode` enum + `Texture::alpha_mode` field** (`src/draw/texture.rs`): `Opaque` (default — keeps the framebuffer path's "always write 255" behaviour) and `Blend` (accumulates `dst.a` via non-premultiplied source-over). `AlphaMode` is also re-exported from `crate::draw::sw` so existing `use mirui::draw::sw::*` callers see it alongside `SwRenderer`.
- **`SwRenderer::with_alpha_mode(mode)` builder** (`src/draw/sw/mod.rs`): sets the underlying target's mode. Default `SwRenderer::new(target)` is unchanged — `Opaque`.
- **Four unit tests covering Opaque vs Blend semantics** (`src/draw/sw/mod.rs`): default-mode regression, transparent-buffer first-hit alpha pass-through, two-fill source-over composition (±2 u8 rounding tolerance), and the `src.a = 255` source-over identity short-circuit.

### Changed

- **`Texture::blend_pixel_int` reads `self.alpha_mode`** (`src/draw/texture.rs`): the existing 4-arg signature is preserved (no caller migration needed). In `Blend` mode the destination alpha is composed via `out.a = src.a + dst.a × (255 − src.a) / 255` instead of writing 255. The `a == 255` short-circuit still writes 255 in both modes — that's the source-over identity at full source alpha.
- **`fill_axis_aligned` falls back from the memcpy fast path when `Blend` mode + partial alpha** (`src/draw/sw/rect_fill.rs`): `fill_first_row_then_replicate` would otherwise clobber the destination's alpha byte. The Opaque path and the fully-opaque source case in Blend mode keep the memcpy fast path.
- **`blit_1to1_argb_to_argb` accumulates `dst.a` in Blend mode** (`src/draw/sw/blit_fast.rs`): partial-alpha source pixels compose into the destination's alpha channel rather than overwriting it.
- **`render_system::try_draw_offscreen` selects `AlphaMode` from `OffscreenAlphaMode`** (`src/widget/render_system.rs`): an entity carrying `OffscreenAlphaMode::clear_transparent()` makes the inner `SwRenderer` use `Blend`. Other offscreen entities keep `Opaque` so the framebuffer's alpha gets pre-seeded as before.

## [0.22.1] - 2026-05-29

Bug-fix release for scroll-blit idle short-circuits, `LastDirtyRegions` idle-frame semantics, and regression coverage for negative sub-pixel and nested scroll.

### Added

- **Regression tests for negative sub-pixel and nested scroll** (`src/widget/render_system.rs`): three-frame -0.4 accumulation pinning residue against an explicitly-computed Q24.8 reference, plus a HiDPI viewport variant covering that the walker quantises in logical-pixel space regardless of physical scale. Nested scroll gains a pixel-equivalence test that applies inner + outer shifts in DFS post-order and checks every output row matches a fresh full-repaint of the composed source mapping.

### Changed

- **`App::render_dirty` writes `LastDirtyRegions::default()` on idle frames** (`src/app.rs`): idle frames previously skipped the resource write, leaving the resource at whatever the last non-idle frame published. Consumers that read it as "shifts produced last frame" — notably the cursor feedback short-circuit gate added in this release — would otherwise see a stale shift signal forever, defeating the gate's optimisation once any scroll happened. The resource now consistently means "plan from the most recently completed frame".

### Fixed

- **`cursor_feedback_system` short-circuit recomputes when layout shifts under a static pointer** (`src/feedback/cursor.rs`): the pointer-unchanged short-circuit returned early on cached `(x, y, down)` even when entities under the cursor had moved between frames. A magnetic-rect overlay therefore froze on the previous target's rect when scroll-blit shifted children below. New `world_has_layout_motion` gate bypasses the short-circuit when the previous frame published any `RegionShift` (via `LastDirtyRegions`) or any entity carries pending `ScrollDelta`. Both signals are O(1) on hash-indexed storages.
- **`lazy_list_system` clears stale slot bindings on shrink and over-sized pools** (`src/components/lazy_list.rs`): the idle short-circuit (visible_start unchanged, all targets bound) skipped cleanup, so two cases left slots painting wrong content — `pool_size > item_count` at startup (slots beyond `item_count` never bound and never hidden) and `item_count` shrinking under live bindings (slots whose binding now points past the live tail). New `clear_extra_slots` sweep runs before the idle short-circuit; `apply_bindings` removes `Hidden` from slots it reuses when the data set grows back.

## [0.22.0] - 2026-05-29

Software-render dispatch overhead reduction. Four independent paths cut per-entity and per-system work in the dirty + render flow: hash-indexed ECS lookups, an opt-in component filter on `View`, a scheduler skip hint on `System`, and a one-frame layout cache shared between the dirty and render walkers.

### Added

- **`World::has_any_by_id(type_id) -> bool`** (`src/ecs/world.rs`): true iff any live entity owns a component of the given `TypeId`. Pairs with the existing per-entity `has_type` for a whole-storage emptiness probe in O(1).
- **`View::with_filter::<T>()` builder** (`src/widget/view.rs`): restricts `render` dispatch to entities owning component `T`. The walker checks `world.has_type(entity, TypeId::of::<T>())` before invoking the view's render fn, hoisting the early-return guard most built-in views already had into the walker. All thirteen rendering built-in views opt in (`Style`, `Button`, `Checkbox`, `Image`, `Text`, `Slider`, `Switch`, `TabBar`, `ProgressBar`, `TextInput`, `MirrorOf`, `TemporalMix`, `BackgroundBlur`); user views without the filter behave as before.
- **`System::expect: &'static [fn() -> TypeId]` field + `with_expect(...)` builder** (`src/ecs/system.rs`): a non-empty slice gates the system on `world.has_any_by_id(tid)` for any of the listed types. Empty slice (the default) preserves unconditional run. The slice element is `fn() -> TypeId` rather than `TypeId` so callers can build it in const context on stable Rust.
- **`#[mirui::system(expect = T)]` and `#[mirui::system(expect = [T1, T2])]` macro arguments** (`mirui-macros/src/lib.rs`): forward the listed types to `System::with_expect`. Multi-entry slices use OR semantics — the system runs if any listed type has a live entity. Type paths resolve at the call site, supporting bare names, `crate::...`, `::other_crate::...`, and nested module paths.
- **Seven built-in systems gain `expect` tags** (`src/components/switch.rs`, `src/components/text_input.rs`, `src/components/lazy_list.rs`, `src/components/tab_pages.rs`, `src/widget/offscreen.rs`): `switch_init_system` (`Switch`), `animate_switch_bg_t_system` (`AnimateSwitchBgT`), `animate_thumb_x_system` (`AnimateThumbX`), `cursor_blink_system` (`TextInput`), `lazy_list_system` (`LazyList`), `tab_pages_system` (`TabBar`), `maintain_widget_texture_refs` (`WidgetTextureRef` or `OffscreenAutoAdded`). Apps that don't instantiate these widgets avoid running those system bodies entirely.

### Changed

- **`World::storages` switches from `Vec<(TypeId, Box<dyn ...>)>` to `HashMap<TypeId, Box<dyn ...>>`** (`src/ecs/world.rs`): every `world.get<T>` / `has_type` / `storage<T>` lookup was a linear scan over a Vec; with dozens of registered component types and per-entity render dispatch hitting them thousands of times per frame, the scan dominated the hot path. `despawn` iterates `values_mut` instead of indexed positions. Public API signatures are unchanged; see Breaking for drop-order consequences.
- **`World::resources` switches from `Vec` to `HashMap`** (`src/ecs/world.rs`): same lookup shape as storages, applied to resource access. Public API signatures unchanged; see Breaking for drop-order consequences.
- **Dirty walker publishes a `LayoutSnapshot` resource consumed by the render walker on the same frame** (`src/widget/render_system.rs`, `src/app.rs`): `collect_dirty_regions` writes its solved layout tree + entity preorder; `App::render_dirty` hands the snapshot to a new internal `render_region_cached` entry point that skips the build / compute / collect phases. The public `pub fn render_region` keeps building from scratch — the cached path is `pub(crate)` and only invoked when the same-frame dirty walker has just produced the snapshot, so external callers cannot consume a stale cache.

### Breaking

- **`System` gains a public `expect: &'static [fn() -> TypeId]` field** (`src/ecs/system.rs`): callers constructing `System` via struct literal must add `expect: &[]` for unconditional run, or switch to the `System::new(name, priority, run)` builder (and chain `.with_expect(...)` if needed). The builder path is unchanged.
- **`World` no longer drops resources or component storages in insertion order** (`src/ecs/world.rs`): both backing containers switched from `Vec` to `HashMap`, so cross-type drop order during `World::despawn` (per-entity component drops) and during `World` teardown (resource + storage drops) follows hash order instead. Code whose `Drop` implementations rely on cross-type ordering must be updated to be order-independent. Single-type drops, and drops that touch only the world (not other types' state), are unaffected.

### Fixed

- **`View::install` forwards `System::expect` to the scheduler** (`src/widget/view.rs`): the previous version rebuilt each registered system with `System::new(name, priority, run)`, dropping the `expect` slice that `#[mirui::system(expect = ...)]` had attached. Built-in widget systems registered through views (switch / text-input / lazy-list / tab-pages / texture-refs) carried tags that the scheduler then never saw. Now `view.install` chains `.with_expect(s.expect)` so the tag round-trips. A regression test in `view::tests` installs a tagged dummy view and asserts the slice survives.

## [0.21.3] - 2026-05-27

Perfetto trace timeline names the previously unattributed input / systems / finalize / post_render phases, and `PerfReportPlugin`'s sink callback switches to one batched buffer per frame.

### Changed

- **`frame.input` / `frame.systems` / `frame.finalize` / `frame.post_render` trace spans** (`src/app.rs`): the existing `frame.collect_dirty` / `frame.render_region` / `frame.flush` / `frame.layout` / `frame.render` / `frame.seed_prev` spans covered the render path, but the input poll + gesture dispatch, the systems run, `finalize_frame_stats`, and the plugin `post_render` loop appeared as gaps on the timeline. The work was real (event poll, scroll system, animations, lazy-list pool maintenance, plugin sinks); it just wasn't named.
- **`PerfReportPlugin` perfetto sink receives one batched buffer per frame** (`src/plugins/perf_report.rs`): the sink callback was previously invoked once per chrome-trace event. The JSON event payload is unchanged; batching removes the per-call overhead, and host-side collectors receive one frame batch instead of one callback per event.

### Breaking

- **Perfetto sink callback contract changed** (`src/plugins/perf_report.rs`): the `&str` passed to a sink registered via `with_perfetto_line_sink` now contains the frame's chrome-trace events joined by `\n`, with a trailing `\n` after the last event. Bundled sinks (`with_perfetto_writer` and the example sinks) already handle the new form. User code that registered a custom sink expecting exactly one event per call should write the buffer through unchanged when the downstream tool accepts joined events, or use `lines()` (which skips the trailing empty segment) when it needs them split.

## [0.21.2] - 2026-05-27

Scroll-blit framework — scroll containers move their existing pixels in place inside the framebuffer instead of redrawing the whole subtree every frame. Driven through a new `DirtyRegions` plan that `App::render_dirty` consumes each frame.

### Added

- **`mirui::event::scroll::ScrollDelta` component** (`src/event/scroll/components.rs`): per-frame `ScrollOffset` increment. Input / inertia systems write it; the dirty walker reads it to plan a framebuffer self-blit and subtracts the integer pixels it consumed, leaving any sub-pixel residue for the next frame.
- **`Renderer::supports_scroll_blit() -> bool`** + **`Renderer::scroll_target_region(area, dx, dy)`** (`src/draw/renderer.rs`): backend capability flag and in-place framebuffer shift. `SwRenderer` implements both with a row-wise / column-wise `copy_within` walk; backends that can't read the framebuffer inherit the default `false` + `unimplemented!`. `App::render_dirty` checks `supports_scroll_blit` before executing the plan's shifts and folds them into redraw rects when the renderer doesn't opt in.
- **`Surface::begin_flush()` / `end_flush()` hooks** (`src/surface/mod.rs`): default no-op, called before / after the frame's `flush(area)` calls. Backends with a swap chain can amortise vsync / texture creation across the per-rect flushes.
- **`mirui::widget::dirty::{DirtyRegions, RegionShift}`** (`src/widget/dirty.rs`): plan returned by the new walker — `rects` to redraw + `shifts` to memmove in place. `DirtyRegions::flatten_shifts` folds shifts into rects for non-scroll-blit backends; `bounding_rect` returns the union over both lists.
- **`mirui::widget::render_system::collect_dirty_regions(world, root, viewport) -> DirtyRegions`** (`src/widget/render_system.rs`): plan-style dirty walker; `collect_dirty_region` (singular) is now a thin wrapper that returns `DirtyRegions::bounding_rect`.
- **`mirui::widget::set_position_quiet`** (`src/widget/mod.rs`): like `set_position` but skips the `Dirty` mark. Use when the entity's pixels are about to be moved by something else (e.g. the enclosing scroll container's self-blit) so a redundant redraw is undesirable.
- **`Fixed::trunc_to_int()`** (`src/types/fixed.rs`): truncate-toward-zero counterpart to `to_int` (which is arithmetic-shift floor). Required for residue-keeping quantisation where the integer part subtracted off must leave a residue with the same sign as the original.
- **`mirui::widget::render_system::LastDirtyRegions` resource** (`src/widget/render_system.rs`): the plan from the last `render_dirty` frame, for probes / debug overlays. Production code should not depend on it.

### Changed

- **`render_dirty` consumes the new `DirtyRegions` plan** (`src/app.rs`): runs region shifts first, unions all redraw rects into a single bbox, walks the layout tree once at the union, then flushes each dirty rect inside one `begin_flush` / `end_flush` envelope. Replaces the previous "render each rect separately, flush each rect separately" path; saves repeated tree walks on frames with multiple dirty rects.
- **`SwRenderer::scroll_target_region` quantises sub-pixel deltas toward zero** (`src/draw/sw/mod.rs`): a `-0.5` shift truncates to no movement (caller keeps the residue), not to `-1` (which would clobber a row). Matches the walker-side quantisation so residue accumulates across frames consistently.
- **`SdlSurface` flushes each dirty rect into a cached streaming texture, then copies + presents once per frame** (`src/surface/sdl.rs`): replaces the per-flush `create_texture_streaming` + full-surface upload. The cached texture's lifetime is `'static`; one program-lifetime allocation per `SdlSurface`.
- **`SdlSurface` field declaration order ensures the streaming texture is dropped before the canvas** (`src/surface/sdl.rs`): SDL textures must be destroyed before the renderer that created them, and Rust drops struct fields in declaration order.
- **`LazyList` uses a ring-buffer slot mapping `slot[target % pool_size]`** (`src/components/lazy_list.rs`): a one-row scroll only rebinds one slot; the rest keep their content and only their layout position moves through `set_position_quiet`. The pre-ring linear mapping rebound every slot on every `visible_start` change, marking all rows Dirty and bloating the dirty bbox to the entire list area.
- **Dirty walker emits `RegionShift` for every scroll container with a whole-pixel `ScrollDelta` after truncation toward zero** (`src/widget/render_system.rs`): DFS post-order so a nested inner shift runs in the child's local frame, then the outer shift carries the moved pixels along. The strip exposed by each shift is added to `plan.rects` for repaint. Sub-pixel-only deltas keep their residue in the component without emitting a shift.
- **Walker quantises `ScrollDelta` toward zero, clips dirty rects to the innermost scroll container's screen area, and skips Dirty push for scroll containers that emitted a `RegionShift` or still carry only sub-pixel residue this frame** (`src/widget/render_system.rs`): a LazyList row whose `node.rect.y` sits below `visible_start` would otherwise blow bounds out vertically; the container's own Dirty marker is already expressed by the `RegionShift` (or has no on-screen effect when only the residue moved), so unioning its rect would re-stretch the bbox over the area self-blit handles.
- **Scroll input / inertia systems only set Dirty on non-zero applied delta** (`src/event/scroll/system.rs`): clamp-at-edge frames produce a PointerMove that boils down to no movement, and there's nothing to repaint.
- **`RegionShift` is kept (no demote) when an overlay sits on the scroll area; the overlay's old + shifted rects are added to `plan.rects` instead** (`src/widget/render_system.rs`): a stationary cursor / rotary overlay stays put logically but its framebuffer pixels would otherwise ride the self-blit. Repainting the overlay's old position (covers the row content under it) and the shifted position (covers the residue) preserves the overlay's place while the rest of the area still benefits from self-blit.

### Fixed

- **Negative sub-pixel `ScrollDelta` quantises toward zero, not floor** (`src/widget/render_system.rs`, `src/draw/sw/mod.rs`): `Fixed::to_int` is arithmetic-shift floor (`-0.5 → -1`); using it for residue-keeping quantisation would emit a `RegionShift.dy = +1` and leave a `+0.5` residue with the wrong sign, so the next frame's `-0.5` input would cancel it instead of accumulating. Walker and `SwRenderer::scroll_target_region` now both use `Fixed::trunc_to_int`. Regression tests cover walker accumulation across two `-0.5` frames and renderer no-op on a single `-0.5` shift.

## [0.21.1] - 2026-05-27

Idle-frame short-circuits across high-frequency systems, plus a `Hidden`-related correctness fix.

### Added

- **`mirui::widget::dirty::clear_subtree_dirty(world, root)`** (`src/widget/dirty.rs`): walks a subtree and removes every `Dirty` marker. Mirror of `mark_subtree_dirty`. Called by the hide path in `tab_pages_system` so leftover markers don't strand once the walker stops descending through the subtree.

### Changed

- **`collect_dirty_region` bails at the top when the `Dirty` storage is empty** (`src/widget/render_system.rs`): the full 5-step layout pipeline (build_tree → compute_layout → collect_entities → write_computed → walk) used to run every frame, even on idle frames where no entity had a Dirty marker.
- **`mark_subtree_dirty` now skips `Hidden` subtrees** (`src/widget/dirty.rs`): the walker only descends visible `LayoutNode`s, so a Dirty marker placed under a Hidden subtree (e.g. by `set_theme` walking the root tree) could never be swept and would defeat the storage-empty fast path.
- **`tab_pages_system` rewrites both visibility transitions** (`src/components/tab_pages.rs`):
  - Hide: clears the subtree's leftover Dirty markers and bumps Dirty on the parent so its `ComputedRect` (which covers the area being hidden) repaints. Marking the now-Hidden entity itself wouldn't reach the walker.
  - Unhide: marks the whole subtree Dirty, not just the entity. While it was Hidden any global event walking from the root via `mark_subtree_dirty` skipped it, leaving descendants — including any cached offscreen buffers (mirror, blur, ...) — with stale data. Subtree-wide marking on unhide bumps every `OffscreenGeneration` inside so the cache misses on the next render.
- **`cursor_feedback_system` fast-path on stationary pointer** (`src/feedback/cursor.rs`): the unchanged-check used to run *after* `current_visual`, so the expensive hit-test happened on every idle frame. Now compares the pointer's `(x, y, down)` against the cached visual's same fields up front. `event_seq` was the wrong key — it only ticks on PointerDown / PointerUp, not on Move, so a moving cursor would silently freeze if the short-circuit gated on it.
- **`lazy_list_system` skips `apply_bindings` when scroll position unchanged** (`src/components/lazy_list.rs`): rewriting every pool slot's position via `set_position` every frame was a meaningful chunk of the idle frame budget. Now `continue`s when both `visible_start` and the existing `bound_indices` match the cached values.
- **`press_system` skips `hit_test` mid-drag when pointer stays inside the pressed entity's rect** (`src/widget/state.rs`): during a drag every PointerMove ticks `PointerCursor`'s `(x, y)`, so the existing `snap == last` short-circuit couldn't fire. New fast path looks up the existing Pressed entity's `ComputedRect` and returns early if the cursor is still inside, cutting the per-frame cost on continuing-drag frames roughly in half.

### Fixed

- **Hidden subtree's `OffscreenRender` descendants no longer keep stale cached buffers across theme swaps** (`src/components/tab_pages.rs`): a theme swap while a tab is hidden used to leave that tab's mirror / blur / other offscreen buffers painted in the previous theme's colours, because `mark_subtree_dirty` skipped the Hidden subtree and the unhide path only marked the tab content entity itself. Subtree-wide marking on unhide now invalidates every `OffscreenGeneration` inside. Regression test in `src/components/tab_pages.rs::unhide_marks_whole_subtree_dirty`.

## [0.21.0] - 2026-05-27

Software-renderer fast paths and a new in-place framebuffer-edit trait method.

### Added

- **`Renderer::modify_target_region(rect, |&mut tex| { ... })`** (`src/draw/renderer.rs`): hands the closure a borrowed `Texture` over the framebuffer's own pixels (same `stride` as the framebuffer, no temporary buffer) for "read pixels under me, transform them, write back" operations. Replaces the alloc + sample-copy + blit-back round-trip that effects like `BackgroundBlur` previously did. Default implementation panics; backends opt in by overriding (`SwRenderer` does).
- **2 unit tests for RGB565 blur visual correctness** (`src/draw/sw/blur.rs`): constant-input preservation + bright-pixel spread, covering the new RGB888 scratch path.

### Changed

- **`BackgroundBlur` uses `modify_target_region` on the identity / translate transform path** (`src/components/background_blur.rs`): the common case skips the per-frame scratch allocation. Rotated / 3D-projected widgets still go through the sample-copy + blit-back round-trip because the blur source must stay axis-aligned before the post-transform.
- **`SwRenderer::read_target_region` row-wise `copy_from_slice` fast path for matching formats** (`src/draw/sw/mod.rs`): both shipped callers (`try_draw_offscreen` pre-seed and `sample_target_region`) allocate the dst at the target's own format, so this is the hot path. The format-mismatch path falls through to the original per-pixel loop.
- **`SwRenderer::fill` splits Y-fractional X-aligned rects into top AA strip + memcpy mid + bottom AA strip** (`src/draw/sw/rect_fill.rs`): a row mid-scroll (X-aligned, integer width, sub-pixel top) used to run per-pixel coverage across every interior pixel even though only the top / bottom bands needed it. The split sends the bulk of the rect through `fill_axis_aligned`'s memcpy fast path. Workloads that already produced integer-aligned rects are byte-identical.
- **RGB565 IIR blur uses an RGB888 scratch buffer instead of RGBA8888** (`src/draw/sw/blur.rs`): the alpha channel was dead weight (written to 255 and never read). 25% less scratch memory and 25% less per-pixel scan work. RGBA8888 framebuffers keep their specialised `iir_blur_rgba8888`.

## [0.20.4] - 2026-05-26

### Changed

- **`BackgroundBlur::radius` is `Fixed` instead of `u8`** (`src/components/background_blur.rs`): so the radius can be driven by `Tween` / `Spring` / any animation system through fractional values. The IIR alpha lookup table linearly interpolates between adjacent integer entries, producing a smooth ramp instead of staircase steps. `BackgroundBlur::new(N)` keeps accepting plain integers via `impl Into<Fixed>`. Callers reading `bg.radius` for arithmetic / comparison need `Fixed` ops.

### Added

- **SDL_GPU backend handles trackpad pinch / rotate and scroll wheel** (`src/draw/sdl_gpu/mod.rs`): same `MultiGesture → 2 virtual fingers` translation and `MouseWheel` forwarding the SDL CPU backend already had. `cover_flow_demo` and any scroll demo now responds to two-finger trackpad gestures under `--features sdl-gpu`.

## [0.20.3] - 2026-05-26

### Fixed

- **SDL backend dropped events on busy frames** (`src/surface/sdl.rs`): `poll_event` collected the SDL pump's events into a Vec, returned the first translated one, and dropped the rest. A burst of Down + Move + Up in one frame lost the tail. Now every translated event is queued in a `pending` VecDeque and `poll_event` returns one per call.
- **SDL backend left `Hovered` stuck after the cursor exited the window** (`src/surface/sdl.rs`): `WindowEvent::Leave` was unhandled. Now it produces a far-off-screen `PointerMove` so `hover_system`'s hit-test misses, clearing `Hovered`. The wheel anchor cache (`last_mouse_x/y`) is intentionally unchanged so a Wheel arriving before the next motion still anchors at the last in-window position.
- **SDL_GPU backend had the same pump-drain bug**, plus `MouseMotion` was gated on `mousestate.left()` so it never delivered hover motion (`src/draw/sdl_gpu/mod.rs`). Both fixed; same pending-VecDeque pattern.

### Added

- **`MirrorOf` supports RGB565 / RGB565Swapped source buffers** (`src/components/mirror.rs`): the view fn used to bail when the source's offscreen buffer wasn't RGBA8888.
- **`tests/sdl_poll_event.rs`**: headless regression test under `SDL_VIDEODRIVER=dummy` covering both SDL fixes.

## [0.20.2] - 2026-05-26

Effect widgets — read another widget's rendered texture from inside a view fn.

### Added

- **`mirui::components::MirrorOf`** — flipped + faded copy of a `source` entity, e.g. cover-flow reflections.
- **`mirui::components::TemporalMix`** — per-frame IIR blend of `source`'s current frame with the widget's own previous output. `out_n = α·out_{n-1} + (1-α)·source_n`. Smooths content changes (colour shifts, sprite animation) over many frames at the configured `α = mix/255`. Source-side positional animation does not produce a trail; that's not what this widget is for.
- **`mirui::components::BackgroundBlur`** — frosted-glass IIR blur of the framebuffer pixels behind the widget. Samples at the widget's transformed on-screen position, so an animated translate doesn't leave the source frozen.
- **`World::texture_of(entity)` / `prev_texture_of(entity)`** (`src/widget/offscreen.rs`): current / previous frame's offscreen buffer for any entity in the offscreen pool, returned as `TextureSnapshot`.
- **`App::snapshot_widget(entity) -> Option<Texture<'static>>`**: owned copy of any widget's current rendering. One-off cost; for sustained access use `WidgetTextureRef`.
- **`WidgetTextureRef(Entity)` consumer marker** + **`OffscreenAlphaMode::clear_transparent` source marker**: the consumer holds a refcount on the source's offscreen buffer; the source's buffer init switches from framebuffer pre-seed to alpha=0 clear so effects that read the buffer don't see leftover pixels.
- **`maintain_widget_texture_refs` system** (`SystemSlot::PreRender`): reconciles consumer-source pairs each frame — adds `OffscreenRender` to fresh sources, removes it when the last ref drops, copies the source's `WidgetTransform` onto the consumer (so dirty rects track moves), dirties consumers when the source's content generation changes.
- **`SystemSlot::PreRender` (priority 700)**: final reconciliation slot after user systems write the frame's state but before render.
- **`PaintInflate { left, top, right, bottom }`** (`src/widget/dirty.rs`): per-entity dirty-rect expansion for effects whose paint area extends past the layout rect.
- **`Renderer::sample_target_region(src) -> Option<Texture<'static>>`** (`src/draw/renderer.rs`): logical-pixel rect in, physical-resolution texture out. Effect widgets that read the framebuffer no longer compute the physical buffer size themselves. Default implementation panics; backends opting into framebuffer read must override.
- **Render-time prerender pass** (`src/widget/render_system.rs`): walks `WidgetTextureRef`'d sources and renders their offscreen buffers into the cache before consumers' view fns run. Skipped at zero cost when the tree contains no `WidgetTextureRef`.
- **`gallery/examples/effect_demo`**: three-pane demo (MirrorOf / TemporalMix / BackgroundBlur). `effect_demo_snapshot` headless variant for visual regression. `zorder_baseline` minimal z-order sanity test.
- **`draw/sw/blur::iir_blur_inplace`**: IIR exponential blur via forward + backward 1D passes per axis. O(1) per pixel regardless of radius.
- **`draw/sw/mix::mix_inplace`**: linear blend `out = (1 - mix)·a + mix·b` for RGBA8888 / RGB888 / RGB565.

### Changed

- **`Renderer::read_target_region` default is now `unimplemented!()`** (was: fill `dst` with opaque black). A backend that returns `Some` from `offscreen_format` must override. This surfaces missing implementations loudly instead of silently returning a black region.
- **`SwRenderer::read_target_region`** clips the copy to `min(src_phys, dst)` rows/cols. A caller that allocated `dst` at logical size on a HiDPI viewport used to receive the framebuffer's top-left logical_w × logical_h pixels stretched across the widget; the clip avoids that without changing behaviour at scale=1.

## [0.20.1] - 2026-05-25

Two render artifacts surfaced in v0.20 when an `OffscreenRender` entity carried a `WidgetTransform` translate animation. Both are fixed.

### Fixed

- **Off-screen `Blit` no longer paints into a wrong scanline** (`src/draw/sw/blit_dispatch.rs`): the dispatcher now clips its destination to the target's physical bounds before handing off to the 1× / 2× / DDA paths, so a negative dst x can no longer wrap through `dx0 as usize * 4` into a far-positive byte offset.
- **`OffscreenRender + WidgetTransform` no longer skips render** (`src/widget/render_system.rs`): a redundant cull inside `try_draw_offscreen` used the entity's untransformed layout rect and silently returned when the transform moved the entity off that rect. The duplicate check is removed; the caller's cull already uses the transform-applied bbox.

### Added

- **`gallery/examples/offscreen_modal_demo`** — sliding-modal animation that exercises the `OffscreenRender + WidgetTransform` path, with on-screen render-time readout for both modes.
- **`gallery/examples/offscreen_modal_snapshot`** — manual loop + PPM dump of the same animation, for inspecting the dirty-region path frame by frame without a window server.

## [0.20.0] - 2026-05-25

OffscreenRender: render an entity's subtree into a cached buffer once, blit on subsequent frames when the subtree hasn't changed.

### Added

- **`OffscreenRender` component** (`src/widget/offscreen.rs`): tag any entity with `OffscreenRender::default()` to render its subtree through a buffer cache. `OffscreenRender::with_scale(s)` allocates the buffer at `s × ComputedRect` so the cache trades a smaller buffer for upscaled blit at draw time. Generation tracking via `OffscreenGeneration` invalidates the buffer when the dirty walker sees a self-Dirty or any subtree Dirty.
- **`OffscreenBufferPool` World resource**: byte-budget LRU cache keyed by `(entity, w, h, format, generation)`. `App::with_offscreen_pool_budget(bytes)` opts in; the default budget is 0 so user code must size the pool to its target. Pool seeds buffers from the framebuffer pixels under the entity rect so partial-alpha raster blends against the real background instead of transparent black.
- **`Renderer::supports_offscreen` / `offscreen_format` / `read_target_region`** trait methods (`src/draw/renderer.rs`): backend capability flag, buffer format pick, and framebuffer read for buffer pre-seed. SwRenderer implements all three; SDL_GPU returns `supports_offscreen = false` and the walker falls through to inline.
- **`WidgetTransform` on OffscreenRender entities** (`src/widget/render_system.rs`): translate / scale / rotate apply to the outer Blit so the buffer ends up positioned the same way as inline raster.
- **`MaxSize::Bytes` cache mode + `HasSize` trait** (`src/cache/budget.rs`): byte-aware LRU eviction. `Texture` and `RefCell<T: HasSize>` get blanket impls. SDL GPU `label_cache` wraps `SdlTexture` in a `SizedSdlTexture` newtype to bridge the orphan rule.
- **`or_insert_with_status` API** (`src/cache/factory.rs`): `Entry` extension that returns `(Handle, EntryStatus::Hit | Inserted)` so callers branching on hit avoid a second hashmap lookup.
- **`gallery/examples/offscreen_demo.rs`**: 6×9 rounded-tile dashboard, mode auto-toggles every 5s between inline and offscreen, on-screen `render avg` readout shows the per-frame raster cost difference directly.
- **35 OffscreenRender invariant + edge tests** in `src/widget/render_system.rs::offscreen_render_check`: cold/warm/dirty-bump byte-equivalence vs inline across rounded panels, form pages, single Switch widgets, fractional scale, Hidden interaction, nested-OffscreenRender panic, 3D-transform panic, oversized buffer fall-through, cache-hit skip-raster proof, dirty walker promotion, and WidgetTransform parity (translate / scale byte-equal, rotate within AA tolerance).

### Changed

- **Cache hit skips inner raster** (`src/widget/render_system.rs::try_draw_offscreen`): on hit, skip `read_target_region`, the inner SwRenderer raster, and `Canvas::flush`; only the outer Blit runs. On miss, the full pre-seed + raster path still runs and the new buffer enters the cache.
- **Dirty walker promotes subtree Dirty to OffscreenRender entity**: any Dirty marker under an `OffscreenRender` entity contributes the entity's full rect to the dirty union and bumps the entity's `OffscreenGeneration`, so the next render misses the cache and re-rasters with fresh content. Single-widget OffscreenRender markers (no children) also bump on self-Dirty.
- **`OffscreenBufferPool::with_budget(bytes)`** replaces the previous count-based ctor; `App::with_offscreen_pool_budget(bytes)` is the public entry. Default `Bytes(0)` keeps the cache disabled until the user sizes it.

### Fixed

- **Switch `AnimatedThumbX` is entity-local, not screen-absolute** (`src/components/switch.rs`): `off_thumb_x` / `on_thumb_x` derive from `rect.w` only; the render pass adds `rect.x`. Previously the offset was world-absolute, so the thumb drifted off the track when the panel moved.
- **Buffer pre-seed reads framebuffer pixels** (`src/widget/render_system.rs`): the previous transparent-black clear blended through the alpha channel and painted black fringes around AA edges. SwRenderer's `read_target_region` copies physical pixels under the entity's rect.
- **Inner clip stays in logical coords**: `inner_clip = entity_rect` (logical) instead of physical, so `OffscreenRender::with_scale(0.5)` no longer clips children to a quarter of the buffer.

### Performance

OffscreenRender targets dashboard / form-page UIs where a large subtree is static between frames but other parts of the screen redraw. With the cache hit fast path:

- Inline render of a 280×260 panel containing 54 rounded tiles re-rasters every tile every frame.
- OffscreenRender hit path runs one Blit, skipping all 54 tile rasters and the framebuffer pre-seed.

The desktop `offscreen_demo` example shows the gap directly via the on-screen `render avg` readout when toggling between modes.

## [0.19.2] - 2026-05-23

Software raster speed-up for rounded widget fills on ESP32-C3.

### Changed

- **`fill_rect_inner` axis-aligned + rounded fast path** (`src/draw/sw/rect_fill.rs`): solid-fill the inner cross via `fill_axis_aligned`, leaving only the four `r×r` corner bboxes for the SDF coverage path. Triggers when the area is integer-aligned and `2r < w/h`; circular pills (`2r ≥ w/h`) and fractional-origin areas fall through to the general `aa_loop`.
- **`fill_rect_inner` aa_loop short-circuit**: hoist the row / column / mid-zone integer ranges before the inner loop so each pixel only checks three booleans. When all three plus opa = 255 align, write the pixel directly via `set_pixel`, skipping four Fixed multiplies, the SDF call, and `blend_pixel`'s integer-coordinate dispatch.
- **Direct `blend_pixel_int` calls**: `fill_rect_inner` now feeds integer pixel coordinates straight into `blend_pixel_int(i32, i32, ...)`, skipping the `is_integer()` dispatch in `blend_pixel(Fixed, Fixed, ...)`.

### Fixed

- **`color.a` no longer drops on the rounded fast paths**: a half-transparent colour drawn with `opa = 255` previously rendered as fully opaque source RGB on the axis-aligned + rounded path and on the aa_loop short-circuit. `fill_rect_inner` now folds `color.a * opa / 255` into a single `effective_opa` at entry; the short-circuit also requires `effective_opa == 255` so it only fires when the colour is genuinely opaque.
- **`fill_axis_aligned` empty sub-rect panic**: when the clip overlapped only one corner bbox of a rounded rect, two of the inner-cross calls collapsed to negative-width sub-rects and the `(px_x1 - px_x0) as usize` cast underflowed into a huge byte count that panicked on slice access. Entry guard returns early on empty sub-rects.

### Added

- **Four pixel-level regression tests** in `corner_check`: `rounded_fill_respects_color_alpha_fast_path`, `rounded_fill_respects_color_alpha_aa_loop`, `rounded_fill_respects_color_alpha_general_loop`, and `rounded_fill_clip_covers_only_corner` — covering the axis-aligned fast path, the aa_loop straight-zone short-circuit, the SDF corner path, and the clip-only-corner case respectively.

### Performance

ESP32-C3 demo-widgets reload-storm trace (1300 `sw.fill_aa_loop` calls per 100-frame window):

- `sw.fill_aa_loop` avg: **3211 µs → ~2400 µs** (−25 %).
- Reload-storm fps: 10 → 11–13.
- Idle fps: unchanged at ~104 fps.
- Visual output: pixel-equivalent to v0.19.1 within the existing 4-way symmetry tolerance (folding `color.a` before coverage shifts a fully-covered half-transparent pixel by ±1 alpha vs the pre-fix path; below visual threshold).

## [0.19.1] - 2026-05-22

Runtime cache observability and a friendlier `WithFactory` entry API.

### Added

- **Cache observability primitives** in `mirui::cache`:
  - **`CacheInspect`** — type-erased read-only view (`cache_name` / `cache_stats` / `cache_len` / `cache_max_size`). Blanket-impl'd for every `Cache<K, V, A, L>` so any cache hands out `&dyn CacheInspect` without exposing `K`/`V`.
  - **`InspectCaches`** — multi-cache walk for containers that own several caches (a backend with label + shape caches, a user struct with a mix). Default returns an empty iterator; one-line empty impl is enough for caches-free containers. Wired into `Surface` as a super-trait so backends opt in by overriding a single method.
  - **`CacheStatsSnapshot`** + **`CacheRegistry`** world resource — `App::run` walks the backend's caches once per frame and republishes the snapshot vector, so `post_render` systems read live stats without poking the backend.
  - **`CacheReportPlugin`** — periodic dump every N frames following the `FpsSummaryPlugin` template. Default sink prints `entries / hit / miss (rate%) / max_size` per cache; `with_sink` swaps in a custom sink for telemetry export.
- **`WithFactory` entry API** — `entry(key).or_insert(...)` (no-ctx ctor) / `or_insert_with(|ctor, k| ...)` (per-call ctx via the build closure). Replaces the v0.19.0 `acquire_with(ctx)` shape, which threaded `Ctx` as a generic parameter and required an internal lifetime transmute to plumb backend handles through.

### Changed

- **`LabelCache`** moved onto `mirui::cache::WithFactory`. The hand-rolled `lru = "0.12"` dependency is gone, the lifetime transmute is gone, and the cache now reports itself to the registry as `sdl_gpu/label`.
- **`cache-stats` feature flag** (development-time `LabelCache` print toggle) removed. Subsumed by `CacheReportPlugin` + `CacheRegistry`.

## [0.19.0] - 2026-05-22

### Added

- **`mirui::cache` — generic caching framework**, suitable for any `K → V` workload (offscreen render buffers, font glyphs, decoded images, anything user-defined). Built natively on Rust generics: algorithm and lookup are independent type parameters, and the public surface hands out opaque `Handle<V>` values rather than `Rc<T>` / `Arc<T>` directly.
  - **`Cache<K, V, A: Algorithm, L: Lookup<K>>`** — main type. Algorithm and lookup strategy are independent type parameters; the v0.19.0 release ships `Lru` plus three lookups (`OrdLookup` / `HashLookup` / `LinearLookup`).
  - **Type aliases** `LruCache<K, V>` (default, hash-keyed), `LruBTreeCache<K, V>` (ordered keys), `LruLinearCache<K, V>` (small caches under ~10 entries).
  - **`Handle<V>`** wraps the cache entry without exposing `Rc`/`Arc`. `Handle: Clone` for cross-frame retention; `Handle::is_invalid()` reports whether the entry is still resident in the cache; `Drop` releases the reference automatically.
  - **`CacheBuilder<K, V, A, L>`** with `max_size(MaxSize)` / `on_evict(closure)` / `name(&str)`. `build()` panics if `max_size` was never set — there is no sensible default, since `Disabled` would silently swallow inserts.
  - **Three API shapes** depending on need:
    - `cache.acquire(&key)` — query only, returns `Option<Handle<V>>`.
    - `cache.entry(key).or_insert_with(|| factory(...))` — std `HashMap::Entry`-style, factory closure passed each call. Also `or_try_insert_with` for fallible factories.
    - `WithFactory::new(cache, |k| factory(k))` then `acquire_or_create(key)` — factory configured once at construction time, no closure at every call site.
  - **`Cache::drop(&key)`** marks an entry invalid; **`Cache::evict_one()`** lets the algorithm pick a victim. `on_evict` only fires on algorithm-driven eviction so callers can tell user-initiated removals from capacity pressure.
  - **`MaxSize::Disabled` / `Count(0)`** make the cache reject all inserts; the value still flows through `or_insert_with` as a detached, already-invalid `Handle`, so chains keep typing but `h.is_invalid()` flags it as "never reached the cache".
  - **`CacheStats`** records hit / miss / evict / insert / drop counts; `hit_rate()` is the convenience accessor.
  - **`sync-cache` feature** (off by default) flips `Handle`'s storage from `Rc` to `Arc` and the invalidation flag from `Cell<bool>` to `AtomicBool`. Single-threaded code (including ESP RV32IMC, which lacks atomic load/store on `u32`) does not pay the cost.
  - **No new external dependencies** beyond `hashbrown 0.15` (used internally by `HashLookup`; default-features = false, alloc-only). Slab arena and intrusive linked list are hand-rolled in ~50 lines each.

### Changed

- `Cargo.toml` adds `hashbrown` as a direct dependency. It already ships in `std` internally, so the binary impact is limited to the no_std path that previously had no hash map at all.

## [0.18.1] - 2026-05-22

### Added

- **`BudgetReportPlugin`** — watches `FrameStats` and fires a sink when avg or p99 frame time crosses a configured threshold. Configure with `with_avg_budget(ns)` / `with_p99_budget(ns)` / `with_sink(fn(BudgetViolation))`; `0` disables a threshold. Reads `FrameStats` without draining, so it composes with `FpsSummaryPlugin` and `PerfReportPlugin`.
- **`mirui::perf::format_chrome_event(&PerfEvent, &mut impl core::fmt::Write)`** — emits one Chrome-trace JSON event into any `fmt::Write`, with proper escaping for span names containing `"`, `\`, newlines or control chars. Available on both `std` and `no_std`.
- **`PerfReportPlugin::with_perfetto_line_sink(PerfettoLineSink)`** — accepts a `Box<dyn FnMut(&str)>` so embedded backends can stream Chrome-trace JSON over UART or any other transport. The plugin's perfetto path no longer requires `std`.
- **`PerfettoLineSink` type alias** (`mirui::plugins::PerfettoLineSink`) for the boxed writer.

### Changed

- **BREAKING: `FrameTimings.event_poll_nanos` renamed to `input_nanos`.** The stage covers all per-frame input handling, not just polling; the old name was misleading. Source compatibility is not preserved — update field accesses and any pattern destructures.
- **`FrameTimings.frame_nanos` is now the explicit sum of disjoint stages** (`input + systems + layout + render + flush + seed_prev`) instead of a wall-clock measurement. Plugin `post_render` time is intentionally excluded so reporters don't inflate the budget they're measuring.
- **`FrameStats` and `FrameTimings` land before `Plugin::post_render`** is dispatched, so reporters that read them (e.g. `BudgetReportPlugin`) see the just-finished frame's stats instead of the previous frame's.
- **`FrameStats::p99`** now uses `((len * 99).div_ceil(100) - 1).min(len - 1)`, matching the standard nearest-rank definition. Small-window p99 values are slightly higher than before; tail-latency budgets may need re-tuning.
- **`FpsSummary` no longer pre-drains perf events.** Sinks that want per-span detail call `crate::perf::drain_events()` explicitly; this makes the mutual exclusion with `PerfReportPlugin` visible at the call site.
- **`no_std` perf recorder narrows its critical sections.** The clock function and event allocations run outside the lock; `drain_events` copies the ring atomically inside one critical section so concurrent `trace_span!` invocations can't tear the snapshot.
- `PerfReportPlugin::with_perfetto_writer(path)` is now a thin `std`-only wrapper around `with_perfetto_line_sink`; behaviour is unchanged.

### Fixed

- `FrameStats::p99` no longer underflows on small windows.
- Chrome-trace JSON escaping: span names with quotes, backslashes, or control characters previously produced invalid JSON that downstream parsers (e.g. `tools/esp-trace.py`) would silently drop.

## [0.18.0] - 2026-05-21

### Added

- **`FrameTimings` resource** (`mirui::ecs::FrameTimings`) — `App::run` writes a 7-stage breakdown each frame (`frame_nanos`, `event_poll_nanos`, `systems_nanos`, `layout_nanos`, `render_nanos`, `flush_nanos`, `seed_prev_nanos`). Plugins read via `world.resource()`.
- **`FrameStats` resource** (`mirui::ecs::FrameStats`) — 256-sample sliding window of `frame_nanos`. Exposes `avg / min / max / p99 / jitter` for tail-latency analysis.
- **`crate::perf::set_clock(fn)`** — clock plugins inject the time source so `trace_span!` / `#[trace_fn]` start recording on `no_std` targets. `StdInstantClockPlugin` calls it automatically.
- **`no_std` perf recorder** — 256-event ring buffer guarded by `critical_section`. Drains via `crate::perf::drain_events()`; `aggregate()` produces per-name stats.

### Changed

- **BREAKING: `FpsSummaryPlugin::with_sink`** signature changed from `fn(frames: u32, avg_render_ns: u64)` to `fn(FpsSummary<'_>)`. The new struct exposes per-stage averages, a borrow of `FrameStats`, and the drained `crate::perf` event list, so a single sink can report fps + tail latency + per-span detail.
- **BREAKING: `Plugin::post_render`'s `render_nanos`** now reports rasterization time only (excludes flush + `seed_prev_rects`). For end-to-end frame time, read `FrameTimings.frame_nanos`. Already shipped in v0.17.2; documented here for completeness.
- `crate::perf::aggregate` is now available on both `std` and `no_std`.

### Dependencies

- Adds `critical-section = "1.2"` (default-features = false) for the no_std recorder. Pulls `critical-section/std` automatically when the `std` feature is enabled.

## [0.17.3] - 2026-05-21

### Added

- **`mirui::prelude`** — re-exports `App`, layout types, `Color` / `Dimension` / `Fixed`, `Entity` / `World`, `WidgetBuilder`, theme tokens, and the `ui!` macro. Surface backends, plugins, and individual widget kinds stay on their canonical paths.
- **`mirui::components` re-exports widget types directly** — `use mirui::components::{Button, Slider, Switch};` instead of reaching into each submodule. The deeper `mirui::components::button::Button` path still works.

### Documentation

- README updated for the current API surface.

## [0.17.2] - 2026-05-21

### Fixed

- **`Plugin::post_render` `render_nanos` reports rasterization time only.** Flush and `seed_prev_rects` are excluded; both are still observable as the `frame.flush` and `frame.seed_prev` trace spans.

## [0.17.1] - 2026-05-21

### Added

- **`SystemSlot` enum** (`mirui::ecs::SystemSlot`) with variants `SimInput`, `DeltaTime`, `InteractionState`, `Animation`, `Timer`, `ScrollInertia`, `LazyList`, `TabPages`, `Normal`. `priority()` is `const`; `From<SystemSlot> for i32` is provided. Prefer this over the raw `run_order::FOO` constants in new code.

## [0.17.0] - 2026-05-21

### Changed

- **BREAKING: `App::with_theme` / `with_widget` / `with_widgets` / `with_default_widgets` / `with_default_systems` now take and return `&mut Self` instead of consuming `Self`.** Migration: replace `let mut app = App::new(b).with_X().with_Y();` with `let mut app = App::new(b); app.with_X().with_Y();` — split the constructor onto its own line, then chain the configurators on the binding.

## [0.16.3] - 2026-05-21

### Added

- **`InputFeedbackPlugin`** — opt-in cursor + rotary feedback overlays. Cursor mode `Dot` (default) draws a small circle following the pointer; rotary mode renders a magnetic-membrane water drop on the right edge that responds to rotary detents, wheel scroll, and rotary clicks.
- **`MagneticMembrane`** (`mirui::draw::membrane`) — path-generating helper for the rotary overlay; supports `Flat` and `Arc` boundaries.
- **`DrawCommand::FillPath`** — any `View` can now emit filled paths through `&mut dyn Renderer`.
- **`IgnoreHitTest`** marker (`mirui::widget`) — excludes an entity from `hit_test` while keeping it in layout and render.
- **`Style::absolute_at(rect)`** — convenience constructor for absolutely-positioned widget styles.

## [0.16.2] - 2026-05-20

### Added

- **Multi-touch recognizer events from raw pointer streams.** `GestureRecognizer` now emits `GestureEvent::Pinch { scale_delta, .. }` and `GestureEvent::Rotate { angle, .. }` from two-finger `PointerDown` / `PointerMove` / `PointerUp` sequences. `scale_delta` uses `Fixed64` so repeated incremental pinch updates do not drift under Q24.8 truncation.
- **`SimAction::pinch` and `SimAction::rotate_gesture`.** Simulated input can now drive multi-touch gestures through the normal input pipeline, including anchored gestures that clamp their center / span / radius to the target `ComputedRect`.
- **`gallery/examples/pinch_rotate_demo`.** Demonstrates simulated pinch + rotate, including live delta readout and visual `WidgetTransform` feedback.
- **`Transform::apply_rect`.** 2D affine transforms can now return transformed rect corners directly; `apply_rect_bbox` is derived from that quad.

### Fixed

- **2D transformed widgets now render and dirty correctly.** Dirty collection, full-render `PrevRect` seeding, culling, and HiDPI transformed fill/blit now account for 2D `WidgetTransform` bounds. This fixes stale pixels, clipped rotations, and double-scaled transformed rects on HiDPI surfaces.
- **2D transformed rect fills route through quad rendering.** Fill/border commands under non-translate 2D transforms now use the quad path instead of inverse-sampled rect fill, reducing visible edge jitter during rotation/scale.
- **Anchored multi-touch simulation no longer silently misses targets.** Wide anchored pinch/rotate gestures clamp generated virtual fingers inside the target rect, and out-of-bounds local centers are re-centered to the target.

## [0.16.1] - 2026-05-19

### Fixed

- **`hover_system` / `press_system` short-circuit when `PointerCursor` is unchanged.** v0.16.0 ran a full `hit_test` tree walk twice per frame regardless of input activity; on the ESP32-C3 three-body demo (lots of entities, no pointer input) that dropped fps from ~165 to ~120. v0.16.1 caches the last `(x, y, down, event_seq)` per system and returns immediately when nothing changed. Three-body fps recovers to the v0.15.3 baseline.

  Trade-off: a *static* cursor over *moving* widgets won't re-evaluate hover until the cursor itself moves. Demos that need that behaviour can bump `PointerCursor.event_seq` to invalidate.

### Changed

- **`interactive_states_demo` redesigned for visual clarity.** Each card now starts from its own dim base hue (green / red / blue) so the resting state already differentiates the three. State overlays sit on top: 8% / 12% on_surface for hover/press, 16% error tint for Errored, 38% surface blend for Disabled.

## [0.16.0] - 2026-05-19

Theme: **Interaction Polish**. v0.15.3 left `WidgetState::Hovered` / `Pressed` / `Error` as enum placeholders that fell through to the base colour. v0.16.0 wires them end-to-end: state markers, scheduling slot, free-hover input, and overlay routing.

### Added

- **`UserState` / `InteractionState` enum components** in `mirui::widget::state` (re-exported from `mirui::widget`). `UserState` is user-set (`Disabled` propagates to descendants, `Errored` is self-only). `InteractionState` is system-set (`Hovered`, `Pressed`).
- **`hover_system` / `press_system`** maintain `InteractionState` from `PointerCursor`. Hover only when `cursor.down == false`, press only when `down == true`. `with_default_systems` registers both.
- **`run_order::INTERACTION_STATE = 80`** slot between `DELTA_TIME` and `ANIMATION` for the new systems.
- **`Theme::resolve_in` / `blend_color_in` overlays** for the remaining states: `Hovered` = base + on_surface @ 8%, `Pressed` = base + on_surface @ 12%, `Error` = base + error @ 16%. Disabled keeps the existing 38% / 12% blend.
- **`gallery/examples/interactive_states_demo`** shows all four state transitions on one screen.

### Changed

- **SDL `MouseMotion` forwards `PointerMove` regardless of button state.** Previously only drag motions reached `PointerCursor`; that left `hover_system` permanently inert because the cursor never updated. `scroll_system` was already gated on `ScrollDragState.active`, so existing drag handling is unchanged.

### Removed (BREAKING)

- **`mirui::widget::Disabled` marker.** Migrate `world.insert(e, Disabled)` → `world.insert(e, UserState::Disabled)`, and `world.remove::<Disabled>(e)` → `world.remove::<UserState>(e)`. The `entity_or_ancestor_disabled` helper still exists and walks `UserState::Disabled` instead.

## [0.15.3] - 2026-05-19

### Removed (BREAKING)

- **`ColorToken::OnSurfaceDisabled`** — disabled is a state modifier, not a colour role. Migrate `Token(OnSurfaceDisabled)` → `Token(OnSurface)` and add a `Disabled` marker on the entity.
- **`Style.disabled_alpha`**, **`ViewCtx.disabled_alpha`**, and **`disabled_visual_system`** — `with_default_systems()` no longer registers the system; the field stops existing on `Style` and `ViewCtx`.

### Added

- **`WidgetState` enum** in `mirui::widget::theme` — `Enabled` / `Disabled` route today; `Hovered` / `Pressed` / `Error` are placeholders for follow-up minors and currently fall through to `Theme::resolve`.
- **`Theme::resolve_in(token, state) -> Color`** and **`ThemedColor::resolve_in(theme, state) -> Color`** — Disabled state blends text/icon roles to 38% on Surface and container roles to 12%, computed via `Color::lerp`. Output is opaque RGB so the renderer fast path skips per-pixel alpha modulation.
- **`Theme::blend_color_in(color, state) -> Color`** — applies the same Disabled blend (38% towards Surface) to a free-standing `Color`. `ThemedColor::Raw(c).resolve_in(theme, Disabled)` flows through it, so widgets carrying literal colours dim alongside token-routed ones.
- **`Color::blend_with(self, other, t)`** — self-style alias for `Color::lerp(a, b, t)`. New code reads better with the chain form; existing `Color::lerp(a, b, t)` callers stay valid.
- **`ViewCtx.state: WidgetState`** — `render_system` fills via parent walk for `Disabled`. Custom views read `ctx.state` and call `color.resolve_in(theme, ctx.state)`.

### Changed

- All built-in views — Style, Text, button / checkbox / progress_bar / slider / switch / tabbar / text_input — now resolve `ThemedColor` fields through `resolve_in(theme, ctx.state)`. Image stays at full opacity (the surrounding container conveys disabled state).
- `DrawCommand::Fill` / `Border` / `Label` `opa` returns to `255` across the built-in widget set; disabled tinting is precomputed in the resolved RGB, not a runtime alpha multiplier.

### Note

v0.15.2 (released ~8 hours before v0.15.3) introduced `Style.disabled_alpha` driving per-pixel `opa` modulation. That's a renderer hot path — every fill / blit had to multiply by alpha — and Disabled is a token-state route, not a transparency property. The fix-up window is narrow enough that v0.15.3 is a clean BREAKING bump rather than a deprecation cycle.

## [0.15.2] - 2026-05-19

### Added

- **`mirui::widget::Disabled` marker** disables interaction on the entity and its descendants. Layout and render still run, but pointer events are swallowed at `dispatch_input` entry, focus traversal skips, and visuals dim through `Style.disabled_alpha`. Walk semantics mirror `Hidden` — an ancestor carrying `Disabled` disables the whole subtree. Toggle by `world.insert(e, Disabled)` / `world.remove::<Disabled>(e)`.
- **`ColorToken::OnSurfaceDisabled`** joins the builtin token list as the 15th variant. Default values: dark `rgb(120, 120, 130)`, light `rgb(180, 180, 185)`, tracking Material 3's disabled token role.
- **`Style.disabled_alpha: Option<Opa>`** drives the runtime dim. `disabled_visual_system` (registered by `App::with_default_systems()`) walks every Style entity each frame and writes `Some(97)` (38% × 255, the M3 spec value) on Disabled subtrees, `None` elsewhere. Built-in `Style` background/border and the Text view multiply emitted command opa by this value; custom views opt in by reading `ViewCtx.disabled_alpha`.
- **`mirui::types::Opa` type alias** now carries a doc explaining the 0..=255 convention, and `Style.disabled_alpha` plus `ViewCtx.disabled_alpha` use the alias instead of bare `u8`.
- **`disabled_demo` gallery example** demonstrates toggling `Disabled` on a card, the visual dim effect, and the swallowed gesture path.

### Changed (BREAKING)

- **`ViewCtx` gains a `disabled_alpha: Opa` field.** Code that *constructs* `ViewCtx { ... }` directly (test fixtures, custom render dispatch) must add `disabled_alpha: 255` — `255` for normal entities. User views that just receive a `&mut ViewCtx` (the common case via `render_system`) keep building. New views should multiply emitted command `opa` by `ctx.disabled_alpha`.

### Note

v0.15.2 dims Style-derived colours (`bg_color` / `border_color` / `Text`). Built-in widgets that emit their own fill (Slider track, Switch thumb, ProgressBar bar, etc.) currently render at full alpha when their parent carries `Disabled` — only the surrounding Style fills dim. A future minor will thread `disabled_alpha` through every built-in widget's draw path.

## [0.15.1] - 2026-05-19

### Added

- **`#[mirui::system]` attribute macro** for ergonomic system registration. Annotating `fn(&mut World)` generates a sibling module sharing the fn ident with a `pub const fn system() -> System` constructor. Direct fn calls remain valid (value namespace) while `fn_name::system()` exposes the metadata builder (type namespace) and is `const`-callable for `with_systems` arrays. Defaults: `name` follows the fn ident; `order` falls back to `run_order::NORMAL`. Override either with `#[mirui::system(name = "...", order = ANIMATION)]`.
- **LazyList view auto-registration.** `mirui::components::lazy_list::view()` joins the default registry as a `systems_only` view, matching tab_pages. Demos no longer need `app.add_system(lazy_list_system::system())` — `with_default_widgets()` is enough.
- **`mirui::perf` span tracing infrastructure** with `trace_span!("name")` (RAII) / `trace_span!("name", { block })` / `#[trace_fn]`. On `std` builds spans land in a thread-local ring; `no_std` paths compile to no-ops. `SystemScheduler::run_all` records per-system call count and total wall-clock when a `MonoClock` is wired.
- **`PerfReportPlugin`** prints a console summary on demand and can `with_perfetto_writer(W)` to dump Chrome trace ndjson (drag into ui.perfetto.dev). Exposes `SystemPerfSnapshot` and `PerfResetFlag` resources for in-app dashboards.
- **`SlowSurface<S>` host harness** simulates SPI display latency on the desktop, so frame-budget regressions surface in SDL runs instead of waiting for ESP. Default `NS_PER_PIXEL_SPI_80MHZ_RGB565 = 200` matches a typical RGB565 panel.
- **Software renderer fast path.** `fill_axis_aligned` writes the first scanline then row-replicates without any per-frame `Vec::with_capacity`, taking host fills from ~870 µs/call to ~6.7 µs/call (87× speed-up on the perf_collect scenario). The macro tooling (`#[trace_fn]`, `trace_span!`) is what surfaced this hotspot.

### Changed

- **System registration** across mirui internals (switch / text_input / tab_pages / timer / scroll_inertia / sim_input / sim_timeline / sync_delta_time_ms / lazy_list) now uses `#[crate::system(order = SLOT)]` and `with_systems(const { &[fn::system()] })` instead of explicit `System::new` calls and free-standing `const SYSTEMS` arrays. End-user demos pick up the same form: `app.add_system(my_system::system())`.
- **`mirui-macros` is now a normal dependency** of `mirui` (was dev-only). Library code uses `trace_fn!`/`trace_span!`/`#[system]`, so users get the macros automatically with no opt-in.

### Fixed

- **Scroll demos lost throw animation after v0.15.0** because the new prioritised scheduler doesn't carry `scroll_inertia` unless `with_default_systems()` is called. nested_scroll, scroll, lazy_list, lazy_list_snapshot, snapshot_cover_flow, and cover_flow now wire it explicitly.

## [0.15.0] - 2026-05-19

### Added

- **`mirui::ecs::System` struct + `mirui::ecs::run_order` named slots**. `System` carries a name, a priority, and the `fn(&mut World)`. `run_order` exposes the standard frame phases — `SIM_INPUT` (50), `DELTA_TIME` (60), `ANIMATION` (150), `TIMER` (150), `SCROLL_INERTIA` (250), `LAZY_LIST` (350), `TAB_PAGES` (350), `NORMAL` (500). Lower runs earlier each frame; registration order breaks ties at the same priority. Pick a slot by role; the spacing leaves room for user systems between built-ins.
- **`App::with_default_systems`** now bundles `delta_time` (dt sync), `timer` (declarative timers), and `scroll_inertia` (the inertia spring tick) at their respective `run_order` slots. Demos that previously hand-registered `mirui::anim::sync_delta_time_ms` can drop the call.

### Fixed

- **Inertia spring tail no longer leaves residue.** `scroll_inertia_system` previously gated its `Dirty` mark on `(new - old).abs() >= 1px`, which silently dropped sub-pixel writes during a settling spring even though `ScrollOffset` itself was still changing. Across a tail that adds up to several visible pixels, so the screen kept rendering the position from when the spring launched while ScrollOffset had already snapped to its target. Now any actual numeric change marks Dirty and lets the dirty pass repaint.
- **`Spring::retarget` is idempotent on the same target.** Calling `retarget(0, ...)` every frame while the spring is rebounding past a boundary used to reset `origin = position` each call, collapsing the `is_settled` span toward zero so the spring stalled a pixel out of bounds forever. Same-target calls are now a no-op (the optional config still applies for mid-flight curve swaps), and the boundary rebound converges cleanly.
- **LazyList no longer exposes blank strips during fast drags.** `lazy_list_system` ran in the `systems` phase, which used to execute *before* event/inertia mutated `ScrollOffset`. The same-frame render then saw the new scroll value but the old row positions, so rows entering the viewport hadn't been re-bound. Reordering `systems.run_all` to run after event dispatch and the inertia tick (driven by the new prioritised scheduler) lets `lazy_list_system` slot in at `run_order::LAZY_LIST` and observe the post-event state immediately.

### Migration from v0.14.3

**`add_system` signature changed.** Bare function pointers no longer work:

```rust
// before
app.add_system(my_system);
app.add_system(mirui::anim::sync_delta_time_ms);

// after
app.add_system(System::new("my_system", run_order::NORMAL, my_system));
// dt sync is now part of with_default_systems(); drop the explicit add.
let mut app = App::new(backend)
    .with_default_widgets()
    .with_default_systems();
```

`View::with_systems` likewise expects `&'static [System]` instead of `&'static [fn(&mut World)]`. Custom widgets that contributed systems (cursor blink, tab page visibility, switch animation) need to wrap their fns in `System::new`.

The main `App::run` loop now executes `systems.run_all` *after* event/gesture dispatch (previously it ran before). User systems that observed `ScrollOffset`, `TabBar.selected`, or any other input-driven state will now see this frame's mutations same-frame; systems that produced events for downstream handlers should register at `run_order::SIM_INPUT` (50) so they still run early.

`scroll_inertia_system` is no longer hard-called between event polling and render — it's a normal system at `run_order::SCROLL_INERTIA`, registered automatically by `with_default_systems`. Apps that opt out of `with_default_systems` must register it manually.

## [0.14.3] - 2026-05-18

### Added

- **`mirui::types::DimPoint`**: 2D point with each axis as a `Dimension` (px / percent / auto / content). Resolves against a parent rect into concrete pixel coordinates. `From<Point>` keeps existing fixed-pixel call sites working; `From<(X, Y)>` lets ergonomic literals like `(64, 7)` flow into APIs that take `impl Into<DimPoint>`.
- **`mirui::event::PointerCursor`**: World resource holding the last screen-space pointer position seen by `dispatch_input`, with an `event_seq` counter that bumps on PointerDown / PointerUp (PointerMove leaves it). Single source of truth for "where is the cursor" across sim and real input.
- **`SimAction::tap(point)` / `drag(from, to, dur, ease)` / `wait(ms)`** + **`.on(entity)`** chain: builder API replacing the v0.11.1 enum-variant style. Each ctor returns `SimAction` directly; `.on(entity)` shifts the point's coord system to the entity's local rect, so anchored taps and drags survive layout changes. Coordinate inputs accept `impl Into<DimPoint>` — `Point::new(64, 7)`, `(64, 7)`, `DimPoint::CENTER`, and `DimPoint::percent(10, 50)` all work.
- **`SimAction::TapAction` / `DragAction`** structs (re-exported from `event::sim`): the wrapped values behind `tap(...)` / `drag(...)` for code that wants to inspect the configured action.

### Fixed

- **`render_dirty` path now refreshes ComputedRect** every frame. Previously `update_layout` only ran inside `App::render` (transient backends like SDL); persistent backends (ESP32, embedded LCDs) took the `render_dirty` path which never wrote ComputedRect back into ECS, so any consumer reading the component (sim TapOn, slider drag math, gesture fallbacks) saw stale coordinates from the single startup-frame full render. The fix piggybacks `write_computed_rects` onto the layout pass `collect_dirty_region` was already running — same data, no extra work.
- **Scroll containers with `elastic: false` no longer drift past the content edge**. The drag handler always ran the elastic-resist dampener, which only slowed overscroll, never blocked it; the spring on PointerUp was gated on `elastic` so non-elastic configs left the offset stuck out of bounds, and the next drag would push it further until the list disappeared off-screen. Drag now hard-clamps to `[0, max]` when `elastic = false`.

### Migration from v0.14.2

`SimAction` enum changed from `Tap(Point) | Drag { from, to, ... } | Wait(u32)` to `Tap(TapAction) | Drag(DragAction) | Wait(u32)`. Existing tests and demos using the variants directly need to switch to the constructors:

```rust
// before
SimAction::Tap(Point::new(64, 7))
SimAction::Drag { from: Point::new(20, 80), to: Point::new(100, 80), duration_ms: 600, ease: ease::linear }
SimAction::Wait(500)

// after
SimAction::tap((64, 7))
SimAction::drag((20, 80), (100, 80), 600, ease::linear)
SimAction::wait(500)

// new ergonomic form
SimAction::tap(DimPoint::CENTER).on(switch_entity)
SimAction::drag(DimPoint::percent(10, 50), DimPoint::percent(90, 50), 600, ease::linear).on(slider_entity)
```

The internal `event_seq` field on `PointerCursor` is new; resources holding `PointerCursor` from prior versions don't exist (the resource itself is new).

## [0.14.2] - 2026-05-18

### Added

- **`mirui::timer`** module: `Timer` ECS component, `TimerMode` enum (`After` / `Every` / `Repeat { remaining }` / `Until { deadline_ms }`), and a generic `timer_system` that drives every timer in the World from one walker. Time source is `MonoClock::now_ms()` with `wrapping_sub` comparisons, so schedules survive the 49.7-day u32 epoch wrap as long as `period_ms < 2^31`.
- **`Timer` ctors**: `Timer::after(ms, cb)` / `Timer::every(ms, cb)` / `Timer::repeat(times, ms, cb)` / `Timer::until(deadline_ms, period_ms, cb)`. Callbacks are bare `fn(&mut World, Entity)` — no closure capture; pair with marker components to thread state.
- **`Timer::pause(now_ms)` / `resume(now_ms)`**: idempotent. Resume pushes `next_at_ms` forward by the paused duration so the timer effectively slept through the pause.
- **`mirui_macros::timer!`** macro: declarative sugar over the four ctors. `timer!(Cycle, every: 3_000, |w, e| { ... })` expands to a unit struct with `Cycle::install(&mut World) -> Entity`. Schedule keywords: `after: ms`, `every: ms`, `repeat: N every: ms`, `until: D every: ms`. All four share the generic `timer_system`, so stamping out N invocations doesn't grow the binary.
- **`App::with_default_systems()`**: registers `anim::sync_delta_time_ms` and `timer::timer_system` in one call. Mirrors `with_default_widgets`. Both inner systems no-op when their component / resource is absent, so this is safe to call even if the app uses neither.

### Changed

- `gallery/examples/animation_demo` and other anim consumers can drop their explicit `app.add_system(anim::sync_delta_time_ms)` once they switch to `.with_default_systems()`. The standalone function stays public for apps that prefer to compose their own system list.

### Fixed

- `cargo xtask release` no longer aborts when a patch leaves `mirui-macros` unchanged. The publish step's "already on crates.io" detection now matches both the `already uploaded` and `already exists` wordings cargo emits.



### Added

- **`Theme::with(token, color)`** / **`Theme::with_many(pairs)`**: owning chainable builders next to the existing borrow-mut `set`. Lets palette factories spell `Theme::dark().with(Token, color)…` or seed several tokens from any iterable in one call.
- **`mirui::widget::theme::set_theme(world, theme)`**: free function that hot-swaps the active palette — replaces the World's `Theme` resource, finds the active root, and flags the live tree for repaint. Callable from gesture handlers and systems where an `App` reference isn't available.
- **`App::set_theme(theme)`**: thin forwarder around the free function above, for the common `app.set_theme(...)` style in `main`.
- **`widget::dirty::mark_subtree_dirty(world, root)`**: public helper that flags every entity in the subtree rooted at `root`. Exposed for any global property change (viewport resize, density swap) that needs to invalidate the whole scene.
- **`widget::WidgetRoot`**: World resource cached by `App::set_root` so handlers and systems can reach the active root without an `App` reference.

### Changed

- `gallery/examples/theme_swap_demo` collapses its tap handler to a single `theme::set_theme(world, ...)` call (gone: in-demo recursive `mark_subtree_dirty`, manual `Children` query, hand-walked Dirty insertion). The three palette factories build through `Theme::with` / `with_many` instead of mut-borrow chains.

## [0.14.0] - 2026-05-18

### Added

- **`ColorToken`** (`mirui::widget::theme::ColorToken`): an enum of fourteen builtin tokens (`Primary`, `OnPrimary`, `Secondary`, `OnSecondary`, `Tertiary`, `OnTertiary`, `Surface`, `OnSurface`, `SurfaceVariant`, `OnSurfaceVariant`, `Success`, `Error`, `Outline`, `Shadow`) plus `Custom(&'static str)` for user-defined tokens. `ColorToken::custom("name")` is a `const fn` so user code can declare module-level constants.
- **`ThemedColor`** (`mirui::widget::ThemedColor`): an enum wrapping either a fixed `Color` (`Raw`) or a `ColorToken` reference (`Token`). Resolves to a concrete `Color` against a `Theme` at render time. Implements `From<Color>` and `From<ColorToken>`, so any builder method taking `impl Into<ThemedColor>` accepts both literal colours and token references.
- **`Theme::set(token, color)`** / **`Theme::resolve(token) -> Color`** / **`Theme::unset(token)`**: uniform API for both builtin and custom tokens. Internally `Theme` stores builtins as struct fields (fast path) and custom tokens in a `BTreeMap`, but the public surface is the same regardless. `Theme::unset` is a no-op for builtins (which always have a value).
- **`Style::set_bg_color`** / **`set_border_color`** / **`set_text_color`** / **`clear_bg_color`** / **`clear_border_color`**: ergonomic setters for runtime mutation that accept `impl Into<ThemedColor>`. Replace `style.bg_color = Some(c.into())` with `style.set_bg_color(c)`.

### Breaking

Every colour field across the public API switches from `Option<Color>` (or `Color`) to `ThemedColor` or `Option<ThemedColor>`. The default values point at semantic tokens, so widgets follow the active `Theme` automatically. Per-instance overrides now accept either a literal `Color` or a `ColorToken` through the `impl Into<ThemedColor>` builder signature.

| widget / type | field | before (v0.13.1) | after (v0.14.0) default |
|---|---|---|---|
| Button | normal_color | `Option<Color>` (`None` → `theme.surface_variant`) | `ThemedColor::Token(SurfaceVariant)` |
| Button | pressed_color | `Option<Color>` | `Token(Primary)` |
| Checkbox | checked / unchecked_color | `Option<Color>` | `Token(Primary)` / `Token(SurfaceVariant)` |
| ProgressBar | fill / track_color | `Option<Color>` | `Token(Primary)` / `Token(SurfaceVariant)` |
| Slider | fill / track / thumb_color | `Option<Color>` | `Token(Primary)` / `Token(SurfaceVariant)` / `Token(OnPrimary)` |
| Switch | on / off / thumb_color | `Option<Color>` | `Token(Success)` / `Token(SurfaceVariant)` / `Token(OnPrimary)` |
| TabBar | indicator_color | `Option<Color>` | `Token(Primary)` |
| TextInput | text / placeholder / cursor / focus_border_color | `Option<Color>` | `Token(OnSurface)` / `Token(OnSurfaceVariant)` / `Token(OnSurface)` / `Token(Primary)` |
| Style | bg_color | `Option<Color>` | `Option<ThemedColor>` (default `None`) |
| Style | border_color | `Option<Color>` | `Option<ThemedColor>` (default `None`) |
| Style | text_color | `Option<Color>` (`None` → hardcoded `rgb(255,255,255)` in render) | `ThemedColor` (default `Token(OnSurface)`, always paints) |

`Theme` itself loses its public field access. Code reading `theme.primary` directly migrates to `theme.resolve(ColorToken::Primary)`; code writing `theme.primary = c` migrates to `theme.set(ColorToken::Primary, c)`. The Theme builder methods (`Theme::dark`, `Theme::light`) keep working unchanged.

Migration template:

```rust
// before
let mut t = Theme::dark();
t.primary = Color::rgb(255, 0, 0);

// after
let mut t = Theme::dark();
t.set(ColorToken::Primary, Color::rgb(255, 0, 0));
```

```rust
// before — colour pinned to the success token at construction
let theme = world.resource::<Theme>().unwrap();
let s = Slider::new(0, 100).with_fill_color(theme.success);
//   ^^ frozen at construction; subsequent theme swaps do not update it.

// after — slider's fill tracks success across theme swaps
let s = Slider::new(0, 100).with_fill_color(ColorToken::Success);
```

### Examples

- `gallery/examples/theme_swap_demo.rs` simplified: dropped the `ThemedSurface` / `ThemedOnSurface` marker components and the `theme_style_system` workaround that was needed in v0.13.1. Now `Style.bg_color` and `Style.text_color` are `ThemedColor` so binding them to a token is one line. Adds a `Custom("accent")` token bound by every preset theme; the demo's accent swatch reads `bg_color: ACCENT` directly.

### Internal

- `install_default_registry` (test-only helper) now seeds `Theme::default()` so render-system unit tests that build a `World` directly get the resource that `ViewCtx::theme` expects.
- 197 unit tests + 4 integration tests + 9 gallery snapshots all pass; snapshots remain pixel-equal across the migration because every fixture sets `text_color` explicitly. The `Style.text_color` default change from a hardcoded white fallback to `Token(OnSurface)` only affects code that didn't set it explicitly.
- ESP `demo-widgets` binary grows ~6 KB (504 KB → 510 KB) for the BTreeMap addition. Acceptable headroom on the 4 MB partition.

## [0.13.1] - 2026-05-18

### Added

- **`Theme` resource** (`mirui::widget::Theme`) carrying twelve semantic colour tokens: `primary`, `on_primary`, `secondary`, `on_secondary`, `tertiary`, `on_tertiary`, `surface`, `on_surface`, `surface_variant`, `on_surface_variant`, `success`, `error`, `outline`, `shadow`. Eight cover the existing built-in widgets; four (`secondary` / `tertiary` / `outline` / `shadow`) are reserved up front so future widgets don't force another `Theme` shape change.
- **`Theme::dark()`** (the default) and **`Theme::light()`** ship with the crate. `App::new` automatically inserts `Theme::default()` so render fns can rely on the resource being present.
- **`App::with_theme(Theme)`** builder. Runtime swap via `world.insert_resource(...)` also works (callers should mark widgets `Dirty` themselves; automatic invalidation is a follow-up).
- **`ViewCtx::theme(&self, world: &World) -> &Theme`** accessor for render fns. Render fns that don't read the theme don't pay the resource lookup.

### Breaking

Every built-in widget's colour fields are now `Option<Color>`. `None` means "fall through to the active `Theme`"; `Some(c)` is a per-instance override. Each widget's `::new()` constructor drops its colour arguments; per-colour builder methods cover overrides.

```rust
// before (v0.13.0)
let s = Slider::new(Fixed::ZERO, Fixed::from_int(100));
//   colour fields hardcoded to literal RGB inside ::new

// after (v0.13.1)
let s = Slider::new(Fixed::ZERO, Fixed::from_int(100));
//   colour fields default to None; render falls through to theme.primary etc.

// per-instance override
let s = Slider::new(Fixed::ZERO, Fixed::from_int(100))
    .with_fill_color(Color::rgb(255, 100, 100));
```

Migration table:

| widget | before | after |
|---|---|---|
| `Button` | `Button::new(normal, pressed)` | `Button::new()` + `.with_normal_color` / `.with_pressed_color` |
| `Checkbox` | `Checkbox::new(checked, unchecked)` | `Checkbox::new()` + `.with_checked_color` / `.with_unchecked_color` |
| `ProgressBar` | `ProgressBar::new(fill, track)` | `ProgressBar::new()` + `.with_fill_color` / `.with_track_color` |
| `Slider` | `Slider::new(min, max).with_colors(track, fill, thumb)` | `Slider::new(min, max)` + `.with_track_color` / `.with_fill_color` / `.with_thumb_color` |
| `Switch` | `Switch::new().with_colors(on, off, thumb)` | `Switch::new()` + `.with_on_color` / `.with_off_color` / `.with_thumb_color` |
| `TabBar` | `TabBar::new(n).with_indicator(color, height)` | `TabBar::new(n)` + `.with_indicator_color` / `.with_indicator_height` |
| `TextInput` | `TextInput::new()` (literal defaults) | `TextInput::new()` + `.with_text_color` / `.with_placeholder_color` / `.with_cursor_color` / `.with_focus_border_color` |

`Theme::dark()` reproduces the v0.13.0 hardcoded palette byte-equivalently — apps that didn't pass custom colours render pixel-identically across the upgrade. `Slider::with_colors(t, f, h)` and `Switch::with_colors(o, off, th)` and `TabBar::with_indicator(c, h)` three-arg helpers are gone; their two/three component builders cover the same need with one role per call.

`Style.text_color` / `Style.bg_color` / `Style.border_color` are unchanged. They're entity-level overrides and don't fall through to `Theme`.

### Examples

- New `gallery/examples/theme_swap_demo.rs` — three picker buttons swap between dark / light / a custom palette at runtime; the showcase below (Slider, Switch, Checkbox, ProgressBar, TextInput, TabBar) repaints in the new palette on the next frame.

### Internal

- `View` constructor builders (`View::new`, `.with_attach`, `.with_systems`) carried over from v0.13.0 made every per-widget migration mechanical — no changes to `app.rs`, `render_system.rs`, or `widget_input.rs`.
- All six gallery snapshots and three `text_input_snapshot` cases pixel-equal across the upgrade.
- ESP `demo-widgets` binary unchanged at 504 KB.

## [0.13.0] - 2026-05-17

### Breaking

Widget registry refactor — `App::new` no longer auto-installs every shipped widget, `View` is constructed through `View::new` + builder methods instead of struct literal, and the user-facing widget API condenses from four methods (`with_widget` / `with_default_widgets` / `register_view` / `register_default_widgets`) down to two.

Migration:

1. **`App::new(backend)` now returns an empty registry.** Recover the pre-v0.13 behaviour with `.with_default_widgets()`:
   ```rust
   // before
   let mut app = App::new(backend);
   // after
   let mut app = App::new(backend).with_default_widgets();
   ```
   For a leaner binary, skip `with_default_widgets()` and chain only the widgets you actually need.

2. **`App::register_view(view)` is now `App::with_widget(view)` (owned `self`).** Use it to add user-defined widgets next to the built-ins:
   ```rust
   let mut app = App::new(backend)
       .with_default_widgets()
       .with_widget(my_diamond::view());
   ```

3. **`View` struct fields are private; use `View::new` + builders.**
   ```rust
   // before
   View {
       name: "Diamond",
       priority: 60,
       render: diamond_render,
       auto_attach: None,
       systems: &[],
   }
   // after
   View::new("Diamond", 60, diamond_render)
       .with_attach(diamond_attach)   // optional
       .with_systems(&[my_system])    // optional
   ```
   Marker widgets (no rendering, only systems) keep `View::systems_only(name, &[…])`.

4. **`view.systems` slice no longer reachable from the App side.** `View::install` is the new install hook — App calls `view.install(&mut world, sink)` and `View` decides what to push into the scheduler. User code should never have read `view.systems` directly, but if you did, switch to `view.name()` for diagnostics or accept that the rest of the fields are no longer part of the public API.

### Changed

- **Per-widget gesture / key handlers and the cursor-blink resource live next to their renderers.** `button_handler`, `checkbox_handler`, `tabbar_handler`, `progress_bar_handler`, `textinput_gesture_handler`, `textinput_key_handler`, `cursor_blink_system`, and `CursorBlinkPhase` moved from `src/event/widget_input.rs` to the corresponding `src/components/<x>.rs` files. `CursorBlinkPhase` and `cursor_blink_system` are still re-exported from `event::widget_input` for backwards compatibility — the canonical path is now `mirui::components::text_input`.
- **Widgets contribute their own per-frame systems through `View`.** Switch's three animation drivers and `tab_pages_system` are no longer hard-coded in `App::with_factory`; each widget's `view()` constructor declares the systems it needs and `App` drains them at registration time.
- **`gallery/text_input_demo.rs`** no longer needs `app.add_system(cursor_blink_system)` — the `TextInput` view registers it automatically.

### Removed

- `App::register_view` / `App::register_default_widgets` (replaced by `with_widget` / `with_default_widgets`).
- `crate::widget::view::default_registry` (use `ViewRegistry::with_builtins` for non-`App` test fixtures, `App::with_default_widgets` for production).
- `ViewRegistry::register` / `ViewRegistry::sort_by_priority` (collapsed into `ViewRegistry::insert`, which keeps the vec sorted on each insertion).
- `ViewRegistry::all_systems` (the App side calls `view.install` per view; nobody else needed the bulk view).

## [0.12.3] - 2026-05-17

### Changed

- **`render_system::draw_tree` collapsed into `draw_tree_offset`.** The two walkers were near-duplicates — `draw_tree` was just `draw_tree_offset` specialised to `(0, 0)` offsets, and recursion already passed through the offset variant after the first frame. The two render entry points now call `draw_tree_offset` with `Fixed::ZERO` offsets directly. Pixel-equal across all gallery snapshots; ESP three-body per-frame timing unchanged; binary shrinks by ~14 KB.

### Examples

- New `gallery/examples/custom_view_demo.rs` — a fully user-defined widget (`Diamond`, four stroked Lines) registered through `App::register_view`. Demonstrates parity with built-in views: zero core changes required to ship a new widget kind. Tap any diamond to cycle through three colours.

## [0.12.2] - 2026-05-17

### Fixed

- **`hit_test` mis-routed pointer events when a Hidden subtree carried a non-zero `ScrollOffset`.** `build_rects` skipped Hidden subtrees but `compute_scroll_offsets`, `compute_transforms`, and `compute_transforms_3d` did not. They share the same per-entity Vec indexed by walk order, so any Hidden subtree's scroll/transform leaked into a visible cousin's slot. Symptom in v0.12.1's ESP `demo_widgets`: the Switch toggle in tab 2 worked the first time and silently dropped on later cycles after the LazyList in tab 0 had been scrolled. Fix: gate every recursive walker on the same `Widget && !Hidden && Style` triple `build_rects` uses, and document the per-entity-Vec walk-alignment invariant at the top of `event::hit_test`.

### Tests

- New unit and integration tests for systems whose regressions tend to be invisible until ESP runtime:
  - `hit_test_skips_hidden_subtree_scroll_offset` — minimal 5-entity tree that pins the walk-alignment invariant the v0.12.2 fix introduced.
  - `spring_settle_stress_1000` — 1000 randomised `(from, to, duration, bounce)` combinations must converge within `3 × duration` (excluding the documented unstable `bounce ≥ 0.8` region). Catches integration blow-ups and stiffness/damping table regressions.
  - `switch_n_tap_toggles_n_times` — 100 sequential Tap events must produce exactly 100 toggles.
  - `slider_handler_clamps_ratio_at_boundaries` — 7 probe positions (±1 px around the rect edges, plus far outside) all keep `ratio` in `[0, 1]`.
  - `tests/sim_demo_widgets.rs` — a host-only end-to-end smoke test that assembles TabBar + Slider + Switch through the public API and drives synthetic Taps through the same `dispatch_input` + `bubble_dispatch` path `App::run` uses. Build breaks if any of `Slider`, `Switch`, `TabBar`, `dispatch_input`, `bubble_dispatch`, `attach_widget_input_handlers`, `install_default_registry`, or `render_system::update_layout` becomes inaccessible to a third-party crate.

## [0.12.1] - 2026-05-16

### Added

- **Checkbox / ProgressBar / TabBar / TextInput / Image / Text now ship as registered `View`s** alongside v0.12.0's Button + Style. Each kind owns its render fn and (where applicable) auto_attach fn in `components/<name>.rs`; `App::default_views()` registers them all at startup. Built-ins:
  - Button (priority 40), Checkbox (40)
  - Style (50)
  - ProgressBar (60), TabBar (60), TextInput (70), Image (70), Text (80)
- `mirui::components::text::Text` is the new home for the `Text` component.

### Changed

- **`Text` component moved**: `mirui::widget::Text` → `mirui::components::text::Text`. **Breaking** for any user code importing the old path. Same `pub struct Text(pub Vec<u8>)` definition; only the path changed. The relocation aligns Text with every other widget kind (`components::<name>` is now the universal home for built-in widgets).
- **`render_system.rs` walker no longer issues `DrawCommand`s directly** — every paint flows through a registered view. The two duplicated render walkers (`draw_tree` for absolute coords, `draw_tree_offset` for scrolled descendants) shrank from 1262 to 942 lines (-25.4%). The if-else cascade in `attach_widget_input_handlers` is gone too — `auto_attach` runs against the registry.
- **`textinput_gesture_handler` / `textinput_key_handler` / `tabbar_handler` / `progress_bar_handler` / `checkbox_handler` / `button_handler`** are now `pub(crate)` instead of `fn`-private, so the per-kind `*_attach` fns in their respective `components/<name>.rs` files can install them. They're not part of the public API.

## [0.12.0] - 2026-05-16

### Added

- **`View` registry** — a per-kind dispatch entry (`render` fn pointer + optional `auto_attach` fn pointer + `priority: u8`) lifted out of the if-else chains in `render_system.rs` and `widget_input.rs`. Built-in widgets register through `App::default_views()`; user-defined kinds register via `App::register_view(my_kind::view())`. New `widget::view` module exports `View`, `ViewRegistry`, `ViewCtx`, `ViewRender`, `ViewAttach`, and `install_default_registry(&mut World)` (the last is for tests that build a `World` without `App`).
- **`ViewCtx.bg_handled` mutable flag**: explicit-bg widgets (e.g. Button) emit their own background fill and set the flag; the generic Style stage sees it and skips its own bg fill while still emitting a border. Replaces the old Button/Checkbox-bg cascade hardcoded into `style_render`.
- **Button now ships as a registered `View`** (priority 40). `components::button::view()` returns the entry; `button_render` emits its current-state fill, `button_attach` installs the gesture handler if user code hasn't.
- **Style ships as a registered `View`** (priority 50, no `auto_attach`). `widget::style_view::view()` returns the entry; `style_render` reads `ctx.bg_handled` to decide whether to emit a bg fill.

### Changed

- **`mirui::components::tab_view` module renamed to `mirui::components::tab_pages`**, and `tab_view_system` renamed to `tab_pages_system`. **Breaking change**: user code importing `mirui::components::tab_view::TabContent` or the system fn needs to swap the module path. The `TabContent` struct itself is unchanged. The rename frees the `View` noun for the registry abstraction so "View as widget kind definition" doesn't clash with "View as UI instance" reading inherited from iOS-style `tab_view`.
- **Render walkers (`draw_tree` / `draw_tree_offset`) now dispatch through the `ViewRegistry`** before falling back to the legacy hardcoded path for widget kinds that haven't migrated yet (`ProgressBar`, `TabBar`, `TextInput`, `Image`, `Text`). Snapshot output is pixel-equal across `tabbar_*`, `text_input_*`, `lazy_list_*`. ESP three-body baseline 5.45-6.16 ms (≤ 6.5 ms target, no regression).
- **`attach_widget_input_handlers` runs registry-driven `auto_attach` first**, then falls back to its existing cascade for unmigrated kinds. The Button branch is now driven by `button::view().auto_attach`; user-supplied `GestureHandler` overrides still win in both paths.
- **`style_view::style_render` no longer reads Button**; the bg cascade for Checkbox stays inline temporarily until Checkbox migrates.

## [0.11.5] - 2026-05-16

### Added

- **`Hidden` marker component** (`src/widget/visibility.rs`): toggling `Hidden` on an entity skips it and its entire subtree in layout, rendering, and hit-test (`display: none` semantics — siblings collapse up). Toggle by inserting or removing the marker; the existing dirty-region machinery handles the repaint on transition. Generic primitive — modal / accordion / conditional UI all build on it.
- **`TabContent { tab_bar, index }` component** + **`tab_view_system`** (`src/components/tab_view.rs`): pair an entity with a `TabBar` and a tab index. The built-in system, registered by default in `App::with_factory`, drives a 220 ms `Tween` on every `TabBar` whose `selected` changed (writing `indicator_offset`) and flips `Hidden` on every `TabContent` so only the active page is visible. `TabContent` entities can live anywhere in the tree, not just under the `TabBar`.

### Changed

- **TabBar demos drop the user-side `AnimateTabIndicator` macro and `LastTab` observer**: every v0.11.3 TabBar demo was duplicating an `animate!`-defined indicator slider plus an observer system to detect `selected` changes. That pattern is now built in. Existing user code can delete the macro and the observer; just attach `TabContent { tab_bar, index }` to each page entity.
- **Examples moved into a `gallery/` workspace member crate**. Root `Cargo.toml` no longer carries 35 `[[example]]` blocks; Cargo's `autoexamples` picks every `gallery/examples/*.rs`. Adding a new example is one new file in `gallery/examples/` and nothing else. Run with `cargo run -p gallery --example <name>`. `mirui`'s own `default-features` stay `["quad-aa"]` (no implicit `sdl` pull), so embedded consumers are unaffected. `sdl_gpu_demo` is the one example still requiring an explicit `[[example]]` block — it gates on the `sdl-gpu` feature inside `gallery/Cargo.toml`.
- **Snapshot examples write to `MIRUI_SNAPSHOT_DIR`** (env var) when set, otherwise to the current working directory. No source-level hardcoded output paths.

## [0.11.4] - 2026-05-16

### Changed

- **`Spring::is_settled` is now amplitude-aware**: threshold scales with the spring's own travel (`span/200` for distance, `2·span/sec` for velocity), with `Fixed::ONE` as the floor. The old absolute pixel thresholds (`dist < 1 && v < 50`) treated any normalized 0..1 spring as already-settled, which is why the slider example's switch bg fade had to use `Tween` as a workaround. Both desktop and ESP demos are back on `Spring`; ESP traces now show continuous `t` (e.g. `0.008 → 0.039 → … → 0.92`).
- **`Spring::retarget` re-anchors the spanScale origin** to the live position, so subsequent retargets pick up the new amplitude rather than the original `from → target` span.
- **`ColorFormat::ARGB8888` renamed to `ColorFormat::RGBA8888`** to match the actual `[r, g, b, a]` byte order. **Breaking change**: every caller of the old variant name needs to swap. ESP demos already use `RGB565Swapped` and are unaffected.
- **v0.11.3 widget demos rewritten with `ui!` + enchant blocks**: `text_input_demo`, `text_input_snapshot`, `lazy_list_demo`, `lazy_list_snapshot` were hand-rolling `WidgetBuilder + Parent + Children::insert`; they now use the DSL the way `slider_switch_demo` and `demo_widgets` do. `LazyList`'s pool entities go through `walk` and the `Children` list is read back to populate `LazyListPool`.

### Removed

- `DeltaTime(f32)` and `ElapsedTime(f32)` resources. They were registered in `App::with_factory` but never written or read by any system or example. `DeltaTimeMs(u16)` is the only delta-time resource the animation pipeline uses.

## [0.11.3] - 2026-05-15

### Added

- **`TabBar` component**: discrete-index horizontal tab strip with an animatable indicator. Tap snaps `selected` and `indicator_offset`; smooth slide is opt-in via an `animate!` component writing `indicator_offset`. Auto-attached gesture handler maps a tap inside the bar to the tab index.
- **`TextInput` component**: single-line ASCII text widget with a fixed 32-byte inline buffer (no heap, no `heapless` dep). Carries its own colors. Auto-attaches `Focusable`, a `KeyHandler` for Backspace / Delete / Left / Right / Home / End, and reads `CharInput` for printable ASCII insertion. Optional `Placeholder(&'static str)` companion component renders dimmed text when the buffer is empty. Cursor is a 1-px stripe rendered at `text_x + cursor * 8` (the bitmap font is fixed-width 8).
- **`CursorBlinkPhase` resource + `cursor_blink_system`**: flips a global bool every 500 ms, marks every focused TextInput as Dirty when the phase flips. Idle UI pays nothing.
- **`LazyList` virtual scroll**: equal-height vertical list backed by a fixed-size entity pool (`LazyListPool`) and a user-supplied `ItemBinder` fn. `lazy_list_system` rebinds pool slots whose mapped row index changed and repositions them at `index * item_height`; ScrollOffset / ScrollConfig drive the visible window.
- **`KEY_*` constants** for editing keys: `KEY_BACKSPACE`, `KEY_DELETE`, `KEY_LEFT`, `KEY_RIGHT`, `KEY_HOME`, `KEY_END`, `KEY_RETURN`, `KEY_ESCAPE`. SDL and sdl-gpu backends translate `Event::KeyDown` into `InputEvent::Key { code, pressed: true }` for these.

### Changed

- SDL and sdl-gpu backends emit non-text key presses (Backspace / arrows / Home / End / Return / Delete) as `InputEvent::Key`. Previously only `CharInput` reached the app.

## [0.11.2] - 2026-05-15

### Added

- **Spring animation system**: Apple WWDC23-style physical spring (`Spring::new(from, to, duration_ms, bounce)`) with `retarget(target, config)`, velocity inheritance, and presets `SMOOTH` / `SNAPPY` / `BOUNCY` / `INTERACTIVE`. `SpringMode::Once` and `Repeat`.
- **`Tween`** (renamed from `Animation`) — deterministic duration + ease curve animation.
- **`Motion` enum** unifying `Tween` and `Spring` behind a single `tick`/`value`/`is_done` interface.
- **`animate!` proc macro** (replaces `animation!`): generates a wrapper struct around `Motion`, callers attach a `Tween` or `Spring` via `.into()`.
- **`MotionComponent` trait** + `run_motion<T>` system helper.
- **`GestureEvent::DragEnd { vx, vy }`** carries pointer velocity (px/s) for natural gesture-to-spring handoffs.
- **Scroll inertia and elastic now use `Spring` physics** instead of velocity decay (`vel *= 9/10`). Scroll target stays inside bounds via `BOUNCY` retarget; only marks `Dirty` when the scroll position changes by ≥ 1 px.
- **`Style::clip_children: bool`** — when set, descendants are clipped to the widget's own rect (CSS `overflow: hidden` semantics). Buildable via `ui!`'s `clip_children: true` attribute.
- **`Color::lerp(a, b, t)`** — 8-bit channel-space linear interpolation, clamped to `[0, 1]`.
- **ESP framebuffer capture tooling** (in `mirui-examples/examples/esp32c3-animation`): periodic base64 dump over UART with a host-side decoder script.

### Changed

- **`Spring::tick` integration**: substep semi-implicit Euler with stability bound `ω₀·dt < 2`, capped at 32 substeps per frame; intermediate state in `Fixed64` (Q48.16) for sub-millisecond `sub_dt` precision.
- **`config_to_params` rewritten** in `Fixed64` arithmetic with `Fixed::PI`, removing hand-rolled raw integer math.

### Fixed

- **Nested scroll dirty regions**: `collect_dirty_walk` now accumulates ancestor `ScrollOffset` so widgets inside a scrolled container repaint at the right screen position. Without this fix, repaints of inner scrolls landed at the wrong rect after the outer scrolled.
- **Rounded corners read as flat-topped**: the 1-px AA boundary collapsed circular curvature into a single pixel row, so `r=16` corners looked like flat pills. The boundary now does 4×4 supersampling within a 2-px ring; inside `r-1` and outside `r+1` short-circuit. ~50 µs / frame on a 64×64 r=32 release benchmark.
- **`Spring` damping was 2× too large**: `config_to_params` used `4 * two_pi_raw` (= 8π) instead of 4π, so every spring landed at ζ=2 (overdamped). 200 ms toggles now settle in ~144 ms with proper critical damping.
- **`ScrollSpring` not cleared on `PointerDown`**: a still-running inertia spring could fight the new gesture's scroll resolution. Now cleared the moment the pointer goes down.

### Removed

- `Animation` struct, `animation!` macro, `AnimationComponent` trait, `run_animation` (replaced by `Tween` / `animate!` / `MotionComponent` / `run_motion`).
- `EaseCurve` struct and per-ease derivative functions (used only by the short-lived spatial-uniform animation mode).
- Spatial-uniform animation mode (its problem domain is better solved by `Spring`'s amplitude-aware physics).

## [0.11.1] - 2026-05-15

### Added

- `Texture::from_static` const constructor for compile-time texture data.
- `Point::new(impl Into<Fixed>, impl Into<Fixed>)` convenience constructor.
- `MonoClock::now_ns()` / `now_ms()` helper methods.
- Simulated input framework: `SimulatedInput` (low-level event replay) and `SimTimeline` (high-level eased actions: `Tap`, `Drag`, `Wait`).

### Changed

- **Unified time source**: removed `App::clock` field and `ClockFn` type. All timing now reads from the single `MonoClock` resource (written by `StdInstantClockPlugin` / `SystimerClockPlugin`).
- **Renamed `FrameClock` → `MonoClock`**, moved from `anim` to `ecs::time`. Breaking change for code referencing `mirui::anim::FrameClock`.
- `SimAction` uses `Point` instead of separate x/y fields.
- Examples no longer manually register `FrameClock`; the clock plugin handles it.

### Removed

- `App::clock` field (replaced by `MonoClock` resource).
- `ClockFn` type alias.

## [0.11.0] - 2026-05-14

### Added

- **Animation framework** (`src/anim/`):
  - `Animation` struct with `PlayMode` (Once / Loop / PingPong) and 6 easing curves.
  - `animation!` proc macro — one-line animation component definition.
  - `FrameClock` resource for `no_std`-compatible monotonic time.
  - `run_animation<T>` helper: tick + apply + auto-remove on completion.
- **Event system** (`src/event/`):
  - `InputEvent` unified enum: `PointerDown/Move/Up` (multi-touch `id`), `Rotary` (encoder/crown), `CharInput`, `Key` (with hardware button codes).
  - `GestureRecognizer` state machine producing `Tap`, `LongPress`, `DragStart/Move/End`.
  - `GestureHandler` component (fn pointer, no heap) + `bubble_dispatch` via `Parent` walk.
  - `FocusState` + `Focusable` + `KeyHandler` for keyboard/char routing to focused widgets.
  - Scroll system handles `Rotary` events (20px/step on last-resolved scroll target).
- **Interactive widget components** (`src/components/`):
  - `Slider` — Fixed-point value range with track/fill/thumb.
  - `Switch` — on/off toggle with animated thumb transition.
- **`ComputedRect`** — layout-computed screen rect on every entity, decoupled from dirty tracking.

### Changed

- **`InputEvent` variants renamed**: `Touch` → `PointerDown`, `TouchMove` → `PointerMove`, `Release` → `PointerUp`. Added `id: u8` field for multi-touch.
- **Event module reorganised**: `src/event/` now contains `input.rs`, `gesture/`, `scroll/`, `focus.rs`, `widget_input.rs`, `hit_test.rs`.
- **`button_system` replaced** by per-widget `GestureHandler` components. `App::set_root` auto-attaches handlers for Button/Checkbox/ProgressBar.
- **Legacy `EventHandler` (Box callback) + `WidgetEvent` + `dispatch.rs` removed**. Use `GestureHandler` with fn pointer instead.
- Scroll components moved from `components/scroll*` to `event/scroll/`.

### Fixed

- Long press not firing on desktop — was reading stale `ElapsedTime(0.0)`, now uses `App::clock` directly.
- Slider thumb offset — was reading declared `layout.left` instead of `ComputedRect` for screen position.

## [0.10.3] - 2026-05-14

### Fixed

- Dirty-region residue when widgets rotate and move on the same frame. `set_position` was overwriting the transform-aware `PrevRect` with a narrower axis-aligned rect; rotated corners leaked between frames. Now `set_position` unions over the existing `PrevRect` so the wider bbox survives.
- `collect_dirty_walk` stored `prev + curr` union back into `PrevRect`, causing the recorded bbox to grow without bound on moving widgets. It now stores curr-only; growth is bounded to one frame's delta.

### Added

- `Fixed::HALF` constant (replaces 18 occurrences of `Fixed::from_raw(128)`).
- `Rect::bounding_quad(&[Point; 4])` — deduplicates `quad_bbox` that was implemented twice (sw/quad.rs + render_system.rs).
- `Rect::union(&self, &Rect) -> Rect` — smallest containing rect of two inputs.
- Cha code-quality plugin (`api-misuse`) integrated into `cargo xtask ci`:
  - Upgraded to cha SDK v1.14.0 with tree-sitter AST query, file-role, and parsed comments.
  - Rules: `magic-fixed-half`, `magic-fixed-one`, `spec-id-leak` (error), `stale-naming`, `spelling-us`, `fixed64-hot-path`, `unimplemented-residue`, `viewport-scale-missing`, `chinese-comment`.
  - CI installs cha v1.14.0 via the official installer script.

## [0.10.2] - 2026-05-13

New `quad-aa` Cargo feature, on by default.

v0.10.1 left MCU targets with a 2×2 supersample that costs ~7 ms/frame vs the v0.9.2 binary fill on ESP32-C3 cover-flow (33 fps → 27 fps). That's the right trade-off for most MCU UIs, but not all — memory-tight builds, ultra-low-power modes, and anything that cares about raw frame rate more than edge quality now has an opt-out:

```toml
# Cargo.toml — keep binary fill, skip AA entirely
mirui = { version = "0.10.2", default-features = false, features = ["perf"] }
```

Without `quad-aa`, `fill_rect_quad` / `stroke_rect_quad` / `blit_quad` run the same hard-edge point-in-quad test as v0.9.x — corners still respect their disk, but edges are binary. ESP32-C3 cover-flow benchmark:

| config | ms/frame | fps |
|---|---|---|
| v0.9.2 baseline (no AA) | 23.5 | 42 |
| v0.10.1 / v0.10.2 with `quad-aa` (supersample) | 37 | 27 |
| **v0.10.2 without `quad-aa`** (binary) | **30** | **33** |

`std` builds with `quad-aa` still use the Fixed64 SDF for smooth coverage.

## [0.10.1] - 2026-05-13

Hotfix for the v0.10.0 quad AA regression on MCU targets. The shared Fixed64 signed-distance implementation that cover-flow edges rely on took ~2700 cycles per pixel on ESP32-C3 — cover-flow dropped from 42 fps (v0.9.2) to 10 fps. Unacceptable on any embedded target.

The fix splits the per-pixel coverage function by cfg:

- **`std` builds** keep the Fixed64 signed-distance field for smooth 256-step coverage. Desktop cover-flow stays at ~18 ms/frame (≈55 fps).
- **`no_std` builds** use a 2×2 supersample instead. Coverage quantises to `{0, 0.25, 0.5, 0.75, 1}`, but each sample test reduces to four integer adds plus a sign bit read per edge — no divides, no Fixed64 shim. ESP32-C3 cover-flow: back up to 26 fps (from the 10 fps regression), vs the 42 fps baseline of v0.9.2.

`PreparedEdge` now carries both sets of per-edge scratch (SDF path uses `inv_len` + `half_len_sq`, supersample path uses `qx` + `qy`) under cfg; the per-pixel entry point `quad_pixel_coverage_row` is a cfg alias that picks the right implementation. `EdgeRowState` is shared between both.

No API changes at the public surface — this is a behaviour fix.

## [0.10.0] - 2026-05-13

3D transforms finally look sharp. Two independent tracks landed together:

### Anti-aliasing for quad rasterization (software backend)

`DrawCommand.{Fill,Border,Blit}.quad` used to hard-clip pixel coverage — anything touching the quad edge became a binary in-or-out decision, so cover-flow cards and book-flip pages showed visible aliasing along the tilt. The software renderer now computes per-pixel coverage from a signed distance field:

- Each pixel's distance to the four quad edges is computed in Fixed64 (the Q24.8 precision that killed an earlier subpixel-AA attempt is gone), rounded corners are folded into the same SDF via each corner's wedge test, and the result is mapped linearly to a ±0.5 pixel coverage band.
- `fill_rect_quad`, `stroke_rect_quad` and `blit_quad` all route through the new sampler.
- `blend_pixel_int` was rewritten in plain u8 space to avoid the NormColor round-trip (eight Fixed divisions per call), and per-row pixel sweeps step `cx` by `Fixed::ONE` instead of rebuilding from `i32` each iteration.

Desktop cover-flow demo: 10 ms → 17.5 ms per frame, ~1.75× slower than the baseline but no more shimmering edges. ESP32-C3 measurement pending a board reconnect; the Fixed64 normalisation is the only per-pixel divide and may need further attention there.

### Real 3D quad rendering on the SDL GPU backend

The GPU backend used to `unimplemented!()` the moment render_system produced a pre-projected `DrawCommand.quad`, and silently mis-draw `Border.quad` by falling through to axis-aligned stroke. It now handles all three via `SDL_RenderGeometry`:

- `Path::rounded_quad(q, r)` — new constructor that builds a rounded polygon from any 4-vertex quad. Re-used by both backends' rounded-quad paths and friendly for Canvas-widget scenarios down the road.
- Fill and stroke tessellate the rounded quad path through the existing lyon pipeline and submit as a triangle mesh.
- Blit maps the source texture's UV corners to the quad's four vertices and lets `SDL_RenderGeometry` interpolate. Interpolation is affine — expect some foreshortening under very hard perspective tilt; the cover-flow range looks fine.
- 4× MSAA is requested on the GL context (with `SDL_RENDER_DRIVER=opengl` to force the driver on macOS where the Metal default would ignore it), so triangle edges antialias in hardware. Frame cost stays around 8 ms on M1 even with MSAA on — GPU headroom is plenty.

Desktop cover-flow demo on the SDL GPU backend: **122 fps** (vs 100 on the baseline software backend), and edges are sharp.

### Examples

- `cover_flow_demo` now picks the SDL GPU backend automatically when the `sdl-gpu` feature is enabled, falling back to SDL CPU otherwise. Run `cargo run --release --example cover_flow_demo --features sdl-gpu` to see the new GPU path.
- `cover_flow_demo` gained the `FpsSummaryPlugin` wire-up so it prints render timings at runtime.

## [0.9.2] - 2026-05-13

Documentation and example housekeeping after the v0.9 renames. No code changes, no API changes.

### Fixed

- `DrawCommand` module doc still described the v0.7 "always `Transform::IDENTITY`" invariant, which v0.8 broke. Rewrote it to match what the software backend actually handles today (2D affine + optional pre-projected `quad: [Point; 4]`).
- Broken rustdoc link in `src/draw/sdl_gpu/mod.rs`: `super::sdl::SdlSurface` still pointed at the pre-v0.9 layout where the module lived under `backend::`. Now points at `crate::surface::sdl::SdlSurface`.
- `README.md` referenced old trait / type names (`DrawBackend`, `SwDrawBackend`, `SdlBackend`, `FramebufBackend`, `mirui::backend::*`) throughout the quickstart and hybrid-backend sections, and pinned the `[dependencies]` example at `mirui = "0.5"`. All names updated, version bumped to `"0.9"`.

### Internal

- Registered `hello_sdl`, `layout_demo`, `widget_demo` under `[[example]]` with `required-features = ["sdl"]` so they no longer build spuriously without the SDL feature enabled.
- Removed four unused `use alloc::vec::Vec` imports from examples.
- Cleaned up stale doc comments in `src/draw/sw/blit_fast.rs` and `mirui-macros/src/compose.rs` that referred to work-in-progress state from earlier development rounds.

## [0.9.1] - 2026-05-13

Pure refactor of the `Canvas` implementations. No behaviour change, no user-facing API change. Both software and SDL_GPU renderers now follow the same file layout; adding a new renderer (wgpu / VG-Lite / ...) is now a predictable exercise.

### Changed

- **Software renderer** (`src/draw/sw/`) split further: `sw/mod.rs` shrank from 1564 to 1144 lines. Each `Canvas` method body moved into a dedicated submodule (`rect_fill.rs`, `rect_stroke.rs`, `blit_dispatch.rs`, `label.rs`, `path.rs`) as an inherent-impl `*_inner` method; the trait impl now holds one-line wrappers. `SwRenderer::draw` itself (20 KiB) was split into nine per-variant `dispatch_*` methods. The axis-aligned fast path in `fill_rect` extracted into its own helper. Also pulled `transformed.rs` (2D transformed fill/blit), deduped `build_inner_quad` against `build_corner_info`, and moved `encode_pixel` onto `ColorFormat::pack`.
- **SDL_GPU renderer** (`src/draw/sdl_gpu/`) mirrored the same split: `mod.rs` shrank from 602 to 439 lines; `rect_fill.rs`, `rect_stroke.rs`, `line.rs`, `blit.rs`, `path.rs`, `label.rs` each hold one method body.
- **`CornerInfo` refactor** (`src/draw/sw/quad.rs`): factored out `CornerShape { vertex, ua, ub }` so the inner quad's corners (which share the outer quad's unit vectors by construction) can be inset three times from a single shape computation instead of recomputing normalization per call. Renamed the internal `centre` field to `center` for consistency with the rest of the codebase. Inward-vector tuples become `Point` to match the vertex field.

### Internal

Tests unchanged (120 pass). ESP32-C3 cover-flow demo ROM footprint stays within ±400B of v0.9.0 (`mirui` crate `.text` ≈ 73.8 KiB). The refactor is motivated by source-reading ergonomics, not binary size.

## [0.9.0] - 2026-05-13

### ⚠️ Breaking: three renames to clarify the architecture

mirui has always had three concepts that share the word "backend": the **platform bridge** (window / framebuffer / input), the **low-level 2D primitives** (fill_rect / stroke / blit / label / ...), and the **per-frame DrawCommand consumer** (the thing `render_system` pushes commands to). They now have distinct names:

| role | old name | new name |
|---|---|---|
| platform bridge | `backend::Backend` trait, `SdlBackend`, `SdlGpuBackend`, `FramebufBackend` | `surface::Surface` trait, `SdlSurface`, `SdlGpuSurface`, `FramebufSurface` |
| 2D primitive sink | `draw::backend::DrawBackend` trait | `draw::canvas::Canvas` trait |
| frame renderer | `SwDrawBackend`, `SdlGpuRenderer` | `SwRenderer`, `SdlGpuRenderer` (unchanged) |

The module layout follows:

```
mirui::backend::*        → mirui::surface::*
mirui::draw::backend::*  → mirui::draw::canvas::*
```

The `compose_backend!` macro still exists under the old name (it composes _canvases_ now, but we're not renaming a macro just yet).

### Migration

Run this from your project root:

```sh
find src -name '*.rs' -exec perl -i -pe '
  s/\bmirui::backend\b/mirui::surface/g;
  s/\bdraw::backend\b/draw::canvas/g;
  s/\bSdlGpuBackend\b/SdlGpuSurface/g;
  s/\bSdlBackend\b/SdlSurface/g;
  s/\bFramebufBackend\b/FramebufSurface/g;
  s/\bSwDrawBackend\b/SwRenderer/g;
  s/\bSwDrawBackendFactory\b/SwRendererFactory/g;
  s/\bDrawBackend\b/Canvas/g;
  s/\bBackend\b/Surface/g;
' {} +
```

Double-check any hand-written `impl Backend for YourType` / `impl DrawBackend for YourType` — those pick up the new trait names, and `Canvas` in your own code is now shadowed by `mirui::draw::Canvas` if you re-exported it.

### Changed

- `sw_backend.rs` (2840 lines, since v0.8.1) split into `src/draw/sw/{mod,quad,blit_fast,perf}.rs`. mod.rs now holds the renderer struct + trait impls + tests; quad.rs the 3D scanline rasterizer; blit_fast.rs the per-format 1×/2× specializations; perf.rs the profiling counters. No behaviour change.
- `src/backend/sdl_gpu/` moved to `src/draw/sdl_gpu/`. `mirui::surface::sdl_gpu` remains as a re-export shim so `SdlGpuSurface` still lives under `surface::`.

## [0.8.5] - 2026-05-13

### Border renders under 3D perspective

`DrawCommand::Border` gained a `quad: Option<[Point; 4]>` field; when set, the software backend rasterizes the stroke as the difference of the outer rounded-rect scanline span and the inner one (outer quad shifted inward by `width`, inner radius `radius − width`). Covers framed cards in cover-flow-style layouts where the card is tilted.

### Added

- `TransformOrigin(x, y)` component — pivot for 2D / 3D transforms as fractions of the widget rect (`(0, 0)` = top-left, `(1, 1)` = bottom-right). Absent defaults to the widget centre, keeping the v0.8.x default. Book-flip effects (rotating around the spine) drop out of this.
- `WidgetBuilder::transform_origin(x, y)` convenience method.
- `examples/book_flip_demo.rs` — right page oscillates 0..120° around the spine with `TransformOrigin::new(0, 0.5)`.

### Fixed

- `stroke_rect` on the software backend applies the viewport scale like every other primitive does. Borders on retina / HiDPI (scale=2) setups previously drew at logical coordinates into the physical buffer, placing them at roughly the top-left quarter of where they should have been.
- `draw_label` scales its 8×8 glyph bitmap by the viewport scale. Pre-fix labels on retina rendered at half the intended size because each glyph pixel wrote one physical pixel regardless of scale.

### Changed

- `ui!` DSL recognises `border_width` as a separate attribute (previously only `border_color` was, which forced width to 1 px).

## [0.8.4] - 2026-05-13

### Perspective raster rewritten scanline-based

Quad fill and blit rasterizers used to be point-based: each pixel in the quad's bbox paid for a full `point_in_quad` check, and blit additionally did one `inverse.apply_point` per pixel. The new path finds the `[x_left, x_right]` span per scanline up front, then the inner loop writes pixels directly. ESP32-C3 cover_flow demo (5 perspective-tilted rounded cards + texture blit) goes from 46 ms/frame (22 fps) to 23 ms (43 fps), **2× speedup**.

### Added

- **`Fixed64`** — Q48.16 fixed-point built on `i64` raw. Sits next to `Fixed` (Q24.8) as the canonical higher-precision type for 3×3 homography matrix cells, pixel distance squared, and anywhere `Fixed` runs out of range or fractional resolution. `From<Fixed> for Fixed64` and `Fixed64::to_fixed()` handle lift/narrow.
- `Fixed64::mul_wide` / `div_wide` — i128-intermediate variants for callers that need ±2^47 headroom. The default `*` / `/` stay on i64 intermediates, matching what `Fixed` does, so they stay free on 32-bit targets.
- `draw::quad_perf` module — global counters for profiling the quad paths. `fill_ticks / blit_ticks` accumulate per-call timings, `fill_pixels_scanned / drawn` and `blit_pixels_scanned / drawn` track pixel-level work. Pointed at any monotonic clock via `quad_perf::CLOCK`. Off by default; enable with the `perf` crate feature.

### Changed

- `Transform3D` matrix cells are now `Fixed64` instead of raw `i64`. All constructors, `compose`, `apply_point`, `from_quad`, and `inverse` use `Fixed64` arithmetic. The previous file-local `q_mul` / `q_div` / `from_fixed` / `to_fixed` helpers are gone. No observable behaviour change, no size change on ESP32-C3.
- `fill_rect_quad` with `radius > 0` now scanlines: `quad_row_span` intersects the quad edges with each `y=py` horizontal, producing `[x_left, x_right]`; rows inside a corner's outward wedge then get clipped by the corner circle. Roughly 4× fewer cycles per drawn pixel versus the v0.8.3 `sdPolygon − r` point test.
- `blit_quad` uses scanline DDA: per-row setup precomputes the starting `(X, Y, W)`, then the inner loop does 3 Fixed64 adds to step along x and 1 divide + 2 multiplies to recover `(u, v)` (reciprocal-w trick). The old per-pixel `inverse.apply_point` (9 mul + 2 div) is gone.
- Fill fast path for opaque colour + RGB565 / ARGB8888 target skips `set_pixel`'s format match and writes the packed pixel bytes directly.

## [0.8.3] - 2026-05-12

### Rounded corners under 3D

`Fill` with `border_radius > 0` inside a 3D-transformed widget no longer panics; the quad path now renders the rounded-rect shape in screen space, so the corners stay round under perspective and the arcs line up with the straight edges even at steep tilts.

### Added

- Screen-space rounded-rect fill: `fill_rect_quad` insets the quad by `radius`, then checks each pixel against the inset polygon plus its four corner discs. Implementation follows Inigo Quilez's 2D SDF primitives (`sdPolygon` / `opRound`), reworked to short-circuit on inset membership so the per-pixel cost stays close to the v0.8.2 sharp-edge path.
- `examples/snapshot_cover_flow.rs` — headless renderer that sweeps `ScrollOffset` in 1/16-pixel steps and dumps per-step PPMs plus a pixel-level diff report. Used to chase sub-pixel flicker without asking a human to stare at the screen.

### Fixed

- `point_in_quad` now uses i64 cross products on raw `Fixed` values. The previous Q8.8 multiplication silently overflowed for widgets wider than ~180 px, flipping the cross-product sign and misclassifying points.

### Changed

- `cover_flow_demo` exercises a composite 3D transform (rotate_y + rotate_x + perspective) with rounded cards, so the demo actually stresses v0.8.3's rounded-corner quad path.

## [0.8.2] - 2026-05-12

### 🎠 Nested 2.5D

`WidgetTransform3D` now composes along the tree. A parent widget's 3D transform propagates into every descendant's render path, with 2D `WidgetTransform` descendants automatically lifted via `from_affine` so they inherit the parent's perspective. Covers cover-flow, card carousels, and any other "container tilts + children warp with it" effect in one go.

### Added

- `render_system::draw_tree` / `draw_tree_offset` / `collect_dirty_region` / `seed_prev_rects` thread a `parent_transform_3d` down the widget tree. The new `accumulate_3d` helper picks the right lift strategy at each level.
- `event::hit_test` walks a dedicated 3D chain via `compute_transforms_3d`, so rotated or perspective-warped nested widgets respond to touch in their transformed location.
- `examples/cover_flow_demo.rs` — horizontal carousel of five cards rendered with `rotate_y_perspective`, driven by `ScrollOffset` on the container (drag + inertia + elastic edges for free). Odd cards carry a nested `Image` widget to exercise the parent-child 3D path.

## [0.8.1] - 2026-05-12

### 🃏 2.5D Widget Warp

The `Transform` stub from v0.7.0 got filled in for 2D in v0.8.0 — now v0.8.1 adds the 3×3 homography path for 2.5D effects (card flip, iOS cover flow style tilt). The 2D path is unchanged; 3D widgets pay only for what they use.

### Added

- **`Transform3D`** (Q16.16 internal storage, 9 cells). Constructors: `IDENTITY`, `translate`, `scale`, `rotate_deg` (around the z-axis), `rotate_x_deg` / `rotate_y_deg` (parallel-projection variants), `perspective(d)` / `perspective_xy(dx, dy)`, and the combined `rotate_x_perspective` / `rotate_y_perspective` which produce the CSS-style "far edge shrinks into the distance" homography in one step (composing independent rotate + perspective doesn't match CSS, because the 2D matrix drops the z component — hence the combined constructor).
- **`WidgetTransform3D(Transform3D)`** component. Takes priority over `WidgetTransform` when both are attached.
- **`WidgetBuilder` chain methods**: `transform_3d`, `apply_transform_3d`, `rotate_x`, `rotate_y`, `rotate_x_perspective`, `rotate_y_perspective`, `perspective`.
- **`DrawCommand::Fill` / `DrawCommand::Blit`** gain `quad: Option<[Point; 4]>` — when `Some(q)`, the backend paints a quadrilateral instead of an axis-aligned rect. Direct-construction call sites (internal demos / tests) need to supply the field; the `None` path keeps existing behaviour.
- **`SwDrawBackend`** gains `fill_rect_quad` — iterates the quad's bbox, keeps pixels on one side of all four edges, writes the solid colour — plus `blit_quad` which solves a 4-point homography (Heckbert 1989) from the quad to the source rect and inverse-samples the texture per pixel. No divides in the hot inner loop for fill; blit only divides at the per-pixel `apply_point`.
- **`Transform3D::from_quad(src_rect, dst_quad)`** — recover a homography from four source-rect corners ↔ four destination-quad corners. Returns `None` on degenerate (collinear) quads.
- **`hit_test`** recognises `WidgetTransform3D` and tests the probe point against the projected quad.
- **`examples/flip_card_demo.rs`** — a solid-colour card rotating around the Y axis with perspective, swapping its bg colour when it crosses the 90°/270° plane so front and back stand out.
- **`examples/image_flip_demo.rs`** — same idea but with an `Image` widget, exercising the textured `blit_quad` path.

### Internal

- `types::transform_3d::point_in_quad` shared between the rasterizer and hit test.
- `render_system::quad_for` + `effective_transform_3d` emit quads as a one-shot per-entity computation; identity-only scenes don't call them.
- `render_system::seed_prev_rects` — called at the end of `App::render` so the first `render_dirty` frame knows which pixels the full render wrote; prevents residue stripes when a 3D widget shrinks (e.g. squash) between the initial full render and the first dirty pass.
- `collect_dirty_region` keeps a rolling union of current bbox + previous rect and stores the union back as the new `PrevRect`. When a widget shrinks, pixels it painted in previous frames are still in the next frame's dirty region and get overwritten by the root fill.
- `draw_tree` culls against the widget's projected quad bbox instead of its layout rect, so a rotated/translated 3D widget whose screen extent extends past the layout rect no longer gets early-skipped.

## [0.8.0] - 2026-05-12

### 🌀 Widget-level 2D Transforms

The `Transform` stub reserved in v0.7.0 is now live. Widgets can carry an arbitrary 2D affine — translate, rotate, scale, skew, or any composition — and the render tree accumulates them per-branch so ancestor transforms compose into descendant paint. Layout is untouched; the transform applies in the paint stage only, matching CSS and Flutter semantics.

Rotation pivots on the widget's centre by default (transform-origin = center), so `.rotate(30)` does what users expect without first translating.

### Added

- **`Transform::{translate, scale, rotate_deg, skew_deg, compose, apply_point, apply_rect_bbox, determinant, inverse, classify}`** — the full 2D affine API. `classify` returns a `TransformClass` (Identity / Translate / AxisAlignedScale / Rotate90 / General) so backends can fast-path common cases.
- **`WidgetTransform(pub Transform)`** component. Attach to any entity; absent means identity, pays zero cost.
- **`WidgetBuilder` chain API**: `.transform(t)`, `.apply_transform(t)`, `.rotate(deg)`, `.translate(tx, ty)`, `.scale_xy(sx, sy)`. `apply_transform` composes on top of the existing value so `.rotate(30).translate(10, 0)` reads left-to-right and applies right-first (CSS order).
- **`Viewport::as_transform`** — returns the scale-only `Transform` corresponding to the viewport's logical→physical mapping. Backends compose `viewport × widget_tf` once at entry and inverse-sample with the combined matrix.
- **`examples/transform_demo.rs`** — two spinning widgets (solid box + rotating icon) driven by a per-frame angle step.

### Changed

- `render_system`'s `draw_tree` / `draw_tree_offset` accumulate transforms top-down. Identity-only scenes (no `WidgetTransform` anywhere) hit the same fast paths as v0.7.1; the accumulation branch short-circuits on `is_identity`.
- `SwDrawBackend::draw` and `SdlGpuRenderer::draw` replace the previous `assert!(is_identity)` with a classify-and-dispatch step. Identity and Translate route through the existing raster paths with a pre-offset rect/point; anything else on SwDrawBackend lands on a general inverse-sampling rasterizer for `Fill` (radius=0) and `Blit`.
- `event::hit_test` walks the tree once to accumulate each entity's effective transform, then inverse-transforms the probe point before rect containment test. Rotated or scaled widgets hit correctly; singular matrices (scale 0) are unclickable.

### Performance

ESP32-C3 three-body, identity transform (no WidgetTransform attached): 5.0-5.7 ms / ~180 fps — matches v0.7.1's 5.1-5.3 ms within the noise band. Opt-in cost only: widgets without `WidgetTransform` don't pay the tree-accumulation math, and the classify step folds to a single equality against the IDENTITY constant.

## [0.7.1] - 2026-05-11

### ⚡ Faster `Blit` on CPU Backends

Addresses the HiDPI blit regression noted in the v0.7.0 CHANGELOG (scale = 2 costs ~3.6× more frame time because the dst pixel count is 4×). `SwDrawBackend::blit` gains three layered fast paths:

- **1× integer scale** (`dw == sw` and `dh == sh`) — dispatched per `(src.format, dst.format)` to a byte-level copy / format-convert that bypasses `get_pixel` / `set_pixel` bookkeeping. `RGB565Swapped → RGB565Swapped` is a `copy_from_slice` per row and is the main hot path for ESP32 builds that preload assets in framebuffer format.
- **2× integer scale** (`dw == 2*sw` and `dh == 2*sh`) — each src pixel splats its color to a 2×2 dst block; src is read once per block instead of four times. Same four format pairs specialized. Clip partially covering the dst rect on odd boundaries falls back to the DDA path.
- **Arbitrary non-integer scale** — replaces the per-pixel `(drow * sh) / dh` and `(dcol * sw) / dw` divides with a Q16.16 DDA accumulator. Two divides up front, zero in the inner loop. Dramatically helps any backend without hardware divide (RV32IMC).

Correctness is pinned down by three byte-for-byte comparison tests (`blit_dda_matches_generic_slow`, `blit_1to1_matches_generic_for_*`, `blit_2to2_565sw_matches_dda`) that run the new fast paths and the legacy slow path on identical inputs and compare dst buffers.

### Performance

ESP32-C3 three-body demo, 128×128 RGB565Swapped:

| config | v0.7.0 | v0.7.1 | speedup |
|---|---|---|---|
| scale=1 (3-body) | 5.9-6.5 ms | 4.9-5.3 ms | ~18% |
| scale=2 (3-body) | ~17 ms | 10.6-11.5 ms | ~35% |
| scale=0.5 (6-body) | 6.2-6.5 ms | 6.2-6.6 ms | flat |

scale=0.5 is dominated by SPI flush bandwidth, not blit sampling, so the DDA improvement there is invisible on this demo. scale=2 is the win that v0.7.0 regressed on.

### Added

- `mirui-examples` gains a `demo-hidpi-upscale` feature (commit `cc90089`) that runs the three-body demo at scale=2 — physical 128×128, logical 64×64 — for benchmarking the 2× fast path on hardware.

### Internal

- `SwDrawBackend::blit` now delegates to one of three free functions:
  - `blit_1to1_fast` — format-specialized 1× integer scale.
  - `blit_2to2_fast` — format-specialized 2× integer scale.
  - `blit_dda` — Q16.16 DDA for arbitrary non-integer scale.
- `blit_generic_slow` is kept as the `_` arm in the format-specialization matches (fallback for unsupported `(src, dst)` combinations like `RGB888 → RGB565`).
- No public API change. `DrawBackend::blit` signature identical to v0.7.0.

## [0.7.0] - 2026-05-11

### 🎯 The Logical-Coordinate Release

The render pipeline now flows end-to-end in **logical pixels**. Widgets, `Dimension::px`, layout trees, `DrawCommand`s and `DrawBackend` methods all speak logical. Each `DrawBackend` impl translates to physical on the way out. This lets HiDPI / subpixel downscale / any future `scale != 1` happen transparently — user code writes `Dimension::px(16)` and the backend rasters 16 logical × `scale` physical without the user knowing.

Every breaking change is trait-surface or struct-layout; end-user layout code (`WidgetBuilder`, `ui!`, `add_plugin`, `App::run`) is unchanged. `mirui-macros::compose_backend!` picks up the new `Blit` signature automatically.

### Breaking

- **`DrawCommand::Blit` gains `size: Point`** — the dst rect size is now explicit, and `SwDrawBackend::blit` / `SdlGpuRenderer::blit` scale the source texture to fit. Previously `Blit` always painted at the source's native dimensions, which meant a 16×16 icon widget at HiDPI scale=2 only occupied half its slot. Callers of `DrawBackend::blit` now receive a `dst_size: Point` argument.
- **Every `DrawCommand` variant carries a `transform: Transform`** — currently always `Transform::IDENTITY`, reserved for the upcoming widget-level 2D affine transform (rotate / scale / skew). Backend `Renderer::draw` entry-points `assert!(cmd.transform().is_identity())`; custom backends that match on `DrawCommand` exhaustively need to bind the new field.
- **`CoordTransform` → `Viewport`** — renamed to leave `Transform` free for the Layer-2 widget transform. Methods (`rect_to_physical`, `point_to_physical`, `logical_size`, `physical_size`, `scale`) keep the same shape.
- **`DisplayInfo.width` / `.height` now report logical pixels**, not physical. `Backend::physical_size() -> (u32, u32)` (new trait method, default impl computes from `display_info × scale`) gives drivers the physical buffer dims they need. Bundled backends override to return their internal dims directly.
- **`Backend::flush(area: &Rect)` is documented and enforced as physical-pixel coordinates.** `App::render` / `render_dirty` convert logical rects to physical via `Backend::physical_size()` and `Viewport::rect_to_physical` before calling `flush`, so drivers (ESP32 SPI, framebuffer) can treat `area` as raw device coordinates.
- `Backend::screen_rect()` default returns logical.
- `App::dirty_region()` returns logical pixels now (doc was incorrect before; implementation already was logical since v0.6.x).

### Added

- **`Transform` type** (currently identity-only stub) on `DrawCommand` — every draw op carries per-op transform metadata, backends assert identity at entry. Ready for Layer 2 widget transforms in a future release.
- **`Backend::physical_size() -> (u32, u32)`** trait method with a default derivation from `display_info()`. Bundled backends (`SdlBackend`, `SdlGpuBackend`, `FramebufBackend`) override to return their internal physical-size fields directly.
- **`FramebufBackend::with_scale(phys_w, phys_h, scale, cb)`** and `with_scale_and_format(..., scale, format, cb)` — opt-in HiDPI construction for embedded drivers. Lets the driver declare a `(physical, logical)` pair up front; user layout code continues to write `Dimension::px(logical_value)`.
- **`Viewport` is now a first-class public type**. `SwDrawBackend` and `SdlGpuRenderer` each hold one as a field; every method translates logical arguments internally.

### Fixed

- **Image widgets at HiDPI (scale > 1) now fill their slot.** Prior versions emitted `Blit` at the source texture's native dims, so a 16×16 icon at scale=2 painted 16 physical pixels (half of its 32-physical widget slot). Both SW and GPU paths now receive the widget size and nearest-sample / `canvas.copy`-stretch the source accordingly.
- **`border_width`, `radius`, scroll offsets, label padding scale once at HiDPI.** `widget::render_system::scale_rects` and the `scroll.x * scale` / `scroll.y * scale` workarounds in the scroll system are gone. Every `DrawCommand` is emitted in logical coordinates; the single `viewport.rect_to_physical` inside each backend method is the only scaling step.
- **HiDPI driver backends (`FramebufBackend`) now refresh the full physical surface each frame.** `App::render` / `render_dirty` previously flushed a logical-sized rect, which CPU framebuffer drivers interpreted as physical buffer offsets — at scale=2 only the top-left logical quadrant updated. Fixed by driving `Backend::flush` with physical coordinates throughout.

### Performance

- ESP32-C3 three-body demo: 5.7-6.5 ms/frame (~170 fps), matching v0.6.1 baseline within ~3% noise.
- HiDPI scale=2 on the same demo paints 4× more physical pixels per `Blit`; that translates to ~3.6× frame time, which is the expected HiDPI raster cost (same `fill_rect` speed via `copy_from_slice`; only `blit` gets expensive because of per-dst-pixel nearest sampling). The upcoming `sw-blit-fast-path` spec (v0.8 candidate) will recover most of this.
- Scale < 1 (e.g. scale=0.5 with logical 256×256 / physical 128×128 for a thumbnail-preview UI) is faster than scale=1 because `Blit` dst pixel count drops to 0.25×. No assumption of `scale ≥ 1` anywhere.

## [0.6.1] - 2026-05-11

### Fixed

- **`Dimension::Percent` overflow on windows wider than ~328 px**. `Fixed::div` now promotes through `i64`, so `parent_size * pct / 100` stays correct at any UI size. ESP32-C3 three-body baseline unchanged (~172 fps).
- **`SdlGpuBackend` + `App::run` black screen from the second frame.** `Backend` now reports its backbuffer behaviour via `persistence()`; `App::run` full-redraws every frame on `Transient` backends (swap-chain GPU) and keeps the `render_dirty` fast path on `Persistent` (CPU). Default is `Persistent`, so every existing CPU backend keeps working unchanged.
- **Labels and image blits no longer blur under HiDPI upscale.** `SdlGpuBackend` sets `SDL_RENDER_SCALE_QUALITY=0` at init — textures use nearest-neighbour filtering, which suits mirui's bitmap font and pixel-art assets.

### Added

- **`mirui::backend::BackbufferPersistence`** (`Persistent` / `Transient`) and a `Backend::persistence()` hook (default `Persistent`), used by `App::run` to pick render strategy per backend.
- `examples/sdl_gpu_demo.rs` gets a `DragPlugin` that moves an absolute-positioned box with the mouse — exercises the full `App::run` + plugin + `on_event` path on the GPU backend. The example also prints per-second wall-clock FPS with p50 / p99 / max frame time.

## [0.6.0] - 2026-05-11

### 🚀 The GPU Backend Release

mirui ships its first non-CPU-raster backend. `SdlGpuBackend` drives the SDL2 accelerated renderer (D3D / OpenGL / Metal, depending on platform) directly: solid fills go straight through `canvas.fill_rect`, complex paths are tessellated with `lyon` and submitted via `SDL_RenderGeometry`, text lives in a per-label `SdlTexture` cache, and textures are `canvas.copy`'d. Behind the new `sdl-gpu` feature; existing `sdl` / `no_std` / default builds are untouched.

On a standard 10 s benchmark scene (30 solid rects + 5 rounded rects with thick borders + 10 labels + 2 blits) on macOS, the GPU backend hits ~160 fps vs the CPU backend's ~119 fps — **~1.33× speedup** with substantially less work on the CPU.

### Added

- **`mirui::backend::sdl_gpu`** module (`sdl-gpu` feature):
  - `SdlGpuBackend` — GPU-backed window, no CPU framebuffer.
  - `SdlGpuFactory` — binds to `SdlGpuBackend` via `impl RendererFactory<SdlGpuBackend>`.
  - `SdlGpuRenderer` — DrawBackend impl covering `Fill` / `Border` / `Line` / `Blit` / `Label` / `Arc` / path fill + stroke through a hybrid fast-path + tessellation strategy.
- **`SdlGpuBackend::new` / `new_with_vsync`** — Vsync-off variant for benchmarking.
- **`SdlBackend::new_with_vsync`** — Same on the CPU backend for consistency.
- **Path tessellation via `lyon` 1.0** (feature-gated): `FillTessellator` / `StrokeTessellator` reuse inside a `TessellationCache`, so complex paths amortise to zero per-frame allocation after warm-up.
- **Per-label GPU texture cache** (keyed by text hash + colour, LRU-bounded to 128 entries) backs the `draw_label` hot path; miss triggers a CPU raster + streaming upload, hits are a single `canvas.copy`.
- **`examples/sdl_gpu_demo.rs`** — visual demo exercising every fast-path.
- **`examples/perf_bench.rs`** — standard scene + 10 s timed run, works against either backend depending on which feature is enabled.
- New optional dependencies (only under `sdl-gpu`): `lyon 1.0`, `lru 0.12`, `sdl2-sys 0.37`.

### Changed

- Lyon fill/stroke tolerance is 1.0 (previous SDL-GPU internal draft used 0.25). Sub-pixel accuracy isn't visible on UI elements; 1.0 buys ~40% tessellation time back.

## [0.5.2] - 2026-05-10

### 🧱 Trait Architecture Refactor (GPU-Ready Prep)

Groundwork for v0.6.0's SDL GPU backend — `Backend` no longer assumes a CPU framebuffer, and `RendererFactory` is parameterised over the backend type so GPU backends can reach into backend-specific resources (Canvas / device / context). CPU backends implement a new `FramebufferAccess` sub-trait. ESP32-C3 three-body holds at ~5.5-6.0 ms/frame — no regression.

### Added

- **`FramebufferAccess: Backend`** sub-trait (`mirui::backend`) — CPU-raster backends implement it and return `Texture<'_>` (metadata + buffer bundled). Consumed by `SwDrawBackendFactory` via blanket impl. GPU-only backends (future SDL GPU / wgpu / VG-Lite) skip it.

### Changed (⚠️ Breaking)

- **`Backend::framebuffer() -> &mut [u8]` removed**. CPU backends now implement `FramebufferAccess::framebuffer() -> Texture<'_>` instead. The bundled `SdlBackend` and `FramebufBackend` have migrated. Custom CPU backends need to split `impl Backend + impl FramebufferAccess`.
- **`RendererFactory` gains a `<B: Backend>` generic parameter**: `fn make(&mut self, backend: &mut B, transform: &CoordTransform)`. `SwDrawBackendFactory` now provides a `impl<B: FramebufferAccess> RendererFactory<B>` blanket, so any CPU backend "just works" with the default factory. GPU factories bind to their concrete `B` (e.g. `impl RendererFactory<SdlGpuBackend> for SdlGpuFactory`).
- **`Plugin<B, F>` bound tightened** to `F: RendererFactory<B>`. Custom plugin impls need one extra where clause: `where B: Backend, F: RendererFactory<B>`.
- **`App::new(backend)` requires `B: FramebufferAccess`** (only the default `SwDrawBackendFactory` needs CPU buffer access). `App::with_factory` remains open to any `B: Backend` + `F: RendererFactory<B>`.
- Generic demo fns on `mirui-examples` that used `App<impl Backend>` need to switch to `App<impl FramebufferAccess>` (same change any downstream CPU app will face).

## [0.5.1] - 2026-05-10

### 🧹 CoordTransform Follow-up

Finishes what 0.5.0 started — the `RendererFactory::make` signature still took a raw `Fixed` scale, and the event loop rebuilt a transform per event. Both gone. ESP32-C3 three-body demo holds at ~5.5-6.0 ms/frame (≈173 fps) on-device, matching the 0.5.0 baseline.

### Changed (⚠️ Breaking)

- **`RendererFactory::make(tex, scale: Fixed)` → `make(tex, transform: &CoordTransform)`**. Anyone implementing a custom `RendererFactory` (including `compose_backend!` factories) grabs `scale` via `transform.scale()`. Default `SwDrawBackendFactory` handled internally.

### Changed

- `CoordTransform` hot methods marked `#[inline]` (`scale`, `logical_size`, `physical_size`, `point_to_physical`, `rect_to_physical`, `rect_to_physical_pixel_bounds`, `point_to_logical`, `new`) plus `DisplayInfo::transform`. Release LTO already inlined most of them; the annotation pins the contract.
- `App::run` event-drain loop now snapshots `logical_size` once per iteration instead of reconstructing the transform per input event. Every event in a drain sees the same logical size — single source of truth.

## [0.5.0] - 2026-05-10

### 🗺️ The CoordTransform Release

Logical ↔ physical pixel conversion now lives in one type. The render pipeline used to carry `(screen_w, screen_h, scale)` triples around and inline `Fixed::from(w) / scale` divisions; every one of those collapses into a single `&CoordTransform` parameter.

### Added

- **`mirui::types::CoordTransform`** — holds physical size + scale, offers `logical_size()`, `point_to_physical()`, `rect_to_physical()`, `rect_to_physical_pixel_bounds()`, `point_to_logical()`. Constructor normalises `scale <= 0` to `1` so downstream consumers stop duplicating the guard.
- **`DisplayInfo::transform()`** — one-liner builder for the transform.

### Changed (⚠️ Breaking)

- `render_system::{render, render_region, update_layout, collect_dirty_region}` now take `transform: &CoordTransform` in place of `(screen_w: u16, screen_h: u16, scale: Fixed)`. Callers writing their own render loop need to switch to `CoordTransform::new(width, height, scale)` or `info.transform()`. `App::run` users are unaffected.

## [0.4.0] - 2026-05-10

### 🧩 The Plugin Release

`App` now accepts **plugins** — self-contained bundles of systems, resources, and lifecycle hooks. The previous contract of "subclass the run loop to get per-frame timing" is dead: `app.add_plugin(StdInstantClockPlugin).add_plugin(FpsSummaryPlugin).run()` is the whole story. The ESP32-C3 three-body demo still holds ~160 fps through the new path.

### Added

- **`Plugin<B, F>` trait** in `mirui::plugin`, with five methods:
  - `build(&mut self, app: &mut App<B, F>)` — one-shot registration
  - `pre_render(&mut self, world)` / `post_render(&mut self, world, render_nanos)` — per-frame hooks
  - `on_event(&mut self, world, event) -> bool` — intercept input, `true` consumes
  - `on_quit(&mut self, world)` — cleanup before `App::run` returns
  - blanket impl for `FnMut(&mut App<B, F>)` so a closure is already a plugin
- **`App::add_plugin<P>(p) -> &mut Self`** — registers a plugin, runs its `build`, stores the instance for later hooks. Chains with `add_system`.
- **`App::clock: ClockFn`** — monotonic clock providing the nanoseconds passed to `post_render`. Default `|| 0`; plugins swap it in `build`.
- **`mirui::plugins` module** with two built-ins:
  - `StdInstantClockPlugin` (gated on the new `std` feature) — `std::time::Instant`-backed clock
  - `FpsSummaryPlugin` — accumulates `render_nanos` over a frame bucket (default 60) and emits an "avg render" line; `with_sink` lets the sink be overridden for bare-metal targets
- **`std` feature flag** (implied by `sdl`). `no_std` + `alloc` remains the default build; anything in `mirui::plugins::std_clock` or other std-only items sits behind this feature.

### Changed

- **`App` gains a generic + field for plugin storage**: the run loop now dispatches `pre_render` / `post_render` / `on_event` / `on_quit` around the existing rendering and event code. Apps that never call `add_plugin` see empty vector iteration — identical to the previous behaviour in practice.
- `add_system` now returns `&mut Self` to chain with `add_plugin`.

## [0.3.1] - 2026-05-10

### Added

- **`compose_backend!` macro** (`mirui-macros`) — build a hybrid `DrawBackend` by routing each method to a chosen field:
  ```rust
  compose_backend! {
      pub struct Hybrid {
          sw: SwDrawBackend,
          gpu: GpuBackend,
      }
      route {
          default => sw,
          blit => gpu,
          clear => gpu,
      }
  }
  ```
  Generated struct is generic over one type parameter per field, implements both `DrawBackend` and `Renderer`, and routes through the chosen field at compile time (no runtime dispatch). Unrouted methods fall back to the `default` field; unrouted default-impl methods (`fill_rect` / `stroke_rect` / `draw_line` / `draw_arc`) fall through to the `DrawBackend` trait default.
- **`RendererFactory` trait** (`mirui::app`) + **`SwDrawBackendFactory`** — let `App` build a fresh `Renderer` each frame from the framebuffer instead of hard-coding `SwDrawBackend`. `App::with_factory(backend, factory)` is the new explicit constructor; `App::new(backend)` keeps the default behaviour.
- **`App` is now generic over the factory** (`App<B, F = SwDrawBackendFactory>`). Existing `App::new(backend)` call sites compile unchanged.
- Diagnostic Levenshtein "did you mean" hints for unknown method / field names in `compose_backend!` routes.
- Two SDL examples exercising `compose_backend!`:
  - `compose_backend_demo` — direct `DrawBackend` usage with a `Logging` wrapper
  - `compose_backend_dsl` — full `ui!` + ECS + `App::with_factory` pipeline, drifting images routed through the logging field

### Changed

- `App<B>` type signature becomes `App<B, F = SwDrawBackendFactory>`. Default value means `App::new(backend)` stays source-compatible; callers that spelled out the type (e.g. `fn use_app(app: &mut App<SdlBackend>)`) continue to work via the default too. Generic bounds that added `where` clauses on `App<B>` specifically are unaffected.
- Painter now forwards every DrawBackend primitive (`draw_text` / `fill_path` / `stroke_path` / `draw_line` / `draw_arc` in addition to the earlier four).

### Fixed

- `stroke_path`: reversed the outer ring winding so the even-odd fill rule correctly carves `outer_area ∖ inner_area`. Stroked triangles and rectangles now render as continuous outlines instead of the broken-up look the earlier winding produced.

## [0.3.0] - 2026-05-10

### 🎨 The DrawBackend Release

`DrawBackend` is now a real rendering surface. `fill_path` and `stroke_path` actually work (with scanline coverage anti-aliasing), `draw_line` / `draw_arc` exist, and `rounded_rect` corners are actually round. The ESP32-C3 three-body demo holds 160 fps with correct corner AA that used to silently skip; new shapes and butterfly demos render vector graphics at 30-35 fps.

### Added

- **`Path::bbox()`** — conservative bounding box including Bezier control points
- **`Path::arc(center, radius, start, end)`** — builds an arc path using cubic Bezier segments (≤90° each, `k = 4/3 · tan(θ/4)`). Angles in degrees, CCW
- **`Fixed::sin_deg` / `Fixed::cos_deg`** — Taylor 6-term approximation, error < 0.01
- **`Fixed::{MAX, MIN, PI}`** constants + **`Point::ZERO`** constant
- **`fill_path`** on `SwDrawBackend` — scanline rasterizer with 4 sub-scanlines per row, even-odd fill, Fixed-space coverage integration. Diagonal edges render cleanly without combing
- **`stroke_path`** on `SwDrawBackend` — offset polygon with miter join (miter_limit = 4, bevel fallback), butt caps for open paths. Outer ring winding is reversed relative to inner so even-odd carves `outer ∖ inner` correctly
- **`DrawBackend::draw_line`** / **`draw_arc`** — trait default implementations routing through `stroke_path`
- `DrawCommand::Line` / `Arc` are now handled by `Renderer::draw` (previously silently dropped)
- `rounded_rect` corners now use cubic Bezier (`k = 4/3 · tan(22.5°) ≈ 0.5523`), reducing arc approximation error from ~27% of radius to ~0.03%
- Visual snapshot tests under `tests/visual_fill_path.rs` (`#[ignore]`-gated, manual run via `cargo test -- --ignored`)

### Fixed

- **`Fixed::sqrt`** — previously returned `sqrt(raw)` instead of `sqrt(raw << 8)`, off by a factor of 16 in Fixed space. `rounded_rect_coverage` was accidentally masking it because the buggy `dist - r` value always exceeded 1 and took the "no AA" branch. Corner anti-aliasing now actually functions

### Changed (⚠️ Breaking)

- **`DrawBackend` trait** gained `draw_label(&mut self, pos, text, clip, color, opa)` as a required method. Previously `draw_label` was only defined on `SwDrawBackend` directly. External implementers of `DrawBackend` must now provide a `draw_label` implementation; there is no default
- **`DrawCommand::Line` / `Arc`** fields migrated from `u16` to `Fixed` (`width`, `radius`, `start_angle`, `end_angle`), aligning with the rest of the pipeline. No known external emitters

### Performance

- ESP32-C3 three-body demo: 170 → 160 fps (-6%). The regression is a direct consequence of the `Fixed::sqrt` fix: `rounded_rect_coverage` now actually performs the per-edge AA ramp it was designed to, instead of silently taking the short-circuit branch
- New scanline rasterizer is substantially faster than the previous "per-pixel distance + sqrt" approach: shapes demo 1 fps → 35 fps (small circle) after introducing Chebyshev AABB rejection + coverage integration

## [0.2.0] - 2026-05-09

### 🎉 The Subpixel Release

mirui now renders with **24.8 fixed-point precision** across the entire pipeline — from layout to rendering to event handling. Every coordinate, every rect, every scroll offset lives in subpixel space. Anti-aliased edges come for free. And somehow, the binary got **11% smaller**.

### Added

- **`Fixed` type** — 24.8 fixed-point arithmetic with `Add`/`Sub`/`Mul`/`Div`/`Neg`, `ceil()`/`floor()`/`round()`/`sqrt()`/`abs()`, `From<i32>`/`From<u16>`/`From<u32>`/`From<f32>`
- **`Dimension` enum** — `Px(Fixed)` / `Percent(Fixed)` / `Auto` / `Content` with `resolve(parent_size)` and arithmetic ops
- **Subpixel anti-aliased rendering** — rect edges and rounded corners use coverage-based alpha blending
- **`rounded_rect_coverage()`** — replaces boolean hit test with smooth 1px falloff
- **Fast path** — integer-aligned rects with no radius skip coverage calculation entirely (zero overhead)
- **`Rect::new(x, y, w, h)`** — accepts `impl Into<Fixed>`, write `Rect::new(0, 0, 480, 320)` directly
- **`Fixed::is_integer()`** / **`Rect::is_aligned()`** — query alignment without touching raw bits
- **`Dimension::px()`** / **`Dimension::percent()`** — const constructors
- **`set_position(world, entity, x, y)`** — now accepts `impl Into<Fixed>`, pass integers or Fixed seamlessly
- **xrune-fmt CI integration** — `cargo xtask ci` checks DSL formatting

### Changed (⚠️ Breaking)

- `Rect` fields: `i32`/`u16` → `Fixed`
- `Point` fields: `i32` → `Fixed`
- `LayoutStyle.width/height/left/top`: `Option<u16>`/`Option<i32>` → `Dimension`
- `LayoutStyle.grow`: `f32` → `Fixed`
- `LayoutStyle.padding`: `u16` → `Dimension`
- `InputEvent::Touch/TouchMove/Release` coordinates: `i32` → `Fixed`
- `ScrollOffset` fields: `i32` → `Fixed`
- `DisplayInfo.scale`: `u16` → `Fixed` (now supports fractional scales like 1.5x)
- `Style.border_width/border_radius`: `u16` → `Fixed`
- `ScrollConfig.content_height/content_width`: `u16` → `Fixed`
- `compute_layout()` signature: all params now `Fixed`
- `app.run()` now uses `render_dirty()` instead of full `render()` per frame

### Performance

- ESP32-C3 binary size: **42,740B → 37,976B (-11%)** — eliminated soft-float `__mulsf3`/`__divsf3`
- Zero-cost for integer-aligned widgets (fast path bypasses coverage math)
- RISC-V disassembly confirms: `Dimension::resolve()` fully inlined, Fixed mul = single `mul` instruction

## [0.1.6] - 2026-05-08

### Added

- Query API — `World::query::<T>().and::<U>().without::<V>().collect_into(&mut buf)`
- Enchants — DSL `[expr, ...]` syntax for attaching arbitrary components
- `WidgetBuilder::image()` + DSL `image:` attribute
- ScrollView — `ScrollOffset` + `ScrollConfig` components
- Scroll drag interaction with vsync
- Inertia scrolling (velocity decay)
- Elastic bounce (snap back to boundary)
- Scroll chaining (direction-aware, boundary check at resolve time)
- Elastic resistance (spring damping on overscroll drag)
- `ComputedRect` — persist layout results to entities
- `InputEvent::TouchMove`
- Nested scroll demo
- Full README rewrite

## [0.1.5] - 2026-05-08

### Added

- HiDPI support — scale factor for SDL backend, font + image scaling
- Dirty flag system — component-level partial refresh tracking
- `render_region` — only redraw widgets intersecting dirty rect
- Absolute positioning — `Position::Absolute` + `left`/`top`
- System scheduler — `add_system` + `add_fn` (closure support)
- World resource API — `insert_resource`/`resource`/`resource_mut`
- `set_position` — automatic old+new dirty tracking with PrevRect
- `Backend::flush(area)` — partial flush with region
- `App::render_dirty` — automatic dirty rect detection in run loop
- `DeltaTime`/`ElapsedTime` resources
- DSL: `position`/`left`/`top` attributes
- `Padding::all()` convenience constructor

### Performance

- ESP32-C3 partial refresh: 160fps (vs 60fps full-screen)

## [0.1.4] - 2026-05-07

### Added

- `walk` iteration support in DSL — dynamic widget generation
- `if` conditional rendering in DSL
- Compile-time error on unknown widget attributes
- Components: Button (pressed state), ProgressBar (click-to-set), Checkbox (toggle), Image (RGBA blit)
- Built-in asset: thumbs-up image (16x16 RGBA)
- `DrawCommand::Blit` — image rendering with alpha blending
- `button_system` — automatic interaction for Button/Checkbox/ProgressBar
- `Padding::all()` convenience constructor
- `ui!` macro now returns top-level widget Entity
- components_demo, walk_demo, image_demo examples

## [0.1.3] - 2026-05-07

### Added

- `mirui-macros` crate: declarative UI DSL powered by xrune
- `ui!` macro with `parent` + `world` context — zero-cost abstraction
- Post-order codegen: children created before parent, solves `&mut World` borrow
- Component-style architecture: each function = a UI component
- dsl_demo example showcasing composable UI functions

## [0.1.2] - 2026-05-07

### Added

- Rounded rectangle rendering (border_radius support)
- Border rendering with rounded corners
- 8x8 bitmap font (ASCII 32-126)
- Text rendering: DrawCommand::Label, .text(), .text_color()
- WidgetBuilder: .border(), .border_radius(), .text(), .text_color()
- Event system: hit test, dispatch, EventHandler callback
- click_demo and rounded_demo examples

## [0.1.1] - 2026-05-06

### Added

- Backend trait: pluggable platform abstraction (display + input)
- SdlBackend: SDL2 window + texture + event pump (feature `sdl`)
- FramebufBackend: memory buffer + flush callback (no_std friendly)
- App struct: unified entry point with render + run loop
- `cargo xtask release` now creates GitHub Release with changelog notes
- InputEvent enum: Touch / Release / Key / Quit

## [0.1.0] - 2026-05-06

### Added

- ECS core: Entity (generational index), SparseSet, World, System trait
- Draw module: Rect, Point, Color, DrawCommand enum, Renderer trait, SwRenderer (fill + alpha blending)
- Layout engine: Flexbox (direction, justify, align, grow, padding)
- Widget system: Style component, WidgetBuilder, RenderSystem (ECS → Layout → Draw pipeline)
- Release profile: opt-level z, LTO, strip, panic=abort (~5KB on RISC-V)
- xtask: ci/build/test/lint/size/bump/publish/release
- SDL2 examples: hello_sdl, layout_demo, widget_demo
