//! Full-capability extension parity acceptance suite (`design.md` §5A.6) and
//! end-to-end tests for described native `#[compose(export)]` calls.
//!
//! Exercises all 9 extension capabilities from `design.md` §5A.3 side-by-side
//! (native Rust vs dynamic `mircc` + `mirvm`):
//! 1. Custom widget with typed properties (scalar, struct, enum)
//! 2. Custom typed event with payload fields & options (emitted + handled)
//! 3. Custom component / enchant (with builder + `id(...)` target)
//! 4. Custom value type (struct & enum, constructors, methods, associated consts, operator trait)
//! 5. Custom host function (pure, world-reading with `CapabilityMask`, and `#[native(io)]` bit check)
//! 6. Custom resource (`res!(R)` read + `res!(mut R)` write)
//! 7. Custom deferred command (`commands` method staged until callback end)
//! 8. Native `#[model(export)]` (fields, methods, reactive observation)
//! 9. Native `#[compose(export)]` (plain args, `&str`, `String`, `Fixed`, `Color`, structs, enums,
//!    `Option`, reactive `prop!(T)` / `$`, `model!(HostModel)`, sibling order after reactive `if $`,
//!    exact widget tree & rendered pixel parity)
//!
//! Also verifies:
//! - Two extensions with identical local type/function/compose names in different namespaces
//!   compile, link, and run without collision;
//! - Description fingerprint mismatch rejects module load cleanly before execution;
//! - Actionable compile-time diagnostics for bad native compose calls and undescribed foreign
//!   compose imports.

mod support;

use std::rc::Rc;

use mircc::Compiler;
use mirui::api::{ApiCatalog, ApiDescription, Caps, NativeApi};
use mirui::app::App;
use mirui::ecs::World;
use mirui::types::Fixed;
use mirui::ui::IdMap;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::{CapabilityMask, VerifyLimits};
use mirvm::native::Trap;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, ModulePackage, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree, pixels, tap, text};

// ---------------------------------------------------------------------------
// Self-contained full-capability extension (`ext_full`)
// ---------------------------------------------------------------------------

mod ext_full {
    use core::ops::Add;

    use mirui::__macro_support::DeferredCommands;
    use mirui::ecs::{CommandCommitError, Component, DeferredOperation, Entity, World};
    use mirui::input::event::contract::{
        EntityBubble, EntityNotification, EntitySource, Event, EventOptions,
    };
    use mirui::prelude::*;
    use mirui::types::{Color, Fixed};
    use mirui::ui::property::{Property, PropertyChange};
    use mirui::ui::widgets::Text;

