# CI checks {#ci-checks}

`cargo xtask ci` runs the complete verification pipeline—from formatting and `cha` architectural analysis to dual-configuration runtime tests (`std` + `linux-fb`), `trybuild` compile-fail contracts, and bare-metal cross targets.

<ArchFlow kind="ci-matrix" />

## Running CI checks locally {#running-ci-checks-locally}

Use `cargo xtask ci --list` to list all registered checks, or pass specific check names to run a subset:

```sh
cargo xtask ci format
cargo xtask ci test-layout
cargo xtask ci cha-policy cha-analysis
cargo xtask ci tests-std
cargo xtask ci contracts-std
cargo xtask ci host-clippy examples
cargo xtask ci wasm-check riscv-check linux-fb-check tui-check
```

Names are validated before execution: unknown or duplicate check names fail immediately instead of silently falling back. Each check reports elapsed wall time (including subprocess execution and OS scheduling).

Local runs can skip cross-compilation targets or Linux-only checks when their host prerequisites are unavailable. In GitHub Actions, a selected check with a missing target or unsupported host fails hard instead of reporting a successful skip.

On Apple Silicon macOS with Homebrew, `.cargo/config.toml` already configures the `/opt/homebrew/lib` library search path for both native builds and doctests. If your SDL2 library lives in a custom prefix, pass `RUSTDOCFLAGS="-L native=/path/to/lib"` when running `cargo xtask ci tests-std`.

---

## Check groups and runner matrix {#check-groups-and-runner-matrix}

GitHub Actions reads `.github/ci-matrix.json` and runs **10** concurrent check groups on isolated runners. Every group uses a dedicated Rust cache key and installs only its required toolchain components (`rustfmt`, `clippy`, `xrune-fmt`, `cha`, or `wasm32` / `riscv32imc` standard-library targets).

| Matrix Group | `cargo xtask ci` Checks | Key Responsibilities & Prerequisites |
| --- | --- | --- |
| **`format`** | `schema-check`, `test-layout`, `format` | Verifies `mirui-schema` metadata sync, the seven static layout rules in [Automated test architecture](./test-architecture.md), `cargo fmt --check`, and `xrune-fmt --check` on `.rs` files containing `ui!` blocks |
| **`cha-policy`** | `cha-policy` | Validates `cha` health fixtures (which must trigger their expected errors) and repository API boundary policies |
| **`cha-analysis`** | `cha-analysis` | Runs static architecture analysis rules across workspace crates (`cargo xtask cha` runs both `cha-policy` and `cha-analysis`) |
| **`release`** | `build`, `size` | Optimized release library builds and binary footprint checks |
| **`host`** | `host-clippy`, `examples` | Zero-warning host Clippy lints and Gallery/example compilation |
| **`runtime-std`** | `tests-std` | Workspace library & binary unit tests, auto-discovered runtime integration tests, and doctests under `std` |
| **`contracts-std`** | `contracts-std` | Pinned `rustc` `trybuild` compile-fail `.stderr` diagnostics (`[package.metadata.ci].contract-tests`) and external-crate visibility contracts under `std` |
| **`runtime-linux-fb`** | `tests-linux-fb` | Workspace runtime tests and doctests under Linux framebuffer (`linux-fb`) features |
| **`contracts-linux-fb`** | `contracts-linux-fb` | Pinned `rustc` `trybuild` compile-fail and visibility contracts under `linux-fb` |
| **`targets`** | `wasm-check`, `riscv-check`, `linux-fb-check`, `tui-check` | Verifies `wasm32-unknown-unknown`, bare-metal `riscv32imc-unknown-none-elf` (`no_std + alloc`), Linux `fbdev`/`evdev`, and `tui`/`crossterm` terminal targets |

### Test discovery and renderer unit suites {#test-discovery-and-renderer-unit-suites}

Integration targets are discovered automatically from Cargo metadata (see [Automated test architecture and guidelines](./test-architecture.md) for the four-layer pyramid, placement rules, and shared fixtures):
- Packages list compile-fail / contract targets in `[package.metadata.ci].contract-tests`;
- Every other integration target enters the runtime test group automatically—adding a new integration test requires **zero** edits to CI configuration files;
- Renderer unit tests live under `tests/unit/render/` and retain access to private rendering types through their module declarations. Run them directly with:

```sh
cargo test --lib --features sdl-gpu,wgpu render::
```

The final `ci` summary job requires every matrix group to succeed. Any missing, skipped, cancelled, or failed group fails the summary gate.

---

## Formal verification and benchmarks {#formal-verification-and-benchmarks}

Alongside `cargo xtask ci`, `xtask` provides dedicated subcommands for formal verification (tool versions pinned in `.github/verify-versions.env`) and the cross-platform `mirui-bench` suite (see [Performance Tuning](./tuning/index.md#benchmark-overview)):

```sh
cargo xtask verify [all|verus|miri|kani]
cargo xtask bench <gen-assets|export-assets|import|patch-footprint|verify|quality-ab>
```

- **`verus`**: unbounded SMT proofs for `mirx` and `mirui` pure math kernels (`mirx/proofs/verus/lib.rs`, `proofs/verus/lib.rs`).
- **`miri`**: dynamic undefined-behavior checks across `mirx` and `mirui` ECS, layout, render, and core tests.
- **`kani`**: bounded model checking harnesses for `mirx` and `mirui` kernels (including `PixelTransport` / `TransportRing` state transitions and `RGB565` blending bounds).
- **`bench`**: generates benchmark assets, exports golden PNGs and snippets, imports hardware JSON runs, patches footprint metadata, verifies bit-exact FNV-64 framebuffer hashes, and runs Standard vs Embedded Crisp A/B comparisons.

---

## Documentation checks {#documentation-checks}

From `docs/`, install locked dependencies with `bun install --frozen-lockfile`, build the compiled Wasm playgrounds, and run the static build, bilingual anchor parity suite, and Live-Link protocol tests (`docs/.vitepress/theme/live/*.test.mjs`):

```sh
bun install --frozen-lockfile
bun run playground
bun run build
bun run test
cargo test -p mirui-first-app
```

The GitHub Pages workflow builds the interactive Gallery and the bilingual manual on separate runners. A release snapshot appears in the top-bar version selector after `mirui-first-app` builds against the published crate and Pages validates the archive hash and Wasm bundle.
