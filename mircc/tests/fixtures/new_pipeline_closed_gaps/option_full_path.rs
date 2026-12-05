// `Option`'s variants through the type's full path, as a value, a call and
// a pattern. Native: 0 + 40 + 2 = 42.
// expect: 42
fn pick(v: Option<i32>) -> i32 {
    match v {
        core::option::Option::Some(n) => n,
        core::option::Option::None => 0,
    }
}

fn probe() -> i32 {
    let none: Option<i32> = ::core::option::Option::None;
    let some = core::option::Option::Some(40);
    let short: Option<i32> = Option::None;
    pick(none) + pick(some) + if short.is_none() { 2 } else { 0 }
}
