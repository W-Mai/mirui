//! Native-vs-VM parity for generic described models (`NavigationPath<R>`) and
//! `NavigationStack` in typed `#[compose]` across 1-slot and multi-slot route
//! types, covering `with_capacity`, `adopt`, `push`, `pop`, `clear`, `len`,
//! `is_empty`, `capacity`, `revision`, `top`, `NavigationError`, `transition:`,
//! and event handlers inside pushed pages.

mod support;

use mircc::Compiler;
use mirui::api::DynValue;
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirui::input::event::gesture::GestureEvent;
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::widgets::Text;
use mirui::ui::{Children, Hidden, IdMap};
use mirvm::Module;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::val::Val;
use support::Headless;
use support::conformance::pixels;

macro_rules! dual_module {
    ($mod_name:ident { $($source:tt)* }) => {
        #[allow(dead_code, unused_imports)]
        mod $mod_name {
            $($source)*

            pub const SOURCE: &str = stringify!($($source)*);
        }
    };
}

// ============================================================================
// 1. 1-slot route (`u32`): prepared push + adopt, handle push/pop/clear/top,
//    NavigationError::Capacity, transition, and on Tap inside pushed pages.
// ============================================================================

dual_module!(single_slot_nav {
    use mirui::prelude::*;
    use mirui::ui::widgets::{NavigationError, NavigationPath, NavigationStack, PageTransition, Text};

    #[model]
    pub struct Nav {
        pub path: model!(owned NavigationPath<u32>),
        #[observe]
        pub hits: i32,
        #[observe]
        pub cap_err: i32,
    }

    #[model]
    impl Nav {
        pub fn new() -> Self {
            let mut p = NavigationPath::with_capacity(2);
            p.push(10).unwrap();
            Self {
                path: p.into(),
                hits: 0,
                cap_err: 0,
            }
        }

        pub fn push_route(&mut self, route: u32) {
            match self.path.push(route) {
                Ok(()) => {}
                Err(NavigationError::Capacity { capacity }) => {
                    self.cap_err = capacity as i32;
                }
                Err(NavigationError::RevisionExhausted) => {
                    self.cap_err = -1;
                }
            }
        }

        pub fn pop_route(&mut self) {
            self.path.pop().unwrap();
        }

        pub fn clear_routes(&mut self) {
            self.path.clear().unwrap();
        }

        pub fn record_hit(&mut self, route: u32) {
            self.hits += route as i32;
        }
    }

    #[compose(export)]
    pub fn panel(nav: model!(Nav)) -> Entity {
        ui! {
            Column (width: 120, height: 80) {
                Text (
                    id: "status",
                    width: 120,
                    height: 20,
                    ${
                        let p = nav.path();
                        match p.top() {
                            Some(r) => format!(
                                "{}:{}:{}:{}:{}",
                                p.len(),
                                p.is_empty(),
                                p.capacity(),
                                p.revision(),
                                r
                            ),
                            None => format!(
                                "{}:{}:{}:{}:root",
                                p.len(),
                                p.is_empty(),
                                p.capacity(),
                                p.revision()
                            ),
                        }
                    }
                )
                NavigationStack (
                    id: "stack",
                    width: 120,
                    height: 60,
                    path: nav.path(),
                    transition: PageTransition::fade(SNAPPY),
                ) {
                    Text (width: 120, height: 60, "root")
                } on CreatePage(|ev| {
                    let route = *ev.route();
                    let tap_nav = nav.clone();
                    ui! {
                        Text (
                            width: 120,
                            height: 60,
                            format!("page {route}")
                        ) on Tap {
                            tap_nav.record_hit(route);
                        }
                    }
                })
            }
        }
    }
});

fn visible_page_entities(app: &Headless, stack_id: &str) -> Vec<mirui::ecs::Entity> {
    let stack = app
        .world
        .resource::<IdMap>()
        .unwrap()
        .get(stack_id)
        .unwrap();
    let mut out = Vec::new();
    let mut walk = vec![stack];
    while let Some(e) = walk.pop() {
        if e != stack && app.world.has::<Hidden>(e) {
            continue;
        }
        if app.world.has::<Text>(e) {
            out.push(e);
        }
        if let Some(children) = app.world.get::<Children>(e) {
            walk.extend(children.0.iter().rev().copied());
        }
    }
    out
}

