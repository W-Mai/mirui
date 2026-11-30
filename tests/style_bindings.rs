use mirui::core::reactive::Signal;
use mirui::prelude::*;
use mirui::ui::property::prop;
use mirui::ui::widgets::{Button, Text};
use mirui::ui::{FontSize, Style};

#[compose]
fn class_button(names: prop!(ClassList), inline: prop!(StylePreset)) -> Entity {
    ui! {
        Button (class: ${ names }, style: ${ inline }, text: "Go", width: 60, id: "go")
    }
}

#[compose]
fn class_page(selected: Signal<bool>, inline: Signal<bool>) {
    ui! {
        Column (font_size: 12) {
            class_button (
                ${ ("base", selected.get().then_some("selected")) },
                ${ if inline.get() { style!(height : 44, min_height : 24) } else { style!() } }
            )
            Text (class: "late", text: "Late", id: "late-member")
        }
    };
}

#[compose]
fn register_late_rule() {
    res!(mut StyleSheet).with(|mut styles| {
        styles.set("late", style!(font_size: 16));
    });
}

#[test]
fn inline_withdrawal_uses_the_final_class_rule_and_final_membership() {
    use std::{cell::Cell, rc::Rc};

    let mut app = App::headless(100, 100);
    let selected = Signal::new(false);
    let inline = Signal::new(true);
    let height = Signal::new(27);
    let reads = Rc::new(Cell::new(0));
    let watched = height.clone();
    let count = reads.clone();
    app.with_default_widgets().add_plugin(
        StyleSheetPlugin::new()
            .class("base", style!(width: 28, height: 34, min_height: 19))
            .bind_class("selected", move || {
                count.set(count.get() + 1);
                style!(height: watched.get(), min_height: 20)
            }),
    );
    let root = app.spawn_root().id();
    app.compose(root, class_page(selected.clone(), inline.clone()));

    app.render().unwrap();
    let button = app.world.find_by_id("go").unwrap();
    let late = app.world.find_by_id("late-member").unwrap();
    let style = app.world.get::<Style>(button).unwrap();
    assert_eq!(style.layout.width, Dimension::px(60));
    assert_eq!(style.layout.height, Dimension::px(44));
    assert_eq!(style.layout.min_height, Dimension::px(24));
    assert_eq!(reads.get(), 1);
    assert_eq!(
        app.world.get::<Style>(late).unwrap().font_size,
        FontSize::Inherit
    );

    selected.set(true);
    inline.set(false);
    height.set(35);
    app.compose(root, register_late_rule());
    app.render().unwrap();
    let style = app.world.get::<Style>(button).unwrap();
    assert_eq!(style.layout.height, Dimension::px(35));
    assert_eq!(style.layout.min_height, Dimension::px(20));
    assert_eq!(reads.get(), 2);
    assert_eq!(
        app.world.get::<Style>(late).unwrap().font_size,
        FontSize::Pixels(16)
    );

    height.set(39);
    let styles = app.world.resource_mut::<StyleSheet>().unwrap();
    styles.set("selected", style!(font_size: 10));
    app.render().unwrap();
    let style = app.world.get::<Style>(button).unwrap();
    assert_eq!(style.layout.height, Dimension::px(34));
    assert_eq!(style.font_size, FontSize::Pixels(10));
    assert_eq!(reads.get(), 2);

    assert!(
        app.world
            .resource_mut::<StyleSheet>()
            .unwrap()
            .remove("selected")
    );
    app.render().unwrap();
    assert_eq!(
        app.world.get::<Style>(button).unwrap().font_size,
        FontSize::Inherit
    );
    assert_eq!(app.world.find_by_id("go"), Some(button));
}

