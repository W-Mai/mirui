// Const generic parameters on functions, structs and impls: inferred from
// array lengths, explicit in a turbofish or a type, used as values, as
// array lengths and in a constant.
// Native: 67648.
// expect: 67648
fn sum<const N: usize>(a: [i32; N]) -> i32 {
    let mut s = 0;
    let mut i = 0;
    while i < N {
        s += a[i];
        i += 1;
    }
    s
}

fn zeros<const N: usize>() -> [u8; N] {
    [0; N]
}

fn corner<const W: usize, const H: usize>(g: &[[u8; W]; H]) -> u8 {
    g[H - 1][W - 1]
}

struct Buf<const N: usize> {
    data: [u8; N],
    len: usize,
}

impl<const N: usize> Buf<N> {
    fn new() -> Self {
        Buf { data: [0; N], len: 0 }
    }

    fn push(&mut self, v: u8) {
        if self.len < N {
            self.data[self.len] = v;
            self.len += 1;
        }
    }

    fn cap(&self) -> usize {
        N
    }
}

const fn filled<const N: usize>(v: u8) -> Buf<N> {
    Buf { data: [v; N], len: N }
}

const TABLE: Buf<3> = filled(7);

fn probe() -> i32 {
    let mut b: Buf<2> = Buf::new();
    b.push(4);
    b.push(5);
    b.push(6);
    let z = zeros::<5>();
    let g = [[1u8, 2, 3], [4, 5, 6]];
    sum([1, 2, 3]) * 10000
        + sum([5; 4]) * 100
        + b.data[1] as i32 * 1000
        + (b.cap() + z.len()) as i32 * 10
        + corner(&g) as i32 * 100
        + TABLE.data[2] as i32
        + TABLE.len as i32
        - 32
}
