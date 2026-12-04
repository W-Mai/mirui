extern crate alloc;

#[cfg(feature = "std")]
use crate::app::plugins::StdInstantClockPlugin;
#[cfg(feature = "std")]
use crate::prelude::plugin::FpsSummaryPlugin;
use crate::prelude::*;
use crate::ui::ComputedRect;
use crate::ui::widgets::{Button, Canvas, ParagraphStyle, Slider, Switch, Text};
use alloc::format;

#[model]
pub struct CanvasDemoState {
    #[observe]
    pub angle: i32,
    #[observe]
    pub speed: i32,
    #[observe]
    pub show_grid: bool,
}

impl Default for CanvasDemoState {
    fn default() -> Self {
        Self::new()
    }
}

#[model]
impl CanvasDemoState {
    pub fn new() -> Self {
        Self {
            angle: 28,
            speed: 2,
            show_grid: true,
        }
    }

    pub fn advance(&mut self) {
        self.angle = (self.angle + self.speed).rem_euclid(360);
    }

    pub fn set_speed(&mut self, value: Fixed) {
        self.speed = value.to_int().clamp(0, 8);
    }

    pub fn set_show_grid(&mut self, on: bool) {
        self.show_grid = on;
    }

    pub fn reset(&mut self) {
        self.angle = 28;
        self.speed = 2;
        self.show_grid = true;
    }
}

#[component]
struct DemoStage;

//~focus-start
#[system(order = Animation)]
fn paint_canvas(
    state: model!(CanvasDemoState),
    rows: query!(mut Canvas, optional ComputedRect; with DemoStage;),
) {
    state.advance();
    let deg = Fixed::from_int(state.angle());
    let show_grid = state.show_grid();

    for (canvas, rect) in rows {
        let (w, h) = rect.map_or((360, 180), |r| {
            (r.0.w.to_int().max(120), r.0.h.to_int().max(96))
        });
        let cx = Fixed::from_int(w / 2);
        let cy = Fixed::from_int(h / 2);
        let radius = Fixed::from_int((w.min(h) / 2 - 14).max(20));

        canvas.clear();
        canvas.fill_rounded_rect(0, 0, w, h, 10, ColorToken::SurfaceVariant);
        canvas.stroke_rect(1, 1, w - 2, h - 2, 10, 1, ColorToken::Outline);

        if show_grid {
            let mut gx = 24;
            while gx < w {
                canvas.line(gx, 8, gx, h - 8, 1, ColorToken::Outline);
                gx += 24;
            }
            let mut gy = 24;
            while gy < h {
                canvas.line(8, gy, w - 8, gy, 1, ColorToken::Outline);
                gy += 24;
            }
        }

        // Orbit guide + animated sweep arc + orbiting planet
        canvas.stroke_circle(cx, cy, radius, 1, ColorToken::Outline);
        canvas.arc(
            cx,
            cy,
            radius,
            deg,
            deg + Fixed::from_int(110),
            3,
            ColorToken::Primary,
        );

        let px = cx + Fixed::cos_deg(deg) * radius;
        let py = cy + Fixed::sin_deg(deg) * radius;
        canvas.line(cx, cy, px, py, 2, ColorToken::Secondary);
        canvas.fill_circle(cx, cy, 7, ColorToken::Primary);
        canvas.fill_circle(px, py, 5, ColorToken::Secondary);
    }
}

#[compose]
pub fn build_widgets(state: model!(CanvasDemoState)) {
    const LABEL_STYLE: StylePreset<Text> = style!(
        font_size: 11,
        text_color: ColorToken::OnSurfaceVariant,
        paragraph: ParagraphStyle::label_start()
    );

    ui! {
        Column (
            id: "canvas_demo_root",
            width: Dimension::FULL,
            grow: 1,
            padding: 14,
            gap: 10,
            bg_color: ColorToken::Surface
        ) {
            Row (
                width: Dimension::FULL,
                align: AlignItems::Center,
                justify: JustifyContent::SpaceBetween
            ) {
                Text (
                    font_size: 15,
                    text_color: ColorToken::OnSurface,
                    paragraph: ParagraphStyle::label_start(),
                    "Canvas 2D"
                )
                Text (
                    id: "canvas_demo_readout",
                    capacity: 32,
                    style: LABEL_STYLE,
                    ${ format!("Angle {}° · Speed {}", state.angle(), state.speed()) }
                )
            }
            Canvas (
                id: "canvas_demo_stage",
                width: Dimension::FULL,
                grow: 1,
                min_height: 110
            ) [
                DemoStage,
            ]
            Row (width: Dimension::FULL, gap: 10, align: AlignItems::Center) {
                Text ("Speed", style: LABEL_STYLE)
                Slider (
                    grow: 1,
                    height: 20,
                    min: Fixed::ZERO,
                    max: Fixed::from_int(8),
                    value: ${ Fixed::from_int(state.speed()) }
                ) on ValueChanged { state.set_speed(event.new); }
                Text ("Grid", style: LABEL_STYLE)
                Switch (on: ${ state.show_grid() }) on Toggled { state.set_show_grid(event.now); }
                Button (
                    height: 26,
                    padding: Padding::hv(10, 2),
                    border_radius: 6,
                    font_size: 11,
                    "Reset"
                ) on Tap { state.reset(); }
            }
        }
    };
}
//~focus-end

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(StdInstantClockPlugin)
        .add_plugin(FpsSummaryPlugin::default());
    crate::gallery::showcase_theme::install_sample(app);
    let state = app.add_model(CanvasDemoState::new()).finish();
    app.add_system(paint_canvas::system(state.clone()));
    app.compose(parent, build_widgets(state));
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 320);

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;

    #[test]
    fn canvas_demo_renders_and_updates_each_frame() {
        let mut app = App::headless(480, 320);
        app.with_default_widgets().with_default_systems();
        let root = app.spawn_root().id();
        setup_app(&mut app, root);
        app.step();

        let stage = app
            .world
            .find_by_id("canvas_demo_stage")
            .expect("canvas stage");
        let ops = app.world.get::<Canvas>(stage).expect("Canvas").ops.len();
        assert!(ops >= 7, "expected canvas demo primitives, got {ops}");
        assert!(app.snapshot().unwrap().is_some());
    }
}
