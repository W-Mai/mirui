use super::*;

fn headless_host(
    width: u16,
    height: u16,
    dark: bool,
) -> Result<
    PlaygroundHost<FramebufSurface<mirui::app::HeadlessFlush>, mirui::app::SwRendererFactory>,
    String,
> {
    PlaygroundHost::new(
        FramebufSurface::headless(width, height),
        mirui::app::SwRendererFactory::projective(),
        dark,
    )
}
use mirui::ui::{Children, widgets::Text};
use mirvm::Val;

// The old and candidate modules can coexist during reload. Resolve the
// live slot and field index exactly as the inspector does.
fn edit_field<B: Surface, F: RendererFactory<B>>(
    host: &mut PlaygroundHost<B, F>,
    model: &str,
    field: &str,
    value: &str,
) {
    let slot = host
        .app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .inspect_module_models(host.active_module_id.unwrap())
        .into_iter()
        .find(|m| m.name == model)
        .unwrap();
    let index = slot.fields.iter().find(|f| f.name == field).unwrap().index;
    assert!(
        host.set_model_field(slot.slot.0, index, value),
        "{model}.{field}"
    );
}

fn collect_texts(world: &mirui::ecs::World, root: Entity) -> Vec<String> {
    let i18n = world.resource::<I18n>();
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        if let Some(text) = world.get::<Text>(e) {
            out.push(text.resolve(i18n).into_owned());
        }
        if let Some(children) = world.get::<Children>(e) {
            for &c in children.0.iter().rev() {
                stack.push(c);
            }
        }
    }
    out
}

#[test]
fn exported_motion_runs_after_explicit_registration() {
    use mirui::ui::{IdMap, Style};
    use mirvm::runtime::local_component;

    let source = r#"
            #[component]
            struct Start;

            #[system(export)]
            fn launch(rows: query!(Entity, Start), commands: commands!()) {
                for (entity, _) in rows {
                    commands.insert(entity, Pulse(SNAPPY.motion(Fixed::from_int(8), Fixed::from_int(24))));
                    commands.remove::<Start>(entity);
                }
            }

            #[animate(component = Pulse, export)]
            fn apply_width(value: motion!(), style: component!(mut Style)) {
                style.layout.width = Dimension::Px(value);
            }

            #[install(export)]
            fn setup(app: &mut Setup<'_>) {
                app.add_system(launch::system());
            }

            #[compose(export)]
            fn panel() -> Entity {
                ui! {
                    View (id: "pulse", width: 8, height: 12) [
                        Start,
                    ]
                }
            }
        "#;
    let compiled = Compiler::new().compile_str(source).unwrap();
    let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
    let mut app = App::headless(40, 20);
    app.add_resource(MonoClock::manual(0));
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).unwrap();
    let id = handle.id();
    app.compose(root, handle.mount("panel"));
    let entity = app.world.resource::<IdMap>().unwrap().get("pulse").unwrap();
    app.step();
    assert!(local_component(&app.world, entity, id, 0).is_some());

    app.install_module(id).unwrap();
    let pulse = app.module_system((id, "Pulse")).unwrap();
    app.add_system(pulse);
    for _ in 0..60 {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(16);
        app.step();
    }
    assert_eq!(
        app.world.get::<Style>(entity).unwrap().layout.width,
        Dimension::Px(Fixed::from_int(24))
    );
    assert!(local_component(&app.world, entity, id, 0).is_none());
    assert!(local_component(&app.world, entity, id, 1).is_none());
}

#[test]
fn ecs_lab_runs_and_rebinds_across_preview_reloads() {
    use mirui::input::event::gesture::GestureEvent;
    use mirui::ui::Style;
    use mirui::ui::widgets::drop_shadow::DropShadow;
    use mirvm::runtime::local_components_of;

    let mut host = headless_host(380, 280, true).unwrap();
    host.app.add_resource(MonoClock::manual(0));
    let reload = |host: &mut PlaygroundHost<_, _>, source, theme| {
        let report = host.compile_and_reload(source, theme, 0.0);
        assert!(report.ok, "{:?}", report.error);
        report
    };
    let tick = |host: &mut PlaygroundHost<_, _>, ms| {
        host.app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(ms);
        host.app.step();
    };
    let module = host.app.module("playground").unwrap().id();
    let field = |host: &PlaygroundHost<_, _>, name, index| {
        let entity = host.app.world.find_by_id(name).unwrap();
        local_components_of(&host.app.world, entity, module)
            .next()
            .unwrap()
            .fields
            .as_slice()[index]
    };
    let radius = |host: &PlaygroundHost<_, _>| {
        let card = host.app.world.find_by_id("beacon-card").unwrap();
        host.app.world.get::<Style>(card).unwrap().border_radius
    };
    let report = reload(&mut host, presets::ECS_LAB, BundleTheme::EcsLab);
    assert!(report.capabilities.contains(&"ECS_SYSTEMS"));
    assert_eq!(
        (
            report.schedule.systems,
            report.schedule.timers,
            report.schedule.installs
        ),
        (3, 1, 1)
    );
    tick(&mut host, 16);
    assert_eq!(radius(&host), Fixed::from_int(14));
    assert_eq!(field(&host, "beacon", 1), Val::i32(1));
    assert_eq!(host.app.world.query::<DropShadow>().iter().count(), 1);

    let beacon = host.app.world.find_by_id("beacon").unwrap();
    for _ in 0..24 {
        tick(&mut host, 16);
    }
    let width = host.app.world.get::<Style>(beacon).unwrap().layout.width;
    assert!(matches!(width, Dimension::Px(width) if width > Fixed::from_int(100)));
    mirui::__macro_support::dispatch_entity_gesture(
        &mut host.app.world,
        &GestureEvent::Tap {
            x: Fixed::ONE,
            y: Fixed::ONE,
            target: beacon,
        },
        1,
    )
    .unwrap();
    tick(&mut host, 16);
    assert_eq!(field(&host, "beacon", 1), Val::i32(2));

    reload(&mut host, presets::ECS_LAB, BundleTheme::EcsLab);
    let updated = presets::ECS_LAB.replace("border_radius: 14", "border_radius: 19");
    reload(&mut host, updated.as_str(), BundleTheme::EcsLab);
    let elapsed = field(&host, "beacon", 0).as_i32().unwrap();
    let beats = field(&host, "beat", 0).as_i32().unwrap();
    tick(&mut host, 16);
    assert_eq!(radius(&host), Fixed::from_int(19));
    assert_eq!(field(&host, "beacon", 0), Val::i32(elapsed + 16));
    for _ in 0..15 {
        tick(&mut host, 16);
    }
    assert_eq!(field(&host, "beat", 0), Val::i32(beats + 1));

    let extended = format!(
        r#"{updated}
            #[system(export)]
            fn new_system(rows: query!(Entity, mut Beacon)) {{
                for (_, beacon) in rows {{
                    beacon.pulses = beacon.pulses + 10;
                }}
            }}
            #[timer(every = 16, export)]
            fn new_timer(pace: model!(Pace)) {{
                pace.beat();
            }}
        "#
    );
    reload(&mut host, extended.as_str(), BundleTheme::EcsLab);
    let pulses = field(&host, "beacon", 1).as_i32().unwrap();
    let beats = field(&host, "beat", 0).as_i32().unwrap();
    tick(&mut host, 16);
    assert_eq!(field(&host, "beacon", 1), Val::i32(pulses + 10));
    tick(&mut host, 16);
    assert!(field(&host, "beat", 0).as_i32().unwrap() > beats);

    for (source, theme) in [
        (presets::TELEMETRY_HUD, BundleTheme::Telemetry),
        (presets::ECS_LAB, BundleTheme::EcsLab),
        (presets::MOTION_LAB, BundleTheme::MotionLab),
        (presets::ECS_LAB, BundleTheme::EcsLab),
    ] {
        reload(&mut host, source, theme);
        tick(&mut host, 16);
        assert_eq!(
            host.app.module("playground").map(|handle| handle.id()),
            Some(module)
        );
    }
    assert_eq!(field(&host, "beacon", 1), Val::i32(1));

    for dark in [true, false] {
        host.set_dark(dark);
        for (zh, title) in [(false, "Signal Beacon"), (true, "信号灯")] {
            host.set_locale(zh);
            let labels = collect_texts(&host.app.world, host.root);
            assert!(labels.iter().any(|label| label == title));
            assert!(host.app.snapshot().unwrap().is_some());
        }
    }
}

#[test]
fn motion_lab_plays_frames_and_animates_alert_presence() {
    use mirui::anim::{TransformState, is_exiting};
    use mirui::ui::NodeOpacity;

    let mut host = headless_host(380, 280, true).unwrap();
    host.app.add_resource(MonoClock::manual(0));
    let report = host.compile_and_reload(presets::MOTION_LAB, BundleTheme::MotionLab, 0.0);
    assert!(report.ok, "{:?}", report.error);
    let module = host.app.module("playground").unwrap().id();
    let slot = host.app.module_model_slot(module, "MotionLab").unwrap();
    let tick = |host: &mut PlaygroundHost<_, _>, ms| {
        host.app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(ms);
        host.app.step();
    };
    let pixels = |host: &mut PlaygroundHost<_, _>| {
        host.app
            .snapshot()
            .unwrap()
            .unwrap()
            .pixels()
            .unwrap()
            .unwrap()
            .bytes()
            .to_vec()
    };
    let readout = |host: &PlaygroundHost<_, _>| {
        let world = &host.app.world;
        let entity = world.find_by_id("motion_readout").unwrap();
        let text = world.get::<Text>(entity).unwrap().resolve(None);
        text.trim_end_matches('%').parse::<i32>().unwrap()
    };
    let tile = host.app.world.find_by_id("motion_tile").unwrap();
    let tile_style = |host: &PlaygroundHost<_, _>| {
        let world = &host.app.world;
        let style = world.get::<Style>(tile).unwrap();
        let scale = world
            .get::<TransformState>(tile)
            .copied()
            .unwrap_or_default()
            .sx;
        (style.bg_color, style.border_radius, scale)
    };
    tick(&mut host, 16);
    assert_eq!(readout(&host), 24);
    let resting_tile = tile_style(&host);
    let initial = pixels(&mut host);
    assert!(initial.as_chunks::<4>().0.contains(&[59, 206, 174, 255]));
    tick(&mut host, 120);
    assert_ne!(pixels(&mut host), initial, "only the sprite is running");

    host.app
        .call_model_method(module, slot, "toggle_alert", &[])
        .unwrap();
    host.app.step();
    let alert = host.app.world.find_by_id("motion_alert").unwrap();
    let opacity = |host: &PlaygroundHost<_, _>| {
        host.app
            .world
            .get::<NodeOpacity>(alert)
            .map_or(255, |o| o.0)
    };
    assert_eq!(opacity(&host), 0);
    tick(&mut host, 48);
    assert!((24..86).contains(&readout(&host)));
    assert!(opacity(&host) > 0 && opacity(&host) < 255);
    let moving_tile = tile_style(&host);
    assert_ne!(moving_tile.0, resting_tile.0);
    assert!((Fixed::from_int(6)..Fixed::from_int(16)).contains(&moving_tile.1));
    assert_ne!(moving_tile.2, resting_tile.2);
    for _ in 0..60 {
        tick(&mut host, 16);
    }
    assert_eq!(readout(&host), 86);
    assert_eq!(opacity(&host), 255);
    assert_ne!(tile_style(&host).0, moving_tile.0);
    assert_eq!(tile_style(&host).1, Fixed::from_int(16));
    assert_eq!(tile_style(&host).2, Fixed::from_f32(1.12));

    host.app
        .call_model_method(module, slot, "toggle_alert", &[])
        .unwrap();
    host.app.step();
    assert!(is_exiting(&host.app.world, alert));
    tick(&mut host, 48);
    assert!(opacity(&host) > 0 && opacity(&host) < 255);
    for _ in 0..60 {
        tick(&mut host, 16);
    }
    assert!(!is_exiting(&host.app.world, alert));
    assert_eq!(readout(&host), 24);
    assert!(mirui::ui::branch::is_hidden_in_tree(&host.app.world, alert));
}

#[test]
fn telemetry_to_track_hot_reload_preserves_rpm_and_blocks_unsafe() {
    let mut host = headless_host(380, 280, true).expect("boot playground host");

    // Initial Telemetry HUD mounts with RPM 4800 and EN i18n banner
    let texts = collect_texts(&host.app.world, host.root);
    assert!(texts.iter().any(|t| t == "4800"), "texts: {texts:?}");
    assert!(
        texts.iter().any(|t| t == "Telemetry Unit"),
        "texts: {texts:?}"
    );

    // Mutate Telemetry::rpm via rev(400) -> 4800 + 400 + 300 (Sport bonus) = 5500
    let mod_id = host
        .app
        .module("playground")
        .expect("playground module")
        .id();
    let slot = host
        .app
        .module_model_slot(mod_id, "Telemetry")
        .expect("Telemetry slot");
    host.app
        .call_model_method(mod_id, slot, "rev", &[Val::i32(400)])
        .expect("rev");
    host.app.step();
    assert_eq!(host.app.read_model_field(slot, "rpm"), Ok(Val::i32(5500)));

    // Hot-reload to Track HUD -> UI changes, RPM 5500 MUST be preserved!
    let track_report = host.compile_and_reload(presets::TRACK_HUD, BundleTheme::TrackHud, 1.5);
    assert!(
        track_report.ok,
        "track reload error: {:?}",
        track_report.error
    );
    assert!(track_report.is_reload);
    assert!(track_report.capabilities.contains(&"UI_TREE"));
    assert!(track_report.capabilities.contains(&"MODELS"));
    assert!(track_report.bind_rs.contains("pub struct TelemetryHandle"));
    assert_eq!(host.app.read_model_field(slot, "rpm"), Ok(Val::i32(5500)));
    let track_texts = collect_texts(&host.app.world, host.root);
    assert!(track_texts.iter().any(|t| t == "5500"));
    assert!(track_texts.iter().any(|t| t == "Track Attack"));

    // Switch locale to ZH -> co-packaged i18n overlay updates immediately
    host.set_locale(true);
    let zh_texts = collect_texts(&host.app.world, host.root);
    assert!(zh_texts.iter().any(|t| t == "高速模式"), "zh: {zh_texts:?}");

    // Denylist check: compiling `unsafe {}` fails cleanly while preserving RPM 5500!
    let bad = host.compile_and_reload("pub fn bad() { unsafe { } }", BundleTheme::Telemetry, 0.5);
    assert!(!bad.ok);
    assert!(bad.native_uses.is_empty());
    assert!(bad.error.as_deref().unwrap_or("").contains("unsafe"));
    assert_eq!(host.app.read_model_field(slot, "rpm"), Ok(Val::i32(5500)));

    // Mount fault demo renders `[MRVM // MOUNT FAULT]` without panicking!
    host.show_fault_demo("playground::missing_panel");
    let fault_texts = collect_texts(&host.app.world, host.root);
    assert!(
        fault_texts.iter().any(|t| t.contains("MOUNT FAULT")),
        "fault_texts: {fault_texts:?}"
    );

    // Recovering via compile_and_reload restores live module cleanly
    let recovered = host.compile_and_reload(presets::TELEMETRY_HUD, BundleTheme::Telemetry, 1.0);
    assert!(recovered.ok);
    let json = recovered.to_json();
    assert!(json.contains("\"ok\":true"));
    assert!(json.contains("\"UI_TREE\""));
}

