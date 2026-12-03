use std::collections::BTreeMap;
use std::process::Command;

use mircc::{CompileError, Compiler};
use mirui::app::App;
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::val::Val;
use mirvm::{Module, ModulePackage};

fn load_mrvm(mrvm: Vec<u8>) -> Module {
    let mirx = ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx");
    Module::from_mirx(mirx).expect("verify mirx")
}

fn text_of(world: &mirui::ecs::World, id: &str) -> Option<String> {
    let e = world.resource::<IdMap>()?.get(id)?;
    world.get::<Text>(e).map(|t| t.resolve(None).into_owned())
}

#[test]
fn void_calls_in_loops_unit_wrappers_and_forward_recursive_functions() {
    let src = r#"
        #[model(export)]
        pub struct Counter {
            #[observe]
            pub n: i32,
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self { n: 0 }
            }

            pub fn step(&mut self) {
                self.n += 1;
            }

            pub fn run_many(&mut self) -> i32 {
                // Calling void method + void helper 70 times in a loop must NOT leak stack!
                for _i in 0..70 {
                    self.step();
                    noop_helper();
                }
                let ok_u: Result<(), i32> = Ok(());
                let err_u: Result<i32, ()> = Err(());
                let some_u: Option<()> = Some(());
                let bonus = if ok_u.is_ok() && err_u.is_err() && some_u.is_some() {
                    10
                } else {
                    0
                };
                // Forward call to helper defined below + recursive factorial!
                let block_val = {
                    self.step();
                    1
                };
                self.n + bonus + block_val + fact(5) + forward_add(3, 4)
            }

            pub fn early_unit_return(&mut self, flag: bool) {
                if flag {
                    self.n = 99;
                    return ();
                }
                self.n = 1;
            }
        }

        fn noop_helper() {}

        fn forward_add(a: i32, b: i32) -> i32 {
            a + b
        }

        fn fact(n: i32) -> i32 {
            if n <= 1 {
                1
            } else {
                n * fact(n - 1)
            }
        }
    "#;

    let out = Compiler::new()
        .with_module_name("void_and_rec")
        .compile_str(src)
        .expect("compile void/unit/forward/recursive");
    let mut app = App::headless(120, 80);
    let mod_id = app
        .load_module(&load_mrvm(out.mrvm_bytes))
        .expect("load")
        .id();
    let slot = app.module_model_slot(mod_id, "Counter").expect("Counter");

    // 70 + 1 (block_val step) = 71; 71 + 10 (bonus) + 1 + 120 (5!) + 7 (3+4) = 209
    let res = app
        .call_model_method(mod_id, slot, "run_many", &[])
        .expect("run_many");
    assert_eq!(res, Val::i32(209));

    app.call_model_method(mod_id, slot, "early_unit_return", &[Val::bool(true)])
        .expect("early_unit_return");
    assert_eq!(app.read_model_field(slot, "n"), Ok(Val::i32(99)));
}

