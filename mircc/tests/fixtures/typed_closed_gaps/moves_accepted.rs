// Look-alikes rustc accepts: a value assigned again after its move, moves
// in different branches, a moved field next to a used one, `Copy` values,
// borrows and clones, and a move right before leaving the loop.
// expect: 25
#[derive(Clone)]
struct Pair {
    name: String,
    tag: String,
}

#[derive(Clone, Copy)]
struct Pt {
    x: i32,
}

fn take(s: String) -> usize {
    s.len()
}

fn probe() -> i32 {
    let mut s = String::from("ab");
    let a = take(s);
    s = String::from("abc");
    let b = take(s);

    let t = String::from("x");
    let c = if a > 1 { take(t) } else { take(t) + 1 };

    let p = Pair { name: String::from("nm"), tag: String::from("tag") };
    let n = p.name;
    let d = n.len() + p.tag.len();

    let pt = Pt { x: 2 };
    let q = pt;
    let e = (pt.x + q.x) as usize;

    let u = String::from("uu");
    let r = &u;
    let f = r.len() + u.len() + take(u.clone()) + take(u);

    let o = Some(String::from("o"));
    let g = match &o {
        Some(v) => v.len(),
        None => 0,
    } + o.map(|v| v.len()).unwrap_or(0);

    let w = String::from("w");
    let mut h = 0;
    loop {
        h += take(w);
        break;
    }

    let x;
    if a > 0 {
        x = String::from("1");
    } else {
        x = String::from("22");
    }
    (a + b + c + d + e + f + g + h + x.len()) as i32 - 2
}
