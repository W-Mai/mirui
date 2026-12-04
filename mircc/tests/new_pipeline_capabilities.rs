//! Capability programs compiled through the typed front end and slot-model
//! code generator, run in the VM, and compared with the same Rust code run
//! natively (the native result is the ground truth).

use std::collections::BTreeMap;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId as VmFnId, VmRuntime};
use mirvm::val::Val;

/// A value read back from return slots.
trait FromSlots: Sized {
    const SLOTS: usize;
    fn from_slots(s: &[Val]) -> Self;
}

macro_rules! narrow {
    ($($t:ty),*) => {$(
        impl FromSlots for $t {
            const SLOTS: usize = 1;
            fn from_slots(s: &[Val]) -> Self { s[0].data as $t }
        }
    )*};
}
narrow!(i8, u8, i16, u16, i32, u32, usize, isize);

impl FromSlots for bool {
    const SLOTS: usize = 1;
    fn from_slots(s: &[Val]) -> Self {
        s[0].data != 0
    }
}
impl FromSlots for char {
    const SLOTS: usize = 1;
    fn from_slots(s: &[Val]) -> Self {
        char::from_u32(s[0].data).expect("char")
    }
}
impl FromSlots for f32 {
    const SLOTS: usize = 1;
    fn from_slots(s: &[Val]) -> Self {
        f32::from_bits(s[0].data)
    }
}
impl FromSlots for u64 {
    const SLOTS: usize = 2;
    fn from_slots(s: &[Val]) -> Self {
        u64::from(s[0].data) | (u64::from(s[1].data) << 32)
    }
}
impl FromSlots for i64 {
    const SLOTS: usize = 2;
    fn from_slots(s: &[Val]) -> Self {
        u64::from_slots(s) as i64
    }
}
impl<A: FromSlots, B: FromSlots> FromSlots for (A, B) {
    const SLOTS: usize = A::SLOTS + B::SLOTS;
    fn from_slots(s: &[Val]) -> Self {
        (A::from_slots(s), B::from_slots(&s[A::SLOTS..]))
    }
}
impl<A: FromSlots, B: FromSlots, C: FromSlots> FromSlots for (A, B, C) {
    const SLOTS: usize = A::SLOTS + B::SLOTS + C::SLOTS;
    fn from_slots(s: &[Val]) -> Self {
        let (a, b) = <(A, B)>::from_slots(s);
        (a, b, C::from_slots(&s[A::SLOTS + B::SLOTS..]))
    }
}

/// Compile `source` with the new pipeline and call its `run` function.
fn call_vm(source: &str) -> Result<Vec<Val>, VmError> {
    let empty = BTreeMap::new();
    let input = Input::Virtual {
        root: source,
        submodules: &empty,
    };
    let apis = new_pipeline::catalog_apis(&[]);
    let program = new_pipeline::program(&input, &apis).unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "run" || f.name.ends_with("::run"))
        .expect("`run` function");
    let ret = usize::from(module.functions[index].ret_slots);
    let mut builder = ModuleBuilder::new().with_module_name("caps");
    module.emit_into(&mut builder, 0).expect("emit");
    let mut app = App::headless(32, 32);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
    let mut out = vec![Val::UNIT; ret];
    VmRuntime::call_slots(&mut app.world, id, VmFnId(index as u16), &[], &mut out)?;
    Ok(out)
}

fn run_vm<T: FromSlots>(source: &str) -> T {
    let out = call_vm(source).unwrap_or_else(|e| panic!("VM error: {e:?}"));
    assert_eq!(out.len(), T::SLOTS, "return slots");
    T::from_slots(&out)
}

/// Declare `mod $name` compiled natively and a test that compares its
/// `run()` with the VM result of the same tokens.
macro_rules! same {
    ($name:ident -> $ret:ty { $($src:tt)* }) => {
        #[allow(dead_code, unused, clippy::all)]
        mod $name {
            $($src)*
            pub const SOURCE: &str = stringify!($($src)*);
        }
        #[test]
        fn $name() {
            let vm: $ret = run_vm($name::SOURCE);
            assert_eq!(vm, $name::run(), "VM result differs from native");
        }
    };
}

