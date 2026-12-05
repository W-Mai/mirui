// `collect` with no collection type from its context is rustc's
// "type annotations needed", with the annotation to write.
// expect-errors: 1
// help-contains: `.collect::<Vec<_>>()`
pub fn probe() -> i32 {
    let doubled = [1, 2, 3].iter().map(|x| x * 2).collect();
    let v: Vec<i32> = doubled;
    v.len() as i32
}
