//! `Button` widgets in a typed `#[compose]`: the `Button` and its label
//! are inserted as the native expansion inserts them (static text, a
//! reserved capacity, a paragraph, none until a `$` text first runs), its
//! explicit layout fields are marked, its static fields are written over
//! `Button::default()`, a `$` `normal_color` follows its binding and a `$`
//! label is formatted and applied on each change.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirui::ui::style::{StylePreset, StyleSheet};
use mirui::ui::widgets::{Button, Text};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::style::StylePreset;
    use mirui::ui::widgets::{ButtonSize, ParagraphStyle};

    const KEY: StylePreset<Button> = style!(pressed_color: Color::rgb(9, 8, 7), padding: 6);
    const SOFT: StylePreset<Button> = style!(normal_color: Color::rgb(1, 2, 3), height: 40);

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
    pub fn buttons(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                Button ("go")
                Button ("para", paragraph: ParagraphStyle::label())
                Button (paragraph: ParagraphStyle::label())
                Button (capacity: 12, "reserved")
                Button (capacity: 6)
                Button (text: $ m.n(), capacity: 8)
                Button (text: $ m.n() * k)
                Button (text: $ if m.n() > 2 { "big" } else { "small" }, paragraph: ParagraphStyle::label())
                Button (padding: 4, height: 30, "padded")
                Button ("keyed", style: KEY)
                Button ("keyed", style: KEY, class: "hero")
                Button (text: $ m.n(), style: $ if m.n() > 2 { KEY } else { SOFT })
                Button ("classy", class: "hero")
                Button (text: $ m.n() + k, class: $ if m.n() > 2 { "hero" } else { "card" })
                Button
                Button ("tinted", normal_color: Color::rgb(5, 6, 7), pressed_color: Color::rgb(1, 1, 1))
                Button ("lit", pressed_text_color: Color::rgb(2, 3, 4), size: ButtonSize::Compact)
                Button ("bare", size: ButtonSize::Custom, padding: 2)
                Button ("keyed", style: SOFT, pressed_color: Color::rgb(3, 3, 3), class: "card")
                Button (text: $ m.n(), normal_color: Color::rgb(8, 8, 8), style: $ if m.n() > 2 { SOFT } else { KEY })
                Button ("dyn", normal_color: $ if m.n() > 2 { Color::rgb(1, 1, 1) } else { Color::rgb(2, 2, 2) })
            }
        }
    }
});

/// The text, paragraph, capacity and style of every widget under `root`,
/// depth first.
fn texts(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        let button = world.get::<Button>(entity).map(|b| {
            format!(
                "{:?} {:?} {:?} {:?}",
                b.normal_color, b.pressed_color, b.pressed_text_color, b.size
            )
        });
        let text = world.get::<Text>(entity).map(|t| {
            (
                t.resolve(None).into_owned(),
                format!("{:?}", t.paragraph()),
                t.capacity(),
            )
        });
        out.push(format!(
            "{button:?} {text:?} {:?}",
            world.get::<Style>(entity)
        ));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn sheet() -> StyleSheet {
    StyleSheet::new()
        .class("hero", StylePreset::FILL)
        .class("card", mirui::style!(height: 12))
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("buttons#text")
            .is_some(),
        "the typed pipeline owns `buttons`"
    );
    module
}

#[test]
fn buttons_build_and_follow_like_native() {
    let module = typed_module();
    for k in [0, 7] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        native.world.insert_resource(sheet());
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::buttons(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        vm.world.insert_resource(sheet());
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "buttons", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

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
            let expected = texts(&native.world, native_root);
            assert_eq!(expected, texts(&vm.world, vm_root), "{at}");
            seen.push(expected);
        }
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
    }
}