// ------------------------------------------------------------------ 6.1 data and types

same!(integer_widths -> (i32, u32, i32) {
    pub fn run() -> (i32, u32, i32) {
        let a: u8 = 200;
        let b: u8 = a.wrapping_add(100);
        let c: i8 = -128;
        let d: i16 = (c as i16) * 3;
        let e: u16 = 65535u16.wrapping_add(2);
        let f: usize = 7;
        let g: isize = -9;
        let h = (b as i32) + (d as i32) + (e as i32) + (f as i32) * (g as i32);
        let u: u32 = 0xFFFF_FFF0;
        (h, u.wrapping_add(0x20) ^ 0x0F0F, (-17i32) >> 2)
    }
});

same!(wide_integers -> (i64, u64) {
    pub fn run() -> (i64, u64) {
        let a: i64 = 1 << 40;
        let b = a * 3 - 7;
        let c: u64 = u64::MAX / 3;
        (b / 5 + (b % 1000), c.wrapping_mul(7) >> 3)
    }
});

same!(chars -> (char, u32, bool) {
    pub fn run() -> (char, u32, bool) {
        let c = 'a';
        let n = c as u32 + 2;
        let d = (b'A' + 5) as char;
        (d, n, c < 'z' && c.is_ascii())
    }
});

same!(structs -> (i32, i32, i32) {
    #[derive(Clone, Copy)]
    pub struct Point { x: i32, y: i32 }
    pub struct Pair(i32, i32);
    pub struct Unit;
    pub struct Rect { origin: Point, size: Point }
    fn area(r: &Rect) -> i32 { r.size.x * r.size.y }
    fn shifted(p: Point, by: i32) -> Point { Point { x: p.x + by, ..p } }
    pub fn run() -> (i32, i32, i32) {
        let mut r = Rect { origin: Point { x: 1, y: 2 }, size: Point { x: 3, y: 4 } };
        r.size.x = 5;
        let p = shifted(r.origin, 10);
        let pair = Pair(p.x, p.y);
        let _u = Unit;
        (area(&r), pair.0 + pair.1, r.origin.y)
    }
});

same!(enums -> (i32, i32, i32) {
    #[derive(Clone, Copy, PartialEq)]
    pub enum Level { Low = 1, Mid = 5, High = 10 }
    pub enum Shape { Dot, Circle(i32), Rect { w: i32, h: i32 } }
    fn area(s: &Shape) -> i32 {
        match s { Shape::Dot => 0, Shape::Circle(r) => 3 * r * r, Shape::Rect { w, h } => w * h }
    }
    pub fn run() -> (i32, i32, i32) {
        let shapes = [Shape::Dot, Shape::Circle(2), Shape::Rect { w: 3, h: 4 }];
        let mut total = 0;
        let mut i = 0;
        while i < shapes.len() { total += area(&shapes[i]); i += 1; }
        (total, Level::Mid as i32 + Level::High as i32, (Level::Low == Level::Low) as i32)
    }
});

same!(tuples_and_arrays -> (i32, usize, i32) {
    pub fn run() -> (i32, usize, i32) {
        let t = (1, (2, 3));
        let mut grid = [[0i32; 3]; 2];
        let mut r = 0;
        while r < 2 {
            let mut c = 0;
            while c < 3 { grid[r][c] = (r * 3 + c) as i32; c += 1; }
            r += 1;
        }
        let k = 1 + t.1.0;
        let arr = [5, 6, 7, 8];
        (grid[1][2] + (t.1).1, arr.len(), arr[k])
    }
});

