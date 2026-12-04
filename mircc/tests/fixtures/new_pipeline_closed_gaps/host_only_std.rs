// `std::fs`, `std::env` and `std::path` are host-only: rejected with a
// help pointing at the storage API, in paths and in imports.
// expect-errors: 4
// help-contains: storage
use std::fs::File;

fn probe() -> i32 {
    let _ = std::fs::read_to_string("a.txt");
    let _ = std::env::var("HOME");
    let _ = std::path::Path::new("a");
    0
}
