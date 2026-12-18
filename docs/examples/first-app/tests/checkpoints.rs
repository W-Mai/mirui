use mirui::core::storage::{FileStorage, Storage};
use mirui::input::event::sim::{SimCommand, SimulatedInput, sim_input_system};
use mirui::prelude::{App, Fixed};
use mirui::surface::framebuf::FramebufSurface;
use mirui::surface::{InputEvent, PointerKind};
use mirui::ui::ComputedRect;
use mirui::ui::widgets::Button;
use mirui_first_app::{Chapter, Recipe, install, install_named_recipe};

#[test]
fn every_recipe_mounts_and_draws() {
    for (name, h) in [
        ("reactive", 240),
        ("layout", 240),
        ("spring", 240),
        ("vector", 240),
        ("curve", 230),
        ("scroll", 240),
        ("mini-window", 210),
        ("mini-state", 200),
        ("mini-list", 230),
        ("mini-style", 200),
        ("mini-motion", 220),
        ("mini-storage", 200),
        ("typo-ellipsis", 190),
        ("typo-static", 180),
        ("typo-multiline", 190),
        ("typo-range", 200),
        ("typo-signal", 200),
        ("typo-elastic", 200),
        ("typo-bend", 190),
        ("typo-carets", 200),
        ("editor-shared", 210),
        ("nav-stack", 220),
        ("nav-pageview", 210),
        ("compose-niche", 190),
        ("state-at", 200),
        ("porting-inspector", 220),
        ("events-playground", 220),
        ("controls-gallery", 220),
        ("clipboard-lab", 220),
        ("offscreen-preview", 210),
        ("audio-synth", 210),
        ("sprite-stack-demo", 230),
        ("theme-i18n", 210),
        ("mirx-preview", 200),
        ("surface-scale", 210),
        ("timing-probe", 200),
        ("template-preview", 210),
        ("effects-glass", 220),
        ("vector-paint", 200),
        ("sim-testing", 160),
        ("resource-pool", 170),
        ("shared-texture-swap", 170),
    ] {
        let w = 290_u16;
        let recipe = Recipe::parse(name).unwrap();
        let mut app = App::builder(FramebufSurface::headless(w, h))
            .with_config(recipe.app_config())
            .with_fonts(mirui_first_app::fonts())
            .build();
        install_named_recipe(&mut app, recipe, false, None);
        assert!(!app.tick());
        app.render().unwrap();
    }
}

#[test]
fn every_checkpoint_mounts_and_draws() {
    for number in 1..=7 {
        let mut app = App::builder(FramebufSurface::headless(420, 440))
            .with_fonts(mirui_first_app::fonts())
            .build();
        let tasks = install(&mut app, Chapter::new(number).unwrap(), false, None);
        if let Some(tasks) = tasks {
            assert_eq!((tasks.completed(), tasks.total()), (1, 3));
            tasks.items().get(0).unwrap().toggle();
            assert_eq!(tasks.completed(), 2);
            assert!(!app.tick());
        }
        app.render().unwrap();
    }
}

#[test]
fn collection_updates_keep_stable_identity_and_restore() {
    let filename = std::env::temp_dir().join(format!("mirui-first-app-{}.bin", std::process::id()));
    let storage = || FileStorage::open(&filename).unwrap().into_handle();
    let mut first = App::builder(FramebufSurface::headless(420, 440))
        .with_fonts(mirui_first_app::fonts())
        .build();
    let tasks = install(&mut first, Chapter::FINAL, true, Some(storage())).unwrap();
    let (first_key, first_task) = tasks.items().entries().next().unwrap();
    first_task.toggle();
    tasks.add(Some("Replace the display cable".into()));
    let last_key = tasks.items().entries().next_back().unwrap().0;
    tasks.remove(last_key);
    assert_eq!(tasks.items().entries().next().unwrap().0, first_key);
    first.persistence().save_all().unwrap();
    drop(first);

    let mut restored = App::builder(FramebufSurface::headless(420, 440))
        .with_fonts(mirui_first_app::fonts())
        .build();
    let tasks = install(&mut restored, Chapter::FINAL, true, Some(storage())).unwrap();
    assert_eq!((tasks.completed(), tasks.total()), (2, 3));
    restored.render().unwrap();
    std::fs::remove_file(filename).unwrap();
}

