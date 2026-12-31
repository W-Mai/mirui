use mirui::anim::{PropertyAnimationPool, TransformState, is_exiting};
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::{MonoClock, World};
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::PhysicalRect;
use mirui::ui::{Children, ComputedRect, OffscreenRender, Style};
use mirvm::{Module, Val, VmRuntime};

use mirui_test_support::alloc_track as tracking_allocator;

macro_rules! fixture {
    ($($item:tt)*) => {
        #[mirui::module]
        mod native { $($item)* }
        const SOURCE: &str = stringify!($($item)*);
    };
}

fixture! {
    use mirui::prelude::*;
    use mirui::anim::{Presence, ease};
    use mirui::ui::{OffscreenRender, layout::{FlexDirection, Padding}};
    use mirui::ui::widgets::navigation::PageTransition;
    use mirui::ui::widgets::page_view::CreatePage;

    const ENTER: Presence = Presence::new(SNAPPY)
        .slide_px(0, 12).scale(Fixed::from_f32(0.94)).fade();
    const EXIT: Presence = Transition::tween(160, &ease::OUT).slide_px(0, 8).opacity(0);
    const CARD: StylePreset = style! {
        frame: (24, 16),
        bg_color: Color::rgb(240, 50, 40),
        enter: ENTER,
        exit: INTERACTIVE.fade(),
        opacity: 190,
    };

    #[model(export)]
    pub struct State {
        #[observe]
        value: i32,
        #[observe]
        page: u32,
    }

    #[model]
    impl State {
        pub fn new() -> Self {
            Self { value: 0, page: 0 }
        }

        pub fn set(&mut self, value: i32, page: u32) {
            self.value = value;
            self.page = page;
        }
    }

    #[compose]
    fn branch_card() -> Entity {
        ui! {
            View (id: "branch", style: CARD, exit: EXIT) [
                OffscreenRender::default(),
            ]
        }
    }

    #[compose(export)]
    pub fn scene(state: model!(State)) -> Entity {
        ui! {
            Column (id: "container", frame: (120, 180), direction: FlexDirection::Column) {
                View (
                    id: "responsive",
                    frame: (64, 28),
                    direction: @parent.width {
                        if parent.width < Fixed::from_int(100) {
                            FlexDirection::Stack
                        } else {
                            FlexDirection::Row
                        }
                    },
                    padding: @parent.height {
                        if parent.height < Fixed::from_int(100) {
                            Padding::px(1)
                        } else {
                            Padding::hv_px(3, 2)
                        }
                    },
                    border_radius: @parent.width { if parent.width < Fixed::from_int(100) { 2 } else { 4 } },
                    bg_color: Color::rgb(30, 40, 80)
                ) {
                    View (frame: (10, 14), bg_color: Color::rgb(30, 140, 180))
                    View (frame: (14, 10), bg_color: Color::rgb(190, 120, 40))
                }
                Column (frame: (40, 40)) {
                    View (
                        id: "stack",
                        frame: (32, 16),
                        direction: @parent.width { FlexDirection::Stack },
                        padding: @parent.height {
                            if parent.height < Fixed::from_int(50) {
                                Padding::px(1)
                            } else {
                                Padding::hv_px(3, 2)
                            }
                        },
                        bg_color: Color::rgb(30, 40, 80)
                    ) {
                        View (frame: (5, 5), bg_color: Color::rgb(100, 90, 30))
                        View (frame: (2, 2), bg_color: Color::rgb(200, 210, 30))
                    }
                }
                View (
                    id: "visible",
                    style: CARD,
                    visible: ${ state.value() > 0 },
                    enter: ENTER,
                    exit: INTERACTIVE.fade(),
                    opacity: ${ if state.value() > 1 { 160 } else { 210 } }
                ) [
                    OffscreenRender::with_scale(Fixed::HALF),
                    NodeOpacity::new(51),
                ]
                Row (id: "branches") {
                    if ${ state.value() > 0 } {
                        branch_card ()
                    }
                }
                Row (id: "switch") {
                    if ${ state.value() > 0 } {
                        View (
                            frame: (24, 16),
                            bg_color: Color::rgb(220, 80, 35),
                            enter: ENTER,
                            exit: EXIT
                        )
                    } else {
                        View (
                            frame: (24, 16),
                            bg_color: Color::rgb(70, 90, 230),
                            enter: ENTER,
                            exit: EXIT
                        )
                    }
                }
                Row (
                    id: "rows",
                    direction: ${ if state.value() < 2 { FlexDirection::Row } else { FlexDirection::Column } }
                ) {
                    walk ${ 0..state.value() } with index {
                        View (
                            width: ${ index + 12 },
                            height: 14,
                            bg_color: Color::rgb(90, 220, 120),
                            enter: ENTER,
                            exit: EXIT
                        ) [
                            OffscreenRender::new(),
                        ]
                    }
                    View (frame: (14, 14), bg_color: Color::rgb(70, 90, 230))
                }
                PageView (
                    id: "page",
                    page: ${ state.page() },
                    frame: (72, 32),
                    transition: PageTransition::custom(SNAPPY.slide_px(0, 20).fade(), INTERACTIVE.fade())
                ) on CreatePage(|_ev: event!(CreatePage < u32 >)| {
                    ui!(View(frame : (72, 32), bg_color : Color::rgb(10, 160, 140)))
                })
            }
        }
    }

    #[compose(export)]
    pub fn page_presets() -> Entity {
        ui! {
            Column () {
                PageView (id: "slide", page: 0u32, transition: PageTransition::slide(SMOOTH))
                PageView (id: "fade", page: 0u32, transition: PageTransition::fade(BOUNCY))
            }
        }
    }

    #[compose(export)]
    pub fn reusable(state: model!(State)) -> Entity {
        ui! {
            Column (frame: (96, 96)) {
                View (
                    id: "reusable",
                    style: CARD,
                    visible: ${ state.value() > 0 },
                    border_radius: ${ if state.value() > 1 { 6 } else { 2 } },
                    animate: (border_radius = SNAPPY)
                ) [
                    OffscreenRender::new(),
                ]
            }
        }
    }
}

