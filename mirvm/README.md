# mirvm

Zero-allocation `#![no_std]` bytecode virtual machine, verifier, and runtime linker for **mirui** dynamic modules (`.mirx` / `MRVM`).

## Highlights

- **Fail-closed static verifier**: CRC32 integrity, bounds/alignment checks, scalar constant whitelist, static CFG stack-depth checking, blueprint cycle & root-mutation protection, and derived `CapabilityMask` enforcement.
- **Zero-copy loading & zero steady-state hot-path allocations**: `Module::from_mirx(&'static [u8])` borrows straight from flash/ROM; hot reactive calls and `format_args!` run in stack/pool buffers.
- **Atomic in-place hot-reload**: validates active mounts and bundled assets before mutating `World`, migrates model state, and rolls back cleanly on error.
- **Declarative mounting**: `mirvm::mount("pkg::panel")` mounts directly inside `ui!` without panicking (rendering a fallback fault frame on error), alongside `mirvm::try_mount` for explicit `Result` handling.
