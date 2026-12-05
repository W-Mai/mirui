// Functions returning `impl Iterator`: the source and the adapters'
// closures are evaluated at the call, the stages run lazily where the
// iterator is consumed. `take`, `find` and `break` stop before the element
// that would divide by zero; an iterator bound with `let` is consumed
// later; a returned iterator is returned again, with and without adapters.
// expect: 0
struct Spark {
    x: i32,
    life: i32,
}

struct Fx {
    sparks: Vec<Spark>,
    min: i32,
}

impl Fx {
    fn live(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        self.sparks
            .iter()
            .filter(|s| s.life > 0)
            .map(|s| (s.x, s.life * 2))
    }

    fn above(&self) -> impl Iterator<Item = &Spark> + '_ {
        let min = self.min;
        self.sparks.iter().filter(move |s| s.life > min)
    }
}

const KINDS: [i32; 4] = [3, 1, 4, 1];

fn kinds() -> impl Iterator<Item = i32> {
    KINDS.into_iter().map(|k| k * 10)
}

fn big_kinds() -> impl Iterator<Item = i32> {
    kinds().filter(|k| *k > 15)
}

fn same() -> impl Iterator<Item = i32> {
    big_kinds()
}

fn inv(xs: &[i32]) -> impl Iterator<Item = i32> + '_ {
    xs.iter().map(|x| 100 / x)
}

fn squares(n: u32) -> impl Iterator<Item = u32> {
    (0..n).map(|i| i * i)
}

fn logged<'a>(xs: &'a [i32], log: &'a mut Vec<i32>) -> impl Iterator<Item = i32> + 'a {
    xs.iter().map(move |x| {
        log.push(*x);
        x * 2
    })
}

fn probe() -> i32 {
    let fx = Fx {
        sparks: vec![
            Spark { x: 1, life: 3 },
            Spark { x: 2, life: 0 },
            Spark { x: 3, life: 5 },
        ],
        min: 4,
    };
    let mut a = 0;
    for (x, l) in fx.live() {
        a += x * 100 + l;
    }
    let b: i32 = fx.above().map(|s| s.x).sum();
    let k: Vec<i32> = kinds().collect();
    let c = same().count() as i32;
    let xs = [5, 2, 0];
    let d: i32 = inv(&xs).take(2).sum();
    let e = inv(&xs).find(|v| *v > 30).unwrap_or(0);
    let mut f = 0;
    for v in inv(&xs) {
        f += v;
        if f > 60 {
            break;
        }
    }
    let it = squares(5);
    let g: u32 = it.sum();
    let later = fx.live();
    let mut h = 1;
    for (x, _) in later {
        h += x;
    }
    let mut log = Vec::new();
    let doubled: i32 = logged(&xs, &mut log).take(2).sum();
    let logged_n = log.len() as i32;
    (a - 416)
        + (b - 3)
        + (k[0] + k[1] + k[2] + k[3] - 90)
        + (c - 2)
        + (d - 70)
        + (e - 50)
        + (f - 70)
        + (g as i32 - 30)
        + (h - 5)
        + (doubled - 14)
        + (logged_n - 2)
}