#[test]
fn report_maps_native_uses_to_the_entry_tab_only_for_the_active_build() {
    let mut host = headless_host(260, 240, false).unwrap();
    let mut files = BTreeMap::from([
        ("mirvm.toml".into(), "[module]\nentry = \"main.rs\"".into()),
        ("main.rs".into(), presets::TELEMETRY_HUD.into()),
    ]);
    let report = host.compile_and_reload_project(&files, BundleTheme::Telemetry, 0.0);
    assert!(report.ok, "{:?}", report.error);
    assert!(!report.native_uses.is_empty());
    assert!(report.native_uses.iter().all(|s| s.file == "main.rs"));
    assert!(
        report
            .to_json()
            .contains("\"native_uses\":[{\"file\":\"main.rs\"")
    );
    assert!(
        compile_project_files(&files, false)
            .unwrap()
            .output
            .native_uses
            .is_empty()
    );
    files.insert("main.rs".into(), "fn bad() { unsafe {} }".into());
    let failed = host.compile_and_reload_project(&files, BundleTheme::Telemetry, 0.0);
    assert!(!failed.ok);
    assert!(failed.native_uses.is_empty());
    assert!(
        failed.diagnostics.iter().all(|d| d.file == "main.rs"),
        "{:?}",
        failed.diagnostics
    );
}

#[test]
fn hud_panel_adapts_layout_and_font_size_to_viewport_width() {
    use mirui::ui::{ComputedRect, FontSize};

    let mut narrow_host = headless_host(260, 240, false).expect("narrow boot");
    let mut wide_host = headless_host(540, 360, false).expect("wide boot");
    // Second step settles responsive @(id(hud).width) bindings after initial layout pass.
    narrow_host.app.step();
    wide_host.app.step();

    let narrow_hud = narrow_host.app.world.find_by_id("hud").expect("narrow hud");
    let wide_hud = wide_host.app.world.find_by_id("hud").expect("wide hud");

    let narrow_w = narrow_host
        .app
        .world
        .get::<ComputedRect>(narrow_hud)
        .expect("narrow rect")
        .0
        .w
        .to_int();
    let wide_w = wide_host
        .app
        .world
        .get::<ComputedRect>(wide_hud)
        .expect("wide rect")
        .0
        .w
        .to_int();

    assert_eq!(narrow_w, 260);
    assert_eq!(wide_w, 540);

    let find_rpm_font = |world: &mirui::ecs::World, root: Entity| -> Option<FontSize> {
        let i18n = world.resource::<I18n>();
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if let Some(t) = world.get::<Text>(e)
                && t.resolve(i18n) == "4800"
            {
                return world.get::<Style>(e).map(|s| s.font_size);
            }
            if let Some(children) = world.get::<Children>(e) {
                stack.extend(children.0.iter().copied());
            }
        }
        None
    };

    assert_eq!(
        find_rpm_font(&narrow_host.app.world, narrow_host.root),
        Some(FontSize::pixels(24))
    );
    assert_eq!(
        find_rpm_font(&wide_host.app.world, wide_host.root),
        Some(FontSize::pixels(44))
    );
}

