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

Editors can call `Compiler::new().with_native_uses(true)` and read
`out.native_uses` after a successful build. Match `NativeUse::import` to the
import index in that exact module. Each record also names the namespace and
local call ID. The same import can have several source ranges. Lines and
Unicode scalar columns start at one and the end position is exclusive.

Keep the map beside the compiled artifact. The bytecode and bindings stay
identical. Recheck the same map when the target changes and discard it on
edits. Report failures without a reliable location at module level.

## CLI Usage

```bash
mircc compile panel.rs --out-mirx panel.mirx --out-bind panel.bind.rs
mircc pack mirvm.toml
mircc pack panel.rs --image bg=bg.mirx --frames anim=anim.mirx --font hud:16=hud.mirx --i18n en=en.toml
mircc check panel.rs
mircc previews panel.rs --json
mircc fmt panel.rs controls.rs
mircc fmt --check panel.rs controls.rs
mircc inspect panel.mirx
```

For a module, `mircc inspect` reports the full file size, the size of the
embedded MRVM executable, its instruction count and the byte length of each
nonempty section. The executable includes the asset directory. Bundled images
and fonts contribute to the file size separately.

`mircc fmt` formats braced `ui!` blocks in place. Use `--check` to report
differences without writing files. For the surrounding Rust, run `rustfmt`
first. Editors can call `mircc::format_ui_macros(source)` directly. Line and
block comments stay with their widgets, attributes and event handlers.
Blocks with multiline literals or incomplete syntax keep their original text.

`mircc pack` compiles module source, grafts pre-encoded `.mirx` chunks without re-encoding, merges i18n tables, and optionally invokes external `icu` CLI (`icu_tool`) with content-hash caching when raw media sources (PNG, SVG, TTF, GIF, APNG, or animated WebP) are declared in `mirvm.toml`.

Animated sequences use `[assets.frames.<name>]` in `mirvm.toml`. Set `mirx` to a
pre-encoded FRAMES file or `src` to an animation for `icu encode-frames`.

```toml
[assets.frames.anim]
src = "assets/anim.gif"
play_count = 0
```

Use the asset name as an image token, for example `Image (src: "anim")`.

## Inspecting a native extension

A `.mrapi` file describes the types and calls a native extension exports. To see a real example, run these commands from the mirui workspace.

```sh
cargo run -p mirui-sprite-stack --example native_api -- target/sprite.mrapi
cargo run -p mircc -- inspect target/sprite.mrapi
```

`inspect` verifies the description and prints its namespace, API version, fingerprint, type declarations and callable signatures in local ID order. The host supplies the implementation. Give the file to the compiler when the module imports the extension.

```sh
mircc check panel.rs --extension target/sprite.mrapi
mircc compile panel.rs --extension target/sprite.mrapi --out-mirx panel.mirx
```

An embedded compiler can take the same description in memory through `Compiler::with_api`. The Playground uses `SpriteStackApi::description()` for compilation and registers `SpriteStackApi` with its preview VM.

## Native calls for firmware

When a device runs a known set of modules, generate a single Rust expression
from all the compiled files it should support. Both input formats can be mixed.

```bash
mircc native-profile panel.mirx settings.mrvm --out firmware/src/device.rs
mircc inspect firmware/src/device.rs
```

`inspect` reads the generated macro without executing Rust. For each namespace
it shows the version, fingerprint and selected call count. The rows use the
same `namespace#id` as Live diagnostics, followed by the operation and its
name. Parameter types distinguish overloads.

For extension names, add `--extension path/to/api.mrapi` for each description.
Without one, the IDs remain visible and are marked unresolved. A mismatched
version or fingerprint stops inspection before any names are printed.

Include the result in the host with
`mirvm::ModuleResourcesPlugin::from_profile(include!("device.rs"))`.
The output contains the sorted union of the modules' native imports. Input
order and duplicate imports have no effect. Any module using a subset of those
calls and the same dependency identities can still load. Regenerate and rebuild
the firmware when adding new calls or changing the native ABI.

The compiler checks the `mirui`, `mirx` and `lang` dependencies before
writing the file. The VM supplies `lang` directly.

Build `mircc` with `--features audio` to use `mirui::audio` in scripts,
including constant expressions such as `AudioTone::new(...)`.
`native-profile` then checks `mirui_audio` and selects `MiruiAudio`
automatically. Enable the `audio` feature on the host's `mirvm` dependency too.

For each external namespace, pass a path to the Rust manifest in the firmware,
for example `--api mirui_sprite_stack=::mirui_sprite_stack::SpriteStackApi`.
The Rust build checks each manifest against the recorded version, fingerprint
and local IDs. Dependencies with no imports retain their asset decoders.

This selection covers native calls. Size limits, assets, access permissions
and other module requirements still apply. Keep the default host for devices
that need to accept arbitrary scripts using all available calls.
