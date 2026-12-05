// The impl takes `self` by value where the trait borrows it (E0053).
// expect-errors: 1
trait Get {
    fn get(&self) -> i32;
}

#[derive(Clone, Copy)]
struct G(i32);

impl Get for G {
    fn get(self) -> i32 {
        self.0
    }
}

pub fn probe() -> i32 {
    G(5).get()
}
