// `impl Trait` in return position stands for the type the body returns:
// a closure takes its parameter types from the `Fn` bound, and callers
// call it like any closure value.
// expect: 2775
struct Scale {
    factor: i32,
}

impl Scale {
    fn by(&self) -> impl Fn(i32) -> i32 {
        let factor = self.factor;
        move |x| x * factor
    }
}

fn adder(k: i32) -> impl Fn(i32) -> i32 {
    move |x| x + k
}

fn counter() -> impl FnMut() -> i32 {
    let mut n = 0;
    move || {
        n += 1;
        n
    }
}

fn label() -> impl Into<String> {
    "abc"
}

fn probe() -> i32 {
    let add = adder(5);
    let mut next = counter();
    next();
    next();
    let s: String = label().into();
    let triple = Scale { factor: 3 }.by();
    add(1) * 100 + next() * 10 + s.len() as i32 + triple(700) + 42
}
