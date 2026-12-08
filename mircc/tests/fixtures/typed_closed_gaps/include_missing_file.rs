// A file that `include_str!` cannot read is an error, as in Rust.
// expect-errors: 1
fn probe() -> i32 {
    let text = include_str!("byte_strings/no_such_file.txt");
    text.len() as i32
}
