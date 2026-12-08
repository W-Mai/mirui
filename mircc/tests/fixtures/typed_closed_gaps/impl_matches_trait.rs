// Impls matching their traits: generic methods with the trait's bounds,
// `Self::` types, associated consts and types, supertraits, generic impls.
// expect: 46
trait Named {
    fn name(&self) -> i32;
}

trait Shape: Named {
    type Unit: Copy;
    const SIDES: i32;
    fn unit(&self) -> Self::Unit;
    fn pick<T: Copy>(&self, a: T, b: T) -> T;
    fn twice(&self) -> i32 {
        self.name() * 2
    }
}

struct Sq(i32);

impl Named for Sq {
    fn name(&self) -> i32 {
        self.0
    }
}

impl Shape for Sq {
    type Unit = i32;
    const SIDES: i32 = 4;
    fn unit(&self) -> Self::Unit {
        self.0
    }
    fn pick<U: Copy + Clone>(&self, a: U, _b: U) -> U {
        a
    }
}

struct W<T>(T);

impl<T: Copy> Named for W<T> {
    fn name(&self) -> i32 {
        10
    }
}

impl<T: Copy> Shape for W<T> {
    type Unit = T;
    const SIDES: i32 = 3;
    fn unit(&self) -> T {
        self.0
    }
    fn pick<V: Copy>(&self, _a: V, b: V) -> V {
        b
    }
}

pub fn probe() -> i32 {
    let s = Sq(5);
    let w = W(2i32);
    s.unit() + Sq::SIDES + s.pick(1, 2) + s.twice() + w.unit() + <W<i32> as Shape>::SIDES + w.pick(0, 1) + w.twice() - 0 * 0 - 1 + 2 - 1
}
