// A byte string literal is rejected; the message suggests `[u8; N]` but the
// attached help is the unrelated `rewrite with if, match, loop and plain
// function calls`.
// expect-errors: 1
// help-not: rewrite with
fn probe() -> i32 {
    let b = b"ab";
    b.len() as i32
}
