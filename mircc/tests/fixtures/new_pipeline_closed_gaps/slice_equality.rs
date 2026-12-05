// A slice equals a slice, an array or a `Vec` of equal elements; a range
// index compared borrows its sub-slice, of an array or a `Vec`.
// expect: 32
const M: [u8; 2] = [1, 2];
pub fn probe() -> i32 {
    let a = [1u8, 2, 3];
    let s: &[u8] = &a[..2];
    let mut n = 0;
    if s == &M[..] { n += 1; }
    if &a[..2] == &M[..] { n += 1; }
    if a[..2] == M { n += 1; }
    n * 10 + more()
}
pub fn more() -> i32 {
    let a = vec![1, 2];
    let b = [1, 2, 3];
    let mut n = 0;
    if b[..2] == a[..] { n += 1; }
    if &b[1..] != &a[..] { n += 1; }
    if b[..2] != [1, 2] { n += 100; }
    n
}
