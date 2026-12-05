// A placeholder whose argument already failed to type adds no
// "`{error}` cannot be formatted" diagnostic on top of the original error.
// expect-errors: 1
fn probe() -> i32 {
    let s = format!("{}", missing());
    s.len() as i32
}
