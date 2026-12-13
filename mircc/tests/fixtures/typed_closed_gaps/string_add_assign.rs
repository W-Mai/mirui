// The implicit receiver of += permits a shared read while evaluating
// the argument. The string is mutated only after that read ends.
// expect: 3
fn probe() -> i32 {
    let mut s = String::from("a");
    s += if s.len() == 1 { "bc" } else { "d" };
    s.len() as i32
}
