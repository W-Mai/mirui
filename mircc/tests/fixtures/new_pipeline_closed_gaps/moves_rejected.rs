// A value whose type is not `Copy` is used once by value, as rustc's
// borrow checker enforces: each function below has one error.
// expect-errors: 9
struct Pair {
    name: String,
    tag: String,
}

fn take(s: String) -> usize {
    s.len()
}

fn use_after_move() -> usize {
    let s = String::from("a");
    let t = s;
    t.len() + s.len()
}

fn move_in_loop() -> usize {
    let s = String::from("a");
    let mut n = 0;
    for _ in 0..2 {
        n += take(s);
    }
    n
}

fn moved_in_one_branch(c: bool) -> usize {
    let s = String::from("a");
    if c {
        take(s);
    }
    s.len()
}

fn whole_after_partial_move() -> usize {
    let p = Pair { name: String::from("a"), tag: String::from("b") };
    let n = p.name;
    let q = p;
    n.len() + q.tag.len()
}

fn out_of_borrow(p: &Pair) -> String {
    p.name
}

fn out_of_index() -> usize {
    let v = vec![String::from("a")];
    let s = v[0];
    s.len()
}

fn into_closure() -> usize {
    let s = String::from("a");
    let f = move || s.len();
    f() + s.len()
}

fn by_value_receiver() -> bool {
    let o = Some(String::from("a"));
    let s = o.unwrap();
    s.is_empty() && o.is_some()
}

fn out_of_match_on_reference(p: &Option<String>) -> usize {
    match *p {
        Some(s) => s.len(),
        None => 0,
    }
}

fn probe() -> i32 {
    let p = Pair { name: String::new(), tag: String::new() };
    (use_after_move()
        + move_in_loop()
        + moved_in_one_branch(true)
        + whole_after_partial_move()
        + out_of_borrow(&p).len()
        + out_of_index()
        + into_closure()
        + out_of_match_on_reference(&None)) as i32
        + by_value_receiver() as i32
}
