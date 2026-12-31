use mirui::ecs::DeltaTimeMs;
use mirui::input::event::scroll::{ScrollAxis, ScrollConfig};
use mirui::prelude::*;
use mirui::t;
use mirui::types::Transform3D;
use mirui::ui::IgnoreHitTest;
use mirui::ui::widgets::{Button, DropShadow, Text, TransformOrigin, WidgetTransform3D};

// The panel is the preview entry point. Setup supplies the card's class rule.
#[component]
struct Beacon {
    elapsed: i32,
    pulses: i32,
}

#[component]
struct Beat {
    count: i32,
}

#[model]
pub struct Pace {
    #[observe]
    pub beats: i32,
}

#[model]
impl Pace {
    pub fn new() -> Self {
        Self { beats: 0 }
    }

    pub fn beat(&mut self) {
        self.beats += 1;
    }
}

#[event]
fn trigger_pulse(delay: i32, rows: query!(Entity, mut Beacon)) {
    for (_, mut beacon) in rows {
        beacon.elapsed = delay;
    }
}

#[system(export)]
fn charge(rows: query!(Entity, mut Beacon), dt: res!(DeltaTimeMs), commands: commands!()) {
    for (entity, mut beacon) in rows {
        beacon.elapsed += dt.0 as i32;
        if beacon.elapsed >= 1600 {
            beacon.elapsed = 0;
            beacon.pulses += 1;
            commands.insert(entity, Pulse(SNAPPY.motion(32.into(), 192.into())));
        }
    }
}

#[animate(component = Pulse, export)]
fn stretch(value: motion!(), style: component!(mut Style)) {
    style.layout.width = Dimension::Px(value);
}

#[timer(every = 250, export)]
fn heartbeat(pace: model!(Pace)) {
    pace.beat();
}

#[system(export)]
fn show_beat(pace: model!(Pace), rows: query!(mut Beat, mut Style)) {
    for (mut beat, mut style) in rows {
        if beat.count != pace.beats() {
            beat.count = pace.beats();
            style.layout.width = Dimension::Px((8 + (beat.count % 4) * 8).into());
        }
    }
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>, pace: model!(Pace)) {
    app.with_style_sheet(StyleSheet::new().class(
        "beacon-shell",
        style!(
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 14
        ),
    ));
    app.add_system(charge::system());
    app.add_system(Pulse::system());
    app.add_system(show_beat::system(pace.clone()));
    app.add_timer(heartbeat::timer(pace));
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Scroll (frame: Dimension::FULL) [
            ScrollConfig {
                direction: ScrollAxis::Both,
                ..Default::default()
            },
        ] {
            Column (
                min_width: 112,
                min_height: 128,
                id: "beacon-card",
                class: "beacon-shell",
                frame: Dimension::FULL,
                justify: JustifyContent::Center,
                padding: 8,
                gap: 6
            ) {
                Row (
                    align: AlignItems::Center,
                    justify: JustifyContent::SpaceBetween,
                    width: Dimension::FULL
                ) {
                    Text (
                        font_size: @id("beacon-card").width as width { if width < 200 { 12_u16 } else { 17_u16 } },
                        text_color: ColorToken::OnSurface,
                        t!("ecs.title")
                    )
                    Row (
                        visible: @id("beacon-card").width as width { width >= 204 },
                        gap: 6,
                        align: AlignItems::Center
                    ) [
                        IgnoreHitTest,
                    ] {
                        Stack (frame: (32, 6)) {
                            View (
                                id: "beat",
                                frame: (8, 6),
                                border_radius: 3,
                                bg_color: ColorToken::Success
                            ) [
                                Beat { count: 0 },
                            ]
                        }
                        Text (
                            font_size: 10,
                            text_color: ColorToken::OnSurfaceVariant,
                            t!("ecs.beat")
                        )
                    }
                }
                Stack (
                    width: Dimension::FULL,
                    height: @(parent.width, parent.height) { if parent.width < 200 || parent.height < 180 { 52 } else { 78 } },
                    border_radius: 10,
                    bg_color: ColorToken::SurfaceVariant,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center
                ) {
                    View () [
                        DropShadow::new(id("beacon")).with_offset(0, 4).with_blur_radius(4).with_opacity(110),
                        IgnoreHitTest,
                    ]
                    View (
                        id: "beacon",
                        max_width: @id("beacon-card").width as width { width - Fixed::from_int(32) },
                        frame: 32,
                        border_radius: 9,
                        bg_color: ColorToken::Primary
                    ) [
                        Beacon { elapsed: 1600, pulses: 0 },
                        TransformOrigin::CENTER,
                        WidgetTransform3D(Transform3D::rotate_y_perspective(12.into(), 160.into())),
                        HitTarget,
                    ] on Tap(trigger_pulse::callback(1600))
                }
                Text (
                    visible: @(parent.width, parent.height) { parent.width >= 210 && parent.height >= 190 },
                    font_size: 12,
                    text_color: ColorToken::OnSurfaceVariant,
                    t!("ecs.caption")
                )
                Button (frame: (Dimension::FULL, 32), t!("ecs.pulse")) on Tap(trigger_pulse::callback(1600))
            }
        }
    }
}

#[preview(name = "Beacon · Dark", size = (360, 260), theme = "dark")]
#[preview(name = "Beacon · Light", size = (360, 260), theme = "light")]
pub fn ecs_preview() -> Entity {
    ui! {
        panel ()
    }
}
