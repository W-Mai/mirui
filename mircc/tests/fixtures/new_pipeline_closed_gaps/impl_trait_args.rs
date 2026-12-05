// `impl Trait` in argument position is an anonymous type parameter: each
// call is checked and compiled for the argument's own type.
// expect: 158
fn route(cell_at: impl Fn(u8) -> u8, x: u8) -> u8 {
    cell_at(x) + 1
}

fn label(x: impl Into<String>) -> String {
    let s: String = x.into();
    s
}

fn each(f: &mut impl FnMut(i32), n: i32) {
    let mut i = 0;
    while i < n {
        f(i);
        i += 1;
    }
}

fn with<R>(v: i32, inspect: impl FnOnce(i32) -> R) -> R {
    inspect(v)
}

fn probe() -> i32 {
    let k = 10u8;
    let a = route(|c| c * 2, 5) as i32;
    let b = route(move |c| c + k, 1) as i32;
    let s = label("abc");
    let t = label(String::from("de"));
    let mut sum = 0;
    each(&mut |i| sum += i, 5);
    let w = with(3, |v| v * 40);
    a + b + s.len() as i32 + t.len() as i32 + sum + w
}
