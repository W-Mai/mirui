// `into()` and `from()` through `From`: `&str` and `char` to `String`,
// `u8` to `char`, a module's own `From` impls, and `From` as a bound.
// expect: 1239
#[derive(Clone, Copy, PartialEq, Debug)]
struct Meters(i32);

impl From<i32> for Meters {
    fn from(v: i32) -> Meters {
        Meters(v * 100)
    }
}

struct Label {
    text: String,
}

fn total<T: From<i32>>(v: i32) -> T {
    v.into()
}

fn convert<T: Into<Meters>>(v: T) -> Meters {
    v.into()
}

pub fn probe() -> i32 {
    let s: String = "abc".into();
    let l = Label { text: "hello".into() };
    let c: String = 'x'.into();
    let ch = char::from(65u8);
    let m: Meters = 3.into();
    let n = Meters::from(4);
    let k: Meters = total(2);
    let j = convert(1);
    let w = String::from("wide");
    s.len() as i32 * 100 + l.text.len() as i32 + c.len() as i32 + ch as i32 + m.0 + n.0 + k.0 + j.0
        + w.len() as i32 - 136
}
