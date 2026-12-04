// A `Display` impl that pads through `Formatter::pad` and reads the
// placeholder's options; a `Debug` impl that writes in parts and honours
// `{:#?}`. Native: 5 + 7 + 9 + 3 + 12 = 36.
// expect: 36
use std::fmt;

struct Tag(u8);

impl fmt::Display for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if f.alternate() {
            return f.write_str("#tag");
        }
        let text = format!("t{}", self.0);
        f.pad(&text)
    }
}

impl fmt::Debug for Tag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tag")?;
        if f.alternate() {
            writeln!(f, " {{")?;
            write!(f, "  {}\n}}", self.0)
        } else {
            write!(f, "({})", self.0)
        }
    }
}

fn probe() -> i32 {
    let t = Tag(42);
    let a = format!("{t:5}");
    let b = format!("{t:*^7}");
    let c = format!("{:>9.2}", t);
    let d = format!("{t:#}").len() - 1;
    let e = format!("{t:#?}");
    let checks = (a == "t42  ") as usize + (b == "**t42**") as usize + (c == "       t4") as usize;
    (a.len() + b.len() + c.len() + d + e.len() + checks - 3) as i32
}