fn snapshot(app: &mut Headless, status_id: &str, stack_id: &str) -> (String, Vec<String>) {
    for _ in 0..6 {
        if let Some(clock) = app.world.resource_mut::<MonoClock>() {
            clock.advance_ms(120);
        }
        app.step();
    }
    let ids = app.world.resource::<IdMap>().unwrap();
    let status = app
        .world
        .get::<Text>(ids.get(status_id).unwrap())
        .unwrap()
        .resolve(None)
        .into_owned();
    let pages: Vec<String> = visible_page_entities(app, stack_id)
        .into_iter()
        .filter_map(|e| {
            app.world
                .get::<Text>(e)
                .map(|t| t.resolve(None).into_owned())
        })
        .collect();
    (status, pages)
}

#[test]
fn navigation_stack_single_slot_route_matches_native_push_pop_clear_and_tap() {
    let mut native: Headless = App::builder(FramebufSurface::headless(120, 80))
        .with_config(AppConfig::default().with_offscreen_pool_budget(100_000))
        .build();
    native
        .with_widget(mirui::ui::widgets::navigation::view::<u32>())
        .with_default_systems();
    native.world.insert_resource(MonoClock::manual(0));
    let nnav = native.add_model(single_slot_nav::Nav::new()).finish();
    let nroot = native.spawn_root().id();
    native.compose(nroot, single_slot_nav::panel(nnav.clone()));

    let out = Compiler::new()
        .with_module_name("nav_single")
        .compile_str(single_slot_nav::SOURCE)
        .unwrap_or_else(|e| panic!("compile failed:\n{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify module");
    assert!(
        module
            .view()
            .expect("view")
            .find_function("panel#page")
            .is_some(),
        "NavigationStack must compile through the typed pipeline"
    );

    let mut vm: Headless = App::builder(FramebufSurface::headless(120, 80))
        .with_config(AppConfig::default().with_offscreen_pool_budget(100_000))
        .build();
    vm.with_widget(mirui::ui::widgets::navigation::view::<DynValue<0>>())
        .with_default_systems();
    vm.world.insert_resource(MonoClock::manual(0));
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    let id = handle.id();
    let slot = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    VmRuntime::mount(&mut vm.world, vroot, id, "panel", &[]).expect("mount");

    // Initial state (prepared push(10) before adopt):
    let n0 = snapshot(&mut native, "status", "stack");
    let v0 = snapshot(&mut vm, "status", "stack");
    assert_eq!(v0, n0);
    assert_eq!(v0.0, "1:false:2:1:10");
    assert_eq!(v0.1, vec!["page 10"]);

    // Push 20 (reaches capacity 2), then push 30 (hits NavigationError::Capacity { capacity: 2 }):
    mirui::__macro_support::with_world_scope(&mut native.world, || {
        nnav.push_route(20);
        nnav.push_route(30);
    });
    vm.call_model_method(id, slot, "push_route", &[Val::u32(20)])
        .unwrap();
    vm.call_model_method(id, slot, "push_route", &[Val::u32(30)])
        .unwrap();

    let n1 = snapshot(&mut native, "status", "stack");
    let v1 = snapshot(&mut vm, "status", "stack");
    assert_eq!(v1, n1);
    assert_eq!(v1.0, "2:false:2:2:20");
    assert_eq!(v1.1, vec!["page 20"]);
    assert_eq!(
        vm.read_model_field(slot, "cap_err")
            .unwrap()
            .as_i32()
            .unwrap(),
        mirui::__macro_support::with_world_scope(&mut native.world, || nnav.cap_err())
    );
    assert_eq!(
        vm.read_model_field(slot, "cap_err")
            .unwrap()
            .as_i32()
            .unwrap(),
        2
    );

    // Tap the visible pushed page ("page 20") -> records hit 20!
    let ntarget = visible_page_entities(&native, "stack")[0];
    let vtarget = visible_page_entities(&vm, "stack")[0];
    for (app, target) in [(&mut native, ntarget), (&mut vm, vtarget)] {
        mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &GestureEvent::Tap {
                x: Fixed::ONE,
                y: Fixed::ONE,
                target,
            },
            1,
        )
        .unwrap();
        app.step();
    }
    assert_eq!(
        vm.read_model_field(slot, "hits").unwrap().as_i32().unwrap(),
        20
    );
    assert_eq!(
        vm.read_model_field(slot, "hits").unwrap().as_i32().unwrap(),
        mirui::__macro_support::with_world_scope(&mut native.world, || nnav.hits())
    );

    // Pop back to 10:
    mirui::__macro_support::with_world_scope(&mut native.world, || nnav.pop_route());
    vm.call_model_method(id, slot, "pop_route", &[]).unwrap();
    let n2 = snapshot(&mut native, "status", "stack");
    let v2 = snapshot(&mut vm, "status", "stack");
    assert_eq!(v2, n2);
    assert_eq!(v2.0, "1:false:2:3:10");
    assert_eq!(v2.1, vec!["page 10"]);

    // Clear back to root:
    mirui::__macro_support::with_world_scope(&mut native.world, || nnav.clear_routes());
    vm.call_model_method(id, slot, "clear_routes", &[]).unwrap();
    let n3 = snapshot(&mut native, "status", "stack");
    let v3 = snapshot(&mut vm, "status", "stack");
    assert_eq!(v3, n3);
    assert_eq!(v3.0, "0:true:2:4:root");
    assert_eq!(v3.1, vec!["root"]);
}

