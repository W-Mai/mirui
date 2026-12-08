// Nested instantiation: generic types inside generic types, generic
// functions building and taking them, and a trait-bounded generic function
// over user types with a `where` clause.
// Native: 8126.
// expect: 8126
#[derive(Clone, Copy)]
struct Wrap<T> {
    inner: T,
}

fn wrap<T>(x: T) -> Wrap<T> {
    Wrap { inner: x }
}

fn unwrap2<T: Copy>(w: Wrap<Wrap<T>>) -> T {
    w.inner.inner
}

trait Shape {
    fn area(&self) -> i32;
}

struct Sq(i32);
struct Rect {
    w: i32,
    h: i32,
}

impl Shape for Sq {
    fn area(&self) -> i32 {
        self.0 * self.0
    }
}

impl Shape for Rect {
    fn area(&self) -> i32 {
        self.w * self.h
    }
}

fn total<T: Shape>(xs: &[T]) -> i32 {
    let mut t = 0;
    for x in xs {
        t += x.area();
    }
    t
}

fn bigger<T>(a: &T, b: &T) -> i32
where
    T: Shape,
{
    let (x, y) = (a.area(), b.area());
    if x > y { x } else { y }
}

fn probe() -> i32 {
    let w = wrap(wrap(7u8));
    let o: Option<Wrap<i32>> = Some(wrap(40));
    let inner = match o {
        Some(Wrap { inner }) => inner,
        None => 0,
    };
    let rs = [Rect { w: 2, h: 3 }, Rect { w: 4, h: 5 }];
    unwrap2(w) as i32 * 1000
        + inner
        + total(&[Sq(3), Sq(4)]) * 10
        + total(&rs)
        + bigger(&Sq(9), &Sq(2)) * 10
}
