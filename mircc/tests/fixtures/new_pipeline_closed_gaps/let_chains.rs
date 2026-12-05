// `let` chains in `if` and `while`: the conditions hold in order, each
// `let` binding for the conditions after it and the body, and the `else`
// runs when one fails.
// expect: 4141
fn pick(v: Option<i32>, w: Option<i32>, gate: bool) -> i32 {
    if gate && let Some(a) = v && a > 1 && let Some(b) = w {
        a * 10 + b
    } else if let Some(a) = v && a == 0 {
        -1
    } else {
        0
    }
}

fn sum_while(items: &[Option<i32>]) -> i32 {
    let mut i = 0;
    let mut total = 0;
    while i < items.len() && let Some(x) = items[i] {
        i += 1;
        if x == 0 {
            continue;
        }
        total += x;
    }
    total
}

fn first_even(items: &[i32]) -> i32 {
    for x in items {
        if let Some(h) = Some(*x) && h % 2 == 0 {
            return h;
        }
    }
    -5
}

pub fn probe() -> i32 {
    let mut n = 0;
    if let Some(k) = Some(3) && k > 2 {
        n += k;
    }
    let s = pick(Some(4), Some(2), true)
        + pick(Some(1), Some(2), true)
        + pick(Some(0), None, true)
        + pick(Some(4), Some(2), false);
    let w = sum_while(&[Some(1), Some(0), Some(2), None, Some(50)]);
    s * 100 + w * 10 + n + first_even(&[3, 5, 8])
}