same!(slices_and_refs -> (i32, i32, i32) {
    const TABLE: [i32; 5] = [10, 20, 30, 40, 50];
    static LOOKUP: &[i32] = &[1, 1, 2, 3, 5, 8];
    fn sum(xs: &[i32]) -> i32 { let mut s = 0; let mut i = 0; while i < xs.len() { s += xs[i]; i += 1; } s }
    fn bump(x: &mut i32) { *x += 1; }
    fn double_all(xs: &mut [i32]) { let mut i = 0; while i < xs.len() { xs[i] *= 2; i += 1; } }
    pub struct Counter { n: i32 }
    pub fn run() -> (i32, i32, i32) {
        let mut arr = [1, 2, 3];
        double_all(&mut arr);
        let mut c = Counter { n: 0 };
        bump(&mut c.n);
        bump(&mut arr[0]);
        let mut local = 5;
        bump(&mut local);
        (sum(&arr) + sum(&TABLE[1..3]), sum(LOOKUP), c.n + local)
    }
});

same!(options_and_results -> (i32, i32, bool) {
    fn half(x: i32) -> Option<i32> { if x % 2 == 0 { Some(x / 2) } else { None } }
    fn parse(x: i32) -> Result<i32, u8> { if x < 0 { Err(7) } else { Ok(x * 10) } }
    pub fn run() -> (i32, i32, bool) {
        let nested: Option<Option<i32>> = Some(half(3));
        let a = match nested { Some(Some(v)) => v, Some(None) => -1, None => -2 };
        let b = match parse(-1) { Ok(v) => v, Err(e) => e as i32 } + parse(4).unwrap_or(0);
        (a + half(8).unwrap_or(0), b, half(5).is_none() && parse(1).is_ok())
    }
});

// ------------------------------------------------------------------ 6.2 items

same!(modules_and_uses -> i32 {
    mod geometry {
        pub mod shapes {
            pub enum Kind { Square, Line }
            pub const SIDE: i32 = 4;
        }
        pub fn perimeter(k: shapes::Kind) -> i32 {
            match k { shapes::Kind::Square => 4 * shapes::SIDE, shapes::Kind::Line => super::helper() }
        }
    }
    use geometry::shapes::Kind::*;
    use geometry::perimeter;
    fn helper() -> i32 { 3 }
    pub fn run() -> i32 { perimeter(Square) + perimeter(Line) }
});

same!(impls_and_assoc -> (i32, i32) {
    pub struct Counter { value: i32 }
    impl Counter {
        pub const START: i32 = 100;
        pub fn new() -> Self { Counter { value: Self::START } }
        pub fn add(&mut self, n: i32) -> &mut Self { self.value += n; self }
        pub fn get(&self) -> i32 { self.value }
    }
    pub fn run() -> (i32, i32) {
        let mut c = Counter::new();
        c.add(5);
        c.add(-2);
        (c.get(), Counter::START)
    }
});

same!(derives -> (bool, bool, i32) {
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
    pub struct V { a: i32, b: u8 }
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum E { A, B(i32), C { x: u8 } }
    pub fn run() -> (bool, bool, i32) {
        let v = V { a: 1, b: 2 };
        let w = V { a: 1, b: 3 };
        let d = V::default();
        let ord = E::B(5) < E::C { x: 0 } && E::A < E::B(-1) && E::B(1) < E::B(2);
        (v < w && v != w && v.max(w) == w, ord, d.a + d.b as i32)
    }
});

same!(traits -> i32 {
    pub trait Shape {
        fn area(&self) -> i32;
        fn scaled(&self, k: i32) -> i32 { self.area() * k }
    }
    pub struct Sq(i32);
    pub struct Rect { w: i32, h: i32 }
    impl Shape for Sq { fn area(&self) -> i32 { self.0 * self.0 } }
    impl Shape for Rect {
        fn area(&self) -> i32 { self.w * self.h }
        fn scaled(&self, k: i32) -> i32 { self.area() + k }
    }
    pub fn run() -> i32 { Sq(3).scaled(2) + Rect { w: 2, h: 5 }.scaled(4) }
});

same!(const_fns -> (u32, i32, usize) {
    const fn fib(n: u32) -> u32 {
        let mut a = 0; let mut b = 1; let mut i = 0;
        while i < n { let t = a + b; a = b; b = t; i += 1; }
        a
    }
    const F: u32 = fib(20);
    const SQUARES: [i32; 4] = [0, 1, 4, 9];
    const N: usize = SQUARES.len() * 2;
    pub fn run() -> (u32, i32, usize) { (F + fib(5), SQUARES[3], N) }
});

