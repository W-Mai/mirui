use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::types::Transform3D;
use mirui::ui::IgnoreHitTest;
use mirui::ui::widgets::{
    BackgroundBlur, Button, DropShadow, Slider, Text, TransformOrigin, WidgetTransform3D,
};

#[model(export)]
pub struct GlassState {
    #[observe]
    pub dark: bool,
    #[observe]
    pub tilt: Fixed,
    #[observe]
    pub blur: Fixed,
}

#[model]
impl GlassState {
    pub fn new() -> Self {
        Self {
            dark: true,
            tilt: 14.into(),
            blur: 6.into(),
        }
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub fn set_tilt(&mut self, v: Fixed) {
        self.tilt = v.clamp((-32).into(), 32.into());
    }

    pub fn set_blur(&mut self, v: Fixed) {
        self.blur = v.clamp(Fixed::ZERO, 16.into());
    }
}

#[event]
fn toggle_theme(state: model!(GlassState), theme: res!(Theme), commands: commands!()) {
    if theme.id().as_str() == "dark" {
        commands.set_theme("light");
        state.set_dark(false);
    } else {
        commands.set_theme("dark");
        state.set_dark(true);
    }
}

#[component]
struct TiltCard;

#[component]
struct FrostedPill;

#[system(order = Animation, export)]
fn sync_glass(
    state: model!(GlassState),
    theme: res!(Theme),
    cards: query!(mut WidgetTransform3D; with TiltCard;),
    pills: query!(mut BackgroundBlur; with FrostedPill;),
) {
    let is_dark = theme.id().as_str() == "dark";
    if state.dark() != is_dark {
        state.set_dark(is_dark);
    }
    let angle = state.tilt();
    let radius = state.blur();
    for mut xform in cards {
        xform.0 = Transform3D::rotate_y_perspective(angle, 220.into());
    }
    for mut blur in pills {
        blur.radius = radius;
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(GlassState)) {
    app.add_system(sync_glass::system(state));
}

#[compose(export)]
pub fn panel(state: model!(GlassState)) -> Entity {
    ui! {
        Scroll (frame: Dimension::FULL) [
            ScrollConfig {
                direction: ScrollAxis::Both,
                ..Default::default()
            },
        ] {
            Column (
                min_width: 128,
                min_height: 128,
                frame: Dimension::FULL,
                id: "glass",
                padding: @(width, height) { Padding::all((width.min(height) / 18).clamp(4.into(), 14.into())) },
                row_gap: @height { (height / 30).clamp(3.into(), 8.into()) },
                bg_color: ColorToken::Surface,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) {
                Row (
                    width: Dimension::FULL,
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween
                ) {
                    Text (
                        visible: @id(glass).width { glass.width >= 228 },
                        font_size: 13,
                        text_color: ColorToken::OnSurface,
                        "GLASS & 3D THEME"
                    )
                    Button (
                        height: @id(glass).height { if glass.height < 180 { 20 } else { 26 } },
                        padding: (10, 2),
                        border_radius: 6,
                        font_size: 10,
                        ${ if state.dark() { "Switch Light" } else { "Switch Dark" } }
                    ) on Tap(toggle_theme::callback(state))
                }
                Stack (
                    id: "glass_stage",
                    width: Dimension::FULL,
                    grow: 1,
                    border_radius: 10,
                    bg_color: ColorToken::SurfaceVariant,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center
                ) {
                    View () [
                        DropShadow::new(id("glass_card"))
                            .with_offset(0, 8)
                            .with_blur_radius(8)
                            .with_opacity(110),
                        IgnoreHitTest,
                    ]
                    Column (
                        id: "glass_card",
                        width: @parent.width { (parent.width - Fixed::from_int(14)).min(184.into()) },
                        height: @parent.height { (parent.height * 2 / 3).min(78.into()) },
                        padding: @parent.height { if parent.height < 110 { Padding::all(5) } else { Padding::all(12) } },
                        gap: 4,
                        border_radius: 10,
                        bg_color: ColorToken::Primary,
                        justify: JustifyContent::FlexStart
                    ) [
                        TiltCard,
                        TransformOrigin::CENTER,
                        WidgetTransform3D(Transform3D::IDENTITY),
                    ] {
                        Text (
                            font_size: @id(glass_stage).width { if glass_stage.width < 200 { 10_u16 } else { 13_u16 } },
                            text_color: ColorToken::OnPrimary,
                            "MIRUI 3D CARD"
                        )
                        Text (
                            capacity: 32,
                            font_size: @id(glass_stage).width { if glass_stage.width < 200 { 8_u16 } else { 10_u16 } },
                            text_color: ColorToken::OnPrimary,
                            ${
                                format_args!(
                                    "Tilt {} deg · Blur {}px", state.tilt().to_int(), state.blur().to_int()
                                )
                            }
                        )
                    }
                    Column (
                        frame: Dimension::FULL,
                        padding: @parent.height { if parent.height < 118 { Padding::ZERO } else { Padding::all(8) } },
                        align: AlignItems::Center,
                        justify: JustifyContent::FlexEnd
                    ) [
                        IgnoreHitTest,
                    ] {
                        Row (
                            padding: (6, 2),
                            border_radius: 8,
                            border: (ColorToken::Outline, 1)
                        ) [
                            FrostedPill,
                            BackgroundBlur::new(Fixed::from(6)),
                            IgnoreHitTest,
                        ] {
                            Text (
                                font_size: 10,
                                text_color: ColorToken::OnSurface,
                                "FROSTED GLASS"
                            )
                        }
                    }
                }
                Row (width: Dimension::FULL, gap: 4, align: AlignItems::Center) {
                    Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "3D")
                    Slider (
                        grow: 1,
                        height: 18,
                        min: -32,
                        max: 32,
                        value: ${ state.tilt() }
                    ) on ValueChanged { state.set_tilt(event.new); }
                    Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, "Blur")
                    Slider (
                        grow: 1,
                        height: 18,
                        min: 0,
                        max: 16,
                        value: ${ state.blur() }
                    ) on ValueChanged { state.set_blur(event.new); }
                }
            }
        }
    }
}

#[preview(name = "Glass · Dark", size = (380, 260), theme = "dark")]
#[preview(name = "Glass · Light", size = (380, 260), theme = "light")]
pub fn glass_preview(state: model!(GlassState)) -> Entity {
    ui! {
        panel (state)
    }
}
