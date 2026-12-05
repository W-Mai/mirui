// An `impl Trait` argument must satisfy its bounds, as in Rust: a closure
// with the wrong arity and a value with no `From` impl are rejected.
// expect-errors: 2
fn route(cell_at: impl Fn(u8) -> u8) -> u8 {
    cell_at(1)
}

struct Meters(i32);

fn label(x: impl Into<String>) -> String {
    x.into()
}

fn probe() -> i32 {
    let a = route(|a, b| a + b);
    let s = label(Meters(3));
    a as i32 + s.len() as i32
}
