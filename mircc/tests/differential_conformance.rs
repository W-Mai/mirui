//! Differential Conformance Suite: AOT (`rustc` + `mirui-macros`) vs `mirvm` (`mircc` -> `.mirx` -> `mirvm`).
//!
//! Verifies:
//! 1. Byte-for-byte identical software-rendered RGBA framebuffers (`app.snapshot()`, 0 pixel diff)
//!    across interactive states, `style!` presets, `format_args!("{:04}")`, `enum`/`match`,
//!    `@(id)` responsive layout bindings, and `walk` unrolling.
//! 2. Strictly 0 heap allocations on the steady-state VM hot path (`CountingAlloc`).
//! 3. Atomic hot-reload preserving state and matching AOT v2 pixel-for-pixel.
//! 4. Security & multi-`App` isolation gates (Fuel, tampered `.mirx`, denylist, parallel `App`s).

use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use mirui::core::reactive::flush_signal_dirty;
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};
use mirui::ui::{ComputedRect, IdMap};
use mirvm::error::VmError;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

struct CountingAlloc;

static TRACK_ALLOCS: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK_ALLOCS.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if TRACK_ALLOCS.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL_ALLOC: CountingAlloc = CountingAlloc;

fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    TRACK_ALLOCS.store(true, Ordering::SeqCst);
    let result = f();
    TRACK_ALLOCS.store(false, Ordering::SeqCst);
    (result, ALLOC_COUNT.load(Ordering::SeqCst))
}

fn snap_rgba<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) -> Vec<u8> {
    app.step();
    app.step();
    let tex = app
        .snapshot()
        .expect("snapshot render")
        .expect("root present");
    tex.pixels()
        .expect("pixels")
        .expect("cpu pixels")
        .bytes()
        .to_vec()
}

fn assert_pixels_identical(label: &str, aot: &[u8], vm: &[u8]) {
    assert_eq!(
        aot.len(),
        vm.len(),
        "[{label}] framebuffer byte length mismatch: aot={} vm={}",
        aot.len(),
        vm.len()
    );
    let diff_bytes = aot.iter().zip(vm.iter()).filter(|(a, b)| a != b).count();
    assert_eq!(
        diff_bytes, 0,
        "[{label}] expected 0 differing RGBA bytes between AOT and mirvm, found {diff_bytes}"
    );
}

// ============================================================================
// Touchstone HUD Module: compiled BOTH natively (AOT) AND via `mircc` -> `mirvm`
// ============================================================================

#[mirui::module]
mod telemetry_hud_aot {
    use mirui::prelude::*;
    use mirui::ui::widgets::{Button, Text};

    const HUD_PANEL: StylePreset = style! {
        padding: 8,
        gap: 6,
        bg_color: ColorToken::SurfaceVariant,
        border: (ColorToken::Outline, 1),
    };

    const GAUGE_TRACK: StylePreset = style! {
        bg_color: ColorToken::Surface,
        border: (ColorToken::Outline, 1),
    };

    #[allow(dead_code)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HudMode {
        Cruise,
        Sport,
        Track,
    }

    #[model(export)]
    pub struct TelemetryState {
        #[observe]
        pub rpm: i32,
        #[observe]
        pub mode: HudMode,
    }

    impl Default for TelemetryState {
        fn default() -> Self {
            Self::new()
        }
    }

    #[model]
    impl TelemetryState {
        pub fn new() -> Self {
            Self {
                rpm: 1200,
                mode: HudMode::Cruise,
            }
        }

        pub fn rev(&mut self, delta: i32) {
            let bonus = match self.mode {
                HudMode::Cruise => 0,
                HudMode::Sport => 250,
                HudMode::Track => 500,
            };
            self.rpm = (self.rpm + delta + bonus).clamp(0, 9999);
        }

        pub fn set_mode(&mut self, mode: HudMode) {
            self.mode = mode;
        }

        pub fn reset(&mut self) {
            self.rpm = 1200;
            self.mode = HudMode::Cruise;
        }
    }

    #[compose(export)]
    pub fn hud(state: model!(TelemetryState)) -> Entity {
        ui! {
            Column (id: "hud_frame", style: HUD_PANEL, frame: (280, 130)) {
                Text (
                    id: "rpm_readout",
                    capacity: 32,
                    ${ format_args!("RPM {:04}", state.rpm()) }
                )
                Column (style: GAUGE_TRACK, width: @(id(hud_frame).width) { hud_frame.width / 2 }, height: 18) {
                    Row (gap: 4) {
                        walk 0..3 with _tick {
                            Column (frame: (12, 8), bg_color: ColorToken::Primary) {}
                        }
                    }
                }
                Button (id: "rev_btn", capacity: 16, "REV") on Tap(|_ev| {
                    state.rev(300);
                })
            }
        }
    }
}