    // 4. Custom value types: struct (consts, ctors, methods, Add) & enum.
    #[mirui::native]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub struct Vec2 {
        pub x: i32,
        pub y: i32,
    }

    #[mirui::native]
    impl Vec2 {
        pub const ZERO: Vec2 = Vec2 { x: 0, y: 0 };
        pub const UNIT_X: Vec2 = Vec2 { x: 1, y: 0 };

        pub fn new(x: i32, y: i32) -> Self {
            Self { x, y }
        }

        pub fn manhattan(&self) -> i32 {
            self.x
                .saturating_abs()
                .saturating_add(self.y.saturating_abs())
        }

        pub fn scale(&mut self, k: i32) {
            self.x = self.x.saturating_mul(k);
            self.y = self.y.saturating_mul(k);
        }
    }

    #[mirui::native]
    impl Add for Vec2 {
        type Output = Vec2;
        fn add(self, rhs: Self) -> Self::Output {
            Vec2::new(self.x.saturating_add(rhs.x), self.y.saturating_add(rhs.y))
        }
    }

    #[mirui::native]
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
    pub enum GaugeMode {
        #[default]
        Normal,
        Boost,
        Critical(i32),
    }

    #[mirui::native]
    impl GaugeMode {
        pub fn bonus(self) -> i32 {
            match self {
                GaugeMode::Normal => 0,
                GaugeMode::Boost => 10,
                GaugeMode::Critical(extra) => 100 + extra,
            }
        }
    }

    // 1. Custom widget with typed properties (scalar, struct, enum).
    #[mirui::native(opaque, widget)]
    #[mirui::component]
    #[derive(Clone, Debug, PartialEq)]
    pub struct SensorWidget {
        #[property]
        pub reading: i32,
        #[property]
        pub offset: Vec2,
        #[property]
        pub mode: GaugeMode,
        #[property(AccentTint)]
        pub tint: Color,
    }

    impl Default for SensorWidget {
        fn default() -> Self {
            Self {
                reading: 0,
                offset: Vec2::ZERO,
                mode: GaugeMode::Normal,
                tint: Color::rgb(0, 0, 0),
            }
        }
    }

    pub struct AccentTint;

    impl Property for AccentTint {
        type Value = Color;

        fn apply(world: &mut World, entity: Entity, value: Color) -> PropertyChange {
            match world.get_mut::<SensorWidget>(entity) {
                Some(w) if w.tint != value => {
                    w.tint = value;
                    PropertyChange::Visual
                }
                _ => PropertyChange::Unchanged,
            }
        }
    }

    // 2. Custom typed event with payload fields (emitted + handled) and
    //    custom typed event with options (`AlertOptions` / `ApiEventOptions`).
    #[mirui::native(event)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct AlertEvent {
        pub code: i32,
        pub at: Vec2,
        pub mode: GaugeMode,
    }

    impl Event for AlertEvent {
        type Route = EntityNotification;
        type Source = EntitySource;
        type Options = ();
    }

    #[mirui::native(event(no_emit))]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ThresholdEvent {
        pub level: i32,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ThresholdOptions {
        pub min_code: i32,
    }

    impl EventOptions for ThresholdOptions {
        type Arguments = (i32,);
        type Error = ();
        const DEFAULT: Self = Self { min_code: 0 };

        fn from_arguments((min_code,): (i32,)) -> Result<Self, ()> {
            Ok(Self { min_code })
        }
    }

    impl mirui::api::ApiEventOptions for ThresholdOptions {
        const PARAMS: &'static [mirui::api::ParamDesc] = &[mirui::api::ParamDesc {
            name: "min_code",
            ty: mirui::api::TyRef::I32,
        }];
        const SLOTS: usize = 1;

        fn __configure<A: mirui::api::NativeAbi>(
            cx: &mut A::Cx<'_>,
            args: &[A::Slot],
        ) -> Result<Result<Self, ()>, A::Trap> {
            let min_code = <i32 as mirui::api::ApiValue>::read::<A>(cx, args, 1)?;
            Ok(Self::from_arguments((min_code,)))
        }
    }

    impl Event for ThresholdEvent {
        type Route = EntityBubble;
        type Source = EntitySource;
        type Options = ThresholdOptions;
    }

    // 3. Custom component / enchant (builder + `id(...)` target).
    #[mirui::native(enchant(builders, id_ref, before_props))]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct LinkBadge {
        target: Entity,
        weight: Fixed,
    }

    impl Component for LinkBadge {}

    #[mirui::native(builders)]
    impl LinkBadge {
        pub fn new(target: Entity) -> Self {
            Self {
                target,
                weight: Fixed::ONE,
            }
        }

        pub fn with_weight(self, weight: Fixed) -> Self {
            Self { weight, ..self }
        }

        pub fn target(&self) -> Entity {
            self.target
        }

        pub fn weight(&self) -> Fixed {
            self.weight
        }
    }

    // 6. Custom resource (`res!(Telemetry)` read + `res!(mut Telemetry)` write).
    #[mirui::native(resource(writable))]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Telemetry {
        pub ticks: i32,
        pub last_code: i32,
        pub staged_writes: i32,
        pub seen_during_callback: i32,
    }

    // 5. Custom host functions (pure, world-reading, and IO capability bit).
    #[mirui::native(path = "")]
    pub fn mix_score(a: Vec2, bonus: i32) -> i32 {
        a.manhattan().saturating_mul(2).saturating_add(bonus)
    }

    #[mirui::native(path = "")]
    pub fn read_telemetry_ticks(world: &World) -> i32 {
        world.resource::<Telemetry>().map_or(-1, |t| t.ticks)
    }

    #[mirui::native(path = "", io)]
    pub fn hardware_probe(channel: i32) -> i32 {
        channel.saturating_add(1000)
    }

    // 7. Custom deferred command (staged until callback end).
    pub trait TelemetryCommands {
        fn record_staged(&mut self, delta: i32);
    }

    struct RecordStaged(i32);

    impl DeferredOperation for RecordStaged {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            if let Some(t) = world.resource_mut::<Telemetry>() {
                t.staged_writes = t.staged_writes.saturating_add(self.0);
            }
            Ok(())
        }
    }

    #[mirui::native]
    impl TelemetryCommands for DeferredCommands<'_> {
        fn record_staged(&mut self, delta: i32) {
            self.enqueue(RecordStaged(delta));
        }
    }

    // 8. Native `#[model(export)]` (fields, methods, reactive observation).
    #[model(export)]
    #[derive(Clone)]
    pub struct HostMeter {
        #[observe]
        pub count: i32,
        pub step: i32,
    }

    #[model]
    impl HostMeter {
        pub fn new(count: i32, step: i32) -> Self {
            Self { count, step }
        }

        pub fn bump(&mut self, extra: i32) {
            self.count = self.count.saturating_add(self.step).saturating_add(extra);
        }

        pub fn scaled(&self, factor: i32) -> i32 {
            self.count.saturating_mul(factor)
        }
    }

    // 9. Native `#[compose(export)]` functions exercising:
    //    - `&str`, `String`, `Fixed`, `Color`, structs, enums, `Option`,
    //    - reactive `prop!(T)` parameters,
    //    - `model!(HostMeter)` parameter,
    //    - `Entity` return AND `()` return (0-widget reactive branch).
    #[compose(export)]
    pub fn status_banner(
        title: &str,
        count: prop!(i32),
        mode: prop!(GaugeMode),
        accent: Color,
        scale: Fixed,
        tag: Option<Vec2>,
        host: model!(HostMeter),
    ) -> Entity {
        let title = String::from(title);
        let extra = tag.map_or(0, |v| v.manhattan());
        let width_px = 160 + scale.to_int();
        ui! {
            Row (width: width_px, height: 22, bg_color: accent, gap: 4) {
                Text (title, height: 18)
                Text (capacity: 48, "c={} m={} h={} e={}", $ count.get(), $ mode.get().bonus(), $ host.count(), extra)
            }
        }
    }

    #[compose(export)]
    pub fn prop_label(caption: prop!(String), active: prop!(bool)) -> Entity {
        ui! {
            Row (height: 16) {
                if $ active.get() {
                    Row (height: 16, bg_color: Color::rgb(24, 96, 48)) {
                        Text (capacity: 32, "{}", $ caption.get())
                    }
                }
            }
        }
    }

    /// A unit-returning compose that spawns children dynamically via `match`
    /// rebuilds, starting with zero spawned widgets when `show` is `false`.
    #[compose(export)]
    pub fn maybe_note(tag: prop!(String), show: prop!(bool)) {
        ui! {
            match $ (show.get(), tag.get()) {
                (true, label) => {
                    Text (capacity: 32, "note:{}", label)
                }
                (false, _) => {}
            }
        }
    }

    mirui::native_manifest! {
        pub ExtFull;
        version = 1;
        types: [Vec2, GaugeMode, SensorWidget, AlertEvent, ThresholdEvent, LinkBadge, Telemetry];
        impls: [Vec2, Add_for_Vec2, GaugeMode];
        fns: [mix_score, read_telemetry_ticks, hardware_probe];
        resources: [Telemetry];
        commands: [TelemetryCommands_for_DeferredCommands];
        events: [AlertEvent, ThresholdEvent];
        widgets: [SensorWidget];
        components: [LinkBadge];
        models: [HostMeter];
        composes: [status_banner, prop_label, maybe_note];
    }
}

