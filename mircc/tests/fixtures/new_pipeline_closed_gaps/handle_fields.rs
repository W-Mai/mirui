// Pub fields of an opaque native handle (`StyleFields`): read through the
// getter, written through the setter, and a struct literal over a base
// (`..T::EMPTY`), in a `const` and at run time.
// Native: width set (1), height set through `&mut` (10), nested
// transform opacity 128 (100), literal over a local base keeps width and
// sets height (1000).
// expect: 1111
use mirui::prelude::*;
use mirui::ui::style::{StyleFields, TransformStyleFields};

const BASE: StyleFields = StyleFields {
    width: Some(Dimension::px(3)),
    transform: TransformStyleFields {
        opacity: Some(128),
        ..TransformStyleFields::EMPTY
    },
    ..StyleFields::EMPTY
};

fn read(f: &StyleFields) -> bool {
    f.width.is_some()
}

fn set(f: &mut StyleFields) {
    f.height = Some(Dimension::px(1));
}

fn probe() -> i32 {
    let mut f = BASE;
    set(&mut f);
    let mut n = 0;
    if read(&f) {
        n += 1;
    }
    if f.height.is_some() {
        n += 10;
    }
    if f.transform.opacity == Some(128) {
        n += 100;
    }
    let mut g = StyleFields::EMPTY;
    g.width = Some(Dimension::px(2));
    let h = StyleFields { height: Some(Dimension::px(4)), ..g };
    if h.width.is_some() && h.height.is_some() {
        n += 1000;
    }
    n
}
