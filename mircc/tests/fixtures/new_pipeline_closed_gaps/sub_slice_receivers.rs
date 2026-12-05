// A range index as a method receiver or an iterator source borrows the
// sub-slice, mutably for a method taking `&mut self`; slices copy from
// slices and within themselves.
// expect: 1386
const MAGIC: [u8; 2] = [7, 9];

struct Board {
    cells: [i32; 6],
    len: u8,
}

impl Board {
    fn used(&self) -> i32 {
        self.cells[..usize::from(self.len)].iter().sum()
    }

    fn first_big(&self) -> Option<usize> {
        self.cells[..usize::from(self.len)].iter().position(|c| *c > 2)
    }

    fn bump(&mut self) {
        for c in self.cells[1..3].iter_mut() {
            *c += 10;
        }
    }
}

pub fn probe() -> i32 {
    let mut out = [0u8; 6];
    out[..2].copy_from_slice(&MAGIC);
    out[2..4].copy_from_slice(&out_tail());
    out.copy_within(0..2, 4);
    out[4..].reverse();
    let mut stars = [0u8; 2];
    stars.copy_from_slice(&out[2..4]);
    let mut words = [String::new(), String::new()];
    words.clone_from_slice(&[String::from("a"), String::from("bc")]);
    let mut board = Board { cells: [1, 2, 3, 4, 5, 6], len: 4 };
    board.bump();
    let mut shifted = [1, 2, 3, 4, 5];
    shifted.copy_within(..3, 2);
    let bytes: i32 = out.iter().map(|b| i32::from(*b)).sum();
    // 7+9+1+2+9+7 = 35; stars 1,2; words 1+2; used 1+12+13+4 = 30;
    // first_big 1; shifted [1,2,1,2,3]
    bytes * 10
        + i32::from(stars[0]) * 100
        + i32::from(stars[1]) * 7
        + (words[0].len() + words[1].len()) as i32
        + board.used() * 30
        + board.first_big().unwrap_or(9) as i32
        + shifted.iter().sum::<i32>() * 2
}

fn out_tail() -> [u8; 2] {
    [1, 2]
}
