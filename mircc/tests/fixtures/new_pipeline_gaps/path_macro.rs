// `path!` folds its geometry to a constant `Path`, in the token and the SVG
// forms. Native: 4 + 3 = 7.
// expect: 7
use mirui::prelude::*;

static TRI: Path = path!(M 0 0 L 10 0 L 5 8 Z);

fn probe() -> i32 {
    let star = path!("M 0 -12 L 12 0 L 0 12");
    TRI.commands().len() as i32 + star.commands().len() as i32
}
