// A user `impl Display` / `impl Debug` for a module type, through
// `Formatter`, `fmt::Result` and `write!(f, ..)`, used by `format!` and
// `to_string`. Native: "P(1, 2)" len 7, "<1;2>" len 5, and `{:>9}` pads
// nothing, as `write!` ignores the width: 7. Total 19.
// expect: 19
use core::fmt;

struct P {
    x: i32,
    y: i32,
}

impl fmt::Display for P {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "P({}, {})", self.x, self.y)
    }
}

impl fmt::Debug for P {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{};{}>", self.x, self.y)?;
        Ok(())
    }
}

fn probe() -> i32 {
    let p = P { x: 1, y: 2 };
    let a = p.to_string();
    let b = format!("{p:?}");
    let c = format!("{p:>9}");
    (a.len() + b.len() + c.len()) as i32
}
