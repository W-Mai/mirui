// `flatten` and `flat_map` over `Option` items skip the `None`s, by value
// and by reference, before and after other adapters; `Option::flatten`
// unwraps one level.
// expect: 0
fn half(x: i32) -> Option<i32> {
    if x % 2 == 0 { Some(x / 2) } else { None }
}

fn probe() -> i32 {
    let cues = [Some(3), None, Some(5), Some(7), None, Some(11)];
    let mut sum = 0;
    for c in cues.into_iter().flatten().take(3) {
        sum += c;
    }
    let by_ref: i32 = cues.iter().flatten().sum();
    let halves: Vec<i32> = (1..9).flat_map(half).collect();
    let mapped = (0..6).map(|i| cues[i]).flatten().filter(|c| *c > 4).count() as i32;
    let nested = [Some(Some(2)), Some(None), None];
    let inner: i32 = nested.into_iter().flatten().flatten().sum();
    let indexed: i32 = cues
        .iter()
        .flat_map(|c| c.map(|v| v * 10))
        .enumerate()
        .map(|(i, v)| i as i32 + v)
        .sum();
    let some: Option<Option<i32>> = Some(Some(4));
    let none: Option<Option<i32>> = Some(None);
    let unwrapped = some.flatten().unwrap_or(0) * 10 + none.flatten().unwrap_or(1);
    let check = sum * 1_000_000 + by_ref * 10_000 + halves.len() as i32 * 1000 + mapped * 100 + inner;
    check - (15 * 1_000_000 + 26 * 10_000 + 4 * 1000 + 3 * 100 + 2) + (indexed - 266) + (unwrapped - 41)
}
