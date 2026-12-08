// The type given for an associated type must satisfy its bounds (E0277).
// expect-errors: 1
// help-contains: implement the trait
trait Shape {
    type Unit: Copy;
    fn unit(&self) -> Self::Unit;
}

struct Name(i32);

struct S;

impl Shape for S {
    type Unit = Name;
    fn unit(&self) -> Name {
        Name(1)
    }
}

pub fn probe() -> i32 {
    S.unit().0
}
