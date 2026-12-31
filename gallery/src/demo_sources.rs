macro_rules! split_demo_sources {
    (@root $demo:literal) => { concat!("src/gallery/demos/", $demo) };
    (@root $demo:literal, $root:literal) => { $root };
    (@entry $demo:literal) => { concat!("src/gallery/demos/", $demo, ".rs") };
    (@entry $demo:literal, $root:literal) => { concat!($root, "/lib.rs") };
    (@source $entry:expr, $root:expr, [$($part:literal),+ $(,)?]) => {
        concat!("// ", $entry, "\n", include_str!(concat!("../../", $entry)), $(
            "\n\n// ", $root, "/", $part, "\n", include_str!(concat!("../../", $root, "/", $part)),
        )+)
    };
    (@parts [$($part:literal),+ $(,)?]) => { &[$($part),+] };
    (
        $(
            $name:ident => {
                demo: $demo:literal,
                $(root: $root:literal,)?
                marker: $marker:literal,
                parts: $parts:tt
            }
        ),+ $(,)?
    ) => {
        $(
            pub(crate) const $name: &str = split_demo_sources!(@source
                split_demo_sources!(@entry $demo $(, $root)?),
                split_demo_sources!(@root $demo $(, $root)?), $parts
            );
        )+

        #[cfg(test)]
        pub(crate) const CASES: &[(&str, &[&str], &str, &str)] = &[
            $(($demo, split_demo_sources!(@parts $parts), $marker, $name),)+
        ];
        #[cfg(test)]
        const ROOTS: &[&str] = &[$(split_demo_sources!(@root $demo $(, $root)?)),+];
    };
}

