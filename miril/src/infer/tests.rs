use std::collections::BTreeMap;

use mirui_schema::api::SliceCatalog;

use super::*;
use crate::diag::codes::Code;
use crate::hir::VirtualLoader;
use crate::thir::{Expr, ExprKind, Stmt};

fn run_files(root: &str, files: &[(&str, &str)]) -> FrontendOutput {
    let map: BTreeMap<String, String> = files
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let mut loader = VirtualLoader(&map);
    check_source("lib.rs", root, &mut loader, &SliceCatalog(&[]))
}

fn run(src: &str) -> FrontendOutput {
    run_files(src, &[])
}

#[track_caller]
fn ok(src: &str) -> Program {
    let out = run(src);
    match out.program {
        Some(p) => p,
        None => panic!(
            "unexpected errors:\n{}",
            out.diagnostics.render(&out.sources)
        ),
    }
}

#[track_caller]
fn errs(src: &str) -> (Vec<Code>, String) {
    let out = run(src);
    assert!(out.program.is_none(), "expected errors");
    (
        out.diagnostics.codes(),
        out.diagnostics.render(&out.sources),
    )
}

#[track_caller]
fn has(src: &str, code: Code) -> String {
    let (codes, text) = errs(src);
    assert!(
        codes.contains(&code),
        "expected {} in:\n{text}",
        code.as_str()
    );
    text
}

fn konst(p: &Program, name: &str) -> ConstValue {
    p.consts
        .iter()
        .find(|c| c.name == name || c.name.ends_with(&format!("::{name}")))
        .unwrap_or_else(|| panic!("no const {name}"))
        .value
        .clone()
}

// ------------------------------------------------------------ resolution

#[test]
fn resolves_modules_uses_and_globs() {
    let out = run_files(
        r#"
        mod shapes;
        use shapes::Shape::*;
        use shapes::{area, Shape};
        pub fn total() -> i32 { area(Square(2)) + area(Shape::Rect(2, 3)) + crate::shapes::UNIT }
        "#,
        &[(
            "shapes.rs",
            r#"
            pub enum Shape { Square(i32), Rect(i32, i32) }
            pub const UNIT: i32 = 1;
            pub fn area(s: Shape) -> i32 { match s { Shape::Square(a) => a * a, Shape::Rect(w, h) => w * h } }
            "#,
        )],
    );
    assert!(
        out.program.is_some(),
        "{}",
        out.diagnostics.render(&out.sources)
    );
}

#[test]
fn unresolved_names_report_each_once() {
    let (codes, text) = errs("pub fn f() -> i32 { let a = missing_a; let b = missing_b; a + b }");
    assert_eq!(
        codes
            .iter()
            .filter(|c| c.as_str() == codes::UNRESOLVED_NAME.as_str())
            .count(),
        2,
        "{text}"
    );
    // No cascade from `a + b`.
    assert_eq!(codes.len(), 2, "{text}");
}