#[test]
fn all_playground_texts_have_mapped_glyphs_in_studio_fonts() {
    let limits = &mirx::reader::PayloadLimits::HOST;
    let base_font = Font::from_mirx_with("Geist Studio", 12, UI_FONT_MIRX, limits).unwrap();
    let fallback_font =
        Font::from_mirx_with("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits).unwrap();

    let mut missing = Vec::new();
    for (name, project, theme) in [
        ("flight_pid", presets::FLIGHT_PID_FILES, BundleTheme::Flight),
        ("pace", presets::PACE_FILES, BundleTheme::Minimal),
        (
            "telemetry",
            &[("lib.rs", presets::TELEMETRY_HUD)],
            BundleTheme::Telemetry,
        ),
        (
            "track",
            &[("lib.rs", presets::TRACK_HUD)],
            BundleTheme::TrackHud,
        ),
        (
            "motion",
            &[("lib.rs", presets::MOTION_LAB)],
            BundleTheme::MotionLab,
        ),
        ("ecs", &[("lib.rs", presets::ECS_LAB)], BundleTheme::EcsLab),
        (
            "nearby",
            &[("lib.rs", presets::NEARBY)],
            BundleTheme::Nearby,
        ),
        (
            "orbit_console",
            &[("lib.rs", presets::ORBIT_CONSOLE)],
            BundleTheme::Minimal,
        ),
        (
            "tabbar_widgets",
            &[("lib.rs", presets::TABBAR_WIDGETS)],
            BundleTheme::Minimal,
        ),
        (
            "glass_theme",
            &[("lib.rs", presets::GLASS_THEME)],
            BundleTheme::Minimal,
        ),
        (
            "three_body",
            &[("lib.rs", presets::THREE_BODY)],
            BundleTheme::Minimal,
        ),
    ] {
        // Different projects can export unrelated callbacks with the same name.
        let mut host = headless_host(431, 420, false).unwrap();
        let files = project
            .iter()
            .map(|&(path, src)| (path.to_owned(), src.to_owned()))
            .collect();
        let report = host.compile_and_reload_project(&files, theme, 0.0);
        assert!(report.ok, "{name}: {:?}", report.error);
        if name == "motion" {
            let module = host.app.module("playground").unwrap().id();
            let slot = host.app.module_model_slot(module, "MotionLab").unwrap();
            host.app
                .call_model_method(module, slot, "toggle_alert", &[])
                .unwrap();
            host.app.step();
        }
        for index in 0..report.previews.len().max(1) {
            if index != 0 {
                assert!(host.select_preview(index), "{name} preview {index}");
            }
            for zh in [false, true] {
                host.set_locale(zh);
                for text in collect_texts(&host.app.world, host.root) {
                    for ch in text.chars().filter(|ch| !ch.is_whitespace()) {
                        let mapped = base_font.map_char(ch).is_some()
                            || fallback_font.map_char(ch).is_some();
                        if !mapped {
                            missing.push((name, zh, ch, text.clone()));
                        }
                    }
                }
            }
        }
    }

    assert!(
        missing.is_empty(),
        "unmapped playground characters (would render as blank .notdef): {missing:?}"
    );
}

#[test]
fn ecs_lab_renders_beacon_drop_shadow_caption_and_button() {
    use mirui::ui::ComputedRect;

    let mut host = headless_host(431, 420, false).unwrap();
    host.app.add_resource(MonoClock::manual(0));
    let report = host.compile_and_reload(presets::ECS_LAB, BundleTheme::EcsLab, 0.0);
    assert!(report.ok, "{:?}", report.error);
    host.set_locale(true);
    host.app.step();

    let snap = host.app.snapshot().unwrap().unwrap();
    let view = snap.pixels().unwrap().unwrap();
    let stride = view.stride();
    let bytes = view.bytes();
    let pixel = |x: i32, y: i32| -> [u8; 4] {
        let offset = y as usize * stride + x as usize * 4;
        [
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]
    };

    let beacon = host.app.world.find_by_id("beacon").unwrap();
    let beacon_rect = host.app.world.get::<ComputedRect>(beacon).unwrap().0;
    let bx = (beacon_rect.x + beacon_rect.w / Fixed::from_int(2)).to_int();
    let by = (beacon_rect.y + beacon_rect.h / Fixed::from_int(2)).to_int();
    let beacon_px = pixel(bx, by);
    assert!(
        beacon_px[2] > 200 && beacon_px[0] < 80,
        "expected primary blue beacon pixel at ({bx},{by}), got {beacon_px:?}"
    );

    // Drop shadow sits just below the beacon inside the SurfaceVariant stage.
    let stage_bg = pixel(beacon_rect.x.to_int() - 24, by);
    let shadow_y = (beacon_rect.y + beacon_rect.h).to_int() + 3;
    let shadow_px = pixel(bx, shadow_y);
    assert!(
        shadow_px[0] < stage_bg[0] && shadow_px[1] < stage_bg[1] && shadow_px[2] < stage_bg[2],
        "expected drop shadow darker than stage bg {stage_bg:?} at ({bx},{shadow_y}), got {shadow_px:?}"
    );

    // Verify caption and button text rects contain dark ink pixels (frame did not abort).
    let i18n = host.app.world.resource::<I18n>();
    let mut stack = vec![host.root];
    let mut checked = 0usize;
    while let Some(entity) = stack.pop() {
        if let Some(text) = host.app.world.get::<Text>(entity) {
            let resolved = text.resolve(i18n);
            if matches!(
                resolved.as_ref(),
                "脉冲由弹性动效驱动。" | "发送脉冲" | "心跳"
            ) {
                let rect = host.app.world.get::<ComputedRect>(entity).unwrap().0;
                let x0 = rect.x.to_int().max(0);
                let y0 = rect.y.to_int().max(0);
                let x1 = (rect.x + rect.w).to_int().min(430);
                let y1 = (rect.y + rect.h).to_int().min(419);
                let has_ink = (y0..=y1).any(|y| (x0..=x1).any(|x| pixel(x, y)[0] < 180));
                assert!(
                    has_ink,
                    "expected rendered ink pixels for {:?} in rect {:?}",
                    resolved.as_ref(),
                    rect
                );
                checked += 1;
            }
        }
        if let Some(children) = host.app.world.get::<Children>(entity) {
            stack.extend(children.0.iter().copied());
        }
    }
    assert_eq!(checked, 3);
}

#[test]
fn ecs_lab_reschedules_timer_period_on_hot_reload() {
    use mirvm::runtime::local_components_of;

    let mut host = headless_host(380, 280, true).unwrap();
    host.app.add_resource(MonoClock::manual(0));
    let report = host.compile_and_reload(presets::ECS_LAB, BundleTheme::EcsLab, 0.0);
    assert!(report.ok, "{:?}", report.error);

    let tick = |host: &mut PlaygroundHost<_, _>, ms| {
        host.app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(ms);
        host.app.step();
    };
    // A reload keeps the module's id.
    let module = host.app.module("playground").unwrap().id();
    let beats = |host: &PlaygroundHost<_, _>| {
        let entity = host.app.world.find_by_id("beat").unwrap();
        local_components_of(&host.app.world, entity, module)
            .next()
            .unwrap()
            .fields
            .as_slice()[0]
            .as_i32()
            .unwrap()
    };

    // Arm the initial 250ms timer and advance 100ms: should not fire yet.
    tick(&mut host, 0);
    for _ in 0..4 {
        tick(&mut host, 25);
    }
    assert_eq!(beats(&host), 0);

    // Hot-reload `every = 250` -> `every = 25`: cadence must update immediately.
    let faster = presets::ECS_LAB.replace("every = 250", "every = 25");
    let report = host.compile_and_reload(&faster, BundleTheme::EcsLab, 0.0);
    assert!(report.ok, "{:?}", report.error);
    for _ in 0..4 {
        tick(&mut host, 25);
    }
    assert_eq!(beats(&host), 4);

    // Hot-reload `every = 25` -> `every = 2000`: the count carries over and the cadence slows immediately.
    let slower = presets::ECS_LAB.replace("every = 250", "every = 2000");
    let report = host.compile_and_reload(&slower, BundleTheme::EcsLab, 0.0);
    assert!(report.ok, "{:?}", report.error);
    for _ in 0..4 {
        tick(&mut host, 25);
    }
    assert_eq!(beats(&host), 4);
    tick(&mut host, 1900);
    assert_eq!(beats(&host), 5);
}

#[test]
fn resizing_presets_keeps_controls_on_screen() {
    use mirui::ui::widgets::{Button, Canvas, Checkbox, Slider, Switch, TabBar};
    use mirui::ui::{ComputedRect, branch::is_hidden_in_tree};

    for (name, source, theme) in [
        ("nearby", presets::NEARBY, BundleTheme::Nearby),
        ("motion", presets::MOTION_LAB, BundleTheme::MotionLab),
        ("beacon", presets::ECS_LAB, BundleTheme::EcsLab),
        ("telemetry", presets::TELEMETRY_HUD, BundleTheme::Telemetry),
        ("track", presets::TRACK_HUD, BundleTheme::TrackHud),
        ("chimes", presets::CHIMES, BundleTheme::Minimal),
        ("glass", presets::GLASS_THEME, BundleTheme::Minimal),
        ("widgets", presets::TABBAR_WIDGETS, BundleTheme::Minimal),
        ("scope", presets::THREE_BODY, BundleTheme::Minimal),
        ("orbit", presets::ORBIT_CONSOLE, BundleTheme::Minimal),
    ] {
        let mut host = headless_host(320, 240, true).unwrap();
        let report = host.compile_and_reload(source, theme, 0.0);
        assert!(report.ok, "{name}: {:?}", report.error);
        for (w, h) in [(320, 240), (128, 128), (480, 160), (240, 240), (128, 128)] {
            host.app.resize(w, h);
            for _ in 0..3 {
                host.step_frame_ms(16);
            }
            let world = &host.app.world;
            let mut controls = 0;
            for (entity, rect) in world.query::<ComputedRect>().iter() {
                if is_hidden_in_tree(world, entity) {
                    continue;
                }
                let bounds = rect.0;
                if let Some(canvas) = world.get::<Canvas>(entity) {
                    assert!(
                        !canvas.ops.is_empty(),
                        "empty canvas in {name} at {w}x{h}: {bounds:?}"
                    );
                }
                if world.has::<Button>(entity)
                    || world.has::<Slider>(entity)
                    || world.has::<Switch>(entity)
                    || world.has::<Checkbox>(entity)
                    || world.has::<TabBar>(entity)
                {
                    controls += 1;
                    assert!(
                        bounds.x >= 0
                            && bounds.y >= 0
                            && bounds.w > 0
                            && bounds.h > 0
                            && bounds.x + bounds.w <= i32::from(w)
                            && bounds.y + bounds.h <= i32::from(h),
                        "{name} at {w}x{h}: {bounds:?}"
                    );
                }
            }
            assert!(controls > 0, "no controls in {name} at {w}x{h}");
        }
    }
}

#[test]
fn all_gallery_and_nearby_presets_compile_mount_and_render_cleanly() {
    use mirui::ui::widgets::{BackgroundBlur, Canvas, TabBar, WidgetTransform3D};

    let mut host = headless_host(400, 320, true).unwrap();
    host.app.add_resource(MonoClock::manual(0));

    for (name, source, theme) in [
        ("nearby", presets::NEARBY, BundleTheme::Nearby),
        (
            "orbit_console",
            presets::ORBIT_CONSOLE,
            BundleTheme::Minimal,
        ),
        (
            "tabbar_widgets",
            presets::TABBAR_WIDGETS,
            BundleTheme::Minimal,
        ),
        ("chimes", presets::CHIMES, BundleTheme::Minimal),
        ("glass_theme", presets::GLASS_THEME, BundleTheme::Minimal),
        ("three_body", presets::THREE_BODY, BundleTheme::Minimal),
    ] {
        let report = host.compile_and_reload(source, theme, 0.0);
        assert!(report.ok, "preset `{name}` failed: {:?}", report.error);
        host.app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(100);
        host.app.step();

        match name {
            "nearby" => {
                let canvas_ops = {
                    let q = host.app.world.query::<Canvas>();
                    q.iter().next().expect("nearby canvas").1.ops.len()
                };
                assert!(canvas_ops >= 8, "nearby canvas should paint pixel scene");
                assert!(host.app.world.query::<TabBar>().iter().count() >= 1);
                // The initial Forest palette registers under its own id.
                assert_eq!(
                    host.app.theme().resolve(ColorToken::Surface),
                    Color::rgb(20, 32, 26),
                    "nearby should apply initial Forest palette on mount"
                );
                assert_eq!(host.app.theme().id().as_str(), "forest");
                assert!(host.app.themes().get("forest").is_some());
                let dark_catalog_surface = host
                    .app
                    .world
                    .resource::<mirui::ui::theme::ThemeCatalog>()
                    .and_then(|cat| cat.get("dark"))
                    .map(|t| t.resolve(ColorToken::Surface));
                assert_ne!(
                    dark_catalog_surface,
                    Some(Color::rgb(20, 32, 26)),
                    "a palette with its own id must not overwrite ThemeCatalog[\"dark\"]"
                );
            }
            "orbit_console" | "three_body" => {
                let canvas_ops = {
                    let q = host.app.world.query::<Canvas>();
                    q.iter().next().expect("canvas").1.ops.len()
                };
                assert!(canvas_ops >= 6, "`{name}` canvas should paint ops");
                let tree = host.layout_tree_json();
                assert!(
                    tree.contains("\"kind\":\"Canvas\"")
                        && tree.contains("\"name\":\"Canvas\"")
                        && tree.contains("\"view\":\"Canvas\""),
                    "`{name}` layout_tree_json must dynamically discover Canvas view & component: {tree}"
                );
            }
            "tabbar_widgets" => {
                assert!(host.app.world.query::<TabBar>().iter().count() >= 1);
            }
            "glass_theme" => {
                assert!(host.app.world.query::<BackgroundBlur>().iter().count() >= 1);
                assert!(host.app.world.query::<WidgetTransform3D>().iter().count() >= 1);
                let tree = host.layout_tree_json();
                assert!(
                    tree.contains("\"name\":\"BackgroundBlur\"")
                        && tree.contains("\"name\":\"WidgetTransform3D\""),
                    "`glass_theme` layout_tree_json must expose BackgroundBlur & WidgetTransform3D: {tree}"
                );
            }
            "ecs_lab" => {
                let tree = host.layout_tree_json();
                assert!(
                    tree.contains("\"origin\":\"vm\"") && tree.contains("\"fields\":["),
                    "`ecs_lab` layout_tree_json must expose VM dynamic #[component] with live fields: {tree}"
                );
            }
            _ => {}
        }
    }
}

const EXPLICIT_PREVIEW: &str = r#"
use mirui::prelude::*;
#[model(export)]
pub struct LogLab { #[observe] pub value:i32 }
#[model]
impl LogLab {
    pub fn new(value:i32) -> Self { Self { value } }
    pub fn step(&mut self) { self.value += 1; }
}
#[compose(export)]
pub fn lab(state:model!(LogLab)) -> Entity {
    ui! { Text("{}", ${ state.value() }) on Tap { state.step(); } }
}
#[preview(name="Log Lab", size=(156,156), theme="dark")]
#[preview(name="Log Lab2", size=(156,156), theme="dark")]
pub fn preview() -> Entity {
    let state = LogLab::new({ let a = 3; let b = 4; a + b });
    ui! { lab(&state) }
}
"#;

#[test]
fn tiles_inherit_the_live_palette_unless_a_preview_chooses_its_own() {
    let mut host = headless_host(80, 80, false).unwrap();
    let source = r#"use mirui::prelude::*;
#[preview(name = "Auto", size = (80, 80))]
#[preview(name = "Night", size = (80, 80), theme = "dark")]
#[preview(name = "Day", size = (80, 80), theme = "light")]
pub fn preview() -> Entity {
    ui! { View(frame: Dimension::FULL, bg_color: ColorToken::Surface) }
}"#;
    let report = host.compile_and_reload(source, BundleTheme::Minimal, 0.0);
    assert!(report.ok, "{:?}", report.error);
    assert_eq!(report.previews.len(), 3);
    for dark in [false, true] {
        host.set_dark(dark);
        assert!(host.set_theme_token("Surface", 17, 18, 19, 255));
        for (index, p) in report.previews.iter().enumerate() {
            let (_, _, rgba) = render_preview_variant_rgba(
                host.last_mirx_bytes(),
                index,
                host.app.theme().clone(),
                &host.active_extensions,
            )
            .unwrap();
            let color = match p.name.as_str() {
                "Auto" => Color::rgb(17, 18, 19),
                name => palette::studio(name == "Night").resolve(ColorToken::Surface),
            };
            assert_eq!(
                &rgba[..4],
                &[color.r, color.g, color.b, color.a],
                "{}",
                p.name
            );
        }
    }
}

#[test]
fn chimes_reaches_the_installed_audio_resource() {
    use mirui::audio::{AudioCommand, AudioSink, AudioTone, Waveform};
    use mirui::input::event::input::{InputEvent, PointerKind};

    #[derive(Clone, Default)]
    struct Output(Rc<RefCell<Vec<AudioCommand>>>);
    impl AudioSink for Output {
        type Error = core::convert::Infallible;

        fn start(&mut self, _: &'static AudioBank) -> Result<(), Self::Error> {
            Ok(())
        }

        fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
            self.0.borrow_mut().push(command);
            Ok(())
        }
    }

    let output = Output::default();
    let mut host = PlaygroundHost::with_audio(
        FramebufSurface::headless(208, 104),
        mirui::app::SwRendererFactory::projective(),
        false,
        output.clone(),
    )
    .unwrap();
    let report = host.compile_and_reload(presets::CHIMES, BundleTheme::Minimal, 0.0);
    assert!(report.ok, "{:?}", report.error);
    output.0.borrow_mut().clear();
    let y = Fixed::from_int(50);
    let kind = PointerKind::Touch;
    for (x, pitch) in [(36, 60), (104, 64), (172, 67)] {
        let x = Fixed::from_int(x);
        host.app.send_input(InputEvent::PointerDown {
            button: mirui::surface::PointerButton::Primary,
            kind,
            id: 0,
            x,
            y,
        });
        host.step_frame_ms(50);
        host.app.send_input(InputEvent::PointerUp {
            button: mirui::surface::PointerButton::Primary,
            kind,
            id: 0,
            x,
            y,
        });
        host.step_frame_ms(16);
        assert_eq!(
            output.0.take(),
            [
                AudioCommand::tone(AudioTone::new(pitch, Waveform::Sine, 240, 128)),
                AudioCommand::tone(
                    AudioTone::new(pitch + 12, Waveform::Triangle, 180, 60).with_delay_ms(80),
                ),
            ]
        );
    }
    let bad = host.compile_and_reload("not rust", BundleTheme::Minimal, 0.0);
    assert!(!bad.ok);
    host.step_frame_ms(16);
    assert!(output.0.borrow().is_empty());
    let good = host.compile_and_reload(presets::CHIMES, BundleTheme::Minimal, 0.0);
    assert!(good.ok);
    host.step_frame_ms(16);
    assert_eq!(output.0.take(), [AudioCommand::StopAll]);
}

mod pace {
    use super::*;
    use mirui::input::event::input::{InputEvent, PointerKind};
    use mirui::ui::widgets::{Canvas, CanvasOp, WidgetTransform};

    type Watch =
        PlaygroundHost<FramebufSurface<mirui::app::HeadlessFlush>, mirui::app::SwRendererFactory>;
    fn tap(host: &mut Watch, x: i32, y: i32) {
        let (x, y) = (Fixed::from_int(x), Fixed::from_int(y));
        let kind = PointerKind::Touch;
        host.app.send_input(InputEvent::PointerDown {
            button: mirui::surface::PointerButton::Primary,
            kind,
            id: 0,
            x,
            y,
        });
        host.step_frame_ms(50);
        host.app.send_input(InputEvent::PointerUp {
            button: mirui::surface::PointerButton::Primary,
            kind,
            id: 0,
            x,
            y,
        });
        for _ in 0..5 {
            host.step_frame_ms(16);
        }
    }
    fn visible(host: &Watch, expected: &str) {
        let texts = collect_texts(&host.app.world, host.root);
        assert!(
            texts.iter().any(|s| s == expected),
            "missing {expected} in {texts:?}"
        );
    }

    fn mounted(host: &Watch, id: &str) -> Option<Entity> {
        host.app
            .world
            .resource::<mirui::ui::IdMap>()
            .unwrap()
            .get(id)
    }

    fn watch() -> Watch {
        let mut host = headless_host(348, 436, true).unwrap();
        host.app
            .world
            .resource_mut::<VmRuntime>()
            .unwrap()
            .set_vm_limits(mirvm::VmLimits::mcu_standard());
        let files = presets::PACE_FILES
            .iter()
            .map(|&(name, source)| (name.to_owned(), source.to_owned()))
            .collect();
        let report = host.compile_and_reload_project(&files, BundleTheme::Minimal, 0.0);
        assert!(report.ok, "{:?}", report.error);
        assert_eq!(report.previews.len(), 8);
        let entry: Vec<_> = report
            .previews
            .iter()
            .filter(|preview| preview.source_file == "lib.rs")
            .map(|preview| (preview.name.as_str(), preview.width, preview.height))
            .collect();
        assert_eq!(entry, [("Pace", 348, 436), ("Pace Mini", 128, 128)]);
        let bytes = host.last_mirx_bytes().len();
        let limit = mirui_live::device::LiveLimits::mcu_256k().max_module_bytes;
        assert!(
            bytes <= limit,
            "Pace needs {bytes} bytes, MCU limit is {limit}"
        );
        host
    }

    fn show(host: &mut Watch, source: &str, name: &str) {
        let index = host
            .initial_report()
            .previews
            .iter()
            .position(|preview| preview.source_file == source && preview.name == name)
            .unwrap_or_else(|| panic!("missing {source} preview {name}"));
        let preview = &host.initial_report().previews[index];
        host.app.resize(preview.width, preview.height);
        assert!(host.select_preview(index), "{source} / {name}");
        host.step_frame_ms(16);
    }

    fn pixels_with(host: &mut Watch, color: Color) -> usize {
        let snap = host.app.snapshot().unwrap().unwrap();
        let view = snap.pixels().unwrap().unwrap();
        view.bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| **pixel == [color.r, color.g, color.b, color.a])
            .count()
    }

    #[test]
    fn pace_previews_inherit_the_selected_theme_and_repaint_while_paused() {
        let mut host = watch();
        for i in 0..host.initial_report().previews.len() {
            let preview = host.initial_report().previews[i].clone();
            let name = &preview.name;
            host.set_dark(false);
            show(&mut host, &preview.source_file, name);
            for _ in 0..16 {
                host.step_frame_ms(50);
            }
            let model = host.model_state_json();
            let root = host.root;
            let min_area = usize::from(preview.width) * usize::from(preview.height) / 10;
            assert_eq!(host.app.theme().id().as_str(), "light", "{name}");
            for dark in [true, false] {
                host.set_dark(dark);
                let surface = palette::studio(dark).resolve(ColorToken::Surface);
                assert!(
                    pixels_with(&mut host, surface) > min_area,
                    "{name}: dark={dark}"
                );
                assert_eq!(root, host.root);
                assert_eq!(model, host.model_state_json(), "{name}");
            }
        }
    }

    #[test]
    fn paused_pace_artwork_recolors_without_rebuilding_the_canvas() {
        let mut host = watch();
        let highlight = Color::rgb(223, 96, 37);
        for (file, name, canvas, token) in [
            ("lib.rs", "Pace", "dial", "Success"),
            ("lib.rs", "Pace Mini", "dial", "Success"),
            ("dashboard.rs", "Run", "trace", "Primary"),
            ("activity.rs", "Session", "chart", "Success"),
        ] {
            show(&mut host, file, name);
            for _ in 0..18 {
                host.step_frame_ms(50);
            }
            let before = drawing(&host, canvas).to_vec();
            assert!(!before.is_empty());
            assert!(host.set_theme_token(
                token,
                highlight.r,
                highlight.g,
                highlight.b,
                highlight.a
            ));
            assert!(pixels_with(&mut host, highlight) > 0, "{name}");
            assert_eq!(drawing(&host, canvas), before);
            host.reset_theme_tokens();
            assert_eq!(pixels_with(&mut host, highlight), 0);
        }
    }

    #[test]
    fn preview_viewport_only_insets_content_by_the_authored_padding() {
        let mut host = watch();
        let bounds = |host: &Watch, id| {
            let rect = host
                .app
                .world
                .get::<mirui::ui::ComputedRect>(mounted(host, id).unwrap())
                .unwrap()
                .0;
            [rect.x, rect.y, rect.w, rect.h].map(Fixed::to_int)
        };
        show(&mut host, "controls.rs", "Run control");
        assert_eq!(bounds(&host, "action"), [12, 12, 204, 48]);
        show(&mut host, "lib.rs", "Pace Mini");
        assert_eq!(bounds(&host, "pocket"), [0, 0, 128, 128]);
        show(&mut host, "lib.rs", "Pace");
        assert_eq!(bounds(&host, "watch"), [0, 0, 348, 436]);
    }

    fn settle(host: &mut Watch) {
        for _ in 0..9 {
            host.step_frame_ms(40);
        }
    }

    fn tap_control(host: &mut Watch, id: &str) {
        let entity = mounted(host, id).unwrap_or_else(|| panic!("missing {id}"));
        let world = &host.app.world;
        assert!(!mirui::ui::branch::is_hidden_in_tree(world, entity), "{id}");
        let rect = world.get::<mirui::ui::ComputedRect>(entity).unwrap().0;
        let x = (rect.x + rect.w / 2).to_int();
        let y = (rect.y + rect.h / 2).to_int();
        tap(host, x, y);
        settle(host);
    }

    #[test]
    fn activity_is_reachable_on_every_device_and_in_both_watch_previews() {
        let mut host = watch();
        for name in ["Pace", "Pace Mini"] {
            show(&mut host, "lib.rs", name);
            for (w, h, split) in [
                (128, 128, false),
                (240, 240, false),
                (320, 240, true),
                (480, 160, true),
                (800, 480, true),
                (228, 72, true),
                (64, 64, false),
            ] {
                host.app.resize(w, h);
                settle(&mut host);
                if !split {
                    tap_control(&mut host, "history");
                }
                for i in 0..6 {
                    assert!(
                        mounted(&host, &format!("session-{i}")).is_some(),
                        "{name} {w}×{h}"
                    );
                }
                let dial = mounted(&host, "dial");
                tap_control(&mut host, "session-0");
                if split {
                    assert!(dial.is_some());
                    assert_eq!(mounted(&host, "dial"), dial);
                }
                visible(&host, "Riverside");
                tap_control(&mut host, "session-back");
                if !split {
                    tap_control(&mut host, "history-back");
                }
                visible(&host, "18:42");
                if !split {
                    tap_control(&mut host, "history");
                }
                tap_control(&mut host, "session-0");
                tap_control(&mut host, "use");
                visible(&host, "28m");
            }
        }
    }

    #[test]
    fn activity_keeps_the_selected_session_when_changing_watch_layout() {
        let mut host = watch();
        tap_control(&mut host, "history");
        host.app.resize(128, 128);
        settle(&mut host);
        tap_control(&mut host, "session-1");
        visible(&host, "Hill repeats");
        for (width, height) in [(240, 240), (348, 436), (320, 240), (128, 128)] {
            host.app.resize(width, height);
            settle(&mut host);
            assert!(mounted(&host, "use").is_some(), "{width}×{height}");
            assert!(
                collect_texts(&host.app.world, host.root)
                    .iter()
                    .any(|s| s.contains("41"))
            );
        }
        tap_control(&mut host, "use");
        visible(&host, "41m");
        visible(&host, "18:42");
    }

    #[test]
    fn activity_scrolls_to_the_last_session_on_small_and_split_screens() {
        use mirui::input::event::scroll::{ScrollBounds, ScrollOffset};
        let mut host = watch();
        for (w, h) in [(128, 128), (64, 64), (228, 72), (320, 240), (480, 160)] {
            host.app.resize(w, h);
            settle(&mut host);
            if mounted(&host, "history").is_some() {
                tap_control(&mut host, "history");
            }
            let list = mounted(&host, "sessions").unwrap();
            let rect = host
                .app
                .world
                .get::<mirui::ui::ComputedRect>(list)
                .unwrap()
                .0;
            for _ in 0..6 {
                host.app.send_input(InputEvent::Wheel {
                    dx: Fixed::ZERO,
                    dy: Fixed::from_int(-40),
                    x: rect.x + rect.w / 2,
                    y: rect.y + rect.h / 2,
                });
                host.step_frame_ms(16);
            }
            // Let the elastic scroll settle before tapping the last row.
            for _ in 0..90 {
                host.step_frame_ms(16);
            }
            let offset = host.app.world.get::<ScrollOffset>(list).unwrap().y;
            let last = mounted(&host, "session-5").unwrap();
            let row = host
                .app
                .world
                .get::<mirui::ui::ComputedRect>(last)
                .unwrap()
                .0;
            let bounds = host.app.world.get::<ScrollBounds>(list).unwrap();
            assert_eq!(bounds.content_height, row.y + row.h - rect.y, "{w}×{h}");
            let y = row.y - offset + row.h / 2;
            assert!(y >= rect.y && y < rect.y + rect.h, "{w}×{h}");
            tap(&mut host, (row.x + row.w / 2).to_int(), y.to_int());
            settle(&mut host);
            visible(&host, "Hill repeats");
            tap_control(&mut host, "use");
            visible(&host, "29m");
        }
    }

    #[test]
    fn landscape_keeps_the_live_dial_beside_the_active_panel() {
        let mut host = watch();
        for (width, height) in [(320, 240), (480, 160), (228, 72), (800, 480)] {
            host.app.resize(width, height);
            settle(&mut host);
            let dial = mounted(&host, "dial").unwrap();
            let rect = |host: &Watch, id| {
                let node = mounted(host, id).unwrap();
                host.app
                    .world
                    .get::<mirui::ui::ComputedRect>(node)
                    .unwrap()
                    .0
            };
            let left = rect(&host, "dial");
            let list = rect(&host, "sessions");
            assert!(left.x + left.w <= list.x);
            assert!(left.w >= i32::from(width) * 2 / 5);
            assert!(list.w >= i32::from(width) / 3);
            tap_control(&mut host, "action");
            tap_control(&mut host, "session-0");
            assert!(rect(&host, "use").x >= left.x + left.w);
            let elapsed = mounted(&host, "elapsed").unwrap();
            let before = collect_texts(&host.app.world, elapsed);
            for _ in 0..30 {
                host.step_frame_ms(50);
            }
            assert_ne!(collect_texts(&host.app.world, elapsed), before);
            tap_control(&mut host, "action");
            tap_control(&mut host, "tune");
            assert!(rect(&host, "goal").x >= left.x + left.w);
            tap_control(&mut host, "save");
            assert_eq!(mounted(&host, "dial"), Some(dial));
            assert!(mounted(&host, "sessions").is_some());
        }
    }

    #[test]
    fn resizing_the_watch_keeps_the_run_and_its_controls() {
        let mut host = watch();
        let resize = |host: &mut Watch, w, h| {
            host.app.resize(w, h);
            for _ in 0..4 {
                host.step_frame_ms(16);
            }
        };
        let check = |host: &Watch, id, w, h| {
            let e = mounted(host, id).unwrap_or_else(|| panic!("missing {id}"));
            let world = &host.app.world;
            assert!(!mirui::ui::branch::is_hidden_in_tree(world, e), "{id}");
            let bounds = world.get::<mirui::ui::ComputedRect>(e).unwrap().0;
            assert!(bounds.x >= 0 && bounds.y >= 0 && bounds.w > 0 && bounds.h > 0);
            assert!(
                bounds.x + bounds.w <= w && bounds.y + bounds.h <= h,
                "{id} {bounds:?}"
            );
        };
        for (w, h) in [
            (128, 128),
            (64, 64),
            (228, 72),
            (240, 240),
            (299, 436),
            (348, 391),
        ] {
            resize(&mut host, w, h);
            for id in ["elapsed", "action", "tune"] {
                check(&host, id, i32::from(w), i32::from(h));
            }
            resize(&mut host, 300, 392);
            for id in ["elapsed", "action", "settings"] {
                check(&host, id, 300, 392);
            }
        }
        resize(&mut host, 128, 128);
        tap(&mut host, 36, 108);
        resize(&mut host, 348, 436);
        visible(&host, "Pause");
        resize(&mut host, 64, 64);
        tap(&mut host, 48, 46);
        for _ in 0..20 {
            host.step_frame_ms(16);
        }
        for id in ["minutes", "goal", "save"] {
            check(&host, id, 64, 64);
        }
    }

    #[test]
    fn trackpad_scrolls_lists_and_undersized_previews_without_moving_the_watch() {
        use mirui::input::event::scroll::ScrollOffset;
        use mirui::ui::Parent;

        fn scroll(host: &mut Watch, dx: i32, dy: i32) {
            host.app.send_input(InputEvent::Wheel {
                dx: Fixed::from_int(dx),
                dy: Fixed::from_int(dy),
                x: Fixed::from_int(120),
                y: Fixed::from_int(154),
            });
            host.step_frame_ms(16);
        }

        fn offset(host: &Watch, id: &str) -> ScrollOffset {
            let world = &host.app.world;
            let mut entity = mounted(host, id).unwrap();
            loop {
                if let Some(offset) = world.get::<ScrollOffset>(entity) {
                    return *offset;
                }
                let Some(parent) = world.get::<Parent>(entity) else {
                    return ScrollOffset::default();
                };
                entity = parent.0;
            }
        }

        let mut host = watch();
        host.app.resize(381, 412);
        host.step_frame_ms(16);
        for (dx, dy) in [(48, 96), (-64, -80)] {
            scroll(&mut host, dx, dy);
            assert_eq!(offset(&host, "dial"), ScrollOffset::default());
        }

        navigate(&mut host, 310, 36, "run", "sessions", false);
        scroll(&mut host, 0, -48);
        assert!(offset(&host, "sessions").y > Fixed::ZERO);

        show(&mut host, "dashboard.rs", "Run");
        scroll(&mut host, 48, 96);
        assert_eq!(offset(&host, "dial"), ScrollOffset::default());
        host.app.resize(240, 240);
        host.step_frame_ms(16);
        scroll(&mut host, 24, -64);
        let moved = offset(&host, "dial");
        assert!(moved.x > Fixed::ZERO && moved.y > Fixed::ZERO);
        for _ in 0..30 {
            host.step_frame_ms(16);
        }
        host.app.resize(381, 412);
        host.step_frame_ms(16);
        assert_eq!(offset(&host, "dial"), ScrollOffset::default());
    }

    #[test]
    fn repeated_watch_resizes_keep_constructing_the_selected_page() {
        let mut host = watch();
        let counts = |host: &Watch| {
            host.app
                .world
                .resource::<VmRuntime>()
                .unwrap()
                .native_handle_counts()
        };
        let baseline = counts(&host);
        for change in 0..20 {
            let compact = change % 2 == 0;
            let width = if compact { 299 } else { 300 };
            host.app.resize(width, 392);
            for _ in 0..3 {
                host.step_frame_ms(16);
            }
            let control = if compact { "tune" } else { "settings" };
            assert!(
                mounted(&host, control).is_some(),
                "missing {control} after resize {change}"
            );
            assert_eq!(
                counts(&host),
                baseline,
                "capture leak after resize {change}"
            );
        }
    }

    #[test]
    fn resizing_within_a_watch_layout_preserves_the_page_and_its_controls() {
        let mut host = watch();
        for (width, height, control) in [(348, 436, "settings"), (240, 240, "tune")] {
            host.app.resize(width, height);
            host.step_frame_ms(16);
            let initial = mounted(&host, control).unwrap();
            for delta in 1..8 {
                host.app.resize(width + delta, height - delta);
                host.step_frame_ms(16);
                assert_eq!(mounted(&host, control), Some(initial), "{control}");
            }
        }
    }

    #[test]
    fn each_page_previews_in_its_own_file_without_redirecting_the_watch() {
        let mut host = watch();
        assert!(mounted(&host, "watch").is_some());
        show(&mut host, "controls.rs", "Run control");
        visible(&host, "Resume");
        tap(&mut host, 120, 36);
        visible(&host, "Pause");
        tap(&mut host, 120, 36);
        show(&mut host, "dashboard.rs", "Run");
        visible(&host, "OUTDOOR RUN");
        show(&mut host, "activity.rs", "Activity");
        visible(&host, "Hill repeats");
        for index in 0..6 {
            assert!(mounted(&host, &format!("session-{index}")).is_some());
        }
        show(&mut host, "activity.rs", "Session");
        visible(&host, "Set 41 min goal");
        show(&mut host, "tune.rs", "Tune");
        visible(&host, "25 min");
        show(&mut host, "compact.rs", "Goal");
        visible(&host, "25 min");
        show(&mut host, "lib.rs", "Pace");
        visible(&host, "OUTDOOR RUN");
        assert!(mounted(&host, "watch").is_some());
    }

    fn drawing<'a>(host: &'a Watch, id: &str) -> &'a [CanvasOp] {
        &host
            .app
            .world
            .get::<Canvas>(mounted(host, id).unwrap())
            .unwrap()
            .ops
    }

    #[test]
    fn compact_run_shows_the_live_metrics_and_moves_the_marker_with_the_goal() {
        let mut host = watch();
        show(&mut host, "lib.rs", "Pace Mini");
        for _ in 0..14 {
            host.step_frame_ms(50);
        }
        for text in ["OUTDOOR RUN", "18:42", "3.36 km", "139", "25m"] {
            visible(&host, text);
        }
        assert!(
            drawing(&host, "trace").is_empty(),
            "hidden waveform was drawn"
        );
        let marker = drawing(&host, "dial").last().cloned().unwrap();
        edit_field(&mut host, "Pace", "goal", "54");
        host.step_frame_ms(16);
        visible(&host, "54m");
        assert_ne!(drawing(&host, "dial").last(), Some(&marker));

        host.app.resize(296, 404);
        for _ in 0..3 {
            host.step_frame_ms(16);
        }
        assert!(!drawing(&host, "trace").is_empty());
    }

    #[test]
    fn round_watch_keeps_controls_inside_the_bezel() {
        let mut host = watch();
        host.app.resize(240, 240);
        settle(&mut host);
        let check = |host: &Watch, id: &str, radius| {
            let entity = mounted(host, id).unwrap();
            let rect = host
                .app
                .world
                .get::<mirui::ui::ComputedRect>(entity)
                .unwrap()
                .0;
            // The farthest point of a rounded corner is one radius
            // farther from the screen centre than the corner centre.
            let r = Fixed::from_int(radius);
            let edge = Fixed::from_int(120);
            let x = (rect.x + rect.w / 2 - edge).abs() + rect.w / 2 - r;
            let y = (rect.y + rect.h / 2 - edge).abs() + rect.h / 2 - r;
            assert!(x * x + y * y <= (edge - r) * (edge - r), "{id} {rect:?}");
        };
        for moving in [false, true] {
            check(&host, "action", if moving { 9 } else { 15 });
            check(&host, "tune", 15);
            tap_control(&mut host, "action");
        }
        tap_control(&mut host, "history");
        tap_control(&mut host, "session-1");
        check(&host, "use", 18);
        tap_control(&mut host, "use");
        tap_control(&mut host, "tune");
        check(&host, "save", 13);
    }

    #[test]
    fn board_and_round_watch_resize_without_displacing_the_clock_or_controls() {
        use mirui::ui::ComputedRect;
        let mut host = watch();
        let mut previous = None::<[Fixed; 2]>;
        let mut peak = Fixed::ZERO;
        let mut middle = Fixed::ZERO;
        for edge in (128..=240).chain((128..240).rev()) {
            host.app.resize(edge, edge);
            host.step_frame_ms(16);
            let positions = ["elapsed", "action"].map(|id| {
                let entity = mounted(&host, id).unwrap();
                host.app.world.get::<ComputedRect>(entity).unwrap().0.y
            });
            if let Some(last) = previous {
                for (before, after) in last.into_iter().zip(positions) {
                    assert!(
                        (after - before).abs() <= Fixed::from_int(3),
                        "{edge}px: {before:?} to {after:?}"
                    );
                }
            }
            previous = Some(positions);

            // Canvas systems see the completed layout on the following frame.
            if matches!(edge, 128 | 200 | 240) {
                host.step_frame_ms(16);
                let amplitude = drawing(&host, "trace")
                    .iter()
                    .filter_map(|op| match op {
                        CanvasOp::Line { y1, y2, .. } => Some(*y2 - *y1),
                        _ => None,
                    })
                    .max()
                    .unwrap_or(Fixed::ZERO);
                match edge {
                    128 => assert_eq!(amplitude, Fixed::ZERO),
                    240 => peak = amplitude,
                    _ if peak == Fixed::ZERO => middle = amplitude,
                    _ => assert_eq!(amplitude, middle),
                }
            }
        }
        assert!(Fixed::ZERO < middle && middle < peak);
        visible(&host, "18:42");
    }

    #[test]
    fn compact_dial_tracks_the_available_space_even_when_paused() {
        let mut host = watch();
        show(&mut host, "lib.rs", "Pace Mini");
        for (w, h) in [
            (128, 128),
            (296, 404),
            (240, 240),
            (120, 120),
            (96, 96),
            (228, 72),
            (64, 64),
            (128, 128),
        ] {
            host.app.resize(w, h);
            for _ in 0..15 {
                host.step_frame_ms(50);
            }
            let dial = mounted(&host, "dial").expect("compact run needs its dial");
            let rect = host
                .app
                .world
                .get::<mirui::ui::ComputedRect>(dial)
                .unwrap()
                .0;
            let (cx, cy) = (rect.w / 2, rect.h / 2);
            let radius = cx.min(cy);
            let ops = drawing(&host, "dial");
            let Some(CanvasOp::FillCircle {
                cx: x, cy: y, r, ..
            }) = ops.last()
            else {
                panic!("missing goal marker at {w} × {h}");
            };
            assert!(*r > 0 && *x >= *r && *x + *r <= rect.w && *y >= *r && *y + *r <= rect.h);
            let mut ticks = 0;
            for op in ops {
                if let CanvasOp::Line { x2, y2, .. } = op {
                    let dx = *x2 - cx;
                    let dy = *y2 - cy;
                    if h < 96 {
                        assert!(dy <= 0, "tick enters the controls at {w} × {h}");
                    }
                    let distance_squared = dx * dx + dy * dy;
                    assert!(
                        distance_squared <= radius * radius
                            && distance_squared >= radius * radius * 3 / 4,
                        "stale dial at {w} × {h}: {rect:?} {op:?}"
                    );
                    ticks += 1;
                }
            }
            assert_eq!(ticks, 36);
        }
    }

    #[test]
    fn instruments_follow_the_run_and_settle() {
        fn beat(host: &Watch) -> Fixed {
            host.app
                .world
                .get::<WidgetTransform>(mounted(host, "heart").unwrap())
                .unwrap()
                .0
                .m00
        }

        let mut host = watch();
        host.step_frame_ms(100);
        let early = drawing(&host, "dial").to_vec();
        assert!(matches!(early.last(), Some(CanvasOp::FillCircle { .. })));
        for _ in 0..12 {
            host.step_frame_ms(50);
        }
        let dial = drawing(&host, "dial");
        assert_ne!(early, dial);
        assert_eq!(
            early.last(),
            dial.last(),
            "the actual goal marker moved during the sweep"
        );

        tap(&mut host, 110, 380);
        let running = drawing(&host, "trace").to_vec();
        let pulse = beat(&host);
        host.step_frame_ms(100);
        assert_ne!(running, drawing(&host, "trace"));
        assert_ne!(pulse, beat(&host));
        tap(&mut host, 110, 380);
        let frozen = drawing(&host, "trace").to_vec();
        for _ in 0..12 {
            host.step_frame_ms(50);
        }
        assert_eq!(frozen, drawing(&host, "trace"));
        assert_eq!(beat(&host), Fixed::ONE);

        navigate(&mut host, 276, 47, "run", "sessions", false);
        navigate(&mut host, 160, 188, "sessions", "chart", false);
        let partial = drawing(&host, "chart").to_vec();
        assert_eq!(partial.len(), 30);
        for _ in 0..10 {
            host.step_frame_ms(50);
        }
        let full = drawing(&host, "chart").to_vec();
        assert_ne!(partial, full);
        host.step_frame_ms(50);
        assert_eq!(full, drawing(&host, "chart"));
    }

    fn action_size(host: &Watch) -> (Fixed, Fixed) {
        use mirui::ui::ComputedRect;
        let world = &host.app.world;
        let action = mounted(host, "action").unwrap();
        let width = world.get::<ComputedRect>(action).unwrap().0.w;
        let scale = world
            .get::<WidgetTransform>(action)
            .map_or(Fixed::ONE, |pose| pose.0.m00);
        (width, scale)
    }

    fn page_offset(host: &Watch, id: &str) -> (Fixed, Fixed) {
        use mirui::ui::Parent;
        let world = &host.app.world;
        let mut node = mounted(host, id).unwrap_or_else(|| panic!("missing {id}"));
        let mut offset = (Fixed::ZERO, Fixed::ZERO);
        loop {
            if let Some(pose) = world.get::<WidgetTransform>(node) {
                offset.0 += pose.0.tx;
                offset.1 += pose.0.ty;
            }
            let Some(parent) = world.get::<Parent>(node) else {
                return offset;
            };
            node = parent.0;
        }
    }

    fn navigate(host: &mut Watch, x: i32, y: i32, from: &str, to: &str, back: bool) {
        tap(host, x, y);
        host.step_frame_ms(48);
        let (outgoing, _) = page_offset(host, from);
        let (incoming, _) = page_offset(host, to);
        assert_eq!(outgoing > Fixed::ZERO, back, "{from} -> {to}");
        assert_eq!(incoming < Fixed::ZERO, back, "{from} -> {to}");
        for _ in 0..16 {
            host.step_frame_ms(16);
        }
        assert!(
            mounted(host, from).is_none(),
            "old page {from} was retained"
        );
        assert!(mounted(host, to).is_some());
    }

    fn compact_change(host: &mut Watch, x: i32, from: &str, to: &str, back: bool) {
        tap(host, x, 108);
        assert!(
            mounted(host, from).is_none(),
            "old page {from} was retained"
        );
        let (_, dy) = page_offset(host, to);
        assert!(
            if back {
                dy < Fixed::ZERO
            } else {
                dy > Fixed::ZERO
            },
            "{to} {dy:?}"
        );
        settle(host);
        assert_eq!(page_offset(host, to).1, Fixed::ZERO);
    }

    #[test]
    fn runs_a_session_and_shares_the_goal_with_the_small_watch() {
        let mut host = watch();
        visible(&host, "18:42");
        let (wide, _) = action_size(&host);
        let (kind, id, x, y) = (PointerKind::Touch, 0, 110.into(), 380.into());
        host.app.send_input(InputEvent::PointerDown {
            button: mirui::surface::PointerButton::Primary,
            kind,
            id,
            x,
            y,
        });
        for _ in 0..6 {
            host.step_frame_ms(16);
        }
        let (width, scale) = action_size(&host);
        assert_eq!(width, wide);
        assert!(scale < Fixed::ONE);
        host.app
            .send_input(InputEvent::PointerCancel { kind, id, x, y });
        for _ in 0..25 {
            host.step_frame_ms(16);
        }
        assert_eq!(action_size(&host), (wide, Fixed::ONE));
        visible(&host, "Resume");
        tap(&mut host, 110, 380);
        visible(&host, "Pause");
        let (intermediate, _) = action_size(&host);
        for _ in 0..20 {
            host.step_frame_ms(50);
        }
        visible(&host, "18:43");
        let (narrow, _) = action_size(&host);
        assert!(narrow < intermediate && intermediate < wide);
        tap(&mut host, 110, 380);
        for _ in 0..25 {
            host.step_frame_ms(16);
        }
        assert_eq!(action_size(&host), (wide, Fixed::ONE));
        navigate(&mut host, 276, 47, "run", "sessions", false);
        visible(&host, "Hill repeats");
        navigate(&mut host, 160, 188, "sessions", "chart", false);
        navigate(&mut host, 48, 50, "chart", "sessions", true);
        navigate(&mut host, 160, 188, "sessions", "chart", false);
        visible(&host, "Set 41 min goal");
        navigate(&mut host, 150, 380, "chart", "run", true);
        navigate(&mut host, 270, 380, "run", "duration", false);
        visible(&host, "41 min");
        tap(&mut host, 280, 147);
        visible(&host, "46 min");
        tap(&mut host, 275, 300);
        visible(&host, "8:20 /km");
        navigate(&mut host, 145, 380, "duration", "run", true);
        visible(&host, "RECOVERY");
        show(&mut host, "lib.rs", "Pace Mini");
        visible(&host, "46m");
        visible(&host, "RECOVERY");
        visible(&host, "3.36 km");
        assert!(mounted(&host, "tune").is_some());
        assert!(mounted(&host, "goal").is_none());
        let (wide, _) = action_size(&host);
        tap(&mut host, 36, 108);
        let (intermediate, _) = action_size(&host);
        for _ in 0..25 {
            host.step_frame_ms(16);
        }
        let (narrow, _) = action_size(&host);
        assert!(narrow < intermediate && intermediate < wide);
        compact_change(&mut host, 96, "play", "goal", false);
        visible(&host, "46 min");
        compact_change(&mut host, 64, "goal", "play", true);
    }
}

