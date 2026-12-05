//! `#[model(change = C, watch(..))]` in a dynamic module advances and
//! publishes the same revisions the native build of the declaration does.

mod support;

use mircc::Compiler;
use support::conformance::Dual;

crate::dual_module!(meter {
    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct Change(u8);

    impl Change {
        pub const NONE: Self = Self(0);
        pub const VISUAL: Self = Self(1);
        pub const SAVE: Self = Self(2);
        pub const BOTH: Self = Self(3);

        pub const fn contains(self, mask: Self) -> bool {
            self.0 & mask.0 == mask.0
        }
    }

    #[model(change = Change, watch(visual = Change::VISUAL, save = Change::SAVE))]
    pub struct Meter {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Meter {
        pub fn new() -> Self {
            Self { n: 0 }
        }

        /// Visual on odd counts, both on even ones.
        pub fn bump(&mut self) -> Change {
            self.n += 1;
            if self.n % 2 == 0 { Change::BOTH } else { Change::VISUAL }
        }

        pub fn quiet(&mut self) -> Change {
            self.n += 10;
            Change::NONE
        }

        /// The inner calls belong to this transaction, whose change is empty.
        pub fn twice(&mut self) -> Change {
            self.bump();
            self.bump();
            Change::NONE
        }

        pub fn store(&mut self, ok: bool) -> Result<Change, u8> {
            self.n += 100;
            if ok { Ok(Change::SAVE) } else { Err(1) }
        }
    }

    #[compose(export)]
    pub fn panel(m: model!(Meter)) -> Entity {
        ui! {
            Column {
                Text (id: "n", capacity: 16, "{}", m.n())
                Text (id: "visual", capacity: 16, "{}", m.visual_revision())
                Text (id: "save", capacity: 16, "{}", m.save_revision())
                Button (id: "bump", "bump") on Tap { m.bump(); }
                Button (id: "quiet", "quiet") on Tap { m.quiet(); }
                Button (id: "twice", "twice") on Tap { m.twice(); }
                Button (id: "ok", "ok") on Tap { let _ = m.store(true); }
                Button (id: "err", "err") on Tap { let _ = m.store(false); }
            }
        }
    }
});

fn dual() -> Dual {
    let compiler = Compiler::new().with_new_pipeline();
    Dual::with_compiler(
        &compiler,
        meter::SOURCE,
        "panel",
        (160, 160),
        |app, root| {
            let model = app.add_model(meter::Meter::new()).finish();
            app.compose(root, meter::panel(model));
        },
    )
}

/// `(n, visual, save)` on both sides, which must agree.
fn state(dual: &Dual) -> (String, String, String) {
    (
        dual.same_text("n"),
        dual.same_text("visual"),
        dual.same_text("save"),
    )
}

fn texts(n: &str, visual: &str, save: &str) -> (String, String, String) {
    (n.into(), visual.into(), save.into())
}

#[test]
fn a_returned_change_advances_the_watches_it_contains() {
    let mut dual = dual();
    assert_eq!(state(&dual), texts("0", "0", "0"));
    dual.tap("bump");
    assert_eq!(state(&dual), texts("1", "1", "0"));
    dual.tap("bump");
    assert_eq!(state(&dual), texts("2", "2", "1"));
    dual.tap("quiet");
    assert_eq!(state(&dual), texts("12", "2", "1"), "an empty change");
}

#[test]
fn only_the_outermost_transaction_records_its_change() {
    let mut dual = dual();
    dual.tap("twice");
    assert_eq!(state(&dual), texts("2", "0", "0"));
}

#[test]
fn an_err_publishes_nothing() {
    let mut dual = dual();
    dual.tap("err");
    assert_eq!(state(&dual), texts("0", "0", "0"));
    dual.tap("ok");
    assert_eq!(state(&dual), texts("200", "0", "1"));
}
