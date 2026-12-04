// `std::fs`, `std::env` and `std::path` are host-only: rejected with a
// help pointing at the storage API.
// expect-errors: 3
// help-contains: storage
fn probe() -> i32 {
    let _ = std::fs::read_to_string("a.txt");
    let _ = std::env::var("HOME");
    let _ = std::path::Path::new("a");
    0
}
