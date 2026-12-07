//! Native-vs-VM parity for closed `hir/compose.rs` corners:
//! - described commands (`commands.set_theme`, builder `commands!().selection().select_all`)
//!   in named `#[event]` handlers, plain inline closures, and inline role closures
//!   (`|ev: event!(Tap), me: entity!(), theme: res!(Theme), cmds: commands!()|`)
//! - described host `model!` parameters on `#[compose]` (`NavigationPath<u32>`)
//! - `ui!(compose Name)` niche instances with events, enchants, transitions,
//!   presence, and non-scalar parameter types (`Dimension`, custom `Default` struct)
//! - `glass_theme.rs` compiles 100% typed (`0` role-lowered blueprints)

mod support;

use mircc::Compiler;
use mirui::anim::{EntityPresence, EntityTransitions};
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::types::Fixed;
use mirui::ui::theme::{Theme, ThemeCatalog};
use mirui::ui::widgets::Text;
use mirui::ui::{ComputedRect, IdMap, Style};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::anim::{Presence, ease};
    use mirui::app::Setup;
    use mirui::ui::widgets::{Button, NavigationPath, Text};

    #[component]
    #[derive(Clone, Copy, Default)]
    pub struct Mark;

    #[derive(Clone, Copy, Default)]
    pub struct Tint {
        pub r: u8,
        pub g: u8,
        pub b: u8,
    }

    #[model(export)]
    pub struct CornerState {
        #[observe]
        pub dark: bool,
        #[observe]
        pub role_taps: i32,
        #[observe]
        pub niche_taps: i32,
        #[observe]
        pub saw_entity: bool,
        #[observe]
        pub saw_target_match: bool,
        pub path: model!(owned NavigationPath<u32>),
    }

    #[model]
    impl CornerState {
        pub fn new() -> Self {
            let mut path = NavigationPath::with_capacity(4);
            let _ = path.push(10);
            Self {
                dark: true,
                role_taps: 0,
                niche_taps: 0,
                saw_entity: false,
                saw_target_match: false,
                path: path.into(),
            }
        }

        pub fn set_dark(&mut self, dark: bool) {
            self.dark = dark;
        }

        pub fn record_role(&mut self, target_match: bool) {
            self.role_taps += 1;
            self.saw_entity = true;
            self.saw_target_match = target_match;
        }

        pub fn hit_niche(&mut self) {
            self.niche_taps += 1;
        }
    }

    #[event]
    fn toggle_theme(state: model!(CornerState), theme: res!(Theme), commands: commands!()) {
        if theme.id().as_str() == "dark" {
            commands.set_theme("light");
            state.set_dark(false);
        } else {
            commands.set_theme("dark");
            state.set_dark(true);
        }
    }

    #[compose]
    fn nav_badge(path: model!(NavigationPath<u32>)) -> Entity {
        ui! {
            Button (
                id: "nav_btn",
                width: 120,
                height: 24,
                ${ format!("depth={}", path.len()) }
            ) on Tap {
                let _ = path.push(99);
            }
        }
    }

    ui!(compose TintedCard(tint: Tint, w: Dimension) {
        Column (width: w, height: 28, bg_color: Color::rgb(tint.r, tint.g, tint.b)) {
            @@body
        }
    });

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_widget(ui!(compose TintedCard));
    }

    #[compose(export)]
    pub fn panel(state: model!(CornerState)) -> Entity {
        ui! {
            Column (width: Dimension::FULL, grow: 1, gap: 6, padding: 8) {
                Button (
                    id: "named_theme_btn",
                    width: 120,
                    height: 24,
                    ${ if state.dark() { "Dark" } else { "Light" } }
                ) on Tap(toggle_theme::callback(state))

                Button (
                    id: "role_theme_btn",
                    width: 120,
                    height: 24,
                    "RoleToggle"
                ) on Tap(|ev: event!(Tap), me: entity!(), theme: res!(Theme), cmds: commands!()| {
                    if theme.id().as_str() == "dark" {
                        cmds.set_theme("light");
                        state.set_dark(false);
                    } else {
                        cmds.set_theme("dark");
                        state.set_dark(true);
                    }
                    cmds.selection().select_all(me);
                    state.record_role(ev.target == me);
                })

                Button (
                    id: "inline_builder_btn",
                    width: 120,
                    height: 24,
                    "InlineCmd"
                ) on Tap {
                    commands!().set_theme("dark");
                    state.set_dark(true);
                }

                nav_badge (state.path())

                TintedCard (
                    id: "tinted_card",
                    width: 120,
                    height: 28,
                    tint: Tint { r: 12, g: 34, b: 56 },
                    w: Dimension::px(120),
                    enter: Presence::new(SNAPPY).fade(),
                    animate: (opacity = Transition::tween(80, &ease::OUT))
                ) [Mark] {
                    @body {
                        Text (
                            id: "niche_label",
                            ${ format!("niche={}", state.niche_taps()) }
                        )
                    }
                } on Tap {
                    state.hit_niche();
                }
            }
        }
    }
});

fn entity(world: &World, id: &str) -> Entity {
    world
        .resource::<IdMap>()
        .and_then(|map| map.get(id))
        .unwrap_or_else(|| panic!("missing id `{id}`"))
}

fn tap(app: &mut Headless, id: &str) {
    let target = entity(&app.world, id);
    let rect = app
        .world
        .get::<ComputedRect>(target)
        .expect("computed rect")
        .0;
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
    app.step();
}

fn install_themes(app: &mut Headless) {
    let mut catalog = ThemeCatalog::new();
    catalog.insert(Theme::dark());
    catalog.insert(Theme::light());
    app.world.insert_resource(catalog);
    app.world.insert_resource(Theme::dark());
}

