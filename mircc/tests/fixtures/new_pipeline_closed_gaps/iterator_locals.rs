// An iterator held in a local and consumed once later in the block works
// as in Rust: iterators are lazy, so the chain runs where it is consumed.
// expect: 1227
#[derive(Clone, Copy, PartialEq)]
enum Gate {
    And,
    Or,
    Not,
}

const ALL: [Gate; 3] = [Gate::And, Gate::Or, Gate::Not];

fn probe() -> i32 {
    let allowed = [Gate::And, Gate::Not];
    let kinds = ALL.into_iter().filter(|k| allowed.contains(k));
    let mut out = 0;
    for (index, kind) in kinds.enumerate() {
        out += (index as i32 + 1) * if kind == Gate::Not { 100 } else { 10 };
    }
    let v = vec![1, 2, 3, 4, 5];
    let evens = v.iter().filter(|x| **x % 2 == 0);
    let n = evens.count() as i32;
    let squares = (1..4).map(|x| x * x);
    let total: i32 = squares.sum();
    let left = v.iter().copied();
    let right = (10..13).rev();
    let mut pairs = 0;
    for (a, b) in left.zip(right) {
        pairs += a * b;
    }
    out + n + total * 10 + pairs + 811
}
