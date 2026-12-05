//! Programs `mircc` used to accept while the VM computed a different result.
//!
//! Each case now either fails to compile with a `help:` line, or runs on the VM
//! with the same result as the native build of the same source.

mod support;

use support::conformance::{Dual, compile};

fn rejection(source: &str) -> String {
    match compile(source) {
        Ok(_) => panic!("accepted:\n{source}"),
        Err(error) => error.to_string(),
    }
}

/// Wrap `body` as `fn probe() -> i32`, called from a button in a module.
fn probe(items: &str, body: &str) -> String {
    format!(
        r#"
{items}

fn probe() -> i32 {{
    {body}
}}

#[model(export)]
pub struct P {{
    #[observe]
    pub v: i32,
}}

#[model]
impl P {{
    pub fn new() -> Self {{
        Self {{ v: 0 }}
    }}
    pub fn run(&mut self) {{
        self.v = probe();
    }}
}}

#[compose(export)]
pub fn panel(m: model!(P)) -> Entity {{
    ui! {{
        Column {{
            Text (id: "out", "{{}}", m.v())
            Button (id: "go", "go") on Tap {{ m.run(); }}
        }}
    }}
}}
"#
    )
}

fn assert_rejected(items: &str, body: &str, expected: &[&str]) {
    let message = rejection(&probe(items, body));
    for part in expected {
        assert!(
            message.contains(part),
            "{body}\nexpected `{part}` in: {message}"
        );
    }
    assert!(message.contains("help:"), "{body}\nno help in: {message}");
}

#[test]
fn float_types_and_literals_are_rejected_with_a_fixed_alternative() {
    for (items, body) in [
        ("", "let x: f32 = 1.5; x as i32"),
        ("", "let x = 1.5f32; x as i32"),
        ("", "let a = 7; ((a as f32) / 2.0) as i32"),
        ("", "let a = 7; (a as f64) as i32"),
        ("const G: f32 = 9.81;", "G as i32"),
        ("", "let x = 0.001; 1"),
        ("", "(-1.5f32) as i32"),
        ("fn half(x: f64) -> f64 { x / 2.0 }", "1"),
    ] {
        assert_rejected(items, body, &["Fixed"]);
    }
}

#[test]
fn float_literals_in_fixed_constructors_and_attributes_stay_accepted() {
    compile(&probe("", "let x = Fixed::from_f32(1.5) * 2; x.to_int()"))
        .expect("Fixed::from_f32 literal");
    compile(
        r#"
#[compose(export)]
pub fn panel() -> Entity {
    ui! { View (grow: 1.5, scale: 0.5) {} }
}
"#,
    )
    .expect("attribute literal");
}

#[test]
fn wide_integers_are_rejected() {
    for (items, body) in [
        ("", "let x: i64 = 5; x as i32"),
        ("", "let x = 5u64; x as i32"),
        ("", "let a = 5; (a as i64) as i32"),
        ("", "let x: i128 = 1; 1"),
        ("fn wide() -> u64 { 1 }", "1"),
    ] {
        assert_rejected(items, body, &["`i32` or `u32`"]);
    }
}

#[test]
fn narrow_integer_arithmetic_is_rejected() {
    for body in [
        "let a: u8 = 250; let b = a + 10; b as i32",
        "let a = 255u8; a.wrapping_add(1) as i32",
        "let a = 0x80u8; (a << 1) as i32",
        "let mut a: i8 = 100; a += 100; a as i32",
        "let a: u16 = 1; (!a) as i32",
        "let a: i16 = 5; (-a) as i32",
        "let a: u8 = 3; a.saturating_add(1) as i32",
    ] {
        assert_rejected("", body, &["32 bits", "as "]);
    }
    let message = rejection(&probe("", "let a: u8 = 300; a as i32"));
    assert!(message.contains("out of range for `u8`"), "{message}");
}

#[test]
fn narrow_integers_without_arithmetic_stay_accepted() {
    compile(&probe(
        "",
        "let a: u8 = 200; let b: i8 = -5; let c = a.max(3) & 0x0f; (c as i32) + (b as i32)",
    ))
    .expect("narrow values without arithmetic");
}