#[test]
fn associated_items_and_impls() {
    ok(r#"
        pub struct P { x: i32 }
        impl P {
            pub const ORIGIN: P = P { x: 0 };
            pub fn new(x: i32) -> Self { Self { x } }
            pub fn get(&self) -> i32 { self.x }
            pub fn bump(&mut self) { self.x += 1; }
        }
        pub fn f() -> i32 { let mut p = P::new(3); p.bump(); p.get() + P::ORIGIN.x }
    "#);
}

// ------------------------------------------------------------ inference

#[test]
fn literal_typing_follows_expected_type() {
    let p = ok("pub const A: u8 = 255; pub const B: f32 = 1.5; pub const C: i64 = 1 << 40;");
    assert_eq!(konst(&p, "A"), ConstValue::Int(255));
    assert_eq!(konst(&p, "B"), ConstValue::Float(1.5));
    assert_eq!(konst(&p, "C"), ConstValue::Int(1 << 40));
}

#[test]
fn literal_out_of_range_is_an_error() {
    has("pub fn f() -> u8 { 256 }", codes::LITERAL_OUT_OF_RANGE);
}

#[test]
fn mismatch_reports_expected_and_found() {
    let text = has("pub fn f() -> bool { 1 }", codes::TYPE_MISMATCH);
    assert!(text.contains("bool"), "{text}");
}

#[test]
fn multiple_errors_are_all_reported_with_location() {
    let (codes, text) = errs(
        "pub fn a() -> bool { 1 }\npub fn b() -> u8 { 300 }\npub fn c() { let x: i32 = \"s\"; }\n",
    );
    assert!(codes.len() >= 3, "{text}");
    assert!(text.contains("lib.rs:1:"), "{text}");
    assert!(text.contains("lib.rs:2:"), "{text}");
    assert!(text.contains("lib.rs:3:"), "{text}");
    assert!(text.contains("aborting due to"), "{text}");
}

// ------------------------------------------------------------ rejected constructs

#[test]
fn rejected_constructs_have_codes_and_help() {
    let cases: &[(&str, Code)] = &[
        ("pub type A<T> = Option<T>;", codes::GENERICS),
        ("pub struct S<'a> { x: &'a i32 }", codes::REF_IN_STRUCT),
        ("pub fn f(x: &dyn Fn()) {}", codes::DYN_TRAIT),
        (
            "pub fn f<T: Copy>(v: &Vec<T>) -> impl Iterator<Item = T> + '_ { v.iter().copied() }",
            codes::IMPL_TRAIT,
        ),
        ("pub fn f() -> Box<i32> { Box::new(1) }", codes::BOX_RC_CELL),
        ("static mut X: i32 = 0;", codes::STATIC_MUT),
        ("pub struct S { x: &'static mut i32 }", codes::REF_IN_STRUCT),
        ("pub fn f() -> &i32 { &1 }", codes::RETURN_LOCAL_REF),
        (
            "pub fn f(o: Option<i32>) -> Option<i32> { o.map(|x, y| x) }",
            codes::ESCAPING_CLOSURE,
        ),
        ("pub fn f() { unsafe {} }", codes::UNSAFE),
        ("pub fn f() { println!(\"x\"); }", codes::PRINT_MACRO),
        (
            "pub fn f() { let s = \"ab\"; let it = s.chars().map(|c| c); }",
            codes::UNBOUNDED_ITERATOR,
        ),
        ("pub async fn f() {}", codes::ASYNC),
        ("pub fn f() -> i128 { 0 }", codes::I128),
        ("#[derive(Hash2)] pub struct S;", codes::UNSUPPORTED_DERIVE),
        ("pub union U { a: i32 }", codes::UNION),
        ("pub fn f(p: *const i32) {}", codes::RAW_POINTER),
    ];
    for (src, code) in cases {
        let (got, text) = errs(src);
        assert!(
            got.contains(code),
            "`{src}`: expected {} in:\n{text}",
            code.as_str()
        );
        assert!(text.contains("help:"), "`{src}`: no help in:\n{text}");
    }
}

// ------------------------------------------------------------ derives / traits

#[test]
fn derives_expand_to_impls() {
    ok(r#"
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
        pub struct V { a: i32, b: u8 }
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
        pub enum E { #[default] A, B(i32), C { x: u8 } }
        pub fn f() -> bool {
            let v = V { a: 1, b: 2 };
            let w = v;
            let e = E::B(3);
            let s = format!("{:?} {:?}", v, e);
            v == w && v <= w && e > E::A && V::default().a == 0 && !s.is_empty() && v.max(w) == v
        }
    "#);
}

#[test]
fn trait_static_dispatch_and_defaults() {
    ok(r#"
        pub trait Area { fn area(&self) -> i32; fn double(&self) -> i32 { self.area() * 2 } }
        pub struct Sq(i32);
        impl Area for Sq { fn area(&self) -> i32 { self.0 * self.0 } }
        pub fn f() -> i32 { Sq(3).double() }
    "#);
}

#[test]
fn missing_trait_item_is_reported() {
    has(
        "pub trait T { fn a(&self); } pub struct S; impl T for S {}",
        codes::TRAIT_ITEM_MISSING,
    );
}

// ------------------------------------------------------------ normalization

#[test]
fn iterator_chains_and_for_loops_normalize() {
    let p = ok(r#"
        pub fn f(xs: &[i32]) -> i32 {
            let mut t = 0;
            for (i, x) in xs.iter().enumerate() { if i == 1 { continue; } t += *x; }
            for i in (0..4).rev() { t += i; }
            for i in 0..=3 { t += i; }
            let evens: Vec<i32> = xs.iter().filter(|x| **x % 2 == 0).map(|x| x * 10).collect();
            let s: i32 = xs.iter().sum();
            let m = xs.iter().copied().max().unwrap_or(0);
            let pos = xs.iter().position(|x| *x == 3);
            let any = xs.iter().any(|x| *x > 2);
            let c = xs.iter().skip(1).take(2).count();
            let folded = xs.iter().fold(0, |a, x| a + x);
            let k = xs.iter().max_by_key(|x| (**x - 2).abs());
            t + evens.len() as i32 + s + m + pos.unwrap_or(0) as i32 + any as i32 + c as i32 + folded + *k.unwrap_or(&0)
        }
    "#);
    // No iterator value survives: the function body only contains loops.
    let f = p.fn_by_name("f").expect("f");
    let text = format!("{:?}", p.func(f).body.value);
    assert!(text.contains("Loop"));
}

#[test]
fn question_mark_lowers_to_match() {
    ok(r#"
        pub fn half(x: i32) -> Option<i32> { if x % 2 == 0 { Some(x / 2) } else { None } }
        pub fn quarter(x: i32) -> Option<i32> { let h = half(x)?; half(h) }
        pub fn parse(x: i32) -> Result<i32, u8> { if x < 0 { Err(1) } else { Ok(x) } }
        pub fn twice(x: i32) -> Result<i32, u8> { Ok(parse(x)? * 2) }
    "#);
}

#[test]
fn closures_inline_non_escaping() {
    ok(r#"
        pub fn f(o: Option<i32>) -> i32 {
            let k = 3;
            o.map(|v| v + k).unwrap_or_else(|| k) + o.map_or(0, |v| v * 2)
        }
    "#);
}

// ------------------------------------------------------------ const eval

#[test]
fn const_fn_evaluation() {
    let p = ok(r#"
        pub const fn fib(n: u32) -> u32 { let mut a = 0; let mut b = 1; let mut i = 0; while i < n { let t = a + b; a = b; b = t; i += 1; } a }
        pub const F10: u32 = fib(10);
        pub const WRAP: u8 = 200u8.wrapping_add(100);
        pub const TABLE: [u16; 4] = [1, 2, 3, 4];
        pub const LEN: usize = TABLE.len();
        pub const ARR: [i32; LEN] = [0; LEN];
        pub const NEG: i8 = -128;
        pub const MAXF: f32 = f32::MAX;
    "#);
    assert_eq!(konst(&p, "F10"), ConstValue::Int(55));
    assert_eq!(konst(&p, "WRAP"), ConstValue::Int(44));
    assert_eq!(konst(&p, "LEN"), ConstValue::Int(4));
    assert_eq!(konst(&p, "NEG"), ConstValue::Int(-128));
    assert_eq!(konst(&p, "MAXF"), ConstValue::Float(f32::MAX as f64));
}

#[test]
fn const_eval_errors_are_reported() {
    has("pub const X: i32 = 1 / 0;", codes::CONST_EVAL);
    has(
        "pub fn g() -> i32 { 1 } pub const X: i32 = g();",
        codes::NOT_CONST,
    );
}

#[test]
fn reference_operands_in_arithmetic() {
    ok(r#"
        pub fn f(xs: &[i32]) -> i32 {
            let k = 2;
            let a: i32 = xs.iter().map(|x| x * k).sum();
            let mut s = 0;
            for v in xs.iter() { s += v; }
            let c = xs.iter().fold(0, |acc, x| acc + x);
            a + s + c
        }
    "#);
}

#[test]
fn slice_pattern_bindings_are_refs() {
    ok(r#"
        fn first_two(xs: &[i32]) -> i32 { match xs { [] => 0, [a] => *a, [a, b, ..] => a + b } }
        fn classify(n: i32) -> i32 { match n { i32::MIN..=-1 => -1, _ => 3 } }
        pub fn f() -> i32 { first_two(&[1, 2]) + classify(-4) }
    "#);
}

#[test]
fn closure_reference_operands_debug() {
    ok(r#"
        pub fn f() -> i32 {
            let xs = [3, 8, 1];
            let k = 2;
            let a: i32 = xs.iter().map(|x| x * k).filter(|x| *x > 5).sum();
            let mut stepped = 0;
            let arr = [1, 2];
            for (i, x) in arr.iter().enumerate() { stepped += (i as i32) * x; }
            a + stepped
        }
    "#);
}

fn trap_messages(p: &Program, name: &str) -> Vec<Option<Ty>> {
    let f = p.func(p.fn_by_name(name).expect("fn"));
    let mut out = Vec::new();
    fn walk(e: &Expr, out: &mut Vec<Option<Ty>>) {
        if let ExprKind::Trap(_, m) = &e.kind {
            out.push(m.as_ref().map(|m| m.ty.clone()));
        }
        match &e.kind {
            ExprKind::Block(b) => {
                for s in &b.stmts {
                    match s {
                        Stmt::Expr(x) => walk(x, out),
                        Stmt::Let { init: Some(x), .. } => walk(x, out),
                        _ => {}
                    }
                }
                if let Some(t) = &b.tail {
                    walk(t, out);
                }
            }
            ExprKind::If {
                then, otherwise, ..
            } => {
                walk(then, out);
                if let Some(o) = otherwise {
                    walk(o, out);
                }
            }
            ExprKind::Match { arms, .. } => arms.iter().for_each(|a| walk(&a.body, out)),
            _ => {}
        }
    }
    walk(&f.body.value, &mut out);
    out
}

#[test]
fn trap_messages_are_kept() {
    let p = ok(r#"
        pub fn a() -> i32 { panic!("boom") }
        pub fn b(x: i32) -> i32 { panic!("bad {}", x) }
        pub fn c(o: Option<i32>) -> i32 { o.expect("need a value") }
        pub fn d(x: i32) { assert!(x > 0); }
        pub fn e() -> i32 { unreachable!() }
    "#);
    let str_ref = Some(Ty::Ref(false, Box::new(Ty::Str)));
    assert_eq!(trap_messages(&p, "a"), [str_ref.clone()]);
    assert_eq!(trap_messages(&p, "b"), [Some(Ty::String)]);
    assert_eq!(trap_messages(&p, "c"), [str_ref.clone()]);
    assert_eq!(trap_messages(&p, "d"), [str_ref.clone()]);
    assert_eq!(trap_messages(&p, "e"), [str_ref]);
}

#[test]
fn non_exhaustive_matches_are_errors() {
    let cases: &[(&str, &str)] = &[
        (
            "pub fn f(o: Option<i32>) -> i32 { match o { Some(x) => x } }",
            "None",
        ),
        (
            "pub fn f(b: bool) -> i32 { match b { true => 1 } }",
            "false",
        ),
        (
            "pub fn f(n: i32) -> i32 { match n { 0..=9 => 1, 10.. => 2 } }",
            "i32::MIN..=-1",
        ),
        (
            "pub fn f(n: u8) -> i32 { match n { 0 => 1, 2..=255 => 2 } }",
            "`1`",
        ),
        (
            "pub enum E { A, B(i32), C { x: u8 } } pub fn f(e: E) -> i32 { match e { E::A => 0, E::B(_) => 1 } }",
            "E::C { .. }",
        ),
        (
            "pub fn f(t: (bool, bool)) -> i32 { match t { (true, _) => 1, (_, true) => 2 } }",
            "(false, false)",
        ),
        (
            "pub fn f(xs: &[i32]) -> i32 { match xs { [] => 0, [a] => *a } }",
            "&[_, _, ..]",
        ),
        (
            "pub fn f(o: &Option<Result<u8, i32>>) -> i32 { match o { None => 0, Some(Ok(_)) => 1 } }",
            "&Some(Err(_))",
        ),
        (
            "pub fn f(c: char) -> i32 { match c { 'a'..='z' => 1 } }",
            "'\\0'",
        ),
        (
            "pub fn f(o: Option<i32>) -> i32 { match o { Some(x) if x > 0 => x, None => 0 } }",
            "Some(_)",
        ),
    ];
    for (src, witness) in cases {
        let text = has(src, codes::NON_EXHAUSTIVE);
        assert!(
            text.contains(witness),
            "`{src}`: expected witness {witness} in:\n{text}"
        );
    }
}

#[test]
fn exhaustive_matches_pass() {
    ok(r#"
        pub enum E { A, B(i32), C { x: u8 } }
        pub fn f(e: &E, n: u8, b: (bool, Option<i8>), xs: &[i32], c: char) -> i32 {
            let a = match e { E::A => 0, E::B(v) => *v, E::C { x } => *x as i32 };
            let k = match n { 0 => 0, 1..=254 => 1, 255 => 2 };
            let t = match b { (true, _) => 0, (false, None) => 1, (false, Some(i8::MIN..=-1)) => 2, (false, Some(0..)) => 3 };
            let s = match xs { [] => 0, [x] => *x, [x, .., y] => x + y };
            let ch = match c { '\0'..='\u{D7FF}' => 0, '\u{E000}'..='\u{10FFFF}' => 1 };
            let arr = match [1, 2] { [a, b] => a + b };
            a + k + t + s + ch + arr
        }
    "#);
}

#[test]
fn rejected_generics_do_not_cascade() {
    let (codes, text) = errs(
        "pub type G<T> = Option<T>; pub type S<const N: usize> = [i32; N]; pub fn f(x: G<i32>, y: S<2>) {}",
    );
    assert_eq!(codes, [codes::GENERICS, codes::GENERICS], "{text}");
}

#[test]
fn open_ranges_and_zip_adapters() {
    ok(r#"
        pub fn f(xs: &[i32]) -> i32 {
            let a: i32 = (1..).take(4).sum();
            let b = (0..).zip(xs.iter()).map(|(i, x)| i * x).sum::<i32>();
            let mut c = 0;
            for (x, y) in xs.iter().zip(xs.iter().skip(1).filter(|v| **v > 1)) { c += x * y; }
            let first = (5..).find(|n| n % 7 == 0).unwrap_or(0);
            a + b + c + first
        }
    "#);
    has(
        "pub fn f() { for i in (0..).rev() { let _ = i; } }",
        codes::UNSUPPORTED_ITER_ADAPTER,
    );
}

#[test]
fn signed_hex_formats_at_own_width() {
    let p = ok(r#"pub fn f(x: i8) -> String { format!("{:x}", x) }"#);
    let text = format!("{:?}", p.func(p.fn_by_name("f").expect("f")).body.value);
    assert!(text.contains("fmt::u32"), "{text}");
    assert!(text.contains("Int(U8)"), "{text}");
}

#[test]
fn role_code_names_stay_unchecked_until_used() {
    // Imports used only by role declarations, `#[mirui::event]` handlers and
    // `model!` fields stay unchecked until a typed body references them.
    ok(r#"
        use mirui::ui::widgets::Text;
        use crate::host::Audio;
        use super::*;
        #[model]
        pub struct Child { pub n: i32 }
        #[model]
        pub struct Parent { pub v: i32, pub kid: model!(owned Child) }
        #[model]
        impl Parent {
            pub fn new() -> Self { Self { v: 0, kid: Child { n: 1 }.into() } }
            pub fn bump(&mut self) { self.v += self.kid.n; }
        }
        #[mirui::event]
        fn tapped(p: model!(Parent), t: event!(Tap)) { p.bump(); }
    "#);
    let text = has(
        "use mirui::ui::widgets::Text;\npub fn f() -> i32 { Text::width() }",
        codes::UNRESOLVED_NAME,
    );
    assert!(
        text.contains("`mirui::ui::widgets::Text` is imported, but no API description provides it"),
        "{text}"
    );
    has(
        "use crate::util::helper;\npub fn f() { helper(); }",
        codes::UNRESOLVED_NAME,
    );
    has("mod util {}\nuse util::helper;", codes::UNRESOLVED_IMPORT);
    has(
        "pub struct S;\npub struct M { s: model!(S) }",
        codes::UNKNOWN_TYPE,
    );
}

#[test]
fn derive_errors_point_at_the_derive() {
    let (codes, text) = errs("pub struct A;\n#[derive(Debug)]\npub struct B { a: A }");
    assert_eq!(codes, [codes::BAD_OPERANDS], "{text}");
    assert!(text.contains(":2:10:"), "{text}");
}

#[test]
fn cfg_test_modules_and_items_are_skipped_by_front_end() {
    ok(r#"
        pub struct Data {
            pub value: i32,
            #[cfg(test)]
            pub host_only: mirui::ecs::World,
        }

        pub enum Mode {
            Run,
            #[cfg(test)]
            Debug(mirui::app::App),
        }

        pub fn compute(d: Data, m: Mode) -> i32 {
            #[cfg(test)]
            let _ = mirui::app::App::headless(8, 8);
            #[cfg(test)]
            host_only_macro!(1, 2, 3);
            #[cfg(test)]
            {
                let _ = mirui::ecs::World::new();
            }
            match m {
                Mode::Run => d.value + 1,
                #[cfg(test)]
                Mode::Debug(_) => 0,
            }
        }

        #[cfg(test)]
        mod tests {
            use mirui::app::App;
            use mirui::ecs::World;

            #[test]
            fn uses_host_types() {
                let mut app = App::headless(16, 16);
                let _w: &World = &app.world;
                app.step();
            }
        }

        mod inner_cfg {
            #![cfg(test)]
            fn host_only() {
                let _ = mirui::app::App::headless(4, 4);
            }
        }
    "#);

    ok(r#"
        #![cfg(test)]
        use mirui::app::App;
        fn whole_test_file() {
            let _ = App::headless(10, 10);
        }
    "#);
}

#[test]
fn large_byte_string_and_include_bytes_lower_in_milliseconds() {
    struct BytesLoader(Vec<u8>);
    impl crate::hir::SourceLoader for BytesLoader {
        fn load_submodule(&mut self, _: &str, _: &str) -> Option<(String, String)> {
            None
        }
        fn load_file(&mut self, _: &str, rel: &str) -> Option<Vec<u8>> {
            (rel == "blob64k.bin").then(|| self.0.clone())
        }
    }

    const N: usize = 64 * 1024;
    let payload: Vec<u8> = (0..N).map(|i| (i & 0xff) as u8).collect();
    let literal_64k = "a".repeat(N);
    let src = format!(
        r#"
        const BIG: &[u8] = include_bytes!("blob64k.bin");
        const FIXED: &[u8; {N}] = include_bytes!("blob64k.bin");
        const LIT: &[u8] = b"{literal_64k}";
        const EMPTY: &[u8] = b"";
        const LEN: usize = BIG.len();
        const FIXED_LEN: usize = FIXED.len();
        const LIT_LEN: usize = LIT.len();
        const EMPTY_LEN: usize = EMPTY.len();
        const FIRST: u8 = BIG[0];
        const MID: u8 = BIG[259];
        const LAST: u8 = BIG[65535];
        const SUB: &[u8] = &BIG[10..20];
        const SUB_LEN: usize = SUB.len();
        const SUB_0: u8 = SUB[0];

        pub fn probe() -> usize {{
            let s: &[u8] = include_bytes!("blob64k.bin");
            s.len() + BIG.len() + LIT.len() + EMPTY.len()
        }}
        "#
    );

    let start = std::time::Instant::now();
    let mut loader = BytesLoader(payload);
    let out = check_source("lib.rs", &src, &mut loader, &SliceCatalog(&[]));
    let elapsed = start.elapsed();
    let p = out
        .program
        .unwrap_or_else(|| panic!("{}", out.diagnostics.render(&out.sources)));
    assert_eq!(konst(&p, "LEN"), ConstValue::Int(N as i128));
    assert_eq!(konst(&p, "FIXED_LEN"), ConstValue::Int(N as i128));
    assert_eq!(konst(&p, "LIT_LEN"), ConstValue::Int(N as i128));
    assert_eq!(konst(&p, "EMPTY_LEN"), ConstValue::Int(0));
    assert_eq!(konst(&p, "FIRST"), ConstValue::Int(0));
    assert_eq!(konst(&p, "MID"), ConstValue::Int(3));
    assert_eq!(konst(&p, "LAST"), ConstValue::Int(255));
    assert_eq!(konst(&p, "SUB_LEN"), ConstValue::Int(10));
    assert_eq!(konst(&p, "SUB_0"), ConstValue::Int(10));
    assert!(
        elapsed.as_secs() < 2,
        "64 KiB byte_string took too long: {elapsed:?}"
    );
}

#[test]
fn by_design_rejections_emit_actionable_help() {
    let cases: &[(&str, Code, &str)] = &[
        (
            "pub struct S<'a> { x: &'a i32 }",
            codes::REF_IN_STRUCT,
            "store the value itself",
        ),
        (
            "pub fn f(o: Option<i32>) { if (let Some(x) = o) || false { let _ = x; } }",
            codes::LET_CHAIN,
            "nest the conditions",
        ),
        (
            "pub fn f() { let _ = unknown_macro!(1, 2); }",
            codes::UNSUPPORTED_EXPR,
            "macro_rules!",
        ),
        (
            "static S: i32 = 7; const C: i32 = S;",
            codes::CONST_EVAL,
            "declare the item as `const` instead of `static`",
        ),
        (
            "pub fn f() { for x in 42i32 { let _ = x; } }",
            codes::UNSUPPORTED_ITER_ADAPTER,
            "write the loop explicitly",
        ),
        (
            "pub fn f() { let _ = [1i32, 2].iter().collect(); }",
            codes::TYPE_ANNOTATIONS_NEEDED,
            ".collect::<Vec<_>>()",
        ),
        (
            "pub fn f() { let s = \"ab\"; let _it = s.chars().map(|c| c); }",
            codes::UNBOUNDED_ITERATOR,
            "consume the iterator chain",
        ),
    ];
    for (src, code, help_fragment) in cases {
        let (got, text) = errs(src);
        assert!(
            got.contains(code),
            "`{src}`: expected {} in:\n{text}",
            code.as_str()
        );
        assert!(
            text.contains("help:") && text.contains(help_fragment),
            "`{src}`: expected help containing `{help_fragment}` in:\n{text}"
        );
    }
    // Single M0311 diagnostic (no duplicate iterator error) for a kept chain
    // over an unsupported source.
    let (got, text) = errs("pub fn f() { let s = \"ab\"; let _it = s.chars().map(|c| c); }");
    assert_eq!(
        got.iter()
            .filter(|c| **c == codes::UNBOUNDED_ITERATOR)
            .count(),
        1,
        "expected a single M0311 diagnostic, got:\n{text}"
    );
}