#[test]
fn new_recipes_buttons_are_visible_and_responsive() {
    use mirui::ecs::MonoClock;
    use std::sync::atomic::{AtomicU64, Ordering};

    static AUDIT_CLOCK_NS: AtomicU64 = AtomicU64::new(1_000_000);
    AUDIT_CLOCK_NS.store(1_000_000, Ordering::Relaxed);

    let cases = [
        ("audio-synth", 210_u16, 6usize),
        ("sprite-stack-demo", 230, 3),
        ("theme-i18n", 220, 2),
        ("mirx-preview", 190, 2),
        ("surface-scale", 220, 2),
        ("timing-probe", 190, 3),
        ("template-preview", 210, 2),
        ("effects-glass", 230, 1),
        ("vector-paint", 200, 2),
        ("controls-gallery", 230, 1),
        ("sim-testing", 160, 3),
        ("resource-pool", 170, 3),
        ("shared-texture-swap", 170, 2),
    ];

    let mut failures = Vec::new();
    for (name, h, expected_buttons) in cases {
        for (dark, w) in [(false, 470_u16), (true, 290_u16)] {
            let recipe = Recipe::parse(name).unwrap();
            let mut app = App::builder(FramebufSurface::headless(w, h))
                .with_config(recipe.app_config())
                .with_fonts(mirui_first_app::fonts())
                .build();
            app.set_theme(if dark { "dark" } else { "light" }).unwrap();
            install_named_recipe(&mut app, recipe, false, None);
            // Drive all recipes on a deterministic 60 Hz clock so spring/time-based
            // animations always advance a full frame regardless of host wall-clock jitter.
            app.world
                .insert_resource(MonoClock::new(|| AUDIT_CLOCK_NS.load(Ordering::Relaxed)));
            app.add_system(sim_input_system::system());
            AUDIT_CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
            assert!(!app.tick(), "{name}@{w}x{h} tick 1");
            app.render().unwrap();

            let buttons: Vec<_> = app
                .world
                .query::<Button>()
                .iter()
                .map(|(e, _)| {
                    let r = app
                        .world
                        .get::<ComputedRect>(e)
                        .map(|c| c.0)
                        .unwrap_or(mirui::prelude::Rect::ZERO);
                    (e, r)
                })
                .collect();
            if buttons.len() != expected_buttons {
                failures.push(format!(
                    "{name}@{w}x{h}: button count {} != expected {expected_buttons}",
                    buttons.len()
                ));
            }

            for (idx, (_entity, rect)) in buttons.iter().enumerate() {
                if rect.w < Fixed::from_int(24) || rect.h < Fixed::from_int(20) {
                    failures.push(format!("{name}@{w}x{h} button #{idx} collapsed: {rect:?}"));
                }
                if rect.x < Fixed::ZERO
                    || rect.y < Fixed::ZERO
                    || rect.x + rect.w > Fixed::from_int(i32::from(w))
                    || rect.y + rect.h > Fixed::from_int(i32::from(h))
                {
                    failures.push(format!(
                        "{name}@{w}x{h} button #{idx} clipped out of viewport: {rect:?}"
                    ));
                }
            }

            // Use render_dirty() — exact same render path as WebCanvasSurface in browser!
            let taps_per_button = if name == "effects-glass" { 3 } else { 1 };
            for (idx, (_entity, rect)) in buttons.iter().enumerate() {
                // Skip Reset on controls-gallery while already at default state
                if name == "controls-gallery" {
                    continue;
                }
                for step in 0..taps_per_button {
                    let before = app
                        .snapshot()
                        .unwrap()
                        .unwrap()
                        .pixels()
                        .unwrap()
                        .unwrap()
                        .bytes()
                        .to_vec();
                    let cx = rect.x + rect.w / Fixed::from_int(2);
                    let cy = rect.y + rect.h / Fixed::from_int(2);
                    app.add_resource(SimulatedInput::new(vec![
                        SimCommand::at(
                            0,
                            InputEvent::PointerDown {
                                button: mirui::surface::PointerButton::Primary,
                                id: 0,
                                kind: PointerKind::Mouse,
                                x: cx,
                                y: cy,
                            },
                        ),
                        SimCommand::at(
                            0,
                            InputEvent::PointerUp {
                                button: mirui::surface::PointerButton::Primary,
                                id: 0,
                                kind: PointerKind::Mouse,
                                x: cx,
                                y: cy,
                            },
                        ),
                    ]));
                    AUDIT_CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
                    assert!(
                        !app.tick(),
                        "{name}@{w}x{h} after tap button #{idx} step {step}"
                    );
                    app.render_dirty().unwrap();
                    let after = app
                        .snapshot()
                        .unwrap()
                        .unwrap()
                        .pixels()
                        .unwrap()
                        .unwrap()
                        .bytes()
                        .to_vec();

                    // Check custom canvas rect specifically for watch()-backed #[view] recipes
                    let check_region = match name {
                        "mirx-preview" => Some((16usize, 40usize, 112usize, 145usize)),
                        "vector-paint" => Some((14, 40, 130, 154)),
                        "sprite-stack-demo" => Some((14, 14, usize::from(w) - 14, 165)),
                        _ => None,
                    };
                    if let Some((rx0, ry0, rx1, ry1)) = check_region {
                        let mut canvas_diff = 0usize;
                        for y in ry0..ry1.min(usize::from(h)) {
                            for x in rx0..rx1.min(usize::from(w)) {
                                let off = (y * usize::from(w) + x) * 4;
                                if before[off..off + 4] != after[off..off + 4] {
                                    canvas_diff += 1;
                                }
                            }
                        }
                        if canvas_diff == 0 {
                            failures.push(format!(
                                "{name}@{w}x{h} (dark={dark}) tapping button #{idx} changed ZERO pixels inside custom #[view] canvas under render_dirty()!"
                            ));
                        }
                    }

                    let mut diff_outside_btn = 0usize;
                    let bx0 = rect.x.to_int().max(0) as usize;
                    let by0 = rect.y.to_int().max(0) as usize;
                    let bx1 = (rect.x + rect.w).to_int().min(i32::from(w)) as usize;
                    let by1 = (rect.y + rect.h).to_int().min(i32::from(h)) as usize;
                    for y in 0..usize::from(h) {
                        for x in 0..usize::from(w) {
                            if x >= bx0 && x < bx1 && y >= by0 && y < by1 {
                                continue;
                            }
                            let off = (y * usize::from(w) + x) * 4;
                            if before[off..off + 4] != after[off..off + 4] {
                                diff_outside_btn += 1;
                            }
                        }
                    }
                    if diff_outside_btn == 0 {
                        failures.push(format!(
                            "{name}@{w}x{h} (dark={dark}) tapping button #{idx} step {step} ({rect:?}) changed ZERO pixels outside the button under render_dirty()!"
                        ));
                    }
                }
            }
        }
    }

    if !failures.is_empty() {
        panic!("Recipe audit failures:\n{}", failures.join("\n"));
    }
}