type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn app() -> TestApp {
    let mut app = App::builder(FramebufSurface::headless(128, 192))
        .config(AppConfig::default().offscreen_pool_budget(100_000))
        .build();
    app.with_widget(mirui::ui::widgets::page_view::view::<u32>())
        .with_widget(mirui::ui::widgets::page_view::view::<mirui::api::DynValue<0>>());
    app.world.insert_resource(MonoClock::manual(0));
    app
}

fn mount_vm(
    app: &mut TestApp,
    compose: &str,
) -> (mirvm::runtime::ModuleId, mirvm::model::ModelSlotId) {
    let root = app.spawn_root().id();
    let output = mircc::Compiler::new().compile_str(SOURCE).unwrap();
    let module = Module::from_mrvm(output.mrvm_bytes).unwrap();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, compose, &[]).unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(id, "State")
        .unwrap();
    (id, slot)
}

fn pixels(app: &mut TestApp) -> Vec<u8> {
    app.world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(16);
    app.step();
    app.snapshot()
        .unwrap()
        .unwrap()
        .pixels()
        .unwrap()
        .unwrap()
        .bytes()
        .to_vec()
}

fn compare(aot: &mut TestApp, vm: &mut TestApp, stage: &str) {
    let (aot, vm) = (pixels(aot), pixels(vm));
    assert_eq!(aot.len(), vm.len());
    assert_eq!(
        aot.iter().zip(&vm).position(|(a, b)| a != b),
        None,
        "{stage}"
    );
}

fn entity(world: &World, name: &str) -> Entity {
    world.find_by_id(name).unwrap()
}

#[test]
fn layout_and_presence_match_aot_at_mount_during_motion_and_after_reversal() {
    let mut aot = app();
    let root = aot.spawn_root().id();
    let state = aot.add_model(native::State::new()).finish();
    aot.compose(root, native::scene(state.clone()));

    let mut vm = app();
    let (id, slot) = mount_vm(&mut vm, "scene");
    compare(&mut aot, &mut vm, "mount");
    let container = entity(&vm.world, "responsive");
    let responsive = vm.world.get::<Style>(container).unwrap();
    assert_eq!(
        responsive.layout.direction,
        mirui::ui::layout::FlexDirection::Row
    );
    assert_eq!(
        responsive.layout.padding,
        mirui::ui::layout::Padding::hv_px(3, 2)
    );
    let stack = vm.world.get::<Style>(entity(&vm.world, "stack")).unwrap();
    assert_eq!(
        stack.layout.direction,
        mirui::ui::layout::FlexDirection::Stack
    );
    assert_eq!(stack.layout.padding, mirui::ui::layout::Padding::px(1));
    let page_entity = entity(&vm.world, "page");
    let visible = entity(&vm.world, "visible");
    let branch = entity(&vm.world, "branch");
    assert_eq!(
        vm.world.get::<OffscreenRender>(visible).unwrap().scale,
        Fixed::HALF
    );
    assert_eq!(
        vm.world.get::<NodeOpacity>(branch).map_or(255, |o| o.0),
        190
    );
    assert_eq!(
        vm.world.get::<NodeOpacity>(visible).map_or(255, |o| o.0),
        210
    );
    for name in ["responsive", "stack", "page", "rows"] {
        assert_eq!(
            aot.world
                .get::<ComputedRect>(entity(&aot.world, name))
                .unwrap()
                .0,
            vm.world
                .get::<ComputedRect>(entity(&vm.world, name))
                .unwrap()
                .0
        );
    }

    for (value, page, frames, stage) in [
        (2, 1, 24, "enter"),
        (0, 0, 3, "exit"),
        (1, 1, 24, "reverse and insert"),
        (0, 0, 24, "settle hidden"),
    ] {
        state.set(value, page);
        VmRuntime::call_model_method(
            &mut vm.world,
            id,
            slot,
            "set",
            &[Val::i32(value), Val::u32(page)],
        )
        .unwrap();
        for frame in 0..frames {
            compare(&mut aot, &mut vm, &format!("{stage} frame {frame}"));
            if stage == "enter" && frame == 0 {
                let viewport = vm.world.get::<Children>(page_entity).unwrap().0[0];
                let pages = &vm.world.get::<Children>(viewport).unwrap().0;
                assert_eq!(pages.len(), 2);
                assert!(
                    pages
                        .iter()
                        .all(|&page| vm.world.has::<OffscreenRender>(page))
                );
            }
            if stage == "exit" && frame == 0 {
                let branch = entity(&vm.world, "branch");
                assert!(is_exiting(&vm.world, branch));
                let rows = entity(&vm.world, "rows");
                let children = &vm.world.get::<Children>(rows).unwrap().0;
                assert!(!is_exiting(&vm.world, children[0]));
                assert!(
                    children[1..]
                        .iter()
                        .all(|&child| is_exiting(&vm.world, child))
                );
            }
        }
    }
}

