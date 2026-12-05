//! `enter:` / `exit:` presence, `animate:` transitions and transform
//! attributes in a typed `#[compose]`: presence and transitions are
//! installed on the widget before its style applies, transforms apply
//! through their properties, as the native expansion does, and the same
//! changes animate the same way.

mod support;

use mircc::Compiler;
use mirui::anim::{EntityPresence, EntityTransitions, TransformState};
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::anim::{Presence, ease};

    const ENTER: Presence = Presence::new(SNAPPY).slide_px(0, 12).fade();
    const EXIT: Presence = Transition::tween(160, &ease::OUT).slide_px(0, 8).opacity(0);

    #[model]
    pub struct Meter {
        #[observe]
        pub n: i32,
    }

    #[model]
    impl Meter {
        pub fn new() -> Self {
            Self { n: 1 }
        }

        pub fn bump(&mut self) {
            self.n += 2;
        }
    }

    #[compose(export)]
    pub fn moving(m: model!(Meter), k: i32) -> Entity {
        ui! {
            Column {
                View (height: 10, enter: ENTER, exit: INTERACTIVE.fade())
                View (
                    height: 6,
                    width: $ m.n() * 4 + k,
                    bg_color: $ if m.n() > 2 { Color::rgb(200, 10, 10) } else { Color::rgb(10, 10, 200) },
                    animate: (bg_color = SNAPPY, width = Transition::tween(120, &ease::OUT)),
                )
                Row (exit: EXIT, height: 4, animate: (width = INTERACTIVE), width: $ if m.n() > 2 { 30 } else { 60 })
                if $ m.n() < 4 {
                    View (width: 8, height: 8, enter: ENTER, exit: EXIT)
                }
                View (
                    width: 12,
                    height: 12,
                    translate: $ if m.n() > 2 { (10, 3) } else { (0, 0) },
                    scale: $ if m.n() > 2 { 1.2 } else { 1.0 },
                    rotate: $ if m.n() > 2 { 15 } else { 0 },
                    opacity: $ if m.n() > 2 { 90 } else { 250 },
                    origin: TransformOrigin::default(),
                    animate: (opacity = INTERACTIVE, translate = SNAPPY, rotate = SNAPPY),
                )
                View (width: 4, height: 4, translate_x: $ m.n() + k, translate_y: 2, scale_x: 0.5, scale_y: $ if m.n() > 4 { 2 } else { 1 }, rotate: 30, opacity: 120)
                Text ("moving", enter: ENTER, animate: (text_color = SNAPPY))
                Button ("go", exit: EXIT, animate: (normal_color = SNAPPY), normal_color: $ if m.n() > 2 { Color::rgb(1, 2, 3) } else { Color::rgb(3, 2, 1) })
            }
        }
    }
});

/// The style, transitions and presence of every widget under `root`,
/// depth first.
fn animated(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(format!(
            "{:?} {:?} {:?} {:?}",
            world.get::<Style>(entity),
            world.get::<TransformState>(entity),
            world.get::<EntityTransitions>(entity),
            world.get::<EntityPresence>(entity),
        ));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("moving#spawn")
            .is_some(),
        "the typed pipeline owns `moving`"
    );
    module
}

#[test]
fn presence_and_transitions_animate_like_native() {
    let module = typed_module();
    for k in [0, 5] {
        let mut native: Headless = App::headless(80, 60);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::moving(meter.clone(), k));

        let mut vm: Headless = App::headless(80, 60);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "moving", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        // n = 1, 3, 5: the bound fields animate, the `if` arm leaves.
        let mut seen = Vec::new();
        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
            }
            for step in 0..6 {
                native.step();
                vm.step();
                let at = format!("{k} round {round} step {step}");
                assert_eq!(
                    dump_tree(&native.world, native_root),
                    dump_tree(&vm.world, vm_root),
                    "{at}"
                );
                let expected = animated(&native.world, native_root);
                assert_eq!(expected, animated(&vm.world, vm_root), "{at}");
                seen.push(expected);
            }
        }
        let installed = |what: &str| seen[0].iter().filter(|w| w.contains(what)).count();
        assert_eq!(installed("Some(EntityTransitions"), 5, "{:#?}", seen[0]);
        assert_eq!(installed("Some(EntityPresence"), 5, "{:#?}", seen[0]);
        // The bound fields animate over the steps after a change.
        assert!(seen[6..12].windows(2).any(|w| w[0] != w[1]));
    }
}
