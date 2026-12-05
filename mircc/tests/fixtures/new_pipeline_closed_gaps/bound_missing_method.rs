// A trait method on a type parameter needs the trait among its bounds.
// expect-errors: 1
trait Area {
    fn area(&self) -> i32;
}

struct Sq(i32);

impl Area for Sq {
    fn area(&self) -> i32 {
        self.0 * self.0
    }
}

fn total<T>(xs: &[T]) -> i32 {
    let mut n = 0;
    for x in xs {
        n += x.area();
    }
    n
}

pub fn probe() -> i32 {
    total(&[Sq(2), Sq(3)])
}
