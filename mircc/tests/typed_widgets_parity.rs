//! `TabBar`, `Canvas`, `Image`, `MirrorOf` and `LazyList` in typed
//! `#[compose]` functions: component state, reactive props, widget events,
//! forward `id(..)` references, greedy viewport defaults and rendered pixels
//! match native `ui!`.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::core::cache::MaxSize;
use mirui::core::resource::ResourceManager;
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::render::texture::{ColorFormat, Texture};
use mirui::types::{Dimension, Fixed};
use mirui::ui::widgets::{Canvas, Image, LazyList, MirrorOf, TabBar};
use mirui::ui::{ComputedRect, IdMap, Style};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree, pixels};

crate::dual_module!(module {
    use mirui::render::command::CompositeMode;
    use mirui::ui::offscreen::OffscreenRender;
    use mirui::ui::widgets::tabbar::SelectionChanged;
    use mirui::ui::widgets::{Canvas, Image, LazyList, MirrorOf, TabBar};

    #[model(export)]
    pub struct Demo {
        #[observe]
        pub tab: u8,
        #[observe]
        pub prev_tab: u8,
        #[observe]
        pub use_vector: bool,
        #[observe]
        pub rows: u32,
    }

    #[model]
    impl Demo {
        pub fn new() -> Self {
            Self {
                tab: 0,
                prev_tab: 9,
                use_vector: false,
                rows: 4,
            }
        }

        pub fn select_tab(&mut self, next: u8, prev: u8) {
            self.tab = next;
            self.prev_tab = prev;
        }

        pub fn set_vector(&mut self, on: bool) {
            self.use_vector = on;
        }

        pub fn set_rows(&mut self, rows: u32) {
            self.rows = rows;
        }
    }

    #[event]
    fn on_tab(demo: model!(Demo), ev: event!(SelectionChanged)) {
        demo.select_tab(ev.new, ev.old);
    }

    #[compose(export)]
    pub fn visual_panel(demo: model!(Demo)) -> Entity {
        ui! {
            Column (width: 120, height: 100, gap: 2) {
                TabBar (
                    id: "tabs",
                    width: 120,
                    height: 16,
                    count: 3,
                    selected: $ demo.tab(),
                    indicator_color: Color::rgb(240, 80, 40),
                    indicator_height: 4,
                ) on SelectionChanged(on_tab::callback(demo.clone()))

                Row (width: 120, height: 24, gap: 4) {
                    Canvas (id: "canvas", width: 28, height: 24)
                    Image (
                        "blue",
                        id: "img_static",
                        width: 20,
                        height: 20,
                        composite: CompositeMode::SourceOver,
                        radius: 2,
                        color: Color::rgb(20, 220, 80),
                        viewbox: 20,
                    )
                    Image (
                        id: "img_bound",
                        width: 20,
                        height: 20,
                        color: Color::rgb(250, 200, 30),
                        viewbox: 20,
                        src: $ if demo.use_vector() {
                            mirui::ui::widgets::ImageSource::from(
                                path!(M 2 2 L 18 2 L 18 18 L 2 18 Z)
                            )
                        } else {
                            mirui::ui::widgets::ImageSource::from(String::from("blue"))
                        },
                    )
                }

                Row (width: 120, height: 24, gap: 4) {
                    MirrorOf (id("later_card"), id: "mirror_fwd", width: 24, height: 20, fade: 128)
                    View (
                        id: "later_card",
                        width: 24,
                        height: 20,
                        bg_color: Color::rgb(60, 140, 240),
                    ) [ OffscreenRender::default() ]
                    MirrorOf (
                        source: id("later_card"),
                        id: "mirror_named",
                        width: 24,
                        height: 20,
                        fade: 64,
                    )
                }

                LazyList (
                    id: "list",
                    items: $ demo.rows(),
                    item_extent: 16,
                )
            }
        }
    }

    #[system(export)]
    pub fn paint_canvas(canvases: query!(mut Canvas)) {
        for mut canvas in canvases {
            canvas.clear();
            canvas.fill_rect(2, 2, 24, 20, Color::rgb(30, 180, 210));
            canvas.fill_circle(14, 12, 6, Color::rgb(255, 240, 80));
        }
    }
});

static RED_PIXEL: [u8; 4] = [255, 0, 0, 255];
static BLUE_PIXEL: [u8; 4] = [0, 80, 255, 255];

fn image_manager() -> ResourceManager<Texture<'static>> {
    ResourceManager::new(
        MaxSize::Bytes(256),
        Texture::from_static(&RED_PIXEL, 1, 1, ColorFormat::RGBA8888).unwrap(),
    )
    .with_static(
        "blue",
        Texture::from_static(&BLUE_PIXEL, 1, 1, ColorFormat::RGBA8888).unwrap(),
    )
}

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("visual_panel#spawn")
            .is_some(),
        "the typed pipeline owns `visual_panel`"
    );
    module
}

