// A body that already reported an error reports no "type annotations
// needed" for the types the error left unknown, as rustc does.
// expect-errors: 1
fn first<T: Clone>(xs: Vec<T>) -> T {
    xs[0].clone()
}

pub fn probe() -> i32 {
    let mut found = Vec::new();
    found.push(lookup(3));
    let one = first(found);
    let two = one.clone();
    two.len() as i32
}
