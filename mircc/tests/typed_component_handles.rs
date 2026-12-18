//! Native-vs-VM parity and lifecycle tests for module-local `#[component]`
//! structs carrying opaque handles (`ThemeId`), `Option<ThemeId>`, `String`,
//! and non-legacy scalar / multi-slot fields, including hot-reload survival
//! and despawn/unload handle release.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock};
use mirui::prelude::{Color, ColorToken, Theme, ThemeInfo};
use mirui::types::Fixed;
use mirui::ui::{Children, ComputedRect, IdMap, despawn_subtree};
use mirvm::Module;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::compile_with;

crate::dual_module!(module {
    use mirui::prelude::{Color, ColorToken, ThemeId};

    #[component]
    pub struct ThemeChoice(pub ThemeId);

    #[component]
    pub struct RichTag {
        pub fallback: Option<ThemeId>,
        pub label: String,
        pub weight: f32,
    }

    #[event]
    fn choose_theme(
        event: event!(Tap),
        choices: query!(ThemeChoice),
        tags: query!(RichTag),
        commands: commands!(),
    ) {
        if let Some(tag) = tags.get(event.target) {
            if let Some(ref fb) = tag.fallback {
                if tag.weight > 1.5 && !tag.label.is_empty() {
                    commands.set_theme(fb);
                    return;
                }
            }
        }
        if let Some(choice) = choices.get(event.target) {
            commands.set_theme(&choice.0);
        }
    }

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column (width: 120, height: 120, gap: 4) {
                View (id: "btn_amber", width: 120, height: 36, bg_color: ColorToken::Primary) [
                    ThemeChoice(ThemeId::new("amber")),
                    RichTag {
                        fallback: None,
                        label: String::from("primary"),
                        weight: 1.0,
                    },
                ] on Tap(choose_theme::callback())
                View (id: "btn_ocean", width: 120, height: 36, bg_color: ColorToken::Secondary) [
                    ThemeChoice(ThemeId::new("amber")),
                    RichTag {
                        fallback: Some(ThemeId::new("ocean")),
                        label: String::from("override"),
                        weight: 2.5,
                    },
                ] on Tap(choose_theme::callback())
                View (id: "swatch", width: 120, height: 36, bg_color: Color::rgb(10, 20, 30))
            }
        }
    }
});

const AMBER_PRIMARY: Color = Color::rgb(242, 184, 64);
const OCEAN_PRIMARY: Color = Color::rgb(64, 196, 220);

fn install_themes(app: &mut Headless) {
    app.register_theme(
        Theme::dark()
            .with_info(ThemeInfo::new("amber", "Amber", ""))
            .with(ColorToken::Primary, AMBER_PRIMARY),
    );
    app.register_theme(
        Theme::light()
            .with_info(ThemeInfo::new("ocean", "Ocean", ""))
            .with(ColorToken::Primary, OCEAN_PRIMARY),
    );
}

fn active_primary(app: &Headless) -> Color {
    app.world
        .resource::<Theme>()
        .expect("Theme")
        .resolve(ColorToken::Primary)
}

fn center_of(app: &Headless, id: &str) -> (Fixed, Fixed) {
    let entity = app.world.resource::<IdMap>().unwrap().get(id).unwrap();
    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO, "{rect:?}");
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

fn tap(app: &mut Headless, root: Entity, now_ms: u32, x: Fixed, y: Fixed) {
    use mirui::input::event::input::{InputEvent, PointerKind};
    let kind = PointerKind::Mouse;
    for (at, event) in [
        (
            now_ms,
            InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            },
        ),
        (
            now_ms + 50,
            InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            },
        ),
    ] {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(u64::from(at) * 1_000_000);
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &event, at, 120, 120);
        mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    }
    app.step();
}

#[test]
fn handle_and_multi_slot_component_fields_match_native_and_survive_reload() {
    let module: Module =
        compile_with(&Compiler::new(), module::SOURCE).unwrap_or_else(|e| panic!("{e}"));

    let mut native: Headless = App::headless(120, 120);
    native.with_default_systems();
    native.add_resource(MonoClock::manual(0));
    install_themes(&mut native);
    let native_root = native.spawn_root().id();
    native.compose(native_root, module::panel());
    native.step();

    let mut vm: Headless = App::headless(120, 120);
    vm.with_default_systems();
    vm.add_resource(MonoClock::manual(0));
    install_themes(&mut vm);
    let vm_root = vm.spawn_root().id();
    let mod_id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, mod_id, "panel", &[]).unwrap();
    vm.step();

    // Live handles exist for the 3 ThemeId values attached on mount.
    assert_eq!(
        vm.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        3
    );

    // Tap "btn_amber": switches via `ThemeChoice(ThemeId)`.
    let (ax, ay) = center_of(&native, "btn_amber");
    assert_eq!((ax, ay), center_of(&vm, "btn_amber"));
    tap(&mut native, native_root, 1000, ax, ay);
    tap(&mut vm, vm_root, 1000, ax, ay);
    assert_eq!(active_primary(&native), AMBER_PRIMARY);
    assert_eq!(active_primary(&vm), active_primary(&native));

    // Tap "btn_ocean": switches via `RichTag.fallback: Option<ThemeId>`.
    let (ox, oy) = center_of(&native, "btn_ocean");
    assert_eq!((ox, oy), center_of(&vm, "btn_ocean"));
    tap(&mut native, native_root, 2000, ox, oy);
    tap(&mut vm, vm_root, 2000, ox, oy);
    assert_eq!(active_primary(&native), OCEAN_PRIMARY);
    assert_eq!(active_primary(&vm), active_primary(&native));

    // Hot-reload preserves component handles and event behavior.
    VmRuntime::reload_module(&mut vm.world, mod_id, &module).unwrap();
    vm.step();
    assert_eq!(
        vm.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        3
    );
    let (ax, ay) = center_of(&vm, "btn_amber");
    tap(&mut vm, vm_root, 3000, ax, ay);
    assert_eq!(active_primary(&vm), AMBER_PRIMARY);
    let (ox, oy) = center_of(&vm, "btn_ocean");
    tap(&mut vm, vm_root, 4000, ox, oy);
    assert_eq!(active_primary(&vm), OCEAN_PRIMARY);

    // Despawning the mounted subtree + unloading frees all component handles cleanly.
    let child = vm.world.get::<Children>(vm_root).unwrap().0[0];
    despawn_subtree(&mut vm.world, child);
    assert!(VmRuntime::unload(&mut vm.world, mod_id));
    assert_eq!(
        vm.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        0
    );
}
