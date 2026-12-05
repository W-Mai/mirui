//! `style:` presets and `class:` lists of layout widgets in a typed
//! `#[compose]`: the preset applies before the widget is attached, the
//! class list after over the fields written so far, and a `class: $ ..`
//! binding replaces the list on each change, as the native expansion does.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirui::ui::style::{StylePreset, StyleSheet};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::style::StylePreset;

    const CARD: StylePreset = style!(width: 30, bg_color: Color::rgb(1, 2, 3));

    #[model]
    pub struct Meter {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Meter {
        pub fn new() -> Self {
            Self { n: 1 }
        }

        pub fn bump(&mut self) {
            self.n += 2;
        }
    }

    #[compose(export)]
    pub fn styled(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                View (style: CARD)
                View (style: CARD, height: 5, class: "hero")
                Row (class: "hero card", width: k)
                View (height: 4, class: $ if m.n() > 2 { "hero" } else { "card" })
                Stack (style: CARD, class: $ if m.n() > 4 { "card" } else { "hero card" })
            }
        }
    }
});

/// The `Style` of every widget under `root`, depth first.
fn styles(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(format!("{:?}", world.get::<Style>(entity)));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn sheet() -> StyleSheet {
    StyleSheet::new().class("hero", StylePreset::FILL).class(
        "card",
        mirui::style!(height: 12, bg_color: mirui::types::Color::rgb(4, 5, 6)),
    )
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("styled#class")
            .is_some(),
        "the typed pipeline owns `styled`"
    );
    module
}

#[test]
fn presets_and_classes_apply_like_native() {
    let module = typed_module();
    for k in [0, 9] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        native.world.insert_resource(sheet());
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::styled(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        vm.world.insert_resource(sheet());
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "styled", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        // n = 1, 3, 5: the bindings change their lists in turn.
        let mut seen = Vec::new();
        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
            }
            for _ in 0..2 {
                native.step();
                vm.step();
            }
            let at = format!("{k} round {round}");
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "{at}"
            );
            let expected = styles(&native.world, native_root);
            assert_eq!(expected, styles(&vm.world, vm_root), "{at}");
            seen.push(expected);
        }
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
    }
}
