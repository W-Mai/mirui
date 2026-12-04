use mirui::native;

#[native(namespace = "panics")]
#[derive(Clone, Copy, Default)]
pub struct Pair {
    pub a: i32,
    pub b: i32,
}

#[native(namespace = "panics")]
impl Pair {
    pub fn pick(self, items: [i32; 4], index: u32) -> i32 {
        items[index as usize]
    }

    pub fn ratio(self) -> i32 {
        self.a / self.b
    }

    pub fn first(self, items: Option<i32>) -> i32 {
        items.unwrap()
    }

    pub fn named(self, items: Option<i32>) -> i32 {
        items.expect("present")
    }

    pub fn ensure(self) -> i32 {
        assert!(self.b != 0);
        self.a
    }

    /// Checked and justified bodies are accepted.
    #[native(check = "self.b != 0", trap = DivideByZero)]
    pub fn checked(self) -> i32 {
        self.a / self.b
    }

    #[native(no_panic = "the divisor is never zero")]
    pub fn justified(self) -> i32 {
        self.a / (self.b | 1)
    }
}

#[native(namespace = "panics")]
pub fn take(mut items: [i32; 4], index: u32) -> i32 {
    let _ = &mut items;
    items[index as usize]
}

fn main() {}
