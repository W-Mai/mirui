//! `mircc` rejects the type errors that `rustc` rejects.

use mircc::Compiler;
use mircc::error::CompileError;

const PRELUDE: &str = r#"
enum Mode { Off, Level(i32) }

const LIMIT: u32 = 8;

#[model]
struct State {
    count: i32,
    ratio: Fixed,
    name: String,
}

#[model]
impl State {
    fn add(&mut self, by: i32) { self.count += by; }
}

fn unsigned(value: u32) -> u32 { value }
"#;

const PARAMS: &str = "a: u32, b: i32, f: Fixed, flag: bool, name: String, size: Dimension";

fn helper(body: &str) -> String {
    format!(
        "{PRELUDE}
fn probe({PARAMS}) {{
    {body}
}}
#[compose(export)]
pub fn panel() {{ ui! {{ View() }} }}
"
    )
}

/// The rejection of `source`, which must name a line and column.
fn rejection(case: &str, source: &str) -> String {
    let message = match Compiler::new().compile_str(source) {
        Ok(_) => panic!("accepted: {case}"),
        Err(error @ (CompileError::TypeMismatch { .. } | CompileError::Unsupported { .. })) => {
            error.to_string()
        }
        Err(error) => panic!("{case}: unexpected error {error}"),
    };
    assert!(message.contains("(line "), "{case}: {message}");
    message
}

#[test]
fn rejects_ill_typed_statements() {
    let cases = [
        // arithmetic
        ("let x = 1u32 + true;", "`+` cannot be applied"),
        ("let x = a + b;", "`+` cannot be applied"),
        ("let x = a - flag;", "`-` cannot be applied"),
        ("let x = 1.5 * b;", "floating-point literal `1.5`"),
        ("let x = f + 1;", "`+` cannot be applied"),
        ("let x = 2 * f;", "`*` cannot be applied"),
        ("let x = f % f;", "`%` cannot be applied"),
        ("let x = size * size;", "`*` cannot be applied"),
        ("let x = flag + flag;", "`+` cannot be applied"),
        ("let x = \"a\" + \"b\";", "on strings is not supported"),
        // bit operators
        ("let x = flag & 1;", "`&` cannot be applied"),
        ("let x = f | f;", "`|` cannot be applied"),
        ("let x = a << flag;", "`<<` cannot be applied"),
        // comparison
        ("let x = a == b;", "`==` cannot be applied"),
        ("let x = a != true;", "`!=` cannot be applied"),
        ("let x = f < a;", "`<` cannot be applied"),
        ("let x = size < size;", "`<` cannot be applied"),
        ("let x = Mode::Off == 1;", "`==` cannot be applied"),
        // logic
        ("let x = flag && a;", "expected `bool`, found `u32`"),
        ("let x = 1 || flag;", "expected `bool`"),
        // unary
        ("let x = -a;", "`-` cannot be applied"),
        ("let x = -flag;", "`-` cannot be applied"),
        ("let x = !f;", "unary `!`"),
        ("let x: u32 = -1;", "expected `u32`"),
        ("let n = -1; unsigned(n);", "expected `u32`"),
        // casts
        ("let x = f as i32;", "cannot cast `Fixed`"),
        ("let x = a as bool;", "cannot cast `u32`"),
        ("let x = a as Fixed;", "cannot cast `u32`"),
        // let, assignment and compound assignment
        ("let x: i32 = a;", "expected `i32`, found `u32`"),
        ("let x: u32 = true;", "expected `u32`, found `bool`"),
        ("let x: String = \"a\";", "expected `String`"),
        ("let x = 0; unsigned(x); let y: i32 = x;", "expected `i32`"),
        ("let mut x = a; x = b;", "expected `u32`, found `i32`"),
        ("let mut x = a; x += b;", "`+=` cannot be applied"),
        ("let mut x = f; x *= f;", "`*=` cannot be applied"),
        ("let mut x = f; x += 1;", "`+=` cannot be applied"),
        ("let mut x = flag; x += flag;", "`+=` cannot be applied"),
        // calls
        ("unsigned(b);", "expected `u32`, found `i32`"),
        ("unsigned(a, a);", "takes 1 argument(s), 2 were supplied"),
        ("unsigned();", "takes 1 argument(s), 0 were supplied"),
        ("let x = Fixed::from_int(a);", "expected `i32`, found `u32`"),
        ("let x = Color::rgb(b, 0, 0);", "expected `u8`, found `i32`"),
        ("let x = Mode::Level(a);", "expected `i32`, found `u32`"),
        ("let x = b.max(a);", "expected `i32`, found `u32`"),
        ("let x: bool = unsigned(a);", "expected `bool`, found `u32`"),
        // conditions and branches
        ("if a { }", "expected `bool`, found `u32`"),
        ("while 1 { }", "expected `bool`"),
        ("let x = if flag { 1u32 } else { true };", "`if` and `else`"),
        ("let x = if flag { a } else { b };", "`if` and `else`"),
        ("let x: i32 = if flag { 1 } else { a };", "expected `i32`"),
        ("let x = if flag { 1 };", "expected `()`"),
        ("let x = match a { 0 => 1, _ => true };", "`match` arms"),
        (
            "let x = match a { true => 1, _ => 2 };",
            "cannot match `u32`",
        ),
        (
            "let x = match name { \"a\" => 1, _ => 2 };",
            "cannot match `String`",
        ),
        (
            "let x = match a { Mode::Off => 1, _ => 2 };",
            "cannot match `u32`",
        ),
        (
            "let x = match b { n if n => 1, _ => 2 };",
            "expected `bool`",
        ),
        ("for i in 0..a { let y: i32 = i; }", "expected `i32`"),
        ("for i in a..b { }", "range bounds"),
        ("for i in 0..3 { i }", "expected `()`"),
        ("a", "expected `()`, found `u32`"),
        ("return a;", "expected `()`, found `u32`"),
    ];
    for (body, expected) in cases {
        let message = rejection(body, &helper(body));
        assert!(message.contains(expected), "{body}: {message}");
    }
}