#[test]
fn class_builders_and_class_property_share_the_existing_entity() {
    let mut app = App::headless(100, 100);
    app.with_default_widgets().add_plugin(
        StyleSheetPlugin::new()
            .class("label", style!(font_size: 16))
            .class(
                "button",
                style!(height: 20, normal_color: ColorToken::Primary),
            ),
    );
    let root = app.spawn_root().id();
    let button = app.compose(root, |scope| {
        scope.spawn(
            Button::build()
                .class("button")
                .text_color(ColorToken::OnSurface),
        )
    });
    let label = app.compose(root, |scope| {
        scope.spawn(Text::build("Text").bind_class(|| ("label", Some("button"))))
    });
    app.render().unwrap();
    assert_eq!(
        app.world.get::<Style>(button).unwrap().layout.height,
        Dimension::px(20)
    );
    assert_eq!(
        app.world.get::<Style>(label).unwrap().layout.height,
        Dimension::Auto
    );
    assert_eq!(
        app.world.get::<Style>(label).unwrap().font_size,
        FontSize::Pixels(16)
    );

    app.world
        .widget_mut(button)
        .unwrap()
        .set::<prop::Class>(ClassList::default());
    app.render().unwrap();
    let style = app.world.get::<Style>(button).unwrap();
    assert_eq!(style.layout.height, Dimension::Auto);
    assert_eq!(style.layout.min_height, Dimension::px(28));
    assert_eq!(
        app.world.get::<Button>(button).unwrap().normal_color,
        ColorToken::SurfaceVariant.into()
    );
}

#[compose]
fn step(preset: prop!(StylePreset)) -> Entity {
    ui! {
        Row () {
            Button (style: ${ preset }, text: "+", id: "step")
            Button (style: ${ preset }, height: 48, text: "-", id: "fixed-step")
        }
    }
}

#[compose]
fn controls(compact: Signal<bool>) {
    ui! {
        Column (font_size: 14) {
            step (${ if compact.get() { style!(height : 18, font_size : 9) } else { style!() } })
        }
    };
}

#[test]
fn reactive_styles_forward_and_withdraw_on_the_same_entity() {
    let mut app = App::headless(100, 100);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let compact = Signal::new(true);
    app.compose(root, controls(compact.clone()));
    app.render().unwrap();
    let step = app.world.find_by_id("step").unwrap();
    let fixed = app.world.find_by_id("fixed-step").unwrap();
    let style = app.world.get::<Style>(step).unwrap();
    assert_eq!(style.layout.height, Dimension::px(18));
    assert_eq!(style.layout.min_height, Dimension::Auto);
    assert_eq!(style.font_size, FontSize::Pixels(9));

    compact.set(false);
    app.render().unwrap();
    assert_eq!(app.world.find_by_id("step"), Some(step));
    let style = app.world.get::<Style>(step).unwrap();
    assert_eq!(style.layout.height, Dimension::Auto);
    assert_eq!(style.layout.min_height, Dimension::px(28));
    assert_eq!(style.font_size, FontSize::Inherit);
    assert_eq!(
        app.world.get::<Style>(fixed).unwrap().layout.height,
        Dimension::px(48)
    );
}

#[test]
fn reactive_builder_respects_direct_bindings_and_explicit_defaults() {
    let mut app = App::headless(100, 100);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let selected = Signal::new(true);
    let state = selected.clone();
    let button = app.compose(root, |scope| {
        scope.spawn(
            Button::build()
                .bind_property::<prop::Height>(|| Dimension::px(42))
                .bind_style(move || {
                    if state.get() {
                        style!(height: 18, font_size: 9, normal_color: ColorToken::Primary)
                    } else {
                        StylePreset::<Button>::default()
                    }
                })
                .normal_color(ColorToken::Secondary),
        )
    });
    let state = selected.clone();
    let label = app.compose(root, |scope| {
        scope.spawn(
            Text::build("Label")
                .bind_style(move || {
                    if state.get() {
                        style!(font_size: 12)
                    } else {
                        style!()
                    }
                })
                .font_size(FontSize::Native),
        )
    });
    for enabled in [true, false] {
        selected.set(enabled);
        app.render().unwrap();
        let style = app.world.get::<Style>(button).unwrap();
        assert_eq!(style.layout.height, Dimension::px(42));
        assert_eq!(
            style.font_size,
            if enabled {
                FontSize::Pixels(9)
            } else {
                FontSize::Inherit
            }
        );
        assert_eq!(
            app.world.get::<Button>(button).unwrap().normal_color,
            ColorToken::Secondary.into()
        );
        assert_eq!(
            app.world.get::<Style>(label).unwrap().font_size,
            FontSize::Native
        );
    }
}

