//! End-to-end verification of single-parse compilation, cleaned-up sandbox
//! subset gating, `macro_rules!` expansion, and `impl Trait` / function lifetimes.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use mircc::{CompileError, Compiler};
use miril::hir::SourceLoader;
use miril::infer::check_source_with_file_check;
use mirui::app::App;
use mirui::core::reactive::flush_signal_dirty;
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

fn load_module(bytes: Vec<u8>) -> Rc<mirvm::Module> {
    Rc::new(mirvm::Module::from_mrvm(bytes).expect("decode MRVM"))
}

fn call_fn(
    world: &mut mirui::ecs::World,
    module_id: mirvm::ModuleId,
    name: &str,
    args: &[Val],
) -> Val {
    VmRuntime::call_named(world, module_id, name, args)
        .unwrap_or_else(|e| panic!("VM call `{name}` failed: {e:?}"))
}

fn text_of(world: &mirui::ecs::World, id: &str) -> Option<String> {
    let entity = world.resource::<IdMap>()?.get(id)?;
    world
        .get::<Text>(entity)
        .map(|t| t.resolve(None).into_owned())
}

#[test]
fn macro_rules_items_models_composes_and_exprs_parity() {
    let src = r#"
        macro_rules! make_consts {
            ($($name:ident = $val:expr),+ $(,)?) => {
                $(pub const $name: i32 = $val;)+
            };
        }

        macro_rules! make_adder {
            ($fn_name:ident, $delta:expr) => {
                pub fn $fn_name(x: i32) -> i32 {
                    x + $delta
                }
            };
        }

        macro_rules! scaled_sum {
            ($a:expr, $scale:expr) => {
                $a * $scale
            };
        }

        macro_rules! define_counter {
            ($ty:ident, $init:expr) => {
                #[model(export)]
                pub struct $ty {
                    #[observe]
                    pub count: i32,
                }

                #[model]
                impl $ty {
                    pub fn new() -> Self {
                        Self { count: $init }
                    }

                    pub fn inc(&mut self) {
                        self.count += 1;
                    }
                }
            };
        }

        macro_rules! define_badge {
            ($fn_name:ident, $prefix:expr) => {
                #[compose(export)]
                pub fn $fn_name(state: model!(Counter)) {
                    ui! {
                        Column () {
                            Text (
                                id: "macro_label",
                                capacity: 32,
                                ${ format_args!("{}: {}", $prefix, state.count()) }
                            )
                        }
                    }
                }
            };
        }

        make_consts!(BASE = 7, BONUS = 3);
        make_adder!(add_base, BASE + BONUS);
        define_counter!(Counter, 5);
        define_badge!(hero, "Score");

        pub fn probe(x: i32) -> i32 {
            // Tests precedence preservation: (x + 2) * 10, not x + (2 * 10).
            add_base(scaled_sum!(x + 2, 10))
        }
    "#;

    let out = Compiler::new()
        .with_module_name("macro_demo")
        .compile_str(src)
        .expect("compile macro_rules! module");

    assert_eq!(out.summary.module_name, "macro_demo");
    assert_eq!(out.summary.models.len(), 1);
    assert_eq!(out.summary.models[0].name, "Counter");
    assert_eq!(out.summary.composes.len(), 1);
    assert_eq!(out.summary.composes[0].name, "hero");

    let module = load_module(out.mrvm_bytes);
    let mut app = App::headless(200, 100);
    let root = app.spawn_root().id();
    let mid = VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate");
    VmRuntime::mount(&mut app.world, root, mid, "hero", &[]).expect("mount hero");
    app.step();

    // Native parity: add_base((4 + 2) * 10) = 60 + (7 + 3) = 70.
    assert_eq!(
        call_fn(&mut app.world, mid, "probe", &[Val::i32(4)]),
        Val::i32(70)
    );
    assert_eq!(
        text_of(&app.world, "macro_label").as_deref(),
        Some("Score: 5")
    );

    // Mutate macro-generated #[model] and verify reactive update in macro-generated #[compose].
    let inc_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "inc")
        .expect("inc method")
        .fn_idx;
    VmRuntime::call(&mut app.world, mid, FnId(inc_idx), &[]).expect("inc");
    flush_signal_dirty(&mut app.world);
    app.step();
    assert_eq!(
        text_of(&app.world, "macro_label").as_deref(),
        Some("Score: 6")
    );

    // macro_rules! must not be able to smuggle unsafe past the sandbox gate.
    let smuggled = r#"
        macro_rules! sneak {
            () => {
                pub fn bad() { unsafe { let _ = 1; } }
            };
        }
        sneak!();
    "#;
    let err = Compiler::new()
        .compile_str(smuggled)
        .expect_err("macro_rules! smuggling unsafe must be denied");
    assert!(
        matches!(
            err,
            CompileError::Denylist {
                feature: "unsafe block",
                ..
            }
        ),
        "expected Denylist for macro-expanded unsafe, got: {err}"
    );
}

