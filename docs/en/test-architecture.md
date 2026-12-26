# Automated test architecture and guidelines {#test-architecture}

This guide is the authoritative reference for Mirui repository contributors and automated agents. It explains how the workspace's test suite is layered, where new tests belong, how shared test support is structured, how process-global state is isolated, and how `cargo xtask` enforces these rules in CI and before every release.

If you are writing headless UI and input-simulation tests for your own **application**, start with [Headless testing and input simulation](./testing.md). For the GitHub Actions runner matrix, see [CI checks](./ci.md).

## Four-layer test pyramid {#test-pyramid}

Every automated test in the Mirui workspace belongs to one of four layers with a single, unambiguous home, build target, and visibility boundary:

| Layer | Location | Compilation & Mounting | Visibility | Use For |
| --- | --- | --- | --- | --- |
| **L1 White-box unit tests** | `<crate>/tests/unit/<mirrored_src_path>.rs` | Two-line `#[cfg(test)] #[path = "..."] mod tests;` stub at the bottom of the corresponding `src/` file | Full access to private items; compiled into the single `--lib` / `--bin` binary | Internal invariants, private helpers, layout/raster/scheduler/VM internals |
| **L2 Black-box integration tests** | `<crate>/tests/<crate>_<group>/main.rs` + submodules | Cargo auto-discovered directory entry point (submodules in a domain share one binary) | Public API only (piercing `src/` via `#[path]` or `include!` is forbidden) | Cross-module end-to-end behavior, public API contracts, rendering & zero-alloc regressions |
| **L3 Compile-time contracts** | `<crate>/tests/<crate>_contracts/main.rs` | Single `trybuild::TestCases::new()` per crate, listed in `[package.metadata.ci].contract-tests` | Public API + macro diagnostic `.stderr` snapshots | `compile_fail` / `pass` type bounds, visibility boundaries, macro diagnostics |
| **L4 Isolated & matrix binaries** | Explicitly declared standalone binary | `[[test]]` with `required-features` (and `harness = false` when needed) in `Cargo.toml` | Dedicated OS process | Process env mutation, OS main-thread APIs, one-shot global logger, full theme/viewport matrices |

**Placement decision order**:
1. Testable through public APIs alone → add a submodule to the matching **L2** group (`<crate>/tests/<crate>_<group>/<topic>.rs`).
2. Requires access to private types, functions, or internal state → add to **L1** (`<crate>/tests/unit/<mirrored_path>.rs`).
3. Verifies compile failures or external visibility diagnostics → add to **L3** (`<crate>_contracts`).
4. Mutates irreversible process-global state (env vars, OS main thread, one-shot global logger) → keep in an **L4** allowlisted standalone binary.

---

## Clean source tree and externalized unit tests {#unit-tests}

To keep production source files concise, scannable, and free of sprawling test blocks, Mirui enforces a **zero test code in `src/`** rule across every workspace crate:

1. **Zero test-only files inside `src/`**: No `tests.rs`, `*_tests.rs`, `*_test.rs`, `**/tests/**/*.rs`, or `test_support.rs` may live under any crate's `src/` directory.
2. **Zero inline `#[cfg(test)] mod ... { ... }` blocks inside `src/`**: Do not append inline test modules or standalone `#[test]` functions to source files.
3. **Two-line mirrored mount**: Place every white-box unit suite under `<crate>/tests/unit/` and mount it from the matching source file with a two-line `#[path]` declaration:

```rust,ignore
// Bottom of src/ui/dirty.rs
#[cfg(test)]
#[path = "../../tests/unit/ui/dirty.rs"]
mod tests;
```

This layout keeps the best of both worlds:
- **Zero extra link overhead**: Externalized unit tests still compile into the crate's single `--lib` test binary without creating extra integration binaries.
- **Full white-box visibility**: `use super::*;` inside `tests/unit/ui/dirty.rs` behaves identically to an inline `mod tests`, retaining full access to private functions, fields, and `pub(crate)` invariants while keeping `src/` 100% production code.

### Mirror path convention {#mirror-path-convention}

- File module `src/a/b.rs` → `tests/unit/a/b.rs` (adjust relative `../` segments for nesting depth).
- Directory module `src/a/b/mod.rs` → `tests/unit/a/b/mod.rs` or topic submodules under `tests/unit/a/b/`.
- When a white-box unit file grows past ~1,500 lines, split it into a topic directory (for example `tests/unit/ui/view/mod.rs` plus focused submodules) instead of letting a single file bloat.
- Shared white-box fixtures live in `<crate>/tests/unit/support.rs` (mounted from `lib.rs` under `#[cfg(test)]`).

---

## Domain-grouped integration tests {#integration-groups}

Cargo compiles and links every top-level `tests/*.rs` file as a separate executable. When a crate accumulates dozens or hundreds of loose `.rs` files, incremental builds re-link dozens of multi-megabyte binaries and burn gigabytes of disk space.

