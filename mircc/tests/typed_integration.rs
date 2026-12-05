//! The typed pipeline compiles plain functions and constants inside the
//! module the role lowering produces; `ui!` handlers and model methods call
//! them like any other function, and the result matches the native build.

mod support;

use mircc::Compiler;
use support::conformance::Dual;

mod helpers {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        const SCALE: i32 = 3;

        #[derive(Clone, Copy)]
        struct Pair {
            a: i32,
            b: i32,
        }

        fn weigh(p: Pair) -> i32 {
            p.a * SCALE + p.b
        }

        fn probe(n: i32) -> i32 {
            let mut total = 0;
            for i in 0..n {
                total += weigh(Pair { a: i, b: 1 });
            }
            let wrap: u8 = 250;
            total + wrap.wrapping_add(10) as i32
        }

        #[model]
        pub struct Tally {
            #[observe]
            pub n: u8,
        }

        #[model]
        impl Tally {
            pub fn new() -> Self {
                Self { n: 250 }
            }
            pub fn step(&mut self) {
                self.n = self.n.wrapping_add(7);
            }
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
            pub tally: model!(owned Tally),
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self {
                    v: 0,
                    tally: Tally::new().into(),
                }
            }
            fn base(&self) -> i32 {
                self.v + self.tally.n() as i32
            }
            pub fn run(&mut self) {
                self.tally.step();
                self.v = probe(4) + self.base();
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go") on Tap { m.run(); }
                }
            }
        }
    });

    #[test]
    fn model_methods_call_typed_helpers() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "61");
    }
}

mod boxed_fields {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Mode {
            Off,
            Level(i32),
            Max,
        }

        fn next(mode: Mode) -> Mode {
            match mode {
                Mode::Off => Mode::Level(1),
                Mode::Level(n) if n < 3 => Mode::Level(n + 1),
                Mode::Level(_) => Mode::Max,
                Mode::Max => Mode::Off,
            }
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub mode: Mode,
            #[observe]
            pub last: Option<i32>,
            #[observe]
            pub score: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { mode: Mode::Off, last: None, score: 0 }
            }
            pub fn level(&self) -> Option<i32> {
                match self.mode {
                    Mode::Level(n) => Some(n),
                    _ => None,
                }
            }
            pub fn run(&mut self) {
                self.mode = next(self.mode);
                if let Some(n) = self.level() {
                    self.last = Some(n * 10);
                }
                self.score = match (self.mode, self.last) {
                    (Mode::Max, Some(v)) => v + 100,
                    (_, Some(v)) => v,
                    (_, None) => -1,
                };
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.score())
                    Text (id: "max", capacity: 32, "{}", m.mode() == Mode::Max)
                    Button (id: "go", "go") on Tap { m.run(); }
                }
            }
        }
    });

    #[test]
    fn enum_and_option_fields_cross_into_role_code() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        let mut seen = Vec::new();
        for _ in 0..5 {
            dual.tap("go");
            seen.push((dual.same_text("out"), dual.same_text("max")));
        }
        assert_eq!(seen[3], ("130".to_string(), "true".to_string()), "{seen:?}");
    }
}

mod generics {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        fn largest<T: PartialOrd + Copy>(xs: &[T]) -> T {
            let mut best = xs[0];
            for &x in xs {
                if x > best {
                    best = x;
                }
            }
            best
        }

        fn label<'a>(on: bool, a: &'a str, b: &'a str) -> &'a str {
            if on { a } else { b }
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 0 }
            }
            pub fn run(&mut self) {
                let w = largest(&[2u8, 7, 5]) as i32;
                let s = label(self.v > 0, "yes", "no").len() as i32;
                self.v = largest(&[self.v, w]) * 10 + s;
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go") on Tap { m.run(); }
                }
            }
        }
    });

    #[test]
    fn generic_helpers_are_monomorphized() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "723");
    }
}

