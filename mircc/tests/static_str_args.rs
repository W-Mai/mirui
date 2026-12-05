//! A described `&'static str` parameter: typed code passes a string
//! literal, which the callee may keep. The VM copies a literal's text once
//! and hands every later crossing of it the same `&'static str`; any other
//! string is refused. A `Cow<'static, str>` parameter takes a literal
//! borrowed the same way and any other string owned.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

thread_local! {
    static KEPT: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static COWS: RefCell<Vec<std::borrow::Cow<'static, str>>> = const { RefCell::new(Vec::new()) };
}

mod ext_static {
    /// Keep `name` and return its length.
    #[mirui::native(namespace = "ext_static", path = "")]
    pub fn keep(name: &'static str) -> u32 {
        super::KEPT.with(|kept| kept.borrow_mut().push(name));
        name.len() as u32
    }

    /// Keep `text`, borrowed or owned, and return its length.
    #[mirui::native(namespace = "ext_static", path = "")]
    pub fn keep_cow(text: std::borrow::Cow<'static, str>) -> u32 {
        let n = text.len() as u32;
        super::COWS.with(|kept| kept.borrow_mut().push(text));
        n
    }

    mirui::native_manifest! {
        pub ExtStatic;
        namespace = "ext_static";
        version = 1;
        fns: [keep, keep_cow];
    }
}

use ext_static::ExtStatic;

fn run_probe(text: &str) -> Result<i32, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/static_str_args_input.rs");
    let apis = new_pipeline::catalog_apis(&[ExtStatic::description()]);
    let program = new_pipeline::program(&Input::Text { path: &path, text }, &apis)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .expect("probe");
    let mut builder = ModuleBuilder::new().with_module_name("statics");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtStatic>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).unwrap();
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out)
        .map_err(|e| format!("{e:?}"))?;
    Ok(out[0].data as i32)
}

#[test]
fn literals_cross_as_one_kept_static_str() {
    KEPT.with(|kept| kept.borrow_mut().clear());
    let n = run_probe(
        r#"
        use ext_static::keep;

        fn probe() -> i32 {
            let mut total = 0;
            for _ in 0..3 {
                total += keep("hero") as i32;
            }
            total + keep("card") as i32
        }
    "#,
    )
    .unwrap();
    assert_eq!(n, 16);
    KEPT.with(|kept| {
        let kept = kept.borrow();
        assert_eq!(*kept, ["hero", "hero", "hero", "card"]);
        // Every crossing of a literal shares the one copy.
        assert!(core::ptr::eq(kept[0], kept[1]) && core::ptr::eq(kept[1], kept[2]));
    });
}

#[test]
fn a_built_string_is_refused() {
    let trap = run_probe(
        r#"
        use ext_static::keep;

        fn probe() -> i32 {
            let built = format!("he{}", "ro");
            keep(built.as_str()) as i32
        }
    "#,
    )
    .unwrap_err();
    assert!(trap.contains("BadSlot"), "{trap}");
}

#[test]
fn a_cow_borrows_literals_and_owns_built_strings() {
    use std::borrow::Cow;
    COWS.with(|kept| kept.borrow_mut().clear());
    let n = run_probe(
        r#"
        use ext_static::keep_cow;

        fn probe() -> i32 {
            let built = format!("he{}", "ro");
            keep_cow(String::from("card")) as i32
                + keep_cow(built) as i32
                + keep_cow(String::from("hero")) as i32
        }
    "#,
    )
    .unwrap();
    assert_eq!(n, 12);
    COWS.with(|kept| {
        let kept = kept.borrow();
        assert_eq!(*kept, ["card", "hero", "hero"]);
        let borrowed: Vec<bool> = kept.iter().map(|c| matches!(c, Cow::Borrowed(_))).collect();
        assert_eq!(borrowed, [true, false, true]);
    });
}

#[test]
fn a_returned_static_string_crosses_back_but_an_equal_built_one_does_not() {
    let run = |text: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/static_str_args_input.rs");
        let apis = new_pipeline::catalog_apis(&[]);
        let program = new_pipeline::program(&Input::Text { path: &path, text }, &apis)
            .unwrap_or_else(|e| panic!("{e}"));
        let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
        let index = module
            .functions
            .iter()
            .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
            .expect("probe");
        let mut builder = ModuleBuilder::new().with_module_name("statics");
        module.emit_into(&mut builder, 0).unwrap();
        let mut app = App::headless(16, 16);
        app.world.insert_resource(VmRuntime::new());
        let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).unwrap();
        let mut out = [Val::UNIT];
        VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out)
            .map(|_| out[0].data as i32)
            .map_err(|e| format!("{e:?}"))
    };
    // `new` returns the phrase whose words `pick` takes back.
    let picked = run(r#"
        use mirui::core::i18n::{Locale, Phrase};

        fn probe() -> i32 {
            let back = Phrase::new("Back", "返回");
            (back.pick(Locale::ZhCn) == "返回") as i32
        }
    "#);
    assert_eq!(picked, Ok(1));
    // A built string with the same words is not a static string.
    let built = run(r#"
        use mirui::core::i18n::{Locale, Phrase};

        fn probe() -> i32 {
            let back = Phrase::new("Back", "返回");
            let same = Phrase::new("Back", "返回");
            let words = format!("Ba{}", "ck");
            let _ = back.pick(Locale::EnUs);
            Phrase { en: words.as_str(), zh: same.zh }.pick(Locale::EnUs).len() as i32
        }
    "#);
    assert!(
        built.as_ref().is_err_and(|trap| trap.contains("BadSlot")),
        "{built:?}"
    );
}
