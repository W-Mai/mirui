# mircc

Dual-mode Rust subset compiler and typed binding generator for **mirui** dynamic modules (`MRVM` / `.mirx`).

Compiles standard `mirui` Rust source (`#[model]`, `#[compose]`, `#[system]`, `#[timer]`, `#[view]`, `#[component]`, `#[animate]`, `#[event]`, `#[install]`, `#[paint]`, `#[preview]`, `#[niche]`, `ui!`, `style!`, `format_args!`) into verified `mirvm` bytecode and generated `.bind.rs` host bindings.

## Library Usage

```rust,no_run
use mircc::Compiler;

let cc = Compiler::new().with_module_name("panel");
let out = cc.compile_file("panel.rs")?;
```

### Map native imports to source

Editors can call `Compiler::new().with_native_uses(true)` and read `out.native_uses` after a successful build. Match `NativeUse::import` to the import index in that exact module. Each record also names the namespace and local call ID. The same import can have several source ranges. Lines and Unicode scalar columns start at one and the end position is exclusive.

Keep the map beside the compiled artifact. The bytecode and bindings stay identical. Recheck the same map when the target changes and discard it on edits. Report failures without a reliable location at module level.

## Installation

```sh
# Homebrew (macOS / Linux)
brew install W-Mai/cellar/mircc

# Scoop (Windows)
scoop bucket add w-mai https://github.com/W-Mai/scoop-bucket
scoop install w-mai/mircc

# npm / bun / pnpm (all platforms — both `mircc` and `@mirui-rs/mircc` are published)
npm install -g mircc
# or: npm install -g @mirui-rs/mircc / npx mircc --help / npx @mirui-rs/mircc --help

# Python / pip / uvx (all platforms — pure native binary wheel)
pip install mircc
# or run without installing: uvx mircc --help

# Docker / GHCR (linux/amd64 & linux/arm64)
docker run --rm -v "$PWD:/work" ghcr.io/w-mai/mircc --help

# Prebuilt installer (macOS / Linux)
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/W-Mai/mirui/releases/latest/download/mircc-installer.sh | sh

# Prebuilt installer (Windows PowerShell)
powershell -ExecutionPolicy Bypass -c "irm https://github.com/W-Mai/mirui/releases/latest/download/mircc-installer.ps1 | iex"

# Fast binary install via cargo-binstall or source build via cargo
cargo binstall mircc
cargo install mircc
```

Enable shell completions (`bash`, `zsh`, `fish`, `powershell`, `elvish`):

```sh
mircc completions zsh > "${fpath[1]}/_mircc"
```

## CLI Usage

Like `gcc` and `rustc`, compiling/bundling is the default action — pass a `.rs` file, a `mirvm.toml` manifest, or a project directory (e.g. `mircc .`):

```bash
mircc panel.rs -o dist/panel.mirx --bind dist/panel.bind.rs
mircc panel.rs -o dist/panel.mrvm
mircc mirvm.toml
mircc .
mircc panel.rs --image bg=bg.mirx --frames anim=anim.mirx --font hud:16=hud.mirx --i18n en=en.toml
mircc --check panel.rs
mircc preview panel.rs
mircc preview panel.rs --size 240x320 --format rgb565 --snapshot out.png
mircc preview ui_geist.mirx --snapshot font.png
mircc preview --list panel.rs --json
mircc fmt panel.rs controls.rs
mircc fmt --check src/
mircc fmt --stdin < panel.rs
mircc inspect panel.mirx
mircc inspect panel.mirx --json
```

For a module, `mircc inspect` reports the full file size, the size of the embedded MRVM executable, its instruction count and the byte length of each nonempty section. The executable includes the asset directory. Bundled images and fonts contribute to the file size separately. Pass `--json` to emit machine-readable output for `.mirx`, `.mrvm`, `.mrapi`, or firmware profile files.

`mircc fmt` formats braced `ui!` blocks in place across files or directories, or via `--stdin`. Use `--check` to report differences without writing files. For the surrounding Rust, run `rustfmt` first. Editors can call `mircc::format_ui_macros(source)` directly. Line and block comments stay with their widgets, attributes and event handlers. Blocks with multiline literals or incomplete syntax keep their original text.

Passing a `mirvm.toml` manifest (or directory containing one, or direct asset flags with `<input.rs>`) compiles module source, grafts pre-encoded `.mirx` chunks without re-encoding, merges i18n tables, and optionally invokes external `icu` CLI (`icu_tool`) with content-hash caching when raw media sources (PNG, SVG, TTF, GIF, APNG, or animated WebP) are declared in `mirvm.toml`. Both CLI flags (`-e/--extension`, `--strip-previews`) and `[module]` fields (`extensions = [...]`, `strip_previews = true`) work uniformly in manifest and single-file modes.

Animated sequences use `[assets.frames.<name>]` in `mirvm.toml`. Set `mirx` to a pre-encoded FRAMES file or `src` to an animation for `icu encode-frames`.

