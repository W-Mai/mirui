//! Native and VM parity for responsive `style:`/`class:` `@(...)`, reactive
//! and responsive `frame:`/`gap:`, and unified `$`/`@` across layout/border/clip
//! style fields.

use mirui::ecs::World;
use mirui::types::{Dimension, Fixed};
use mirui::ui::layout::{AlignItems, FlexDirection, FlexWrap, JustifyContent, Padding, Position};
use mirui::ui::widgets::{Button, Text, TextAlign};
use mirui::ui::{ComputedRect, Style};
use mirvm::MirvmAppExt;

use crate::support::conformance::Dual;

crate::dual_module!(module {
    #[model(export)]
    pub struct Mode {
        #[observe]
        pub compact: bool,
    }

    #[model]
    impl Mode {
        pub fn new() -> Self {
            Self { compact: false }
        }

        pub fn toggle(&mut self) {
            self.compact = !self.compact;
        }
    }

    const WIDE_CARD: StylePreset = style! {
        direction: FlexDirection::Row,
        border_radius: 12,
        padding: (10.px(), 6.px()),
        bg_color: Color::rgb(30, 40, 50),
    };

    const COMPACT_CARD: StylePreset = style! {
        direction: FlexDirection::Column,
    };

    fn label_preset(wide: bool) -> StylePreset<Text> {
        if wide {
            style! {
                width: 100,
                paragraph: ParagraphStyle::new().with_align(TextAlign::End),
            }
        } else {
            style! {
                width: 60,
                paragraph: ParagraphStyle::new().with_align(TextAlign::Start),
            }
        }
    }

    fn action_preset(wide: bool) -> StylePreset<Button> {
        if wide {
            style! {
                height: 28,
                normal_color: Color::rgb(40, 120, 200),
            }
        } else {
            style! {
                height: 20,
                normal_color: Color::rgb(180, 70, 60),
            }
        }
    }

    const WIDE_CLASS: StylePreset = style! {
        bg_color: Color::rgb(10, 80, 120),
        padding: 12.px(),
    };

    const COMPACT_CLASS: StylePreset = style! {
        bg_color: Color::rgb(90, 30, 40),
        padding: 4,
    };

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_style_sheet(
            StyleSheet::new()
                .class("wide", WIDE_CLASS)
                .class("compact", COMPACT_CLASS),
        );
    }

    #[compose(export)]
    pub fn panel(mode: model!(Mode)) -> Entity {
        ui! {
            Column (
                id: "shell",
                frame: 100.pct(),
                gap: ${ if mode.compact() { (2, 4) } else { (8, 12) } },
                padding: ${ if mode.compact() { (4, 2) } else { (10, 6) } },
                wrap: ${ if mode.compact() { FlexWrap::Wrap } else { FlexWrap::NoWrap } },
                justify: ${ if mode.compact() { JustifyContent::Center } else { JustifyContent::FlexStart } },
                align: ${ if mode.compact() { AlignItems::FlexEnd } else { AlignItems::FlexStart } },
                clip_children: ${ mode.compact() }
            ) {
                View (
                    id: "style_card",
                    row_gap: 4,
                    style: @parent.width { if parent.width >= 200 { WIDE_CARD } else { COMPACT_CARD } }
                ) {
                    Text (
                        id: "label",
                        "HI",
                        style: @id(shell).width { label_preset(shell.width >= 200) }
                    )
                    Button (
                        id: "action",
                        "GO",
                        style: @id(shell).width { action_preset(shell.width >= 200) }
                    ) on Tap { mode.toggle(); }
                }
                View (
                    id: "class_box",
                    frame: @parent.width { if parent.width >= 200 { (120, 24) } else { (64, 16) } },
                    class: @parent.width { if parent.width >= 200 { "wide" } else { "compact" } }
                )
                View (
                    id: "reactive_box",
                    frame: ${ if mode.compact() { (40, 20) } else { (90, 30) } },
                    grow: ${ if mode.compact() { 2 } else { 1 } },
                    shrink: ${ if mode.compact() { 0 } else { 1 } },
                    position: ${ if mode.compact() { Position::Absolute } else { Position::Flex } },
                    border_width: ${ if mode.compact() { 2 } else { 1 } },
                    border_color: ${ if mode.compact() { Color::rgb(200, 80, 60) } else { Color::rgb(60, 140, 200) } }
                )
                View (
                    id: "responsive_box",
                    gap: @parent.width { if parent.width >= 200 { (10, 10) } else { (2, 6) } },
                    padding: @parent.width { if parent.width >= 200 { (8, 4) } else { (3, 3) } },
                    wrap: @parent.width { if parent.width >= 200 { FlexWrap::NoWrap } else { FlexWrap::Wrap } },
                    justify: @parent.width {
                        if parent.width >= 200 {
                            JustifyContent::SpaceBetween
                        } else {
                            JustifyContent::Center
                        }
                    },
                    align: @parent.width { if parent.width >= 200 { AlignItems::Center } else { AlignItems::Stretch } },
                    grow: @parent.width { if parent.width >= 200 { 1 } else { 0 } },
                    shrink: @parent.width { if parent.width >= 200 { 1 } else { 0 } },
                    position: @parent.width { if parent.width >= 200 { Position::Flex } else { Position::Absolute } },
                    clip_children: @parent.width { parent.width < 200 },
                    border_width: @parent.width { if parent.width >= 200 { 1 } else { 3 } },
                    border_color: @parent.width { if parent.width >= 200 { Color::rgb(90, 180, 90) } else { Color::rgb(220, 160, 40) } }
                )
                View (
                    id: "scalar_box",
                    frame: @parent.width { if parent.width >= 200 { 28 } else { 14 } },
                    gap: @width { if width >= 20 { 6 } else { 2 } },
                    padding: @width { if width >= 20 { 5 } else { 2 } }
                )
            }
        }
    }
});

