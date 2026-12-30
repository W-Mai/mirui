use mirui::ecs::{Component, World};
use mirui::input::event::InputBlocked;
use mirui::input::event::focus::{Focusable, PointerFocus};
use mirui::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset, TouchAction};
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::{PhysicalRect, Transform, Transform3D};
use mirui::ui::widgets::background_blur::BackgroundBlur;
use mirui::ui::widgets::drop_shadow::{DropGlow, DropShadow};
use mirui::ui::widgets::follow_bounds::FollowBounds;
use mirui::ui::widgets::mirror::MirrorOf;
use mirui::ui::widgets::temporal_mix::TemporalMix;
use mirui::ui::widgets::{
    Placeholder, TabContent, Text, TransformOrigin, WidgetTransform, WidgetTransform3D,
};
use mirui::ui::{
    ConcentricRadius, FollowContour, Hidden, HitTarget, IgnoreHitTest, IgnoreSafeArea,
    InteractionFeedback, LayoutContainer, OffscreenRender, SafeAreaPadding, UserState,
};
use mirvm::{Module, Val, VmRuntime};

use mirui_test_support::alloc_track as tracking_allocator;

macro_rules! fixture {
    ($($item:tt)*) => {
        #[mirui::module]
        pub(crate) mod native { $($item)* }
        pub(crate) const SOURCE: &str = stringify!($($item)*);
    };
}

fixture! {
    use super::*;

    #[compose(export)]
    pub fn scene(angle: i32) -> Entity {
        ui! {
            Stack (id: "container", frame: (100, 100), container: true) [
                LayoutContainer,
            ] {
                View (id: "markers", frame: (20, 20)) [
                    IgnoreHitTest,
                    HitTarget,
                    SafeAreaPadding::top().additive(),
                    IgnoreSafeArea::bottom(),
                    ConcentricRadius::minimum(Fixed::from_int(6)),
                    FollowContour::with_margin(Fixed::from_int(6)).horizontal(),
                    Focusable,
                    PointerFocus::Preserve,
                    UserState::Errored,
                    TouchAction::PanX,
                    InteractionFeedback,
                    InputBlocked,
                ]
                View (id: "hidden", frame: (20, 20)) [
                    Hidden,
                ]
                View (id: "shadow") [
                    DropShadow::new(id("card"))
                        .with_blur_radius(2)
                        .with_offset(1, 2)
                        .with_color(ColorToken::Shadow)
                        .with_opacity(120),
                ]
                View (id: "glow") [
                    DropGlow::new(id("card")).with_blur_radius(2),
                ]
                View (id: "follower") [
                    FollowBounds::new(id("card"))
                        .with_content(true)
                        .with_outset(2)
                        .with_offset(1, 2)
                        .with_transition(SNAPPY),
                ]
                View (id: "mirror") [
                    MirrorOf::new(id("card")).with_fade(200),
                ]
                View (id: "temporal") [
                    TemporalMix::new(id("card")).with_mix(160),
                ]
                View (id: "tab") [
                    TabContent {
                        tab_bar: id("card"),
                        index: 2,
                    },
                ]
                View (id: "blur", frame: (14, 18)) [
                    BackgroundBlur::new(2).with_spread(1),
                ]
                View (id: "scroll", frame: (20, 20)) [
                    ScrollConfig {
                        direction: ScrollAxis::Both,
                        elastic: false,
                        keyboard: true,
                        content_height: Fixed::ONE,
                        content_width: Fixed::ONE,
                        transition: Some(SNAPPY),
                    },
                    ScrollOffset {
                        x: Fixed::ONE,
                        y: Fixed::ZERO,
                    },
                ]
                View (id: "label", frame: (25, 20)) [
                    Text::label("Label"),
                    Placeholder::new("Hint"),
                ]
                View (id: "text", frame: (25, 20)) [
                    Text::new("Plain"),
                ]
                View (
                    id: "card",
                    frame: (48, 32),
                    bg_color: Color::rgb(190, 65, 70),
                    opacity: 190
                ) [
                    OffscreenRender::with_scale(Fixed::ONE),
                    NodeOpacity::new(51),
                    TransformOrigin::TOP_LEFT,
                    WidgetTransform(Transform::translate(Fixed::ONE, Fixed::ONE)),
                    WidgetTransform3D(
                        Transform3D::rotate_y_perspective(Fixed::from_int(angle), Fixed::from_int(100))
                            .compose(&Transform3D::IDENTITY),
                    ),
                ]
                View (id: "constant", frame: (22, 20), bg_color: Color::rgb(25, 80, 100)) [
                    WidgetTransform3D(
                        Transform3D::rotate_x_perspective(Fixed::from_int(20), Fixed::from_int(80)),
                    ),
                    WidgetTransform(
                        Transform::rotate_deg(Fixed::from_int(angle)).compose(&Transform::IDENTITY),
                    ),
                ]
            }
        }
    }
}

