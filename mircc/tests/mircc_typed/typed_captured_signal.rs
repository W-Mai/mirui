//! A typed `#[compose]` handler capturing a `Signal` it made: the binding
//! keeps the signal as a native closure keeps its clone, the handler calls
//! its described methods on every run, and each run's handle is released
//! when the run ends.

use crate::support;
use std::rc::Rc;

use mircc::Compiler;
use mirui::app::App;
use mirvm::ModulePackage;
use mirvm::runtime::{MirvmAppExt, MountId, VmRuntime};
use support::{Headless, tap, text};

const SOURCE: &str = r#"
    #[compose(export)]
    pub fn panel() -> Entity {
        let s = Signal::new(0);
        ui! {
            Column () {
                Text (id: "t", text: $ s.get())
                Button (id: "go", "go") on Tap { s.set(s.get() + 1); }
            }
        }
    }

    #[compose(export)]
    pub fn wide() -> Entity {
        let s = Signal::new(0);
        let (a, b, c, d) = (1, 2, 3, 4);
        ui! {
            Column () {
                Text (id: "t", text: $ s.get())
                Button (id: "go", "go") on Tap { s.set(s.get() + a + b + c + d); }
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Page {
        Home,
        Detail(i32),
    }

    #[compose]
    fn link(page: Page) -> Entity {
        let s = Signal::new(0);
        ui! {
            Column () {
                Text (id: "t", text: $s.get())
                Button (id: "go", "go") on Tap {
                    let target = match page {
                        Page::Home => 1,
                        Page::Detail(index) => index,
                    };
                    s.set(target);
                }
            }
        }
    }

    #[compose(export)]
    pub fn home() -> Entity {
        let route = Page::Home;
        ui! { link(route) }
    }

    #[compose(export)]
    pub fn detail() -> Entity {
        let route = Page::Detail(42);
        ui! { link(route) }
    }
"#;

fn mount(compose: &str) -> (Headless, MountId) {
    let out = Compiler::new()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let bytes: Rc<[u8]> = Rc::from(ModulePackage::new(out.mrvm_bytes).encode_mirx().unwrap());
    let module = mirvm::Module::from_mirx(bytes).unwrap();
    let mut app: Headless = App::headless(240, 160);
    let root = app.spawn_root().id();
    let id = app.load_module(&module).expect("load").id();
    let mount = VmRuntime::mount(&mut app.world, root, id, compose, &[]).expect("mount");
    app.step();
    assert_eq!(text(&app.world, "t"), "0");
    (app, mount)
}

fn mounted(compose: &str) -> Headless {
    mount(compose).0
}

fn handles(app: &Headless) -> usize {
    app.world
        .resource::<VmRuntime>()
        .unwrap()
        .native_handle_counts()
        .0
}

#[test]
fn a_handler_keeps_the_signal_it_captured() {
    let mut app = mounted("panel");

    tap(&mut app, "go");
    app.step();
    assert_eq!(text(&app.world, "t"), "1");
    let after_one = handles(&app);
    for _ in 0..4 {
        tap(&mut app, "go");
        app.step();
    }
    assert_eq!(text(&app.world, "t"), "5");
    assert_eq!(handles(&app), after_one, "each run's handle is released");
}

/// Five captures go into one capture record; the signal among them is kept
/// the same way.
#[test]
fn a_capture_record_keeps_the_signal_it_holds() {
    let mut app = mounted("wide");
    tap(&mut app, "go");
    app.step();
    assert_eq!(text(&app.world, "t"), "10");
    let after_one = handles(&app);
    tap(&mut app, "go");
    app.step();
    assert_eq!(text(&app.world, "t"), "20");
    assert_eq!(handles(&app), after_one);
}

#[test]
fn a_capture_record_keeps_both_empty_and_populated_enum_variants() {
    for (compose, expected) in [("home", "1"), ("detail", "42")] {
        let mut app = mounted(compose);
        tap(&mut app, "go");
        app.step();
        assert_eq!(text(&app.world, "t"), expected);
    }
}

#[test]
fn unmount_releases_compose_signals_without_unloading_the_module() {
    for compose in ["panel", "wide", "home", "detail"] {
        let (mut app, mount) = mount(compose);
        tap(&mut app, "go");
        app.step();
        assert!(handles(&app) > 0, "{compose}");
        assert!(VmRuntime::unmount(&mut app.world, mount));
        assert_eq!(handles(&app), 0, "{compose}");
    }
}
