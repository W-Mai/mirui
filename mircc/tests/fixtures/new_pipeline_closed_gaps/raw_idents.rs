// Raw identifiers name the same item as the plain spelling: fields,
// functions, bindings, methods and enum variants.
// Native: r#fn(3) = 4 -> 40, + r#match 2 -> 42, + Kind::r#Async check 100.
// expect: 142
pub struct P {
    r#type: i32,
    r#match: i32,
}

pub enum Kind {
    r#Async,
    Other,
}

impl P {
    fn r#type(&self) -> i32 {
        self.r#type
    }
}

fn r#fn(x: i32) -> i32 {
    x + 1
}

fn probe() -> i32 {
    let r#loop = 2;
    let p = P {
        r#type: 3,
        r#match: r#loop,
    };
    let k = Kind::r#Async;
    let bonus = match k {
        Kind::r#Async => 100,
        Kind::Other => 0,
    };
    r#fn(p.r#type()) * 10 + p.r#match + bonus
}