// ---------------------------------------------------------------------------
// Two extensions with identical local type/fn/compose names in distinct namespaces
// ---------------------------------------------------------------------------

mod ext_alpha {
    use mirui::prelude::*;
    use mirui::ui::widgets::Text;

    #[mirui::native(namespace = "ext_alpha")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Token {
        pub value: i32,
    }

    #[mirui::native(path = "")]
    pub fn compute(t: Token) -> i32 {
        t.value * 10 + 1
    }

    #[compose(export)]
    pub fn chip(label: &str, v: prop!(i32)) -> Entity {
        let label = String::from(label);
        ui! {
            Row (height: 16, bg_color: Color::rgb(40, 80, 140)) {
                Text (capacity: 32, "A:{}:{}", label, $ v.get())
            }
        }
    }

    mirui::native_manifest! {
        pub ExtAlpha;
        namespace = "ext_alpha";
        version = 1;
        types: [Token];
        fns: [compute];
        composes: [chip];
    }
}

mod ext_beta {
    use mirui::prelude::*;
    use mirui::ui::widgets::Text;

    #[mirui::native(namespace = "ext_beta")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Token {
        pub value: i32,
    }

    #[mirui::native(path = "")]
    pub fn compute(t: Token) -> i32 {
        t.value * 100 + 2
    }

    #[compose(export)]
    pub fn chip(label: &str, v: prop!(i32)) -> Entity {
        let label = String::from(label);
        ui! {
            Row (height: 16, bg_color: Color::rgb(140, 60, 40)) {
                Text (capacity: 32, "B:{}:{}", label, $ v.get())
            }
        }
    }

    mirui::native_manifest! {
        pub ExtBeta;
        namespace = "ext_beta";
        version = 1;
        types: [Token];
        fns: [compute];
        composes: [chip];
    }
}

// ---------------------------------------------------------------------------
// Shared native & dynamic fixture exercising all 9 capabilities
// ---------------------------------------------------------------------------

