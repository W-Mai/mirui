//! A described `opaque(owned)` type is not `Copy`: passing it by value
//! moves it, as in Rust, so the typed front end rejects every later use at
//! compile time instead of leaving it to the `InvalidHandle` trap. Borrows
//! before the move and fresh values after it are accepted.

use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::format::{CapabilityMask, ModuleBuilder};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

mod ext_own {
    /// Not `Clone`: by-value arguments move it out of its handle.
    #[mirui::native(namespace = "ext_own", opaque(owned))]
    #[derive(Debug, PartialEq)]
    pub struct Ticket {
        pub id: u32,
    }

    #[mirui::native]
    impl Ticket {
        pub fn new(id: u32) -> Self {
            Self { id }
        }

        pub fn plus(&self, other: &Ticket) -> u32 {
            self.id + other.id
        }

        pub fn absorb(&mut self, other: &Ticket) {
            self.id += other.id;
        }

        pub fn id(&self) -> u32 {
            self.id
        }

        /// Takes the World as well, so its thunk needs the context.
        pub fn stamp(&self, world: &mirui::ecs::World, other: &Ticket) -> u32 {
            let _ = world;
            self.id * 10 + other.id
        }

        /// Calls back into the module.
        pub fn visit(&self, f: impl FnOnce(u32) -> u32) -> u32 {
            f(self.id)
        }

        /// Checks its argument first.
        #[native(check = "other.id > 0", trap = OutOfBounds)]
        pub fn ratio(&self, other: &Ticket) -> u32 {
            self.id / other.id
        }
    }

    #[mirui::native(path = "")]
    pub fn pair(a: &Ticket, b: &Ticket) -> u32 {
        a.id * 100 + b.id
    }

    #[mirui::native(path = "")]
    pub fn peek(ticket: &Ticket) -> u32 {
        ticket.id
    }

    #[mirui::native(path = "")]
    pub fn redeem(ticket: Ticket) -> u32 {
        ticket.id * 10
    }

    mirui::native_manifest! {
        pub ExtOwn;
        namespace = "ext_own";
        version = 1;
        types: [Ticket];
        impls: [Ticket];
        fns: [peek, redeem, pair];
    }
}

use ext_own::{ExtOwn, Ticket, pair, peek, redeem};

fn input(text: &str) -> Result<miril::thir::Program, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/owned_opaque_moves_input.rs");
    let apis = new_pipeline::catalog_apis(&[ExtOwn::description()]);
    new_pipeline::program(&Input::Text { path: &path, text }, &apis).map_err(|e| e.to_string())
}

fn run_probe(text: &str) -> i32 {
    let apis = new_pipeline::catalog_apis(&[ExtOwn::description()]);
    let program = input(text).unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .expect("probe");
    // The World read `Ticket::stamp` needs, as the compiler grants it to a
    // module importing a callable that reads the World.
    let mut builder = ModuleBuilder::new()
        .with_module_name("owned")
        .with_capabilities(CapabilityMask::HOST_READ);
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtOwn>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).unwrap();
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out)
        .unwrap_or_else(|e| panic!("trap {e:?}"));
    out[0].data as i32
}

/// The errors of a rejected module.
fn errors(text: &str) -> Vec<String> {
    let Err(diags) = input(text) else {
        panic!("accepted: {text}");
    };
    diags
        .lines()
        .filter(|l| l.contains(": error["))
        .map(str::to_string)
        .collect()
}

#[test]
fn fresh_values_after_a_move_run_like_native() {
    fn native() -> i32 {
        let t = Ticket::new(7);
        let r = redeem(t);
        let t = Ticket::new(2);
        let again = redeem(t);
        let mut sum = 0;
        for i in 0..3 {
            let t = Ticket::new(i);
            sum += redeem(t);
        }
        (r + again + sum) as i32
    }
    let source = r#"
        use ext_own::{Ticket, redeem};

        fn probe() -> i32 {
            let t = Ticket::new(7);
            let r = redeem(t);
            let t = Ticket::new(2);
            let again = redeem(t);
            let mut sum = 0;
            for i in 0..3 {
                let t = Ticket::new(i);
                sum += redeem(t);
            }
            (r + again + sum) as i32
        }
    "#;
    assert_eq!(run_probe(source), native());
}

/// `peek(&t)` passes the ticket's handle, which the callee borrows in
/// place, before `redeem(t)` moves it.
#[test]
fn borrows_before_the_move_run_like_native() {
    fn native() -> i32 {
        let t = Ticket::new(7);
        let p = peek(&t);
        (p + redeem(t)) as i32
    }
    let source = r#"
        use ext_own::{Ticket, peek, redeem};

        fn probe() -> i32 {
            let t = Ticket::new(7);
            let p = peek(&t);
            (p + redeem(t)) as i32
        }
    "#;
    assert_eq!(run_probe(source), native());
}

/// Shared borrows alias as in Rust: `t.plus(&t)` and `pair(&t, &t)`
/// borrow one ticket twice, and `a.absorb(&b)` changes `a` while `b` is
/// borrowed.
#[test]
fn shared_borrows_of_one_ticket_run_like_native() {
    fn native() -> i32 {
        let t = Ticket::new(7);
        let twice = t.plus(&t);
        let both = pair(&t, &t);
        let mut a = Ticket::new(3);
        let b = Ticket::new(4);
        a.absorb(&b);
        a.absorb(&b);
        (twice + both + a.id() * 1000 + redeem(t)) as i32
    }
    let source = r#"
        use ext_own::{Ticket, pair, redeem};

        fn probe() -> i32 {
            let t = Ticket::new(7);
            let twice = t.plus(&t);
            let both = pair(&t, &t);
            let mut a = Ticket::new(3);
            let b = Ticket::new(4);
            a.absorb(&b);
            a.absorb(&b);
            (twice + both + a.id() * 1000 + redeem(t)) as i32
        }
    "#;
    assert_eq!(run_probe(source), native());
}