const IDS: &[&str] = &[
    "shell",
    "style_card",
    "label",
    "action",
    "class_box",
    "reactive_box",
    "responsive_box",
    "scalar_box",
];

fn snapshot_styles(world: &World) -> Vec<String> {
    IDS.iter()
        .map(|name| {
            let e = world
                .find_by_id(name)
                .unwrap_or_else(|| panic!("missing {name}"));
            let style = world.get::<Style>(e).unwrap();
            let rect = world.get::<ComputedRect>(e).map(|r| r.0);
            let text_align = world.get::<Text>(e).map(|t| t.paragraph().align);
            let btn_normal = world.get::<Button>(e).map(|b| b.normal_color);
            format!(
                "{name}: layout={:?} bg={:?} border={:?}/{:?} radius={:?} clip={} rect={:?} align={:?} btn={:?}",
                style.layout,
                style.bg_color,
                style.border_color,
                style.border_width,
                style.border_radius,
                style.clip_children,
                rect,
                text_align,
                btn_normal,
            )
        })
        .collect()
}

fn resize_both(dual: &mut Dual, w: u16, h: u16) {
    dual.native.backend.resize(w, h);
    dual.vm.backend.resize(w, h);
    dual.step();
}

#[test]
fn responsive_style_class_frame_gap_and_layout_props_match_native_and_vm() {
    let mut dual = Dual::new(module::SOURCE, "panel", (240, 160), |app, root| {
        app.install(module::setup);
        let mode = app.add_model(module::Mode::new()).finish();
        app.compose(root, module::panel(mode));
    });
    dual.vm.install_module((dual.module, "setup")).unwrap();
    dual.step();

    // 1. Wide (240x160), compact = false
    assert_eq!(
        snapshot_styles(&dual.native.world),
        snapshot_styles(&dual.vm.world)
    );
    dual.same("wide initial");

    let card = dual.native.world.find_by_id("style_card").unwrap();
    let card_style = dual.native.world.get::<Style>(card).unwrap();
    assert_eq!(card_style.layout.direction, FlexDirection::Row);
    assert_eq!(card_style.layout.row_gap, Dimension::px(4));
    assert_eq!(card_style.border_radius, Fixed::from_int(12));
    assert_eq!(card_style.layout.padding, Padding::hv_px(10, 6));
    assert!(card_style.bg_color.is_some());

    let label = dual.native.world.find_by_id("label").unwrap();
    assert_eq!(
        dual.native
            .world
            .get::<Text>(label)
            .unwrap()
            .paragraph()
            .align,
        TextAlign::End
    );
    let class_box = dual.native.world.find_by_id("class_box").unwrap();
    assert_eq!(
        dual.native
            .world
            .get::<Style>(class_box)
            .unwrap()
            .layout
            .padding,
        Padding::px(12)
    );
    assert_eq!(
        dual.native
            .world
            .get::<Style>(class_box)
            .unwrap()
            .layout
            .width,
        Dimension::px(120)
    );

    // 2. Resize to narrow (160x160): responsive style withdraws border_radius/padding/bg_color,
    //    class switches to "compact", frame/gap/layout props flip immediately in the same frame.
    resize_both(&mut dual, 160, 160);
    assert_eq!(
        snapshot_styles(&dual.native.world),
        snapshot_styles(&dual.vm.world)
    );
    dual.same("narrow resize");

    let card_style = dual.native.world.get::<Style>(card).unwrap();
    assert_eq!(card_style.layout.direction, FlexDirection::Column);
    assert_eq!(card_style.layout.row_gap, Dimension::px(4));
    assert_eq!(card_style.border_radius, Fixed::ZERO);
    assert_eq!(card_style.layout.padding, Padding::default());
    assert_eq!(card_style.bg_color, None);
    assert_eq!(
        dual.native
            .world
            .get::<Text>(label)
            .unwrap()
            .paragraph()
            .align,
        TextAlign::Start
    );
    let class_style = dual.native.world.get::<Style>(class_box).unwrap();
    assert_eq!(class_style.layout.padding, Padding::px(4));
    assert_eq!(class_style.layout.width, Dimension::px(64));
    assert_eq!(class_style.layout.height, Dimension::px(16));

    let resp = dual.native.world.find_by_id("responsive_box").unwrap();
    let resp_style = dual.native.world.get::<Style>(resp).unwrap();
    assert_eq!(resp_style.layout.row_gap, Dimension::px(2));
    assert_eq!(resp_style.layout.column_gap, Dimension::px(6));
    assert_eq!(resp_style.layout.padding, Padding::px(3));
    assert_eq!(resp_style.layout.wrap, FlexWrap::Wrap);
    assert_eq!(resp_style.layout.justify, JustifyContent::Center);
    assert_eq!(resp_style.layout.align, AlignItems::Stretch);
    assert_eq!(resp_style.layout.position, Position::Absolute);
    assert!(resp_style.clip_children);
    assert_eq!(resp_style.border_width, Fixed::from_int(3));

    let scalar = dual.native.world.find_by_id("scalar_box").unwrap();
    let scalar_style = dual.native.world.get::<Style>(scalar).unwrap();
    assert_eq!(scalar_style.layout.width, Dimension::px(14));
    assert_eq!(scalar_style.layout.height, Dimension::px(14));
    assert_eq!(scalar_style.layout.row_gap, Dimension::px(2));
    assert_eq!(scalar_style.layout.column_gap, Dimension::px(2));
    assert_eq!(scalar_style.layout.padding, Padding::px(2));

    // 3. Toggle reactive model state (compact = true) in both Native and VM
    dual.tap("action");
    assert_eq!(
        snapshot_styles(&dual.native.world),
        snapshot_styles(&dual.vm.world)
    );
    dual.same("compact reactive toggle");

    let shell = dual.native.world.find_by_id("shell").unwrap();
    let shell_style = dual.native.world.get::<Style>(shell).unwrap();
    assert_eq!(shell_style.layout.row_gap, Dimension::px(2));
    assert_eq!(shell_style.layout.column_gap, Dimension::px(4));
    assert_eq!(shell_style.layout.padding, Padding::hv_px(4, 2));
    assert_eq!(shell_style.layout.wrap, FlexWrap::Wrap);
    assert_eq!(shell_style.layout.justify, JustifyContent::Center);
    assert_eq!(shell_style.layout.align, AlignItems::FlexEnd);
    assert!(shell_style.clip_children);

    // 4. Resize back to wide (240x160): responsive style/class re-applies cleanly
    resize_both(&mut dual, 240, 160);
    assert_eq!(
        snapshot_styles(&dual.native.world),
        snapshot_styles(&dual.vm.world)
    );
    dual.same("wide restore");
    assert_eq!(
        dual.native.world.get::<Style>(card).unwrap().border_radius,
        Fixed::from_int(12)
    );
    assert_eq!(
        dual.native
            .world
            .get::<Style>(class_box)
            .unwrap()
            .layout
            .padding,
        Padding::px(12)
    );
}