fn entity(world: &World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

fn widget_state(world: &World) -> Vec<String> {
    let tabs = world.get::<TabBar>(entity(world, "tabs")).unwrap();
    let canvas = world.get::<Canvas>(entity(world, "canvas")).unwrap();
    let img_s = world.get::<Image>(entity(world, "img_static")).unwrap();
    let img_b = world.get::<Image>(entity(world, "img_bound")).unwrap();
    let mfwd = world.get::<MirrorOf>(entity(world, "mirror_fwd")).unwrap();
    let mnamed = world
        .get::<MirrorOf>(entity(world, "mirror_named"))
        .unwrap();
    let card = entity(world, "later_card");
    let list_e = entity(world, "list");
    let list = world.get::<LazyList>(list_e).unwrap();
    let list_style = world.get::<Style>(list_e).unwrap();
    vec![
        format!(
            "tab:{} {} {:?} {:?}",
            tabs.count, tabs.selected, tabs.indicator_color, tabs.indicator_height
        ),
        format!("canvas:{}", canvas.ops.len()),
        format!(
            "img_s:{:?} {:?} {:?} {:?} {:?}",
            img_s.src, img_s.composite, img_s.radius, img_s.color, img_s.viewbox
        ),
        format!(
            "img_b:{:?} {:?} {:?}",
            img_b.src, img_b.color, img_b.viewbox
        ),
        format!("mfwd:{} {}", mfwd.source == card, mfwd.fade),
        format!("mnamed:{} {}", mnamed.source == card, mnamed.fade),
        format!(
            "list:{} {:?} grow={:?} min=({:?},{:?})",
            list.items.len(),
            list.item_extent,
            list_style.layout.grow,
            list_style.layout.min_width,
            list_style.layout.min_height,
        ),
    ]
}

#[test]
fn tabbar_canvas_image_mirror_and_lazy_list_match_native_state_and_pixels() {
    let module = typed_module();

    let mut native: Headless = App::headless(120, 100);
    native.with_default_systems();
    native.add_resource(image_manager());
    let native_root = native.spawn_root().id();
    let demo = native.add_model(module::Demo::new()).finish();
    native.compose(native_root, module::visual_panel(demo.clone()));
    native.add_system(module::paint_canvas::system());

    let mut vm: Headless = App::headless(120, 100);
    vm.with_default_systems();
    vm.add_resource(image_manager());
    let vm_root = vm.spawn_root().id();
    let handle = vm.load_module(&module).unwrap();
    let mod_id = handle.id();
    let slot = vm.module_model_slot(mod_id, "Demo").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, mod_id, "visual_panel", &[]).unwrap();
    vm.add_system(handle.system("paint_canvas").unwrap());

    native.step();
    vm.step();

    // Verify greedy viewport layout defaults on LazyList.
    let list_style = native
        .world
        .get::<Style>(entity(&native.world, "list"))
        .unwrap();
    assert_eq!(list_style.layout.grow, Fixed::ONE);
    assert_eq!(list_style.layout.min_width, Dimension::ZERO);
    assert_eq!(list_style.layout.min_height, Dimension::ZERO);

    assert_eq!(widget_state(&native.world), widget_state(&vm.world));
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
    let initial_native_px = pixels(&mut native);
    let initial_vm_px = pixels(&mut vm);
    assert_eq!(initial_native_px, initial_vm_px, "initial rendered pixels");

    // Tap the third tab on TabBar: verifies SelectionChanged event + indicator update.
    let tap_third_tab = |app: &mut Headless| {
        let tabs = entity(&app.world, "tabs");
        let rect = app.world.get::<ComputedRect>(tabs).unwrap().0;
        mirui::__macro_support::dispatch_entity_gesture(
            &mut app.world,
            &GestureEvent::Tap {
                x: rect.x + rect.w * Fixed::from_ratio(5, 6),
                y: rect.y + Fixed::from_int(4),
                target: tabs,
            },
            1,
        )
        .unwrap();
        app.step();
    };
    tap_third_tab(&mut native);
    tap_third_tab(&mut vm);

    assert_eq!(vm.read_model_field(slot, "tab").unwrap(), Val::u32(2));
    assert_eq!(vm.read_model_field(slot, "prev_tab").unwrap(), Val::u32(0));
    assert_eq!(widget_state(&native.world), widget_state(&vm.world));
    assert_eq!(
        pixels(&mut native),
        pixels(&mut vm),
        "pixels after tab selection"
    );

    // Switch bound Image to vector Path and update LazyList row count.
    mirui::__macro_support::with_world_scope(&mut native.world, || {
        demo.set_vector(true);
        demo.set_rows(9);
    });
    vm.call_model_method(mod_id, slot, "set_vector", &[Val::bool(true)])
        .unwrap();
    vm.call_model_method(mod_id, slot, "set_rows", &[Val::u32(9)])
        .unwrap();
    native.step();
    vm.step();

    assert_eq!(widget_state(&native.world), widget_state(&vm.world));
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
    let updated_native_px = pixels(&mut native);
    let updated_vm_px = pixels(&mut vm);
    assert_ne!(
        initial_native_px, updated_native_px,
        "switching Image source changes rendered pixels"
    );
    assert_eq!(
        updated_native_px, updated_vm_px,
        "pixels after vector Image switch"
    );
}

