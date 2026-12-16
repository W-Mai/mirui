// expect-errors: 1
fn probe() -> i32 {
    let mut text = String::from("x");
    let bytes = text.as_bytes();
    text.clear();
    bytes[0] as i32
}
