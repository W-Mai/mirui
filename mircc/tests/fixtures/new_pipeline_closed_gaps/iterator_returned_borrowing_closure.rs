// A returned iterator's closure must own what it captures; rustc reports
// E0373 and suggests `move`.
// expect-errors: 1
// help-contains: add `move`
fn shifted(xs: &[i32], k: i32) -> impl Iterator<Item = i32> + '_ {
    xs.iter().map(|x| x + k)
}

fn probe() -> i32 {
    shifted(&[1], 2).count() as i32
}