type TestApp = App<mirui::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn app() -> TestApp {
    App::builder(FramebufSurface::headless(100, 100))
        .config(AppConfig::default().offscreen_pool_budget(120_000))
        .build()
}

fn has<C: Component>(aot: &World, vm: &World, name: &str) {
    for world in [aot, vm] {
        assert!(
            world.has::<C>(world.find_by_id(name).unwrap()),
            "missing {} on {name}",
            core::any::type_name::<C>()
        );
    }
}

/// `source` compiled by the typed pipeline, which owns `compose`.
fn typed(compiler: mircc::Compiler, source: &str, compose: &str) -> Module {
    let compiled = compiler
        .compile_str(source)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function(&format!("{compose}#spawn"))
            .is_some(),
        "the typed pipeline owns `{compose}`"
    );
    module
}

#[test]
fn built_in_enchants_mount_with_native_component_and_pixel_parity() {
    let mut aot = app();
    let root = aot.spawn_root().id();
    aot.compose(root, native::scene(28));

    let mut vm = app();
    let root = vm.spawn_root().id();
    let module = typed(mircc::Compiler::new(), SOURCE, "scene");
    let id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "scene", &[Val::i32(28)]).unwrap();

    let (a, v) = (&aot.world, &vm.world);
    has::<LayoutContainer>(a, v, "container");
    has::<IgnoreHitTest>(a, v, "markers");
    has::<HitTarget>(a, v, "markers");
    has::<SafeAreaPadding>(a, v, "markers");
    has::<IgnoreSafeArea>(a, v, "markers");
    has::<ConcentricRadius>(a, v, "markers");
    has::<FollowContour>(a, v, "markers");
    has::<Focusable>(a, v, "markers");
    has::<PointerFocus>(a, v, "markers");
    has::<UserState>(a, v, "markers");
    has::<TouchAction>(a, v, "markers");
    has::<InteractionFeedback>(a, v, "markers");
    has::<InputBlocked>(a, v, "markers");
    has::<Hidden>(a, v, "hidden");
    has::<OffscreenRender>(a, v, "card");
    has::<TransformOrigin>(a, v, "card");
    has::<Text>(a, v, "label");
    has::<Text>(a, v, "text");
    has::<Placeholder>(a, v, "label");
    has::<DropShadow>(a, v, "shadow");
    has::<DropGlow>(a, v, "glow");
    has::<BackgroundBlur>(a, v, "blur");
    has::<FollowBounds>(a, v, "follower");
    has::<MirrorOf>(a, v, "mirror");
    has::<TemporalMix>(a, v, "temporal");
    has::<TabContent>(a, v, "tab");
    has::<ScrollConfig>(a, v, "scroll");
    has::<ScrollOffset>(a, v, "scroll");
    has::<WidgetTransform>(a, v, "card");
    has::<WidgetTransform>(a, v, "constant");
    has::<WidgetTransform3D>(a, v, "card");
    has::<WidgetTransform3D>(a, v, "constant");

    for world in [a, v] {
        let find = |name| world.find_by_id(name).unwrap();
        let card = find("card");
        assert_eq!(
            world.get::<DropShadow>(find("shadow")).unwrap().source,
            card
        );
        assert_eq!(world.get::<DropGlow>(find("glow")).unwrap().source, card);
        assert_eq!(
            world.get::<FollowBounds>(find("follower")).unwrap().target,
            card
        );
        assert_eq!(world.get::<MirrorOf>(find("mirror")).unwrap().source, card);
        assert_eq!(
            world.get::<TemporalMix>(find("temporal")).unwrap().source,
            card
        );
        assert_eq!(world.get::<TabContent>(find("tab")).unwrap().tab_bar, card);
        assert!(
            world
                .get::<FollowBounds>(find("follower"))
                .unwrap()
                .transition
                .is_some()
        );
        assert_eq!(
            *world.get::<SafeAreaPadding>(find("markers")).unwrap(),
            SafeAreaPadding::top().additive()
        );
        assert_eq!(
            *world.get::<IgnoreSafeArea>(find("markers")).unwrap(),
            IgnoreSafeArea::bottom()
        );
        assert_eq!(
            *world.get::<ConcentricRadius>(find("markers")).unwrap(),
            ConcentricRadius::minimum(Fixed::from_int(6))
        );
        assert_eq!(
            *world.get::<FollowContour>(find("markers")).unwrap(),
            FollowContour::with_margin(Fixed::from_int(6)).horizontal()
        );
        assert_eq!(world.get::<NodeOpacity>(card).unwrap().0, 190);
        let label = world.get::<Text>(find("label")).unwrap();
        let text = world.get::<Text>(find("text")).unwrap();
        assert_eq!(
            *label.paragraph(),
            mirui::ui::widgets::ParagraphStyle::label()
        );
        assert_eq!(
            *text.paragraph(),
            mirui::ui::widgets::ParagraphStyle::default()
        );
    }

    aot.step();
    vm.step();
    let native = aot.snapshot().unwrap().unwrap();
    let dynamic = vm.snapshot().unwrap().unwrap();
    let native = native.pixels().unwrap().unwrap();
    let dynamic = dynamic.pixels().unwrap().unwrap();
    assert_eq!(
        native
            .bytes()
            .iter()
            .zip(dynamic.bytes())
            .position(|(a, b)| a != b),
        None
    );
    vm.step();
    assert_eq!(
        tracking_allocator::tracked_allocations(|| {
            for _ in 0..16 {
                vm.step();
            }
        }),
        0
    );
}

