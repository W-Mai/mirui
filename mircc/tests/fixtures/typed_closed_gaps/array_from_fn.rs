// `core::array::from_fn` builds `[f(0), f(1), ..]`, its length from the
// array type the context gives.
// expect: 1140
const SLOTS: usize = 4;

#[derive(Clone, Copy)]
struct Particle {
    x: i32,
}

struct Field {
    particles: [Particle; 3],
}

fn squares() -> [Option<usize>; SLOTS] {
    core::array::from_fn(|i| if i == 2 { None } else { Some(i * i) })
}

pub fn probe() -> i32 {
    let base = 5;
    let field = Field {
        particles: core::array::from_fn(|i| Particle { x: base + i as i32 }),
    };
    let mut words: [String; 2] = std::array::from_fn(|i| {
        if i == 0 {
            return String::from("x");
        }
        String::from("yz")
    });
    words[1].push('!');
    let s: usize = squares().iter().map(|v| v.unwrap_or(100)).sum();
    let p: i32 = field.particles.iter().map(|p| p.x).sum();
    (s as i32) * 10 + p * 2 + (words[0].len() + words[1].len()) as i32
}
