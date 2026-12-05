// An iterator value moves when it is consumed; rustc reports E0382.
// expect-errors: 1
const KINDS: [i32; 2] = [3, 1];

fn kinds() -> impl Iterator<Item = i32> {
    KINDS.into_iter().map(|k| k * 10)
}

fn probe() -> i32 {
    let it = kinds();
    let a: i32 = it.sum();
    let b: i32 = it.sum();
    a + b
}
