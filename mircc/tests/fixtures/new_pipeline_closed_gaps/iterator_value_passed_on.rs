// rustc accepts passing an iterator to an `impl Iterator` parameter;
// dynamic modules only consume, bind or return iterator values, and say
// how to pass one on. (The generic callee instantiated with the value
// reports a second, internal error; to be silenced.)
// expect-errors: 2
// help-contains: collect::<Vec<_>>()
const KINDS: [i32; 2] = [3, 1];

fn kinds() -> impl Iterator<Item = i32> {
    KINDS.into_iter().map(|k| k * 10)
}

fn total(it: impl Iterator<Item = i32>) -> i32 {
    it.sum()
}

fn probe() -> i32 {
    total(kinds())
}
