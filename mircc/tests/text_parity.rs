use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::input::event::dispatch_input;
use mirui::input::event::focus::FocusState;
use mirui::input::event::gesture::GestureEvent;
use mirui::input::event::input::{InputEvent, KEY_RETURN, TextCommitted};
use mirui::types::Fixed;
use mirui::ui::widgets::{Text, TextEditing};
use mirui::ui::{Children, ComputedRect, IdMap, WidgetRoot};
use mirvm::{MirvmAppExt, Module, VmRuntime};

#[allow(unused)]
#[path = "fixtures/text_parity.rs"]
mod native;

fn tree(world: &World, entity: Entity, depth: usize, out: &mut Vec<String>) {
    let text = world
        .get::<Text>(entity)
        .map(|text| text.resolve(world.resource()).to_string());
    let editing = world.get::<TextEditing>(entity).map(|editing| {
        let content = editing.read(str::to_string);
        (content, editing.capacity())
    });
    let rect = world.get::<ComputedRect>(entity).map(|rect| rect.0);
    out.push(format!("{depth} {rect:?} {text:?} {editing:?}"));
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            tree(world, child, depth + 1, out);
        }
    }
}

fn entity(world: &World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

#[test]
fn native_and_vm_share_documents_alike() {
    let source = include_str!("fixtures/text_parity.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut aot = App::headless(320, 480);
    aot.with_default_widgets().with_default_systems();
    let aot_root = aot.spawn_root().id();
    let notes = aot.add_model(native::Notes::new()).finish();
    aot.compose(aot_root, native::panel(notes));

    let mut vm = App::headless(320, 480);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();

    let compare = |aot: &mut App<_, _>, vm: &mut App<_, _>| {
        for _ in 0..2 {
            aot.step();
            vm.step();
        }
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        tree(&aot.world, aot_root, 0, &mut expected);
        tree(&vm.world, vm_root, 0, &mut actual);
        assert_eq!(expected, actual);
        expected.join("\n")
    };
    let initial = compare(&mut aot, &mut vm);
    assert!(initial.contains("(\"Draft\", 12)"), "{initial}");
    assert_eq!(initial.matches("(\"\", 32)").count(), 2, "{initial}");

    let tap = |app: &mut App<_, _>, target: &str| {
        let target = entity(&app.world, target);
        mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &GestureEvent::Tap {
                x: Fixed::ONE,
                y: Fixed::ONE,
                target,
            },
            1,
        )
        .unwrap();
    };
    // `append` grows the shared title until its capacity rejects an edit.
    for _ in 0..8 {
        tap(&mut aot, "append");
        tap(&mut vm, "append");
        compare(&mut aot, &mut vm);
    }
    let full = compare(&mut aot, &mut vm);
    assert!(full.contains("(\"Draft!!!!!!!\", 12)"), "{full}");

    tap(&mut aot, "probe");
    tap(&mut vm, "probe");
    let probed = compare(&mut aot, &mut vm);
    assert_eq!(probed.matches("(\"Probed\", 12)").count(), 2, "{probed}");

    // Typing reports `Changed { len }`; Return reports `Submitted`.
    let input = |app: &mut App<_, _>, event: InputEvent| {
        let target = entity(&app.world, "search");
        app.world.insert_resource(FocusState {
            focused: Some(target),
        });
        let root = app.world.resource::<WidgetRoot>().map(|root| root.0);
        dispatch_input(&mut app.world, root, &event, 2, 320, 480);
        mirui::__macro_support::flush_entity_events(&mut app.world).unwrap();
    };
    for app in [&mut aot, &mut vm] {
        input(app, InputEvent::TextCommitted(TextCommitted::new("Typed")));
    }
    let typed = compare(&mut aot, &mut vm);
    assert!(typed.contains("(\"Typed\", 32)"), "{typed}");
    for app in [&mut aot, &mut vm] {
        input(
            app,
            InputEvent::Key {
                physical: None,
                code: KEY_RETURN,
                pressed: true,
                modifiers: Some(Default::default()),
                repeat: Some(false),
            },
        );
    }
    let submitted = compare(&mut aot, &mut vm);
    assert_eq!(
        submitted.matches("(\"Typed\", 12)").count(),
        2,
        "{submitted}"
    );

    tap(&mut aot, "fill");
    tap(&mut vm, "fill");
    let filled = compare(&mut aot, &mut vm);
    assert!(filled.contains("\"Published\""), "{filled}");
}

#[test]
fn documents_survive_reload_and_restart_after_unload() {
    let source = include_str!("fixtures/text_parity.rs");
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();

    let mut app = App::headless(320, 480);
    app.with_default_widgets().with_default_systems();
    let root = app.spawn_root().id();
    let title = |app: &App<_, _>| {
        let editor = entity(&app.world, "title");
        app.world
            .get::<TextEditing>(editor)
            .unwrap()
            .read(str::to_string)
    };
    let mut id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    app.step();
    let target = entity(&app.world, "append");
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: Fixed::ONE,
            y: Fixed::ONE,
            target,
        },
        1,
    )
    .unwrap();
    app.step();
    assert_eq!(title(&app), "Draft!");

    for _ in 0..3 {
        app.reload_module(id, &module).unwrap();
        app.step();
        assert_eq!(title(&app), "Draft!");
    }
    for _ in 0..3 {
        assert!(app.unload_module(id));
        app.step();
        id = app.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
        app.step();
        assert_eq!(title(&app), "Draft");
    }
}