const ROLE_PRELUDE: &str = r#"
#[component]
struct Meter { value: i32, lit: bool }

#[model]
struct State { count: i32, label: String }

#[model]
impl State {
    fn add(&mut self, by: i32) { self.count += by; }
}

#[compose]
fn badge(level: u32) { ui! { View() } }
"#;

#[test]
fn rejects_ill_typed_roles_and_trees() {
    let cases = [
        (
            "#[model]\nimpl Other { fn f(&self) -> u32 { self.n } }\n#[model]\nstruct Other { n: i32 }",
            "expected `u32`, found `i32`",
        ),
        (
            "#[model]\nimpl Other { fn f(&mut self) { self.n = true; } }\n#[model]\nstruct Other { n: i32 }",
            "expected `i32`, found `bool`",
        ),
        ("const WIDE: u32 = true;", "expected `u32`, found `bool`"),
        (
            "#[system]\nfn tick(state: model!(State)) { state.add(true); }",
            "expected `i32`, found `bool`",
        ),
        (
            "#[system]\nfn tick(state: model!(State)) { state.add(); }",
            "takes 1 argument(s), 0 were supplied",
        ),
        (
            "#[system]\nfn tick(meters: query!(mut Meter)) { for meter in meters { meter.value += meter.lit; } }",
            "`+=` cannot be applied",
        ),
        (
            "#[event]\nfn ping(step: i32) { let wide: u32 = step; }",
            "expected `u32`, found `i32`",
        ),
        (
            "#[system]\nfn tick() { let x = 1u32 + true; }",
            "`+` cannot be applied",
        ),
        (
            "#[timer(every = 10)]\nfn tick(state: model!(State)) { if state.count() { } }",
            "expected `bool`, found `i32`",
        ),
        (
            "#[event]\nfn ping(state: model!(State)) { state.add(state.label()); }",
            "expected `i32`, found `String`",
        ),
        (
            "#[compose]\nfn view(state: model!(State)) { ui! { Text(text: ${ format!(\"{}\", state.count() + true) }) } }",
            "`+` cannot be applied",
        ),
        (
            "#[compose]\nfn view(state: model!(State)) { ui! { Button(\"x\") on Tap { state.add(1u32); } } }",
            "expected `i32`, found `u32`",
        ),
        (
            "#[compose]\nfn view(state: model!(State)) { ui! { Column() { if ${ state.count() } { View() } } } }",
            "expected `bool`, found `i32`",
        ),
        (
            "#[compose]\nfn view(state: model!(State)) { ui! { Column() { walk 0..3 with i { View(width: i + true) } } } }",
            "`+` cannot be applied",
        ),
        (
            "#[compose]\nfn view(state: model!(State)) { ui! { Column() { match ${ state.count() } { true => { View() } _ => { View() } } } } }",
            "cannot match `i32`",
        ),
        (
            "#[compose]\nfn view(amount: i32) { ui! { Column() { badge(amount) } } }",
            "expected `u32`, found `i32`",
        ),
        (
            "#[compose]\nfn view(amount: prop!(i32)) { let wide: u32 = amount.get(); ui! { View() } }",
            "expected `u32`, found `i32`",
        ),
    ];
    for (items, expected) in cases {
        let source = format!(
            "{ROLE_PRELUDE}\n{items}\n#[compose(export)]\npub fn panel() {{ ui! {{ View() }} }}\n"
        );
        let message = rejection(items, &source);
        assert!(message.contains(expected), "{items}: {message}");
    }
}

#[test]
fn accepts_well_typed_statements() {
    let cases = [
        "let x = a + 1; let y = 1 + a; let z = unsigned(x + y);",
        "let n = 4; unsigned(n); let m = n + a;",
        "let mut x = 0; x = a; x += 2;",
        "let x = -1; let y = x + b;",
        "let x = f * 2; let y = f / 2; let z = f + Fixed::from_int(1);",
        "let x = f > 0; let y = 0 < f; let z = f == 1;",
        "let x = a << b; let y = b >> a; let z = a & 3 | 1;",
        "let x = flag & true | !flag ^ flag;",
        "let x = !a; let y = -f;",
        "let x = a as i32 + b; let y = flag as u32 + a;",
        "let x = a < LIMIT && name == \"a\" || !flag;",
        "let x = if flag { a } else { LIMIT };",
        "let x = if flag { a } else { return };",
        "let x: u32 = match a { 0 => 1, 1 | 2 => a, n if n > LIMIT => n, _ => unsigned(2) };",
        "let x = match name.as_str() { \"a\" => 1, _ => 2 };",
        "let x = match Mode::Level(b) { Mode::Level(n) => n + b, Mode::Off => 0 };",
        "for i in 0..a { unsigned(i); }",
        "for i in 0..3 { let x = Fixed::from_int(i); }",
        "let mut x = f; x += f; x -= f;",
        "let mut n = a; while n > 0 { n -= 1; }",
        "let x = Color::rgb(1, 2, 3); let y = x != Color::rgb(0, 0, 0);",
        "let x = b.max(2).min(8).clamp(0, 4) + b;",
    ];
    for body in cases {
        Compiler::new()
            .compile_str(&helper(body))
            .unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}