#[test]
fn u32_coercion_is_empty_const_array_indexing_saturating_bitnot_and_i32_min() {
    let src = r#"
        const LABELS: [&str; 3] = ["ZERO", "ONE", "TWO"];

        pub fn check_empty(flag: bool) -> bool {
            if flag {
                "".is_empty()
            } else {
                "hi".is_empty()
            }
        }

        pub fn check_len_zero(flag: bool) -> bool {
            let s = if flag { "" } else { "abc" };
            s.len() == 0
        }

        pub fn u32_math(x: u32) -> u32 {
            let mut acc: u32 = x + 1;
            acc += 2;
            acc
        }

        pub fn index_with_usize(idx: usize) -> &'static str {
            LABELS[idx]
        }

        pub fn sat_i32_max() -> i32 {
            2147483647i32.saturating_add(5)
        }

        pub fn sat_u32_zero() -> u32 {
            0u32.saturating_sub(3)
        }

        pub fn bit_not_i32(x: i32) -> i32 {
            !x
        }

        pub fn bit_not_u32(x: u32) -> u32 {
            !x
        }

        pub fn get_i32_min() -> i32 {
            -2147483648
        }

        #[compose(export)]
        pub fn label_view(idx: usize) {
            ui! {
                Text (id: "arr_lbl", capacity: 16, ${ format_args!("{}", index_with_usize(idx)) })
            }
        }
    "#;

    let out = Compiler::new()
        .with_module_name("scalars")
        .compile_str(src)
        .expect("compile scalar semantics");
    let mut app = App::headless(160, 80);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm(out.mrvm_bytes))
        .expect("load")
        .id();

    let call = |world: &mut mirui::ecs::World, name: &str, args: &[Val]| -> Val {
        VmRuntime::call_named(world, mod_id, name, args)
            .unwrap_or_else(|e| panic!("call {name} failed: {e:?}"))
    };

    assert_eq!(
        call(&mut app.world, "check_empty", &[Val::bool(true)]),
        Val::bool(true)
    );
    assert_eq!(
        call(&mut app.world, "check_empty", &[Val::bool(false)]),
        Val::bool(false)
    );
    assert_eq!(
        call(&mut app.world, "check_len_zero", &[Val::bool(true)]),
        Val::bool(true)
    );
    assert_eq!(
        call(&mut app.world, "check_len_zero", &[Val::bool(false)]),
        Val::bool(false)
    );
    assert_eq!(
        call(&mut app.world, "u32_math", &[Val::u32(10)]),
        Val::u32(13)
    );
    assert_eq!(call(&mut app.world, "sat_i32_max", &[]), Val::i32(i32::MAX));
    assert_eq!(call(&mut app.world, "sat_u32_zero", &[]), Val::u32(0));
    assert_eq!(
        call(&mut app.world, "bit_not_i32", &[Val::i32(0)]),
        Val::i32(-1)
    );
    assert_eq!(
        call(&mut app.world, "bit_not_u32", &[Val::u32(0)]),
        Val::u32(u32::MAX)
    );
    assert_eq!(call(&mut app.world, "get_i32_min", &[]), Val::i32(i32::MIN));

    // Verify `LABELS[idx]` with `usize` (`Val::u32(2)`) renders `"TWO"`, NOT `"ZERO"`!
    VmRuntime::mount(&mut app.world, root, mod_id, "label_view", &[Val::u32(2)])
        .expect("mount label_view");
    app.step();
    assert_eq!(text_of(&app.world, "arr_lbl").as_deref(), Some("TWO"));
}

#[test]
fn lexical_shadowing_match_guards_or_pat_bindings_and_matches_macro() {
    let src = r#"
        pub enum Packet {
            Alpha(i32),
            Beta(i32),
            Empty,
        }

        pub fn test_shadowing() -> i32 {
            let x = 10;
            {
                let x = 99;
                let _ = x;
            }
            if true {
                let x = 77;
                let _ = x;
            }
            match 5 {
                x if x > 10 => {
                    let _ = x;
                }
                x => {
                    let _ = x;
                }
            }
            for x in 0..3 {
                let _ = x;
            }
            x
        }

        pub fn test_match_guard(n: i32) -> i32 {
            match n {
                v if v > 10 => v * 2,
                v if v > 0 => v + 1,
                _ => -1,
            }
        }

        pub fn test_or_pat_binding(which: i32) -> i32 {
            let p = if which == 1 {
                Packet::Alpha(41)
            } else if which == 2 {
                Packet::Beta(82)
            } else {
                Packet::Empty
            };
            match p {
                Packet::Alpha(v) | Packet::Beta(v) => v + 1,
                Packet::Empty => 0,
            }
        }

        pub fn test_matches_or(n: i32) -> bool {
            matches!(n, 1 | 2)
        }

        pub fn test_matches_guard(n: i32) -> bool {
            let opt = if n >= 0 { Some(n) } else { None };
            matches!(opt, Some(v) if v > 3)
        }
    "#;

    let out = Compiler::new()
        .with_module_name("patterns")
        .compile_str(src)
        .expect("compile patterns & scoping");
    let mut app = App::headless(120, 80);
    let mod_id = app
        .load_module(&load_mrvm(out.mrvm_bytes))
        .expect("load")
        .id();

    let call = |world: &mut mirui::ecs::World, name: &str, args: &[Val]| -> Val {
        VmRuntime::call_named(world, mod_id, name, args)
            .unwrap_or_else(|e| panic!("call {name} failed: {e:?}"))
    };

    assert_eq!(call(&mut app.world, "test_shadowing", &[]), Val::i32(10));
    assert_eq!(
        call(&mut app.world, "test_match_guard", &[Val::i32(15)]),
        Val::i32(30)
    );
    assert_eq!(
        call(&mut app.world, "test_match_guard", &[Val::i32(5)]),
        Val::i32(6)
    );
    assert_eq!(
        call(&mut app.world, "test_match_guard", &[Val::i32(-2)]),
        Val::i32(-1)
    );
    assert_eq!(
        call(&mut app.world, "test_or_pat_binding", &[Val::i32(1)]),
        Val::i32(42)
    );
    assert_eq!(
        call(&mut app.world, "test_or_pat_binding", &[Val::i32(2)]),
        Val::i32(83)
    );
    assert_eq!(
        call(&mut app.world, "test_or_pat_binding", &[Val::i32(0)]),
        Val::i32(0)
    );
    assert_eq!(
        call(&mut app.world, "test_matches_or", &[Val::i32(2)]),
        Val::bool(true)
    );
    assert_eq!(
        call(&mut app.world, "test_matches_or", &[Val::i32(3)]),
        Val::bool(false)
    );
    assert_eq!(
        call(&mut app.world, "test_matches_guard", &[Val::i32(5)]),
        Val::bool(true)
    );
    assert_eq!(
        call(&mut app.world, "test_matches_guard", &[Val::i32(2)]),
        Val::bool(false)
    );
    assert_eq!(
        call(&mut app.world, "test_matches_guard", &[Val::i32(-1)]),
        Val::bool(false)
    );
}