// ============================================================================
// 2. Multi-slot route (`Dest` = 3 slots) + reactive `transition:` + explicit
//    `event!(CreatePage<Dest>)` annotation.
// ============================================================================

dual_module!(multi_slot_nav {
    use mirui::prelude::*;
    use mirui::ui::widgets::{
        NavigationPath, NavigationStack, PageDirection, PageTransition, Text,
    };
    use mirui::ui::widgets::navigation::CreatePage;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Dest {
        pub kind: u8,
        pub id: u32,
        pub accent: bool,
    }

    #[model]
    pub struct MultiNav {
        pub path: model!(owned NavigationPath<Dest>),
        #[observe]
        pub slide: bool,
        #[observe]
        pub selected: u32,
    }

    #[model]
    impl MultiNav {
        pub fn new() -> Self {
            Self {
                path: NavigationPath::with_capacity(4).into(),
                slide: false,
                selected: 0,
            }
        }

        pub fn push_dest(&mut self, kind: u8, id: u32, accent: bool) {
            self.path.push(Dest { kind, id, accent }).unwrap();
        }

        pub fn pop_dest(&mut self) {
            self.path.pop().unwrap();
        }

        pub fn clear_dest(&mut self) {
            self.path.clear().unwrap();
        }

        pub fn set_slide(&mut self, slide: bool) {
            self.slide = slide;
        }

        pub fn pick(&mut self, id: u32) {
            self.selected = id;
        }
    }

    #[compose(export)]
    pub fn panel(nav: model!(MultiNav)) -> Entity {
        ui! {
            Column (width: 120, height: 80) {
                Text (
                    id: "mstatus",
                    width: 120,
                    height: 20,
                    ${
                        match nav.path().top() {
                            Some(d) => format!("top {}:{}:{}", d.kind, d.id, d.accent),
                            None => "top root".to_string(),
                        }
                    }
                )
                NavigationStack (
                    id: "mstack",
                    width: 120,
                    height: 60,
                    path: nav.path(),
                    transition: ${
                        if nav.slide() {
                            PageTransition::slide(SNAPPY).with_direction(PageDirection::Forward)
                        } else {
                            PageTransition::None
                        }
                    },
                ) {
                    Text (width: 120, height: 60, "home")
                } on CreatePage(|ev: event!(CreatePage<Dest>)| {
                    let d = *ev.route();
                    let tap_nav = nav.clone();
                    ui! {
                        Text (
                            width: 120,
                            height: 60,
                            format!("dest {}:{}:{}", d.kind, d.id, d.accent)
                        ) on Tap {
                            tap_nav.pick(d.id);
                        }
                    }
                })
            }
        }
    }
});

