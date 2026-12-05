// A method of `Option` or `Vec` named by its path: as an adapter argument
// and called with its receiver first. Native: 2 * 1000 + 1 * 100 + 3 * 10 + 1 = 2131.
// expect: 2131
fn probe() -> i32 {
    let slots = [Some(1), None, Some(3)];
    let filled = slots.iter().filter(|s| Option::is_some(s)).count() as i32;
    let empty = slots.iter().filter(|s| s.is_none()).count() as i32;
    let any = slots.iter().any(Option::is_some);
    let all = slots.iter().all(Option::is_some);
    let v = vec![1, 2, 3];
    let len = Vec::len(&v) as i32;
    filled * 1000 + empty * 100 + len * 10 + any as i32 + all as i32
}
