// A struct the API catalog describes with named fields is written field by
// field, as in Rust.
// expect: 7
use mirui::types::{Fixed, Point};

fn probe() -> i32 {
    let p = Point { y: Fixed::from_int(4), x: Fixed::from_int(3) };
    let q = Point { x: p.y, ..p };
    (p.x + q.x).to_int()
}
