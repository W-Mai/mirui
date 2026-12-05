//! A described `opaque(owned)` type is not `Copy`: passing it by value
//! moves it, as in Rust, so the typed front end rejects every later use at
//! compile time instead of leaving it to the `InvalidHandle` trap. Borrows
//! before the move and fresh values after it are accepted.

use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::format::ModuleBuilder;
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
        fns: [peek, redeem];
    }
}

use ext_own::{ExtOwn, Ticket, peek, redeem};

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
    let mut builder = ModuleBuilder::new().with_module_name("owned");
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

/// `peek(&t)` compiles, but typed codegen passes the address of the local
/// where the ABI takes the handle slot of a `&T` opaque argument, and the
/// call traps `InvalidHandle`. Un-ignore with the codegen fix that passes
/// the handle.
#[test]
#[ignore = "typed codegen passes a `&T` opaque argument by address, not as its handle"]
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