#[test]
fn stack_spacer_frame_and_integer_flex_factors_work_in_ui_macro() {
    use mirui::ui::{ComputedRect, IgnoreHitTest};
    use std::cell::Cell;

    const TILE_PRESET: StylePreset = style!(frame: (80, 28), grow: 1, shrink: 0);

    #[compose]
    fn layout_page(frame_evals: &Cell<i32>) {
        let square = || {
            frame_evals.set(frame_evals.get() + 1);
            24
        };
        ui! {
            Column (style: StylePreset::EXPAND, padding: Padding::hv(10, 5), row_gap: 6) {
                Row (frame: (Dimension::FULL, 24), id: "toolbar") {
                    View (frame: square(), id: "leading")
                    Spacer (id: "gap")
                    View (style: TILE_PRESET, width: 40, id: "trailing")
                }
                Stack (style: (StylePreset::EXPAND, StylePreset::CENTER), id: "stage") {
                    View (id: "layer_fill")
                    View (frame: (50, 20), id: "layer_center")
                }
            }
        };
    }

    let frame_evals = Cell::new(0i32);
    let mut app = App::headless(200, 120);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    app.compose(root, layout_page(&frame_evals));
    app.render().unwrap();

    assert_eq!(
        frame_evals.get(),
        1,
        "single-value frame must evaluate once"
    );

    let leading = app.world.find_by_id("leading").unwrap();
    let gap = app.world.find_by_id("gap").unwrap();
    let trailing = app.world.find_by_id("trailing").unwrap();
    let layer_fill = app.world.find_by_id("layer_fill").unwrap();
    let layer_center = app.world.find_by_id("layer_center").unwrap();

    assert!(app.world.has::<IgnoreHitTest>(gap));
    assert_eq!(
        app.world.get::<ComputedRect>(leading).unwrap().0,
        Rect::new(10, 5, 24, 24)
    );
    // Toolbar inner width is 180; trailing has explicit width: 40 (overriding TILE_PRESET width: 80)
    // and height: 28 (from TILE_PRESET), while Spacer grows into the middle 116px.
    assert_eq!(
        app.world.get::<ComputedRect>(gap).unwrap().0,
        Rect::new(34, 5, 116, 24)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(trailing).unwrap().0,
        Rect::new(150, 5, 40, 28)
    );
    // Stage is below toolbar (y = 5 + 24 + 6 = 35, h = 120 - 10 - 30 = 80, w = 180)
    assert_eq!(
        app.world.get::<ComputedRect>(layer_fill).unwrap().0,
        Rect::new(10, 35, 180, 80)
    );
    assert_eq!(
        app.world.get::<ComputedRect>(layer_center).unwrap().0,
        Rect::new(75, 65, 50, 20)
    );
}

