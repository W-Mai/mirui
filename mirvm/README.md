# mirvm

Zero-allocation `#![no_std]` bytecode virtual machine, verifier, and runtime linker for **mirui** dynamic modules (`.mirx` / `MRVM`).

## Highlights

- **Fail-closed static verifier**: CRC32 integrity, bounds/alignment checks, scalar constant whitelist, static CFG stack-depth checking, blueprint cycle & root-mutation protection, and derived `CapabilityMask` enforcement.
- **Zero-copy loading & zero steady-state hot-path allocations**: `Module::from_mirx(&'static [u8])` borrows straight from flash/ROM; hot reactive calls and `format_args!` run in stack/pool buffers.
- **Atomic in-place hot-reload**: validates active mounts and bundled assets before mutating `World`, migrates model state, and rolls back cleanly on error.
- **Declarative mounting**: `mirvm::mount("pkg::panel")` mounts directly inside `ui!` without panicking (rendering a fallback fault frame on error), alongside `mirvm::try_mount` for explicit `Result` handling.

## Choosing the MIRX script API

The default `mirx-api` feature registers the `mirx` namespace in each
`VmRuntime`. Hosts that only read MIRX packages, fonts or images can set
`default-features = false` and select `features = ["builtins"]` on their
`mirvm` dependency. The package and asset readers remain available.

Check the compiled module's native dependencies when choosing a host.
For example, `mirui::render::scene::MirxColor` is a re-export and a call
to its `rgb` constructor can import `mirx`. Enable `mirx-api` or register
`mirui::api::Mirx` explicitly with `with_native_api` for such modules.
Cargo combines the features requested by dependencies of the same build.
