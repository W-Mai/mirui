//! `$` bindings of a described widget's fields in a typed `#[compose]`, in
//! the three forms native `ui!` writes them: through the field's
//! `#[property]` (a change-detected field write), through its
//! `#[property(P)]` (an effect applying `P`), and into a `Prop<V>` field
//! the widget reads. A static field value is written once, and a field
//! named like a widget style field (`normal_color`, `line_height`) is the
//! widget's own field, as in native code.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{MonoClock, World};
use mirui::types::Fixed;
use mirui::ui::{IdMap, Style};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;

/// A widget a native extension describes.
mod ext_bound {
    use mirui::ecs::{Entity, World};
    use mirui::types::Fixed;
    use mirui::ui::Prop;
    use mirui::ui::property::{Property, PropertyChange};

    #[mirui::native(namespace = "ext_bound", opaque, widget)]
    #[mirui::component]
    #[derive(Clone)]
    pub struct Meter {
        #[property]
        pub level: i32,
        #[property]
        pub fill: Fixed,
        #[property]
        pub tag: String,
        #[property(Tint)]
        pub tint: i32,
        pub label: Prop<i32>,
        pub plain: i32,
        pub normal_color: i32,
        pub line_height: i32,
        pub count: u32,
    }

    impl Default for Meter {
        fn default() -> Self {
            Self {
                level: 0,
                fill: Fixed::ZERO,
                tag: String::new(),
                tint: 0,
                label: Prop::from(0),
                plain: 0,
                normal_color: 0,
                line_height: 0,
                count: 0,
            }
        }
    }

    /// Writes ten times its value, so a test sees that it ran.
    pub struct Tint;

    impl Property for Tint {
        type Value = i32;

        fn apply(world: &mut World, entity: Entity, value: i32) -> PropertyChange {
            match world.get_mut::<Meter>(entity) {
                Some(meter) if meter.tint != value * 10 => {
                    meter.tint = value * 10;
                    PropertyChange::Visual
                }
                _ => PropertyChange::Unchanged,
            }
        }
    }

    mirui::native_manifest! {
        pub ExtBound;
        namespace = "ext_bound";
        version = 1;
        types: [Meter];
        widgets: [Meter];
    }
}

/// Native and typed builds of the same source, which names the widget
/// through `ext_bound` as any module of the app would.
macro_rules! fixture {
    ($($item:tt)*) => {
        #[allow(dead_code, unused_imports, clippy::all)]
        #[mirui::module]
        mod module {
            use super::*;
            use mirui::prelude::*;
            use mirui::ui::widgets::*;
            $($item)*
            pub const SOURCE: &str = stringify!($($item)*);
        }
    };
}

fixture! {
    use ext_bound::Meter;
    use mirui::anim::ease;

    #[model(export)]
    pub struct Gauge {
        #[observe]
        pub level: i32,
    }

    #[model]
    impl Gauge {
        pub fn new() -> Self {
            Self { level: 3 }
        }

        pub fn raise(&mut self, level: i32) {
            self.level = level;
        }
    }

    #[compose(export)]
    pub fn panel(gauge: model!(Gauge)) -> Entity {
        ui! {
            Column {
                Meter (
                    id: "meter",
                    level: $ gauge.level(),
                    tint: $ gauge.level() + 1,
                    label: $ gauge.level() * 2,
                    plain: 5,
                    normal_color: 7,
                    line_height: 9,
                    width: 40,
                    height: 10,
                )
            }
        }
    }

    #[compose(export)]
    pub fn animated_panel(gauge: model!(Gauge)) -> Entity {
        ui! {
            Column {
                Meter (
                    id: "anim_meter",
                    level: $ gauge.level(),
                    fill: $ Fixed::from_int(gauge.level() * 10),
                    tag: $ if gauge.level() > 5 { String::from("hi") } else { String::from("lo") },
                    width: $ 40 + gauge.level() * 4,
                    height: 10,
                    animate: (
                        level = Transition::tween(120, &ease::LINEAR),
                        fill = SNAPPY,
                        width = SMOOTH,
                    ),
                )
            }
        }
    }
}

fn typed_module() -> Module {
    use mirui::api::NativeApi;
    let compiler = Compiler::new()
        .with_new_pipeline()
        .with_api(ext_bound::ExtBound::description());
    let module = support::conformance::compile_with(&compiler, module::SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

fn meter(world: &World) -> (i32, i32, i32, i32, i32, i32) {
    let entity = world.resource::<IdMap>().unwrap().get("meter").unwrap();
    let m = world.get::<ext_bound::Meter>(entity).unwrap();
    (
        m.level,
        m.tint,
        m.label.get(),
        m.plain,
        m.normal_color,
        m.line_height,
    )
}

#[test]
fn bound_fields_follow_their_values_like_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(120, 60);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let gauge = native.add_model(module::Gauge::new()).finish();
    native.compose(native_root, module::panel(gauge.clone()));

    let mut vm: Headless = App::headless(120, 60);
    vm.with_default_widgets().with_default_systems();
    match vm.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt
            .registry
            .register_native::<ext_bound::ExtBound>()
            .unwrap(),
        None => vm.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext_bound::ExtBound>()
                .unwrap(),
        ),
    }
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Gauge").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    native.step();
    vm.step();
    assert_eq!(meter(&native.world), (3, 40, 6, 5, 7, 9));
    assert_eq!(meter(&native.world), meter(&vm.world));

    for level in [7, 7, 1, 4] {
        mirui::__macro_support::with_world_scope(&mut native.world, || gauge.raise(level));
        vm.call_model_method(id, slot, "raise", &[Val::i32(level)])
            .unwrap();
        native.step();
        vm.step();
        assert_eq!(meter(&native.world), meter(&vm.world), "level {level}");
        assert_eq!(
            support::conformance::dump_tree(&native.world, native_root),
            support::conformance::dump_tree(&vm.world, vm_root),
            "level {level}"
        );
    }
}