#[test]
fn navigation_stack_multi_slot_route_and_reactive_transition_match_native() {
    let mut native: Headless = App::builder(FramebufSurface::headless(120, 80))
        .with_config(AppConfig::default().with_offscreen_pool_budget(100_000))
        .build();
    native
        .with_widget(mirui::ui::widgets::navigation::view::<multi_slot_nav::Dest>())
        .with_default_systems();
    native.world.insert_resource(MonoClock::manual(0));
    let nnav = native.add_model(multi_slot_nav::MultiNav::new()).finish();
    let nroot = native.spawn_root().id();
    native.compose(nroot, multi_slot_nav::panel(nnav.clone()));

    let out = Compiler::new()
        .with_module_name("nav_multi")
        .compile_str(multi_slot_nav::SOURCE)
        .unwrap_or_else(|e| panic!("compile failed:\n{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify module");
    assert!(
        module
            .view()
            .expect("view")
            .find_function("panel#page")
            .is_some(),
        "multi-slot NavigationStack must compile through the typed pipeline"
    );

    let mut vm: Headless = App::builder(FramebufSurface::headless(120, 80))
        .with_config(AppConfig::default().with_offscreen_pool_budget(100_000))
        .build();
    vm.with_widget(mirui::ui::widgets::navigation::view::<DynValue<0>>())
        .with_default_systems();
    vm.world.insert_resource(MonoClock::manual(0));
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    let id = handle.id();
    let slot = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    VmRuntime::mount(&mut vm.world, vroot, id, "panel", &[]).expect("mount");

    // Root state + pixels:
    assert_eq!(
        snapshot(&mut vm, "mstatus", "mstack"),
        snapshot(&mut native, "mstatus", "mstack")
    );
    assert_eq!(pixels(&mut vm), pixels(&mut native));

    // Push 2 multi-slot routes:
    mirui::__macro_support::with_world_scope(&mut native.world, || {
        nnav.push_dest(2, 101, true);
        nnav.push_dest(5, 202, false);
    });
    vm.call_model_method(
        id,
        slot,
        "push_dest",
        &[Val::u32(2), Val::u32(101), Val::bool(true)],
    )
    .unwrap();
    vm.call_model_method(
        id,
        slot,
        "push_dest",
        &[Val::u32(5), Val::u32(202), Val::bool(false)],
    )
    .unwrap();
    let snap = snapshot(&mut vm, "mstatus", "mstack");
    assert_eq!(snap, snapshot(&mut native, "mstatus", "mstack"));
    assert_eq!(snap.0, "top 5:202:false");
    assert_eq!(snap.1, vec!["dest 5:202:false"]);
    assert_eq!(pixels(&mut vm), pixels(&mut native));

    // Tap pushed multi-slot page:
    let ntarget = visible_page_entities(&native, "mstack")[0];
    let vtarget = visible_page_entities(&vm, "mstack")[0];
    for (app, target) in [(&mut native, ntarget), (&mut vm, vtarget)] {
        mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &GestureEvent::Tap {
                x: Fixed::ONE,
                y: Fixed::ONE,
                target,
            },
            1,
        )
        .unwrap();
        app.step();
    }
    assert_eq!(
        vm.read_model_field(slot, "selected")
            .unwrap()
            .as_u32()
            .unwrap(),
        202
    );
    assert_eq!(
        vm.read_model_field(slot, "selected")
            .unwrap()
            .as_u32()
            .unwrap(),
        mirui::__macro_support::with_world_scope(&mut native.world, || nnav.selected())
    );

    // Enable slide transition, pop back to (2, 101, true), then clear to root:
    mirui::__macro_support::with_world_scope(&mut native.world, || {
        nnav.set_slide(true);
        nnav.pop_dest();
    });
    vm.call_model_method(id, slot, "set_slide", &[Val::bool(true)])
        .unwrap();
    vm.call_model_method(id, slot, "pop_dest", &[]).unwrap();
    let snap2 = snapshot(&mut vm, "mstatus", "mstack");
    assert_eq!(snap2, snapshot(&mut native, "mstatus", "mstack"));
    assert_eq!(snap2.0, "top 2:101:true");

    mirui::__macro_support::with_world_scope(&mut native.world, || {
        nnav.set_slide(false);
        nnav.clear_dest();
    });
    vm.call_model_method(id, slot, "set_slide", &[Val::bool(false)])
        .unwrap();
    vm.call_model_method(id, slot, "clear_dest", &[]).unwrap();
    let snap3 = snapshot(&mut vm, "mstatus", "mstack");
    assert_eq!(snap3, snapshot(&mut native, "mstatus", "mstack"));
    assert_eq!(snap3.0, "top root");
    assert_eq!(snap3.1, vec!["home"]);
    assert_eq!(pixels(&mut vm), pixels(&mut native));
}
