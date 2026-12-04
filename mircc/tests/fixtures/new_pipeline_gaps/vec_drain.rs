// `Vec::drain` over a range and over `..`. Native: drained 2+3 = 5,
// left [1, 4] -> 5*100 + 1*10 + 4 = 514; then drain(..) sums 5, empty.
// expect: 519
fn probe() -> i32 {
    let mut v = vec![1, 2, 3, 4];
    let mut taken = 0;
    for x in v.drain(1..3) {
        taken += x;
    }
    let mut r = taken * 100 + v[0] * 10 + v[1];
    let all: i32 = v.drain(..).sum();
    if v.is_empty() {
        r += all;
    }
    r
}
