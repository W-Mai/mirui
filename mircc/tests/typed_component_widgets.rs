//! Widgets that are components of their own (`ProgressBar`, `Slider`,
//! `Checkbox`, `Switch`, `Icon`, `TextInput`) in a typed `#[compose]`: the
//! component is inserted as the native expansion inserts it, its default
//! (`new()` for `TextInput`) with the static fields written over it and the
//! `with_<name>` setters of its style fields applied; a `TextInput` with a
//! `capacity:` or `preedit_capacity:` gets a `TextEditing` reserved for it.
//! Their events bind on the widget (`on ValueChanged` on a `ProgressBar`).

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::types::Fixed;
use mirui::ui::widgets::{Checkbox, Icon, ProgressBar, Slider, Switch, TextEditing, TextInput};
use mirui::ui::{ComputedRect, IdMap};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::widgets::progress_bar::ValueChanged;

    #[model(export)]
    pub struct Seen {
        #[observe]
        pub value: Fixed,
        #[observe]
        pub previous: Fixed,
    }

    #[model]
    impl Seen {
        pub fn new() -> Self {
            Self {
                value: Fixed::ZERO,
                previous: Fixed::ONE,
            }
        }

        pub fn record(&mut self, value: Fixed, previous: Fixed) {
            self.value = value;
            self.previous = previous;
        }
    }

    #[event]
    fn changed(seen: model!(Seen), input: event!(ValueChanged)) {
        seen.record(input.new, input.old);
    }

    #[compose(export)]
    pub fn panel(seen: model!(Seen)) -> Entity {
        ui! {
            Column (width: 100) {
                ProgressBar (id: "bar", width: 100, height: 8, value: Fixed::from_ratio(3, 4), fill_color: Color::rgb(1, 2, 3))
                    on ValueChanged(changed::callback(seen.clone()))
                Slider (id: "slider", width: 80, height: 8, max: Fixed::from_int(10), thumb_color: Color::rgb(4, 5, 6))
                Checkbox (id: "check", width: 8, height: 8, checked: true)
                Switch (id: "switch", width: 16, height: 8, on: true, off_color: Color::rgb(7, 8, 9))
                Icon (id: "icon", width: 8, height: 8, viewbox: Fixed::from_int(12), color: Color::rgb(9, 9, 9))
                TextInput (id: "input", height: 16, lines: 3, placeholder_color: Color::rgb(1, 1, 1), capacity: 8, preedit_capacity: 5)
                TextInput (id: "plain", height: 16)
            }
        }
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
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

fn entity(world: &World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

/// Every component the widgets insert, as text.
fn components(world: &World) -> Vec<String> {
    let bar = world.get::<ProgressBar>(entity(world, "bar")).unwrap();
    let slider = world.get::<Slider>(entity(world, "slider")).unwrap();
    let check = world.get::<Checkbox>(entity(world, "check")).unwrap();
    let switch = world.get::<Switch>(entity(world, "switch")).unwrap();
    let icon = world.get::<Icon>(entity(world, "icon")).unwrap();
    let input = world.get::<TextInput>(entity(world, "input")).unwrap();
    let editing = |id: &str| {
        world
            .get::<TextEditing>(entity(world, id))
            .map(|e| (e.capacity(), e.preedit_capacity()))
    };
    vec![
        format!("{:?} {:?} {:?}", bar.value, bar.track_color, bar.fill_color),
        format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            slider.value,
            slider.min,
            slider.max,
            slider.track_color,
            slider.fill_color,
            slider.thumb_color
        ),
        format!(
            "{:?} {:?} {:?}",
            check.checked, check.checked_color, check.unchecked_color
        ),
        format!(
            "{:?} {:?} {:?} {:?}",
            switch.on, switch.on_color, switch.off_color, switch.thumb_color
        ),
        format!(
            "{:?} {:?} {:?} {:?}",
            icon.color, icon.size, icon.viewbox, icon.scale
        ),
        format!(
            "{:?} {:?} {:?} {:?}",
            input.lines, input.placeholder_color, input.cursor_color, input.focus_border_color
        ),
        format!("{:?} {:?}", editing("input"), editing("plain")),
        format!(
            "{}",
            world.get::<TextInput>(entity(world, "plain")).is_some()
        ),
    ]
}

fn apps() -> (Headless, Entity, Headless, Entity, mirvm::ModelSlotId) {
    let module = typed_module();
    let mut native: Headless = App::headless(100, 80);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let seen = native.add_model(module::Seen::new()).finish();
    native.compose(native_root, module::panel(seen));

    let mut vm: Headless = App::headless(100, 80);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Seen").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    native.step();
    vm.step();
    (native, native_root, vm, vm_root, slot)
}

#[test]
fn component_widgets_build_like_native() {
    let (native, native_root, vm, vm_root, _) = apps();
    assert_eq!(components(&native.world), components(&vm.world));
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
    let bar = native
        .world
        .get::<ProgressBar>(entity(&native.world, "bar"))
        .unwrap();
    assert_eq!(bar.value, Fixed::from_ratio(3, 4), "the field is written");
}

#[test]
fn widget_events_bind_on_the_widget_like_native() {
    let (mut native, _, mut vm, _, slot) = apps();
    let tap = |app: &mut Headless| {
        let bar = entity(&app.world, "bar");
        let rect = app.world.get::<ComputedRect>(bar).unwrap().0;
        mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &GestureEvent::Tap {
                x: rect.x + rect.w / Fixed::from_int(4),
                y: rect.y,
                target: bar,
            },
            1,
        )
        .unwrap();
        app.step();
    };
    tap(&mut native);
    tap(&mut vm);
    let bar = native
        .world
        .get::<ProgressBar>(entity(&native.world, "bar"))
        .unwrap()
        .value;
    assert_eq!(bar, Fixed::from_ratio(1, 4));
    assert_eq!(
        vm.read_model_field(slot, "value").unwrap(),
        Val::fixed(Fixed::from_ratio(1, 4))
    );
    assert_eq!(
        vm.read_model_field(slot, "previous").unwrap(),
        Val::fixed(Fixed::from_ratio(3, 4))
    );
    assert_eq!(components(&native.world), components(&vm.world));
}

/// A handler that is not an `#[event]` fn, and an event that is not one,
/// are errors on either pipeline rather than a binding silently dropped.
#[test]
fn handlers_and_events_that_are_not_ones_are_rejected() {
    for (source, expected) in [
        (
            "#[component] pub struct Mark; \
             #[compose(export)] fn panel() -> Entity { ui! { View () on Tap(Mark::callback()) } }",
            [
                "undefined symbol `Mark`",
                "`Mark` is not an `#[event]` fn of this module",
            ],
        ),
        (
            "#[compose(export)] fn panel() -> Entity { ui! { View () on Color::EVENT(panel::callback()) } }",
            ["unknown event `EVENT`", "no event `Color::EVENT`"],
        ),
    ] {
        for compiler in [Compiler::new(), Compiler::new().with_new_pipeline()] {
            let Err(error) = compiler.compile_str(source) else {
                panic!("accepted {source}");
            };
            let error = error.to_string();
            assert!(
                expected.iter().any(|e| error.contains(e)),
                "{source}: {error}"
            );
        }
    }
}
