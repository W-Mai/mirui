// A byte string literal is accepted, as in Rust (it used to be rejected
// with an unrelated help).
// expect: 2
fn probe() -> i32 {
    let b = b"ab";
    b.len() as i32
}
