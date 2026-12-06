//! `Signal<T>` in a typed `#[compose]`: each described instantiation is
//! its own type, chosen from the argument of `Signal::new` (an unsuffixed
//! literal is `i32`, as in Rust) or from the annotated type, and its
//! `get` reads a `T`; `clone` shares the signal.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::Val;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    fn halve(v: u32) -> u32 {
        v / 2
    }

    #[compose(export)]
    pub fn panel(k: i32) -> Entity {
        let signed = Signal::new(-3);
        let unsigned = Signal::new(halve(7u32) + u32::MAX / 2);
        let ratio = Signal::new(Fixed::from_int(k) / 4);
        let flag = Signal::new(k > 2);
        let annotated: Signal<u32> = Signal::new(40);
        let runs = Signal::new(10u32);
        let shared = signed.clone();
        ui! {
            Column {
                Text (id: "signed", capacity: 24, "{}", $ signed.get() * k)
                Text (id: "shared", capacity: 24, "{}", $ shared.get() + 1)
                Text (id: "unsigned", capacity: 24, "{}", $ unsigned.get())
                Text (id: "ratio", capacity: 24, "{}", $ ratio.get())
                Text (id: "flag", capacity: 24, "{}", $ flag.get())
                Text (id: "annotated", capacity: 24, "{}", $ annotated.get() / 3)
                Text (id: "runs", capacity: 24, ${
                    runs.update(|v| {
                        *v += 2;
                        if *v > 11 {
                            return;
                        }
                        *v = 0;
                    });
                    format_args!("{}", runs.get_untracked())
                })
            }
        }
    }
});

#[test]
fn update_rejects_what_native_rejects_or_cannot_run() {
    for (callback, diagnostic) in [
        ("|v| *v + 1", "expected `()`"),
        ("|a, b| {}", "takes one parameter"),
        ("|v: i32| {}", "receives `&mut T`"),
        (
            "|v| *v += count.get_untracked()",
            "uses the signal it updates",
        ),
    ] {
        let source = format!(
            r#"
            #[compose(export)]
            pub fn panel() -> Entity {{
                let count = Signal::new(0);
                ui! {{
                    Text (capacity: 8, ${{ count.update({callback}); format_args!("{{}}", count.get()) }})
                }}
            }}
            "#
        );
        let error = Compiler::new()
            .with_new_pipeline()
            .compile_str(&source)
            .expect_err(callback);
        assert!(
            error.to_string().contains(diagnostic),
            "{callback}: {error}"
        );
    }
}

#[test]
fn each_instantiation_reads_and_writes_its_own_type_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );

    for k in [1, 5] {
        let mut native: Headless = App::headless(160, 120);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::panel(k));

        let mut vm: Headless = App::headless(160, 120);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(k)]).unwrap();

        native.step();
        vm.step();
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "k = {k}"
        );
    }
}
