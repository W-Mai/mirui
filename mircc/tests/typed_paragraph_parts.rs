//! Paragraph parts (`text_align`, `text_wrap`, `overflow`, `max_lines`,
//! `line_height`) in a typed `#[compose]`: each is written over the
//! widget's `paragraph:` value, or over its default paragraph when none is
//! given, in the native expansion's order, with or without a `capacity`.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::World;
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::{MirvmAppExt, Module, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column (width: 200) {
                Text (id: "plain", "hello", max_lines: 2, line_height: 14)
                Text (id: "given", "hi", paragraph: ParagraphStyle::label(), text_align: TextAlign::Center)
                Text (id: "bounded", capacity: 12, "count", overflow: TextOverflow::Ellipsis, max_lines: 1)
                Button (id: "button", "go", max_lines: 3)
                Button (id: "wrap", "stop", text_wrap: TextWrap::NoWrap)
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

fn paragraphs(world: &World) -> Vec<String> {
    let ids = world.resource::<IdMap>().unwrap();
    ["plain", "given", "bounded", "button", "wrap"]
        .iter()
        .map(|id| {
            let widget = ids.get(id).unwrap();
            let text = world
                .get::<Text>(widget)
                .or_else(|| {
                    // A `Button` keeps its label in a child.
                    let children = world.get::<mirui::ui::Children>(widget)?;
                    children.0.iter().find_map(|c| world.get::<Text>(*c))
                })
                .unwrap_or_else(|| panic!("`{id}` has a `Text`"));
            format!("{id}: {:?}", text.paragraph())
        })
        .collect()
}

#[test]
fn paragraph_parts_write_over_the_paragraph_like_native() {
    let module = typed_module();
    let mut native: Headless = App::headless(200, 200);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    native.compose(native_root, module::panel());

    let mut vm: Headless = App::headless(200, 200);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    native.step();
    vm.step();
    assert_eq!(paragraphs(&native.world), paragraphs(&vm.world));
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
}

/// `path:` needs a `TextPath` over a `PathId`, which a dynamic module has
/// no described way to make yet: an error at the attribute.
#[test]
fn text_paths_are_rejected_until_a_module_can_make_one() {
    let source = "#[compose(export)] fn panel() -> Entity {
            ui! { Text (\"along\", path: 1) }
        }";
    let Err(error) = Compiler::new().with_new_pipeline().compile_str(source) else {
        panic!("accepted `path:`");
    };
    let error = error.to_string();
    assert!(error.contains("`path`"), "{error}");
}
