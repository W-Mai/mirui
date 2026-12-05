// Implementing a trait needs an impl of each supertrait (E0277).
// expect-errors: 2
// help-contains: implement the trait
trait Named {
    fn name(&self) -> i32;
}

trait Greeter: Named {
    fn greet(&self) -> i32 {
        self.name() + 1
    }
}

struct G;

impl Greeter for G {}

pub fn probe() -> i32 {
    G.greet()
}