mod model_init {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        use mirui::ui::widgets::TextDocument;

        fn seed(n: i32) -> i64 {
            (n as i64) << 33
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
            pub big: i64,
            pub tags: (u8, i16),
            pub name: String,
            pub notes: model!(owned TextDocument),
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                let mut d = TextDocument::new();
                d.set_capacity(64).unwrap();
                d.set_text("Draft").unwrap();
                let mut v = 0;
                for i in 0..4 {
                    v += i;
                }
                Self {
                    v,
                    big: seed(3),
                    tags: (7, -2),
                    name: String::from("ab"),
                    notes: d.into(),
                }
            }
            pub fn run(&mut self) {
                self.v = (self.big >> 33) as i32 * 100
                    + self.tags.0 as i32 * 10
                    + self.tags.1 as i32
                    + self.name.len() as i32 * 1000
                    + self.notes.len() as i32 * 10000;
            }
            pub fn edit(&mut self) {
                if self.notes.set_text(&self.name).is_ok() {
                    self.v = self.notes.len() as i32 + self.notes.revision() as i32 * 10;
                }
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go") on Tap { m.run(); }
                    Button (id: "edit", "edit") on Tap { m.edit(); }
                }
            }
        }
    });

    #[test]
    fn new_runs_as_the_model_init() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        assert_eq!(dual.same_text("out"), "6");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "52368");
        dual.tap("edit");
        assert_eq!(dual.same_text("out"), "22");
    }
}

mod generic_types {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        struct Pair<T> {
            a: T,
            b: T,
        }

        impl<T> Pair<T> {
            fn new(a: T, b: T) -> Self {
                Pair { a, b }
            }
        }

        impl<T: Copy + PartialOrd> Pair<T> {
            fn max(&self) -> T {
                if self.a > self.b { self.a } else { self.b }
            }
            fn swap(&mut self) {
                let t = self.a;
                self.a = self.b;
                self.b = t;
            }
        }

        enum Slot<T> {
            Empty,
            Full(T),
        }

        impl<T: Copy> Slot<T> {
            fn or(&self, d: T) -> T {
                match self {
                    Slot::Empty => d,
                    Slot::Full(x) => *x,
                }
            }
        }

        fn above<T>(xs: &[T], t: T) -> i32
        where
            T: Copy + PartialOrd,
        {
            let mut n = 0;
            for &x in xs {
                if x > t {
                    n += 1;
                }
            }
            n
        }

        fn sum_n<const N: usize>(xs: [i32; N]) -> i32 {
            let mut s = 0;
            let mut i = 0;
            while i < N {
                s += xs[i];
                i += 1;
            }
            s * N as i32
        }

        struct Grid<const W: usize> {
            cells: [u8; W],
        }

        impl<const W: usize> Grid<W> {
            fn filled(v: u8) -> Self {
                Grid { cells: [v; W] }
            }
            fn width(&self) -> usize {
                W
            }
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 0 }
            }
            pub fn run(&mut self) {
                let mut p = Pair::new(3, 9);
                p.swap();
                let q = Pair::<u8>::new(4, 2);
                let nested = Pair::new(Pair::new(1i16, 2), Pair::new(5, 0));
                let slots = [Slot::Full(4u8), Slot::Empty];
                let g = Grid::<4>::filled(2);
                let a = p.max() + p.a + q.max() as i32;
                let b = (nested.a.max() + nested.b.max()) as i32;
                let c = (slots[0].or(1) + slots[1].or(2)) as i32 + above(&[1.5, 3.0, 4.5], 2.0);
                let d = sum_n([1, 2, 3]) + (g.width() as i32) * (g.cells[3] as i32);
                self.v = self.v * 1000 + a * 100 + b * 10 + c + d;
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go") on Tap { m.run(); }
                }
            }
        }
    });

    #[test]
    fn generic_types_are_monomorphized() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "2304");
        dual.tap("go");
        assert_eq!(dual.same_text("out"), "2306304");
    }
}