#[test]
fn subset_and_lowerer_reject_all_bypass_and_fail_fast_cases() {
    let cc = Compiler::new();
    let cases: &[(&str, &str)] = &[
        (
            "impl unsafe fn",
            "pub struct S; impl S { pub unsafe fn f() {} }",
        ),
        (
            "impl async fn",
            "pub struct S; impl S { pub async fn f() {} }",
        ),
        (
            "impl extern fn",
            r#"pub struct S; impl S { pub extern "C" fn f() {} }"#,
        ),
        ("use ecs::World", "use mirui::ecs::World; pub fn f() {}"),
        (
            "use nested ecs::*",
            "use mirui::{ecs::*, types::Fixed}; pub fn f() {}",
        ),
        (
            "static item",
            "static GLOBAL: i32 = 1; pub fn f() -> i32 { GLOBAL }",
        ),
        ("union item", "union U { a: i32, b: u32 } pub fn f() {}"),
        ("dyn Trait type", "pub fn f(_x: &dyn core::fmt::Debug) {}"),
        ("impl Trait type", "pub fn f(_x: impl Copy) {}"),
        ("generic fn", "pub fn f<T>(x: T) -> T { x }"),
        (
            "array model field",
            "#[model] pub struct M { pub a: [i32; 4] }",
        ),
        (
            "mutate self in &self method",
            "#[model] pub struct M { pub x: i32 } #[model] impl M { pub fn bad(&self) { self.x = 1; } }",
        ),
        (
            "non-const Model::new()",
            "fn dyn_v() -> i32 { 7 } #[model] pub struct M { pub x: i32 } #[model] impl M { pub fn new() -> Self { Self { x: dyn_v() } } }",
        ),
        (
            "labeled break",
            "pub fn f() { 'outer: while true { break 'outer; } }",
        ),
        ("break outside loop", "pub fn f() { break; }"),
        (
            "unresolved style preset",
            "#[compose(export)] pub fn view() { ui! {
                Column (style: DOES_NOT_EXIST)
            } }",
        ),
        (
            "mismatched or-pat bindings",
            "pub enum E { A(i32), B } pub fn f(x: i32) -> i32 { let e = E::A(x); match e { E::A(v) | E::B => 1 } }",
        ),
    ];

    for (label, code) in cases {
        let err = cc
            .check_str(code)
            .expect_err(&format!("expected CompileError for `{label}`"));
        assert!(
            matches!(
                err,
                CompileError::Denylist { .. }
                    | CompileError::Unsupported { .. }
                    | CompileError::Parse { .. }
            ),
            "unexpected error variant for `{label}`: {err:?}"
        );
    }
}

