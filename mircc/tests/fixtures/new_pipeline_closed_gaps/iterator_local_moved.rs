// An iterator local consumed twice is rejected, as rustc rejects the
// second use of the moved value.
// expect-errors: 1
fn probe() -> i32 {
    let v = [1, 2, 3];
    let it = v.iter().map(|x| x * 2);
    let a = it.count() as i32;
    let b = it.count() as i32;
    a + b
}
