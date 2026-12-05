// A closure passed to a call that already failed reports nothing more:
// rustc reports the missing method once.
// expect-errors: 1
struct Shelf(i32);

pub fn probe() -> i32 {
    let s = Shelf(1);
    s.fetch(3).map(|v: i32| v + 1).unwrap_or(0)
}
