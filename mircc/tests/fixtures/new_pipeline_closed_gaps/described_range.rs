// A described `core::ops::Range<T>` is the language's own range:
// `TextSelection::range` returns one that iterates and reads its bounds.
// expect: 4388
use mirui::ui::widgets::TextSelection;

fn probe() -> i32 {
    let selection = TextSelection { anchor: 7, cursor: 3 };
    let range = selection.range();
    let mut sum = 0;
    for i in selection.range() {
        sum += i;
    }
    (range.start * 100 + range.end * 10 + sum + (range.end - range.start) * 1000) as i32
}
