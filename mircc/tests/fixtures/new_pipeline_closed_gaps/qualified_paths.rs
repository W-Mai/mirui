// Qualified paths in expressions and types: `<T as Tr>::f`,
// `<T as Tr>::CONST`, `<T>::f`, `<T as Tr>::Assoc`, and the trait choosing
// between two methods of the same name.
// expect: 0
trait Shape {
    type Unit;
    const SIDES: i32;
    fn unit(&self) -> Self::Unit;
    fn make(n: i32) -> Self;
}

trait Label {
    fn id(&self) -> i32;
}

trait Code {
    fn id(&self) -> i32;
}

#[derive(Clone, Copy)]
struct Sq(i32);

impl Sq {
    fn new(n: i32) -> Sq {
        Sq(n)
    }
}

impl Shape for Sq {
    type Unit = i32;
    const SIDES: i32 = 4;
    fn unit(&self) -> i32 {
        self.0
    }
    fn make(n: i32) -> Sq {
        Sq(n * 10)
    }
}

impl Label for Sq {
    fn id(&self) -> i32 {
        100
    }
}

impl Code for Sq {
    fn id(&self) -> i32 {
        1000
    }
}

fn first<T: Shape>(x: &T) -> <T as Shape>::Unit {
    <T as Shape>::unit(x)
}

fn sides<T: Shape>() -> i32 {
    <T as Shape>::SIDES
}

fn build<T: Shape>(n: i32) -> T {
    <T as Shape>::make(n)
}

pub fn probe() -> i32 {
    let s = <Sq>::new(3);
    let u: <Sq as Shape>::Unit = <Sq as Shape>::unit(&s);
    let b: Sq = build(2);
    let f = <Sq as Label>::id;
    let total = u + first(&s) + sides::<Sq>() + <Sq as Shape>::SIDES + b.0
        + <Sq as Label>::id(&s) + <Sq as Code>::id(&s) + f(&s);
    total - 1234
}
