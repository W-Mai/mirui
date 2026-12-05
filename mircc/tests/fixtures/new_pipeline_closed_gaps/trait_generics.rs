// Traits with type parameters, associated types and constants, static
// dispatch by the trait's arguments, qualified paths, and operators
// overloaded through `std::ops` on a struct.
// Native: -7473.
// expect: -7473
use std::ops::{Add, Mul, Neg};

trait Convert<T> {
    fn convert(&self) -> T;
}

struct Celsius(i32);

impl Convert<i32> for Celsius {
    fn convert(&self) -> i32 {
        self.0 * 9 / 5 + 32
    }
}

impl Convert<u8> for Celsius {
    fn convert(&self) -> u8 {
        self.0 as u8
    }
}

trait Shape {
    type Unit;
    const SIDES: u32;
    fn size(&self) -> Self::Unit;
}

struct Tri(i16);

impl Shape for Tri {
    type Unit = i16;
    const SIDES: u32 = 3;
    fn size(&self) -> i16 {
        self.0
    }
}

fn sides<S: Shape>(_s: &S) -> u32 {
    S::SIDES
}

fn sizes<S: Shape>(xs: &[S]) -> Vec<S::Unit> {
    let mut v = Vec::new();
    for x in xs {
        v.push(x.size());
    }
    v
}

fn first_size<S: Shape>(xs: &[S]) -> <S as Shape>::Unit {
    xs[0].size()
}

#[derive(Clone, Copy, PartialEq)]
struct V2 {
    x: i32,
    y: i32,
}

impl Add for V2 {
    type Output = V2;
    fn add(self, o: V2) -> V2 {
        V2 { x: self.x + o.x, y: self.y + o.y }
    }
}

impl Mul<i32> for V2 {
    type Output = V2;
    fn mul(self, k: i32) -> V2 {
        V2 { x: self.x * k, y: self.y * k }
    }
}

impl Neg for V2 {
    type Output = V2;
    fn neg(self) -> V2 {
        V2 { x: -self.x, y: -self.y }
    }
}

fn sum_all<T: Add<Output = T> + Copy>(xs: &[T], zero: T) -> T {
    let mut acc = zero;
    for &x in xs {
        acc = acc + x;
    }
    acc
}

fn via<T, C: Convert<T>>(c: &C) -> T {
    c.convert()
}

pub fn probe() -> i32 {
    let c = Celsius(100);
    let f: i32 = c.convert();
    let b: u8 = c.convert();
    let g: i32 = via(&c);
    let v = sum_all(&[V2 { x: 1, y: 2 }, V2 { x: 3, y: 4 }], V2 { x: 0, y: 0 });
    let w = -(v * 2);
    let s = sizes(&[Tri(5), Tri(6)]);
    let n = sides(&Tri(1)) as i32;
    let t = first_size(&[Tri(9)]) as i32;
    f + b as i32 + g + w.x * 1000 + w.y * 10 + (s[0] + s[1]) as i32 * 10 + n + t + (v == v) as i32
}
