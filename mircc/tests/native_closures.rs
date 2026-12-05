//! Closure arguments of native functions (`Signal::with`, `TextDocument::read`,
//! `without_animation`, `with_transition`) run through the VM callable: the
//! typed pipeline lifts each closure into a function, the thunk calls it back
//! inside the running callback, and the results match the native build.

mod support;

use mircc::Compiler;
use support::conformance::{Dual, compile_with};

mod calls {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
            pub calls: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 0, calls: 0 }
            }

            pub fn run(&mut self) {
                let s = Signal::new(self.v + 2);
                let mut seen = 0;
                let doubled = s.with(|x| {
                    seen += 1;
                    *x * 2
                });
                let peek = s.with(|x| *x == s.get());
                let snapped = without_animation(|| doubled + seen);
                let shifted = with_transition(SNAPPY, move || snapped + 1);
                let mut doc = TextDocument::new();
                let _ = doc.set_text("hello");
                let len = doc.read(|text| text.len() as i32);
                self.calls += seen;
                self.v = shifted + self.calls + len * 100 + if peek { 1000 } else { 0 };
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go") on Tap { m.run(); }
                }
            }
        }
    });

    fn dual() -> Dual {
        let compiler = Compiler::new().with_new_pipeline();
        Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        )
    }

    #[test]
    fn closure_arguments_match_the_native_build() {
        let mut dual = dual();
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "1507");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "4522");
    }
}

/// A trap inside the closure aborts the whole callback: nothing after the
/// native call runs, and the next callback runs normally.
#[test]
fn a_trap_in_the_closure_aborts_the_callback() {
    use mirui::app::App;
    use mirvm::runtime::{MirvmAppExt, VmRuntime};
    use support::Headless;
    use support::conformance::{tap, text};

    const SOURCE: &str = r#"
        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 3 }
            }

            pub fn bump(&mut self) {
                self.v += 1;
            }

            pub fn trap(&mut self) {
                self.v = 100;
                let s = Signal::new(5);
                let table = [1, 2];
                let picked = s.with(|x| table[*x as usize]);
                self.v = picked;
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 8, "{}", m.v())
                    Button (id: "trap", "trap") on Tap { m.trap(); }
                    Button (id: "bump", "bump") on Tap { m.bump(); }
                }
            }
        }
    "#;
    let compiler = Compiler::new().with_new_pipeline();
    let module = compile_with(&compiler, SOURCE).unwrap_or_else(|error| panic!("{error}"));
    let mut app: Headless = App::headless(160, 80);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).expect("load").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount");
    app.step();
    tap(&mut app, "trap", 10_000);
    app.step();
    tap(&mut app, "bump", 20_000);
    app.step();
    // The write before the call stays, as a trap keeps a callback's earlier
    // writes; `self.v = picked` never ran.
    assert_eq!(text(&app.world, "out").unwrap(), "101");
    let trap = app.world.resource::<VmRuntime>().unwrap().last_trap();
    assert!(format!("{trap:?}").contains("OutOfBounds"), "{trap:?}");
}

fn diagnostics(body: &str) -> String {
    let source = format!(
        "#[model(export)]\npub struct P {{ pub v: i32 }}\n#[model]\nimpl P {{\n    pub fn new() -> Self {{ Self {{ v: 0 }} }}\n    pub fn run(&mut self) {{\n{body}\n    }}\n}}\n"
    );
    match Compiler::new().with_new_pipeline().compile_str(&source) {
        Ok(_) => String::new(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn conflicting_borrows_are_rejected_as_rust_does() {
    // The receiver borrows `s` while the closure assigns it.
    let error = diagnostics(
        "let mut s = Signal::new(1);\nlet n = s.with(|x| { s = Signal::new(2); *x });\nself.v = n;",
    );
    assert!(error.contains("M0224"), "{error}");
    // Shared borrows on both sides are fine, as are disjoint fields.
    let ok = diagnostics("let s = Signal::new(1);\nlet n = s.with(|x| *x + s.get());\nself.v = n;");
    assert_eq!(ok, "");
}

#[test]
fn closures_elsewhere_stay_rejected() {
    // A closure parameter takes a closure literal only.
    let error = diagnostics("let s = Signal::new(1);\nlet n = s.with(1);\nself.v = n;");
    assert!(error.contains("M0308"), "{error}");
    // A closure that would outlive the call has nowhere to go.
    let error = diagnostics("let f = |x: i32| x + 1;\nself.v = f(1);");
    assert!(error.contains("M0308"), "{error}");
}