/// The calls whose thunks need the context itself (a World parameter, a
/// closure argument) or check their arguments first alias shared borrows
/// as in Rust too.
#[test]
fn shared_borrows_beside_the_world_closures_and_checks_run_like_native() {
    fn native(world: &mirui::ecs::World) -> i32 {
        let t = Ticket::new(7);
        let stamped = t.stamp(world, &t);
        let visited = t.visit(|x| x + t.id());
        let ratio = t.ratio(&t);
        (stamped + visited * 100 + ratio * 10000) as i32
    }
    let source = r#"
        use ext_own::Ticket;

        fn probe() -> i32 {
            let t = Ticket::new(7);
            let stamped = t.stamp(&t);
            let visited = t.visit(|x| x + t.id());
            let ratio = t.ratio(&t);
            (stamped + visited * 100 + ratio * 10000) as i32
        }
    "#;
    let app = App::headless(16, 16);
    assert_eq!(run_probe(source), native(&app.world));
}

/// `t.absorb(&t)` borrows `t` mutably and shared at once, which rustc
/// rejects (E0502) and the typed front end does too.
#[test]
fn an_exclusive_and_a_shared_borrow_of_one_ticket_are_rejected() {
    let source = "use ext_own::Ticket;\nfn probe() -> i32 { let mut t = Ticket::new(1); t.absorb(&t); t.id() as i32 }\n";
    let errors = errors(source);
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].contains("error[M0227]"), "{errors:#?}");
}

/// `Text` is an `opaque(owned)` component of the mirui API: its builder
/// moves it, its getters borrow it.
#[test]
fn a_text_moved_through_its_builder_runs_like_native() {
    use mirui::ui::widgets::text::{ParagraphStyle, Text};
    fn native() -> i32 {
        let t = Text::new("hi");
        let valid = t.has_valid_content();
        let t = t.with_paragraph(ParagraphStyle::new());
        let localized = t.is_localized();
        let label = Text::label("ok");
        let bounded = match Text::new_bounded(8) {
            Ok(mut b) => {
                let changed = b.try_set_str("abc") == Ok(true);
                let capacity = b.capacity().unwrap_or(0) as i32;
                capacity * 10 + i32::from(changed)
            }
            Err(_) => -1,
        };
        i32::from(valid)
            + i32::from(localized) * 2
            + i32::from(label.has_valid_content()) * 4
            + bounded * 100
    }
    let source = r#"
        use mirui::ui::widgets::text::{ParagraphStyle, Text};

        fn probe() -> i32 {
            let t = Text::new("hi");
            let valid = t.has_valid_content();
            let t = t.with_paragraph(ParagraphStyle::new());
            let localized = t.is_localized();
            let label = Text::label("ok");
            let bounded = match Text::new_bounded(8) {
                Ok(mut b) => {
                    let changed = b.try_set_str("abc") == Ok(true);
                    let capacity = b.capacity().unwrap_or(0) as i32;
                    capacity * 10 + i32::from(changed)
                }
                Err(_) => -1,
            };
            i32::from(valid) + i32::from(localized) * 2 + i32::from(label.has_valid_content()) * 4 + bounded * 100
        }
    "#;
    assert_eq!(run_probe(source), native());
}

/// Using a `Text` after its builder moved it is rejected, as rustc does
/// (E0382).
#[test]
fn using_a_moved_text_is_rejected() {
    let source = "use mirui::ui::widgets::text::{ParagraphStyle, Text};\nfn probe() -> i32 { let t = Text::new(\"hi\"); let u = t.with_paragraph(ParagraphStyle::new()); i32::from(t.is_localized() || u.is_localized()) }\n";
    let errors = errors(source);
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].contains("error[M0225]"), "{errors:#?}");
}

#[test]
fn using_a_moved_ticket_is_rejected() {
    // Each case is rejected by rustc with E0382 (use of moved value).
    let cases = [
        // Redeemed twice.
        "let t = Ticket::new(1); redeem(t) + redeem(t)",
        // Borrowed after the move.
        "let t = Ticket::new(1); let r = redeem(t); r + peek(&t)",
        // Moved into another binding, then redeemed.
        "let t = Ticket::new(1); let u = t; redeem(u) + redeem(t)",
        // Moved in one branch, used after the `if`.
        "let t = Ticket::new(1); let mut n = 0; if n == 0 { n = redeem(t); } n + peek(&t)",
        // Moved on every iteration of a loop.
        "let t = Ticket::new(1); let mut n = 0; for _ in 0..2 { n += redeem(t); } n",
    ];
    for body in cases {
        let source = format!(
            "use ext_own::{{Ticket, peek, redeem}};\nfn probe() -> i32 {{ let v: u32 = {{ {body} }}; v as i32 }}\n"
        );
        let errors = errors(&source);
        assert_eq!(errors.len(), 1, "{body}: {errors:#?}");
        assert!(errors[0].contains("error[M0225]"), "{body}: {errors:#?}");
    }
}
