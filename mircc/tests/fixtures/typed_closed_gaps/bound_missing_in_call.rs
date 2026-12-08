// Calling a bounded generic function from a generic one needs the bound
// there too; reported once, at the call in the definition.
// expect-errors: 1
// help-contains: add the missing bound
trait Area {
    fn area(&self) -> i32;
}

struct Sq(i32);

impl Area for Sq {
    fn area(&self) -> i32 {
        self.0
    }
}

fn inner<T: Area>(x: &T) -> i32 {
    x.area()
}

fn outer<T>(x: &T) -> i32 {
    inner(x)
}

pub fn probe() -> i32 {
    outer(&Sq(1)) + outer(&Sq(2))
}
