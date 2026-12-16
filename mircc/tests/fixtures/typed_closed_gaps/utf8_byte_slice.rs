// expect: 374
fn bytes(s: &str) -> &[u8] {
    s.as_bytes()
}

fn probe() -> i32 {
    let text = String::from("aé!");
    let raw = bytes(&text);
    let mut sum = 0;
    for byte in &raw[1..3] {
        sum += *byte as i32;
    }
    let empty = "".as_bytes();
    if empty.is_empty() {
        sum += text.as_bytes().len() as i32 + "λa".as_bytes().len() as i32 * 2;
    }
    sum
}