macro_rules! ext_fixture {
    ($name:ident { $($item:tt)* }) => {
        #[allow(dead_code, unused_imports, unused_variables, unused_mut, clippy::all)]
        #[mirui::module]
        mod $name {
            use super::ext_full as extension_full_contract;
            use super::ext_full::TelemetryCommands;
            use mirui::prelude::*;
            use mirui::ui::widgets::*;
            $($item)*
            pub const SOURCE: &str = stringify!($($item)*);
        }
    };
}

ext_fixture!(full_app {
    use extension_full_contract::{
        AlertEvent, GaugeMode, HostMeter, LinkBadge, SensorWidget, Telemetry, Vec2, mix_score,
        prop_label, status_banner,
    };

    #[model(export)]
    pub struct LocalState {
        #[observe]
        pub count: i32,
        #[observe]
        pub show_extra: bool,
        #[observe]
        pub alert_sum: i32,
        #[observe]
        pub last_score: i32,
        #[observe]
        pub last_ticks: i32,
    }

    #[model]
    impl LocalState {
        pub fn new() -> Self {
            Self {
                count: 2,
                show_extra: false,
                alert_sum: 0,
                last_score: 0,
                last_ticks: 0,
            }
        }

        pub fn step_state(&mut self, score: i32, ticks: i32) {
            self.count += 1;
            self.show_extra = !self.show_extra;
            self.last_score = score;
            self.last_ticks = ticks;
        }

        pub fn record_alert(&mut self, value: i32) {
            self.alert_sum += value;
        }
    }

    #[event]
    fn trigger(
        me: entity!(),
        local: model!(LocalState),
        host: model!(HostMeter),
        tel: res!(mut Telemetry),
        commands: commands!(),
    ) {
        let mut p = Vec2::new(local.count(), 3) + Vec2::UNIT_X;
        p.scale(2);
        let score = mix_score(p, GaugeMode::Boost.bonus());
        let ticks = tel.ticks;
        local.step_state(score, ticks);
        host.bump(1);

        // Staged deferred command must NOT be visible inside this callback yet.
        let before_staged = tel.staged_writes;
        commands.record_staged(5);
        tel.seen_during_callback = tel.staged_writes - before_staged;
        tel.ticks += 1;

        commands.emit(
            me,
            AlertEvent {
                code: local.count() * 10,
                at: p,
                mode: GaugeMode::Critical(local.count()),
            },
        );
    }

    #[event]
    fn on_alert(
        local: model!(LocalState),
        tel: res!(Telemetry),
        ev: event!(AlertEvent),
    ) {
        let _ticks = tel.ticks;
        local.record_alert(ev.code + ev.at.manhattan() + ev.mode.bonus() + _ticks);
    }

    #[system(export)]
    pub fn tick_telemetry(tel: res!(mut Telemetry)) {
        tel.ticks += 10;
    }

    #[compose(export)]
    pub fn panel(local: model!(LocalState), host: model!(HostMeter)) -> Entity {
        let accent = Color::rgb(32, 64, 128);
        let scale = Fixed::from_int(20);
        let initial_offset = Vec2::ZERO + Vec2::UNIT_X;
        ui! {
            Column (width: 240, height: 180, gap: 2) {
                Text (id: "summary", capacity: 64, "s={} t={} a={} h={}", $ local.last_score(), $ local.last_ticks(), $ local.alert_sum(), $ host.scaled(2))
                SensorWidget (
                    id: "sensor",
                    reading: $ local.count() * 5,
                    offset: $ Vec2::new(local.count(), initial_offset.x),
                    mode: $ if local.count() > 2 { GaugeMode::Boost } else { GaugeMode::Normal },
                    tint: $ if local.show_extra() { Color::rgb(200, 40, 40) } else { Color::rgb(40, 120, 200) },
                    width: 80,
                    height: 16,
                )
                if $ local.show_extra() {
                    Text (id: "dyn_mid", "mid", height: 14)
                }
                status_banner(
                    "Status",
                    $ local.count(),
                    $ if local.show_extra() { GaugeMode::Critical(4) } else { GaugeMode::Boost },
                    accent,
                    scale,
                    Some(Vec2::new(3, 4)),
                    host.clone(),
                )
                prop_label(
                    $ if local.show_extra() { String::from("ACTIVE") } else { String::from("IDLE") },
                    $ local.show_extra(),
                )
                Button (id: "go", "Go", width: 60, height: 20)
                    [ LinkBadge::new(id("sensor")).with_weight(Fixed::HALF) ]
                    on Tap(trigger::callback(local.clone(), host.clone()))
                    on AlertEvent::EVENT(on_alert::callback(local.clone()))
            }
        }
    }
});

