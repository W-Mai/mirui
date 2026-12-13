//! Page widgets in a typed `#[compose]`: the widget's component is
//! inserted for its route type, `page:` and `transition:` go through the
//! erased setters, and `on CreatePage(|ev| ui!(..))` builds each page with
//! `ev.route()`, as the native expansion does.

mod support;

use mircc::Compiler;
use mirui::api::DynValue;
use mirui::app::{App, AppConfig};
use mirui::ecs::{Entity, MonoClock, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::Fixed;
use mirui::ui::Children;
use mirui::ui::ComputedRect;
use mirui::ui::Style;
use mirui::ui::widgets::Button;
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
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap();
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
        let mut native: Headless = App::builder(FramebufSurface::headless(100, 80))
            .with_config(AppConfig::default().with_offscreen_pool_budget(100_000))
            .build();
        native
            .with_widget(mirui::ui::widgets::page_view::view::<u32>())
            .with_default_systems();
        native.world.insert_resource(MonoClock::manual(0));
        let native_root = native.spawn_root().id();
        let pager = native.add_model(module::Pager::new()).finish();
        native.compose(native_root, module::pages(pager.clone(), k));

        let mut vm: Headless = App::builder(FramebufSurface::headless(100, 80))
            .with_config(AppConfig::default().with_offscreen_pool_budget(100_000))
            .build();
        vm.with_widget(mirui::ui::widgets::page_view::view::<Route>())
            .with_default_systems();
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

crate::dual_module!(page_events_mod {
    use mirui::ui::widgets::page_view::{CreatePage, PageView};
    use mirui::ui::widgets::PageTransition;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Spot {
        pub row: u8,
        pub col: i32,
        pub zoom: i32,
    }

    pub fn spot_for(n: u32) -> Spot {
        Spot {
            row: (n + 1) as u8,
            col: n as i32 + 2,
            zoom: n as i32 + 3,
        }
    }

    #[model(export)]
    pub struct Log {
        #[observe]
        pub page: u32,
        #[observe]
        pub hits: i32,
        #[observe]
        pub last_named: i32,
        #[observe]
        pub last_inline: i32,
        #[observe]
        pub last_match: i32,
        #[observe]
        pub last_payload: i32,
    }

    #[model]
    impl Log {
        pub fn new() -> Self {
            Self {
                page: 0,
                hits: 0,
                last_named: 0,
                last_inline: 0,
                last_match: 0,
                last_payload: 0,
            }
        }

        pub fn set_page(&mut self, page: u32) {
            self.page = page;
        }

        pub fn on_named(&mut self, value: i32) {
            self.hits += 1;
            self.last_named = value;
        }

        pub fn on_inline(&mut self, value: i32) {
            self.hits += 1;
            self.last_inline = value;
        }

        pub fn on_match(&mut self, value: i32) {
            self.hits += 1;
            self.last_match = value;
        }

        pub fn on_payload(&mut self, value: i32) {
            self.hits += 1;
            self.last_payload = value;
        }

        pub fn get_hits(&self) -> i32 {
            self.hits
        }

        pub fn get_last_named(&self) -> i32 {
            self.last_named
        }

        pub fn get_last_inline(&self) -> i32 {
            self.last_inline
        }

        pub fn get_last_match(&self) -> i32 {
            self.last_match
        }

        pub fn get_last_payload(&self) -> i32 {
            self.last_payload
        }
    }

    #[event]
    fn pick_u32(log: model!(Log), route: u32, k: i32) {
        log.on_named(route as i32 * 100 + k);
    }

    #[event]
    fn pick_spot(log: model!(Log), spot: Spot) {
        log.on_named(i32::from(spot.row) * 100 + spot.col * 10 + spot.zoom);
    }

    #[compose(export)]
    pub fn page_events(log: model!(Log), k: i32) -> Entity {
        ui! {
            Column (width: 80, height: 40) {
                PageView (
                    page: $ log.page(),
                    width: 80,
                    height: 20,
                    transition: PageTransition::None,
                ) on CreatePage(|ev| {
                    let route = *ev.route();
                    let log_i = log.clone();
                    let log_p = log.clone();
                    let log_m = log.clone();
                    ui! {
                        Row (width: 80, height: 20) {
                            Button ("N", width: 20, height: 20)
                                on Tap(pick_u32::callback(log.clone(), *ev.route(), k))
                            Button ("I", width: 20, height: 20)
                                on Tap { log_i.on_inline(route as i32 * 10 + k); }
                            Button ("P", width: 20, height: 20)
                                on Tap(|ev| { log_p.on_payload(ev.x.to_int()); })
                            match *ev.route() {
                                r => {
                                    Button ("M", width: 20, height: 20)
                                        on Tap { log_m.on_match(r as i32 * 10 + k); }
                                }
                            }
                        }
                    }
                })
                PageView (
                    page: $ spot_for(log.page()),
                    width: 80,
                    height: 20,
                    transition: PageTransition::None,
                ) on CreatePage(|ev| {
                    let s = *ev.route();
                    let log_s = log.clone();
                    ui! {
                        Row (width: 80, height: 20) {
                            Button ("SN", width: 40, height: 20)
                                on Tap(pick_spot::callback(log.clone(), *ev.route()))
                            Button ("SI", width: 40, height: 20)
                                on Tap {
                                    log_s.on_inline(
                                        i32::from(s.row) * 100 + s.col * 10 + s.zoom + k,
                                    );
                                }
                        }
                    }
                })
            }
        }
    }
});

type SpotRoute = DynValue<1>;

fn buttons_under(world: &World, root: Entity) -> Vec<Entity> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        if world.get::<Button>(entity).is_some() {
            out.push(entity);
        }
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn tap_entity(app: &mut Headless, target: Entity) {
    let rect = app.world.get::<ComputedRect>(target).unwrap().0;
    let _ = mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            target,
            x: rect.x + rect.w / Fixed::from_int(2),
            y: rect.y + rect.h / Fixed::from_int(2),
        },
        0,
    );
    app.step();
}

