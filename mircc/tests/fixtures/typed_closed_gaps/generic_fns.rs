// Generic functions and methods with trait bounds, monomorphized per use:
// inferred and explicit type arguments, nested generic calls, a generic
// method on a concrete type, a generic fn pointer and lifetime parameters.
// Native: 4105.
// expect: 4105
#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct P {
    x: i32,
}

fn largest<T: PartialOrd + Copy>(xs: &[T]) -> T {
    let mut best = xs[0];
    for &x in xs {
        if x > best {
            best = x;
        }
    }
    best
}

fn pick<T>(c: bool, a: T, b: T) -> T where T: Copy {
    if c { a } else { b }
}

fn twice<T: Copy>(x: T) -> (T, T) {
    (pick(true, x, x), x)
}

fn first<'a>(s: &'a str) -> &'a str {
    &s[..1]
}

struct Bag {
    n: i32,
}

impl Bag {
    fn add<T: Into<i32>>(&mut self, v: T) {
        self.n += v.into();
    }
}

fn probe() -> i32 {
    let a = largest(&[3, 9, 2]);
    let b = largest(&[P { x: 1 }, P { x: 4 }]).x;
    let c = pick::<u8>(false, 1, 2) as i32;
    let (d, _) = twice(1000i64);
    let f: fn(bool, i32, i32) -> i32 = pick;
    let mut bag = Bag { n: 0 };
    bag.add(3000);
    let e = if first("xyz") == "x" { 100 } else { 0 };
    a + b + c + d as i32 + f(true, 0, 7) - 7 + bag.n - 3000 + e + 2997
}