crate::dual_module!(icon_module {
    use mirui::ui::icons::ICON_PLAY;
    use mirui::prelude::ICON_HOME as HOME;
    use mirui::ui::widgets::{Icon, Image};

    const HOME_ASSET: IconAsset = HOME;

    #[model(export)]
    pub struct IconDemo {
        #[observe]
        pub starred: bool,
    }

    #[model]
    impl IconDemo {
        pub fn new() -> Self {
            Self { starred: true }
        }

        pub fn toggle(&mut self) {
            self.starred = !self.starred;
        }
    }

    #[compose(export)]
    pub fn icons_panel(state: model!(IconDemo)) -> Entity {
        ui! {
            Row (width: 120, height: 32, gap: 6, padding: 4) {
                Icon (HOME_ASSET, id: "home", color: Color::rgb(40, 140, 240))
                Icon (
                    id: "toggle",
                    path: $ if state.starred() { ICON_STAR } else { ICON_HEART },
                    color: $ if state.starred() { Color::rgb(240, 180, 30) } else { Color::rgb(255, 45, 65) },
                    width: 20,
                    height: 20,
                )
                Icon (id: "play", path: ICON_PLAY, color: Color::rgb(60, 200, 90), size: 18)
                Image (
                    id: "check_img",
                    src: ICON_CHECK,
                    color: Color::rgb(220, 70, 90),
                    width: 20,
                    height: 20,
                )
            }
        }
    }
});

#[test]
fn builtin_icons_and_icon_widget_match_native_pixels() {
    let module =
        compile_with(&Compiler::new(), icon_module::SOURCE).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("icons_panel#spawn")
            .is_some(),
        "the typed pipeline owns `icons_panel`"
    );

    let mut native: Headless = App::headless(120, 32);
    native.with_default_systems();
    let native_root = native.spawn_root().id();
    let state = native.add_model(icon_module::IconDemo::new()).finish();
    native.compose(native_root, icon_module::icons_panel(state.clone()));

    let mut vm: Headless = App::headless(120, 32);
    vm.with_default_systems();
    let vm_root = vm.spawn_root().id();
    let handle = vm.load_module(&module).unwrap();
    let mod_id = handle.id();
    let slot = vm.module_model_slot(mod_id, "IconDemo").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, mod_id, "icons_panel", &[]).unwrap();

    native.step();
    vm.step();
    let initial_native_px = pixels(&mut native);
    let initial_vm_px = pixels(&mut vm);
    for app in [&native, &vm] {
        for (key, size) in [("home", 24), ("play", 18), ("toggle", 20)] {
            let rect = app
                .world
                .get::<ComputedRect>(support::entity(&app.world, key))
                .unwrap()
                .0;
            assert_eq!(rect.w, Fixed::from_int(size), "{key}: {rect:?}");
            assert!(rect.h >= Fixed::from_int(size), "{key}: {rect:?}");
        }
    }
    assert_eq!(initial_native_px, initial_vm_px, "initial icon pixels");
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );

    state.toggle();
    vm.call_model_method(mod_id, slot, "toggle", &[]).unwrap();
    native.step();
    vm.step();
    let toggled_native_px = pixels(&mut native);
    let toggled_vm_px = pixels(&mut vm);
    assert_ne!(
        initial_native_px, toggled_native_px,
        "toggling reactive icon changes pixels"
    );
    assert_eq!(toggled_native_px, toggled_vm_px, "toggled icon pixels");
    let toggle = support::entity(&vm.world, "toggle");
    assert!(
        matches!(vm.world.get::<mirui::ui::widgets::Icon>(toggle).unwrap().color, mirui::ui::theme::ThemedColor::Raw(c) if c == mirui::types::Color::rgb(255, 45, 65))
    );
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
}
