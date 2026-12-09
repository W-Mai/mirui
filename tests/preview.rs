use mirui::core::i18n::{I18n, Locale};
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model]
#[derive(Default)]
struct Counter {
    #[observe]
    count: i32,
}

#[model]
impl Counter {
    fn new(start: i32) -> Self {
        Self { count: start }
    }

    fn increment(&mut self) {
        self.count += 1;
    }
}

#[compose]
fn counter_panel(counter: model!(Counter)) -> Entity {
    ui! {
        Column (
            id: "root_col",
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: Padding::all(12),
            gap: 8,
            bg_color: ColorToken::Surface,
        ) {
            Text (
                id: "count_label",
                font_size: 16,
                text_color: ColorToken::OnSurface,
                ${ format!("Count: {}", counter.count()) }
            )
            Button (
                id: "inc_btn",
                width: 100,
                height: 36,
                text: "Increment"
            ) on Tap {
                counter.increment();
            }
        }
    }
}

#[preview(name = "Counter · Light", size = (240, 160), theme = "light")]
#[preview(name = "Counter · Dark Wide", size = (420, 160), theme = "dark")]
fn counter_states(counter: model!(Counter)) -> Entity {
    ui! { counter_panel(counter) }
}

#[install]
fn setup_localized(setup: &mut Setup<'_>) {
    static TRANSLATIONS: &[mirui::core::i18n::Translation] = &[
        (Locale::EnUs, "greeting", "Hello Preview"),
        (Locale::ZhCn, "greeting", "你好预览"),
    ];
    let _ = setup;
    // Note: I18n translations are installed via preview test or resource; here verify install runs.
    let _ = TRANSLATIONS;
}

#[preview(name = "Badge · EN", size = (200, 100), theme = "light", locale = "en-US", install = setup_localized)]
#[preview(name = "Badge · ZH", size = (260, 120), theme = "dark", locale = "zh-CN")]
fn status_badge() -> Entity {
    ui! {
        Column (id: "badge_box", width: Dimension::FULL, height: Dimension::FULL, padding: Padding::all(8)) {
            Text (id: "badge_title", "Ready")
        }
    }
}

#[test]
fn stacked_preview_metadata_and_variants() {
    assert_eq!(counter_states::SPECS.len(), 2);
    assert_eq!(counter_states::SPEC.name, "Counter · Light");
    assert_eq!(counter_states::SPEC.width, 240);
    assert_eq!(counter_states::SPEC.height, 160);
    assert_eq!(counter_states::SPEC.theme, Some("light"));

    assert_eq!(counter_states::SPECS[1].name, "Counter · Dark Wide");
    assert_eq!(counter_states::SPECS[1].width, 420);
    assert_eq!(counter_states::SPECS[1].theme, Some("dark"));

    let (mut light, _) = counter_states::preview_with(Counter::default());
    assert_eq!(light.viewport().logical_size(), (240, 160));
    assert_eq!(light.theme().id().as_str(), "light");
    let light_snap = light.snapshot().expect("render light").expect("texture");

    let (mut dark, _) = counter_states::preview_at_with(1, Counter::default());
    assert_eq!(dark.viewport().logical_size(), (420, 160));
    assert_eq!(dark.theme().id().as_str(), "dark");
    let dark_snap = dark.snapshot().expect("render dark").expect("texture");
    assert_ne!(light_snap.width(), dark_snap.width());
}

#[test]
fn preview_interaction_via_sim_anchor_id_and_entity() {
    let (mut app, counter) = counter_states::preview_with(Counter::new(5));

    let label = app.find_by_id("count_label").expect("label exists");
    let btn = app.find_by_id("inc_btn").expect("button exists");
    assert_eq!(app.text_of(label).as_deref(), Some("Count: 5"));
    let btn_rect = app.rect_of(btn).expect("button laid out");
    assert!(btn_rect.w > Fixed::ZERO && btn_rect.h > Fixed::ZERO);

    // Tap by widget id (&'static str) using polymorphic SimAction::on(...)
    app.run_timeline(SimTimeline::new(vec![
        SimAction::tap_center().on("inc_btn"),
    ]));
    assert_eq!(counter.count(), 6);
    assert_eq!(app.text_of(label).as_deref(), Some("Count: 6"));

    // Tap by Entity directly using the same SimAction::on(...)
    app.run_timeline(SimTimeline::new(vec![SimAction::tap_center().on(btn)]));
    assert_eq!(counter.count(), 7);
    assert_eq!(app.text_of(label).as_deref(), Some("Count: 7"));
}

#[test]
fn preview_resize_advance_ms_locale_and_snapshot_diff() {
    let mut app = status_badge::preview();
    assert_eq!(app.viewport().logical_size(), (200, 100));

    let before = app.snapshot().expect("snap before").expect("texture");
    let same = app.snapshot().expect("snap same").expect("texture");
    let diff = mirui::preview::diff_textures(&before, &same).expect("diff");
    assert_eq!(diff.differing_pixels, 0);

    // Resize updates viewport & layout
    app.resize(300, 140);
    app.advance_ms(32);
    assert_eq!(app.viewport().logical_size(), (300, 140));
    let root_box = app.find_by_id("badge_box").expect("badge_box");
    let rect = app.rect_of(root_box).expect("resized rect");
    assert_eq!(rect.w.to_int(), 300);
    assert_eq!(rect.h.to_int(), 140);

    // Locale updates live I18n resource
    static TRANS: &[mirui::core::i18n::Translation] =
        &[(Locale::EnUs, "k", "EN"), (Locale::ZhCn, "k", "ZH")];
    app.with_i18n(I18n::new(Locale::EnUs).with_translations(TRANS));
    app.set_locale(Locale::ZhCn);
    app.step();

    // PNG export helper writes a valid PNG header
    let out_path = std::env::temp_dir().join("mirui_preview_test_badge.png");
    mirui::preview::save_png(&out_path, &before).expect("save png");
    let bytes = std::fs::read(&out_path).expect("read png");
    assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    let _ = std::fs::remove_file(&out_path);
}

#[cfg(all(feature = "preview-registry", not(target_arch = "wasm32")))]
#[test]
fn linkme_preview_registry_discovers_zero_arg_previews() {
    let all = mirui::preview::all();
    assert!(
        all.iter().any(|e| e.spec.name == "Badge · EN"),
        "expected Badge · EN in REGISTRY, found: {:?}",
        all.iter().map(|e| e.spec.name).collect::<Vec<_>>()
    );
    let zh = mirui::preview::find("Badge · ZH").expect("Badge · ZH registered");
    assert_eq!((zh.spec.width, zh.spec.height), (260, 120));
    let app = (zh.build)();
    assert_eq!(app.viewport().logical_size(), (260, 120));
    assert_eq!(app.theme().id().as_str(), "dark");
}
