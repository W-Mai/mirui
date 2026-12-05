//! A `PageView` whose route is a module struct of several slots: the VM's
//! `CreatePage` hands the page the whole route (the event payload), so a
//! page reads every field of it, as the native expansion does.

mod support;

use mircc::Compiler;
use mirui::api::DynValue;
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirvm::Val;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::widgets::page_view::{CreatePage, PageView};

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Spot {
        pub row: u8,
        pub col: i32,
        pub zoom: i32,
    }

    pub fn spot(n: u32) -> Spot {
        match n % 3 {
            0 => Spot { row: 0, col: 1, zoom: 1 },
            1 => Spot { row: 3, col: 4, zoom: 2 },
            _ => Spot { row: 3, col: 4, zoom: 7 },
        }
    }

    #[model]
    pub struct Trip {
        #[observe]
        pub n: u32,
    }

    #[model]
    impl Trip {
        pub fn new() -> Self {
            Self { n: 0 }
        }

        pub fn next(&mut self) {
            self.n += 1;
        }
    }

    #[compose(export)]
    pub fn trip(t: model!(Trip), k: i32) -> Entity {
        ui! {
            Column (width: 80 + k, height: 60) {
                PageView (page: $ spot(t.n()), width: 60, height: 30) on CreatePage(|ev| {
                    ui!(View (
                        width: i32::from(ev.route().row) * 10 + ev.route().col * ev.route().zoom + k,
                        height: 6,
                    ))
                })
            }
        }
    }
});

/// The style of every widget under `root`, depth first.
fn styles(world: &World, root: Entity) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(format!("{:?}", world.get::<Style>(entity)));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

#[test]
fn wide_routes_reach_their_pages() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module.view().unwrap().find_function("trip#page").is_some(),
        "the typed pipeline owns `trip`"
    );
    for k in [0, 4] {
        let mut native: Headless = App::headless(100, 80);
        native
            .with_default_widgets()
            .with_widget(mirui::ui::widgets::page_view::view::<module::Spot>())
            .with_default_systems();
        native.world.insert_resource(MonoClock::manual(0));
        let native_root = native.spawn_root().id();
        let trip = native.add_model(module::Trip::new()).finish();
        native.compose(native_root, module::trip(trip.clone(), k));

        let mut vm: Headless = App::headless(100, 80);
        vm.with_default_widgets()
            .with_widget(mirui::ui::widgets::page_view::view::<DynValue<0>>())
            .with_default_systems();
        vm.world.insert_resource(MonoClock::manual(0));
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "trip", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Trip").unwrap();

        let mut seen = Vec::new();
        for round in 0..4 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || trip.next());
                vm.call_model_method(id, slot, "next", &[]).unwrap();
            }
            for app in [&mut native, &mut vm] {
                app.world
                    .resource_mut::<MonoClock>()
                    .unwrap()
                    .advance_ms(500);
                app.step();
                app.step();
            }
            let at = format!("{k} round {round}");
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "{at}"
            );
            let expected = styles(&native.world, native_root);
            assert_eq!(expected, styles(&vm.world, vm_root), "{at}");
            seen.push(expected);
        }
        assert_ne!(seen[0], seen[1]);
        assert_ne!(seen[1], seen[2]);
        assert_eq!(seen[0], seen[3]);
    }
}