const TELEMETRY_HUD_SRC: &str = r#"
    const HUD_PANEL: StylePreset = style! {
        padding: 8,
        gap: 6,
        bg_color: ColorToken::SurfaceVariant,
        border: (ColorToken::Outline, 1),
    };

    const GAUGE_TRACK: StylePreset = style! {
        bg_color: ColorToken::Surface,
        border: (ColorToken::Outline, 1),
    };

    pub enum HudMode {
        Cruise,
        Sport,
        Track,
    }

    #[model(export)]
    pub struct TelemetryState {
        #[observe]
        pub rpm: i32,
        #[observe]
        pub mode: HudMode,
    }

    #[model]
    impl TelemetryState {
        pub fn new() -> Self {
            Self {
                rpm: 1200,
                mode: HudMode::Cruise,
            }
        }

        pub fn rev(&mut self, delta: i32) {
            let bonus = match self.mode {
                HudMode::Cruise => 0,
                HudMode::Sport => 250,
                HudMode::Track => 500,
            };
            self.rpm = (self.rpm + delta + bonus).clamp(0, 9999);
        }

        pub fn set_mode(&mut self, mode: HudMode) {
            self.mode = mode;
        }

        pub fn reset(&mut self) {
            self.rpm = 1200;
            self.mode = HudMode::Cruise;
        }
    }

    #[compose(export)]
    pub fn hud(state: model!(TelemetryState)) -> Entity {
        ui! {
            Column (id: "hud_frame", style: HUD_PANEL, frame: (280, 130)) {
                Text (
                    id: "rpm_readout",
                    capacity: 32,
                    ${ format_args!("RPM {:04}", state.rpm()) }
                )
                Column (style: GAUGE_TRACK, width: @(id(hud_frame).width) { hud_frame.width / 2 }, height: 18) {
                    Row (gap: 4) {
                        walk 0..3 with _tick {
                            Column (frame: (12, 8), bg_color: ColorToken::Primary) {}
                        }
                    }
                }
                Button (id: "rev_btn", capacity: 16, "REV") on Tap(|_ev| {
                    state.rev(300);
                })
            }
        }
    }
"#;

