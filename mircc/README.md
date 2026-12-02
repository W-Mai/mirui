# mircc

Dual-mode Rust subset compiler and typed binding generator for **mirui** dynamic modules (`MRVM` / `.mirx`).

Compiles standard `mirui` Rust source (`#[model]`, `#[compose]`, `#[timer]`, `ui!`, `style!`, `format_args!`) into verified `mirvm` bytecode and generated `.bind.rs` host bindings.

## Library Usage

```rust,no_run
use mircc::Compiler;

let cc = Compiler::new().with_module_name("panel");
let out = cc.compile_file("panel.rs")?;
```

## CLI Usage

```bash
mircc compile panel.rs --out-mirx panel.mirx --out-bind panel.bind.rs
mircc pack mirvm.toml
mircc pack panel.rs --image bg=bg.mirx --frames anim=anim.mirx --font hud:16=hud.mirx --i18n en=en.toml
mircc check panel.rs
mircc inspect panel.mirx
```

`mircc pack` compiles module source, grafts pre-encoded `.mirx` chunks without re-encoding, merges i18n tables, and optionally invokes external `icu` CLI (`icu_tool`) with content-hash caching when raw media sources (PNG, SVG, TTF, GIF, APNG, or animated WebP) are declared in `mirvm.toml`.

Animated sequences use `[assets.frames.<name>]` in `mirvm.toml`. Set `mirx` to a
pre-encoded FRAMES file or `src` to an animation for `icu encode-frames`.

```toml
[assets.frames.anim]
src = "assets/anim.gif"
play_count = 0
```

Use the asset name as an image token, for example `Image (src: "anim")`.