#[test]
fn nested_compose_samples_animated_arguments_after_the_parent_prologue() {
    let mut vm = app();
    let root = vm.spawn_root().id();
    let source = r#"
    #[compose]
    fn child(amount: i32) -> Entity {
        let size = amount + 3;
        ui! {
            View (id: "child", width: ${ size }, height: 12)
        }
    }

    #[compose]
    fn second() -> Entity {
        let value = 5 + 7;
        ui! {
            View (id: "upper", width: value, height: 12)
        }
    }

    #[compose(export)]
    pub fn nested() -> Entity {
        let start = 11;
        let smooth = animated!(SNAPPY, start);
        let extra = 2;
        ui! {
            Column () {
                child (smooth.get() + extra)
                second ()
            }
        }
    }

    "#;
    let output = mircc::Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(output.mrvm_bytes).unwrap();
    let id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "nested", &[]).unwrap();
    pixels(&mut vm);
    for (name, width) in [("child", 16), ("upper", 12)] {
        let rect = vm
            .world
            .get::<ComputedRect>(entity(&vm.world, name))
            .unwrap();
        assert_eq!(rect.0.w, Fixed::from_int(width));
    }
}

#[test]
fn warmed_vm_presence_and_property_animation_cycles_do_not_allocate() {
    let mut vm = app();
    let (id, slot) = mount_vm(&mut vm, "reusable");
    pixels(&mut vm);
    VmRuntime::call_model_method(&mut vm.world, id, slot, "set", &[Val::i32(1), Val::u32(0)])
        .unwrap();
    pixels(&mut vm);
    for _ in 0..48 {
        PropertyAnimationPool::advance(&mut vm.world);
    }
    let card = entity(&vm.world, "reusable");
    let cycle = |world: &mut World| {
        for value in [2, 0, 1] {
            VmRuntime::call_model_method(world, id, slot, "set", &[Val::i32(value), Val::u32(0)])
                .unwrap();
            flush_signal_dirty(world);
            let opacity = world.get::<NodeOpacity>(card).map_or(255, |o| o.0);
            if value == 1 {
                assert_eq!(opacity, 0);
            } else if value == 0 {
                assert!(is_exiting(world, card));
            }
            for _ in 0..48 {
                PropertyAnimationPool::advance(world);
            }
            assert!(
                world
                    .get::<TransformState>(card)
                    .is_none_or(|pose| *pose == TransformState::default())
            );
        }
    };
    for _ in 0..4 {
        cycle(&mut vm.world);
    }
    assert_eq!(
        tracking_allocator::tracked_allocations(|| {
            for _ in 0..16 {
                cycle(&mut vm.world);
            }
        }),
        0
    );
}

#[test]
fn page_slide_and_fade_accept_spring_presets() {
    use mirui::ui::widgets::navigation::PageTransition;
    use mirui::ui::widgets::page_view::PageView;
    let mut vm = app();
    mount_vm(&mut vm, "page_presets");
    for (name, transition) in [
        ("slide", PageTransition::slide(SMOOTH)),
        ("fade", PageTransition::fade(BOUNCY)),
    ] {
        let page = vm
            .world
            .get::<PageView<mirui::api::DynValue<0>>>(entity(&vm.world, name))
            .unwrap();
        assert!(page.transition == transition);
    }
}

#[test]
fn invalid_presence_constants_report_the_expression() {
    let error = mircc::Compiler::new()
        .compile_str("const BAD: Presence = SNAPPY.opacity(256);")
        .expect_err("invalid opacity must fail compilation");
    assert!(
        error
            .to_string()
            .contains("literal `256` is out of range for `u8`"),
        "{error}"
    );
}
