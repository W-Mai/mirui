// `drain` moves the elements out where they lie and removes the range when
// its chain ends, however it ends: a `return`, a `?`, a jump to an outer
// loop, an early terminal. Native: 63.
// expect: 63
use mirui::prelude::*;

fn first_big(v: &mut Vec<i32>) -> Option<i32> {
    for x in v.drain(1..3) {
        if x > 10 {
            return Some(x);
        }
    }
    None
}

fn sum_until(v: &mut Vec<i32>, stop: i32) -> Result<i32, i32> {
    let mut s = 0;
    for x in v.drain(..) {
        if x == stop {
            return Err(s);
        }
        s += x;
    }
    Ok(s)
}

fn checked(x: i32) -> Option<i32> {
    if x < 0 { None } else { Some(x) }
}

fn all_checked(v: &mut Vec<i32>) -> Option<i32> {
    let mut s = 0;
    for x in v.drain(..) {
        s += checked(x)?;
    }
    Some(s)
}

fn probe() -> i32 {
    let mut a = vec![1, 20, 30, 4];
    let r1 = first_big(&mut a).unwrap_or(0);
    let v1 = r1 == 20 && a.len() == 2 && a[0] == 1 && a[1] == 4;

    let mut b = vec![1, 2, 3, 4, 5];
    let r2 = match sum_until(&mut b, 3) {
        Err(s) => s,
        Ok(_) => -1,
    };
    let v2 = r2 == 3 && b.is_empty();

    let mut c = vec![5, -1, 7];
    let v3 = all_checked(&mut c).is_none() && c.is_empty();

    let mut d = vec![1, 2, 3, 4];
    let mut n = 0;
    'outer: for _ in 0..2 {
        for x in d.drain(1..).rev() {
            if x == 3 {
                continue 'outer;
            }
            n += x;
        }
    }
    let v4 = n == 4 && d.len() == 1 && d[0] == 1;

    let mut e = vec![String::from("a"), String::from("bb"), String::from("ccc")];
    let found = e.drain(..).find(|s| s.len() == 2).map(|s| s.len()).unwrap_or(0);
    let v5 = found == 2 && e.is_empty();

    let mut f = vec![1, 2, 3];
    let taken: i32 = f.drain(..2).sum();
    f.push(9);
    let v6 = taken == 3 && f.len() == 2 && f[0] == 3 && f[1] == 9;

    v1 as i32 + v2 as i32 * 2 + v3 as i32 * 4 + v4 as i32 * 8 + v5 as i32 * 16 + v6 as i32 * 32
}
