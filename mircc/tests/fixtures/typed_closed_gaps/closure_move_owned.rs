// A `move` closure owns copies of what it captures: closures pushed in a
// loop keep their own values, and the original stays unchanged.
// expect: 42
fn call_all<F: Fn() -> i32>(fs: &Vec<F>) -> i32 {
    let mut t = 0;
    for f in fs {
        t += f();
    }
    t
}

pub fn probe() -> i32 {
    let mut v = Vec::new();
    for i in 0..3 {
        v.push(move || i * 10);
    }
    let mut n = 5;
    let mut inc = move || {
        n += 1;
        n
    };
    inc();
    call_all(&v) + inc() + n
}