mod trait_bounds {
    use super::{Compiler, Dual};

    crate::dual_module!(module {
        use std::ops::{Add, Mul, Neg};

        trait Shape {
            fn sides(&self) -> u32;
            fn double(&self) -> u32 {
                self.sides() * 2
            }
        }

        trait Named: Shape {
            type Unit;
            const ID: i32;
            fn unit(&self) -> Self::Unit;
            fn tag(&self) -> i32 {
                Self::ID + self.sides() as i32
            }
        }

        trait Convert<T> {
            fn convert(&self) -> T;
        }

        struct Sq(i32);

        impl Shape for Sq {
            fn sides(&self) -> u32 {
                4
            }
        }

        impl Named for Sq {
            type Unit = i16;
            const ID: i32 = 100;
            fn unit(&self) -> i16 {
                self.0 as i16
            }
        }

        impl Convert<i32> for Sq {
            fn convert(&self) -> i32 {
                self.0 * 3
            }
        }

        impl Convert<u8> for Sq {
            fn convert(&self) -> u8 {
                self.0 as u8 + 1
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

        fn total<S: Shape>(xs: &[S]) -> u32 {
            let mut n = 0;
            for x in xs {
                n += x.double();
            }
            n
        }

        fn tags<T>(xs: &[T]) -> i32
        where
            T: Named,
        {
            let mut n = 0;
            for x in xs {
                n += x.tag();
            }
            n
        }

        fn units<T: Named>(xs: &[T]) -> Vec<T::Unit> {
            let mut v = Vec::new();
            for x in xs {
                v.push(x.unit());
            }
            v
        }

        fn sum_all<T: Add<Output = T> + Copy>(xs: &[T], zero: T) -> T {
            let mut acc = zero;
            for &x in xs {
                acc = acc + x;
            }
            acc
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

        fn via<T, C: Convert<T>>(c: &C) -> T {
            c.convert()
        }

        #[model(export)]
        pub struct P {
            #[observe]
            pub v: i32,
        }

        #[model]
        impl P {
            pub fn new() -> Self {
                Self { v: 0 }
            }
            pub fn run(&mut self) {
                let sq = Sq(2);
                let w = Wrap { inner: Wrap { inner: Sq(1) } };
                let a = total(&[Sq(0), Sq(0)]) as i32 + w.double() as i32;
                let b = tags(&[Sq(5)]);
                let u = units(&[Sq(3), Sq(4)]);
                let c: i32 = sq.convert();
                let d: u8 = via(&sq);
                let v = sum_all(&[V2 { x: 1, y: 2 }, V2 { x: 3, y: 4 }], V2 { x: 0, y: 0 });
                let m = -(v * 2);
                let e = largest(&[3, 9, 4]) + (v == v) as i32;
                self.v = self.v + a * 1000 + b * 10 + (u[0] + u[1]) as i32 + c + d as i32 + m.x + m.y + e;
            }
        }

        #[compose(export)]
        pub fn panel(m: model!(P)) -> Entity {
            ui! {
                Column {
                    Text (id: "out", capacity: 32, "{}", m.v())
                    Button (id: "go", "go") on Tap { m.run(); }
                }
            }
        }
    });

    #[test]
    fn bounded_generics_and_traits_run_alike() {
        let compiler = Compiler::new().with_new_pipeline();
        let mut dual = Dual::with_compiler(
            &compiler,
            module::SOURCE,
            "panel",
            (160, 80),
            |app, root| {
                let model = app.add_model(module::P::new()).finish();
                app.compose(root, module::panel(model));
            },
        );
        dual.tap("go");
        let first = dual.same_text("out");
        dual.tap("go");
        let second = dual.same_text("out");
        assert_eq!((first.as_str(), second.as_str()), ("29046", "58092"));
    }
}
