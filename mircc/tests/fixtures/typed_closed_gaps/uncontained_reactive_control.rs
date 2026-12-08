// `$` control flow directly inside the arm of a `$ if` or `$ match` has no
// widget to own its effect: native `ui!` rejects it, and so does the typed
// front end, with the same error and a pointer to the widget-parent form.
// Each compose below but `contained`, which wraps it in a widget, has one
// error.
// expect-errors: 3
// help-contains: needs a widget parent

#[model]
struct Panel {
    n: i32,
    on: bool,
}

#[compose]
fn cached_if(p: model!(Panel)) {
    ui! {
        Column {
            if $ p.on {
                if $ p.n > 2 {
                    Row
                }
            } else {
                View
            }
        }
    }
}

#[compose]
fn reactive_match(p: model!(Panel)) {
    ui! {
        Column {
            match $ p.n {
                0 => {
                    match $ p.on {
                        true => { Row }
                        false => { View }
                    }
                }
                _ => { Stack }
            }
        }
    }
}

#[compose]
fn nested_deeper(p: model!(Panel)) {
    ui! {
        Column {
            if $ p.on {
                if p.n > 0 {
                    if $ p.n > 2 {
                        Row
                    }
                }
            }
        }
    }
}

#[compose]
fn contained(p: model!(Panel)) {
    ui! {
        Column {
            if $ p.on {
                Column {
                    if $ p.n > 2 {
                        Row
                    }
                }
            }
        }
    }
}
