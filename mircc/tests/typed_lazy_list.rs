//! Native-vs-VM parity for `LazyList` `on CreateCell(|ev| ui!(..))` in typed
//! `#[compose]`: initial realization, scroll pool rebinding of live `ListItem`
//! handles (`item.index()` / `item.id()`), cell event handlers, and reactive
//! `items` / `item_extent` updates.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::input::event::gesture::GestureEvent;
use mirui::input::event::scroll::ScrollOffset;
use mirui::prelude::*;
use mirui::ui::widgets::{LazyList, Text};
use mirui::ui::{Children, IdMap};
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

dual_module!(list_mod {
    use mirui::prelude::*;
    use mirui::types::Fixed;
    use mirui::ui::widgets::lazy_list::CreateCell;
    use mirui::ui::widgets::{LazyList, Text};

    #[model]
    pub struct ListState {
        #[observe]
        pub count: u32,
        #[observe]
        pub extent: i32,
        #[observe]
        pub tapped: i32,
    }

    #[model]
    impl ListState {
        pub fn new() -> Self {
            Self {
                count: 10,
                extent: 20,
                tapped: -1,
            }
        }

        pub fn set_count(&mut self, count: u32) {
            self.count = count;
        }

        pub fn set_extent(&mut self, extent: i32) {
            self.extent = extent;
        }

        pub fn select(&mut self, idx: u32) {
            self.tapped = idx as i32;
        }
    }

    #[compose(export)]
    pub fn panel(state: model!(ListState)) -> Entity {
        ui! {
            Column (width: 120, height: 80) {
                LazyList (
                    id: "list",
                    width: 120,
                    height: 60,
                    items: ${ state.count() },
                    item_extent: ${ Fixed::from_int(state.extent()) },
                ) on CreateCell(|ev| {
                    let item = ev.item.clone();
                    let tap_item = ev.item.clone();
                    let tap_state = state.clone();
                    ui! {
                        Text (
                            width: 120,
                            height: 20,
                            ${ format!("row {}:{}", item.index(), item.id().is_some()) }
                        ) on Tap {
                            tap_state.select(tap_item.index());
                        }
                    }
                })
                LazyList (
                    id: "direct",
                    width: 120,
                    height: 20,
                    items: 4_u32,
                    item_extent: 20,
                ) on CreateCell(|ev: event!(CreateCell)| {
                    let item = ev.item.clone();
                    ui! {
                        Text (width: 120, height: 20, ${ format!("#{}", item.index()) })
                    }
                })
            }
        }
    }
});

fn cell_texts(app: &Headless, list_id: &str) -> Vec<String> {
    let list = app.world.resource::<IdMap>().unwrap().get(list_id).unwrap();
    let mut out: Vec<String> = app
        .world
        .get::<Children>(list)
        .map_or(&[][..], |c| &c.0)
        .iter()
        .filter_map(|&e| {
            (!app.world.has::<mirui::ui::Hidden>(e))
                .then(|| {
                    app.world
                        .get::<Text>(e)
                        .map(|t| t.resolve(None).into_owned())
                })
                .flatten()
        })
        .collect();
    out.sort();
    out
}

fn cell_entities(app: &Headless, list_id: &str) -> Vec<mirui::ecs::Entity> {
    let list = app.world.resource::<IdMap>().unwrap().get(list_id).unwrap();
    app.world
        .get::<Children>(list)
        .map_or(&[][..], |c| &c.0)
        .to_vec()
}

fn visible_cell_entities(app: &Headless, list_id: &str) -> Vec<mirui::ecs::Entity> {
    cell_entities(app, list_id)
        .into_iter()
        .filter(|&e| !app.world.has::<mirui::ui::Hidden>(e))
        .collect()
}

