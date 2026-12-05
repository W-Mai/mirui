//! Page widgets in a typed `#[compose]`: the widget's component is
//! inserted for its route type, `page:` and `transition:` go through the
//! erased setters, and `on CreatePage(|ev| ui!(..))` builds each page with
//! `ev.route()`, as the native expansion does.

mod support;

use mircc::Compiler;
use mirui::api::DynValue;
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock, World};
use mirui::ui::Children;
use mirui::ui::Style;
use mirui::ui::widgets::PageTransition;
use mirui::ui::widgets::page_view::PageView;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::ui::widgets::page_view::{CreatePage, PageView};
    use mirui::ui::widgets::PageTransition;

    #[model]
    pub struct Pager {
        #[observe]
        pub tab: u32,
    }

    #[model]
    impl Pager {
        pub fn new() -> Self {
            Self { tab: 0 }
        }

        pub fn next(&mut self) {
            self.tab += 1;
        }
    }

    #[compose(export)]
    pub fn pages(p: model!(Pager), k: i32) -> Entity {
        ui! {
            Column (width: 80 + k, height: 60) {
                PageView (
                    page: $ p.tab(),
                    width: 60,
                    height: 20,
                    transition: PageTransition::fade(SNAPPY),
                ) on CreatePage(|ev| {
                    ui!(View (width: *ev.route() as i32 * 10 + 5, height: 6))
                })
                PageView (
                    page: 3,
                    width: 20,
                    height: 10,
                    transition: $ if p.tab() > 1 { PageTransition::slide(SNAPPY) } else { PageTransition::None },
                ) on CreatePage(|ev: event!(CreatePage<u32>)| {
                    ui!(Row (height: 4, width: *ev.route() as i32) { View (width: 2, height: 2) })
                })
            }
        }
    }
});

type Route = DynValue<0>;

/// The style of every widget under `root`, depth first, and the page and
/// transition of each `PageView`; a route is read as the VM holds it.
fn pages(
    world: &World,
    root: Entity,
    native: bool,
) -> (Vec<String>, Vec<(Option<u64>, PageTransition)>) {
    let mut styles = Vec::new();
    let mut views = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        let view = if native {
            world
                .get::<PageView<u32>>(entity)
                .map(|v| (v.page.map(|p| Val::u32(p).to_bits()), v.transition))
        } else {
            world
                .get::<PageView<Route>>(entity)
                .map(|v| (v.page.map(|p| p.raw()[0]), v.transition))
        };
        views.extend(view);
        styles.push(format!("{:?}", world.get::<Style>(entity)));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    (styles, views)
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module.view().unwrap().find_function("pages#page").is_some(),
        "the typed pipeline owns `pages`"
    );
    module
}

#[test]
fn pages_build_and_switch_like_native() {
    let module = typed_module();
    for k in [0, 4] {
        let mut native: Headless = App::headless(100, 80);
        native
            .with_default_widgets()
            .with_widget(mirui::ui::widgets::page_view::view::<u32>())
            .with_default_systems();
        native.with_offscreen_pool_budget(100_000);
        native.world.insert_resource(MonoClock::manual(0));
        let native_root = native.spawn_root().id();
        let pager = native.add_model(module::Pager::new()).finish();
        native.compose(native_root, module::pages(pager.clone(), k));

        let mut vm: Headless = App::headless(100, 80);
        vm.with_default_widgets()
            .with_widget(mirui::ui::widgets::page_view::view::<Route>())
            .with_default_systems();
        vm.with_offscreen_pool_budget(100_000);
        vm.world.insert_resource(MonoClock::manual(0));
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "pages", &[Val::i32(k)]).unwrap();
        let slot = vm.module_model_slot(id, "Pager").unwrap();

        let mut seen = Vec::new();
        for round in 0..3 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || pager.next());
                vm.call_model_method(id, slot, "next", &[]).unwrap();
            }
            for step in 0..4 {
                for app in [&mut native, &mut vm] {
                    app.world
                        .resource_mut::<MonoClock>()
                        .unwrap()
                        .advance_ms(120);
                    app.step();
                }
                let at = format!("{k} round {round} step {step}");
                assert_eq!(
                    dump_tree(&native.world, native_root),
                    dump_tree(&vm.world, vm_root),
                    "{at}"
                );
                let (styles, views) = pages(&native.world, native_root, true);
                let (vm_styles, vm_views) = pages(&vm.world, vm_root, false);
                assert_eq!(styles, vm_styles, "{at}");
                assert_eq!(views.len(), 2, "{at}");
                assert!(views == vm_views, "{at}: page views differ");
                seen.push(styles);
            }
        }
        // Each switch shows another page by the end of its round.
        assert_ne!(seen[3], seen[7]);
        assert_ne!(seen[7], seen[11]);
    }
}