fn register_ext_full(app: &mut Headless) {
    match app.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt.registry.register_native::<ext_full::ExtFull>().unwrap(),
        None => app.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext_full::ExtFull>()
                .unwrap(),
        ),
    }
}

#[test]
fn full_nine_capability_extension_matches_native_tree_state_and_pixels() {
    let compiler = Compiler::new().with_api(ext_full::ExtFull::description());
    let module = compile_with(&compiler, full_app::SOURCE)
        .unwrap_or_else(|e| panic!("compile full_app failed: {e}"));

    // Verify the typed pipeline lowered our native compose & prop hooks.
    let view = module.view().unwrap();
    assert!(view.find_function("panel#native_compose").is_some());
    assert!(view.find_function("panel#native_compose_prop").is_some());

    // Native side
    let mut native: Headless = App::headless(240, 180);
    native.with_default_widgets().with_default_systems();
    native.world.insert_resource(ext_full::Telemetry::default());
    let native_root = native.spawn_root().id();
    let native_local = native.add_model(full_app::LocalState::new()).finish();
    let native_host = native.add_model(ext_full::HostMeter::new(10, 3)).finish();
    native.compose(
        native_root,
        full_app::panel(native_local.clone(), native_host.clone()),
    );
    native.add_system(full_app::tick_telemetry::system());

    // VM side
    let mut vm: Headless = App::headless(240, 180);
    vm.with_default_widgets().with_default_systems();
    vm.world.insert_resource(ext_full::Telemetry::default());
    register_ext_full(&mut vm);
    let vm_root = vm.spawn_root().id();
    let vm_host = vm.add_model(ext_full::HostMeter::new(10, 3)).finish();
    let module_id = vm.load_module(&module).expect("load module").id();
    let host_val = vm
        .world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .put_native_value(module_id, vm_host.clone())
        .expect("put host model handle");
    VmRuntime::mount(&mut vm.world, vm_root, module_id, "panel", &[host_val]).expect("mount panel");
    let sys = vm
        .module_system((module_id, "tick_telemetry"))
        .expect("system");
    vm.add_system(sys);

    let snapshot_ext_state = |world: &World| {
        let ids = world.resource::<IdMap>().unwrap();
        let sensor_e = ids.get("sensor").unwrap();
        let go_e = ids.get("go").unwrap();
        let sensor = world
            .get::<ext_full::SensorWidget>(sensor_e)
            .unwrap()
            .clone();
        let badge = *world.get::<ext_full::LinkBadge>(go_e).unwrap();
        assert_eq!(badge.target(), sensor_e, "id(\"sensor\") target must match");
        let tel = *world.resource::<ext_full::Telemetry>().unwrap();
        (sensor, badge.weight(), tel)
    };

    // Initial mount & step
    native.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "initial widget tree"
    );
    assert_eq!(
        pixels(&mut native),
        pixels(&mut vm),
        "initial rendered pixels"
    );
    let (n_sensor, n_weight, n_tel) = snapshot_ext_state(&native.world);
    let (v_sensor, v_weight, v_tel) = snapshot_ext_state(&vm.world);
    assert_eq!(n_sensor, v_sensor, "initial custom widget props");
    assert_eq!(n_weight, v_weight, "initial enchant weight");
    assert_eq!(n_weight, Fixed::HALF);
    assert_eq!(n_tel, v_tel, "initial telemetry resource");
    assert_eq!(native_host.count(), vm_host.count());

    // Tap twice to toggle reactive `if $`, reactive `prop!(T)` (including 0-widget
    // `prop_label`), host model mutation, custom event emit+handle, and staged command.
    for (round, now_ms) in [(1, 10_000u32), (2, 20_000u32)] {
        tap(&mut native, "go", now_ms);
        tap(&mut vm, "go", now_ms);
        native.step();
        vm.step();

        let n_tree = dump_tree(&native.world, native_root);
        let v_tree = dump_tree(&vm.world, vm_root);
        assert_eq!(n_tree, v_tree, "round {round} widget tree");
        assert_eq!(
            pixels(&mut native),
            pixels(&mut vm),
            "round {round} rendered pixels"
        );

        let (ns, nw, nt) = snapshot_ext_state(&native.world);
        let (vs, vw, vt) = snapshot_ext_state(&vm.world);
        assert_eq!(ns, vs, "round {round} custom widget props");
        assert_eq!(nw, vw, "round {round} enchant");
        assert_eq!(nt, vt, "round {round} telemetry resource");
        assert_eq!(
            nt.seen_during_callback, 0,
            "deferred command must be staged until callback end"
        );
        assert_eq!(nt.staged_writes, round * 5);
        assert_eq!(native_host.count(), vm_host.count());
        assert_eq!(
            text(&native.world, "summary"),
            text(&vm.world, "summary"),
            "round {round} summary text"
        );
    }

    // Mutate the native host model from outside the VM and verify both native
    // and dynamic trees observe the change reactively.
    mirui::__macro_support::with_world_scope(&mut native.world, || native_host.bump(7));
    mirui::__macro_support::with_world_scope(&mut vm.world, || vm_host.bump(7));
    native.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "external host model mutation tree parity"
    );
    assert_eq!(
        pixels(&mut native),
        pixels(&mut vm),
        "external host model mutation pixel parity"
    );
}

