//! `Signal::update` follows the native `FnOnce(&mut T)` signature.

mod support;

use mircc::{CompileError, Compiler};
use support::{mount, tap, text};

#[test]
fn update_mutates_through_the_reference_for_every_scalar_type() {
    let mut app = mount(
        r#"
        #[compose(export)]
        pub fn panel() {
            let signed = Signal::new(0);
            let unsigned = Signal::new(0u32);
            let ratio = Signal::new(Fixed::from_int(1));
            let flag = Signal::new(false);
            let label = Signal::new(String::from("a"));
            ui! {
                Column () {
                    Text (id: "signed", capacity: 16, ${ format_args!("{}", signed.get()) })
                    Text (id: "unsigned", capacity: 16, ${ format_args!("{}", unsigned.get()) })
                    Text (id: "ratio", capacity: 16, ${ format_args!("{}", ratio.get().to_int()) })
                    Text (id: "flag", capacity: 16, ${ format_args!("{}", flag.get()) })
                    Text (id: "label", capacity: 16, ${ format_args!("{}", label.get()) })
                    Button (id: "go", "go") on Tap {
                        let step = 3;
                        signed.update(|v| *v += step);
                        signed.update(|v: &mut i32| { *v = *v * 2; });
                        unsigned.update(|v| *v += 1);
                        unsigned.update(|v| if *v > 1 { *v = 0; });
                        ratio.update(|v| *v = *v + Fixed::from_int(2));
                        flag.update(|v| *v = !*v);
                        label.update(|s| s.push_str("b"));
                        label.update(|s| *s += "c");
                    }
                }
            }
        }
        "#,
    );
    tap(&mut app, "go");
    for (name, expected) in [
        ("signed", "6"),
        ("unsigned", "1"),
        ("ratio", "3"),
        ("flag", "true"),
        ("label", "abc"),
    ] {
        assert_eq!(text(&app.world, name), expected, "{name}");
    }
    tap(&mut app, "go");
    assert_eq!(text(&app.world, "unsigned"), "0");
    assert_eq!(text(&app.world, "label"), "abcbc");
}

#[test]
fn return_leaves_only_the_closure_and_keeps_earlier_writes() {
    let mut app = mount(
        r#"
        #[compose(export)]
        pub fn panel() {
            let count = Signal::new(0);
            let after = Signal::new(0);
            ui! {
                Column () {
                    Text (id: "count", capacity: 16, ${ format_args!("{}", count.get()) })
                    Text (id: "after", capacity: 16, ${ format_args!("{}", after.get()) })
                    Button (id: "go", "go") on Tap {
                        count.update(|v| {
                            *v += 1;
                            if *v > 0 {
                                return;
                            }
                            *v += 100;
                        });
                        count.update(|_| {});
                        after.set(7);
                    }
                }
            }
        }
        "#,
    );
    tap(&mut app, "go");
    assert_eq!(text(&app.world, "count"), "1");
    assert_eq!(text(&app.world, "after"), "7");
}

#[test]
fn closures_that_native_rust_rejects_do_not_compile() {
    for (callback, diagnostic) in [
        ("|v| v + 1", "must return `()`"),
        ("|v| *v + 1", "must return `()`"),
        ("|v| { return 2; }", "must return `()`"),
        ("|v| v = 2", "assign through `*v`"),
        ("|v| v += 2", "assign through `*v`"),
        ("|v: i32| {}", "receives `&mut T`"),
        ("|a, b| {}", "takes one parameter"),
        ("bump", "expects a closure"),
    ] {
        let source = format!(
            r#"
            #[compose(export)]
            pub fn panel() {{
                let count = Signal::new(0);
                ui! {{
                    Button ("go") on Tap {{ count.update({callback}); }}
                }}
            }}
            "#
        );
        let error: CompileError = Compiler::new().compile_str(&source).expect_err(callback);
        assert!(
            error.to_string().contains(diagnostic),
            "{callback}: {error}"
        );
    }
}

#[test]
fn get_and_set_follow_the_native_signal() {
    let mut app = mount(
        r#"
        #[compose(export)]
        pub fn panel() {
            let count = Signal::new(1u32);
            let tracked = Signal::new(0);
            let silent = Signal::new(0);
            let runs = Signal::new(0);
            ui! {
                Column () {
                    Text (id: "next", capacity: 16, ${ format_args!("{}", count.get() + 1) })
                    Text (id: "tracked", capacity: 16, ${
                        runs.update(|v| *v += 1);
                        format_args!("{} {}", tracked.get(), runs.get_untracked())
                    })
                    Text (id: "silent", capacity: 16, ${ format_args!("{}", silent.get_untracked()) })
                    Button (id: "go", "go") on Tap {
                        tracked.set(0);
                        silent.set(5);
                    }
                }
            }
        }
        "#,
    );
    assert_eq!(text(&app.world, "next"), "2");
    assert_eq!(text(&app.world, "tracked"), "0 1");
    tap(&mut app, "go");
    assert_eq!(
        text(&app.world, "tracked"),
        "0 2",
        "an equal value notifies"
    );
    assert_eq!(
        text(&app.world, "silent"),
        "0",
        "untracked reads do not subscribe"
    );
}
