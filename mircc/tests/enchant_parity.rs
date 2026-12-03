use mirui::ecs::{Component, World};
use mirui::input::event::InputBlocked;
use mirui::input::event::focus::{Focusable, PointerFocus};
use mirui::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset, TouchAction};
use mirui::prelude::*;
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
    Hidden, HitTarget, IgnoreHitTest, InteractionFeedback, LayoutContainer, OffscreenRender,
    RespectSafeArea, UserState,
};
use mirvm::{Module, Val, VmRuntime};

#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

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
                    RespectSafeArea,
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
                    OffscreenRender::with_scale(Fixed::ONE).with_opacity(51),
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
    let mut app = App::headless(100, 100);
    app.with_default_widgets().with_default_systems();
    app.with_offscreen_pool_budget(120_000);
    app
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

#[test]
fn built_in_enchants_mount_with_native_component_and_pixel_parity() {
    let mut aot = app();
    let root = aot.spawn_root().id();
    aot.compose(root, native::scene(28));

    let mut vm = app();
    let root = vm.spawn_root().id();
    let compiled = mircc::Compiler::new().compile_str(SOURCE).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "scene", &[Val::i32(28)]).unwrap();

    let (a, v) = (&aot.world, &vm.world);
    has::<LayoutContainer>(a, v, "container");
    has::<IgnoreHitTest>(a, v, "markers");
    has::<HitTarget>(a, v, "markers");
    has::<RespectSafeArea>(a, v, "markers");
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
        assert_eq!(world.get::<OffscreenRender>(card).unwrap().opacity, 190);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ExtComp {
    distance: Fixed,
    enabled: bool,
}
impl Component for ExtComp {}

impl ExtComp {
    fn new(distance: Fixed, enabled: bool) -> Self {
        Self { distance, enabled }
    }
}

struct ExtTag;
impl Component for ExtTag {}

mod extension_fixture {
    use super::*;

    fixture! {
        use super::*;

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
                    ]
                }
            }
        }
    }
}

#[test]
fn extension_enchants_mount_with_static_and_dynamic_arguments() {
    use mirui_schema::enchant::EnchantArgDesc;
    use mirui_schema::extension::{EXTENSION_ID_BASE, ExtensionEnchantDesc, ExtensionSchema};
    use mirui_schema::prop::PropValueKind;

    static EXTENSION: ExtensionSchema = ExtensionSchema {
        namespace: "fixture",
        version: 1,
        widgets: &[],
        enchants: &[
            ExtensionEnchantDesc {
                local_id: 0,
                name: "ExtTag",
                args: &[],
                supports_id_ref: false,
                run_before_props: true,
            },
            ExtensionEnchantDesc {
                local_id: 1,
                name: "ExtComp",
                supports_id_ref: false,
                run_before_props: false,
                args: &[
                    EnchantArgDesc {
                        name: "distance",
                        kind: PropValueKind::Fixed,
                        optional: false,
                    },
                    EnchantArgDesc {
                        name: "enabled",
                        kind: PropValueKind::Bool,
                        optional: false,
                    },
                ],
            },
        ],
    };

    let mut aot = app();
    let root = aot.spawn_root().id();
    let distance = Fixed::from_int(13);
    aot.compose(root, extension_fixture::native::custom(distance));

    let mut vm = app();
    vm.add_plugin(
        mirvm::ModuleResourcesPlugin::new()
            .with_extension(&EXTENSION)
            .with_enchant(EXTENSION_ID_BASE, |world, entity, _, _, _, _| {
                world.insert(entity, ExtTag);
                Ok(())
            })
            .with_enchant(EXTENSION_ID_BASE + 1, |world, entity, args, _, _, _| {
                world.insert(
                    entity,
                    ExtComp::new(args[0].as_fixed()?, args[1].as_bool()?),
                );
                Ok(())
            }),
    );
    let root = vm.spawn_root().id();
    let compiled = mircc::Compiler::new()
        .with_extension(&EXTENSION)
        .compile_str(extension_fixture::SOURCE)
        .unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let id = VmRuntime::instantiate_module(&mut vm.world, &module).unwrap();
    VmRuntime::mount(&mut vm.world, root, id, "custom", &[Val::fixed(distance)]).unwrap();
    has::<ExtTag>(&aot.world, &vm.world, "constructor");
    for name in ["constructor", "named"] {
        let read = |world: &World| {
            let entity = world.find_by_id(name).unwrap();
            *world.get::<ExtComp>(entity).unwrap()
        };
        assert_eq!(read(&aot.world), read(&vm.world));
    }
}

#[test]
fn deferred_enchants_evaluate_scratch_strings_after_forward_ids_exist() {
    let source = r#"
        #[compose(export)]
        pub fn dynamic(number: i32) -> Entity {
            ui! {
                Column () {
                    View (id: "shadow") [
                        DropShadow::new(id(format!("card{}", number))).with_opacity(number),
                    ]
                    View (id: "unresolved") [
                        MirrorOf::new(id("missing")),
                    ]
                    View (id: "card17")
                }
            }
        }
    "#;
    let compiled = mircc::Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let mut app = app();
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "dynamic", &[Val::i32(17)]).unwrap();
    let shadow = app.world.find_by_id("shadow").unwrap();
    let unresolved = app.world.find_by_id("unresolved").unwrap();
    let card = app.world.find_by_id("card17").unwrap();
    let component = app.world.get::<DropShadow>(shadow).unwrap();
    assert_eq!(component.source, card);
    assert_eq!(component.opacity, 17);
    assert!(!app.world.has::<MirrorOf>(unresolved));
}
