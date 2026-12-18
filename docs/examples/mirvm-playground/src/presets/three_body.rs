use mirui::prelude::*;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::{Button, Canvas, Text};

#[model(export)]
pub struct WaveState {
    #[observe]
    pub phase: i32,
    #[observe]
    pub count: i32,
    #[observe]
    pub running: bool,
}

#[model]
impl WaveState {
    pub fn new() -> Self {
        Self {
            phase: 0,
            count: 9,
            running: true,
        }
    }

    pub fn step(&mut self) {
        if self.running {
            self.phase = (self.phase + 5) % 360;
        }
    }

    pub fn toggle(&mut self) {
        self.running = !self.running;
    }

    pub fn cycle_count(&mut self) {
        self.count = if self.count >= 15 { 5 } else { self.count + 2 };
    }
}

#[component]
struct WaveField;

#[timer(every = 33, export)]
fn wave_tick(state: model!(WaveState)) {
    state.step();
}

#[system(order = Animation, export)]
fn paint_wave(
    state: model!(WaveState),
    theme: res!(Theme),
    rows: query!(mut Canvas, ComputedRect; with WaveField;),
) {
    let phase = state.phase();
    let count = state.count();
    let primary = theme.resolve(ColorToken::Primary);
    let secondary = theme.resolve(ColorToken::Secondary);
    let surface = theme.resolve(ColorToken::SurfaceVariant);
    let outline = theme.resolve(ColorToken::Outline);

    for (mut canvas, rect) in rows {
        let w = rect.0.w;
        let h = rect.0.h;
        let margin: Fixed = 8.into();
        let cy = h / 2;
        let amp = h / 3;
        let step_x = w / (count + 1);
        let dot = (step_x / 3).clamp(1.into(), 5.into());

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 8, surface);
        canvas.line(margin, cy, w - margin, cy, 1, outline);

        let mut prev_x = Fixed::ZERO;
        let mut prev_y = cy;
        for i in 0..count {
            let x = step_x * (i + 1);
            let a: Fixed = ((phase + i * 32) % 360).into();
            let b: Fixed = ((phase * 2 + i * 48) % 360).into();
            let y1 = cy + Fixed::sin_deg(a) * amp;
            let y2 = cy + Fixed::cos_deg(b) * (amp / 2);
            if i > 0 {
                canvas.line(prev_x, prev_y, x, y1, 2, primary);
            }
            canvas.line(x, cy, x, y2, 1, outline);
            canvas.fill_circle(x, y1, dot, primary);
            canvas.fill_circle(x, y2, dot.min(3.into()), secondary);
            prev_x = x;
            prev_y = y1;
        }
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, state: model!(WaveState)) {
    app.add_timer(wave_tick::timer(state.clone()));
    app.add_system(paint_wave::system(state));
}

#[compose(export)]
pub fn panel(state: model!(WaveState)) -> Entity {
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
                    "SIGNAL SCOPE"
                )
                Text (
                    capacity: 20,
                    font_size: 11,
                    text_color: ColorToken::Primary,
                    ${ format_args!("{} nodes · {} deg", state.count(), state.phase()) }
                )
            }
            Canvas (width: Dimension::FULL, grow: 1) [
                WaveField,
            ]
            Row (
                width: Dimension::FULL,
                gap: 4,
                font_size: @width { if width < 96 { 8_u16 } else { 11_u16 } }
            ) {
                Button (
                    grow: 1,
                    height: 28,
                    border_radius: 6,
                    padding: 0,
                    ${ if state.running() { "Pause" } else { "Run" } }
                ) on Tap { state.toggle(); }
                Button (grow: 1, height: 28, border_radius: 6, padding: 0, "Nodes") on Tap { state.cycle_count(); }
            }
        }
    }
}

#[preview(name = "Scope · Dark", size = (380, 260), theme = "dark")]
#[preview(name = "Scope · Watch", size = (240, 240), theme = "dark")]
pub fn scope_preview(state: model!(WaveState)) -> Entity {
    ui! {
        panel (state)
    }
}
