# mirvm

Zero-allocation `#![no_std]` bytecode virtual machine, verifier, and runtime linker for **mirui** dynamic modules (`.mirx` / `MRVM`).

## Highlights

- **Fail-closed static verifier**: CRC32 integrity, bounds/alignment checks, scalar constant whitelist, static CFG stack-depth checking, blueprint cycle & root-mutation protection, and derived `CapabilityMask` enforcement.
- **Zero-copy loading & zero steady-state hot-path allocations**: `Module::from_mirx(impl Into<SharedBytes>)` borrows straight from flash/ROM or mapped snapshots (`SharedBytes::from_mapped`, `&'static [u8]`, `Vec<u8>`); hot reactive calls and `format_args!` run in stack/pool buffers.
- **Atomic in-place hot-reload**: validates active mounts and bundled assets before mutating `World`, migrates model state, rolls back cleanly on error, and offers two-phase `VmRuntime::activate_reload` to keep the previous revision alive until the host confirms the first presented frame.
- **Declarative mounting**: `mirvm::mount("pkg::panel")` mounts directly inside `ui!` without panicking (rendering a fallback fault frame on error), alongside `mirvm::try_mount` for explicit `Result` handling.

## Setting execution budgets

```rust
use mirvm::{VmLimits, VmRuntime};

let vm = VmRuntime::new().with_vm_limits(VmLimits::mcu_standard());
assert_eq!(vm.vm_limits().ram_bytes(), 20 * 1024);
```

| Preset | Call depth | Value stack (8-byte slots) | Strings per module | Vectors per module | Decoded assets (`asset_bytes`) |
| --- | ---: | ---: | ---: | ---: | ---: |
| `mcu_standard()` | 12 | 512 | 8 KiB | 8 KiB | 64 KiB |
| `desktop()` (default on all targets) | 16 | 1,536 | 32 KiB | 16 KiB | 2 MiB |

At load and reload, `predecode_instructions` sets the largest instruction count
eligible for the decoded cache. The MCU preset caches up to 2,048 instructions
(about 20 KiB of instruction words and source offsets, plus function and switch
tables). Larger modules execute directly from the verified buffer. The desktop
preset caches all modules. Set the threshold to zero to disable predecoding.

Both presets keep the same fuel, model slot and generation limits. Override
individual fields with Rust struct update syntax. The first call allocates
the shared stack. `ram_bytes()` counts that stack and one module's string
and vector limits. Each additional module has its own string and vector
budgets. Allow separate room for parsed code, models, reload staging,
native resources and transport buffers. Verification limits and the native
API selection are independent of these execution budgets.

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

## Keeping a compiler catalog

A device can link and run compiled modules without storing type names,
method signatures or property descriptions. Each generated manifest supplies
its namespace, version, fingerprint, callable checks and function table.
`NativeRegistry::dependency` and import validation work in every configuration.

The default `native-catalog` feature also implements `ApiCatalog` on
`NativeRegistry` for hosts that look up entries by name. A host that
only executes bytecode can select these features on its `mirvm` dependency.

| Required by the device | Features with `default-features = false` |
| --- | --- |
| Built-ins and the `mirui` script API | `["builtins"]` |
| Also expose the `mirx` script API | `["builtins", "mirx-api"]` |
| Also expose the `mirui::audio` script API | `["builtins", "audio"]` |
| Enable file watching & host OS loaders | `["builtins", "std"]` |
| Enable `#[persist]` module state snapshots | `["builtins", "persistence"]` |

The `audio` feature registers `mirui_audio` in the default profile.
For playback, install `AudioPlugin` with the host's audio sink.

Calling `NativeApi::description()` directly still retains the corresponding
description. `register_parts` validates a supplied description and builds its
policy table at registration time. Prefer `register::<MyApi>()` for generated
manifests so the VM can borrow both tables from static storage.

## Selecting calls for a known set of modules

A firmware build can use a `NativeProfile` generated from compiled modules.
The expression in `device.rs` selects native calls by their original IDs.
Use the same manifests when compiling the modules and the device.

```rust
let modules = mirvm::ModuleResourcesPlugin::from_profile(include!("device.rs"))
    .with_mirx("panel", &include_bytes!("panel.mirx")[..]);
app.add_plugin(modules);
```

Set the profile when the plugin first installs the VM. Add other complete
namespaces with `with_native_api`. The default plugin reuses an existing VM.
An explicit profile on an already initialized VM is a setup error.

For direct runtime construction, use `VmRuntime::from_profile`. For lean
firmware, load modules through the configured resource plugin. Direct
helpers that automatically create a default VM, such as `App::load_module`,
can retain the default function tables in the binary.

The default profile follows the feature settings above. An explicit profile
only registers the listed namespaces, their module asset decoders and the
selected calls. Language intrinsics remain available. With `native-catalog`,
reflection still describes the complete ABI of each included namespace.
Use `VmRuntime::check_native_imports` to test actual availability. The VM
checks every imported ID when loading and reloading, even when the namespace
fingerprint matches. A new module using a subset can run unchanged.
