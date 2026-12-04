//! The typed pipeline compiles plain functions and constants inside the
//! module the role lowering produces; `ui!` handlers and model methods call
//! them like any other function, and the result matches the native build.

mod support;

use mircc::Compiler;
use support::conformance::Dual;

mod helpers {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        const SCALE: i32 = 3;

        #[derive(Clone, Copy)]
        struct Pair {
            a: i32,
            b: i32,
        }

        fn weigh(p: Pair) -> i32 {
            p.a * SCALE + p.b
        }

        fn probe(n: i32) -> i32 {
            let mut total = 0;
            for i in 0..n {
                total += weigh(Pair { a: i, b: 1 });
            }
            let wrap: u8 = 250;
            total + wrap.wrapping_add(10) as i32
        }

        #[model]
        pub struct Tally {
            #[observe]
            pub n: u8,
        }

        #[model]
        impl Tally {
            pub fn new() -> Self {
                Self { n: 250 }
            }
            pub fn step(&mut self) {
                self.n = self.n.wrapping_add(7);
            }
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
            pub tally: model!(owned Tally),
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self {
                    v: 0,
                    tally: Tally::new().into(),
                }
            }
            fn base(&self) -> i32 {
                self.v + self.tally.n() as i32
            }
            pub fn run(&mut self) {
                self.tally.step();
                self.v = probe(4) + self.base();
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

    #[test]
    fn model_methods_call_typed_helpers() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "61");
    }
}
