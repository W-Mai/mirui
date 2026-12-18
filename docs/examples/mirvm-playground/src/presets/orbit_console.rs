use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::{Canvas, Slider, Switch, Text};

#[model(export)]
pub struct OrbitState {
    #[observe]
    pub angle: i32,
    #[observe]
    pub speed: Fixed,
    #[observe]
    pub paused: bool,
}

#[model]
impl OrbitState {
    pub fn new() -> Self {
        Self {
            angle: 24,
            speed: 3.into(),
            paused: false,
        }
    }

    pub fn tick(&mut self) {
        if !self.paused {
            self.angle = (self.angle + self.speed.to_int().max(1)) % 360;
        }
    }

    pub fn set_speed(&mut self, v: Fixed) {
        self.speed = v.clamp(Fixed::ONE, 12.into());
    }

    pub fn set_paused(&mut self, p: bool) {
        self.paused = p;
    }
}

#[component]
struct OrbitScope;

#[timer(every = 33, export)]
fn orbit_tick(state: model!(OrbitState)) {
    state.tick();
}

#[system(order = Animation, export)]
fn paint_orbit(
    state: model!(OrbitState),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with OrbitScope;),
) {
    let a: Fixed = state.angle().into();
    let b: Fixed = ((state.angle() * 2 + 120) % 360).into();
    let primary = theme.resolve(ColorToken::Primary);
    let secondary = theme.resolve(ColorToken::Secondary);
    let outline = theme.resolve(ColorToken::Outline);
    let surface = theme.resolve(ColorToken::SurfaceVariant);

    for (mut canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let cx = w / 2;
        let cy = h / 2;
        let r2 = (w.min(h) / 2 - Fixed::from_int(6)).max(Fixed::ZERO);
        let r1 = r2 * 3 / 5;
        let x1 = cx + Fixed::cos_deg(a) * r1;
        let y1 = cy + Fixed::sin_deg(a) * r1;
        let x2 = cx + Fixed::cos_deg(b) * r2;
        let y2 = cy + Fixed::sin_deg(b) * r2;

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);
        canvas.stroke_circle(cx, cy, r1, 1, outline);
        canvas.stroke_circle(cx, cy, r2, 1, outline);
        canvas.arc(cx, cy, r2, a, a + Fixed::from(75), 3, primary);
        canvas.line(cx, cy, x1, y1, 1, outline);
        canvas.line(x1, y1, x2, y2, 2, secondary);
        canvas.fill_circle(cx, cy, (r2 / 4).min(8.into()), primary);
        canvas.fill_circle(x1, y1, 5, secondary);
        canvas.fill_circle(x2, y2, 4, ColorToken::OnSurface);
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(OrbitState)) {
    app.add_timer(orbit_tick::timer(state.clone()));
    app.add_system(paint_orbit::system(state));
}

#[compose(export)]
pub fn panel(state: model!(OrbitState)) -> Entity {
    ui! {
        Column (
            id: "console",
            container: true,
            frame: Dimension::FULL,
            padding: @(id(console).width, id(console).height) { Padding::all((console.width.min(console.height) / 18).clamp(3.into(), 14.into())) },
            row_gap: @(id(console).height) { (console.height / 22).clamp(2.into(), 10.into()) },
            bg_color: ColorToken::Surface,
            border: (ColorToken::Outline, 1),
            border_radius: 10
        ) {
            Row (
                visible: @(width, height) { width >= 112 && height >= 100 },
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Text (
                    visible: @width { width >= 218 },
                    font_size: 13,
                    text_color: ColorToken::OnSurface,
                    "ORBIT CONSOLE"
                )
                Text (
                    capacity: 16,
                    font_size: 11,
                    text_color: ColorToken::Primary,
                    ${ format_args!("PHASE {:03} deg", state.angle()) }
                )
            }
            Canvas (width: Dimension::FULL, grow: 1) [
                OrbitScope,
            ]
            Row (width: Dimension::FULL, gap: 5, align: AlignItems::Center) {
                Text (
                    visible: @width { width >= 180 },
                    font_size: 11,
                    text_color: ColorToken::OnSurfaceVariant,
                    "Speed"
                )
                Slider (
                    grow: 1,
                    height: 20,
                    min: 1,
                    max: 12,
                    value: ${ state.speed() }
                ) on ValueChanged { state.set_speed(event.new); }
                Switch (
                    width: @width { if width < 100 { 26 } else { 42 } },
                    height: 22,
                    off_color: ColorToken::Outline,
                    on: ${ !state.paused() }
                ) on Toggled { state.set_paused(!event.now); }
            }
        }
    }
}

#[preview(name = "Console · 380", size = (380, 280), theme = "dark")]
#[preview(name = "Watch · 240", size = (240, 240), theme = "dark")]
pub fn orbit_preview(state: model!(OrbitState)) -> Entity {
    ui! {
        panel (state)
    }
}
