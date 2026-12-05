// Borrows conflict as rustc's borrow checker sees them: a place is not
// used, assigned or borrowed again while a conflicting borrow of it is
// still used later. Each function below has one error.
// expect-errors: 11
struct Pt {
    x: i32,
    y: i32,
}

fn bump(v: &mut Vec<i32>, n: usize) {
    v.push(n as i32);
}

fn two_mutable_borrows() -> i32 {
    let mut v = vec![1];
    let a = &mut v;
    let b = &mut v;
    b.push(2);
    a.push(3);
    v.len() as i32
}

fn mutable_while_shared() -> i32 {
    let mut v = vec![1];
    let r = &v;
    v.push(2);
    r.len() as i32
}

fn shared_while_mutable() -> i32 {
    let mut v = vec![1];
    let m = &mut v;
    let n = v.len();
    m.push(2);
    n as i32
}

fn assign_while_borrowed() -> i32 {
    let mut x = 1;
    let r = &x;
    x = 2;
    *r + x
}

fn use_while_mutably_borrowed() -> i32 {
    let mut p = Pt { x: 1, y: 2 };
    let m = &mut p.x;
    let s = p.x + 1;
    *m += 1;
    s + p.y
}

fn move_while_borrowed() -> usize {
    let s = String::from("a");
    let r = &s;
    let t = s;
    r.len() + t.len()
}

fn explicit_mut_argument_is_not_two_phase() -> i32 {
    let mut v = vec![1];
    bump(&mut v, v.len());
    v.len() as i32
}

fn same_place_twice_in_one_call() -> i32 {
    let mut a = vec![1];
    pair(&mut a, &a);
    a.len() as i32
}

fn pair(x: &mut Vec<i32>, y: &Vec<i32>) {
    x.push(y.len() as i32);
}

fn closure_holds_mutable_borrow() -> i32 {
    let mut x = 1;
    let mut inc = || x += 1;
    let y = x;
    inc();
    y
}

fn push_while_iterating() -> i32 {
    let mut v = vec![1, 2];
    let mut n = 0;
    for x in v.iter() {
        n += *x;
        v.push(n);
    }
    n
}

fn iterator_local_outlives_push() -> i32 {
    let mut v = vec![1, 2];
    let doubled = v.iter().map(|x| x * 2);
    v.push(3);
    doubled.count() as i32
}