#[test]
fn impl_trait_args_returns_and_fn_lifetimes_parity() {
    let src = r#"
        pub struct Filter {
            pub min: i32,
        }

        impl Filter {
            pub fn first_gt<'a>(&self, xs: &'a [i32]) -> Option<&'a i32> {
                for x in xs {
                    if *x > self.min {
                        return Some(x);
                    }
                }
                None
            }
        }

        fn apply_twice(x: i32, f: impl Fn(i32) -> i32) -> i32 {
            f(f(x))
        }

        fn greet_len(name: impl Into<String>) -> i32 {
            let s: String = name.into();
            s.len() as i32
        }

        fn positives<'a>(xs: &'a [i32]) -> impl Iterator<Item = i32> + 'a {
            xs.iter().copied().filter(|x| *x > 0)
        }

        pub fn probe() -> i32 {
            let nums = [-3, 0, 4, -1, 6, 10];
            let sum_pos: i32 = positives(&nums).sum(); // 4 + 6 + 10 = 20
            let doubled = apply_twice(3, |n| n * 2 + 1); // f(3)=7, f(7)=15
            let filter = Filter { min: 5 };
            let first = match filter.first_gt(&nums) {
                Some(v) => *v, // 6
                None => 0,
            };
            let len = greet_len("mirui"); // 5
            sum_pos + doubled + first + len // 20 + 15 + 6 + 5 = 46
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile impl Trait + fn lifetimes");
    let module = load_module(out.mrvm_bytes);
    let mut app = App::headless(100, 100);
    let mid = VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate");
    assert_eq!(call_fn(&mut app.world, mid, "probe", &[]), Val::i32(46));
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn multifile_compile_sources_and_compile_file_source_files_and_denylist() {
    let root_src = r#"
        mod math;
        mod nested;

        #[cfg(test)]
        mod missing_test_only;

        #[cfg(test)]
        mod inline_tests {
            pub unsafe fn ok_in_test(_p: *const u8) {}
        }

        pub fn run(x: i32) -> i32 {
            math::add_one(nested::double(x))
        }
    "#;
    let mut subs = BTreeMap::new();
    subs.insert(
        "math.rs".to_string(),
        r#"
            #[cfg(test)]
            mod tests {
                static ALLOWED_IN_TEST: i32 = 1;
            }
            pub fn add_one(x: i32) -> i32 { x + 1 }
        "#
        .to_string(),
    );
    subs.insert(
        "nested/mod.rs".to_string(),
        "pub fn double(x: i32) -> i32 { x * 2 }".to_string(),
    );

    // 1. compile_sources populates source_files accurately (no `<prelude>`).
    let out = Compiler::new()
        .with_module_name("virtual_app")
        .compile_sources(root_src, &subs)
        .expect("compile virtual sources");
    assert_eq!(out.summary.module_name, "virtual_app");
    assert_eq!(
        out.summary.source_files,
        vec![
            "lib.rs".to_string(),
            "math.rs".to_string(),
            "nested/mod.rs".to_string()
        ]
    );
    let module = load_module(out.mrvm_bytes);
    let mut app = App::headless(64, 64);
    let mid = VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate");
    assert_eq!(
        call_fn(&mut app.world, mid, "run", &[Val::i32(5)]),
        Val::i32(11)
    );

    // 2. compile_file populates disk source_files and preserves root_name default & override.
    let dir = TempDir(std::env::temp_dir().join(format!(
        "mircc_single_parse_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    )));
    std::fs::create_dir_all(dir.0.join("nested")).expect("mkdir");
    let entry_path = dir.0.join("entry.rs");
    let math_path = dir.0.join("math.rs");
    let nested_path = dir.0.join("nested/mod.rs");
    std::fs::write(&entry_path, root_src).expect("write entry");
    std::fs::write(&math_path, &subs["math.rs"]).expect("write math");
    std::fs::write(&nested_path, &subs["nested/mod.rs"]).expect("write nested");

    let file_out = Compiler::new()
        .compile_file(&entry_path)
        .expect("compile_file");
    assert_eq!(file_out.summary.module_name, "entry");
    assert_eq!(
        file_out.summary.source_files,
        vec![
            entry_path.display().to_string(),
            math_path.display().to_string(),
            nested_path.display().to_string(),
        ]
    );
    let override_out = Compiler::new()
        .with_module_name("renamed")
        .compile_file(&entry_path)
        .expect("compile_file with override");
    assert_eq!(override_out.summary.module_name, "renamed");

    // 3. Sandbox violations are rejected with Denylist + file:line:col in both root and submodules.
    let violations: &[(&str, &str)] = &[
        ("unsafe block", "pub fn f() { unsafe { let _ = 1; } }"),
        ("unsafe fn", "pub unsafe fn f() {}"),
        ("unsafe impl", "pub struct S; unsafe impl S {}"),
        ("unsafe trait", "pub unsafe trait T {}"),
        ("raw pointer", "pub fn f(_p: *const u8) {}"),
        ("bare fn pointer", "pub fn f(_cb: fn(i32) -> i32) {}"),
        ("dyn Trait object", "pub fn f(_x: &dyn core::fmt::Debug) {}"),
        ("extern FFI block", r#"extern "C" { fn ext(); }"#),
        ("extern ABI function", r#"pub extern "C" fn f() {}"#),
        ("static item", "static S: i32 = 1;"),
        ("union item", "union U { a: i32, b: u32 }"),
        ("async fn", "pub async fn f() {}"),
        ("async closure", "pub fn f() { let _c = async || 1; }"),
        ("async block", "pub fn f() { let _b = async { 1 }; }"),
        (".await expression", "pub fn f(x: i32) { let _ = x.await; }"),
        ("ecs::World", "pub fn f(_w: &mut mirui::ecs::World) {}"),
        ("ecs::World", "use mirui::ecs::World; pub fn f() {}"),
        ("ecs::*", "use mirui::ecs::*; pub fn f() {}"),
        (
            "explicit lifetime parameter",
            "pub struct Borrowed<'a> { pub s: &'a str }",
        ),
        (
            "explicit lifetime parameter",
            "pub enum BorrowedE<'a> { A(&'a str) }",
        ),
        (
            "explicit lifetime parameter",
            "pub type BorrowedT<'a> = &'a str;",
        ),
        ("generic model", "#[model] pub struct Bad<T> { pub x: T }"),
    ];

    for &(expected_feature, snippet) in violations {
        // Root violation
        let err = Compiler::new()
            .check_str(snippet)
            .expect_err(&format!("expected root denylist for `{expected_feature}`"));
        let diagnostics = err.structured_diagnostics();
        let d = &diagnostics[0];
        assert_eq!(d.file, "lib.rs");
        assert_eq!(d.line, 1);
        assert!(d.col > 0);
        assert!(
            err.to_string()
                .contains(&format!("{}:{}:{}", d.file, d.line, d.col))
        );
        match err {
            CompileError::Denylist {
                file,
                line,
                col,
                feature,
                ..
            } => {
                assert_eq!((file, line, col), (d.file.clone(), d.line, d.col));
                assert_eq!(feature, expected_feature, "root snippet: {snippet}");
            }
            other => panic!("expected Denylist for `{expected_feature}`, got: {other}"),
        }

        // Submodule violation
        let mut bad_subs = BTreeMap::new();
        bad_subs.insert("bad_sub.rs".to_string(), format!("\n{snippet}\n"));
        let err = Compiler::new()
            .compile_sources("mod bad_sub;", &bad_subs)
            .expect_err(&format!(
                "expected submodule denylist for `{expected_feature}`"
            ));
        let diagnostics = err.structured_diagnostics();
        let d = &diagnostics[0];
        assert_eq!(d.file, "bad_sub.rs");
        assert_eq!(d.line, 2);
        assert!(d.col > 0);
        assert!(
            err.to_string()
                .contains(&format!("{}:{}:{}", d.file, d.line, d.col))
        );
        match err {
            CompileError::Denylist {
                file,
                line,
                col,
                feature,
                ..
            } => {
                assert_eq!((file, line, col), (d.file.clone(), d.line, d.col));
                assert_eq!(feature, expected_feature, "sub snippet: {snippet}");
            }
            other => {
                panic!("expected Denylist in submodule for `{expected_feature}`, got: {other}")
            }
        }
    }
}

struct CountingLoader {
    files: BTreeMap<String, String>,
    load_counts: BTreeMap<String, usize>,
}

impl SourceLoader for CountingLoader {
    fn load_submodule(&mut self, _parent_file: &str, name: &str) -> Option<(String, String)> {
        for key in [format!("{name}.rs"), format!("{name}/mod.rs")] {
            if let Some(text) = self.files.get(&key) {
                *self.load_counts.entry(key.clone()).or_default() += 1;
                return Some((key, text.clone()));
            }
        }
        None
    }
}

#[test]
fn single_parse_loads_and_checks_each_file_strictly_once() {
    let root = r#"
        mod alpha;
        mod beta;
        mod inline_mod {
            mod delta;
            pub fn call_delta() -> i32 { delta::val() }
        }

        #[component]
        pub struct Speed(pub Fixed);

        #[animate(component = Pulse)]
        fn step_pulse(value: motion!(), speed: component!(mut Speed)) {
            speed.0 = value;
        }

        pub fn total() -> i32 {
            alpha::sum() + beta::val() + inline_mod::call_delta()
        }
    "#;
    let mut files = BTreeMap::new();
    files.insert(
        "alpha.rs".to_string(),
        "mod gamma;\npub fn sum() -> i32 { gamma::val() + 10 }".to_string(),
    );
    files.insert(
        "beta.rs".to_string(),
        "pub fn val() -> i32 { 20 }".to_string(),
    );
    files.insert(
        "gamma.rs".to_string(),
        "pub fn val() -> i32 { 3 }".to_string(),
    );
    files.insert(
        "delta.rs".to_string(),
        "pub fn val() -> i32 { 4 }".to_string(),
    );

    let mut loader = CountingLoader {
        files,
        load_counts: BTreeMap::new(),
    };
    let apis = mircc::frontend::catalog_apis(&[]);
    let catalog = mirui_schema::api::SliceCatalog(&apis);
    let mut checked_counts: BTreeMap<String, usize> = BTreeMap::new();

    let out =
        check_source_with_file_check("lib.rs", root, &mut loader, &catalog, |file, parsed| {
            *checked_counts.entry(file.to_string()).or_default() += 1;
            mircc::subset::check_file_subset(file, parsed)
        })
        .expect("subset check passed");

    assert!(
        !out.diagnostics.has_errors(),
        "unexpected diagnostics:\n{}",
        out.diagnostics.render(&out.sources)
    );
    assert!(out.program.is_some());

    // Every external submodule was read from SourceLoader strictly once (even with #[animate]).
    for sub in ["alpha.rs", "beta.rs", "gamma.rs", "delta.rs"] {
        assert_eq!(
            loader.load_counts.get(sub).copied().unwrap_or(0),
            1,
            "submodule `{sub}` should be loaded strictly once"
        );
    }

    // Every source file (root + 4 submodules) was parsed and subset-checked strictly once.
    for file in ["lib.rs", "alpha.rs", "beta.rs", "gamma.rs", "delta.rs"] {
        assert_eq!(
            checked_counts.get(file).copied().unwrap_or(0),
            1,
            "file `{file}` should be parsed and checked strictly once"
        );
    }
    assert_eq!(checked_counts.len(), 5);
}