// ---------------------------------------------------------------------------
// Capability bit checks for host functions (HOST_READ & Caps::IO)
// ---------------------------------------------------------------------------

#[test]
fn host_function_capability_bits_are_enforced() {
    let compiler = Compiler::new().with_api(ext_full::ExtFull::description());

    // Verify described event options are exposed in the API catalog.
    let threshold = mirui::api::SliceCatalog(&[ext_full::ExtFull::description()])
        .find_event("extension_full_contract", "ThresholdEvent")
        .expect("ThresholdEvent in catalog");
    assert_eq!(threshold.item.options.len(), 1);
    assert_eq!(threshold.item.options[0].name, "min_code");

    // 1. World-reading host fn requires `CapabilityMask::HOST_READ`.
    let world_read_src = r#"
        use extension_full_contract::read_telemetry_ticks;

        #[compose(export)]
        pub fn panel() -> Entity {
            let n = read_telemetry_ticks();
            ui! {
                Text (id: "out", capacity: 16, "{}", n)
            }
        }
    "#;
    let compiled = compiler
        .compile_str(world_read_src)
        .expect("compile world_read_src");
    let mirx = ModulePackage::new(compiled.mrvm_bytes.clone())
        .encode_mirx()
        .expect("encode mirx");
    let no_host_read = VerifyLimits {
        allowed_capabilities: CapabilityMask::UI_TREE.union(CapabilityMask::MODELS),
        ..VerifyLimits::default()
    };
    assert!(
        Module::from_mirx_with(Rc::from(mirx.as_slice()), &no_host_read).is_err(),
        "module calling &World host fn must be rejected when HOST_READ is disallowed"
    );
    // And when HOST_READ is allowed, it reads the Telemetry resource cleanly.
    let ok_mod = Module::from_mirx(Rc::from(mirx.as_slice())).expect("verify with HOST_READ");
    let mut ok_app: Headless = App::headless(80, 40);
    ok_app.with_default_widgets();
    ok_app.world.insert_resource(ext_full::Telemetry {
        ticks: 77,
        ..Default::default()
    });
    register_ext_full(&mut ok_app);
    let ok_root = ok_app.spawn_root().id();
    let ok_id = ok_app.load_module(&ok_mod).expect("load ok_mod").id();
    VmRuntime::mount(&mut ok_app.world, ok_root, ok_id, "panel", &[]).expect("mount ok_mod");
    ok_app.step();
    assert_eq!(text(&ok_app.world, "out").as_deref(), Some("77"));

    // 2. `#[native(io)]` host fn traps with `Trap::CapabilityDenied` when IO is not granted.
    let io_src = r#"
        use extension_full_contract::hardware_probe;

        #[compose(export)]
        pub fn panel() -> Entity {
            let n = hardware_probe(7);
            ui! {
                Text (id: "out", capacity: 16, "{}", n)
            }
        }
    "#;
    let io_mod = compile_with(&compiler, io_src).expect("compile io_src");
    let mut app: Headless = App::headless(80, 40);
    app.with_default_widgets();
    register_ext_full(&mut app);
    let root = app.spawn_root().id();
    let id = app.load_module(&io_mod).expect("load io_mod").id();
    let err = VmRuntime::mount(&mut app.world, root, id, "panel", &[])
        .expect_err("IO host fn must trap without Caps::IO");
    assert!(
        matches!(
            err,
            VmError::Trap(ref t)
                if t.code == TrapCode::Native(Trap::CapabilityDenied {
                    required: Caps::IO.0
                })
        ),
        "expected CapabilityDenied(Caps::IO), got {err:?}"
    );

    // 3. Two 0-widget `()` native composes sharing one parent do not collide
    //    on reactive `prop!(T)` updates.
    let zero_widget_src = r#"
        use extension_full_contract::maybe_note;

        #[model(export)]
        pub struct Flags {
            #[observe]
            pub a: bool,
            #[observe]
            pub b: bool,
        }

        #[model]
        impl Flags {
            pub fn new() -> Self { Self { a: false, b: false } }
            pub fn set_flags(&mut self, a: bool, b: bool) {
                self.a = a;
                self.b = b;
            }
        }

        #[compose(export)]
        pub fn panel(flags: model!(Flags)) -> Entity {
            ui! {
                Column (id: "holder") {
                    maybe_note($ if flags.a() { String::from("first") } else { String::from("off") }, $ flags.a())
                    maybe_note($ if flags.b() { String::from("second") } else { String::from("off") }, $ flags.b())
                }
            }
        }
    "#;
    let zw_mod = compile_with(&compiler, zero_widget_src).expect("compile zero_widget_src");
    let mut zw: Headless = App::headless(160, 80);
    zw.with_default_widgets();
    register_ext_full(&mut zw);
    let zw_root = zw.spawn_root().id();
    let zw_id = zw.load_module(&zw_mod).expect("load zw_mod").id();
    let zw_slot = zw.module_model_slot(zw_id, "Flags").unwrap();
    VmRuntime::mount(&mut zw.world, zw_root, zw_id, "panel", &[]).expect("mount zw_mod");
    zw.step();
    assert!(!dump_tree(&zw.world, zw_root).contains("note:"));

    zw.call_model_method(
        zw_id,
        zw_slot,
        "set_flags",
        &[Val::bool(false), Val::bool(true)],
    )
    .unwrap();
    zw.step();
    let t1 = dump_tree(&zw.world, zw_root);
    assert!(!t1.contains("note:first"), "first must stay hidden: {t1}");
    assert!(t1.contains("note:second"), "second must appear: {t1}");

    zw.call_model_method(
        zw_id,
        zw_slot,
        "set_flags",
        &[Val::bool(true), Val::bool(true)],
    )
    .unwrap();
    zw.step();
    let t2 = dump_tree(&zw.world, zw_root);
    assert!(t2.contains("note:first"), "first must appear: {t2}");
    assert!(t2.contains("note:second"), "second must remain: {t2}");
}