#[test]
fn page_event_handlers_capture_routes_like_native() {
    let module = compile_with(&Compiler::new(), page_events_mod::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("page_events#page")
            .is_some(),
        "the typed pipeline owns `page_events`"
    );

    let k = 7;
    let mut native: Headless = App::headless(80, 40);
    native
        .with_widget(mirui::ui::widgets::page_view::view::<u32>())
        .with_widget(mirui::ui::widgets::page_view::view::<page_events_mod::Spot>())
        .with_default_systems();
    let native_root = native.spawn_root().id();
    let log = native.add_model(page_events_mod::Log::new()).finish();
    native.compose(native_root, page_events_mod::page_events(log.clone(), k));

    let mut vm: Headless = App::headless(80, 40);
    vm.with_widget(mirui::ui::widgets::page_view::view::<Route>())
        .with_widget(mirui::ui::widgets::page_view::view::<SpotRoute>())
        .with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "page_events", &[Val::i32(k)]).unwrap();
    let slot = vm.module_model_slot(id, "Log").unwrap();

    let read_vm = |vm: &mut Headless| {
        let get = |vm: &mut Headless, name| {
            vm.call_model_method(id, slot, name, &[])
                .unwrap()
                .as_i32()
                .unwrap()
        };
        (
            get(vm, "get_hits"),
            get(vm, "get_last_named"),
            get(vm, "get_last_inline"),
            get(vm, "get_last_match"),
            get(vm, "get_last_payload"),
        )
    };
    let read_native = |native: &mut Headless| {
        mirui::__macro_support::with_world_scope(&mut native.world, || {
            (
                log.hits(),
                log.last_named(),
                log.last_inline(),
                log.last_match(),
                log.last_payload(),
            )
        })
    };

    for page in [0u32, 1, 2] {
        if page > 0 {
            mirui::__macro_support::with_world_scope(&mut native.world, || log.set_page(page));
            vm.call_model_method(id, slot, "set_page", &[Val::u32(page)])
                .unwrap();
        }
        native.step();
        vm.step();
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "page {page}"
        );

        let native_btns = buttons_under(&native.world, native_root);
        let vm_btns = buttons_under(&vm.world, vm_root);
        assert_eq!(native_btns.len(), 6, "page {page} native button count");
        assert_eq!(vm_btns.len(), 6, "page {page} vm button count");

        for (i, (&n_btn, &v_btn)) in native_btns.iter().zip(&vm_btns).enumerate() {
            tap_entity(&mut native, n_btn);
            tap_entity(&mut vm, v_btn);
            assert_eq!(
                read_native(&mut native),
                read_vm(&mut vm),
                "page {page} button {i}"
            );
        }
    }
    assert_eq!(read_native(&mut native).0, 18);
}