// ------------------------------------------------------------------ 6.3 expressions and control flow

same!(numeric_helpers -> (i32, i32, i32) {
    pub fn run() -> (i32, i32, i32) {
        let a = i32::MAX.wrapping_add(1);
        let b = 200u8.checked_add(100).is_none() as i32 + 250u8.saturating_add(10) as i32;
        let c = 3i32.pow(4) + (-7i32).abs() + (-7i32).signum() + (-7i32).rem_euclid(3);
        let d = 5i32.min(9) + 5i32.max(9) + 15i32.clamp(0, 10);
        (a, b + i32::MIN.saturating_sub(1).signum(), c + d)
    }
});

same!(casts -> (i32, u8, f32) {
    pub fn run() -> (i32, u8, f32) {
        let f: f32 = -3.75;
        let big: i32 = 300;
        let neg: i32 = -1;
        ((f as i32) + (2.9f32 as i32), (big as u8).wrapping_add(neg as u8), (big as f32) / 8.0 + (7u8 as f32))
    }
});

same!(patterns -> (i32, i32, i32) {
    pub enum Msg { Move { x: i32, y: i32 }, Write(i32), Quit }
    fn classify(n: i32) -> i32 {
        match n {
            i32::MIN..=-1 => -1,
            0 => 0,
            1 | 2 | 3 => 1,
            k @ 4..=9 if k % 2 == 0 => 2,
            _ => 3,
        }
    }
    fn first_two(xs: &[i32]) -> i32 {
        match xs { [] => 0, [a] => *a, [a, b, ..] => a + b }
    }
    fn get(m: &Msg) -> i32 {
        let Msg::Move { x, y } = m else { return -100; };
        x * y
    }
    pub fn run() -> (i32, i32, i32) {
        let msgs = [Msg::Move { x: 2, y: 3 }, Msg::Write(4), Msg::Quit];
        let mut s = 0;
        for m in &msgs {
            if let Msg::Write(v) = m { s += v; }
            s += get(m);
        }
        let pair = (1, (2, 3));
        let (a, (_, c)) = pair;
        (classify(-5) + classify(2) + classify(6) + classify(7) + classify(0), s, first_two(&[4, 5, 6]) + first_two(&[9]) + a + c)
    }
});

