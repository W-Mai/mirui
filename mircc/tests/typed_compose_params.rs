//! Parameters of a typed `#[compose]` beyond `bool`, `i32`, `u32` and
//! `Fixed`: other integers, `char`, `Entity`, `Color`, a module enum and
//! struct, and `prop!` of them, forwarded as compose arguments and read
//! like native.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::types::Color;
use mirvm::Val;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[compose(export)]
    pub fn panel(
        small: u8,
        wide: u16,
        count: usize,
        letter: char,
        target: Entity,
        tint: Color,
        level: prop!(i16),
    ) -> Entity {
        let same = target == target;
        ui! {
            Column {
                View (id: "sized", width: small as i32 + wide as i32, height: count as i32 + 1)
                View (id: "tinted", width: 3, height: $ level.get() as i32 + 2, bg_color: tint)
                Text (id: "label", capacity: 32, "{}{} {}", letter, count, same)
            }
        }
    }
});

#[test]
fn wider_parameter_types_read_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    let tint = Color::rgb(10, 20, 30);

    let mut native: Headless = App::headless(120, 60);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    native.compose(
        native_root,
        module::panel(
            7,
            300,
            4,
            'k',
            native_root,
            tint,
            mirui::ui::Prop::new(|| 5),
        ),
    );

    let mut vm: Headless = App::headless(120, 60);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(
        &mut vm.world,
        vm_root,
        id,
        "panel",
        &[
            Val::u32(7),
            Val::u32(300),
            Val::u32(4),
            Val::u32('k' as u32),
            Val::from_entity(vm_root),
            Val::color(tint),
            Val::i32(5),
        ],
    )
    .unwrap();
    native.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
}

/// Module enums and structs, `String` and `&str` parameters compile into
/// the typed compose; their values cross as the compose arguments the
/// caller gives.
#[test]
fn module_and_string_parameters_compile_typed() {
    let source = r#"
        #[derive(Clone, Copy, PartialEq)]
        pub enum Mode { Calm, Busy }

        #[derive(Clone, Copy)]
        pub struct Metrics { pub w: i32, pub h: i32 }

        #[compose(export)]
        pub fn panel(mode: Mode, size: Metrics, title: String, note: &'static str) -> Entity {
            ui! {
                Column {
                    View (width: size.w, height: if mode == Mode::Busy { size.h } else { 1 })
                    Text (capacity: 32, "{} {}", title, note)
                }
            }
        }
    "#;
    let module = compile_with(&Compiler::new().with_new_pipeline(), source).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some()
    );
}