#[test]
fn sprite_stack_spring_animates_and_retargets_mid_flight() {
    use mirui::ecs::MonoClock;
    use std::sync::atomic::{AtomicU64, Ordering};

    static CLOCK_NS: AtomicU64 = AtomicU64::new(0);
    CLOCK_NS.store(1_000_000, Ordering::Relaxed);

    let recipe = Recipe::SpriteStackDemo;
    let mut app = App::builder(FramebufSurface::headless(470, 230))
        .with_config(recipe.app_config())
        .with_fonts(mirui_first_app::fonts())
        .build();
    install_named_recipe(&mut app, recipe, false, None);
    app.world
        .insert_resource(MonoClock::new(|| CLOCK_NS.load(Ordering::Relaxed)));
    app.add_system(sim_input_system::system());
    assert!(!app.tick());
    app.render().unwrap();

    let buttons: Vec<_> = app
        .world
        .query::<Button>()
        .iter()
        .map(|(e, _)| app.world.get::<ComputedRect>(e).unwrap().0)
        .collect();
    let plus_btn = buttons[1];
    let tap_plus = |app: &mut App<_>| {
        let cx = plus_btn.x + plus_btn.w / Fixed::from_int(2);
        let cy = plus_btn.y + plus_btn.h / Fixed::from_int(2);
        app.add_resource(SimulatedInput::new(vec![
            SimCommand::at(
                0,
                InputEvent::PointerDown {
                    button: mirui::surface::PointerButton::Primary,
                    id: 0,
                    kind: PointerKind::Mouse,
                    x: cx,
                    y: cy,
                },
            ),
            SimCommand::at(
                0,
                InputEvent::PointerUp {
                    button: mirui::surface::PointerButton::Primary,
                    id: 0,
                    kind: PointerKind::Mouse,
                    x: cx,
                    y: cy,
                },
            ),
        ]));
    };

    let grab_canvas = |app: &mut App<_>| {
        app.snapshot()
            .unwrap()
            .unwrap()
            .pixels()
            .unwrap()
            .unwrap()
            .bytes()[..(165 * 470 * 4)]
            .to_vec()
    };

    let f0 = grab_canvas(&mut app);
    tap_plus(&mut app);
    CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
    assert!(!app.tick());
    app.render_dirty().unwrap();

    // Advance 3 animation frames (48ms) — starfighter canvas must be mid-flight
    for _ in 0..3 {
        CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
        assert!(!app.tick());
        app.render_dirty().unwrap();
    }
    let f_mid = grab_canvas(&mut app);
    assert_ne!(
        f0, f_mid,
        "spring should advance starfighter canvas mid-flight"
    );

    // Retarget +45° again mid-flight, then advance until settled
    tap_plus(&mut app);
    for _ in 0..45 {
        CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
        assert!(!app.tick());
        app.render_dirty().unwrap();
    }
    let f_end = grab_canvas(&mut app);
    assert_ne!(
        f_mid, f_end,
        "spring should retarget and settle starfighter canvas at +90°"
    );
}