#[test]
fn preview_initializes_from_the_local_model_and_preserves_edits_on_reload() {
    let mut host = headless_host(156, 156, true).unwrap();
    let report = host.compile_and_reload(EXPLICIT_PREVIEW, BundleTheme::parse("minimal"), 0.0);
    assert!(report.ok, "{:?}", report.error);
    assert_eq!(report.previews.len(), 2);
    let values = collect_texts(&host.app.world, host.root);
    assert!(values.iter().any(|s| s == "7"), "{values:?}");
    assert!(host.select_preview(1));
    edit_field(&mut host, "LogLab", "value", "19");
    let changed = EXPLICIT_PREVIEW.replace("a + b", "a * b");
    let report = host.compile_and_reload(&changed, BundleTheme::parse("minimal"), 0.0);
    assert!(report.ok, "{:?}", report.error);
    assert_eq!(report.active_preview, Some(1));
    let values = collect_texts(&host.app.world, host.root);
    assert!(values.iter().any(|s| s == "19"), "{values:?}");

    let mut project = BTreeMap::from([("lib.rs".to_owned(), String::from("fn incomplete("))]);
    let report = host.run_project(&project, BundleTheme::Minimal, 0.0, true);
    assert!(!report.ok);
    assert_eq!(collect_texts(&host.app.world, host.root), values);
    project.insert("lib.rs".to_owned(), changed);
    for _ in 0..3 {
        let previous = host.active_module_id;
        let report = host.run_project(&project, BundleTheme::Minimal, 0.0, true);
        assert!(report.ok, "{:?}", report.error);
        assert!(!report.is_reload);
        assert_ne!(previous, host.active_module_id);
        assert_eq!(report.active_preview, Some(1));
        assert_eq!(collect_texts(&host.app.world, host.root), ["12"]);
    }
}

