// `&str` implements `Default`, giving the empty string, as in `core`.
// expect: 7
#[derive(Default)]
struct Label {
    text: &'static str,
    width: i32,
}

fn empty<T: Default>() -> T {
    T::default()
}

pub fn probe() -> i32 {
    let s: &str = Default::default();
    let label = Label::default();
    s.len() as i32 + label.text.len() as i32 + empty::<&str>().len() as i32 + label.width + 7
}