// ---------------------------------------------------------------------------
// Namespace isolation: two extensions with identical local names
// ---------------------------------------------------------------------------

#[mirui::module]
#[allow(dead_code, unused_imports, clippy::all)]
mod dual_ns_native {
    use super::ext_alpha::{Token as AlphaToken, chip as alpha_chip, compute as alpha_compute};
    use super::ext_beta::{Token as BetaToken, chip as beta_chip, compute as beta_compute};
    use mirui::prelude::*;
    use mirui::ui::widgets::*;

    #[compose]
    fn forward_chip(v: prop!(i32)) -> Entity {
        ui! {
            alpha_chip("fwd", $ v)
        }
    }

    #[compose(export)]
    pub fn panel(seed: prop!(i32)) -> Entity {
        let a = alpha_compute(AlphaToken { value: seed.get() });
        let b = beta_compute(BetaToken { value: seed.get() });
        ui! {
            Column (width: 160, height: 60) {
                alpha_chip("one", a)
                beta_chip("two", b)
                forward_chip($ seed)
            }
        }
    }
}

const DUAL_NS_SOURCE: &str = r#"
    use ext_alpha::{Token as AlphaToken, chip as alpha_chip, compute as alpha_compute};
    use ext_beta::{Token as BetaToken, chip as beta_chip, compute as beta_compute};

    #[compose]
    fn forward_chip(v: prop!(i32)) -> Entity {
        ui! {
            alpha_chip("fwd", $ v)
        }
    }

    #[compose(export)]
    pub fn panel(seed: prop!(i32)) -> Entity {
        let a = alpha_compute(AlphaToken { value: seed.get() });
        let b = beta_compute(BetaToken { value: seed.get() });
        ui! {
            Column (width: 160, height: 60) {
                alpha_chip("one", a)
                beta_chip("two", b)
                forward_chip($ seed)
            }
        }
    }
"#;

#[test]
fn two_extensions_with_identical_names_link_and_run_without_collision() {
    let compiler = Compiler::new()
        .with_api(ext_alpha::ExtAlpha::description())
        .with_api(ext_beta::ExtBeta::description());
    let module = compile_with(&compiler, DUAL_NS_SOURCE)
        .unwrap_or_else(|e| panic!("compile dual_ns failed: {e}"));

    let mut native: Headless = App::headless(160, 60);
    native.with_default_widgets();
    let native_root = native.spawn_root().id();
    native.compose(native_root, dual_ns_native::panel(4));
    native.step();

    let mut vm: Headless = App::headless(160, 60);
    vm.with_default_widgets();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_alpha::ExtAlpha>()
            .unwrap()
            .with_native_api::<ext_beta::ExtBeta>()
            .unwrap(),
    );
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).expect("load dual_ns").id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(4)]).expect("mount dual_ns");
    vm.step();

    let n_tree = dump_tree(&native.world, native_root);
    let v_tree = dump_tree(&vm.world, vm_root);
    assert_eq!(n_tree, v_tree);
    assert!(
        n_tree.contains("A:one:41"),
        "alpha result missing: {n_tree}"
    );
    assert!(
        n_tree.contains("B:two:402"),
        "beta result missing: {n_tree}"
    );
    assert!(
        n_tree.contains("A:fwd:4"),
        "forwarded prop missing: {n_tree}"
    );
    assert_eq!(pixels(&mut native), pixels(&mut vm));
}

