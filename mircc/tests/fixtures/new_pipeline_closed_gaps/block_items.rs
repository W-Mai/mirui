// Items declared inside function bodies: functions, structs, enums,
// consts, statics, uses, impls and traits, scoped to their block.
// expect: 158
mod shapes {
    pub fn unit() -> i32 {
        1
    }
}

const BASE: i32 = 100;

fn area(w: i32, h: i32) -> i32 {
    #[derive(Clone, Copy)]
    struct Rect {
        w: i32,
        h: i32,
    }
    impl Rect {
        fn area(self) -> i32 {
            self.w * self.h
        }
    }
    let r = Rect { w, h };
    r.area()
}

fn pick(n: i32) -> i32 {
    enum Size {
        Small,
        Big(i32),
    }
    use shapes::unit;
    const LIMIT: i32 = 10;
    static SCALE: i32 = 2;
    let s = if n < LIMIT { Size::Small } else { Size::Big(n) };
    match s {
        Size::Small => unit() * SCALE,
        Size::Big(v) => v,
    }
}

fn nested(x: i32) -> i32 {
    fn double(v: i32) -> i32 {
        fn inc(v: i32) -> i32 {
            v + 1
        }
        inc(v) * 2
    }
    let a = {
        const K: i32 = 3;
        x * K
    };
    let b = {
        const K: i32 = 5;
        x * K
    };
    double(a) + b + self::BASE - super_base()
}

fn super_base() -> i32 {
    trait Twice {
        fn twice(&self) -> i32;
    }
    impl Twice for i32 {
        fn twice(&self) -> i32 {
            *self * 2
        }
    }
    BASE - 50i32.twice()
}

pub fn probe() -> i32 {
    area(3, 4) + pick(3) + pick(20) + nested(2)
}