crate::dual_module!(primitives {
    #[model(export)]
    pub struct PrimState {
        #[observe]
        pub alt: bool,
    }

    #[model]
    impl PrimState {
        pub fn new() -> Self {
            Self { alt: false }
        }

        pub fn flip(&mut self) {
            self.alt = !self.alt;
        }
    }

    const EMPTY_PRESET: StylePreset = style! {};

    const SQUARE_PRESET: StylePreset = style! {
        align_self: AlignItems::FlexEnd,
        aspect_ratio: AspectRatio::SQUARE,
    };

    const PINNED_PRESET: StylePreset = style! {
        inset: (12.px(), 8.px()),
    };

    #[compose(export)]
    pub fn primitives_panel(state: model!(PrimState)) -> Entity {
        ui! {
            Column (
                id: "stage",
                frame: 100.pct(),
                align: AlignItems::FlexStart
            ) {
                View (
                    id: "self_centered",
                    frame: (60.px(), 20.px()),
                    align_self: AlignItems::Center
                )
                View (
                    id: "self_reactive",
                    frame: (40.px(), 20.px()),
                    align_self: ${ if state.alt() { Some(AlignItems::FlexEnd) } else { Some(AlignItems::Center) } }
                )
                View (
                    id: "ratio_box",
                    width: 80.px(),
                    aspect_ratio: ${ if state.alt() { Fixed::from_ratio(4, 1) } else { Fixed::from_ratio(2, 1) } }
                )
                View (
                    id: "preset_ratio",
                    width: 30.px(),
                    style: @parent.width { if parent.width >= 180 { SQUARE_PRESET } else { EMPTY_PRESET } }
                )
                View (
                    id: "abs_overlay",
                    frame: (100.px(), 60.px())
                ) {
                    View (id: "inset_fill", style: PINNED_PRESET)
                    View (
                        id: "corner_badge",
                        right: 6.px(),
                        bottom: 4.px(),
                        width: 24.px(),
                        aspect_ratio: 2
                    )
                    View (
                        id: "dyn_inset",
                        inset: ${ if state.alt() { (4.px(), 2.px()) } else { (10.px(), 10.px()) } }
                    )
                }
                Button (id: "flip", "FLIP", frame: (40.px(), 20.px())) on Tap { state.flip(); }
            }
        }
    }
});