#[test]
fn failing_rebuilt_arm_shows_the_fault_then_releases_it_on_recovery() {
    let mut host = headless_host(348, 436, true).unwrap();
    let src = EXPLICIT_PREVIEW.replace(
        r#"Text("{}", ${ state.value() }) on Tap { state.step(); }"#,
        r#"Column {
                match $ state.value() {
                    7 => { Text("ready") }
                    8 => { walk 0..1000 with i { View } }
                    count => {
                        walk 0..count with i { Text("row", id: "repeated") }
                    }
                }
            }"#,
    );
    let report = host.compile_and_reload(&src, BundleTheme::Minimal, 0.0);
    assert!(report.ok, "{:?}", report.error);
    assert_eq!(collect_texts(&host.app.world, host.root), ["ready"]);
    edit_field(&mut host, "LogLab", "value", "8");
    let fault = collect_texts(&host.app.world, host.root);
    assert!(
        fault.iter().any(|s| s.contains("fuel budget exhausted")),
        "{fault:?}"
    );
    edit_field(&mut host, "LogLab", "value", "2");
    let fault = collect_texts(&host.app.world, host.root);
    assert!(
        fault.iter().any(|s| s.contains("DuplicateWidgetId")),
        "{fault:?}"
    );
    assert!(!fault.iter().any(|s| s == "row"));
    edit_field(&mut host, "LogLab", "value", "1");
    assert_eq!(collect_texts(&host.app.world, host.root), ["row"]);
    edit_field(&mut host, "LogLab", "value", "7");
    assert_eq!(collect_texts(&host.app.world, host.root), ["ready"]);
}

#[test]
fn preview_variants_live_model_xray_and_matrix_tiles_work_end_to_end() {
    let mut host = headless_host(440, 260, true).unwrap();
    let initial = host.initial_report().clone();
    assert_eq!(initial.previews.len(), 3);
    assert_eq!(initial.previews[0].name, "HUD · Default");
    assert!(initial.disasm.contains("hud_preview"));
    assert!(!initial.mirx_assets.is_empty());

    // API catalog generated from Mirui::description()
    let catalog = api_catalog_json();
    assert!(catalog.contains("\"Text\""));
    for (owner, event) in [
        ("Slider", "SliderValueChanged"),
        ("TextInput", "TextEditingChanged"),
        ("LazyList", "CreateCell"),
    ] {
        let entry = catalog
            .split_once(&format!("\"name\":\"{owner}\""))
            .unwrap()
            .1
            .split_once("]}")
            .unwrap()
            .0;
        assert!(entry.contains(event), "{owner} {entry}");
    }
    assert!(catalog.contains("\"ColorToken\""));
    assert!(catalog.contains("\"Primary\""));
    for icon in mirui::schema::icon::IconId::ALL {
        assert!(catalog.contains(icon.const_name()));
    }

    // Layout X-Ray JSON contains mounted widget ids & rects
    let layout = host.layout_tree_json();
    assert!(layout.contains("\"hud\""), "layout: {layout}");

    // Live Model state inspection & live field mutation (must notify reactive UI!)
    let state_before = host.model_state_json();
    assert!(state_before.contains("\"rpm\""), "state: {state_before}");
    assert!(state_before.contains("\"4800\""), "state: {state_before}");
    edit_field(&mut host, "Telemetry", "rpm", "7200");
    let state_after = host.model_state_json();
    assert!(state_after.contains("\"7200\""), "state: {state_after}");
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "7200"),
        "set_model_field must propagate reactively to live UI Text"
    );

    // Switching preview variant updates theme while preserving live rpm = 7200
    assert!(host.select_preview(2)); // Daylight · Light
    assert_eq!(host.app.theme().id().as_str(), "light");
    assert!(host.model_state_json().contains("\"7200\""));

    // Multi-variant matrix tile rendering produces valid RGBA8888 frames
    let (w, h, rgba) = render_preview_variant_rgba(
        host.last_mirx_bytes(),
        1,
        host.app.theme().clone(),
        &host.active_extensions,
    )
    .unwrap();
    assert_eq!((w, h), (240, 240));
    assert_eq!(rgba.len(), 240 * 240 * 4);

    // Live Theme ColorToken inspection, live override injection, custom token injection & reset
    let palette_before = host.active_theme_palette_json();
    assert!(palette_before.contains("\"Primary\""), "{palette_before}");
    assert!(host.set_theme_token("Primary", 255, 64, 128, 255));
    assert_eq!(
        host.app.theme().resolve(ColorToken::Primary),
        Color::rgba(255, 64, 128, 255)
    );
    let palette_over = host.active_theme_palette_json();
    assert!(palette_over.contains("\"#ff4080\""), "{palette_over}");
    assert!(palette_over.contains("\"overridden\":true"));
    assert!(host.set_theme_token("accent_glow", 0, 220, 180, 255));
    assert!(host.active_theme_palette_json().contains("\"accent_glow\""));
    assert!(host.reset_theme_tokens());
    assert_ne!(
        host.app.theme().resolve(ColorToken::Primary),
        Color::rgba(255, 64, 128, 255)
    );

    // Motion time controls: pause + single-frame +16ms step
    host.set_paused(true);
    host.set_time_scale(0.25);
    assert!(!host.step_frame_ms(16));
    let stats = host.frame_stats_json();
    assert!(stats.contains("\"paused\":true"));

    // Pure #[preview]-only module (without `panel`) compiles and mounts cleanly
    let preview_only = r#"
            use mirui::prelude::*;
            use mirui::ui::widgets::Text;

            #[preview(name = "Solo", size = (200, 120), theme = "dark")]
            pub fn solo_card() -> Entity {
                ui! { Column (id: "solo") { Text ("Solo Preview") } }
            }
        "#;
    let rep = host.compile_and_reload(preview_only, BundleTheme::Minimal, 1.0);
    assert!(rep.ok, "preview-only failed: {:?}", rep.error);
    assert_eq!(rep.previews.len(), 1);
    assert_eq!(rep.active_target, "playground::solo_card");
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "Solo Preview")
    );

    // Module without #[preview] (even with `#[compose(export)] pub fn panel`) is rejected
    let no_preview = r#"
            use mirui::prelude::*;
            use mirui::ui::widgets::Text;

            #[compose(export)]
            pub fn panel() -> Entity {
                ui! { Text ("No Preview") }
            }
        "#;
    let err_rep = host.compile_and_reload(no_preview, BundleTheme::Minimal, 1.0);
    assert!(!err_rep.ok);
    assert_eq!(err_rep.diagnostics[0].code, "PREVIEW");
}

