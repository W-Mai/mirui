// An argument no described `From` impl converts into the `impl Into<T>`
// parameter's `T` is rejected, as rustc rejects it.
// expect-errors: 1
use mirui::ui::layout::style::Padding;

fn probe() -> i32 {
    let p = Padding::all(true);
    if p == Padding::px(0) { 1 } else { 0 }
}