#[test]
fn align_self_inset_right_bottom_and_aspect_ratio_match_native_and_vm() {
    use mirui::types::Rect;

    let mut dual = Dual::new(
        primitives::SOURCE,
        "primitives_panel",
        (200, 200),
        |app, root| {
            let state = app.add_model(primitives::PrimState::new()).finish();
            app.compose(root, primitives::primitives_panel(state));
        },
    );
    dual.step();

    let rect_of = |world: &World, id: &str| {
        world
            .get::<ComputedRect>(world.find_by_id(id).unwrap())
            .unwrap()
            .0
    };

    for id in [
        "self_centered",
        "self_reactive",
        "ratio_box",
        "preset_ratio",
        "inset_fill",
        "corner_badge",
        "dyn_inset",
    ] {
        assert_eq!(
            rect_of(&dual.native.world, id),
            rect_of(&dual.vm.world, id),
            "initial rect mismatch for {id}"
        );
    }
    dual.same("layout props initial");

    // Verify exact geometry
    assert_eq!(
        rect_of(&dual.native.world, "self_centered"),
        Rect::new(70, 0, 60, 20)
    );
    assert_eq!(
        rect_of(&dual.native.world, "self_reactive"),
        Rect::new(80, 20, 40, 20)
    );
    assert_eq!(
        rect_of(&dual.native.world, "ratio_box"),
        Rect::new(0, 40, 80, 40)
    );
    assert_eq!(
        rect_of(&dual.native.world, "preset_ratio"),
        Rect::new(170, 80, 30, 30)
    );

    let overlay = rect_of(&dual.native.world, "abs_overlay");
    assert_eq!(
        rect_of(&dual.native.world, "inset_fill"),
        Rect::new(overlay.x.to_int() + 12, overlay.y.to_int() + 8, 76, 44)
    );
    assert_eq!(
        rect_of(&dual.native.world, "corner_badge"),
        Rect::new(
            overlay.x.to_int() + 100 - 6 - 24,
            overlay.y.to_int() + 60 - 4 - 12,
            24,
            12
        )
    );
    assert_eq!(
        rect_of(&dual.native.world, "dyn_inset"),
        Rect::new(overlay.x.to_int() + 10, overlay.y.to_int() + 10, 80, 40)
    );

    // Flip reactive state: align_self -> FlexEnd, ratio_box -> 4:1 (80x20), dyn_inset -> (4, 2) (92x56)
    dual.tap("flip");
    for id in [
        "self_centered",
        "self_reactive",
        "ratio_box",
        "preset_ratio",
        "inset_fill",
        "corner_badge",
        "dyn_inset",
    ] {
        assert_eq!(
            rect_of(&dual.native.world, id),
            rect_of(&dual.vm.world, id),
            "flipped rect mismatch for {id}"
        );
    }
    dual.same("layout props flipped");
    assert_eq!(
        rect_of(&dual.native.world, "self_reactive"),
        Rect::new(160, 20, 40, 20)
    );
    assert_eq!(
        rect_of(&dual.native.world, "ratio_box"),
        Rect::new(0, 40, 80, 20)
    );
    let overlay2 = rect_of(&dual.native.world, "abs_overlay");
    assert_eq!(
        rect_of(&dual.native.world, "dyn_inset"),
        Rect::new(overlay2.x.to_int() + 4, overlay2.y.to_int() + 2, 92, 56)
    );

    // Resize below 180px: SQUARE_PRESET withdraws both align_self and sparse AspectRatio component!
    resize_both(&mut dual, 160, 200);
    assert!(
        dual.native
            .world
            .get::<mirui::ui::AspectRatio>(dual.native.world.find_by_id("preset_ratio").unwrap())
            .is_none()
    );
    assert!(
        dual.vm
            .world
            .get::<mirui::ui::AspectRatio>(dual.vm.world.find_by_id("preset_ratio").unwrap())
            .is_none()
    );
    assert_eq!(
        rect_of(&dual.native.world, "preset_ratio"),
        rect_of(&dual.vm.world, "preset_ratio")
    );
    dual.same("layout props withdrawn preset");
}

