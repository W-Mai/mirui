//! Models compiled by the typed pipeline: fields only typed code reads keep
//! their values across a hot reload while their declared types stay the same,
//! and a rejected update publishes nothing.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::format::{Inst, Op};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, tap, text};

const SOURCE: &str = r#"
        #[model(export)]
        pub struct Bag {
            #[observe]
            pub total: i32,
            pub items: Vec<i32>,
            pub big: i64,
            pub pair: (u8, i16),
        }

        #[model]
        impl Bag {
            pub fn new() -> Self {
                Self { total: 0, items: Vec::new(), big: 0, pair: (0, 0) }
            }

            pub fn add(&mut self) {
                self.items.push(1);
                self.big += 1 << 33;
                self.pair.1 -= 1;
                self.total = self.items.len() as i32 * 100
                    + (self.big >> 33) as i32 * 10
                    - self.pair.1 as i32;
            }

            pub fn reject(&mut self) -> Result<(), u8> {
                self.total = -1;
                Err(1)
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(Bag)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 8, "{}", m.total())
                    Button (id: "add", "add") on Tap { m.add(); }
                }
            }
        }
    "#;

#[test]
fn typed_fields_survive_a_reload() {
    let compiler = Compiler::new().with_new_pipeline();
    let module = || compile_with(&compiler, SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(160, 80);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&module()).expect("load").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount");
    let mut now = 0;
    let mut add = |app: &mut Headless| {
        now += 10_000;
        tap(app, "add", now);
        app.step();
        text(&app.world, "out").unwrap()
    };
    app.step();
    add(&mut app);
    assert_eq!(add(&mut app), "222");

    VmRuntime::reload_module(&mut app.world, id, &module()).expect("reload");
    assert_eq!(add(&mut app), "333");

    // A retyped and an added field take the values `new()` gives them; the
    // others keep theirs.
    let changed = SOURCE
        .replace(
            "pub items: Vec<i32>,",
            "pub items: Vec<u8>,\n            pub extra: i32,",
        )
        .replace("items: Vec::new(),", "items: Vec::new(), extra: 5000,")
        .replace("self.total = ", "self.total = self.extra + ");
    let changed = compile_with(&compiler, &changed).unwrap_or_else(|error| panic!("{error}"));
    VmRuntime::reload_module(&mut app.world, id, &changed).expect("reload");
    assert_eq!(add(&mut app), "5144");
}

#[test]
fn a_fallible_method_commits_as_a_result() {
    let compiler = Compiler::new().with_new_pipeline();
    let module = compile_with(&compiler, SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let view = module.view().unwrap();
    let commits = |method: &str| -> Vec<u16> {
        let index = view.find_function(method).unwrap();
        let code = view
            .function_code(view.get_function(index).unwrap())
            .unwrap();
        code.chunks_exact(4)
            .filter_map(|bytes| Inst::from_bytes(bytes.try_into().unwrap()))
            .filter(|inst| inst.op == Op::ModelCommit)
            .map(|inst| inst.imm)
            .collect()
    };
    assert_eq!(commits("Bag::reject"), [Inst::COMMIT_RESULT]);
    assert_eq!(commits("Bag::add"), [0]);
}

/// Each method only changes a field in place, never stores it.
const IN_PLACE: &str = r#"
        #[model(export)]
        pub struct Log {
            #[observe]
            pub text: String,
            #[observe]
            pub items: Vec<i32>,
        }

        #[model]
        impl Log {
            pub fn new() -> Self {
                Self { text: String::from("a"), items: Vec::new() }
            }

            pub fn append(&mut self) {
                self.text.push_str("b");
            }

            pub fn wipe(&mut self) {
                self.text.clear();
            }

            pub fn add(&mut self) {
                self.items.push(7);
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(Log)) -> Entity {
            ui! {
                Column {
                    Text (id: "text", capacity: 16, "T={}", m.text())
                    Text (id: "count", capacity: 16, "N={}", m.items().len())
                    Button (id: "append", "append") on Tap { m.append(); }
                    Button (id: "wipe", "wipe") on Tap { m.wipe(); }
                    Button (id: "add", "add") on Tap { m.add(); }
                }
            }
        }
    "#;

#[test]
fn in_place_changes_through_a_model_field_notify() {
    let compiler = Compiler::new().with_new_pipeline();
    let module = compile_with(&compiler, IN_PLACE).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(160, 120);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).expect("load").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount");
    app.step();
    assert_eq!(text(&app.world, "text").as_deref(), Some("T=a"));
    assert_eq!(text(&app.world, "count").as_deref(), Some("N=0"));
    let mut now = 0;
    let mut press = |app: &mut Headless, id: &str| {
        now += 10_000;
        tap(app, id, now);
        app.step();
    };
    press(&mut app, "append");
    assert_eq!(text(&app.world, "text").as_deref(), Some("T=ab"));
    press(&mut app, "wipe");
    assert_eq!(text(&app.world, "text").as_deref(), Some("T="));
    press(&mut app, "add");
    assert_eq!(text(&app.world, "count").as_deref(), Some("N=1"));
}

/// Element writes through a model's vector field: an assignment, a
/// compound assignment and a `&mut` borrow of the element.
const ELEMENT_WRITES: &str = r#"
        #[model(export)]
        pub struct Grid {
            #[observe]
            pub cells: Vec<i32>,
            #[observe]
            pub names: Vec<String>,
        }

        #[model]
        impl Grid {
            pub fn new() -> Self {
                Self { cells: vec![5, 6], names: vec![String::from("a")] }
            }

            pub fn set(&mut self) {
                self.cells[0] = 9;
            }

            pub fn bump(&mut self) {
                self.cells[1] += 10;
            }

            pub fn rename(&mut self) {
                self.names[0].push_str("b");
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(Grid)) -> Entity {
            ui! {
                Column {
                    Text (id: "cells", capacity: 16, "C={},{}", m.cells()[0], m.cells()[1])
                    Text (id: "names", capacity: 16, "N={}", m.names()[0])
                    Button (id: "set", "set") on Tap { m.set(); }
                    Button (id: "bump", "bump") on Tap { m.bump(); }
                    Button (id: "rename", "rename") on Tap { m.rename(); }
                }
            }
        }
    "#;

#[test]
fn element_writes_through_a_model_vector_notify() {
    let compiler = Compiler::new().with_new_pipeline();
    let module = compile_with(&compiler, ELEMENT_WRITES).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(160, 120);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).expect("load").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount");
    app.step();
    assert_eq!(text(&app.world, "cells").as_deref(), Some("C=5,6"));
    assert_eq!(text(&app.world, "names").as_deref(), Some("N=a"));
    let mut now = 0;
    let mut press = |app: &mut Headless, id: &str| {
        now += 10_000;
        tap(app, id, now);
        app.step();
    };
    press(&mut app, "set");
    assert_eq!(text(&app.world, "cells").as_deref(), Some("C=9,6"));
    press(&mut app, "bump");
    assert_eq!(text(&app.world, "cells").as_deref(), Some("C=9,16"));
    press(&mut app, "rename");
    assert_eq!(text(&app.world, "names").as_deref(), Some("N=ab"));
}