```toml
[assets.frames.anim]
src = "assets/anim.gif"
play_count = 0
```

Use the asset name as an image token, for example `Image (src: "anim")`.

## Live Preview & Headless Snapshots

`mircc preview` runs a lightweight, zero-C-dependency local renderer (powered by `mirui`'s `softbuffer` desktop surface) for `.rs` dynamic UI modules, `mirvm.toml` projects (compiled in memory without polluting the directory), `.mrvm` bytecode, and pure `.mirx` assets (`IMAGE`, `FRAMES`, `VECTOR`, `FONT`).

```bash
# Interactive desktop window with hot reload, resizable viewport, and Studio HUD
mircc preview panel.rs
mircc preview . --entry "Counter · Dark" --format rgb565

# Inspect pure .mirx media assets (IMAGE / FRAMES / VECTOR / FONT)
mircc preview assets/ui_geist.mirx

# Headless PNG export (available on all targets including static musl & Docker)
mircc preview panel.rs --size 240x320 --at 250 --snapshot out.png

# List #[preview] declarations (human-readable or JSON for editor plugins)
mircc preview --list src/ --json
```

Default behavior imposes zero artificial restrictions: the window is freely resizable (flowing responsively when no fixed `--size` or `#[preview(size)]` is declared, or centered with device-frame magnification when locked), hot reload watches `.rs` / `mirvm.toml` / assets automatically (`--no-watch` disables), and custom `-e ext.mrapi` extensions are auto-stubbed with deterministic zero values (`--strict-extensions` opts into strict failure).

Desktop HUD shortcuts (all controls are also clickable in the Studio dock with hover hints): `[` / `]` switch `#[preview]` entries, `T` toggle light/dark theme, `M` mute/unmute native desktop audio, `Space` pause/resume clock, `.` single-step 16 ms, `L` toggle Lock ↔ Free viewport, `O` rotate portrait ↔ landscape, `+` / `-` zoom scale, `G` pixel grid & eyedropper overlay, `F` toggle RGBA8888 ↔ RGB565 quantization, `I` toggle Inspector strip (live render time, framebuffer RAM, color eyedropper & viewport presets), `?` toggle shortcuts cheatsheet, `Cmd/Ctrl+S` save PNG snapshot, `R` force reload, `F2` browse embedded assets inside composite `.mirx` bundles, `Tab` toggle HUD.

## Inspecting a native extension

A `.mrapi` file describes the types and calls a native extension exports. To see a real example, run these commands from the mirui workspace.

```sh
cargo run -p mirui-sprite-stack --example native_api -- target/sprite.mrapi
cargo run -p mircc -- inspect target/sprite.mrapi
```

`inspect` verifies the description and prints its namespace, API version, fingerprint, type declarations and callable signatures in local ID order. The host supplies the implementation. Give the file to the compiler when the module imports the extension.

```sh
mircc --check panel.rs -e target/sprite.mrapi
mircc panel.rs -e target/sprite.mrapi -o panel.mirx --no-bind
```

An embedded compiler can take the same description in memory through `Compiler::with_api`. The Playground uses `SpriteStackApi::description()` for compilation and registers `SpriteStackApi` with its preview VM.

## Native calls for firmware

When a device runs a known set of modules, generate a single Rust expression from all the compiled files it should support. Both input formats can be mixed.

```bash
mircc link panel.mirx settings.mrvm -o firmware/src/device.rs
mircc inspect firmware/src/device.rs
```

`inspect` reads the generated macro without executing Rust. For each namespace it shows the version, fingerprint and selected call count. The rows use the same `namespace#id` as Live diagnostics, followed by the operation and its name. Parameter types distinguish overloads.

For extension names, add `-e path/to/api.mrapi` for each description. Without one, the IDs remain visible and are marked unresolved. A mismatched version or fingerprint stops inspection before any names are printed.

Include the result in the host with `mirvm::ModuleResourcesPlugin::from_profile(include!("device.rs"))`. The output contains the sorted union of the modules' native imports. Input order and duplicate imports have no effect. Any module using a subset of those calls and the same dependency identities can still load. Regenerate and rebuild the firmware when adding new calls or changing the native ABI.

The compiler checks the `mirui`, `mirx` and `lang` dependencies before writing the file. The VM supplies `lang` directly.

The `audio` feature is enabled by default in the `mircc` CLI, so `mirui::audio` (including constant expressions such as `AudioTone::new(...)`) works out of the box and `mircc link` checks `mirui_audio` and selects `MiruiAudio` automatically. Enable the `audio` feature on the host's `mirvm` dependency too.

For each external namespace, pass a path to the Rust manifest in the firmware, for example `--api mirui_sprite_stack=::mirui_sprite_stack::SpriteStackApi`. The Rust build checks each manifest against the recorded version, fingerprint and local IDs. Dependencies with no imports retain their asset decoders.

This selection covers native calls. Size limits, assets, access permissions and other module requirements still apply. Keep the default host for devices that need to accept arbitrary scripts using all available calls.
