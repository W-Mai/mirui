#![cfg(any(feature = "snapshot", feature = "web-canvas"))]

use std::collections::BTreeSet;

use gallery::{DEMOS, setup_demo};
use mirui::app::App;
use mirui::core::reactive::Signal;
use mirui::surface::{FramebufferAccess, TuiSurfaceBuilder};
use mirui::ui::Theme;

#[derive(Clone, Copy)]
struct FrameSignature {
    hash: u64,
    colours: usize,
}

fn frame_signature<B: FramebufferAccess>(
    backend: &mut B,
    width: u16,
    height: u16,
) -> FrameSignature {
    let texture = backend.framebuffer();
    let pixel_view = texture.read_pixels().expect("read pixels");
    let pixels = pixel_view.bytes();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut colour_bins = [false; 4096];
    for y in 0..usize::from(height) {
        for x in 0..usize::from(width) {
            let index = y * pixel_view.stride() + x * 4;
            let pixel = &pixels[index..index + 4];
            for byte in pixel {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            let colour_index = (usize::from(pixel[0] >> 4) << 8)
                | (usize::from(pixel[1] >> 4) << 4)
                | usize::from(pixel[2] >> 4);
            colour_bins[colour_index] = true;
        }
    }
    FrameSignature {
        hash,
        colours: colour_bins.into_iter().filter(|present| *present).count(),
    }
}

macro_rules! render_demo {
    ($module:ident, $width:expr, $height:expr, $theme:expr) => {{
        let width = $width;
        let height = $height;
        let mut app = gallery::demo_app(
            stringify!($module),
            mirui::surface::framebuf::FramebufSurface::headless(width, height),
        );
        let root = setup_demo(stringify!($module), &mut app).expect("registered demo");
        app.set_root(root);
        app.set_theme($theme).unwrap();
        app.systems.run_all(&mut app.world).unwrap();
        app.render().unwrap();
        frame_signature(&mut app.backend, width, height)
    }};
}

macro_rules! render_persistence_counter {
    ($width:expr, $height:expr, $theme:expr) => {{
        let width = $width;
        let height = $height;
        let mut app = App::headless(width, height);
        let root = app.spawn_root().id();
        let count = Signal::new(0_i32);
        app.compose(
            root,
            mirui::gallery::demos::persistence_counter::build_widgets(count),
        );
        app.set_root(root);
        app.set_theme($theme).unwrap();
        app.systems.run_all(&mut app.world).unwrap();
        app.render().unwrap();
        frame_signature(&mut app.backend, width, height)
    }};
}

fn assert_theme_pair(
    module: &str,
    width: u16,
    height: u16,
    light: FrameSignature,
    dark: FrameSignature,
) {
    assert!(
        light.colours >= 3,
        "{module} light {width}x{height} collapsed to {} colours",
        light.colours,
    );
    assert!(
        dark.colours >= 3,
        "{module} dark {width}x{height} collapsed to {} colours",
        dark.colours,
    );
    assert_ne!(
        light.hash, dark.hash,
        "{module} produced identical light and dark frames at {width}x{height}",
    );
}

#[test]
fn registered_demos_render_in_both_themes_across_supported_viewports() {
    let mut covered = BTreeSet::new();

    macro_rules! responsive {
        ($module:ident) => {
            responsive!($module, [(320, 568), (480, 320), (1024, 640)]);
        };
        ($module:ident, $viewports:expr) => {{
            covered.insert(stringify!($module));
            for (width, height) in $viewports {
                let light = render_demo!($module, width, height, Theme::light());
                let dark = render_demo!($module, width, height, Theme::dark());
                assert_theme_pair(stringify!($module), width, height, light, dark);
            }
        }};
    }

    macro_rules! compact {
        ($module:ident) => {{
            covered.insert(stringify!($module));
            let light = render_demo!($module, 128, 128, Theme::light());
            let dark = render_demo!($module, 128, 128, Theme::dark());
            assert_theme_pair(stringify!($module), 128, 128, light, dark);
        }};
    }

    macro_rules! fixed_palette {
        ($module:ident) => {
            fixed_palette!($module, [(320, 568), (480, 320), (1024, 640)]);
        };
        ($module:ident, $viewports:expr) => {{
            covered.insert(stringify!($module));
            for (width, height) in $viewports {
                for theme in [Theme::light(), Theme::dark()] {
                    let frame = render_demo!($module, width, height, theme);
                    assert!(
                        frame.colours >= 3,
                        "{} {width}x{height} collapsed to {} colours",
                        stringify!($module),
                        frame.colours,
                    );
                }
            }
        }};
    }

    macro_rules! persistence_counter {
        () => {{
            covered.insert("persistence_counter");
            for (width, height) in [(320, 568), (480, 320), (1024, 640)] {
                let light = render_persistence_counter!(width, height, Theme::light());
                let dark = render_persistence_counter!(width, height, Theme::dark());
                assert_theme_pair("persistence_counter", width, height, light, dark);
            }
        }};
    }

    macro_rules! layout_only {
        ($module:ident) => {{
            covered.insert(stringify!($module));
            for (width, height) in [(320, 568), (480, 320), (1024, 640)] {
                for theme in [Theme::light(), Theme::dark()] {
                    let mut app = gallery::demo_app(stringify!($module), mirui::surface::framebuf::FramebufSurface::headless(width,height));
                    let root = setup_demo(stringify!($module), &mut app).expect("registered demo");
                    app.set_root(root);
                    app.set_theme(theme).unwrap();
                    app.systems.run_all(&mut app.world).unwrap();
                    mirui::ui::render_system::try_update_layout(
                        &mut app.world,
                        root,
                        &mirui::types::Viewport::new(width, height, mirui::types::Fixed::ONE),
                    ).unwrap();
                    let visible_rects = app
                        .world
                        .query::<mirui::ui::ComputedRect>()
                        .iter()
                        .filter(|(_, rect)| rect.0.w.is_positive() && rect.0.h.is_positive())
                        .count();
                    assert!(
                        visible_rects >= 2,
                        "{} produced only {visible_rects} visible layout rectangles at {width}x{height}",
                        stringify!($module),
                    );
                }
            }
        }};
    }

    macro_rules! tui_responsive {
        ($module:ident) => {{
            covered.insert(stringify!($module));
            for (cols, rows) in [(80, 24), (100, 30), (120, 36)] {
                let mut hashes = [0u64; 2];
                for (slot, theme) in [Theme::light(), Theme::dark()].into_iter().enumerate() {
                    let surface = mirui::surface::MemoryTuiSurface::builder(cols, rows)
                        .color(mirui::surface::TuiColor::TrueColor)
                        .graphics(mirui::surface::TuiGraphics::HalfBlock)
                        .build();
                    let mut app = gallery::demo_app(stringify!($module), surface);
                    app.add_resource(mirui::ecs::MonoClock::manual(100_000_000));
                    let root =
                        setup_demo(stringify!($module), &mut app).expect("registered TUI demo");
                    app.set_root(root);
                    let id = gallery::appearance_theme_id(app.theme().id().as_str(), slot == 1)
                        .unwrap_or(if slot == 1 { "dark" } else { "light" });
                    let _ = theme;
                    app.set_theme(id).unwrap();
                    app.prepare_text_layout().unwrap();
                    app.try_step().unwrap();
                    let ansi = app.backend.ansi_output();
                    assert!(
                        !ansi.is_empty(),
                        "{} produced empty ANSI at {cols}x{rows}",
                        stringify!($module),
                    );
                    let grid = app.backend.grid();
                    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
                    let mut colour_bins = [false; 4096];
                    for r in 0..rows {
                        for c in 0..cols {
                            if let Some(cell) = grid.get(c, r) {
                                for byte in cell.symbol().as_bytes() {
                                    hash ^= u64::from(*byte);
                                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                                }
                                for col_px in [cell.fg(), cell.bg()] {
                                    for byte in [col_px.r, col_px.g, col_px.b] {
                                        hash ^= u64::from(byte);
                                        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                                    }
                                    let idx = (usize::from(col_px.r >> 4) << 8)
                                        | (usize::from(col_px.g >> 4) << 4)
                                        | usize::from(col_px.b >> 4);
                                    colour_bins[idx] = true;
                                }
                            }
                        }
                    }
                    let colours = colour_bins.into_iter().filter(|p| *p).count();
                    assert!(
                        colours >= 3,
                        "{} TUI collapsed to {colours} colours at {cols}x{rows}",
                        stringify!($module),
                    );
                    hashes[slot] = hash;
                }
                assert_ne!(
                    hashes[0],
                    hashes[1],
                    "{} TUI produced identical light and dark frames at {cols}x{rows}",
                    stringify!($module),
                );
            }
        }};
    }

    responsive!(orbit_console);
    responsive!(iris);
    responsive!(layout_lab);
    responsive!(typography_lab);
    responsive!(curve_text);
    compact!(curve_text_compact);
    responsive!(interaction_lab);
    responsive!(editor_lab, [(440, 760)]);
    responsive!(
        code_editor,
        [(320, 568), (480, 320), (640, 400), (1024, 640)]
    );
    compact!(code_editor_compact);
    fixed_palette!(page_studio, [(960, 680)]);
    fixed_palette!(nearby, [(360, 480), (640, 480)]);
    responsive!(chord_prompter, [(320, 240), (480, 320), (1024, 640)]);
    responsive!(glass_light_toggle);
    responsive!(flux_run, [(320, 320), (800, 600), (1024, 640)]);
    compact!(flux_run_compact);
    fixed_palette!(pixel_flight, [(320, 320), (800, 600), (1024, 640)]);
    fixed_palette!(pixel_flight_compact, [(128, 128)]);
    fixed_palette!(continuum, [(320, 320), (480, 320), (960, 560)]);
    fixed_palette!(continuum_compact, [(128, 128)]);
    compact!(kinetic_console);
    fixed_palette!(signal_scope);
    fixed_palette!(
        shell_town,
        [
            (240, 240),
            (256, 256),
            (320, 320),
            (320, 240),
            (240, 320),
            (480, 320),
            (320, 480),
            (800, 480),
            (390, 844)
        ]
    );
    fixed_palette!(
        marble_workshop,
        [
            (240, 240),
            (256, 256),
            (320, 320),
            (320, 240),
            (240, 320),
            (480, 320),
            (320, 480),
            (800, 480),
            (390, 844)
        ]
    );
    fixed_palette!(
        marble_play,
        [
            (240, 240),
            (320, 240),
            (240, 320),
            (480, 320),
            (320, 480),
            (480, 480)
        ]
    );
    fixed_palette!(lumen_lab);
    fixed_palette!(pixel_loom);
    fixed_palette!(moss_study);
    fixed_palette!(pocket_post);
    fixed_palette!(logic_circuit);
    fixed_palette!(module_factory);
    fixed_palette!(orbital_mission);
    fixed_palette!(tidal_atlas);
    fixed_palette!(echo_walker);
    fixed_palette!(twin_beacons);
    fixed_palette!(folding_ark);
    fixed_palette!(atlas_restoration);
    responsive!(niche);
    responsive!(i18n);
    responsive!(animation);
    responsive!(three_body);
    responsive!(life);
    compact!(life_compact);
    responsive!(particles);
    responsive!(butterfly);
    responsive!(shapes);
    responsive!(subpixel);
    responsive!(spatial_anim);
    responsive!(transform);
    responsive!(image_flip);
    responsive!(flip_card);
    responsive!(book_flip);
    responsive!(effect_panels);
    compact!(effect_glass);
    responsive!(offscreen);
    responsive!(offscreen_modal);
    responsive!(custom_view);
    layout_only!(vector_mandala);
    responsive!(icon);
    responsive!(composite);
    responsive!(gradient);
    responsive!(stroke_styles);
    layout_only!(clip_path);
    responsive!(fill_rules);
    layout_only!(blur_filter);
    layout_only!(render_showcase);
    responsive!(pinch_rotate);
    responsive!(state_counter);
    responsive!(state_computed);
    responsive!(state_effect);
    responsive!(state_form);
    responsive!(state_todo);
    responsive!(state_show);
    responsive!(state_list);
    responsive!(state_keyed);
    persistence_counter!();
    responsive!(persistence_settings, [(240, 240), (320, 320)]);
    responsive!(scroll);
    responsive!(nested_scroll);
    responsive!(lazy_list);
    responsive!(cover_flow);
    responsive!(canvas);
    responsive!(slider_value_changed);
    responsive!(tabbar);
    responsive!(text_input);
    responsive!(theme_swap);
    responsive!(widgets);
    compact!(widgets_compact);
    responsive!(workbench, [(320, 568), (480, 320), (680, 440), (1024, 640)]);
    responsive!(
        material_studio,
        [(320, 568), (480, 320), (760, 480), (1024, 640)]
    );
    tui_responsive!(tui_workbench);
    tui_responsive!(tui_ops);
    tui_responsive!(tui_agent);
    tui_responsive!(tui_editor);
    responsive!(builder_form);

    assert_eq!(covered, DEMOS.iter().map(|demo| demo.slug).collect());
}