#[test]
fn multifile_flight_pid_compiles_assets_rs_and_per_file_previews() {
    use mirui::ui::widgets::Canvas;

    let mut host = headless_host(640, 420, true).unwrap();
    host.app.add_resource(MonoClock::manual(0));

    let files: BTreeMap<String, String> = presets::FLIGHT_PID_FILES
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let report = host.compile_and_reload_project(&files, BundleTheme::Flight, 0.0);
    assert!(
        report.ok,
        "multi-file flight_pid failed: {:?}\ndiags={:?}",
        report.error, report.diagnostics
    );

    // Generated `assets.rs` driven by `mirvm.toml` `[assets.ext.jet]`
    let assets_rs = report
        .assets_rs
        .as_deref()
        .expect("mirvm.toml should emit generated assets.rs");
    assert!(
        assets_rs.contains("pub const JET: &str = \"jet\";"),
        "unexpected assets.rs:\n{assets_rs}"
    );
    assert!(
        report
            .mirx_assets
            .iter()
            .any(|a| a.kind == "sprite-stack" && a.name == "jet"),
        "mirx_assets should include ext sprite-stack `jet`: {:?}",
        report.mirx_assets
    );

    // Verify all 7 SwiftUI-style per-file previews & exact `source_file` mapping
    let preview_pairs: Vec<(&str, &str)> = report
        .previews
        .iter()
        .map(|p| (p.source_file.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(
        preview_pairs.len(),
        7,
        "expected 7 per-file previews across lib.rs / terrain.rs / scope.rs, got {preview_pairs:?}"
    );
    assert!(preview_pairs.contains(&("lib.rs", "GCS · Wide")));
    assert!(preview_pairs.contains(&("lib.rs", "Cockpit · Daylight")));
    assert!(preview_pairs.contains(&("lib.rs", "Handheld · Compact")));
    assert!(preview_pairs.contains(&("terrain.rs", "Canyon Chase")));
    assert!(preview_pairs.contains(&("terrain.rs", "Overhead Map")));
    assert!(preview_pairs.contains(&("scope.rs", "Roll Scope · Dark")));
    assert!(preview_pairs.contains(&("scope.rs", "Roll Scope · Light")));

    // Default preview mounts 1 StackViewport + 1 PID Canvas
    host.app
        .world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(100);
    host.app.step();
    assert_eq!(
        host.app
            .world
            .query::<mirui_sprite_stack::StackViewport>()
            .iter()
            .count(),
        1
    );
    let total_ops: usize = host
        .app
        .world
        .query::<Canvas>()
        .iter()
        .map(|(_, c)| c.ops.len())
        .sum();
    assert!(
        total_ops >= 15,
        "expected PID curve canvas ops >= 15, got {total_ops}"
    );

    // Switch to `terrain.rs` per-file preview (`Canyon Chase`) -> 0 ms preview swap, mounts StackViewport
    let chase_idx = report
        .previews
        .iter()
        .position(|p| p.source_file == "terrain.rs" && p.name == "Canyon Chase")
        .unwrap();
    assert!(host.select_preview(chase_idx));
    assert!(
        host.app.world.find_by_id("flight_viewport").is_some(),
        "Canyon Chase preview must mount #flight_viewport cleanly without IdMap collision"
    );
    host.app
        .world
        .resource_mut::<MonoClock>()
        .unwrap()
        .advance_ms(32);
    host.app.step();
    assert_eq!(
        host.app
            .world
            .query::<mirui_sprite_stack::StackViewport>()
            .iter()
            .count(),
        1
    );

    // Switch to `scope.rs` per-file preview (`Roll Scope · Light`) -> switches theme to light & mounts Canvas
    let scope_idx = report
        .previews
        .iter()
        .position(|p| p.source_file == "scope.rs" && p.name == "Roll Scope · Light")
        .unwrap();
    assert!(host.select_preview(scope_idx));
    assert_eq!(host.app.theme().id().as_str(), "light");
    let scope = host.app.world.find_by_id("pid_scope").unwrap();
    for (width, height) in [(320, 200), (64, 64), (228, 72), (128, 128), (640, 420)] {
        host.app.resize(width, height);
        for _ in 0..3 {
            host.step_frame_ms(16);
        }
        let ops = host.app.world.get::<Canvas>(scope).unwrap().ops.len();
        assert!(
            ops >= 15,
            "missing PID curve at {width}x{height}, got {ops} drawing commands"
        );
    }

    // Switch back to `lib.rs` full console (`GCS · Wide`) -> restores full dual-pane HUD cleanly
    let gcs_idx = report
        .previews
        .iter()
        .position(|p| p.source_file == "lib.rs" && p.name == "GCS · Wide")
        .unwrap();
    assert!(host.select_preview(gcs_idx));
    assert!(host.app.world.find_by_id("flight_deck").is_some());
    assert!(host.app.world.find_by_id("flight_viewport").is_some());
    assert!(host.app.world.find_by_id("pid_scope").is_some());

    for (w, h) in [(128, 128), (320, 260), (480, 160), (540, 320)] {
        host.app.resize(w, h);
        for _ in 0..3 {
            host.step_frame_ms(16);
        }
        let world = &host.app.world;
        for id in ["flight_viewport", "kp_slider", "kd_slider"] {
            let entity = world.find_by_id(id).unwrap();
            assert!(!mirui::ui::branch::is_hidden_in_tree(world, entity));
            let rect = world.get::<mirui::ui::ComputedRect>(entity).unwrap().0;
            assert!(
                rect.w > 0
                    && rect.h > 0
                    && rect.x >= 0
                    && rect.y >= 0
                    && rect.x + rect.w <= i32::from(w)
                    && rect.y + rect.h <= i32::from(h),
                "{id} at {w}x{h}: {rect:?}"
            );
        }
    }

    // Inspect built-in `assets/jet.mirx` dynamically via mirx::Reader (no hardcoded prose!)
    let inspected = host.inspect_project_asset_json("assets/jet.mirx");
    assert!(
        inspected.contains("\"valid\":true")
            && inspected.contains("\"detected_kind\":\"sprite-stack\"")
            && inspected.contains("\"tag\":\"SSTK\"")
            && inspected.contains("\"tag\":\"IMAGE\""),
        "expected dynamic .mirx chunk inspection, got: {inspected}"
    );
    let (pw, ph, rgba) = host
        .render_project_asset_preview("assets/jet.mirx")
        .expect("SpriteStack asset preview thumbnail");
    assert_eq!((pw, ph), (160, 120));
    assert_eq!(rgba.len(), 160 * 120 * 4);

    // Upload a custom binary asset path (`assets/wingman.mirx`) and reference it in mirvm.toml
    host.put_virtual_asset("assets/wingman.mirx", JET_MIRX.to_vec())
        .expect("put virtual asset");
    let mut custom_files = files.clone();
    custom_files.insert(
        "mirvm.toml".into(),
        files["mirvm.toml"].replace("assets/jet.mirx", "assets/wingman.mirx"),
    );
    let custom_rep = host.compile_and_reload_project(&custom_files, BundleTheme::Flight, 0.0);
    assert!(
        custom_rep.ok,
        "uploaded custom .mirx asset must bundle cleanly: {:?}",
        custom_rep.error
    );
    assert!(
        custom_rep
            .mirx_assets
            .iter()
            .any(|a| a.name == "jet" && a.detail.contains("assets/wingman.mirx")),
        "expected custom asset path in mirx_assets: {:?}",
        custom_rep.mirx_assets
    );
}

#[test]
fn model_tree_json_and_edit_model_support_all_nested_types_and_collections() {
    const ALL_TYPES_SRC: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::{Text, TextDocument};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Boost(i32),
}

#[model]
pub struct SubCfg {
    #[observe]
    pub label: String,
}

#[model]
impl SubCfg {
    pub fn new() -> Self {
        Self { label: String::from("sub") }
    }
}

#[model]
pub struct RowItem {
    #[observe]
    pub title: String,
}

#[model]
impl RowItem {
    pub fn new() -> Self {
        Self { title: String::from("row-0") }
    }
}

#[model(export)]
pub struct StudioState {
    #[observe]
    pub pilot: String,
    #[observe]
    pub tint: Color,
    #[observe]
    pub maybe_rpm: Option<i32>,
    #[observe]
    pub mode: Mode,
    #[observe]
    pub pos: Pair,
    #[observe]
    pub samples: Vec<i32>,
    pub notes: model!(owned TextDocument),
    pub sub: model!(owned SubCfg),
    pub rows: model!(owned ModelList<RowItem>),
    pub peers: model!(owned ModelMap<String, RowItem>),
    pub tags: model!(owned ModelSet<String>),
}

#[model]
impl StudioState {
    pub fn new() -> Self {
        let mut doc = TextDocument::new();
        let _ = doc.set_capacity(64);
        let _ = doc.set_text("hello");
        Self {
            pilot: String::from("Ada"),
            tint: Color::rgba(0x12, 0x34, 0x56, 0x80),
            maybe_rpm: None,
            mode: Mode::Idle,
            pos: Pair { x: 10, y: 20 },
            samples: vec![1, 2],
            notes: doc.into(),
            sub: SubCfg::new().into(),
            rows: ModelList::new().into(),
            peers: ModelMap::new().into(),
            tags: ModelSet::new().into(),
        }
    }
}

#[preview(name = "All", size = (240, 180), theme = "dark")]
pub fn preview_all(s: model!(StudioState)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL) {
            Text ("{}", ${ s.pilot().clone() })
            Text ("{},{}", ${ s.pos().x }, ${ s.pos().y })
            Text ("rows:{}", ${ s.rows().len() })
            Text ("tags:{}", ${ s.tags().len() })
        }
    }
}
"#;

    let mut host = headless_host(240, 180, true).unwrap();
    let rep = host.compile_and_reload(ALL_TYPES_SRC, BundleTheme::Minimal, 0.0);
    assert!(rep.ok, "compile error: {:?}", rep.error);

    let tree_before = host.model_tree_json();
    // Only root singleton `StudioState` appears at top level (no phantom `RowItem` card!)
    assert!(
        tree_before.contains("\"name\":\"StudioState\""),
        "{tree_before}"
    );
    assert!(
        !tree_before
            .contains("\"slot\":2,\"generation\":0,\"exported\":false,\"name\":\"RowItem\""),
        "item-only RowItem must not leak as a root node: {tree_before}"
    );
    // Color LE RGBA check: #12345680, NOT #80563412!
    assert!(
        tree_before.contains("\"hex8\":\"#12345680\""),
        "{tree_before}"
    );
    assert!(
        tree_before.contains("\"tag\":\"text_document\""),
        "{tree_before}"
    );

    let root_slot = host
        .app
        .inspect_models(host.active_module_id.unwrap())
        .into_iter()
        .find(|n| n.name == "StudioState")
        .unwrap()
        .slot
        .0;

    // 1. String edit updates live UI Text
    assert!(host.edit_model(root_slot, -1, "f:0", "string", "Grace Hopper"));
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "Grace Hopper")
    );

    // 2. Color edit (#ff4080cc)
    assert!(host.edit_model(root_slot, -1, "f:1", "color", "#ff4080cc"));

    // 3. Option None -> Some -> edit inner payload
    assert!(host.edit_model(root_slot, -1, "f:2", "option_some", "true"));
    assert!(host.edit_model(root_slot, -1, "f:2/opt", "signed", "6500"));

    // 4. Enum Idle -> Boost(0) -> edit payload
    assert!(host.edit_model(root_slot, -1, "f:3", "enum_variant", "1"));
    assert!(host.edit_model(root_slot, -1, "f:3/var:0", "signed", "99"));

    // 5. Nested struct field edit updates live UI Text
    assert!(host.edit_model(root_slot, -1, "f:4/s:1", "signed", "77"));
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "10,77")
    );

    // 6. Vec push / edit / remove
    assert!(host.edit_model(root_slot, -1, "f:5", "vec_push", ""));
    assert!(host.edit_model(root_slot, -1, "f:5/v:2", "signed", "42"));

    // 7. TextDocument live edit
    assert!(host.edit_model(root_slot, -1, "f:6", "string", "updated doc"));

    // 8. ModelList / ModelMap / ModelSet add & remove
    assert!(host.edit_model(root_slot, -1, "c:1", "col_push", ""));
    assert!(host.edit_model(root_slot, -1, "c:2", "col_push_key", "peer-a"));
    assert!(host.edit_model(root_slot, -1, "c:3", "col_push_key", "vip"));
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "rows:1")
    );
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "tags:1")
    );

    let tree_after = host.model_tree_json();
    assert!(tree_after.contains("\"Grace Hopper\""), "{tree_after}");
    assert!(tree_after.contains("\"#ff4080cc\""), "{tree_after}");
    assert!(tree_after.contains("\"6500\""), "{tree_after}");
    assert!(
        tree_after.contains("\"variant_name\":\"Boost\""),
        "{tree_after}"
    );
    assert!(tree_after.contains("\"updated doc\""), "{tree_after}");
    assert!(tree_after.contains("\"peer-a\""), "{tree_after}");
    assert!(tree_after.contains("\"vip\""), "{tree_after}");

    // Remove list item 0
    assert!(host.edit_model(root_slot, -1, "c:1", "col_remove_idx", "0"));
    assert!(
        collect_texts(&host.app.world, host.root)
            .iter()
            .any(|t| t == "rows:0")
    );
}

#[test]
fn restart_project_isolates_theme_catalog_and_active_theme_across_projects() {
    let mut host = headless_host(360, 260, true).expect("boot host");

    // 1. Switch into Nearby Handheld: its system registers and activates `forest`.
    let nearby_files = BTreeMap::from([(String::from("lib.rs"), presets::NEARBY.to_owned())]);
    let r_nearby = host.restart_project(&nearby_files, BundleTheme::Nearby, 0.0);
    assert!(r_nearby.ok, "nearby failed: {:?}", r_nearby.error);
    assert_eq!(host.app.theme().id().as_str(), "forest");
    assert!(host.app.themes().get("forest").is_some());

    // Inject a custom token override on top of Nearby to verify overrides also clear.
    assert!(host.set_theme_token("Primary", 255, 0, 128, 255));
    assert!(
        host.active_theme_palette_json()
            .contains("\"overridden\":true")
    );

    // 2. Switch to Chimes (whose #[preview] omits `theme = ...`) with studio dark = true.
    //    Nearby's `theme_nearby` system must NOT fire and re-apply `forest`,
    //    `ThemeCatalog` must drop `forest`, and `token_overrides` must be cleared.
    host.prepare_project_switch(true);
    let chimes_files = BTreeMap::from([(String::from("lib.rs"), presets::CHIMES.to_owned())]);
    let r_chimes = host.restart_project(&chimes_files, BundleTheme::Minimal, 0.0);
    assert!(r_chimes.ok, "chimes failed: {:?}", r_chimes.error);
    assert_eq!(host.app.theme().id().as_str(), "dark");
    assert_eq!(
        host.app.theme().resolve(ColorToken::Surface),
        palette::studio(true).resolve(ColorToken::Surface)
    );
    assert!(
        host.app.themes().get("forest").is_none(),
        "stale custom theme from previous project must be evicted from ThemeCatalog"
    );
    assert_eq!(host.app.themes().len(), 2);
    let pal_chimes = host.active_theme_palette_json();
    assert!(!pal_chimes.contains("\"forest\""), "{pal_chimes}");
    assert!(!pal_chimes.contains("\"overridden\":true"), "{pal_chimes}");

    // 3. Switch to Telemetry HUD and select Daylight · Light (preview index 2).
    host.prepare_project_switch(true);
    let tele_files = BTreeMap::from([(String::from("lib.rs"), presets::TELEMETRY_HUD.to_owned())]);
    let r_tele = host.restart_project(&tele_files, BundleTheme::Telemetry, 0.0);
    assert!(r_tele.ok, "telemetry failed: {:?}", r_tele.error);
    assert!(host.select_preview(2));
    assert_eq!(host.app.theme().id().as_str(), "light");

    // 4. Switch to Chimes again with studio dark = true: must NOT inherit Telemetry's Light
    //    theme or active preview index 2.
    host.prepare_project_switch(true);
    let r_chimes_2 = host.restart_project(&chimes_files, BundleTheme::Minimal, 0.0);
    assert!(r_chimes_2.ok, "chimes 2 failed: {:?}", r_chimes_2.error);
    assert_eq!(r_chimes_2.active_preview, Some(0));
    assert_eq!(host.app.theme().id().as_str(), "dark");

    // 5. Switch to Chimes with studio dark = false (Light Studio polarity):
    //    preview without explicit `theme` must follow studio light polarity.
    host.prepare_project_switch(false);
    let r_chimes_light = host.restart_project(&chimes_files, BundleTheme::Minimal, 0.0);
    assert!(r_chimes_light.ok);
    assert_eq!(host.app.theme().id().as_str(), "light");
    assert_eq!(
        host.app.theme().resolve(ColorToken::Surface),
        palette::studio(false).resolve(ColorToken::Surface)
    );

    // 6. Switch from Light Chimes to Glass & 3D Theme (preview 0 declares `theme = "dark"`):
    //    explicit preview theme must win over studio light polarity.
    host.prepare_project_switch(false);
    let glass_files = BTreeMap::from([(String::from("lib.rs"), presets::GLASS_THEME.to_owned())]);
    let r_glass = host.restart_project(&glass_files, BundleTheme::Minimal, 0.0);
    assert!(r_glass.ok, "glass failed: {:?}", r_glass.error);
    assert_eq!(host.app.theme().id().as_str(), "dark");
}

mod test_ext_board {
    use mirui::prelude::*;

    #[model(export, namespace = "board_hub")]
    pub struct PanelState {
        #[observe]
        pub brightness: u8,
        #[observe]
        pub title: String,
    }

    #[model]
    impl PanelState {
        pub fn set_brightness(&mut self, value: u8) {
            self.brightness = value;
        }
        pub fn set_title(&mut self, value: String) {
            self.title = value;
        }
    }

    #[model(export, singleton, namespace = "board_hub")]
    pub struct BoardHub {
        #[observe]
        pub muted: bool,
        pub panel: model!(owned PanelState),
    }

    #[model]
    impl BoardHub {
        pub fn toggle_muted(&mut self) {
            self.muted = !self.muted;
        }
    }

    mirui::native_manifest! {
        pub BoardHubApi;
        namespace = "board_hub";
        version = 1;
        models: [PanelState, BoardHub];
    }
}