// ---------------------------------------------------------------------------
// Description fingerprint mismatch rejects module load before execution
// ---------------------------------------------------------------------------

#[test]
fn description_fingerprint_mismatch_rejects_module_load_before_execution() {
    let compiler = Compiler::new().with_api(ext_alpha::ExtAlpha::description());
    let src = r#"
        use ext_alpha::{Token, chip, compute};

        #[compose(export)]
        pub fn panel() -> Entity {
            let v = compute(Token { value: 3 });
            ui! {
                Column {
                    chip("ok", v)
                }
            }
        }
    "#;
    let module = compile_with(&compiler, src).expect("compile ext_alpha consumer");

    // Register a mismatched description under the same namespace `"ext_alpha"`.
    static STALE_ALPHA: ApiDescription = ApiDescription {
        namespace: "ext_alpha",
        version: 2,
        ..ApiDescription::EMPTY
    }
    .sealed();
    assert_ne!(
        STALE_ALPHA.fingerprint,
        ext_alpha::ExtAlpha::description().fingerprint
    );

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets();
    let mut rt = VmRuntime::new();
    rt.registry
        .register_native_parts(&STALE_ALPHA, Vec::new())
        .expect("register stale alpha");
    vm.world.insert_resource(rt);

    let err = match vm.load_module(&module) {
        Ok(_) => panic!("fingerprint mismatch must reject load"),
        Err(err) => err,
    };
    assert!(
        matches!(err, VmError::NativeDependencyMismatch { .. }),
        "expected NativeDependencyMismatch, got {err:?}"
    );
}

// ---------------------------------------------------------------------------
// Compile-time diagnostics for native compose & undescribed foreign composes
// ---------------------------------------------------------------------------

#[test]
fn native_compose_diagnostics_and_undescribed_foreign_compose_are_actionable() {
    let compiler = Compiler::new()
        .with_api(ext_alpha::ExtAlpha::description())
        .with_api(ext_full::ExtFull::description());

    for (src, expected) in [
        // Wrong argument count
        (
            r#"
            use ext_alpha::chip;
            #[compose(export)]
            pub fn panel() -> Entity { ui! { Column { chip("only_one") } } }
            "#,
            "this function takes 2 arguments but 1 argument was supplied",
        ),
        // Wrong argument type
        (
            r#"
            use ext_alpha::chip;
            #[compose(export)]
            pub fn panel() -> Entity { ui! { Column { chip(123, 1) } } }
            "#,
            "expected `&str`",
        ),
        // `$` reactive argument passed to non-`prop!` parameter
        (
            r#"
            use ext_alpha::chip;
            #[compose(export)]
            pub fn panel(s: prop!(i32)) -> Entity { ui! { Column { chip($ "live", s.get()) } } }
            "#,
            "`$` passes a live value, and `label` is not a `prop!` parameter",
        ),
        // Children passed to native compose
        (
            r#"
            use ext_alpha::chip;
            #[compose(export)]
            pub fn panel() -> Entity { ui! { Column { chip("a", 1) { Text ("child") } } } }
            "#,
            "takes no children",
        ),
        // Calling native compose outside `ui!`
        (
            r#"
            use ext_alpha::chip;
            pub fn helper() { let _ = chip("a", 1); }
            #[compose(export)]
            pub fn panel() -> Entity { ui! { View () } }
            "#,
            "can only be called inside `ui!`",
        ),
        // Undescribed foreign compose import
        (
            r#"
            use other_dynamic_mod::card;
            #[compose(export)]
            pub fn panel() -> Entity { ui! { Column { card(1) } } }
            "#,
            "register the host or extension crate's `NativeApi` description",
        ),
    ] {
        let Err(err) = compiler.compile_str(src) else {
            panic!("expected compile error containing {expected:?} for:\n{src}");
        };
        let msg = err.to_string();
        assert!(msg.contains(expected), "expected {expected:?}, got:\n{msg}");
    }
}
