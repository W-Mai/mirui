// `x.into()` whose target only a later use fixes (the element type of a
// vector built before it reaches a field) converts into that target, as
// rustc infers it.
// expect: 1474
use mirui::types::Fixed;

struct Meters(i32);

struct Centimeters(i32);

impl From<Meters> for Centimeters {
    fn from(m: Meters) -> Self {
        Centimeters(m.0 * 100)
    }
}

struct Track {
    marks: Vec<Centimeters>,
    widths: Vec<Fixed>,
}

pub fn probe() -> i32 {
    let mut marks = Vec::with_capacity(2);
    marks.push(Meters(3).into());
    marks.push(Meters(4).into());
    let mut widths = Vec::new();
    let w: i32 = 7;
    widths.push(w.into());
    let same = Meters(5).into();
    let kept: Meters = same;
    let track = Track { marks, widths };
    let total: i32 = track.marks.iter().map(|c| c.0).sum();
    total * 2 + track.widths[0].to_int() * 10 + kept.0 - 1
}
