// `==` and `!=` on a described type that implements `PartialEq` by hand
// (`ClassList`) call its described `eq`, `!=` negating it.
// expect: 5
use mirui::ui::ClassList;

fn probe() -> i32 {
    let names: &'static [&'static str] = &["a", "b"];
    let other: &'static [&'static str] = &["a"];
    let a = ClassList::from(names);
    let b = ClassList::from(names);
    let c = ClassList::from(other);
    let mut n = 0;
    if a == b {
        n += 1;
    }
    if a != c {
        n += 4;
    }
    if a != b {
        n += 16;
    }
    n
}