/// Components a native extension describes, which typed code attaches
/// through their described constructors and fields.
mod fixture {
    use mirui::types::Fixed;

    #[mirui::component]
    #[mirui::native(namespace = "fixture", component)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ExtComp {
        pub distance: Fixed,
        pub enabled: bool,
    }

    #[mirui::native]
    impl ExtComp {
        pub fn new(distance: Fixed, enabled: bool) -> Self {
            Self { distance, enabled }
        }
    }

    thread_local! {
        pub static DEFAULTS: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    }

    impl Default for ExtComp {
        fn default() -> Self {
            DEFAULTS.set(DEFAULTS.get() + 1);
            Self::new(Fixed::ZERO, false)
        }
    }

    // Neither the private helper nor its policy appears in the manifest.
    #[mirui::component(requires(super::ScrollConfig))]
    #[derive(Default)]
    struct Helper;

    #[mirui::component(requires(ExtComp, Helper))]
    #[mirui::native(namespace = "fixture", component)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct ExtTag;

    mirui::native_manifest! {
        pub Fixture;
        namespace = "fixture";
        version = 1;
        types: [ExtComp, ExtTag];
        impls: [ExtComp];
        components: [ExtComp, ExtTag];
    }
}

mod extension_fixture {
    use super::*;

    fixture! {
        use super::*;
        use fixture::{ExtComp, ExtTag};

        #[compose(export)]
        pub fn custom(distance: Fixed) -> Entity {
            ui! {
                Column () {
                    View (id: "constructor") [
                        ExtTag,
                        ExtComp::new(distance, true),
                    ]
                    View (id: "named") [
                        ExtComp {
                            enabled: false,
                            distance: Fixed::ONE,
                        },
                        ExtTag,
                    ]
                    View (id: "implicit") [
                        ExtTag,
                    ]
                    View (id: "plain")
                }
            }
        }
    }
}

#[test]
fn extension_enchants_mount_with_static_and_dynamic_arguments() {
    use fixture::{ExtComp, ExtTag};
    use mirui::api::NativeApi;

    let mut aot = app();
    let root = aot.spawn_root().id();
    let distance = Fixed::from_int(13);
    aot.compose(root, extension_fixture::native::custom(distance));
    assert_eq!(fixture::DEFAULTS.get(), 1);

    let mut vm = app();
    vm.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<fixture::Fixture>()
            .unwrap(),
    );
    let root = vm.spawn_root().id();
    let module = typed(
        mircc::Compiler::new().with_api(fixture::Fixture::description()),
        extension_fixture::SOURCE,
        "custom",
    );
    let id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "custom", &[Val::fixed(distance)]).unwrap();
    assert_eq!(fixture::DEFAULTS.get(), 2);
    for world in [&aot.world, &vm.world] {
        let plain = world.find_by_id("plain").unwrap();
        assert!(!world.has::<ExtComp>(plain));
        assert!(!world.has::<ScrollOffset>(plain));
    }
    for name in ["constructor", "named", "implicit"] {
        has::<ExtTag>(&aot.world, &vm.world, name);
        has::<ScrollConfig>(&aot.world, &vm.world, name);
        has::<ScrollOffset>(&aot.world, &vm.world, name);
        let read = |world: &World| {
            let entity = world.find_by_id(name).unwrap();
            *world.get::<ExtComp>(entity).unwrap()
        };
        assert_eq!(read(&aot.world), read(&vm.world));
    }
}

/// A sibling looked up before it is built is reserved under its `id`, as
/// the native expansion reserves it, wherever the first sibling is.
mod forward_fixture {
    use super::*;

