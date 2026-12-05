// A reference stored in a struct is rejected by design; the help says
// what to store instead.
// expect-errors: 1
// help-contains: store the value itself, or an index or key
struct View<'a> {
    cells: &'a [i32],
    current: &'a mut i32,
}

pub fn probe() -> i32 {
    0
}