same!(loops -> (i32, i32, i32) {
    pub fn run() -> (i32, i32, i32) {
        let mut n = 0;
        let found = loop { n += 3; if n > 10 { break n * 2; } };
        let mut total = 0;
        'outer: for i in 0..5 {
            for j in (0..5).rev() {
                if j == i { continue 'outer; }
                if i + j > 6 { break 'outer; }
                total += i * j;
            }
        }
        let mut stack = [3, 2, 1, 0];
        let mut top = 4usize;
        let mut popped = 0;
        while let Some(v) = if top == 0 { None } else { top -= 1; Some(stack[top]) } { popped += v; }
        let mut stepped = 0;
        for k in (1..=20).step_by(5) { stepped += k; }
        let mut arr = [1, 2, 3];
        for x in arr.iter_mut() { *x *= 10; }
        for (i, x) in arr.iter().enumerate() { stepped += (i as i32) * x; }
        stack[0] = 0;
        (found, total + popped, stepped)
    }
});

same!(question_mark -> (i32, i32) {
    fn half(x: i32) -> Option<i32> { if x % 2 == 0 { Some(x / 2) } else { None } }
    fn quarter(x: i32) -> Option<i32> { let h = half(x)?; half(h) }
    fn checked(x: i32) -> Result<i32, i32> { if x > 100 { Err(x) } else { Ok(x + 1) } }
    fn chain(x: i32) -> Result<i32, i32> { let a = checked(x)?; let b = checked(a * 50)?; Ok(b) }
    pub fn run() -> (i32, i32) {
        let q = quarter(12).unwrap_or(-1) + quarter(6).unwrap_or(-1);
        let r = match chain(1) { Ok(v) => v, Err(e) => -e } + match chain(3) { Ok(v) => v, Err(e) => -e };
        (q, r)
    }
});

same!(closures_and_iterators -> (i32, i32, i32) {
    pub fn run() -> (i32, i32, i32) {
        let xs = [3, 8, 1, 9, 4, 7];
        let k = 2;
        let a: i32 = xs.iter().map(|x| x * k).filter(|x| *x > 5).sum();
        let b = xs.iter().position(|x| *x == 9).unwrap_or(99) as i32
            + xs.iter().filter_map(|x| if x % 2 == 0 { Some(*x) } else { None }).count() as i32
            + xs.iter().copied().max().unwrap_or(0)
            + xs.iter().copied().min().unwrap_or(0)
            + *xs.iter().min_by_key(|x| (**x - 5).abs()).unwrap_or(&0)
            + *xs.iter().max_by_key(|x| *x % 5).unwrap_or(&0)
            + xs.iter().any(|x| *x > 8) as i32
            + xs.iter().all(|x| *x > 0) as i32
            + *xs.iter().find(|x| **x > 7).unwrap_or(&0);
        let mut c = xs.iter().enumerate().fold(0, |acc, (i, x)| acc + (i as i32) * x);
        xs.iter().rev().take(2).for_each(|x| c += x);
        let ys = [1, 2, 3]; for (p, q) in xs.iter().zip(ys.iter()) { c += p * q; } for (i, q) in (10..20).zip(ys.iter()) { c += i - q; }
        for v in xs.iter().take(2).chain(xs.iter().skip(4)) { c += v * 100; }
        (a, b, c)
    }
});

same!(fn_pointers -> i32 {
    fn add(a: i32, b: i32) -> i32 { a + b }
    fn mul(a: i32, b: i32) -> i32 { a * b }
    fn apply(f: fn(i32, i32) -> i32, a: i32, b: i32) -> i32 { f(a, b) }
    const OPS: [fn(i32, i32) -> i32; 2] = [add, mul];
    pub fn run() -> i32 {
        let mut s = 0;
        let mut i = 0;
        while i < OPS.len() { s += apply(OPS[i], 3, 4); i += 1; }
        s
    }
});

#[test]
fn panics_trap_in_the_vm() {
    for (src, code) in [
        ("pub fn run() -> i32 { panic!(\"boom\") }", 1u16),
        (
            "pub fn run() -> i32 { let x: Option<i32> = None; x.unwrap() }",
            2,
        ),
        ("pub fn run() -> i32 { assert!(1 > 2); 0 }", 4),
        ("pub fn run() -> i32 { unreachable!() }", 5),
        ("pub fn run() -> i32 { let a = [1, 2]; let i = 5; a[i] }", 0),
    ] {
        match call_vm(src) {
            Err(VmError::Trap(info)) => {
                if code != 0 {
                    assert_eq!(info.code, TrapCode::User(code), "{src}");
                }
            }
            other => panic!("`{src}`: expected a trap, got {other:?}"),
        }
    }
}

// ------------------------------------------------------------------ 6.4 strings

/// String operations lower to `lang` intrinsics; the VM does not provide
/// them yet, so this program is checked through the front end only.
#[test]
fn str_basics_type_check() {
    let src = r#"
        pub fn run() -> (usize, bool, u32) {
            let s = "hello world";
            let mut vowels = 0u32;
            for c in s.chars() { if c == 'o' || c == 'e' { vowels += 1; } }
            let mut sum = 0u32;
            for b in s.bytes() { sum += b as u32; }
            let t = format!("{}-{:>4}|{:x}|{:?}", s, 7, 255, 'q');
            (s.len() + t.len(), s.starts_with("he") && s.contains("wor") && s != "x", vowels * 1000 + sum % 1000)
        }
    "#;
    let empty = BTreeMap::new();
    let input = Input::Virtual {
        root: src,
        submodules: &empty,
    };
    new_pipeline::program(&input, &new_pipeline::catalog_apis(&[]))
        .unwrap_or_else(|e| panic!("{e}"));
}