#[test]
fn style_preset_tuples_arrays_and_with_compose_without_allocating() {
    use mirui::ui::widgets::{ParagraphStyle, TextAlign};

    #[compose]
    fn preset_page(
        flag: Signal<bool>,
        label_preset: StylePreset<Text>,
        merged_button: StylePreset<Button>,
    ) {
        ui! {
            Column (style: [StylePreset::EXPAND, StylePreset::CENTER]) {
                Text (
                    "Title",
                    id: "title",
                    style: (StylePreset::FILL_W, label_preset.clone())
                )
                Button (
                    "Action",
                    id: "action",
                    style: ${
                        if flag.get() {
                            (StylePreset::FILL_W, merged_button.clone())
                        } else {
                            (StylePreset::FILL_W, StylePreset::<Button>::default())
                        }
                    }
                )
                View (id: "overlay_box", style: StylePreset::OVERLAY, height: 12)
            }
        };
    }

    let active = Signal::new(true);
    let label_preset = style!(
        font_size: 14,
        paragraph: ParagraphStyle::label().with_align(TextAlign::End)
    );
    let merged_button = StylePreset::FIXED.with(style!(
        frame: (90, 30),
        normal_color: ColorToken::Primary
    ));

    let mut app = App::headless(160, 100);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    app.compose(
        root,
        preset_page(active.clone(), label_preset, merged_button),
    );
    app.render().unwrap();

    let title = app.world.find_by_id("title").unwrap();
    let title_style = app.world.get::<Style>(title).unwrap();
    assert_eq!(title_style.layout.width, Dimension::FULL);
    assert_eq!(title_style.font_size, FontSize::Pixels(14));
    assert_eq!(
        app.world.get::<Text>(title).unwrap().paragraph().align,
        TextAlign::End
    );

    let action = app.world.find_by_id("action").unwrap();
    assert_eq!(
        app.world.get::<Style>(action).unwrap().layout.width,
        Dimension::px(90)
    );
    assert_eq!(
        app.world.get::<Button>(action).unwrap().normal_color,
        ColorToken::Primary.into()
    );

    // Dynamic tuple update restores overridden button color and width back to FILL_W.
    active.set(false);
    app.render().unwrap();
    assert_eq!(
        app.world.get::<Style>(action).unwrap().layout.width,
        Dimension::FULL
    );
    assert_eq!(
        app.world.get::<Button>(action).unwrap().normal_color,
        Button::default().normal_color
    );

    // Inline height overrides OVERLAY height while preserving position/left/top/width.
    let overlay = app.world.find_by_id("overlay_box").unwrap();
    let overlay_layout = app.world.get::<Style>(overlay).unwrap().layout;
    assert_eq!(overlay_layout.position, Position::Absolute);
    assert_eq!(overlay_layout.left, Dimension::ZERO);
    assert_eq!(overlay_layout.top, Dimension::ZERO);
    assert_eq!(overlay_layout.width, Dimension::FULL);
    assert_eq!(overlay_layout.height, Dimension::px(12));
}

#[test]
fn zero_grow_page_fills_viewport_and_propagates_scroll_flexibility() {
    use mirui::ui::ComputedRect;

    #[compose]
    fn zero_grow_page() {
        ui! {
            Column (padding: Padding::all(10), row_gap: 6, id: "page") {
                Row (align: AlignItems::Center, id: "header") {
                    View (frame: (40, 20), id: "title")
                    Spacer ()
                    View (frame: (30, 20), id: "action")
                }
                Column (id: "wrapper") {
                    Scroll (id: "body") {
                        View (height: 200)
                    }
                }
                Row (id: "footer") {
                    View (frame: (50, 16))
                }
            }
        };
    }

    let mut app = App::headless(200, 140);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    app.compose(root, zero_grow_page());
    app.render().unwrap();

    let rect = |id| {
        app.world
            .get::<ComputedRect>(app.world.find_by_id(id).unwrap())
            .unwrap()
            .0
    };
    // Root Stack+Stretch fills viewport for top-level Column without grow: 1
    assert_eq!(rect("page"), Rect::new(0, 0, 200, 140));
    // Header hugs 20px height and Spacer pushes action to right edge (10 + 180 - 30 = 160)
    assert_eq!(rect("header"), Rect::new(10, 10, 180, 20));
    assert_eq!(rect("action"), Rect::new(160, 10, 30, 20));
    // Scroll's flexibility propagates through wrapper Column without grow: 1:
    // remaining height = 140 - 20 (pad) - 20 (header) - 16 (footer) - 12 (2 gaps) = 72
    assert_eq!(rect("wrapper"), Rect::new(10, 36, 180, 72));
    assert_eq!(rect("body"), Rect::new(10, 36, 180, 72));
    // Footer hugs 16px height at bottom (y = 10 + 20 + 6 + 72 + 6 = 114)
    assert_eq!(rect("footer"), Rect::new(10, 114, 180, 16));
}
