// Closures as values: bound to locals and called, capturing by reference
// and mutably, `move`, passed to generic functions bounded by `Fn`,
// `FnMut` and `FnOnce` (in the parameter list or a `where` clause),
// called through a reference, and calling each other.
// expect: 0
fn apply<F: Fn(i32) -> i32>(f: F, x: i32) -> i32 {
    f(x) + f(x + 1)
}

fn repeat<F>(n: u32, mut f: F)
where
    F: FnMut(u32),
{
    for i in 0..n {
        f(i);
    }
}

fn once<F: FnOnce() -> i32>(f: F) -> i32 {
    f()
}

fn by_ref<F: Fn(i32) -> i32>(f: &F) -> i32 {
    f(10)
}

struct Grid {
    cells: [i32; 4],
}

pub fn probe() -> i32 {
    let base = 100;
    let add = |x: i32| x + base;
    let double = |x| x * 2;
    let mut total = 0;
    repeat(4, |i| total += i as i32);
    let mut count = 0;
    let mut bump = || count += 3;
    bump();
    bump();
    let g = Grid { cells: [1, 2, 3, 4] };
    let sum_cells = move || g.cells[0] + g.cells[3];
    let both = |x: i32| add(double(x));
    let r = add(1) + double(5) + apply(add, 1) + apply(|x| x * x, 3) + total + count
        + once(sum_cells) + by_ref(&double) + both(2);
    r - 480
}