    fixture! {
        use super::*;

        #[compose]
        fn badge(source: Entity) -> Entity {
            ui! {
                View (id: "badge") [
                    MirrorOf::new(source),
                ]
            }
        }

        #[compose(export)]
        pub fn forward(opacity: i32) -> Entity {
            ui! {
                Column () {
                    badge (id("card"))
                    View (id: "shadow") [
                        DropShadow::new(id(card)).with_opacity(opacity as u8),
                    ]
                    Column (id: "group") {
                        View (id: "inner") [
                            DropGlow::new(id("late")),
                        ]
                        View (id: "late")
                    }
                    View (id: "card")
                }
            }
        }
    }
}

#[test]
fn forward_ids_resolve_to_reserved_siblings_like_native() {
    let mut aot = app();
    let root = aot.spawn_root().id();
    aot.compose(root, forward_fixture::native::forward(17));

    let mut vm = app();
    let root = vm.spawn_root().id();
    let module = typed(mircc::Compiler::new(), forward_fixture::SOURCE, "forward");
    let id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "forward", &[Val::i32(17)]).unwrap();
    for world in [&aot.world, &vm.world] {
        let find = |name| world.find_by_id(name).unwrap();
        let card = find("card");
        assert_eq!(world.get::<MirrorOf>(find("badge")).unwrap().source, card);
        let shadow = world.get::<DropShadow>(find("shadow")).unwrap();
        assert_eq!((shadow.source, shadow.opacity), (card, 17));
        assert_eq!(
            world.get::<DropGlow>(find("inner")).unwrap().source,
            find("late")
        );
    }
}

/// What rustc rejects of `id(..)` lookups is rejected: a key that is not a
/// literal or a name, and a value of the wrong type.
#[test]
fn id_lookups_native_code_rejects_are_rejected() {
    for (body, expected) in [
        (
            "View (id: \"shadow\") [ DropShadow::new(id(format!(\"card{}\", number))) ]",
            "`id`",
        ),
        (
            "View (id: \"shadow\") [ DropShadow::new(id(\"card\")).with_opacity(number) ]",
            "mismatched types",
        ),
    ] {
        let source = format!(
            "#[compose(export)] pub fn dynamic(number: i32) -> Entity {{ ui! {{ Column () {{ {body} View (id: \"card17\") }} }} }}"
        );
        let Err(error) = mircc::Compiler::new().compile_str(&source) else {
            panic!("accepted {body}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{body}: {error}");
    }
}

/// A lookup of an `id` no widget has fails where native code panics.
#[test]
fn a_missing_id_traps_where_native_code_panics() {
    let source = r#"
        #[compose(export)]
        pub fn dynamic() -> Entity {
            ui! { Column () { View (id: "unresolved") [ MirrorOf::new(id("missing")) ] } }
        }
    "#;
    let module = typed(mircc::Compiler::new(), source, "dynamic");
    let mut app = app();
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    let error = VmRuntime::mount(&mut app.world, root, id, "dynamic", &[]).unwrap_err();
    assert!(format!("{error:?}").contains("Trap"), "{error:?}");
}

#[test]
fn scroll_policy_attaches_without_an_explicit_position_and_before_initial_props() {
    let module = typed(
        mircc::Compiler::new(),
        r#"
        use mirui::prelude::*;
        use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
        #[compose(export)]
        pub fn panel() -> Entity {
            ui! {
                Column () {
                    View (id: "config", width: 32, height: 20) [ScrollConfig::default()] {
                        View (width: 32, height: 46, shrink: 0.0)
                    }
                    View (id: "initial", scroll_offset: ScrollOffset {
                        x: Fixed::ZERO, y: Fixed::from_int(4),
                    }) [ScrollConfig::default()]
                    Scroll (id: "custom") [ScrollConfig::default()]
                    Scroll (id: "builtin")
                }
            }
        }
    "#,
        "panel",
    );
    let mut vm = app();
    let root = vm.spawn_root().id();
    let module_id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, module_id, "panel", &[]).unwrap();
    for (name, y, elastic) in [
        ("config", 0, true),
        ("initial", 4, true),
        ("custom", 0, true),
        ("builtin", 0, false),
    ] {
        let node = vm.find_by_id(name).unwrap();
        assert_eq!(vm.world.get::<ScrollConfig>(node).unwrap().elastic, elastic);
        assert_eq!(vm.world.get::<ScrollOffset>(node).unwrap().y, y);
    }
    vm.step();
    let node = vm.find_by_id("config").unwrap();
    vm.send_input(mirui::input::event::input::InputEvent::Wheel {
        x: 8.into(),
        y: 8.into(),
        dx: Fixed::ZERO,
        dy: (-8).into(),
    });
    assert_eq!(vm.world.get::<ScrollOffset>(node).unwrap().y, 8);
}
