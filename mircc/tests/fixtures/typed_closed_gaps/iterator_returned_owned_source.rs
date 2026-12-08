// A returned iterator cannot borrow a value the function owns; rustc
// reports E0597 (`v` does not live long enough).
// expect-errors: 1
fn owned(v: Vec<i32>) -> impl Iterator<Item = i32> {
    v.iter().map(|x| *x)
}

fn probe() -> i32 {
    owned(vec![1]).count() as i32
}
