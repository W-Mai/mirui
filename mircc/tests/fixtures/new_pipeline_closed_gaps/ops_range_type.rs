// `core::ops::Range` and `RangeInclusive` name the types of `a..b` and
// `a..=b`, in fields, parameters and results.
// expect: 14211
use core::ops::Range;

struct Interned {
    text: String,
    title: Range<usize>,
}

impl Interned {
    fn intern(&mut self, value: &str) -> Range<usize> {
        let start = self.text.len();
        self.text.push_str(value);
        start..self.text.len()
    }

    fn text(&self, range: Range<usize>) -> &str {
        &self.text[range]
    }

    fn len_of(&self, range: Range<usize>) -> usize {
        range.end - range.start
    }
}

fn span(r: core::ops::RangeInclusive<i32>) -> i32 {
    let mut total = 0;
    for v in r {
        total += v;
    }
    total
}

pub fn probe() -> i32 {
    let mut i = Interned {
        text: String::new(),
        title: 0..0,
    };
    i.title = i.intern("abcd");
    let body = i.intern("xy");
    let total: usize = i.len_of(i.title.clone()) * 1000 + i.len_of(body.clone()) * 100;
    total as i32 + span(1..=2) * 3 + i32::from(body.start == 4) + i32::from(i.title.end == 4)
        + i32::from(i.text(body) == "xy") * 10000
}