#[test]
fn animated_component_fields_match_native() {
    let module = typed_module();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("animated_panel#spawn")
            .is_some(),
        "the typed pipeline owns `animated_panel`"
    );

    let mut native: Headless = App::headless(160, 60);
    native.with_default_widgets().with_default_systems();
    native.world.insert_resource(MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let gauge = native.add_model(module::Gauge::new()).finish();
    native.compose(native_root, module::animated_panel(gauge.clone()));

    let mut vm: Headless = App::headless(160, 60);
    vm.with_default_widgets().with_default_systems();
    vm.world.insert_resource(MonoClock::manual(0));
    match vm.world.resource_mut::<VmRuntime>() {
        Some(rt) => rt
            .registry
            .register_native::<ext_bound::ExtBound>()
            .unwrap(),
        None => vm.world.insert_resource(
            VmRuntime::new()
                .with_native_api::<ext_bound::ExtBound>()
                .unwrap(),
        ),
    }
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Gauge").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "animated_panel", &[]).unwrap();

    let snapshot = |world: &World| {
        let entity = world
            .resource::<IdMap>()
            .unwrap()
            .get("anim_meter")
            .unwrap();
        let m = world.get::<ext_bound::Meter>(entity).unwrap();
        let width = world.get::<Style>(entity).unwrap().layout.width;
        (m.level, m.fill, m.tag.clone(), width)
    };

    native.step();
    vm.step();
    // Initial mount snaps immediately rather than animating from Default.
    let initial = snapshot(&native.world);
    assert_eq!(initial.0, 3);
    assert_eq!(initial.1, Fixed::from_int(30));
    assert_eq!(initial.2, "lo");
    assert_eq!(initial, snapshot(&vm.world), "initial mount");

    // Raise to 15 and step through the linear + spring transitions.
    mirui::__macro_support::with_world_scope(&mut native.world, || gauge.raise(15));
    vm.call_model_method(id, slot, "raise", &[Val::i32(15)])
        .unwrap();

    let mut saw_mid_level = false;
    let mut saw_mid_fill = false;
    for step in 0..8 {
        for app in [&mut native, &mut vm] {
            app.world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(30);
            app.step();
        }
        let n = snapshot(&native.world);
        let v = snapshot(&vm.world);
        assert_eq!(n, v, "raise(15) step {step}");
        if n.0 > 3 && n.0 < 15 {
            saw_mid_level = true;
        }
        if n.1 > Fixed::from_int(30) && n.1 < Fixed::from_int(150) {
            saw_mid_fill = true;
        }
        // Retarget mid-flight on step 2.
        if step == 2 {
            mirui::__macro_support::with_world_scope(&mut native.world, || gauge.raise(6));
            vm.call_model_method(id, slot, "raise", &[Val::i32(6)])
                .unwrap();
        }
    }
    assert!(saw_mid_level, "expected interpolated `level` frame");
    assert!(saw_mid_fill, "expected interpolated `fill` frame");

    // Advance until both transitions settle at target 6.
    for _ in 0..20 {
        for app in [&mut native, &mut vm] {
            app.world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(40);
            app.step();
        }
    }
    let settled = snapshot(&native.world);
    assert_eq!(settled.0, 6);
    assert_eq!(settled.1, Fixed::from_int(60));
    assert_eq!(settled.2, "hi");
    assert_eq!(settled, snapshot(&vm.world), "settled");
}

/// A described widget has the fields its component declares, written as
/// native code writes them (`field = value.into()`): `rotate` is no field
/// of `Meter`, an integer literal does not convert into a `u32`, and
/// `animate:` on a static component field is rejected as in native `ui!`.
#[test]
fn field_writes_native_code_rejects_are_rejected() {
    use mirui::api::NativeApi;
    let compiler = Compiler::new()
        .with_new_pipeline()
        .with_api(ext_bound::ExtBound::description());
    for (attr, expected) in [
        ("rotate: 3", "`rotate`"),
        ("count: 3", "u32"),
        (
            "level: 5, animate: (level = SNAPPY)",
            "requires a reactive field binding",
        ),
    ] {
        let source = format!(
            "use ext_bound::Meter;
            #[compose(export)] pub fn panel() -> Entity {{ ui! {{ Meter ({attr}) }} }}"
        );
        let Err(error) = support::conformance::compile_with(&compiler, &source) else {
            panic!("accepted `{attr}` on `Meter`");
        };
        assert!(error.to_string().contains(expected), "{attr}: {error}");
    }
}