split_demo_sources! {
    FLUX_RUN => {
        demo: "flux_run",
        root: "gallery/flux-run/src",
        marker: "fn setup_compact_app",
        parts: [
            "app.rs",
            "app/input.rs",
            "world.rs",
            "world/layout.rs",
            "world/generate.rs",
            "gameplay.rs",
            "gameplay/entities.rs",
            "gameplay/fx.rs",
            "gameplay/autopilot.rs",
            "presentation.rs",
            "presentation/palette.rs",
            "presentation/models.rs",
            "presentation/models/crafts.rs",
            "presentation/models/structures.rs",
            "presentation/camera.rs",
            "presentation/terrain.rs",
            "presentation/vfx.rs",
            "presentation/scene.rs",
            "presentation/sound.rs",
            "presentation/view.rs",
            "presentation/view/controls.rs",
            "presentation/view/desktop.rs",
            "presentation/view/compact.rs",
        ]
    },
    CONTINUUM => {
        demo: "continuum",
        root: "gallery/continuum/src",
        marker: "fn setup_compact_app",
        parts: [
            "app.rs",
            "app/input.rs",
            "math.rs",
            "world.rs",
            "world/terrain.rs",
            "world/road.rs",
            "world/corridor.rs",
            "world/props.rs",
            "sim.rs",
            "presentation.rs",
            "presentation/models.rs",
            "presentation/models/car.rs",
            "presentation/models/landmarks.rs",
            "presentation/camera.rs",
            "presentation/styles.rs",
            "presentation/scene.rs",
            "presentation/hud.rs",
            "presentation/audio.rs",
            "presentation/view.rs",
            "presentation/view/desktop.rs",
            "presentation/view/compact.rs",
        ]
    },
    PIXEL_FLIGHT => {
        demo: "pixel_flight",
        root: "gallery/pixel-flight/src",
        marker: "let content = flight_content",
        parts: [
            "app.rs",
            "app/input.rs",
            "app/dials.rs",
            "app/pad.rs",
            "app/ticket.rs",
            "app/view.rs",
            "gameplay.rs",
            "gameplay/flight.rs",
            "gameplay/simulation.rs",
            "world.rs",
            "world/coordinates.rs",
            "world/generate.rs",
            "world/ground.rs",
            "presentation.rs",
            "presentation/aircraft.rs",
            "presentation/camera.rs",
            "presentation/frame.rs",
            "presentation/landscape.rs",
            "presentation/layers.rs",
            "presentation/palette.rs",
            "presentation/palette/aircraft.rs",
            "presentation/palette/environment.rs",
            "presentation/palette/terrain.rs",
            "presentation/stage.rs",
            "presentation/hud/artwork.rs",
            "presentation/hud/cockpit.rs",
            "presentation/hud/instruments.rs",
            "presentation/hud/layer.rs",
            "presentation/hud/overlay.rs",
            "presentation/effects/exhaust.rs",
            "presentation/effects/flame.rs",
            "presentation/effects/pixel_flame.rs",
            "presentation/effects/wake.rs",
            "jet.rs",
            "math.rs",
        ]
    },
    CHORD_PROMPTER => {
        demo: "chord_prompter",
        marker: "fn rhythm_strip",
        parts: [
            "score.rs",
            "transport.rs",
            "state.rs",
            "strips.rs",
            "composition.rs",
            "header.rs",
            "label.rs",
            "palette.rs",
            "runtime.rs",
            "font.rs",
            "link.rs",
            "motion.rs",
            "sheet.rs",
            "fretboard.rs",
        ]
    },
    GLASS_LIGHT_TOGGLE => {
        demo: "glass_light_toggle",
        marker: "fn glass_render",
        parts: [
            "icons.rs",
            "geometry.rs",
            "state.rs",
            "input.rs",
            "render.rs",
            "textures.rs",
        ]
    },
    NEARBY => {
        demo: "nearby",
        marker: "fn create_page",
        parts: [
            "data.rs",
            "model.rs",
            "launcher.rs",
            "consoles.rs",
            "launcher_view.rs",
            "library.rs",
            "catalog.rs",
            "list_layout.rs",
            "shelf.rs",
            "snapshot.rs",
            "simulation.rs",
            "simulation/host.rs",
            "deck.rs",
            "actions.rs",
            "palette.rs",
            "pixel.rs",
            "motion.rs",
            "feedback.rs",
            "sound.rs",
            "sound/bank.rs",
            "actor.rs",
            "widgets.rs",
            "keyboard.rs",
            "text_input.rs",
            "details.rs",
            "detail_view.rs",
            "wifi.rs",
            "wifi_view.rs",
            "configuration.rs",
            "configuration/schema.rs",
            "configuration/service.rs",
            "configuration_view.rs",
            "saves.rs",
            "saves/schema.rs",
            "saves/service.rs",
            "saves_view.rs",
            "copy.rs",
            "style.rs",
            "chrome.rs",
            "choices.rs",
            "lists.rs",
            "sessions.rs",
            "pages.rs",
            "input.rs",
            "composition.rs",
        ]
    },
    PAGE_STUDIO => {
        demo: "page_studio",
        marker: "fn create_page",
        parts: [
            "model.rs",
            "style.rs",
            "pages.rs",
            "following.rs",
            "composition.rs",
        ]
    },
    EDITOR_LAB => {
        demo: "editor_lab",
        marker: "fn search_attach",
        parts: [
            "model.rs",
            "editors.rs",
            "keyboard.rs",
            "composition.rs",
        ]
    },
    CODE_EDITOR => {
        demo: "code_editor",
        marker: "fn drive_showcase",
        parts: [
            "corpus.rs",
            "piece_table.rs",
            "font.rs",
            "state.rs",
            "script.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    IRIS => {
        demo: "iris",
        marker: "fn blade_swing",
        parts: [
            "style.rs",
            "state.rs",
            "lens.rs",
            "meters.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    ORBIT_CONSOLE => {
        demo: "orbit_console",
        marker: "fn disc",
        parts: [
            "style.rs",
            "state.rs",
            "visuals.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    LAYOUT_LAB => {
        demo: "layout_lab",
        marker: "fn compose_flex_card",
        parts: [
            "style.rs",
            "chips.rs",
            "cards.rs",
            "shell.rs",
        ]
    },
    TYPOGRAPHY_LAB => {
        demo: "typography_lab",
        marker: "fn caret_overlay_render",
        parts: [
            "style.rs",
            "state.rs",
            "caret.rs",
            "contour.rs",
            "runtime.rs",
            "composition.rs",
        ]
    },
    KINETIC_TYPE => {
        demo: "curve_text",
        marker: "fn curve_paths_render",
        parts: [
            "style.rs",
            "state.rs",
            "geometry.rs",
            "stage.rs",
            "runtime.rs",
            "composition.rs",
        ]
    },
    CURVE_TEXT_COMPACT => {
        demo: "curve_text_compact",
        marker: "fn compact_curve_animation_system",
        parts: [
            "style.rs",
            "state.rs",
            "geometry.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    INTERACTION_LAB => {
        demo: "interaction_lab",
        marker: "fn compose_gesture_card",
        parts: [
            "style.rs",
            "state.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    KINETIC_CONSOLE => {
        demo: "kinetic_console",
        marker: "fn orbit_render",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    SIGNAL_SCOPE => {
        demo: "signal_scope",
        marker: "fn scope_render",
        parts: [
            "signal.rs",
            "state.rs",
            "render.rs",
            "controls.rs",
            "runtime.rs",
        ]
    },
    THREE_BODY => {
        demo: "three_body",
        marker: "fn field_render",
        parts: [
            "state.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    LIFE => {
        demo: "life",
        marker: "fn life_render",
        parts: [
            "state.rs",
            "render.rs",
            "runtime.rs",
            "composition.rs",
        ]
    },
    EFFECT_PANELS => {
        demo: "effect_panels",
        marker: "fn animate_color_flash",
        parts: [
            "animation.rs",
            "style.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    OFFSCREEN_MODAL => {
        demo: "offscreen_modal",
        marker: "fn modal_slide_system",
        parts: [
            "state.rs",
            "style.rs",
            "animation.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    VECTOR_MANDALA => {
        demo: "vector_mandala",
        marker: "fn vector_mandala_render",
        parts: [
            "state.rs",
            "scene.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    RENDER_SHOWCASE => {
        demo: "render_showcase",
        marker: "fn showcase_render",
        parts: [
            "scene.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    OFFSCREEN => {
        demo: "offscreen",
        marker: "fn mode_toggle_system",
        parts: [
            "state.rs",
            "systems.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    SPATIAL_ANIM => {
        demo: "spatial_anim",
        marker: "pub fn spring_system",
        parts: [
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    ANIMATION => {
        demo: "animation",
        marker: "pub fn apply_x",
        parts: [
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    EFFECT_GLASS => {
        demo: "effect_glass",
        marker: "fn apply_gauss_radius",
        parts: [
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    SUBPIXEL => {
        demo: "subpixel",
        marker: "fn bar_move_system",
        parts: [
            "state.rs",
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    IMAGE_FLIP => {
        demo: "image_flip",
        marker: "fn spin_system",
        parts: [
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    TRANSFORM => {
        demo: "transform",
        marker: "fn spin_system",
        parts: [
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    BOOK_FLIP => {
        demo: "book_flip",
        marker: "fn flip_system",
        parts: [
            "state.rs",
            "animation.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    FLIP_CARD => {
        demo: "flip_card",
        marker: "fn flip_system",
        parts: [
            "state.rs",
            "animation.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    ICON => {
        demo: "icon",
        marker: "pub(super) fn icons",
        parts: [
            "catalog.rs",
            "motion.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    GRADIENT => {
        demo: "gradient",
        marker: "fn gradient_render",
        parts: [
            "scene.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    CLIP_PATH => {
        demo: "clip_path",
        marker: "fn clip_path_render",
        parts: [
            "scene.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    FILL_RULES => {
        demo: "fill_rules",
        marker: "fn fill_rules_render",
        parts: [
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    BLUR_FILTER => {
        demo: "blur_filter",
        marker: "fn blur_filter_render",
        parts: [
            "scene.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    CUSTOM_VIEW => {
        demo: "custom_view",
        marker: "fn diamond_render",
        parts: [
            "view.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    SHAPES => {
        demo: "shapes",
        marker: "fn shapes_render",
        parts: [
            "view.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    PARTICLES => {
        demo: "particles",
        marker: "fn field_render",
        parts: [
            "state.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    BUTTERFLY => {
        demo: "butterfly",
        marker: "fn butterfly_render",
        parts: [
            "state.rs",
            "motion.rs",
            "wings.rs",
            "render.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    PINCH_ROTATE => {
        demo: "pinch_rotate",
        marker: "fn pinch_target",
        parts: [
            "state.rs",
            "gesture.rs",
            "simulation.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    THEME_SWAP => {
        demo: "theme_swap",
        marker: "fn dark_with_accent",
        parts: [
            "state.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    COVER_FLOW => {
        demo: "cover_flow",
        marker: "fn layout_system",
        parts: [
            "state.rs",
            "layout.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    STATE_SHOW => {
        demo: "state_show",
        marker: "fn setup_app",
        parts: [
            "composition.rs",
        ]
    },
    STATE_LIST => {
        demo: "state_list",
        marker: "fn build_widgets",
        parts: [
            "state.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    STATE_COUNTER => {
        demo: "state_counter",
        marker: "pub fn increment",
        parts: [
            "model.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    STATE_TODO => {
        demo: "state_todo",
        marker: "fn todo_row",
        parts: [
            "model.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    NICHE => {
        demo: "niche",
        marker: "ui!(compose Card {",
        parts: [
            "card.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    I18N => {
        demo: "i18n",
        marker: "fn build_widgets",
        parts: [
            "catalog.rs",
            "composition.rs",
        ]
    },
    PERSISTENCE_COUNTER => {
        demo: "persistence_counter",
        marker: "fn pick_storage",
        parts: [
            "storage.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    PERSISTENCE_SETTINGS => {
        demo: "persistence_settings",
        marker: "fn build_widgets",
        parts: [
            "model.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    LAZY_LIST => {
        demo: "lazy_list",
        marker: "create_numbered_row",
        parts: [
            "composition.rs",
        ]
    },
    WIDGETS => {
        demo: "widgets",
        marker: "create_numbered_row",
        parts: [
            "state.rs",
            "binding.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    WIDGETS_COMPACT => {
        demo: "widgets_compact",
        marker: "fn create_row",
        parts: [
            "style.rs",
            "binding.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    WORKBENCH => {
        demo: "workbench",
        marker: "fn workbench_view",
        parts: [
            "data.rs",
            "state.rs",
            "state/session.rs",
            "events.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
    SHELL_TOWN => {
        demo: "shell_town",
        marker: "fn paint_tide_pool",
        parts: [
            "captions.rs",
            "fittings.rs",
            "tactics.rs",
            "layout.rs",
            "input.rs",
            "pages.rs",
            "controls.rs",
            "words.rs",
            "art.rs",
            "scene.rs",
            "shoreline.rs",
            "quay.rs",
            "tray.rs",
            "lantern.rs",
            "angling.rs",
            "postcard.rs",
            "layers.rs",
            "surf.rs",
            "crab.rs",
            "motion.rs",
            "battle.rs",
            "finish.rs",
            "persistence.rs",
        ]
    },
    MARBLE_WORKSHOP => {
        demo: "marble_workshop",
        marker: "fn paint_workshop",
        parts: [
            "art.rs",
            "motion.rs",
            "scene.rs",
            "parts.rs",
            "buttons.rs",
            "layout.rs",
            "pages.rs",
            "words.rs",
            "input.rs",
            "persistence.rs",
        ]
    },
    MARBLE_PLAY => {
        demo: "marble_play",
        marker: "fn paint_play_board",
        parts: [
            "style.rs",
            "audio.rs",
            "layout.rs",
            "art.rs",
            "painter.rs",
            "motion.rs",
            "board.rs",
            "scenes.rs",
            "settings.rs",
            "inspector.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    LUMEN_LAB => {
        demo: "lumen_lab",
        marker: "fn board_render",
        parts: [
            "style.rs",
            "runtime.rs",
            "board.rs",
            "stars.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    PIXEL_LOOM => {
        demo: "pixel_loom",
        marker: "fn paint_pixel_surface",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "motion.rs",
            "input.rs",
            "clipboard.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    MOSS_STUDY => {
        demo: "moss_study",
        marker: "fn surface_render",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "motion.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    POCKET_POST => {
        demo: "pocket_post",
        marker: "fn paint_post_surface",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    ORBITAL_MISSION => {
        demo: "orbital_mission",
        marker: "fn paint_map",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "keys.rs",
            "motion.rs",
            "scope.rs",
            "input.rs",
            "shell.rs",
        ]
    },
    LOGIC_CIRCUIT => {
        demo: "logic_circuit",
        marker: "fn paint_circuit_surface",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "keys.rs",
            "leads.rs",
            "motion.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    MODULE_FACTORY => {
        demo: "module_factory",
        marker: "fn paint_factory_surface",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "conveyor.rs",
            "workshop.rs",
            "input.rs",
            "text.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    TIDAL_ATLAS => {
        demo: "tidal_atlas",
        marker: "fn paint_surface",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    ECHO_WALKER => {
        demo: "echo_walker",
        marker: "fn paint_surface",
        parts: [
            "style.rs",
            "state.rs",
            "render.rs",
            "actor.rs",
            "motion.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    TWIN_BEACONS => {
        demo: "twin_beacons",
        marker: "fn paint_board",
        parts: [
            "style.rs",
            "geometry.rs",
            "state.rs",
            "render.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    FOLDING_ARK => {
        demo: "folding_ark",
        marker: "fn paint_map",
        parts: [
            "style.rs",
            "geometry.rs",
            "state.rs",
            "render.rs",
            "motion.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    ATLAS_RESTORATION => {
        demo: "atlas_restoration",
        marker: "fn paint_board",
        parts: [
            "style.rs",
            "geometry.rs",
            "state.rs",
            "render.rs",
            "motion.rs",
            "input.rs",
            "persistence.rs",
            "shell.rs",
        ]
    },
    TUI_WORKBENCH => {
        demo: "tui_workbench",
        marker: "fn workbench_main",
        parts: [
            "analyzer.rs",
            "charts.rs",
            "completion.rs",
            "data.rs",
            "events.rs",
            "state.rs",
            "views.rs",
            "views/editor.rs",
            "views/overlay.rs",
            "views/tasks.rs",
            "views/telemetry.rs",
        ]
    },
    TUI_AGENT => {
        demo: "tui_agent",
        marker: "fn agent_view",
        parts: [
            "data.rs",
            "state.rs",
            "events.rs",
            "composition.rs",
        ]
    },
    TUI_EDITOR => {
        demo: "tui_editor",
        marker: "fn studio_view",
        parts: [
            "data.rs",
            "state.rs",
            "events.rs",
            "composition.rs",
        ]
    },
    MATERIAL_STUDIO => {
        demo: "material_studio",
        marker: "fn studio_view",
        parts: [
            "state.rs",
            "preview.rs",
            "composition.rs",
            "runtime.rs",
        ]
    },
}

#[cfg(test)]
#[path = "../tests/unit/demo_sources.rs"]
mod tests;
