//! Bare-path `$` signal reads in typed `#[compose]`: `$ sig` on a local
//! `Signal<T>`, a `Signal<T>` parameter, or a `Phrase` calls `.get()`, while
//! `$ p` on a `prop!` parameter still reads its value directly, and bare `$`
//! on a plain non-signal parameter or local is rejected just as native `ui!`
//! rejects it.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ui::style::StyleSheet;
use mirvm::Val;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    #[compose]
    fn badge(sig: Signal<i32>) -> Entity {
        ui! {
            Text (id: "badge_txt", capacity: 16, text: $ sig)
        }
    }

    #[compose(export)]
    pub fn props_and_text(base: prop!(i32)) -> Entity {
        let width = Signal::new(24);
        let width_tap = width.clone();
        let label = Signal::new(String::from("idle"));
        let label_tap = label.clone();
        let cls = Signal::new(String::from("off"));
        let cls_tap = cls.clone();
        ui! {
            Column (gap: 2) {
                View (id: "prop_box", width: $ base, height: 6)
                View (id: "sig_box", width: $ width, height: 8, class: $ cls)
                Text (id: "sig_text", text: $ label)
                Button (id: "step_props", "step") on Tap {
                    let next = width_tap.get() + 10;
                    width_tap.set(next);
                    label_tap.set(if next > 40 {
                        String::from("wide")
                    } else {
                        String::from("mid")
                    });
                    cls_tap.set(if next % 20 == 4 {
                        String::from("off")
                    } else {
                        String::from("on")
                    });
                }
            }
        }
    }

    #[compose(export)]
    pub fn branches_and_param() -> Entity {
        let flag = Signal::new(false);
        let flag_tap = flag.clone();
        let count = Signal::new(0);
        let count_match = count.clone();
        let count_badge = count.clone();
        let count_tap = count.clone();
        ui! {
            Column (gap: 2) {
                Text (id: "sig_bounded", capacity: 16, text: $ count)
                badge (count_badge)
                if $ flag {
                    Text (id: "branch_on", "on")
                } else {
                    Text (id: "branch_off", "off")
                }
                match $ count_match {
                    0 => {
                        Text (id: "matched_zero", "zero")
                    }
                    n => {
                        Text (id: "matched_n", capacity: 16, format!("n={n}"))
                    }
                }
                Button (id: "step_branch", "step") on Tap {
                    let next = count_tap.get() + 1;
                    count_tap.set(next);
                    flag_tap.set(next % 2 == 1);
                }
            }
        }
    }
});

fn sheet() -> StyleSheet {
    StyleSheet::new()
        .class("off", mirui::style!(height: 8))
        .class("on", mirui::style!(height: 16))
}

#[test]
fn bare_signal_reads_match_native_across_props_text_and_control_flow() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    for name in [
        "props_and_text#spawn",
        "branches_and_param#spawn",
        "badge#spawn",
    ] {
        assert!(
            module.view().unwrap().find_function(name).is_some(),
            "the typed pipeline owns `{name}`"
        );
    }

    // 1. Props, class, text and prop! bare `$` reads.
    let mut native: Headless = App::headless(120, 120);
    native.with_default_widgets().with_default_systems();
    native.world.insert_resource(sheet());
    let native_root = native.spawn_root().id();
    native.compose(
        native_root,
        module::props_and_text(mirui::ui::Prop::new(|| 18)),
    );

    let mut vm: Headless = App::headless(120, 120);
    vm.with_default_widgets().with_default_systems();
    vm.world.insert_resource(sheet());
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(
        &mut vm.world,
        vm_root,
        id,
        "props_and_text",
        &[Val::i32(18)],
    )
    .unwrap();

    native.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "props initial"
    );
    assert_eq!(support::text(&vm.world, "sig_text"), "idle");

    for round in 1..=3 {
        support::tap(&mut native, "step_props");
        support::tap(&mut vm, "step_props");
        native.step();
        vm.step();
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "props round {round}"
        );
        assert_eq!(
            support::text(&vm.world, "sig_text"),
            if 24 + round * 10 > 40 { "wide" } else { "mid" }
        );
    }

    // 2. Bounded text, Signal parameter, `if $ flag`, and `match $ count` (with binding).
    let mut native: Headless = App::headless(120, 120);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    native.compose(native_root, module::branches_and_param());

    let mut vm: Headless = App::headless(120, 120);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "branches_and_param", &[]).unwrap();

    native.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "branches initial"
    );
    assert_eq!(support::text(&vm.world, "badge_txt"), "0");
    assert_eq!(support::text(&vm.world, "branch_off"), "off");
    assert_eq!(support::text(&vm.world, "matched_zero"), "zero");

    for round in 1..=3 {
        support::tap(&mut native, "step_branch");
        support::tap(&mut vm, "step_branch");
        native.step();
        vm.step();
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "branches round {round}"
        );
        assert_eq!(support::text(&vm.world, "badge_txt"), format!("{round}"));
        assert_eq!(support::text(&vm.world, "matched_n"), format!("n={round}"));
    }
}

#[test]
fn bare_dollar_on_plain_non_signal_values_is_rejected_like_native() {
    for source in [
        "#[compose(export)] pub fn bad(n: i32) -> Entity { ui! { View (width: $ n) } }",
        "#[compose(export)] pub fn bad(flag: bool) -> Entity { ui! { if $ flag { View () } } }",
        "#[compose(export)] pub fn bad() -> Entity { let n = 5; ui! { View (width: $ n) } }",
        "#[compose(export)] pub fn bad(n: i32) -> Entity { ui! { Text (text: $ n) } }",
    ] {
        let Err(error) = Compiler::new().with_new_pipeline().compile_str(source) else {
            panic!("accepted {source}");
        };
        let msg = error.to_string();
        assert!(
            msg.contains("get"),
            "expected missing `.get()` error for {source}: {msg}"
        );
    }
}
