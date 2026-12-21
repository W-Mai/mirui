//! Values written without `$` in `ui!` are read once when the tree is built,
//! on both sides; values with `$` follow their sources.

use crate::support;
use support::conformance::Dual;

mod read_once {
    crate::dual_module!(module {
        #[derive(Clone, Copy, PartialEq)]
        pub enum Size {
            Small,
            Large,
        }

        #[model(export)]
        pub struct M {
            #[observe]
            pub n: i32,
        }

        #[model]
        impl M {
            pub fn new() -> Self {
                Self { n: 1 }
            }
            pub fn bump(&mut self) {
                self.n += 1;
            }
            pub fn size(&self) -> Size {
                if self.n > 1 { Size::Large } else { Size::Small }
            }
        }

        fn many(n: i32) -> bool {
            n > 1
        }

        #[compose]
        fn label(n: i32) -> Entity {
            ui! {
                Text (id: "label", capacity: 16, "{}", n)
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(M)) -> Entity {
            ui! {
                Column {
                    Text (id: "plain", text: if m.n() > 1 { "many" } else { "one" })
                    Text (id: "helper", text: if many(m.n()) { "many" } else { "one" })
                    Text (id: "react", text: $if m.n() > 1 { "many" } else { "one" })
                    label(m.n())
                    if m.n() > 1 {
                        Text (id: "if_many", "many")
                    } else {
                        Text (id: "if_one", "one")
                        Text (id: "if_one_more", "more")
                    }
                    if $m.n() > 1 {
                        Text (id: "react_if", "many")
                    }
                    match m.size() {
                        Size::Small => { Text (id: "small", "small") }
                        Size::Large => { Text (id: "large", "large") }
                    }
                    Column (id: "rows") {
                        walk 0..m.n() with _i {
                            Text ("row")
                        }
                    }
                    Column (id: "react_rows") {
                        walk ${ 0..m.n() } with _i {
                            Text ("row")
                        }
                    }
                    Button (id: "go", "go") on Tap { m.bump(); }
                }
            }
        }
    });

    #[test]
    fn matches_native() {
        let mut dual = super::Dual::new(module::SOURCE, "panel", (200, 400), |app, root| {
            let model = app.add_model(module::M::new()).finish();
            app.compose(root, module::panel(model));
        });
        dual.same("mounted");
        assert_eq!(dual.same_text("plain"), "one");
        dual.tap("go");
        dual.same("after a tap");
        assert_eq!(dual.same_text("plain"), "one");
        assert_eq!(dual.same_text("helper"), "one");
        assert_eq!(dual.same_text("label"), "1");
        assert_eq!(dual.same_text("react"), "many");
        assert_eq!(dual.same_text("react_if"), "many");
        assert_eq!(dual.same_text("small"), "small");
    }
}