#[test]
fn multifile_bindgen_emits_valid_nested_modules_and_hygienic_params() {
    let root_src = r#"
        mod sub;

        #[model(export)]
        pub struct Dash {
            #[observe]
            pub speed: i32,
        }

        #[model]
        impl Dash {
            pub fn new() -> Self { Self { speed: 0 } }
            pub fn apply(&mut self, app: i32) { self.speed = app; }
        }

        #[compose(export)]
        pub fn main_view(app: i32) {
            ui! {
                Text (capacity: 16, ${ format_args!("A={}", app) })
            }
        }

        #[compose(export)]
        pub fn wide_view(a: i32, b: i32, c: i32, d: i32, e: i32) {
            ui! {
                Text (capacity: 16, ${ format_args!("{}", a + b + c + d + e) })
            }
        }
    "#;
    let sub_src = r#"
        #[compose(export)]
        pub fn badge(app: i32) {
            ui! {
                Text (capacity: 16, ${ format_args!("B={}", app) })
            }
        }
    "#;

    let mut subs = BTreeMap::new();
    subs.insert("sub.rs".to_string(), sub_src.to_string());

    let out = Compiler::new()
        .with_module_name("hygiene_pkg")
        .compile_sources(root_src, &subs)
        .expect("compile multifile hygiene_pkg");

    let bind = &out.bind_rs;
    // Must parse cleanly as valid Rust AST!
    let parsed = syn::parse_file(bind).expect("generated .bind.rs must parse as valid Rust");
    assert!(!parsed.items.is_empty());

    // Submodule compose emitted inside `pub mod sub { pub fn badge(...) }` (not invalid `pub fn sub::badge`!)
    assert!(bind.contains("pub mod sub {"));
    assert!(bind.contains("pub fn badge(app: i32)"));
    assert!(!bind.contains("pub fn sub::badge"));

    // User parameter named `app` must NOT collide with `__mirvm_app: &mut App<B, F>`!
    assert!(bind.contains("pub fn apply<B: Surface, F: RendererFactory<B>>(&self, __mirvm_app: &mut App<B, F>, app: i32)"));
    assert!(bind.contains("pub fn sub_badge(&self, app: i32)"));
    assert!(bind.contains("self.handle.mount_with(\"wide_view\", &["));
    assert!(bind.contains("pub fn from_token<"));
}

#[test]
fn mircc_cli_flags_version_no_bind_and_inspect_capabilities() {
    let bin = env!("CARGO_BIN_EXE_mircc");

    // 1. `--version` succeeds and prints crate version
    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(ver.status.success());
    let ver_str = String::from_utf8_lossy(&ver.stdout);
    assert!(ver_str.contains("mircc"), "stdout: {ver_str}");

    // 2. Missing value after `--out-mrvm` fails cleanly (non-zero exit)
    let tmp = std::env::temp_dir().join(format!("mircc_cli_test_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let src_path = tmp.join("sample.rs");
    std::fs::write(
        &src_path,
        r#"
            #[model(export)]
            pub struct M { #[observe] pub v: i32 }
            #[compose(export)]
            pub fn panel(m: model!(M)) {
                ui! {
                    Text (capacity: 16, ${ format_args!("{}", m.v()) })
                }
            }
        "#,
    )
    .unwrap();

    let missing_val = Command::new(bin)
        .args(["compile", src_path.to_str().unwrap(), "--out-mrvm"])
        .output()
        .expect("run missing flag");
    assert!(
        !missing_val.status.success(),
        "missing value after --out-mrvm must fail"
    );

    // 3. `--out-mrvm <path>` WITHOUT `--out-bind` only writes `.mrvm` (does NOT silently write `.bind.rs`!)
    let mrvm_out = tmp.join("only.mrvm");
    let implicit_bind = tmp.join("sample.bind.rs");
    let ok_mrvm = Command::new(bin)
        .args([
            "compile",
            src_path.to_str().unwrap(),
            "--out-mrvm",
            mrvm_out.to_str().unwrap(),
        ])
        .output()
        .expect("run compile --out-mrvm");
    assert!(
        ok_mrvm.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok_mrvm.stderr)
    );
    assert!(mrvm_out.exists(), "--out-mrvm must be written");
    assert!(
        !implicit_bind.exists(),
        "--out-mrvm alone must not implicitly create sample.bind.rs"
    );

    // 4. `--out-mirx <path> --no-bind` writes `.mirx` and `inspect` prints readable capability names
    let mirx_out = tmp.join("sample.mirx");
    let ok_mirx = Command::new(bin)
        .args([
            "compile",
            src_path.to_str().unwrap(),
            "--out-mirx",
            mirx_out.to_str().unwrap(),
            "--no-bind",
        ])
        .output()
        .expect("run compile --out-mirx --no-bind");
    assert!(
        ok_mirx.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok_mirx.stderr)
    );
    assert!(mirx_out.exists());

    let insp = Command::new(bin)
        .args(["inspect", mirx_out.to_str().unwrap()])
        .output()
        .expect("run inspect");
    assert!(
        insp.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&insp.stderr)
    );
    let insp_out = String::from_utf8_lossy(&insp.stdout);
    assert!(
        insp_out.contains("UI_TREE") && insp_out.contains("MODELS"),
        "expected readable capabilities in inspect output, got:\n{insp_out}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
