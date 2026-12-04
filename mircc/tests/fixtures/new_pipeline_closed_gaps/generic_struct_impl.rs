// Generic structs and enums with `impl<T>` blocks, monomorphized per use:
// inferred and annotated arguments, `Self` constructors, a method taking
// `self` by value, a derived trait on a generic type and matching a
// generic enum.
// Native: 9271.
// expect: 9271
#[derive(Clone, Copy, PartialEq)]
struct Pair<T> {
    a: T,
    b: T,
}

impl<T: Copy + PartialOrd> Pair<T> {
    fn new(a: T, b: T) -> Self {
        Pair { a, b }
    }

    fn larger(&self) -> T {
        if self.a > self.b { self.a } else { self.b }
    }

    fn swapped(self) -> Pair<T> {
        Self { a: self.b, b: self.a }
    }
}

enum Slot<T> {
    Empty,
    Full(T),
}

impl<T: Copy> Slot<T> {
    fn get_or(&self, d: T) -> T {
        match self {
            Slot::Empty => d,
            Slot::Full(v) => *v,
        }
    }
}

struct Tagged<T>(u8, T);

fn probe() -> i32 {
    let p = Pair::new(3, 9);
    let q: Pair<u8> = Pair { a: 200, b: 7 };
    let s = p.swapped();
    let e: Slot<i32> = Slot::Empty;
    let f = Slot::Full(5i32);
    let t = Tagged(2, Pair::<i16>::new(-4, 6));
    let same = if s == Pair::new(9, 3) { 1 } else { 0 };
    p.larger() * 1000 + q.larger() as i32 + s.a + e.get_or(1) * 60 + f.get_or(0)
        - t.1.larger() as i32
        + t.0 as i32
        + same
}