fn theme_id(world: &World) -> String {
    world
        .resource::<Theme>()
        .expect("theme resource")
        .id()
        .as_str()
        .to_string()
}

fn text_of(world: &World, id: &str) -> String {
    let e = world.find_by_id(id).unwrap();
    world
        .get::<Text>(e)
        .expect("Text")
        .resolve(world.resource())
        .to_string()
}

#[test]
fn compose_corners_match_native() {
    let compiled = Compiler::new()
        .with_new_pipeline()
        .compile_str(module::SOURCE)
        .expect("compile typed corners");
    assert_eq!(
        compiled.summary.blueprint_count, 0,
        "all composes must compile with 0 blueprints"
    );
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "panel should be lowered by the typed pipeline"
    );

    let mut native: Headless = App::headless(240, 260);
    native.with_default_widgets().with_default_systems();
    install_themes(&mut native);
    native.install(module::setup);
    let native_root = native.spawn_root().id();
    let state = native.add_model(module::CornerState::new()).finish();
    native.compose(native_root, module::panel(state.clone()));

    let mut vm: Headless = App::headless(240, 260);
    vm.with_default_widgets().with_default_systems();
    install_themes(&mut vm);
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    vm.install_module(id).unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[]).unwrap();
    let slot = vm.module_model_slot(id, "CornerState").unwrap();

    native.step();
    vm.step();
    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root)
    );
    assert_eq!(theme_id(&native.world), "dark");
    assert_eq!(theme_id(&vm.world), "dark");

    // Niche presence, transitions, and Mark component match native.
    let n_card = native.world.find_by_id("tinted_card").unwrap();
    let v_card = vm.world.find_by_id("tinted_card").unwrap();
    assert!(native.world.has::<module::Mark>(n_card));
    assert_eq!(
        native.world.has::<EntityPresence>(n_card),
        vm.world.has::<EntityPresence>(v_card)
    );
    assert!(vm.world.has::<EntityPresence>(v_card));
    assert_eq!(
        native.world.has::<EntityTransitions>(n_card),
        vm.world.has::<EntityTransitions>(v_card)
    );
    assert!(vm.world.has::<EntityTransitions>(v_card));
    assert_eq!(
        native.world.get::<Style>(n_card).unwrap().layout.width,
        vm.world.get::<Style>(v_card).unwrap().layout.width
    );

    // 1. Named #[event] calling commands.set_theme("light")
    tap(&mut native, "named_theme_btn");
    tap(&mut vm, "named_theme_btn");
    assert_eq!(theme_id(&native.world), "light");
    assert_eq!(theme_id(&vm.world), "light");
    assert_eq!(
        text_of(&native.world, "named_theme_btn"),
        text_of(&vm.world, "named_theme_btn")
    );
    assert_eq!(text_of(&vm.world, "named_theme_btn"), "Light");

    // 2. Inline role closure reading res!(Theme), entity!(), event!(Tap), commands!()
    tap(&mut native, "role_theme_btn");
    tap(&mut vm, "role_theme_btn");
    assert_eq!(theme_id(&native.world), "dark");
    assert_eq!(theme_id(&vm.world), "dark");
    assert_eq!(vm.read_model_field(slot, "role_taps").unwrap(), Val::i32(1));
    assert_eq!(
        vm.read_model_field(slot, "saw_entity").unwrap(),
        Val::bool(true)
    );
    assert_eq!(
        vm.read_model_field(slot, "saw_target_match").unwrap(),
        Val::bool(true)
    );

    // 3. Plain inline closure calling commands!().set_theme("dark") after switching light
    tap(&mut native, "named_theme_btn");
    tap(&mut vm, "named_theme_btn");
    assert_eq!(theme_id(&native.world), "light");
    assert_eq!(theme_id(&vm.world), "light");
    tap(&mut native, "inline_builder_btn");
    tap(&mut vm, "inline_builder_btn");
    assert_eq!(theme_id(&native.world), "dark");
    assert_eq!(theme_id(&vm.world), "dark");

    // 4. Helper #[compose] taking described host model NavigationPath<u32>
    assert_eq!(text_of(&native.world, "nav_btn"), "depth=1");
    assert_eq!(text_of(&vm.world, "nav_btn"), "depth=1");
    tap(&mut native, "nav_btn");
    tap(&mut vm, "nav_btn");
    assert_eq!(text_of(&native.world, "nav_btn"), "depth=2");
    assert_eq!(text_of(&vm.world, "nav_btn"), "depth=2");

    // 5. Niche instance on Tap
    assert_eq!(text_of(&native.world, "niche_label"), "niche=0");
    assert_eq!(text_of(&vm.world, "niche_label"), "niche=0");
    tap(&mut native, "tinted_card");
    tap(&mut vm, "tinted_card");
    assert_eq!(text_of(&native.world, "niche_label"), "niche=1");
    assert_eq!(text_of(&vm.world, "niche_label"), "niche=1");
}

#[test]
fn glass_theme_preset_compiles_with_zero_blueprints() {
    let source = include_str!("../../docs/examples/mirvm-playground/src/presets/glass_theme.rs");
    let compiled = Compiler::new()
        .with_new_pipeline()
        .compile_str(source)
        .expect("compile glass_theme.rs with new pipeline");
    assert_eq!(
        compiled.summary.blueprint_count, 0,
        "glass_theme.rs must compile with 0 blueprints"
    );
    let module = compile_with(&Compiler::new().with_new_pipeline(), source).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "glass_theme::panel must be lowered by the typed pipeline"
    );
}
