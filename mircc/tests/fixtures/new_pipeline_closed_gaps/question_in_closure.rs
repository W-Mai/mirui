// `?` inside a closure an adapter inlines leaves the closure with the
// `None` or `Err`, not the function around it.
// expect: 5750
fn neighbor(index: usize, direction: usize) -> Option<usize> {
    if direction == 3 {
        None
    } else {
        Some(index + direction)
    }
}

fn parse(text: &str) -> Result<i32, i32> {
    if text.is_empty() { Err(7) } else { Ok(text.len() as i32) }
}

pub fn probe() -> i32 {
    let cells = [None, Some(5), None, Some(9), Some(1)];
    let found = (0..4).find_map(|direction| {
        let other = neighbor(1, direction)?;
        let cell = cells[other]?;
        (cell > 4).then_some(cell * 10 + direction as i32)
    });
    let sum: i32 = [3usize, 0, 2]
        .iter()
        .filter_map(|d| {
            let n = neighbor(1, *d)?;
            Some(n as i32)
        })
        .sum();
    let parsed: Vec<Result<i32, i32>> = ["ab", "", "abc"]
        .iter()
        .map(|t| {
            let n = parse(t)?;
            Ok(n * 2)
        })
        .collect();
    let mut total = 0;
    for p in &parsed {
        total += match p {
            Ok(v) => *v,
            Err(e) => *e * 100,
        };
    }
    found.unwrap_or(0) * 100 + sum * 10 + total
}
