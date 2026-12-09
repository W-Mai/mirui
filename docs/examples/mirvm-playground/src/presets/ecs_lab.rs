use mirui::ecs::DeltaTimeMs;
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
        self.beats = self.beats + 1;
    }
}

#[event]
fn trigger_pulse(delay: i32, rows: query!(Entity, mut Beacon)) {
    for (_, beacon) in rows {
        beacon.elapsed = delay;
    }
}

#[system(export)]
fn charge(
    rows: query!(Entity, mut Beacon),
    dt: res!(DeltaTimeMs),
    commands: commands!(),
) {
    for (entity, beacon) in rows {
        beacon.elapsed = beacon.elapsed + dt.0 as i32;
        if beacon.elapsed >= 1600 {
            beacon.elapsed = 0;
            beacon.pulses = beacon.pulses + 1;
            commands.insert(entity, Pulse(SNAPPY.motion(Fixed::from_int(32), Fixed::from_int(192))));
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
    for (beat, style) in rows {
        if beat.count != pace.beats() {
            beat.count = pace.beats();
            style.layout.width = Dimension::Px(Fixed::from_int(8 + (beat.count % 4) * 8));
        }
    }
}

#[install(export)]
pub fn setup(app: &mut Setup<'_>, pace: model!(Pace)) {
    app.with_style_sheet(
        StyleSheet::new().class(
            "beacon-shell",
            style!(
                bg_color: ColorToken::Surface,
                border: (ColorToken::Outline, 1),
                border_radius: 14
            )
        )
    );
    app.add_system(charge::system());
    app.add_system(Pulse::system());
    app.add_system(show_beat::system(pace.clone()));
    app.add_timer(heartbeat::timer(pace));
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Column (
            id: "beacon-card",
            class: "beacon-shell",
            width: Dimension::FULL,
            padding: 14,
            gap: 12
        ) {
            Row (
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween,
                width: Dimension::FULL
            ) {
                Text (font_size: 17, text_color: ColorToken::OnSurface, t!("ecs.title"))
                Row (gap: 6, align: AlignItems::Center) [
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
                    Text (font_size: 10, text_color: ColorToken::OnSurfaceVariant, t!("ecs.beat"))
                }
            }
            Stack (
                width: Dimension::FULL,
                height: 78,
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
                    frame: (32, 32),
                    border_radius: 9,
                    bg_color: ColorToken::Primary
                ) [
                    Beacon { elapsed: 1600, pulses: 0 },
                    TransformOrigin::CENTRE,
                    WidgetTransform3D(
                        Transform3D::rotate_y_perspective(Fixed::from_int(12), Fixed::from_int(160)),
                    ),
                    HitTarget,
                ] on Tap(trigger_pulse::callback(1600))
            }
            Text (
                font_size: 12,
                text_color: ColorToken::OnSurfaceVariant,
                t!("ecs.caption")
            )
            Button (height: 32, width: Dimension::FULL, t!("ecs.pulse")) on Tap(trigger_pulse::callback(1600))
        }
    }
}

#[preview(name = "Beacon · Dark", size = (360, 260), theme = "dark")]
#[preview(name = "Beacon · Light", size = (360, 260), theme = "light")]
pub fn ecs_preview() -> Entity {
    ui! { panel() }
}