#[test]
fn stateful_mrapi_stub_opt_in_state_panel_cache_and_clean_removal() {
    use mirui::api::{NativeApi, wire};
    use mirui::surface::InputEvent;
    use mirui::ui::ComputedRect;

    let mrapi_bytes = wire::encode(test_ext_board::BoardHubApi::description());

    // 1. Deduplicated cache returns identical `'static` pointer and rejects tampered bytes.
    let d1 = decode_extension_cached(&mrapi_bytes).expect("decode 1");
    let d2 = decode_extension_cached(&mrapi_bytes).expect("decode 2");
    assert!(core::ptr::eq(d1, d2));
    let mut tampered = mrapi_bytes.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    assert!(decode_extension_cached(&tampered).is_err());

    // 2. VirtualManifest parses single-line and multi-line `[module].extensions`.
    let parsed = project::VirtualManifest::parse(
        r#"
        [module]
        entry = "lib.rs"
        extensions = [
            "extensions/board_hub.mrapi",
        ]
        "#,
    )
    .expect("parse manifest");
    assert_eq!(parsed.extensions, vec!["extensions/board_hub.mrapi"]);

    let mut host = headless_host(320, 240, true).expect("boot host");
    let summary = host
        .put_extension_api("extensions/board_hub.mrapi", mrapi_bytes.clone())
        .expect("register mrapi");
    assert!(summary.contains("\"namespace\":\"board_hub\""), "{summary}");
    assert!(summary.contains("\"singleton\":true"), "{summary}");

    // Dynamic completion catalog includes loaded extension models/methods.
    let catalog = host.active_api_catalog_json();
    assert!(catalog.contains("\"namespace\":\"board_hub\""), "{catalog}");
    assert!(catalog.contains("\"BoardHub\""), "{catalog}");
    assert!(catalog.contains("\"set_brightness\""), "{catalog}");

    // 3. Opt-in invariant: loading a module that does NOT bind `BoardHub` must NOT
    //    expose `BoardHub` in `model_tree_json()` even though `board_hub.mrapi` is present!
    let unrelated = BTreeMap::from([
        (
            String::from("mirvm.toml"),
            String::from(
                "[module]\nentry = \"lib.rs\"\nextensions = [\"extensions/board_hub.mrapi\"]\n",
            ),
        ),
        (
            String::from("lib.rs"),
            String::from(
                r#"
                use mirui::prelude::*;
                #[preview(name = "Plain", size = (200, 120))]
                pub fn plain() -> Entity {
                    ui! { Text("No ext bound") }
                }
                "#,
            ),
        ),
    ]);
    let r_plain = host.restart_project(&unrelated, BundleTheme::Minimal, 0.0);
    assert!(r_plain.ok, "plain failed: {:?}", r_plain.error);
    let plain_tree = host.model_tree_json();
    assert!(
        !plain_tree.contains("BoardHub") && !plain_tree.contains("PanelState"),
        "unreferenced host model must stay hidden: {plain_tree}"
    );

    // 4. Module binding `model!(BoardHub)` sees reactive stateful stubs & opt-in State panel!
    let bound = BTreeMap::from([
        (
            String::from("mirvm.toml"),
            String::from(
                "[module]\nentry = \"lib.rs\"\nextensions = [\"extensions/board_hub.mrapi\"]\n",
            ),
        ),
        (
            String::from("lib.rs"),
            String::from(
                r#"
                use mirui::prelude::*;
                use board_hub::BoardHub;

                #[preview(name = "Hub", size = (240, 160))]
                pub fn hub_view(dev: model!(BoardHub)) -> Entity {
                    ui! {
                        Column (width: Dimension::FULL, height: Dimension::FULL) {
                            Text (text: $ format!("br={} muted={} title={}", dev.panel().brightness(), dev.muted(), dev.panel().title()))
                            Button (id: "boost", "Boost") on Tap {
                                dev.toggle_muted();
                                dev.panel().set_brightness(180);
                            }
                        }
                    }
                }
                "#,
            ),
        ),
    ]);
    let r_bound = host.restart_project(&bound, BundleTheme::Minimal, 0.0);
    assert!(r_bound.ok, "bound failed: {:?}", r_bound.error);
    let texts_init = collect_texts(&host.app.world, host.root);
    assert!(
        texts_init.iter().any(|t| t == "br=0 muted=false title="),
        "{texts_init:?}"
    );

    // Trigger inline button click -> stateful stub mutates Signals & repaints reactively!
    let btn = host.app.world.find_by_id("boost").unwrap();
    let rect = host.app.world.get::<ComputedRect>(btn).unwrap().0;
    let cx = rect.x + rect.w / Fixed::from_int(2);
    let cy = rect.y + rect.h / Fixed::from_int(2);
    host.app.send_input(InputEvent::PointerDown {
        button: mirui::surface::PointerButton::Primary,
        kind: PointerKind::Mouse,
        id: 0,
        x: cx,
        y: cy,
    });
    host.app.step();
    host.app.send_input(InputEvent::PointerUp {
        button: mirui::surface::PointerButton::Primary,
        kind: PointerKind::Mouse,
        id: 0,
        x: cx,
        y: cy,
    });
    host.app.step();
    let texts_clicked = collect_texts(&host.app.world, host.root);
    assert!(
        texts_clicked
            .iter()
            .any(|t| t == "br=180 muted=true title="),
        "{texts_clicked:?}"
    );

    // Opt-in State panel exposes BoardHub + nested PanelState and edits update UI live!
    let bound_tree = host.model_tree_json();
    assert!(bound_tree.contains("\"name\":\"BoardHub\""), "{bound_tree}");
    assert!(
        bound_tree.contains("\"name\":\"PanelState\""),
        "{bound_tree}"
    );

    let roots = host.app.inspect_models(host.active_module_id.unwrap());
    let board_node = roots.iter().find(|n| n.name == "BoardHub").unwrap();
    let panel_node = board_node
        .children
        .iter()
        .find_map(|c| match c {
            mirvm::inspect::InspectedChild::Model {
                field_name, node, ..
            } if field_name == "panel" => Some(node.as_ref()),
            _ => None,
        })
        .expect("nested owned child PanelState");

    assert!(host.edit_model(panel_node.slot.0, 1, "f:0", "unsigned", "245"));
    assert!(host.edit_model(panel_node.slot.0, 1, "f:1", "string", "OLED"));
    let texts_edited = collect_texts(&host.app.world, host.root);
    assert!(
        texts_edited
            .iter()
            .any(|t| t == "br=245 muted=true title=OLED"),
        "{texts_edited:?}"
    );

    // Dynamic catalog emits structured {name, ty, owned_child} fields for CodeMirror chains,
    // and matrix variant tile rendering succeeds with active .mrapi extensions!
    let catalog_json = host.active_api_catalog_json();
    assert!(
        catalog_json.contains("\"name\":\"panel\",\"ty\":\"PanelState\",\"owned_child\":true"),
        "{catalog_json}"
    );
    assert!(
        catalog_json.contains("\"name\":\"brightness\",\"ty\":\"u8\",\"owned_child\":false"),
        "{catalog_json}"
    );
    let (tw, th, trgba) = render_preview_variant_rgba(
        host.last_mirx_bytes(),
        0,
        host.app.theme().clone(),
        &host.active_extensions,
    )
    .expect("matrix tile render with active .mrapi extension");
    assert_eq!((tw, th), (240, 160));
    assert_eq!(trgba.len(), 240 * 160 * 4);

    // 5. Removing extension & switching project cleanly evicts dynamic API from VmRuntime & catalog.
    assert!(host.remove_extension_api("extensions/board_hub.mrapi"));
    assert!(!host.active_api_catalog_json().contains("BoardHub"));
    let plain_no_ext = BTreeMap::from([(
        String::from("lib.rs"),
        String::from(
            r#"
            use mirui::prelude::*;
            #[preview(name = "Clean", size = (200, 120))]
            pub fn clean() -> Entity { ui! { Text("Clean") } }
            "#,
        ),
    )]);
    let r_clean = host.restart_project(&plain_no_ext, BundleTheme::Minimal, 0.0);
    assert!(r_clean.ok, "clean switch failed: {:?}", r_clean.error);
    assert!(
        host.app
            .world
            .resource::<VmRuntime>()
            .unwrap()
            .registry
            .natives()
            .dependency("board_hub")
            .is_none(),
        "removed extension namespace must not linger in NativeRegistry"
    );
}

fn minimal_valid_ttf_bytes() -> Vec<u8> {
    fn table_checksum(data: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in data.chunks(4) {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(b));
        }
        sum
    }

    // 2 glyphs: 0 (.notdef empty), 1 ('A' simple triangle outline).
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // major/minor
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes()); // magic
    head[18..20].copy_from_slice(&1000u16.to_be_bytes()); // unitsPerEm
    head[40..42].copy_from_slice(&700i16.to_be_bytes()); // xMax
    head[42..44].copy_from_slice(&800i16.to_be_bytes()); // yMax
    head[50..52].copy_from_slice(&0i16.to_be_bytes()); // indexToLocFormat = short (u16 / 2)

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[4..6].copy_from_slice(&800i16.to_be_bytes()); // ascender
    hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes()); // descender
    hhea[34..36].copy_from_slice(&2u16.to_be_bytes()); // numberOfHMetrics

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&2u16.to_be_bytes()); // numGlyphs = 2
    maxp[6..8].copy_from_slice(&4u16.to_be_bytes()); // maxPoints
    maxp[8..10].copy_from_slice(&1u16.to_be_bytes()); // maxContours

    // hmtx: 2 metrics (advanceWidth, lsb)
    let mut hmtx = Vec::new();
    hmtx.extend_from_slice(&500u16.to_be_bytes());
    hmtx.extend_from_slice(&0i16.to_be_bytes());
    hmtx.extend_from_slice(&650u16.to_be_bytes());
    hmtx.extend_from_slice(&50i16.to_be_bytes());

    // cmap: format 4 mapping 'A' (0x41) -> glyph 1
    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes()); // version
    cmap.extend_from_slice(&1u16.to_be_bytes()); // numTables
    cmap.extend_from_slice(&3u16.to_be_bytes()); // platformID (Windows)
    cmap.extend_from_slice(&1u16.to_be_bytes()); // encodingID (Unicode BMP)
    cmap.extend_from_slice(&12u32.to_be_bytes()); // subtable offset
    let mut fmt4 = Vec::new();
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // format
    fmt4.extend_from_slice(&32u16.to_be_bytes()); // length
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // language
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // segCountX2 = 2*2
    fmt4.extend_from_slice(&4u16.to_be_bytes()); // searchRange
    fmt4.extend_from_slice(&1u16.to_be_bytes()); // entrySelector
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // rangeShift
    // endCodes: ['A', 0xFFFF]
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes());
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes()); // reservedPad
    // startCodes: ['A', 0xFFFF]
    fmt4.extend_from_slice(&0x0041u16.to_be_bytes());
    fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
    // idDelta: [1 - 0x41, 1]
    fmt4.extend_from_slice(&((1i32 - 0x41) as i16).to_be_bytes());
    fmt4.extend_from_slice(&1i16.to_be_bytes());
    // idRangeOffset: [0, 0]
    fmt4.extend_from_slice(&0u16.to_be_bytes());
    fmt4.extend_from_slice(&0u16.to_be_bytes());
    cmap.extend_from_slice(&fmt4);

    // glyf: glyph 0 empty, glyph 1 is a triangle (50,0) -> (350,750) -> (650,0)
    let mut glyf = Vec::new();
    glyf.extend_from_slice(&1i16.to_be_bytes()); // numberOfContours
    glyf.extend_from_slice(&50i16.to_be_bytes()); // xMin
    glyf.extend_from_slice(&0i16.to_be_bytes()); // yMin
    glyf.extend_from_slice(&650i16.to_be_bytes()); // xMax
    glyf.extend_from_slice(&750i16.to_be_bytes()); // yMax
    glyf.extend_from_slice(&2u16.to_be_bytes()); // endPtsOfContours[0] = 2 (3 points)
    glyf.extend_from_slice(&0u16.to_be_bytes()); // instructionLength = 0
    // Flags: all on-curve (0x01), signed 16-bit delta x/y
    glyf.extend_from_slice(&[0x01, 0x01, 0x01]);
    // x deltas: +50, +300, +300
    glyf.extend_from_slice(&50i16.to_be_bytes());
    glyf.extend_from_slice(&300i16.to_be_bytes());
    glyf.extend_from_slice(&300i16.to_be_bytes());
    // y deltas: 0, +750, -750
    glyf.extend_from_slice(&0i16.to_be_bytes());
    glyf.extend_from_slice(&750i16.to_be_bytes());
    glyf.extend_from_slice(&(-750i16).to_be_bytes());
    if glyf.len() % 2 != 0 {
        glyf.push(0);
    }

    // loca (short format: offsets / 2): glyph 0 [0..0], glyph 1 [0..glyf.len()]
    let mut loca = Vec::new();
    loca.extend_from_slice(&0u16.to_be_bytes());
    loca.extend_from_slice(&0u16.to_be_bytes());
    loca.extend_from_slice(&((glyf.len() / 2) as u16).to_be_bytes());

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
    ];
    tables.sort_by_key(|(tag, _)| *tag);

    let num_tables = tables.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&num_tables.to_be_bytes());
    out.extend_from_slice(&64u16.to_be_bytes()); // searchRange
    out.extend_from_slice(&2u16.to_be_bytes()); // entrySelector
    out.extend_from_slice(&48u16.to_be_bytes()); // rangeShift

    let mut offset = 12usize + tables.len() * 16;
    for (tag, data) in &tables {
        out.extend_from_slice(tag);
        out.extend_from_slice(&table_checksum(data).to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

#[test]
fn canonical_assets_qoa_svg_and_ttf_bakers_round_trip_end_to_end() {
    // 1. Encode IMAGE (RGB565 opaque + RGBA8888 alpha preservation)
    let opaque_rgba = vec![255u8, 64, 32, 255].repeat(4 * 4);
    let img_mirx = encode_image_mirx_bytes(&opaque_rgba, 4, 4, "rgb565").expect("encode rgb565");
    let img_info = project::inspect_mirx_bytes(&img_mirx);
    assert!(img_info.valid, "{img_info:?}");
    assert_eq!(img_info.detected_kind.as_deref(), Some("image"));
    assert!(img_info.summary.contains("RGB565"), "{}", img_info.summary);

    // 2. Encode QOA AUDIO (.mirx)
    let pcm: Vec<i16> = (0..1200)
        .map(|i| (((i * 29) % 100) as i16 - 50) * 320)
        .collect();
    let audio_mirx = encode_audio_qoa_mirx_bytes(&pcm, 1, 24_000).expect("encode qoa");
    let audio_info = project::inspect_mirx_bytes(&audio_mirx);
    assert!(audio_info.valid, "{audio_info:?}");
    assert_eq!(audio_info.detected_kind.as_deref(), Some("audio"));
    assert!(
        audio_info.summary.contains("24000Hz"),
        "{}",
        audio_info.summary
    );

    // 3. Encode SVG VECTOR (.mirx)
    let svg = r##"<svg viewBox="0 0 24 24"><g fill="#38bdf8"><path d="M 2 12 L 12 2 L 22 12 Z"/><circle cx="12" cy="16" r="4"/></g></svg>"##;
    let vec_mirx = encode_svg_vector_mirx_bytes(svg).expect("encode svg");
    let vec_info = project::inspect_mirx_bytes(&vec_mirx);
    assert!(vec_info.valid, "{vec_info:?}");
    assert_eq!(vec_info.detected_kind.as_deref(), Some("vector"));

    // 4. Encode TTF FONT (.mirx) and verify mirui::render::font::Font::from_mirx decodes 'A'
    let ttf = minimal_valid_ttf_bytes();
    let font_mirx = encode_ttf_font_mirx_bytes(&ttf, 16, " A").expect("encode ttf");
    let font_info = project::inspect_mirx_bytes(&font_mirx);
    assert!(font_info.valid, "{font_info:?}");
    assert_eq!(font_info.detected_kind.as_deref(), Some("font"));
    let loaded_font = mirui::render::font::Font::from_mirx("test_ttf", 16, font_mirx.clone())
        .expect("load mirx font");
    assert!(
        loaded_font.glyph('A', 16).is_some(),
        "baked font must map 'A'"
    );

    // 5. Full canonical `[assets.*]` project packaging & VM mount
    let mut host = headless_host(240, 160, true).expect("boot host");
    host.put_virtual_asset("assets/tile.mirx", img_mirx)
        .expect("put img");
    host.put_virtual_asset("assets/chime.mirx", audio_mirx)
        .expect("put audio");
    host.put_virtual_asset("assets/crest.mirx", vec_mirx)
        .expect("put vector");
    host.put_virtual_asset("assets/mini.mirx", font_mirx)
        .expect("put font");

    let files = BTreeMap::from([
        (
            String::from("mirvm.toml"),
            String::from(
                r#"
[module]
entry = "lib.rs"

[assets.images.tile]
mirx = "assets/tile.mirx"

[assets.vectors.crest]
mirx = "assets/crest.mirx"

[assets.fonts.mini]
mirx = "assets/mini.mirx"
size = 16

[assets.audio.chime]
mirx = "assets/chime.mirx"
"#,
            ),
        ),
        (
            String::from("lib.rs"),
            String::from(
                r#"
pub mod assets;
use mirui::prelude::*;
use mirui::audio::AudioHandle;

#[event]
fn play_chime(audio: res!(AudioHandle)) {
    let _ = audio.play_named_clip(assets::audio::CHIME);
}

#[preview(name = "Canonical", size = (240, 160))]
pub fn canonical() -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL) {
            Text (text: "CANONICAL_OK", font: FontToken::custom(assets::fonts::MINI))
            Image (src: assets::images::TILE, frame: 16)
            Image (src: assets::vectors::CREST, frame: 24)
            Button ("Play") on Tap(play_chime())
        }
    }
}
"#,
            ),
        ),
    ]);
    let report = host.restart_project(&files, BundleTheme::Minimal, 0.0);
    assert!(report.ok, "canonical bundle failed: {:?}", report.error);
    let assets_rs = report.assets_rs.as_deref().unwrap_or("");
    assert!(assets_rs.contains("pub mod audio"), "{assets_rs}");
    assert!(
        assets_rs.contains("pub const CHIME: &str = \"chime\";"),
        "{assets_rs}"
    );
    assert!(
        host.app
            .audio()
            .and_then(|a| a.clip_by_name("chime"))
            .is_some(),
        "bundled QOA audio clip must auto-register into AudioHandle"
    );
    let texts = collect_texts(&host.app.world, host.root);
    assert!(
        texts.iter().any(|t| t == "CANONICAL_OK"),
        "canonical preview must render: {texts:?}"
    );
}

