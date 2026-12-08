// Borrows in methods, loops and matches that rustc accepts: disjoint fields
// of `self` borrowed apart, a receiver borrowed in two phases, a borrow
// from a match scrutinee that ends before the other arm, and an iterator
// local whose source is only read before the iterator is consumed.
// expect: 39
struct Game {
    items: Vec<i32>,
    total: i32,
    names: Vec<String>,
}
impl Game {
    fn tick(&mut self) {
        for x in self.items.iter() {
            self.total += *x;
        }
        for x in &mut self.items {
            *x += self.total;
        }
        self.items.push(self.total);
        let n = self.names.len();
        if let Some(s) = self.names.first() {
            self.total += s.len() as i32;
        }
        let first = self.items.first().copied();
        self.items.push(first.unwrap_or(0) + n as i32);
        let t = &mut self.total;
        *t += 1;
        self.bump();
    }
    fn bump(&mut self) {
        self.total += 1;
    }
    fn sum(&self) -> i32 {
        self.items.iter().sum::<i32>() + self.total
    }
}
fn probe() -> i32 {
    let mut g = Game { items: vec![1, 2], total: 0, names: vec![String::from("ab")] };
    g.tick();
    let mut stack = vec![3];
    let mut k = 0;
    while let Some(x) = stack.pop() {
        if x > 0 {
            stack.push(x - 1);
        }
        k += 1;
    }
    let mut v = vec![String::from("a")];
    match v.first() {
        Some(s) if s.len() > 5 => {}
        _ => v.push(String::from("b")),
    }
    let mut opt = Some(String::from("x"));
    if let Some(s) = &mut opt {
        s.push('y');
    }
    if let Some(s) = opt.as_mut() {
        s.push('z');
    }
    let l = opt.as_ref().map(|s| s.len()).unwrap_or(0);
    let mut w = vec![1, 2];
    let it = w.iter().map(|x| x * 2);
    let n = w.len() as i32;
    let s: i32 = it.sum();
    w.push(s);
    g.sum() + k + v.len() as i32 + l as i32 + n + s - 2
}