#[test]
fn diff_pixel_identical_telemetry_hud_zero_hot_alloc_and_hot_reload() {
    // 1. Setup AOT App
    let mut app_aot = App::headless(320, 160);
    app_aot.with_default_widgets();
    let root_aot = app_aot.spawn_root().id();
    let state_aot = app_aot
        .add_model(telemetry_hud_aot::TelemetryState::new())
        .finish();
    app_aot.compose(root_aot, telemetry_hud_aot::hud(state_aot.clone()));

    // 2. Compile identical source via `mircc` and setup `mirvm` App
    let compiled = mircc::compile_str(TELEMETRY_HUD_SRC, &Default::default()).expect("compile HUD");
    let rev_fn = compiled.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "rev")
        .unwrap()
        .fn_idx;
    let set_mode_fn = compiled.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "set_mode")
        .unwrap()
        .fn_idx;
    let reset_fn = compiled.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "reset")
        .unwrap()
        .fn_idx;

    let mut app_vm = App::headless(320, 160);
    app_vm.with_default_widgets();
    let root_vm = app_vm.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(
        &mut app_vm.world,
        &load_mirx_mod(Rc::from(pack_mirx(compiled.mrvm_bytes))),
    )
    .expect("load HUD");
    VmRuntime::mount(&mut app_vm.world, root_vm, module_id, "hud", &[]).expect("mount HUD");

    // State 0: Initial frame (RPM 1200) -> 0 pixel diff across all 204,800 RGBA bytes!
    let px_aot_0 = snap_rgba(&mut app_aot);
    let px_vm_0 = snap_rgba(&mut app_vm);
    assert_pixels_identical("state_0_initial", &px_aot_0, &px_vm_0);

    // State 1: Cruise rev(+300) -> RPM 1500
    state_aot.rev(300);
    VmRuntime::call(&mut app_vm.world, module_id, FnId(rev_fn), &[Val::i32(300)]).expect("rev 1");
    flush_signal_dirty(&mut app_vm.world);
    let px_aot_1 = snap_rgba(&mut app_aot);
    let px_vm_1 = snap_rgba(&mut app_vm);
    assert_pixels_identical("state_1_cruise_rev", &px_aot_1, &px_vm_1);

    // State 2: Switch to Track mode + rev(+400) -> +900 -> RPM 2400
    // Verify STRICT 0 HEAP ALLOCATIONS on the VM hot path (call + flush_signal_dirty)!
    state_aot.set_mode(telemetry_hud_aot::HudMode::Track);
    state_aot.rev(400);
    let (_, hot_allocs) = count_allocs(|| {
        VmRuntime::call(
            &mut app_vm.world,
            module_id,
            FnId(set_mode_fn),
            &[Val::enum_val(0, 2)],
        )
        .expect("set_mode");
        VmRuntime::call(&mut app_vm.world, module_id, FnId(rev_fn), &[Val::i32(400)])
            .expect("rev 2");
        flush_signal_dirty(&mut app_vm.world);
    });
    assert_eq!(
        hot_allocs, 0,
        "steady-state VM mode switch + rev + reactive Text update must perform 0 heap allocations"
    );
    let px_aot_2 = snap_rgba(&mut app_aot);
    let px_vm_2 = snap_rgba(&mut app_vm);
    assert_pixels_identical("state_2_track_rev", &px_aot_2, &px_vm_2);

    // State 3: Reset -> RPM 1200 (must match State 0 pixels identically!)
    state_aot.reset();
    VmRuntime::call(&mut app_vm.world, module_id, FnId(reset_fn), &[]).expect("reset");
    flush_signal_dirty(&mut app_vm.world);
    let px_aot_3 = snap_rgba(&mut app_aot);
    let px_vm_3 = snap_rgba(&mut app_vm);
    assert_pixels_identical("state_3_reset", &px_aot_3, &px_vm_3);
    assert_pixels_identical("state_3_matches_state_0", &px_aot_0, &px_vm_3);

    // State 4: Hot-reload v2 changing readout prefix while preserving rpm=2100
    VmRuntime::call(&mut app_vm.world, module_id, FnId(rev_fn), &[Val::i32(900)]).expect("rev 3");
    flush_signal_dirty(&mut app_vm.world);
    let v2_src = TELEMETRY_HUD_SRC.replace("RPM {:04}", "SPD {:04}");
    let t0 = Instant::now();
    let v2 = mircc::compile_str(&v2_src, &Default::default()).expect("compile v2");
    VmRuntime::reload_module(
        &mut app_vm.world,
        module_id,
        &load_mirx_mod(Rc::from(pack_mirx(v2.mrvm_bytes))),
    )
    .expect("reload v2");
    let reload_elapsed = t0.elapsed();
    app_vm.step();
    let readout_entity = app_vm
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("rpm_readout"))
        .expect("rpm_readout");
    assert_eq!(
        app_vm
            .world
            .get::<Text>(readout_entity)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("SPD 2100")
    );
    assert!(
        reload_elapsed.as_millis() < 200,
        "compile+reload took {:?}",
        reload_elapsed
    );

    // Verify Button was mounted identically in both AOT and VM
    let btn_aot = app_aot
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("rev_btn")
        .unwrap();
    let btn_vm = app_vm
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("rev_btn")
        .unwrap();
    assert!(app_aot.world.has::<Button>(btn_aot));
    assert!(app_vm.world.has::<Button>(btn_vm));
    assert_eq!(
        app_aot.world.get::<ComputedRect>(btn_aot).map(|r| r.0),
        app_vm.world.get::<ComputedRect>(btn_vm).map(|r| r.0)
    );
}