#[test]
fn sim_testing_replays_three_anchored_taps() {
    use mirui::ecs::MonoClock;
    use std::sync::atomic::{AtomicU64, Ordering};

    static CLOCK_NS: AtomicU64 = AtomicU64::new(0);
    CLOCK_NS.store(1_000_000, Ordering::Relaxed);

    let recipe = Recipe::SimTesting;
    let mut app = App::builder(FramebufSurface::headless(470, 160))
        .with_config(recipe.app_config())
        .with_fonts(mirui_first_app::fonts())
        .build();
    install_named_recipe(&mut app, recipe, false, None);
    app.world
        .insert_resource(MonoClock::new(|| CLOCK_NS.load(Ordering::Relaxed)));
    app.add_system(sim_input_system::system());
    assert!(!app.tick());
    app.render().unwrap();

    let buttons: Vec<_> = app
        .world
        .query::<Button>()
        .iter()
        .map(|(e, _)| app.world.get::<ComputedRect>(e).unwrap().0)
        .collect();
    assert_eq!(buttons.len(), 3);
    let replay_btn = buttons[1];
    let cx = replay_btn.x + replay_btn.w / Fixed::from_int(2);
    let cy = replay_btn.y + replay_btn.h / Fixed::from_int(2);
    app.add_resource(SimulatedInput::new(vec![
        SimCommand::at(
            0,
            InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                id: 0,
                kind: PointerKind::Mouse,
                x: cx,
                y: cy,
            },
        ),
        SimCommand::at(
            0,
            InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                id: 0,
                kind: PointerKind::Mouse,
                x: cx,
                y: cy,
            },
        ),
    ]));

    let grab = |app: &mut App<_>| {
        app.snapshot()
            .unwrap()
            .unwrap()
            .pixels()
            .unwrap()
            .unwrap()
            .bytes()
            .to_vec()
    };

    let before = grab(&mut app);
    CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
    assert!(!app.tick());
    app.render_dirty().unwrap();
    let after_trigger = grab(&mut app);
    assert_ne!(
        before, after_trigger,
        "Replay button should update Scripts count"
    );

    // Advance 900ms so all 3 SimAction::tap + waits execute
    for _ in 0..60 {
        CLOCK_NS.fetch_add(16_000_000, Ordering::Relaxed);
        assert!(!app.tick());
        app.render_dirty().unwrap();
    }
    let after_timeline = grab(&mut app);
    assert_ne!(
        after_trigger, after_timeline,
        "SimTimeline should deliver anchored taps to +1 Target button"
    );
}

