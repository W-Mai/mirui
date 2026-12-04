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
impl FromSlots for f64 {
    const SLOTS: usize = 2;
    fn from_slots(s: &[Val]) -> Self {
        f64::from_bits(u64::from_slots(s))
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

/// Compile `source` with the new pipeline, call its `run` function and hand
/// the runtime and the result slots to `read`.
fn with_vm<T>(source: &str, read: impl FnOnce(&VmRuntime, Result<Vec<Val>, VmError>) -> T) -> T {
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
    let result = VmRuntime::call_slots(&mut app.world, id, VmFnId(index as u16), &[], &mut out);
    let rt = app.world.resource::<VmRuntime>().expect("runtime");
    read(rt, result.map(|_| out))
}

fn call_vm(source: &str) -> Result<Vec<Val>, VmError> {
    with_vm(source, |_, result| result)
}

/// The `String` a program's `run` returns.
fn run_vm_text(source: &str) -> String {
    with_vm(source, |rt, result| {
        let out = result.unwrap_or_else(|e| panic!("VM error: {e:?}"));
        assert_eq!(out.len(), 1, "return slots");
        let slot = out[0].as_string_slot().expect("a string slot");
        rt.read_string_slot(slot)
            .expect("a live string")
            .to_string()
    })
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

/// [`same!`] for a program whose `run` returns a `String`.
macro_rules! same_text {
    ($name:ident { $($src:tt)* }) => {
        #[allow(dead_code, unused, clippy::all)]
        mod $name {
            $($src)*
            pub const SOURCE: &str = stringify!($($src)*);
        }
        #[test]
        fn $name() {
            let vm = run_vm_text($name::SOURCE);
            assert_eq!(vm, $name::run(), "VM text differs from native");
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
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
    pub struct V { a: i32, b: u8 }
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
    pub enum E { A, B(i32), C { x: u8 } }
    pub fn run() -> (bool, bool, i32) {
        let v = V { a: 1, b: 2 };
        let w = V { a: 1, b: 3 };
        let d = V::default();
        let ord = E::B(5) < E::C { x: 0 } && E::A < E::B(-1) && E::B(1) < E::B(2);
        let shown = format!("{:?}{:?}{:?}{:?}", v, E::A, E::B(-5), E::C { x: 7 });
        (v < w && v != w && v.max(w) == w, ord, d.a + d.b as i32 + shown.len() as i32)
    }
});

same_text!(derive_debug {
    #[derive(Debug)]
    pub struct Point { x: i32, y: f32 }
    #[derive(Debug)]
    pub struct Named { name: String, tag: char, at: Point, big: u64 }
    #[derive(Debug)]
    pub enum Shape { Dot, Circle(i64, bool), Rect { w: u8, label: String } }
    #[derive(Debug)]
    pub struct Unit;
    #[derive(Debug)]
    pub struct Wrap(i8, f64);
    pub fn run() -> String {
        let n = Named {
            name: String::from("h\u{e9}\"llo\n"),
            tag: '\'',
            at: Point { x: -3, y: 1.5 },
            big: u64::MAX,
        };
        let shapes = [Shape::Dot, Shape::Circle(-1 << 40, true), Shape::Rect { w: 200, label: String::from("box") }];
        let mut out = format!("{:?}|{:?}|{:?}", n, Unit, Wrap(-128, -0.0));
        for s in &shapes {
            out.push_str(&format!("|{:?}", s));
        }
        out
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

same!(open_ranges_and_zip_adapters -> (i32, i32, i32) {
    pub fn run() -> (i32, i32, i32) {
        let xs = [3, 1, 4, 1, 5, 9, 2, 6];
        let a: i32 = (1..).take(4).sum();
        let first = (5..).find(|n| n % 7 == 0).unwrap_or(0);
        let mut c = 0;
        for (x, y) in xs.iter().zip(xs.iter().skip(1).filter(|v| **v > 1)) { c += x * y; }
        let d: i32 = (0..).zip(xs.iter().rev().take(3)).map(|(i, x)| i * x).sum();
        (a + first, c, d)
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

same_text!(string_methods {
    pub fn run() -> String {
        let mut s = String::from("  Hello, W\u{f6}rld!  ");
        let t = s.trim();
        let mut out = String::new();
        out.push_str(t);
        out.push('|');
        out.push_str(&t.to_uppercase());
        out.push_str(&t.to_lowercase());
        out.push_str(&t.to_ascii_uppercase());
        out.push_str(&t.replace("l", "LL"));
        out.push_str(&t.replace("", "."));
        out.push_str(&format!(
            "|{}{}{}",
            t.find("o").unwrap_or(99),
            t.rfind("o").unwrap_or(99),
            t.find("zz").unwrap_or(99)
        ));
        let (a, b) = t.split_at(5);
        out.push_str(b);
        out.push_str(a);
        if let Some(r) = t.strip_prefix("Hello") { out.push_str(r); }
        if let Some(r) = t.strip_suffix("!") { out.push_str(r); }
        if t.strip_suffix("x").is_none() { out.push('n'); }
        out.push_str(s.trim_start());
        out.push_str(s.trim_end());
        out.push_str(&t[7..]);
        out.push_str(&"ab".repeat(3));
        let mut m = String::with_capacity(4);
        m.push_str("abc");
        m.insert(1, '\u{e9}');
        m.insert_str(0, "->");
        let r = m.remove(2);
        m.push(r);
        let p = m.pop();
        m.truncate(4);
        out.push_str(&format!("|{}{}{}{}", m, p.unwrap_or('-'), m.len(), m.is_empty()));
        for c in "a\u{f1}b".chars().rev() { out.push(c); }
        let joined = String::from("x") + "y" + &String::from("z");
        out.push_str(&joined);
        out.push_str(&format!(
            "|{}{}{}{}{}",
            "abc" < "abd",
            "b" > "abc",
            "a".eq_ignore_ascii_case("A"),
            t.is_char_boundary(9),
            t.is_char_boundary(10)
        ));
        out.push_str(&(-17i64).to_string());
        out.push_str(&200u8.to_string());
        out.push_str(&(-1.5f32).to_string());
        out.push_str(&0.1f64.to_string());
        out.push_str(&true.to_string());
        out.push_str(&'\u{e9}'.to_string());
        out.push_str(&"own".to_owned());
        let copy = joined.clone();
        s.clear();
        out.push_str(&format!("[{}]{}", s, copy.as_str()));
        out
    }
});

same!(char_methods -> (u32, u32, u32) {
    pub fn run() -> (u32, u32, u32) {
        let cs = ['a', 'Z', '7', ' ', '\u{e9}', '\u{663}', '_', '\n'];
        let mut bits = 0u32;
        let mut i = 0;
        while i < cs.len() {
            let c = cs[i];
            let mut b = 0u32;
            if c.is_alphabetic() { b |= 1; }
            if c.is_numeric() { b |= 2; }
            if c.is_alphanumeric() { b |= 4; }
            if c.is_whitespace() { b |= 8; }
            if c.is_uppercase() { b |= 16; }
            if c.is_lowercase() { b |= 32; }
            bits = bits * 7 + b;
            i += 1;
        }
        let a = char::from_u32(0x41).map_or(0, |c| c as u32) + char::from_u32(0xD800).map_or(1000, |c| c as u32);
        let d = char::from_digit(7, 10).map_or(0, |c| c as u32) + char::from_digit(11, 16).map_or(0, |c| c as u32)
            + char::from_digit(12, 10).map_or(5000, |c| c as u32);
        (bits, a, d)
    }
});

same!(vec_methods -> (i32, usize, i32) {
    fn names(n: i32) -> Vec<String> {
        let mut v = Vec::new();
        let mut i = 0;
        while i < n { v.push(format!("n{}", i)); i += 1; }
        v
    }
    pub fn run() -> (i32, usize, i32) {
        let mut v: Vec<i32> = Vec::new();
        v.push(3);
        v.push(1);
        v.push(4);
        v.insert(1, 9);
        let r = v.remove(0);
        let s = v.swap_remove(0);
        v.extend_from_slice(&[5, 6, 7]);
        v.truncate(4);
        let p = v.pop().unwrap_or(-1);
        let w = [v[0], v[1], v[2]];
        v.push(100);
        let rep = vec![2i64; 3];
        let empty: Vec<u8> = vec![1; 0];
        let mut sum = 0;
        let mut i = 0;
        while i < w.len() { sum += w[i]; i += 1; }
        let mut list = names(4);
        list.push(String::from("tail"));
        let gone = list.remove(1);
        let mut text = 0usize;
        let mut k = 0;
        while k < list.len() { text += list[k].len(); k += 1; }
        let copies = vec![String::from("ab"); 3];
        let mut nested: Vec<Vec<String>> = Vec::new();
        nested.push(vec![String::from("ab"); 3]);
        nested.push(Vec::new());
        nested[1].push(String::from("xyz"));
        let deep = nested;
        let mut nested: Vec<Vec<String>> = vec![Vec::new()];
        nested.clear();
        (
            r * 1000 + s * 100 + p * 10 + sum,
            text + gone.len() + copies.len() + deep[1][0].len() + deep[0][2].len() + v.capacity().min(1),
            rep[2] as i32 + empty.len() as i32 + v.len() as i32 + nested.len() as i32,
        )
    }
});

same_text!(vec_of_strings_survive_their_frame {
    fn build() -> Vec<String> {
        let mut v = Vec::new();
        let mut i = 0;
        while i < 3 {
            let s = format!("item{}", i * 11);
            v.push(s);
            i += 1;
        }
        let first = v[0].clone();
        v.push(first);
        let arr = [String::from("a"), format!("b{}", v.len())];
        let more = Vec::from(arr);
        let nums = [4u16, 5];
        let small = Vec::from(nums);
        v.push(format!("{}{}{}", more[0], more[1], small[1]));
        v
    }
    fn churn() -> usize {
        let mut n = 0;
        let mut i = 0;
        while i < 4 { let t = format!("garbage{}", i); n += t.len(); i += 1; }
        n
    }
    pub fn run() -> String {
        let v = build();
        let n = churn();
        let mut out = format!("{}:", n);
        let mut i = 0;
        while i < v.len() { out.push_str(&v[i]); out.push(','); i += 1; }
        out
    }
});

same!(float_math -> (f32, f64, f32) {
    pub fn run() -> (f32, f64, f32) {
        let x = 0.7f32;
        let a = x.sqrt() + x.cbrt() + x.sin() + x.cos() + x.tan() + x.asin() + x.acos() + x.atan()
            + x.atan2(1.5) + x.sinh() + x.cosh() + x.tanh() + x.exp() + x.exp2() + x.ln() + x.log(3.0)
            + x.log2() + x.log10() + x.powi(5) + x.powf(1.7) + (-x).abs() + x.hypot(2.0)
            + x.mul_add(2.0, 1.0) + x.min(0.2) + x.max(0.9) + (-7.5f32).rem_euclid(2.0)
            + (-7.5f32).div_euclid(2.0) + x.copysign(-1.0) + (2.5f32).round() + (2.5f32).floor()
            + (-2.5f32).ceil() + (-2.7f32).trunc();
        let y = 1.3f64;
        let b = y.sqrt() + y.cbrt() + y.sin() + y.cos() + y.tan() + (y / 2.0).asin() + (y / 2.0).acos()
            + y.atan() + y.atan2(-0.5) + y.sinh() + y.cosh() + y.tanh() + y.exp() + y.exp2() + y.ln()
            + y.log(7.0) + y.log2() + y.log10() + y.powi(-3) + y.powf(2.2) + y.hypot(4.0)
            + y.mul_add(3.0, -1.0) + y.min(-1.0) + y.max(9.0) + 7.25f64.rem_euclid(-2.0)
            + 7.25f64.div_euclid(-2.0) + y.copysign(-0.0) + (-0.5f64).round() + y.floor() + y.ceil()
            + y.trunc() + f64::from_bits(y.to_bits() + 1) + f64::MAX.sqrt() + f64::EPSILON * 1e15;
        let c = f32::from_bits(x.to_bits() ^ 1) + f32::EPSILON * 1e6 + f32::MIN_POSITIVE * 1e37 + f32::MAX / 1e38;
        (a, b, c)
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
        (
            "pub fn run() -> i32 { let mut s = String::from(\"ab\"); s.remove(5); 0 }",
            0,
        ),
        (
            "pub fn run() -> usize { let s = \"h\u{e9}\"; let t = &s[0..2]; t.len() }",
            0,
        ),
        (
            "pub fn run() -> usize { let mut v: Vec<i32> = Vec::new(); v.push(1); v.remove(3) as usize }",
            0,
        ),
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

same!(str_basics -> (usize, bool, u32) {
    pub fn run() -> (usize, bool, u32) {
        let s = "hello world";
        let mut vowels = 0u32;
        for c in s.chars() { if c == 'o' || c == 'e' { vowels += 1; } }
        let mut sum = 0u32;
        for b in s.bytes() { sum += b as u32; }
        let t = format!("{}-{:>4}|{:x}|{:?}", s, 7, 255, 'q');
        (s.len() + t.len(), s.starts_with("he") && s.contains("wor") && s != "x", vowels * 1000 + sum % 1000)
    }
});

// ------------------------------------------------------------------ formatting flags

same_text!(fmt_flags_i8 {
    fn one(out: &mut String, v: i8) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 7, -1, -5, i8::MIN, i8::MAX] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_i16 {
    fn one(out: &mut String, v: i16) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, -1, -300, i16::MIN, i16::MAX] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_i32 {
    fn one(out: &mut String, v: i32) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 7, -5, -1, i32::MIN, i32::MAX, 1234500] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_i64 {
    fn one(out: &mut String, v: i64) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, -1, i64::MIN, i64::MAX, 1 << 40] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_u8 {
    fn one(out: &mut String, v: u8) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 9, u8::MAX] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_u16 {
    fn one(out: &mut String, v: u16) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 40000, u16::MAX] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_u32 {
    fn one(out: &mut String, v: u32) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 255, u32::MAX] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_u64 {
    fn one(out: &mut String, v: u64) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 12345678901, u64::MAX] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_usize {
    fn one(out: &mut String, v: usize) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0, 77] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_isize {
    fn one(out: &mut String, v: isize) {
        out.push_str(&format!("{0}|{0:5}|{0:<5}|{0:^6}|{0:>5}|{0:*^9}|{0:-<4}|{0:+}|{0:+6}|{0:06}|{0:+06}|{0:<06}|{0:^+07}|{0:x}|{0:X}|{0:#x}|{0:#X}|{0:#010x}|{0:x>8x}|{0:b}|{0:#b}|{0:#012b}|{0:^#14b}|{0:o}|{0:#o}|{0:+o}|{0:08o}|{0:e}|{0:E}|{0:.2e}|{0:+012.1e}|{0:<9E}|{0:?}|{0:5?}|{0:+?}|{0:06?}|{0:.3}|{0:+.1}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        // Non-negative only: `isize` is 32 bits in the VM, so the radix digits
        // of a negative value differ from a 64-bit host (`fmt_isize_signed`).
        for v in [0, 9, 123] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_isize_signed {
    pub fn run() -> String {
        let v: isize = -9;
        format!("{}|{:5}|{:+}|{:06}|{:<5}|{:e}|{:?}", v, v, v, v, v, v, v)
    }
});

same_text!(fmt_flags_f32 {
    fn one(out: &mut String, v: f32) {
        out.push_str(&format!("{0}|{0:8}|{0:<8}|{0:^9}|{0:*>10}|{0:+}|{0:08}|{0:+09.2}|{0:<+08.1}|{0:.0}|{0:.3}|{0:^12.4}|{0:e}|{0:E}|{0:.2e}|{0:12.3e}|{0:+E}|{0:011.2e}|{0:?}|{0:8?}|{0:+?}|{0:.1?}|{0:010.3?}|{0:<+9?}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0.0, -0.0, 1.5, -2.25, 1e20, 1.0e-7, f32::MAX, f32::INFINITY, -f32::INFINITY, f32::NAN] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_f64 {
    fn one(out: &mut String, v: f64) {
        out.push_str(&format!("{0}|{0:8}|{0:<8}|{0:^9}|{0:*>10}|{0:+}|{0:08}|{0:+09.2}|{0:<+08.1}|{0:.0}|{0:.3}|{0:^12.4}|{0:e}|{0:E}|{0:.2e}|{0:12.3e}|{0:+E}|{0:011.2e}|{0:?}|{0:8?}|{0:+?}|{0:.1?}|{0:010.3?}|{0:<+9?}\n", v));
    }
    pub fn run() -> String {
        let mut out = String::new();
        for v in [0.0, -0.0, 2.5, -1234.5678, 1e300, 5e-324, f64::NEG_INFINITY, f64::NAN] {
            one(&mut out, v);
        }
        out
    }
});

same_text!(fmt_flags_text {
    pub fn run() -> String {
        let s = "h\u{e9}llo";
        let c = '\u{e9}';
        let t = String::from("tab\t\"q\"");
        format!(
            "{}|{:8}|{:<8}|{:^9}|{:*>8}|{:.2}|{:^9.3}|{:08}|{:?}|{:10?}|{:?}\n\
             {}|{:4}|{:^5}|{:->4}|{:?}|{:5?}|{:04}\n\
             {}|{:7}|{:^8}|{:_>7}|{:?}|{:<7?}|{:07}",
            s, s, s, s, s, s, s, s, s, s, t,
            c, c, c, c, c, c, c,
            true, false, true, false, true, false, true
        )
    }
});

same!(framework_calls_in_constants_are_substituted -> i32 {
    use mirui::types::Fixed;
    const SIZE: Fixed = Fixed::from_int(6);
    pub fn run() -> i32 {
        (SIZE + Fixed::from_int(1)).to_int()
    }
});

same!(fixed_by_integer_uses_the_native_operator -> i32 {
    use mirui::types::Fixed;
    pub fn run() -> i32 {
        let f = Fixed::from_int(7);
        let n: i32 = 3;
        ((f * 2) / n + f * n).to_int()
    }
});

same!(or_patterns_bind_from_each_alternative -> (i32, i32, i32) {
    #[derive(Clone, Copy)]
    pub enum Packet {
        Empty,
        Alpha(i32),
        Beta(i32),
    }
    fn pick(which: i32) -> i32 {
        let p = if which == 1 {
            Packet::Alpha(41)
        } else if which == 2 {
            Packet::Beta(82)
        } else {
            Packet::Empty
        };
        match p {
            Packet::Alpha(v) | Packet::Beta(v) => v + 1,
            Packet::Empty => 0,
        }
    }
    pub fn run() -> (i32, i32, i32) {
        (pick(1), pick(2), pick(3))
    }
});

/// Module-level framework items resolve at their defining path, through a
/// module import, and through the prelude re-export.
#[test]
fn framework_items_resolve_at_module_paths() {
    let src = r#"
        use mirui::anim::ease;
        pub fn run() {
            let _a = ease::OUT;
            let _b = mirui::anim::ease::LINEAR;
            let _c = SNAPPY;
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