#[test]
fn impl_blocks_without_model_are_rejected() {
    for (items, expected) in [
        (
            "pub enum Dir { L, R }\nimpl Dir { fn flip(self) -> Dir { Dir::R } }",
            "free function",
        ),
        ("struct K;\nimpl K { const N: i32 = 3; }", "free function"),
        (
            "#[derive(Clone, Copy)]\npub struct Cfg { a: i32 }\nimpl Default for Cfg { fn default() -> Self { Cfg { a: 1 } } }",
            "free function",
        ),
    ] {
        assert_rejected(items, "1", &[expected]);
    }
    // The shape `mirui` itself generates for models stays accepted.
    compile(&probe(
        "impl Default for P { fn default() -> Self { Self::new() } }",
        "1",
    ))
    .expect("Default via new");
}

#[test]
fn model_change_needs_the_typed_pipeline() {
    let source = "pub enum C { A }\n#[model(change = C)]\npub struct S { #[observe] pub n: i32 }\n#[model]\nimpl S { pub fn new() -> Self { Self { n: 0 } } }";
    let message = rejection(source);
    assert!(
        message.contains("needs the typed pipeline"),
        "{source}\n{message}"
    );
}

#[test]
fn persisted_fields_without_an_archive_codec_are_rejected() {
    for (field, ty) in [
        ("pub f: Fixed", "Fixed"),
        ("pub c: Mode", "Mode"),
        ("pub o: Option<Mode>", "Mode"),
    ] {
        let source = format!(
            "#[derive(Clone, Copy, PartialEq)]\npub enum Mode {{ A, B }}\n#[model(persistence(key = \"s\"))]\npub struct S {{ #[persist] {field} }}"
        );
        let message = rejection(&source);
        assert!(
            message.contains(&format!("`{ty}: PersistValue` is not satisfied")),
            "{source}\n{message}"
        );
    }
    compile("#[model(persistence(key = \"s\"))]\npub struct S { #[persist] pub n: i32 }\n#[model]\nimpl S { pub fn new() -> Self { Self { n: 0 } } }")
        .expect("a persisted i32");
}

#[test]
fn explicit_discriminants_other_than_the_index_are_rejected() {
    assert_rejected(
        "pub enum Code { A = 10, B = 20 }",
        "Code::B as i32",
        &["match"],
    );
    compile(&probe(
        "#[derive(Clone, Copy)]\npub enum Code { A = 0, B = 1 }",
        "Code::B as i32",
    ))
    .expect("discriminants equal to the index");
}

#[test]
fn constant_out_of_bounds_index_is_rejected() {
    assert_rejected(
        "const T: [i32; 3] = [10, 20, 30];",
        "T[5]",
        &["out of bounds"],
    );
    assert_rejected(
        "const T: [i32; 3] = [10, 20, 30];\nconst I: usize = 3;",
        "T[I]",
        &["out of bounds"],
    );
}

#[test]
fn failing_const_evaluation_is_reported_at_the_const() {
    let message = rejection(&probe("fn f() -> i32 { 1 }\nconst X: i32 = f();", "X"));
    assert!(message.contains("const `X`"), "{message}");
    assert!(message.contains("help:"), "{message}");
}

#[test]
fn tuple_patterns_that_would_drop_elements_are_rejected() {
    assert_rejected(
        "",
        "let ((a, b), c) = ((1, 2), 3); a + b + c",
        &["tuple element pattern"],
    );
}

#[test]
fn string_arithmetic_and_ordering_are_rejected() {
    assert_rejected(
        "",
        "let s = String::from(\"a\") + \"b\"; s.len() as i32",
        &["format!"],
    );
    assert_rejected("", "if \"a\" < \"b\" { 1 } else { 0 }", &["`==`"]);
}