crate::dual_module!(grid_parity_mod {
    #[model(export)]
    pub struct GridState {
        #[observe]
        pub compact: bool,
    }

    #[model]
    impl GridState {
        pub fn new() -> Self {
            Self { compact: false }
        }

        pub fn toggle(&mut self) {
            self.compact = !self.compact;
        }
    }

    #[compose(export)]
    pub fn panel(state: model!(GridState)) -> Entity {
        ui! {
            Column (
                id: "root_col",
                frame: 100.pct(),
                padding: 10,
                gap: 8,
                bg_color: Color::rgb(12, 16, 22)
            ) {
                // 1. Heterogeneous tracks + col_span + explicit row_height + bare Text & Button
                Grid (
                    id: "hetero_grid",
                    frame: (100.pct(), Dimension::Content),
                    columns: [Track::fixed(40), Track::auto(), Track::flex(1)],
                    gap: 6,
                    row_height: 24
                ) {
                    View (id: "g_fix", bg_color: Color::rgb(220, 80, 80))
                    Text (
                        id: "g_auto",
                        "Tag",
                        font_size: 12,
                        text_color: Color::rgb(240, 240, 240)
                    )
                    Button (id: "g_btn", "OK") on Tap { state.toggle(); }
                    View (
                        id: "g_span",
                        col_span: ${ if state.compact() { 3u16 } else { 2u16 } },
                        bg_color: Color::rgb(60, 140, 240)
                    )
                    View (id: "g_tail", bg_color: Color::rgb(80, 200, 120))
                }
                // 2. Adaptive grid responding seamlessly to viewport width without @(...)
                Grid (
                    id: "adapt_grid",
                    frame: (100.pct(), Dimension::Content),
                    columns: Track::adaptive(100),
                    gap: 8
                ) {
                    View (id: "a0", height: 20, bg_color: Color::rgb(180, 120, 240))
                    View (id: "a1", height: 28, bg_color: Color::rgb(240, 180, 90))
                    View (id: "a2", height: 20, bg_color: Color::rgb(90, 210, 200))
                }
                // 3. Reactive & responsive columns binding
                Grid (
                    id: "resp_grid",
                    frame: (100.pct(), Dimension::Content),
                    columns: @parent.width { if parent.width < 180 { GridColumns::count(1) } else { GridColumns::count(2) } },
                    gap: 4,
                    row_height: 16
                ) {
                    View (id: "r0", bg_color: Color::rgb(120, 160, 220))
                    View (id: "r1", bg_color: Color::rgb(220, 160, 120))
                }
            }
        }
    }
});

