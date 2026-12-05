// A conversion the described `From` impls do not provide is rejected.
// expect-errors: 1
use mirui::types::Fixed;

fn probe() -> i32 {
    let a = Fixed::from(true);
    a.to_int()
}
