// Items under `#[cfg(test)]` are not compiled, as rustc does without
// `--test`: test modules may use host-only APIs and missing files, and
// `#[cfg(not(test))]` items stay.
// expect: 7
#[cfg(test)]
mod tests {
    use crate::app::App;

    #[test]
    fn host_only() {
        let _ = App::headless(8, 8);
    }
}

#[cfg(test)]
mod missing_file;

#[cfg(not(test))]
fn seven() -> i32 {
    7
}

#[cfg(test)]
fn seven() -> i32 {
    undefined()
}

struct Probe;

impl Probe {
    #[cfg(test)]
    fn host(app: &mut crate::app::App) {}

    fn get() -> i32 {
        #[cfg(test)]
        fn inner() -> i32 {
            undefined()
        }
        seven()
    }
}

pub fn probe() -> i32 {
    Probe::get()
}
