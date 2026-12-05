// Look-alikes rustc accepts: a borrow ends at its last use (NLL), disjoint
// fields borrow apart, a method's receiver is borrowed in two phases
// (`v.push(v.len())`), shared borrows coexist, and a reference reassigned
// no longer holds its old borrow.
// expect: 31
struct Pt {
    x: i32,
    y: i32,
}

fn probe() -> i32 {
    let mut v = vec![1, 2];
    v.push(v.len() as i32);

    let r = &mut v;
    r.push(4);
    let a = v.len() as i32;

    let s1 = &v;
    let s2 = &v;
    let b = (s1.len() + s2.len()) as i32;
    v.push(b);

    let mut p = Pt { x: 1, y: 2 };
    let mx = &mut p.x;
    let my = &mut p.y;
    *mx += 1;
    *my += 1;
    let c = p.x + p.y;

    let mut x = 1;
    let rx = &x;
    let d = *rx;
    x = 5;

    let mut cur = &v;
    let w = vec![9];
    let e = cur.len() as i32;
    cur = &w;
    v.push(1);
    let f = cur[0];

    let mut k = 0;
    {
        let mut inc = || k += 1;
        inc();
        inc();
    }
    let g = k;

    let mut n = 0;
    for i in 0..v.len() {
        n += v[i];
        v[i] = 0;
    }
    let h = n - 13 - 9 - 8 - 2;

    let mut q = vec![1];
    let first = q[0];
    q.push(first);
    let i = q.len() as i32 - 2;

    let sh = &q;
    q.push(sh.len() as i32);
    let j = q.len() as i32 - 3;

    a + b + c + d + x + e + f + g + h + i + j + 6
}
