// An item declared in a block is not visible outside it (E0425).
// expect-errors: 1
fn f() -> i32 {
    {
        const K: i32 = 3;
    }
    K
}

pub fn probe() -> i32 {
    f()
}
