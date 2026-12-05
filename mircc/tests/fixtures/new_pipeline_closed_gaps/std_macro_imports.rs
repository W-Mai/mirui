// Built-in macros and the `ToString` / `ToOwned` traits can be imported
// by their `std` / `core` / `alloc` paths, as in a `no_std` crate.
// expect: 14
extern crate alloc;

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use core::fmt::Write;

fn probe() -> i32 {
    let a = format!("{}-{}", 1, 2);
    let b = 7.to_string();
    let c: String = "xy".to_owned();
    let v = vec![1, 2, 3];
    let mut s = String::new();
    let _ = write!(s, "{}", v.len());
    (a.len() + b.len() + c.len() + v.len() + s.len()) as i32 + 4
}
