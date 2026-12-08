// A returned iterator borrows its receiver until it is consumed; rustc
// reports E0502 for changing the receiver in between.
// expect-errors: 1
struct Fx {
    v: Vec<i32>,
}

impl Fx {
    fn all(&self) -> impl Iterator<Item = i32> + '_ {
        self.v.iter().map(|x| *x)
    }
}

fn probe() -> i32 {
    let mut fx = Fx { v: vec![1] };
    let it = fx.all();
    fx.v.clear();
    it.count() as i32
}