#[test]
fn lazy_list_create_cell_rebinds_and_updates_like_native() {
    // --- Native ---
    let mut native: Headless = App::headless(120, 80);
    native.with_default_widgets();
    let nstate = native.add_model(list_mod::ListState::new()).finish();
    let nroot = native.spawn_root().id();
    native.compose(nroot, list_mod::panel(nstate.clone()));
    native.step();

    // --- VM (typed pipeline) ---
    let out = Compiler::new()
        .with_module_name("typed_lazy_list")
        .with_new_pipeline()
        .compile_str(list_mod::SOURCE)
        .unwrap_or_else(|e| panic!("compile failed:\n{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify module");
    // Ensure the typed pipeline compiled `panel` (not role fallback).
    assert!(
        module
            .view()
            .expect("view")
            .find_function("panel#page")
            .is_some(),
        "LazyList CreateCell must compile through the typed pipeline"
    );

    let mut vm: Headless = App::headless(120, 80);
    vm.with_default_widgets();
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
    vm.step();

    // 1. Initial cells, texts, and pixels match native.
    assert_eq!(cell_texts(&vm, "list"), cell_texts(&native, "list"));
    assert_eq!(cell_texts(&vm, "direct"), cell_texts(&native, "direct"));
    assert!(
        cell_texts(&vm, "list").starts_with(&[
            "row 0:false".to_string(),
            "row 1:false".to_string(),
            "row 2:false".to_string(),
        ]),
        "unexpected initial cells: {:?}",
        cell_texts(&vm, "list")
    );
    assert_eq!(pixels(&mut vm), pixels(&mut native));

    // 2. Scroll down: physical pool matches native, and further scrolling reuses the retained pool!
    for app in [&mut native, &mut vm] {
        let list = app.world.resource::<IdMap>().unwrap().get("list").unwrap();
        app.world.get_mut::<ScrollOffset>(list).unwrap().y = Fixed::from_int(80);
        app.world.invalidate(list);
        app.step();
    }
    let pool_mid = cell_entities(&vm, "list");
    assert_eq!(pool_mid.len(), cell_entities(&native, "list").len());
    assert_eq!(cell_texts(&vm, "list"), cell_texts(&native, "list"));
    assert!(
        cell_texts(&vm, "list").iter().any(|t| t == "row 4:false"),
        "expected scrolled cells to show row 4+, got {:?}",
        cell_texts(&vm, "list")
    );
    assert_eq!(pixels(&mut vm), pixels(&mut native));

    for app in [&mut native, &mut vm] {
        let list = app.world.resource::<IdMap>().unwrap().get("list").unwrap();
        app.world.get_mut::<ScrollOffset>(list).unwrap().y = Fixed::from_int(100);
        app.world.invalidate(list);
        app.step();
    }
    assert_eq!(
        cell_entities(&vm, "list").len(),
        pool_mid.len(),
        "scrolling in the middle must reuse the retained cell pool"
    );
    assert_eq!(cell_texts(&vm, "list"), cell_texts(&native, "list"));
    assert_eq!(pixels(&mut vm), pixels(&mut native));

    // 3. Tap a scrolled cell: `on Tap` reads the live rebound `item.index()`!
    let ntarget = visible_cell_entities(&native, "list")[0];
    let vtarget = visible_cell_entities(&vm, "list")[0];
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
    let ntapped = mirui::__macro_support::with_world_scope(&mut native.world, || nstate.tapped());
    let vtapped = vm
        .read_model_field(slot, "tapped")
        .unwrap()
        .as_i32()
        .unwrap();
    assert_eq!(vtapped, ntapped);
    assert!(
        vtapped >= 4,
        "expected scrolled cell index >= 4, got {vtapped}"
    );

    // 4. Reactive `items` and `item_extent` updates match native!
    mirui::__macro_support::with_world_scope(&mut native.world, || {
        nstate.set_count(3);
        nstate.set_extent(30);
    });
    vm.call_model_method(id, slot, "set_count", &[Val::u32(3)])
        .unwrap();
    vm.call_model_method(id, slot, "set_extent", &[Val::i32(30)])
        .unwrap();
    for app in [&mut native, &mut vm] {
        let list = app.world.resource::<IdMap>().unwrap().get("list").unwrap();
        app.world.get_mut::<ScrollOffset>(list).unwrap().y = Fixed::ZERO;
        app.world.invalidate(list);
        app.step();
    }
    let nlist = native
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("list")
        .unwrap();
    let vlist = vm.world.resource::<IdMap>().unwrap().get("list").unwrap();
    assert_eq!(
        vm.world.get::<LazyList>(vlist).unwrap().item_extent,
        native.world.get::<LazyList>(nlist).unwrap().item_extent
    );
    assert_eq!(cell_texts(&vm, "list"), cell_texts(&native, "list"));
    assert_eq!(pixels(&mut vm), pixels(&mut native));
}
