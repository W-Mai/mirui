//! Layer 3: Same-source `Native vs mirvm` dynamic module parity benchmarks (`#![no_std] + alloc`).
//!
//! Compiles the exact same `.rs` module source both natively via `rustc` and as pre-verified
//! `.mrvm` bytecode (`include_bytes!`), runs both through identical deterministic frames on
//! [`BenchSurface`], and asserts bit-identical `FNV-1a 64-bit` framebuffer output
//! (`fbHash_native == fbHash_vm`).

use alloc::vec;

use mirvm::Module;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::val::Val;

use crate::cap_graphics::build_bench_app;
use crate::metrics::ThroughputMetric;
use crate::profile::find_spec;
use crate::runner::{RunConfig, VisualRunOutput, run_visual_passes};

#[path = "vm_modules/vector_paths_mod.rs"]
#[allow(dead_code, clippy::derivable_impls, clippy::all)]
mod native_vector_paths;

#[path = "vm_modules/orbit_cockpit_mod.rs"]
#[allow(dead_code, clippy::derivable_impls, clippy::all)]
mod native_orbit_cockpit;

/// Pre-compiled MRVM bytecode of `src/vm_modules/vector_paths_mod.rs` (~4.1 KiB).
pub const VECTOR_PATHS_MRVM: &[u8] = include_bytes!("../assets/vector_paths_mod.mrvm");
/// Pre-compiled MRVM bytecode of `src/vm_modules/orbit_cockpit_mod.rs` (~5.4 KiB).
pub const ORBIT_COCKPIT_MRVM: &[u8] = include_bytes!("../assets/orbit_cockpit_mod.mrvm");

/// `vm_parity_vector_paths`: same-source Native vs `mirvm` custom `#[view]` vector path matrix.
pub fn run_vm_parity_vector_paths(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("vm_parity_vector_paths").expect("spec");

    // @bench-snippet:start vm_parity_vector_paths
    // 1. Native path
    let (mut nat_app, nat_collector) = build_bench_app(config.profile);
    nat_app.with_widget(native_vector_paths::parity_tile_render::view());
    let nat_state = nat_app
        .add_model(native_vector_paths::VectorParityState::new())
        .finish();
    nat_app.add_system(native_vector_paths::sync_tiles::system(nat_state.clone()));
    let nat_root = nat_app.spawn_root().id();
    nat_app.compose(nat_root, native_vector_paths::panel(nat_state.clone()));

    let nat_drive = nat_state.clone();
    let nat_out = run_visual_passes(
        &mut nat_app,
        spec,
        config,
        &nat_collector,
        capture_snapshot,
        move |_app, frame| {
            nat_drive.advance(frame as i32);
        },
        |timing, _| {
            (
                ThroughputMetric::new("native_us", "µs", timing.avg_us()),
                vec![],
            )
        },
    );
    drop(nat_app);

    // 2. Dynamic `mirvm` bytecode path (identical source pre-compiled to `.mrvm`)
    let (mut vm_app, vm_collector) = build_bench_app(config.profile);
    let module = Module::from_mrvm(VECTOR_PATHS_MRVM).expect("verified vector parity MRVM");
    let handle = vm_app
        .load_module(&module)
        .expect("load vector parity module");
    let mod_id = handle.id();
    let slot = vm_app
        .module_model_slot(mod_id, "VectorParityState")
        .expect("vector parity model slot");
    let vm_sys = vm_app
        .module_system((mod_id, "sync_tiles", slot))
        .expect("vector parity sync_tiles system");
    vm_app.add_system(vm_sys);
    let vm_root = vm_app.spawn_root().id();
    vm_app.compose(vm_root, handle.mount("panel"));

    let mut vm_out = run_visual_passes(
        &mut vm_app,
        spec,
        config,
        &vm_collector,
        false,
        move |app, frame| {
            VmRuntime::call_named(
                &mut app.world,
                mod_id,
                "VectorParityState::advance",
                &[Val::i32(frame as i32)],
            )
            .expect("vm advance");
        },
        |vm_timing, _| {
            let ratio = vm_timing.avg_ns / nat_out.report.timing.avg_ns.max(1.0);
            (
                ThroughputMetric::new("vm_vs_native", "ratio", ratio),
                vec![
                    ThroughputMetric::new("native_avg_us", "µs", nat_out.report.timing.avg_us()),
                    ThroughputMetric::new("vm_avg_us", "µs", vm_timing.avg_us()),
                    ThroughputMetric::new("bytecode_bytes", "B", VECTOR_PATHS_MRVM.len() as f64),
                ],
            )
        },
    );
    // @bench-snippet:end

    assert_eq!(
        nat_out.report.fb_hash, vm_out.report.fb_hash,
        "vm_parity_vector_paths framebuffer hash mismatch: native={:016x} vm={:016x}",
        nat_out.report.fb_hash, vm_out.report.fb_hash
    );

    vm_out.snapshot = nat_out.snapshot;
    vm_out
}

