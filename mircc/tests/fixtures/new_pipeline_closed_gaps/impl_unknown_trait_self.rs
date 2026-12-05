// An impl of a trait that cannot be found reports the trait once, as
// rustc does, not also every `self` parameter of its methods.
// expect-errors: 1
struct Archive;

impl Codec for Archive {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(1);
    }

    fn apply(&self, value: &mut i32) {
        *value = 2;
    }
}

fn probe() -> i32 {
    0
}
