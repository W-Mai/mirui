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
mircc pack panel.rs --image bg=bg.mirx --font hud:16=hud.mirx --i18n en=en.toml
mircc check panel.rs
mircc inspect panel.mirx
```

`mircc pack` compiles module source, grafts pre-encoded `.mirx` chunks without re-encoding, merges i18n tables, and optionally invokes external `icu` CLI (`icu_tool`) with content-hash caching when raw media sources (`.png`, `.svg`, `.ttf`) are declared in `mirvm.toml`.
