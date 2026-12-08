// `Option<T>` iterates 0 or 1 times in `for`, `.iter()`, `.iter_mut()`,
// `.into_iter()`, `.chain()`, local bindings, and returned `impl Iterator`.
// expect: 1234
fn one(v: Option<i32>) -> impl Iterator<Item = i32> {
    v.into_iter()
}

pub fn probe() -> i32 {
    let mut total = 0;

    for x in Some(1000) {
        total += x;
    }
    let none: Option<i32> = None;
    for x in none {
        total += x + 500;
    }

    let mut opt = Some(100);
    for x in &mut opt {
        *x += 100;
    }
    for x in &opt {
        total += *x;
    }

    let mut owned_len = 0i32;
    for s in Some(String::from("abc")) {
        owned_len += s.len() as i32;
    }

    let base = [10, 11];
    let chained: i32 = base.iter().chain(Some(10).iter()).sum();

    let it = one(Some(0));
    let mut from_fn = 0;
    for v in it {
        from_fn += v;
    }

    // 1000 + 200 + 3 + 31 + 0 = 1234
    total + owned_len + chained + from_fn
}
