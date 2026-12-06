//! Paragraph parts (`text_align`, `text_wrap`, `overflow`, `max_lines`,
//! `line_height`) in a typed `#[compose]`: each is written over the
//! widget's `paragraph:` value, or over its default paragraph when none is
//! given, in the native expansion's order, with or without a `capacity`.
//! `path:` lays the text along a path the compose put in the path store
//! with `cx.paths()`, as native code does.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::World;
use mirui::text::TextPath;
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

crate::dual_module!(paths {
    use mirui::render::path::{Path, PathCmd};
    use mirui::text::{PathDirection, TextPath};
    use mirui::types::{Fixed, Point};

    const WAVE: &[PathCmd] = &[
        PathCmd::MoveTo(Point { x: Fixed::from_int(0), y: Fixed::from_int(60) }),
        PathCmd::LineTo(Point { x: Fixed::from_int(90), y: Fixed::from_int(20) }),
        PathCmd::LineTo(Point { x: Fixed::from_int(180), y: Fixed::from_int(60) }),
    ];

    #[compose(export)]
    pub fn panel() -> Entity {
        let wave = cx.paths().insert_static(WAVE).unwrap();
        let edited = cx.paths().insert(Path::from_static(WAVE)).expect("a path store");
        ui! {
            Column (width: 200, height: 200) {
                Text (id: "plain", "along the wave", path: wave)
                Text (
                    id: "ranged",
                    "part of it",
                    path: TextPath::new(edited)
                        .with_range(Fixed::from_int(10)..Fixed::from_int(150))
                        .with_direction(PathDirection::Reverse),
                )
            }
        }
    }
});

fn text_paths(world: &World) -> Vec<String> {
    let ids = world.resource::<IdMap>().unwrap();
    ["plain", "ranged"]
        .iter()
        .map(|id| format!("{id}: {:?}", world.get::<TextPath>(ids.get(id).unwrap())))
        .collect()
}

#[test]
fn text_paths_follow_the_paths_a_compose_makes_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), paths::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    let mut native: Headless = App::headless(200, 200);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    native.compose(native_root, paths::panel());

    let mut vm: Headless = App::headless(200, 200);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    native.step();
    vm.step();
    let native_paths = text_paths(&native.world);
    assert!(
        native_paths.iter().all(|p| p.contains("Some")),
        "{native_paths:?}"
    );
    assert_eq!(native_paths, text_paths(&vm.world));
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
}

/// Of the compose scope `cx`, typed code has the path store only.
#[test]
fn other_uses_of_the_compose_scope_are_rejected() {
    let source = "#[compose(export)] fn panel() -> Entity {
            let parent = cx.parent();
            ui! { Text (\"here\") }
        }";
    let Err(error) = Compiler::new().with_new_pipeline().compile_str(source) else {
        panic!("accepted `cx.parent()`");
    };
    let error = error.to_string();
    assert!(error.contains("`cx.parent(..)`"), "{error}");
    assert!(error.contains("cx.paths().insert_static"), "{error}");
}