Mirui uses Cargo's directory entry-point pattern (`tests/<crate>_<group>/main.rs`):
- Cargo treats only `tests/<dir>/main.rs` as an integration test binary.
- All sibling `.rs` files in that directory are ordinary submodules wired via `mod ...;` in `main.rs`, sharing one linked binary and one global allocator.
- Because `cargo xtask ci` requires integration binary names to be globally unique across the workspace, every group directory uses the `<crate>_<group>` prefix.

### Adding an integration test {#adding-an-integration-test}

**Do not** drop a new loose `.rs` file directly under `tests/`. Follow two steps instead:

1. Create or edit a topic submodule inside the matching domain directory (for example `tests/mirui_events_widgets/my_feature.rs`).
2. Register `mod my_feature;` in that group's `main.rs`.

```rust,ignore
// tests/mirui_events_widgets/main.rs
mirui_test_support::install_tracking_allocator!();

mod focus;
mod gestures;
mod my_feature;
```

- Integration tests enforce strict black-box boundaries: `#[path = "../src/..."]` and `include!("../src/...")` are forbidden anywhere under `tests/` outside `tests/unit/`. Any test that needs crate internals belongs in L1 `tests/unit/`.

### Workspace integration groups {#workspace-groups}

| Crate | Grouped Binaries (`tests/<name>/main.rs`) | Isolated / Contract Binaries |
| --- | --- | --- |
| `mirui` | `mirui_app_ecs`, `mirui_observability`, `mirui_compose_ui`, `mirui_events_widgets`, `mirui_model_persist`, `mirui_render_text`, `mirui_resources_gallery` | `mirui_contracts` (trybuild), `sdl_poll_event` (SDL env vars), `native_clipboard` (`harness = false`), `log_bridge` (one-shot global logger) |
| `mircc` | `mircc_typed`, `mircc_e2e`, `mircc_conformance`, `mircc_cli`, `mircc_logging` | — |
| `mirvm` | `mirvm_runtime`, `mirvm_models` | — |
| `mirx` | `mirx_integration` | `mirx_contracts` (trybuild) |
| `mirui-macros` | — | `mirui_macros_contracts` (trybuild), `model_cross_crate` |
| `mirui-sprite-stack` | `sprite_stack_core`, `sprite_stack_widget` | — |
| `mirui-live` | `live_device`, `live_host` | — |
| `mirui-bench` | `mirui_bench_suite` | — |
| `gallery` / small crates | Single-entry groups (`mirui_continuum`, `mirui_schema`, `miril`, etc.) | `gallery_theme_viewport_matrix` (`snapshot` / `web-canvas` matrix) |

---

## Compile-time contracts and feature gates {#contracts-and-features}

### Single `trybuild` binary per crate {#single-trybuild-per-crate}

Each `trybuild::TestCases::new()` spawns a nested `cargo` build. Splitting contracts across multiple binaries or creating multiple `TestCases` instances multiplies CI build time. Therefore:

1. Each crate that uses `trybuild` has at most **one** `<crate>_contracts` binary and **one** `trybuild::TestCases::new()` call.
2. Every contract binary must be listed in `[package.metadata.ci].contract-tests` so CI routes it exclusively to the pinned-toolchain `contracts-*` jobs rather than runtime jobs.
3. Never register overlapping globs that compile the same fixture twice, and never duplicate macro diagnostic fixtures across crates.

```toml
# Cargo.toml
[package.metadata.ci]
contract-tests = ["mirui_contracts"]
```

### Use `required-features` instead of bare `#![cfg(feature = ...)]` {#required-features}

Do not gate an integration test binary with a bare top-level `#![cfg(feature = "...")]`. Cargo will still compile it into a silent `0 passed` shell binary, hiding untested code from CI.

Whenever an integration test requires Cargo features, declare `required-features` on its `[[test]]` target in `Cargo.toml`:

```toml
[[test]]
name = "log_bridge"
path = "tests/log_bridge.rs"
required-features = ["log-bridge"]
```

File-level `#![cfg(...)]` is reserved for pure platform gates (such as `target_os = "linux"`, `unix`, or `windows`).

---

## Shared test support and concurrency isolation {#shared-support-and-isolation}

### Layered test support (acyclic DAG) {#test-support-layers}

Shared test utilities follow a strict acyclic dependency graph so nothing leaks into published crates (`publish = false`, consumed via path-only `[dev-dependencies]` with no `version`):

- **Workspace foundation `mirui-test-support` (`test-support/`)**:
  - `alloc_track`: the workspace's single thread-local `TrackingAllocator` and `install_tracking_allocator!()` macro supporting allocation counts, requested/freed byte totals, OOM injection, panic-safe `Drop` guards, and teardown-safe `try_with`. **Hand-rolled `unsafe impl GlobalAlloc` is forbidden outside `test-support`.**
  - `temp`: RAII `TempDir` (unique directory keyed by PID + atomic counter, removed on `Drop`; never write fixed paths under `/tmp` or leave stale directories in the repo).
  - `png`: `assert_valid_png` and minimal PNG helpers.
  - `sync_cells`: `Rc`/`Cell`/`RefCell` shims compatible with the `sync` feature.
  - Optional `mirx-fixtures` feature: shared MIRX container, image, vector, font, and animation fixtures (enabled only by crates above `mirx`, never by `mirx` itself, keeping the DAG cycle-free).