#[test]
fn bakers_reject_untrusted_utf8_svg_without_panic_and_inspect_host_sized_images() {
    // Regression for P0-2: 3-byte/6-byte UTF-8 after '#' in SVG colors must never panic.
    let utf8_svg = r##"<svg viewBox="0 0 24 24"><svg:g fill="#中"><path d="M0 0 L24 24" stroke="#中文"/></svg:g></svg>"##;
    let vec_mirx = encode_svg_vector_mirx_bytes(utf8_svg)
        .expect("non-ASCII hex color should be ignored safely without panic");
    let vec_info = project::inspect_mirx_bytes(&vec_mirx);
    assert!(vec_info.valid, "{vec_info:?}");

    // Regression for P1-2: 256x256 RGBA8888 (256 KB > EMBEDDED 128 KB limit) must inspect valid under HOST limits.
    let rgba = vec![0x80u8; 256 * 256 * 4];
    let img_mirx = encode_image_mirx_bytes(&rgba, 256, 256, "rgba8888").expect("encode 256x256");
    let img_info = project::inspect_mirx_bytes(&img_mirx);
    assert!(
        img_info.valid,
        "HOST-sized 256x256 RGBA image must inspect valid: {img_info:?}"
    );
    assert_eq!(img_info.detected_kind.as_deref(), Some("image"));
}

#[test]
fn inspect_extension_api_json_includes_rich_types_and_signatures() {
    let raw = mirui::api::wire::encode(SpriteStackApi::description());
    let json = inspect_extension_api_json(&raw);

    // Structural JSON balance check (ensures valid escaping & closed delimiters).
    let mut brace_depth = 0i32;
    let mut bracket_depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for ch in json.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
        } else {
            match ch {
                '"' => in_string = true,
                '{' => brace_depth += 1,
                '}' => brace_depth -= 1,
                '[' => bracket_depth += 1,
                ']' => bracket_depth -= 1,
                _ => {}
            }
            assert!(
                brace_depth >= 0 && bracket_depth >= 0,
                "unbalanced json: {json}"
            );
        }
    }
    assert!(
        !in_string && brace_depth == 0 && bracket_depth == 0,
        "malformed json: {json}"
    );
    assert!(json.starts_with('{') && json.ends_with('}'), "json={json}");

    assert!(json.contains("\"valid\":true"), "json={json}");
    assert!(
        json.contains("\"namespace\":\"mirui_sprite_stack\""),
        "json={json}"
    );
    // Extract and verify positive callable_count and real decoded API members.
    let count_start = json
        .find("\"callable_count\":")
        .expect("callable_count key")
        + "\"callable_count\":".len();
    let count_digits: String = json[count_start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let callable_count: usize = count_digits.parse().expect("numeric callable_count");
    assert!(
        callable_count > 0,
        "callable_count must be positive: {json}"
    );
    assert!(json.contains("\"models\":["), "json={json}");
    assert!(json.contains("\"types\":["), "json={json}");
    assert!(json.contains("\"widget_list\":["), "json={json}");
    assert!(json.contains("\"event_list\":["), "json={json}");
    assert!(json.contains("\"composes\":["), "json={json}");
    assert!(json.contains("\"function_list\":["), "json={json}");
    assert!(json.contains("\"consts\":["), "json={json}");
    assert!(
        json.contains("\"name\":\"SpriteStack\""),
        "decoded widget/type SpriteStack must be present: {json}"
    );
}

#[test]
fn nine_slice_image_prop_and_perceptual_audio_compile_and_render_in_mirvm() {
    use mirui::render::command::{ImageMode, NineSlice};
    use mirui::ui::widgets::Image;

    let mut rgba = vec![0u8; 16 * 16 * 4];
    for y in 0..16usize {
        for x in 0..16usize {
            let border = x < 3 || x >= 13 || y < 3 || y >= 13;
            let idx = (y * 16 + x) * 4;
            if border {
                rgba[idx..idx + 4].copy_from_slice(&[240, 220, 180, 255]);
            } else {
                rgba[idx..idx + 4].copy_from_slice(&[50, 90, 220, 255]);
            }
        }
    }
    let key_mirx = encode_image_mirx_bytes(&rgba, 16, 16, "rgba8888").expect("encode key");

    let mut host = headless_host(120, 120, true).expect("headless host");
    host.put_virtual_asset("assets/key.mirx", key_mirx)
        .expect("put key.mirx");

    let mut files = BTreeMap::new();
    files.insert(
        "mirvm.toml".to_string(),
        "[module]\nname = \"ns_test\"\nentry = \"lib.rs\"\n\n[assets.images.key]\nmirx = \"assets/key.mirx\"\n"
            .to_string(),
    );
    files.insert(
        "lib.rs".to_string(),
        r#"mod assets;
use mirui::audio::AudioHandle;
use mirui::prelude::*;
use mirui::ui::widgets::Image;

#[model(export)]
pub struct KeyState {
    #[observe]
    pub inset: i32,
    #[observe]
    pub cropped: bool,
    #[observe]
    pub repeat_mode: bool,
    #[observe]
    pub gain50: i32,
    #[observe]
    pub applied: bool,
}

#[model]
impl KeyState {
    pub fn new() -> Self {
        Self {
            inset: 3,
            cropped: false,
            repeat_mode: false,
            gain50: 0,
            applied: false,
        }
    }

    pub fn apply_reactive(&mut self, inset: i32, cropped: bool, repeat_mode: bool) {
        self.inset = inset;
        self.cropped = cropped;
        self.repeat_mode = repeat_mode;
    }

    pub fn record_gain(&mut self, g: i32, ok: bool) {
        self.gain50 = g;
        self.applied = ok;
    }
}

#[event]
pub fn set_half_volume(audio: res!(AudioHandle), state: model!(KeyState)) {
    let g = AudioHandle::perceptual_gain(50) as i32;
    let ok = audio.set_master_volume_percent(50);
    state.record_gain(g, ok);
}

#[compose(export)]
pub fn panel(state: model!(KeyState)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, bg_color: ColorToken::Surface) {
            Image (
                id: "ns_static",
                src: assets::images::KEY,
                nine_slice: NineSlice::new_px(3, 3, 3, 3),
                width: 96,
                height: 48
            )
            Row (width: Dimension::FULL, height: 24) {
                Image (
                    id: "ns_reactive",
                    src: assets::images::KEY,
                    nine_slice: ${ NineSlice::new_px(state.inset(), state.inset(), state.inset(), state.inset()) },
                    src_rect: ${ if state.cropped() { Some(Rect::new(0, 0, 8, 8)) } else { None } },
                    width: 48,
                    height: 24
                )
                Image (
                    id: "mode_reactive",
                    src: assets::images::KEY,
                    mode: ${ if state.repeat_mode() { ImageMode::repeat() } else { ImageMode::Stretch } },
                    width: 24,
                    height: 24
                )
            }
            Button (id: "vol_btn", "Vol 50%") on Tap(set_half_volume(state))
        }
    }
}

#[preview(name = "NineSlice", size = (120, 120), theme = "dark")]
pub fn p() -> Entity {
    let state = KeyState::new();
    ui! { panel(&state) }
}
"#
        .to_string(),
    );

    let report = host.run_project(&files, BundleTheme::Minimal, 0.0, true);
    assert!(report.ok, "compile/render failed: {:?}", report.error);
    host.tick_with_dt(16.0, 0);

    // 1. Verify actual Image component mode on static & reactive nodes.
    let static_entity = host.app.world.find_by_id("ns_static").expect("ns_static");
    let reactive_entity = host
        .app
        .world
        .find_by_id("ns_reactive")
        .expect("ns_reactive");
    let mode_entity = host
        .app
        .world
        .find_by_id("mode_reactive")
        .expect("mode_reactive");
    assert_eq!(
        host.app.world.get::<Image>(static_entity).unwrap().mode,
        ImageMode::NineSlice(NineSlice::new_px(3, 3, 3, 3))
    );
    assert_eq!(
        host.app.world.get::<Image>(reactive_entity).unwrap().mode,
        ImageMode::NineSlice(NineSlice::new_px(3, 3, 3, 3))
    );
    assert_eq!(
        host.app
            .world
            .get::<Image>(reactive_entity)
            .unwrap()
            .src_rect,
        None
    );
    assert_eq!(
        host.app.world.get::<Image>(mode_entity).unwrap().mode,
        ImageMode::Stretch
    );

    // 2. Verify rendered pixels prove 9-slice border preservation (3px border stays 3px
    //    instead of stretching 6x to 18px on the 96x48 target!).
    let snap = host.app.snapshot().unwrap().unwrap();
    let pixel_buf = snap.pixels().unwrap().unwrap();
    let pixels = pixel_buf.bytes();
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 120 + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    assert_eq!(px(1, 1), [240, 220, 180, 255], "top-left corner border");
    assert_eq!(px(2, 24), [240, 220, 180, 255], "3px left border intact");
    assert_eq!(
        px(4, 24),
        [50, 90, 220, 255],
        "x=4 must be stretched blue center (not linearly scaled 18px border)"
    );
    assert_eq!(px(94, 24), [240, 220, 180, 255], "3px right border intact");

    // 3. Mutate reactive model fields and confirm $nine_slice, $src_rect, and $mode propagate live.
    let mod_id = host.active_module_id.expect("active module");
    let slot = host
        .app
        .module_model_slot(mod_id, "KeyState")
        .expect("KeyState slot");
    host.app
        .call_model_method(
            mod_id,
            slot,
            "apply_reactive",
            &[Val::i32(5), Val::bool(true), Val::bool(true)],
        )
        .expect("apply_reactive");
    host.app.step();
    assert_eq!(
        host.app.world.get::<Image>(reactive_entity).unwrap().mode,
        ImageMode::NineSlice(NineSlice::new_px(5, 5, 5, 5))
    );
    assert_eq!(
        host.app
            .world
            .get::<Image>(reactive_entity)
            .unwrap()
            .src_rect,
        Some(mirui::types::Rect::new(0, 0, 8, 8))
    );
    assert_eq!(
        host.app.world.get::<Image>(mode_entity).unwrap().mode,
        ImageMode::repeat()
    );

    // 4. Exercise AudioHandle::perceptual_gain(50) & set_master_volume_percent(50) through Tap.
    use mirui::surface::{InputEvent, PointerButton, PointerKind};
    let vol_btn = host.app.world.find_by_id("vol_btn").expect("vol_btn");
    let btn_rect = host
        .app
        .world
        .get::<mirui::ui::ComputedRect>(vol_btn)
        .expect("vol_btn rect")
        .0;
    let cx = btn_rect.x + btn_rect.w / Fixed::from_int(2);
    let cy = btn_rect.y + btn_rect.h / Fixed::from_int(2);
    host.app.send_input(InputEvent::PointerDown {
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        id: 0,
        x: cx,
        y: cy,
    });
    host.app.step();
    host.app.send_input(InputEvent::PointerUp {
        button: PointerButton::Primary,
        kind: PointerKind::Mouse,
        id: 0,
        x: cx,
        y: cy,
    });
    host.app.step();
    assert_eq!(
        host.app.read_model_field(slot, "gain50"),
        Ok(Val::i32(81)),
        "Stevens 50% perceptual gain must be 81/255 (~-10 dB)"
    );
    assert_eq!(
        host.app.read_model_field(slot, "applied"),
        Ok(Val::bool(true)),
        "set_master_volume_percent(50) must enqueue into live AudioHandle"
    );
}

#[test]
fn render_preview_variant_rgba_unpacks_all_formats_and_hidpi_scales_cleanly() {
    let source = r#"
use mirui::prelude::*;

#[preview(name = "RGBA 1x", size = (80, 64), dpr = 1.0, format = "rgba8888")]
#[preview(name = "BGRA 1x", size = (80, 64), dpr = 1.0, format = "bgra8888")]
#[preview(name = "RGB888 1x", size = (80, 64), dpr = 1.0, format = "rgb888")]
#[preview(name = "RGB565 1x", size = (80, 64), dpr = 1.0, format = "rgb565")]
#[preview(name = "RGB565-BE 2x", size = (80, 64), dpr = 2.0, radius = 12, screen_insets = 1, format = "rgb565-swapped")]
#[preview(name = "Half DPR", size = (160, 128), dpr = 0.5, format = "rgba8888")]
pub fn swatch() -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, bg_color: Color::rgb(224, 48, 32)) [IgnoreSafeArea::all()] {}
    }
}
"#;
    let compiled = playground_compiler()
        .compile_str(source)
        .expect("compile multi-format previews");
    let mirx = package_bundle(compiled.mrvm_bytes, BundleTheme::Minimal).expect("package bundle");

    let expected = [
        (0, 80u16, 64u16),
        (1, 80, 64),
        (2, 80, 64),
        (3, 80, 64),
        (4, 160, 128),
        (5, 80, 64),
    ];
    for (idx, exp_w, exp_h) in expected {
        let (w, h, rgba) = render_preview_variant_rgba(&mirx, idx, palette::studio(true), &[])
            .unwrap_or_else(|e| panic!("variant {idx} failed: {e}"));
        assert_eq!((w, h), (exp_w, exp_h), "variant {idx} dimensions");
        assert_eq!(rgba.len(), usize::from(w) * usize::from(h) * 4);
        // Sample center pixel: must unpack to red-dominant RGBA (~224, ~48, ~32, 255),
        // proving BGRA / RGB888 / RGB565 / RGB565Swapped convert accurately to RGBA8888.
        let cx = usize::from(w) / 2;
        let cy = usize::from(h) / 2;
        let off = (cy * usize::from(w) + cx) * 4;
        let [r, g, b, a] = [rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]];
        assert!(
            r > 200,
            "variant {idx} red channel wrong: {:?}",
            [r, g, b, a]
        );
        assert!(
            g < 80,
            "variant {idx} green channel wrong: {:?}",
            [r, g, b, a]
        );
        assert!(
            b < 64,
            "variant {idx} blue channel wrong: {:?}",
            [r, g, b, a]
        );
        assert_eq!(a, 255, "variant {idx} alpha channel wrong");
    }
}