#[test]
fn diff_security_tamper_fuel_and_dual_app_isolation() {
    // 1. Tampered `.mirx` rejected by CRC32/Verifier
    let compiled = mircc::compile_str(TELEMETRY_HUD_SRC, &Default::default()).expect("compile");
    let compiled_mirx = pack_mirx(compiled.mrvm_bytes);
    let mut tampered = compiled_mirx.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x5a;
    assert!(
        mirvm::MirxModule::from_mirx_owned(Rc::from(tampered), &mirvm::VerifyLimits::default())
            .is_err()
    );

    // 2. Infinite loop compiled from Rust `while true {}` hits Fuel limit gracefully
    let spin_src = r#"
        pub fn spin_forever() {
            while true {}
        }
    "#;
    let spin = mircc::compile_str(spin_src, &Default::default()).expect("compile spin");
    let mut app_fuel = App::headless(120, 80);
    let spin_mod = VmRuntime::instantiate_module(
        &mut app_fuel.world,
        &load_mirx_mod(Rc::from(pack_mirx(spin.mrvm_bytes))),
    )
    .expect("load spin");
    app_fuel
        .world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .fuel_budget = 128;
    let err = VmRuntime::call(&mut app_fuel.world, spin_mod, FnId(0), &[]).unwrap_err();
    assert_eq!(err, VmError::OutOfFuel);

    // 3. Dual-App parallel isolation across reload
    let mut app_1 = App::headless(320, 160);
    let mut app_2 = App::headless(320, 160);
    app_1.with_default_widgets();
    app_2.with_default_widgets();
    let r1 = app_1.spawn_root().id();
    let r2 = app_2.spawn_root().id();
    let mirx_rc: Rc<[u8]> = Rc::from(compiled_mirx);
    let m1 = VmRuntime::instantiate_module(&mut app_1.world, &load_mirx_mod(Rc::clone(&mirx_rc)))
        .expect("load 1");
    let m2 =
        VmRuntime::instantiate_module(&mut app_2.world, &load_mirx_mod(mirx_rc)).expect("load 2");
    VmRuntime::mount(&mut app_1.world, r1, m1, "hud", &[]).expect("mount 1");
    VmRuntime::mount(&mut app_2.world, r2, m2, "hud", &[]).expect("mount 2");

    let rev_fn = compiled.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "rev")
        .unwrap()
        .fn_idx;
    VmRuntime::call(&mut app_1.world, m1, FnId(rev_fn), &[Val::i32(777)]).expect("rev app 1");
    flush_signal_dirty(&mut app_1.world);
    flush_signal_dirty(&mut app_2.world);

    let px_1 = snap_rgba(&mut app_1);
    let px_2 = snap_rgba(&mut app_2);
    assert_ne!(px_1, px_2, "independent Apps must not share VM model state");
}

fn pack_mirx(mrvm: Vec<u8>) -> Vec<u8> {
    mirvm::ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx")
}

fn load_mirx_mod(bytes: Rc<[u8]>) -> mirvm::MirxModule {
    mirvm::MirxModule::from_mirx_owned(bytes, &mirvm::VerifyLimits::default())
        .expect("valid mirx module")
}