- **Crate-local `support/` modules**:
  - `mirui`: `tests/unit/support.rs` (`RecordingRenderer`, `StubRenderer`, `QueuedSurface`, `SwCanvasFixture`, `WgpuTestContext`) and `tests/support/` (`SharedStore`, black-box helpers). Prefer `App::advance_ms` or `MonoClock::manual` over ad-hoc `static AtomicU64` clocks.
  - `mircc`: `mircc/tests/support/` (`Dual`, `dual_module!`, `typed_module!`, `pack_mirx`, `load_mrvm_mod`, `MirccCli`).
  - `mirvm`: `mirvm/tests/support/` (`VmHarness`, `mirui_spawn_fn`, model thunk builders).
  - `extensions/live` and `extensions/sprite-stack`: crate-local `tests/support/` (`MockLiveLink`, `SpriteStackFixture`).

### Concurrency and process-global state {#concurrency-and-global-state}

When multiple test modules run in parallel inside one consolidated binary, obey these isolation contracts:

1. **Global tracking allocator**: Call `mirui_test_support::install_tracking_allocator!()` once at the top of each integration group's `main.rs`. Because counters are `thread_local!`, parallel test threads stay isolated.
2. **`perf::Capture` singleton**: Tests that enable global trace capture (`frame_trace`, `perf_report_builder`) serialize through the group's shared `CAPTURE_LOCK: Mutex<()>`.
3. **Global log registry**: Tests that only observe log records should use scoped `subscribe()`. Any test calling `clear_sinks()` or `set_max_level()` must acquire the group's `LOG_LOCK`.
4. **Irreversible process-global state**: Tests that mutate environment variables (`SDL_VIDEODRIVER`), require the OS main thread (`native_clipboard`), or register the one-shot `log::set_logger` (`log_bridge`) stay in allowlisted L4 standalone binaries.
5. **`no_std` unit tests**: Without `std`, the reactive runtime falls back to a process-global critical section. Run `--no-default-features` unit tests with `-- --test-threads=1`.

---

## Common commands and pre-release gate {#commands-and-gate}

During daily development, run targeted commands covering only the crates and groups you touched:

```sh
# 1. Run the static test-layout gate (<100ms, zero compilation)
cargo xtask ci test-layout

# 2. Run a single module's white-box unit tests (L1)
cargo test --lib --features std ui::dirty::

# 3. Run one integration group or a single submodule inside it (L2)
cargo test --features std --test mirui_events_widgets
cargo test --features std --test mirui_events_widgets gestures::

# 4. Run a crate's compile-time contract suite (L3)
cargo test --features std --test mirui_contracts
cargo test -p mirui-macros --test mirui_macros_contracts

# 5. Run GPU renderer unit tests and the Gallery theme/viewport matrix (L1 / L4)
cargo test --lib --features sdl-gpu,wgpu render::
cargo test -p gallery --no-default-features --features snapshot --test gallery_theme_viewport_matrix

# 6. Verify no_std unit tests and bare-metal cross compilation
cargo test --lib --no-default-features -- --test-threads=1
cargo build --lib --no-default-features --features quad-aa --target riscv32imc-unknown-none-elf
```

### Enforced `xtask test-layout` rules {#enforced-rules}

`cargo xtask ci test-layout` runs both in **GitHub Actions CI** (the `format` group) and **locally at the start of `cargo xtask release`** before pushing or publishing. Violations of any of the seven rules below fail immediately:

| Rule | What Is Blocked | Allowed Exceptions |
| --- | --- | --- |
| **Zero test files in `src/`** | `tests.rs`, `*_tests.rs`, `*_test.rs`, `**/tests/**/*.rs`, or `test_support.rs` under any crate's `src/` | None |
| **Zero inline test blocks in `src/`** | Inline `#[cfg(test)] mod ... { ... }` blocks or standalone `#[test]` functions inside `src/**/*.rs` | Two-line `#[path = ".../tests/unit/..."] mod ...;` mounts only |
| **No loose integration binaries** | Integration test targets under `tests/` that neither use `tests/<group>/main.rs` nor appear on the explicit allowlist | Allowlisted L3 contract binaries, L4 isolated singletons, and single-target small crates |
| **Single `trybuild` per crate** | More than one `trybuild::TestCases::new()` call in a crate, or a `trybuild` binary missing from `[package.metadata.ci].contract-tests` | None |
| **No piercing `src/` from black-box tests** | `#[path = "...src/..."]` or `include!("...src/...")` anywhere in `tests/` outside `tests/unit/` | None |
| **Single `GlobalAlloc`** | Any `impl GlobalAlloc` in the workspace outside `test-support/src/alloc_track.rs` | None |
| **No bare feature gates** | Top-level `#![cfg(...feature...)]` in an integration test entry file without matching `[[test]] required-features` in `Cargo.toml` | Pure platform gates (`target_os`, `unix`, `windows`) only |