#[test]
fn construction_handlers_reject_statements_beside_ui() {
    let message = rejection(
        r#"
#[model(export)]
pub struct S { #[observe] pub n: i32 }
#[model]
impl S {
    pub fn new() -> Self { Self { n: 0 } }
    pub fn bump(&mut self) { self.n += 1; }
}
#[compose(export)]
pub fn panel(s: model!(S)) -> Entity {
    ui! {
        LazyList (items: 3_u32, item_extent: 20) on CreateCell(|cell| {
            s.bump();
            ui! { Text ("row") }
        })
    }
}
"#,
    );
    assert!(message.contains("would not run"), "{message}");
    assert!(message.contains("help:"), "{message}");
}

#[test]
fn compose_bodies_reject_statements_that_are_not_lets() {
    let message = rejection(
        r#"
#[model(export)]
pub struct S { #[observe] pub n: i32 }
#[model]
impl S {
    pub fn new() -> Self { Self { n: 0 } }
    pub fn bump(&mut self) { self.n += 1; }
}
#[compose(export)]
pub fn panel(s: model!(S)) -> Entity {
    s.bump();
    ui! { Text ("x") }
}
"#,
    );
    assert!(message.contains("would not run"), "{message}");
}

// --- runtime parity -------------------------------------------------------

macro_rules! parity_probe {
    ($name:ident, $expected:expr, { $($items:tt)* }) => {
        mod $name {
            crate::dual_module!(module {
                $($items)*

                #[model(export)]
                pub struct P {
                    #[observe]
                    pub v: i32,
                }

                #[model]
                impl P {
                    pub fn new() -> Self {
                        Self { v: 0 }
                    }
                    pub fn run(&mut self) {
                        self.v = probe();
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
            fn matches_native() {
                let mut dual = super::Dual::new(module::SOURCE, "panel", (160, 80), |app, root| {
                    let model = app.add_model(module::P::new()).finish();
                    app.compose(root, module::panel(model));
                });
                dual.tap("go");
                assert_eq!(dual.same_text("out"), $expected.to_string());
            }
        }
    };
}

parity_probe!(cast_to_u8_truncates, 44, {
    fn probe() -> i32 {
        let a = 300;
        (a as u8) as i32
    }
});

parity_probe!(cast_to_i8_sign_extends, -56, {
    fn probe() -> i32 {
        let a = 200;
        (a as i8) as i32
    }
});

parity_probe!(cast_to_u16_truncates_unsigned, 4464, {
    fn probe() -> i32 {
        let a: u32 = 70_000;
        (a as u16) as i32
    }
});

parity_probe!(bool_casts_to_one_and_zero, 2, {
    fn probe() -> i32 {
        let a = 3;
        (a > 1) as i32 + (a < 1) as i32 + (a == 3) as i32
    }
});

parity_probe!(enum_casts_to_its_index, 21, {
    #[derive(Clone, Copy)]
    pub enum Mode {
        Off,
        Low,
        High,
    }

    fn probe() -> i32 {
        Mode::High as i32 * 10 + Mode::Low as u8 as i32
    }
});

parity_probe!(wildcard_tuple_elements_are_evaluated, 102, {
    fn side() -> i32 {
        100
    }

    fn probe() -> i32 {
        let mut total = 0;
        let (a, _) = (2, {
            total += side();
            0
        });
        total + a
    }
});

parity_probe!(tuple_elements_read_bindings_before_shadowing, 21, {
    fn probe() -> i32 {
        let a = 1;
        let b = 2;
        let (a, b) = (b, a);
        a * 10 + b
    }
});

parity_probe!(mutating_the_loop_variable_keeps_the_iteration, 15, {
    #[allow(unused_assignments)]
    fn probe() -> i32 {
        let mut sum = 0;
        for mut i in 0..5 {
            i += 1;
            sum += i;
        }
        sum
    }
});

parity_probe!(inclusive_range_ends_at_its_bound, 6, {
    fn probe() -> i32 {
        let mut count = 0;
        for _i in 2_147_483_642..=2_147_483_647 {
            count += 1;
        }
        count
    }
});

parity_probe!(integer_literal_arguments_take_the_parameter_type, 4, {
    fn inc(x: u32) -> u32 {
        x + 1
    }

    fn probe() -> i32 {
        inc(3) as i32
    }
});

parity_probe!(runtime_const_index_in_bounds, 30, {
    const T: [i32; 3] = [10, 20, 30];

    fn probe() -> i32 {
        let i: usize = 2;
        T[i]
    }
});

#[test]
fn runtime_out_of_bounds_index_stops_the_callback() {
    use mirvm::runtime::{FnId, VmRuntime};

    let source = probe(
        "const T: [i32; 3] = [10, 20, 30];",
        "let i: usize = 5; T[i]",
    );
    let out = mircc::Compiler::new()
        .compile_str(&source)
        .expect("compile");
    let run = out.summary.models[0]
        .methods
        .iter()
        .find(|method| method.name == "run")
        .expect("run")
        .fn_idx;
    let module = compile(&source).expect("compile");
    let mut app = mirui::app::App::headless(160, 80);
    let id = mirvm::runtime::MirvmAppExt::load_module(&mut app, &module)
        .expect("load")
        .id();
    let result = VmRuntime::call(&mut app.world, id, FnId(run), &[]);
    assert!(
        matches!(
            &result,
            Err(mirvm::VmError::Trap(info))
                if info.code == mirvm::error::TrapCode::OutOfBounds { index: 5, len: 3 }
        ),
        "out-of-bounds index returned {result:?}"
    );
}

mod counted_taps {
    crate::dual_module!(module {
        #[model(export)]
        pub struct Taps {
            #[observe]
            pub single: i32,
            #[observe]
            pub double: i32,
            #[observe]
            pub any: i32,
        }

        #[model]
        impl Taps {
            pub fn new() -> Self {
                Self { single: 0, double: 0, any: 0 }
            }
            pub fn hit_single(&mut self) {
                self.single += 1;
            }
            pub fn hit_double(&mut self) {
                self.double += 1;
            }
            pub fn hit_any(&mut self) {
                self.any += 1;
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(Taps)) -> Entity {
            ui! {
                Column {
                    Text (id: "counts", capacity: 32, "{} {} {}", m.single(), m.double(), m.any())
                    Button (id: "one", "one") on Tap(1) { m.hit_single(); }
                    Button (id: "two", "two") on Tap(2) { m.hit_double(); }
                    Button (id: "all", "all") on Tap { m.hit_any(); }
                }
            }
        }
    });

    #[test]
    fn tap_counts_match_native() {
        let mut dual = super::Dual::new(module::SOURCE, "panel", (200, 160), |app, root| {
            let model = app.add_model(module::Taps::new()).finish();
            app.compose(root, module::panel(model));
        });
        for id in ["one", "two", "all"] {
            dual.tap(id);
            dual.tap_after(id, 50);
        }
        // Each button saw a single tap followed by the second tap of a double tap.
        assert_eq!(dual.same_text("counts"), "1 1 2");
    }
}

mod button_layout {
    crate::dual_module!(module {
        const TALL: StylePreset = style! { height: 36 };

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column (id: "root") {
                    Button (id: "framed", frame: (90, 44), "framed")
                    Button (id: "preset", style: TALL, "preset")
                    Button (id: "both", height: 40, min_height: 30, "both")
                    Button (id: "plain", "plain")
                    Button (id: "zero_padding", padding: 0, "zero")
                    Button (id: "start", justify: JustifyContent::FlexStart, align: AlignItems::FlexStart, "start")
                    Button (id: "tall", height: 40, "tall")
                }
            }
        }
    });

    #[test]
    fn explicit_layout_fields_match_native() {
        let dual = super::Dual::new(module::SOURCE, "panel", (240, 240), |app, root| {
            app.compose(root, module::panel());
        });
        dual.same_tree("buttons");
    }
}

parity_probe!(usize_const_loop_bound_indexes_a_table, 6, {
    const N: usize = 3;
    const T: [i32; 3] = [1, 2, 3];

    fn probe() -> i32 {
        let mut s = 0;
        for i in 0..N {
            s += T[i];
        }
        s
    }
});

parity_probe!(option_equality, 1, {
    fn probe() -> i32 {
        let o = Some(3);
        if o == Some(3) { 1 } else { 0 }
    }
});

parity_probe!(narrow_values_round_trip, 600, {
    fn probe() -> i32 {
        let a: i16 = 300;
        let b: u16 = 300;
        a as i32 + b as i32
    }
});

parity_probe!(unsigned_narrow_division_stays_in_range, 85, {
    fn probe() -> i32 {
        let a: u8 = 255;
        let b: u8 = 3;
        (a / b) as i32
    }
});

parity_probe!(comparisons_cast_to_integers, 3, {
    fn probe() -> i32 {
        let a = 3;
        let b = 4;
        (a < b) as i32
            + (a <= b) as i32
            + (a > b) as i32
            + (a >= b) as i32
            + (a == b) as i32
            + (a != b) as i32
    }
});

#[test]
fn comparing_values_without_the_derive_is_rejected() {
    assert_rejected(
        "pub enum Mode { A, B }",
        "if Mode::A == Mode::B { 1 } else { 0 }",
        &["PartialEq"],
    );
    compile(&probe(
        "#[derive(Clone, Copy, PartialEq)]\npub enum Mode { A, B }",
        "if Mode::A == Mode::B { 1 } else { 0 }",
    ))
    .expect("derived PartialEq");
}
