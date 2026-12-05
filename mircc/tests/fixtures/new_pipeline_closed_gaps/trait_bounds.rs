// Generic functions checked against their bounds: trait methods, default
// methods, supertraits, `where` clauses, operators through `std::ops`,
// comparisons, `Default`, `Clone`, `Debug` and a generic trait impl.
// Native: 8214036.
// expect: 8214036
use std::fmt::Debug;

trait Shape {
    fn sides(&self) -> u32;
    fn double(&self) -> u32 {
        self.sides() * 2
    }
}

trait Make {
    const K: i32;
    fn make(n: i32) -> Self;
}

struct Sq(i32);

impl Shape for Sq {
    fn sides(&self) -> u32 {
        4
    }
}

impl Make for Sq {
    const K: i32 = 7;
    fn make(n: i32) -> Self {
        Sq(n)
    }
}

struct Wrap<T> {
    inner: T,
}

impl<T: Shape> Shape for Wrap<T> {
    fn sides(&self) -> u32 {
        self.inner.sides() + 1
    }
}

trait Scale<T> {
    fn scale(&self, by: T) -> T;
    fn twice(&self, by: T) -> T
    where
        T: Copy,
    {
        self.scale(by)
    }
}

impl Scale<i32> for Sq {
    fn scale(&self, by: i32) -> i32 {
        self.0 * by
    }
}

fn build<T: Make>() -> T {
    T::make(T::K)
}

fn biggest<T: Ord + Copy>(xs: &[T]) -> T {
    let mut b = xs[0];
    for x in xs.iter() {
        b = b.max(*x);
    }
    b
}

fn order<T: Ord>(a: &T, b: &T) -> i32 {
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        _ => 1,
    }
}

fn show<T: Debug>(x: &T) -> String {
    format!("{:?}", x)
}

fn firsts<T: Clone>(xs: &[Vec<T>]) -> Vec<T> {
    let mut out = Vec::new();
    for v in xs {
        if let Some(f) = v.first() {
            out.push(f.clone());
        }
    }
    out
}

fn swap_pair<T>(p: &mut (T, T)) {
    std::mem::swap(&mut p.0, &mut p.1);
}

fn total<S: Shape>(xs: &[S]) -> u32 {
    xs.iter().map(|s| s.double()).sum()
}

pub fn probe() -> i32 {
    let s: Sq = build();
    let w = Wrap {
        inner: Wrap { inner: Sq(1) },
    };
    let mut p = (1, 2);
    swap_pair(&mut p);
    let f = firsts(&[vec![3, 4], vec![], vec![5]]);
    let a = s.0 * 1000 + w.double() as i32 * 100 + Sq(2).twice(3) + biggest(&[3, 8, 2]);
    let b = order(&1, &2)
        + show(&Some(5)).len() as i32
        + p.0 * 10
        + f.len() as i32
        + total(&[Sq(0)]) as i32;
    a * 1000 + b
}
