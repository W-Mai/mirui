// An associated type of a type parameter is known only through its
// bounds, so it cannot be cast even when every impl makes it an integer.
// expect-errors: 1
trait Shape {
    type Unit;
    fn size(&self) -> Self::Unit;
}

struct Tri(i16);

impl Shape for Tri {
    type Unit = i16;
    fn size(&self) -> i16 {
        self.0
    }
}

fn first<S: Shape>(xs: &[S]) -> i32 {
    xs[0].size() as i32
}

pub fn probe() -> i32 {
    first(&[Tri(3)])
}