#[test]
fn effects_glass_renders_on_odd_fractional_viewports_across_all_presets() {
    for (w, h) in [(471_u16, 230_u16), (287, 230), (452, 313)] {
        let recipe = Recipe::EffectsGlass;
        let mut app = App::builder(FramebufSurface::headless(w, h))
            .with_config(recipe.app_config())
            .with_fonts(mirui_first_app::fonts())
            .build();
        install_named_recipe(&mut app, recipe, false, None);
        app.add_system(sim_input_system::system());
        assert!(!app.tick(), "{w}x{h} tick");
        app.render().unwrap();

        let btn_rect = app
            .world
            .query::<Button>()
            .iter()
            .next()
            .map(|(e, _)| app.world.get::<ComputedRect>(e).unwrap().0)
            .expect("Next Preset button");
        let cx = btn_rect.x + btn_rect.w / Fixed::from_int(2);
        let cy = btn_rect.y + btn_rect.h / Fixed::from_int(2);

        for preset in 0..3 {
            let before = app
                .snapshot()
                .unwrap()
                .unwrap()
                .pixels()
                .unwrap()
                .unwrap()
                .bytes()
                .to_vec();
            app.add_resource(SimulatedInput::new(vec![
                SimCommand::at(
                    0,
                    InputEvent::PointerDown {
                        button: mirui::surface::PointerButton::Primary,
                        id: 0,
                        kind: PointerKind::Mouse,
                        x: cx,
                        y: cy,
                    },
                ),
                SimCommand::at(
                    0,
                    InputEvent::PointerUp {
                        button: mirui::surface::PointerButton::Primary,
                        id: 0,
                        kind: PointerKind::Mouse,
                        x: cx,
                        y: cy,
                    },
                ),
            ]));
            assert!(!app.tick(), "{w}x{h} preset {preset} tick");
            app.render_dirty().unwrap();
            let after = app
                .snapshot()
                .unwrap()
                .unwrap()
                .pixels()
                .unwrap()
                .unwrap()
                .bytes()
                .to_vec();
            assert_ne!(
                before, after,
                "effects-glass@{w}x{h} preset {preset} must update via render_dirty()"
            );
        }
    }
}

#[test]
fn state_at_text_stays_within_narrow_220px_containers() {
    use mirui::ui::Parent;
    use mirui::ui::widgets::Text;

    for (w, h) in [(220_u16, 260_u16), (380, 200)] {
        let recipe = Recipe::StateAt;
        let mut app = App::builder(FramebufSurface::headless(w, h))
            .with_config(recipe.app_config())
            .with_fonts(mirui_first_app::fonts())
            .build();
        install_named_recipe(&mut app, recipe, false, None);
        assert!(!app.tick(), "state-at@{w}x{h} tick");
        app.render().unwrap();

        for (entity, _) in app.world.query::<Text>().iter() {
            let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
            assert!(
                rect.x >= Fixed::ZERO && rect.x + rect.w <= Fixed::from_int(i32::from(w)),
                "state-at@{w}x{h} text escaped viewport: {rect:?}"
            );
            if let Some(parent) = app.world.get::<Parent>(entity)
                && let Some(parent_rect) = app.world.get::<ComputedRect>(parent.0)
            {
                assert!(
                    rect.x + rect.w <= parent_rect.0.x + parent_rect.0.w,
                    "state-at@{w}x{h} text {rect:?} overflowed parent {:?}",
                    parent_rect.0
                );
            }
        }
    }
}
