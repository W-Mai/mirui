// rustc accepts passing an iterator to an `impl Iterator` parameter;
// dynamic modules only consume, bind or return iterator values, and report
// a single M0311 with actionable help without leaking a second internal error.
// expect-errors: 1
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