/// `vm_parity_orbit_cockpit`: same-source Native vs `mirvm` Orbit Cockpit reactive console.
pub fn run_vm_parity_orbit_cockpit(config: RunConfig, capture_snapshot: bool) -> VisualRunOutput {
    let spec = find_spec("vm_parity_orbit_cockpit").expect("spec");

    // @bench-snippet:start vm_parity_orbit_cockpit
    // 1. Native path
    let (mut nat_app, nat_collector) = build_bench_app(config.profile);
    let nat_state = nat_app
        .add_model(native_orbit_cockpit::OrbitParityState::new())
        .finish();
    let nat_root = nat_app.spawn_root().id();
    nat_app.compose(nat_root, native_orbit_cockpit::panel(nat_state.clone()));

    let nat_drive = nat_state.clone();
    let nat_out = run_visual_passes(
        &mut nat_app,
        spec,
        config,
        &nat_collector,
        capture_snapshot,
        move |_app, frame| {
            nat_drive.advance(frame as i32);
        },
        |timing, _| {
            (
                ThroughputMetric::new("native_us", "µs", timing.avg_us()),
                vec![],
            )
        },
    );
    drop(nat_app);

    // 2. Dynamic `mirvm` bytecode path (identical source pre-compiled to `.mrvm`)
    let (mut vm_app, vm_collector) = build_bench_app(config.profile);
    let module = Module::from_mrvm(ORBIT_COCKPIT_MRVM).expect("verified orbit parity MRVM");
    let handle = vm_app
        .load_module(&module)
        .expect("load orbit parity module");
    let mod_id = handle.id();
    let vm_root = vm_app.spawn_root().id();
    vm_app.compose(vm_root, handle.mount("panel"));

    let mut vm_out = run_visual_passes(
        &mut vm_app,
        spec,
        config,
        &vm_collector,
        false,
        move |app, frame| {
            VmRuntime::call_named(
                &mut app.world,
                mod_id,
                "OrbitParityState::advance",
                &[Val::i32(frame as i32)],
            )
            .expect("vm advance");
        },
        |vm_timing, _| {
            let ratio = vm_timing.avg_ns / nat_out.report.timing.avg_ns.max(1.0);
            (
                ThroughputMetric::new("vm_vs_native", "ratio", ratio),
                vec![
                    ThroughputMetric::new("native_avg_us", "µs", nat_out.report.timing.avg_us()),
                    ThroughputMetric::new("vm_avg_us", "µs", vm_timing.avg_us()),
                    ThroughputMetric::new("bytecode_bytes", "B", ORBIT_COCKPIT_MRVM.len() as f64),
                ],
            )
        },
    );
    // @bench-snippet:end

    assert_eq!(
        nat_out.report.fb_hash, vm_out.report.fb_hash,
        "vm_parity_orbit_cockpit framebuffer hash mismatch: native={:016x} vm={:016x}",
        nat_out.report.fb_hash, vm_out.report.fb_hash
    );

    vm_out.snapshot = nat_out.snapshot;
    vm_out
}