#[test]
fn grid_columns_tracks_col_span_and_responsive_match_native_and_vm() {
    let mut dual = Dual::new(grid_parity_mod::SOURCE, "panel", (260, 220), |app, root| {
        let state = app.add_model(grid_parity_mod::GridState::new()).finish();
        app.compose(root, grid_parity_mod::panel(state));
    });
    dual.step();

    let rect_of = |world: &World, id: &str| {
        world
            .get::<ComputedRect>(world.find_by_id(id).unwrap())
            .unwrap()
            .0
    };

    for id in [
        "g_fix", "g_auto", "g_btn", "g_span", "g_tail", "a0", "a1", "a2", "r0", "r1",
    ] {
        assert_eq!(
            rect_of(&dual.native.world, id),
            rect_of(&dual.vm.world, id),
            "initial rect mismatch for {id}"
        );
    }
    dual.same("grid initial 260px");

    // Verify adaptive grid chose 2 columns at inner width 240 ((240+8)/(100+8)=2)
    let a0 = rect_of(&dual.native.world, "a0");
    let a1 = rect_of(&dual.native.world, "a1");
    let a2 = rect_of(&dual.native.world, "a2");
    assert_eq!(a0.y, a1.y);
    assert!(a2.y > a0.y);
    assert_eq!(a0.h, Fixed::from_int(20));
    assert_eq!(a1.h, Fixed::from_int(28));
    assert_eq!(
        rect_of(&dual.native.world, "r0").y,
        rect_of(&dual.native.world, "r1").y
    );

    // Tap g_btn to toggle reactive col_span (2 -> 3)
    dual.tap("g_btn");
    assert!(rect_of(&dual.native.world, "g_tail").y > rect_of(&dual.native.world, "g_span").y);
    assert_eq!(
        rect_of(&dual.native.world, "g_span"),
        rect_of(&dual.vm.world, "g_span")
    );
    assert_eq!(
        rect_of(&dual.native.world, "g_tail"),
        rect_of(&dual.vm.world, "g_tail")
    );
    dual.same("grid reactive col_span=3");

    // Resize narrow (160px -> inner 140px): adaptive grid & responsive grid both collapse to 1 column
    resize_both(&mut dual, 160, 260);
    assert!(rect_of(&dual.native.world, "a1").y > rect_of(&dual.native.world, "a0").y);
    assert!(rect_of(&dual.native.world, "r1").y > rect_of(&dual.native.world, "r0").y);
    dual.same("grid narrow 160px");
}
