// A described function taking `impl Into<T>` accepts a `T` and anything a
// described `From` impl converts into `T`, as rustc does: an integer, a
// `u16` or a `Fixed` for a `Dimension`.
// expect: 1843
use mirui::types::Fixed;
use mirui::types::dimension::Dimension;
use mirui::ui::layout::style::Padding;

fn px(d: Dimension) -> i32 {
    match d {
        Dimension::Px(f) => f.to_int(),
        _ => -100,
    }
}

fn probe() -> i32 {
    let a = Padding::all(8);
    let b = Padding::hv(4u16, Fixed::from_int(3));
    let c = Padding::all(Dimension::Auto);
    let auto = if c.left == Dimension::Auto { 1000 } else { 0 };
    px(a.top) * 100 + px(b.left) * 10 + px(b.top) + auto
}
