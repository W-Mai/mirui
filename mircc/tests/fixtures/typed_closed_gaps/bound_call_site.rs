// A concrete type that does not implement a bound is reported at the call.
// expect-errors: 1
// help-contains: implement the trait
trait Area {
    fn area(&self) -> i32;
}

struct Sq(i32);

fn total<T: Area>(xs: &[T]) -> i32 {
    let mut n = 0;
    for x in xs {
        n += x.area();
    }
    n
}

pub fn probe() -> i32 {
    total(&[Sq(2), Sq(3)])
}
