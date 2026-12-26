extern crate alloc;

#[cfg(feature = "std")]
use crate::prelude::plugin::FpsSummaryPlugin;
use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::widgets::{ButtonSize, Canvas, CanvasFit, ParagraphStyle, Text};
use alloc::format;

const VIEW_BOX_W: i32 = 240;
const VIEW_BOX_H: i32 = 160;

const FIT_OPTIONS: [(CanvasFit, &str, &str); 3] = [
    (CanvasFit::Contain, "canvas_fit_contain", "Contain"),
    (CanvasFit::Cover, "canvas_fit_cover", "Cover"),
    (CanvasFit::Stretch, "canvas_fit_stretch", "Stretch"),
];

const fn fit_label(fit: CanvasFit) -> &'static str {
    match fit {
        CanvasFit::Contain => "Contain",
        CanvasFit::Cover => "Cover",
        CanvasFit::Stretch => "Stretch",
    }
}

#[model]
pub struct CanvasDemoState {
    #[observe]
    pub angle: i32,
    #[observe]
    pub speed: i32,
    #[observe]
    pub show_grid: bool,
    #[observe]
    pub fit: CanvasFit,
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
            fit: CanvasFit::Contain,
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

    pub fn set_fit(&mut self, fit: CanvasFit) {
        self.fit = fit;
    }

    pub fn reset(&mut self) {
        self.angle = 28;
        self.speed = 2;
        self.show_grid = true;
        self.fit = CanvasFit::Contain;
    }
}

#[component]
struct DemoStage;

//~focus-start
#[system(order = Animation)]
fn paint_canvas(state: model!(CanvasDemoState), rows: query!(mut Canvas; with DemoStage;)) {
    state.advance();
    let deg = Fixed::from_int(state.angle());
    let show_grid = state.show_grid();
    let fit = state.fit();

    for mut canvas in rows {
        let (w, h) = (VIEW_BOX_W, VIEW_BOX_H);
        let cx = Fixed::from_int(w / 2);
        let cy = Fixed::from_int(h / 2);
        let radius = Fixed::from_int(58);

        canvas.set_fit(fit);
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

        // Orbit guide + animated sweep arc + orbiting planet in 240x160 view_box space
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
            gap: 8,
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
                    capacity: 40,
                    style: LABEL_STYLE,
                    ${ format!("240×160 · {} · {}°", fit_label(state.fit()), state.angle()) }
                )
            }
            Row (width: Dimension::FULL, height: 24, gap: 6, align: AlignItems::Center) {
                Text ("Fit", style: LABEL_STYLE)
                walk FIT_OPTIONS with option {
                    Button (
                        id: option.1,
                        size: ButtonSize::Custom,
                        grow: 1,
                        height: 24,
                        padding: (6, 0),
                        border_radius: 6,
                        border: (ColorToken::Outline, 1),
                        normal_color: ${
                            if state.fit() == option.0 {
                                ColorToken::Primary
                            } else {
                                ColorToken::SurfaceVariant
                            }
                        },
                        pressed_color: ColorToken::Primary,
                        style: StylePreset::CENTER
                    ) {
                        Text (
                            option.2,
                            grow: 1,
                            height: Dimension::FULL,
                            font_size: 11,
                            text_color: ${ if state.fit() == option.0 { ColorToken::OnPrimary } else { ColorToken::OnSurface } },
                            paragraph: ParagraphStyle::label()
                        ) [
                            IgnoreHitTest,
                        ]
                    } on Tap { state.set_fit(option.0); }
                }
            }
            Canvas (
                id: "canvas_demo_stage",
                view_box: (VIEW_BOX_W, VIEW_BOX_H),
                fit: CanvasFit::Contain,
                width: Dimension::FULL,
                grow: 1,
                min_height: 100,
                clip_children: true,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 10
            ) [
                DemoStage,
            ]
            Row (width: Dimension::FULL, gap: 8, align: AlignItems::Center) {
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
    app.add_plugin(FpsSummaryPlugin::default());
    crate::gallery::showcase_theme::install_sample(app);
    let state = app.add_model(CanvasDemoState::new()).finish();
    app.add_system(paint_canvas::system(state.clone()));
    app.compose(parent, build_widgets(state));
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 320);

#[cfg(all(test, feature = "std"))]
#[path = "../../../tests/unit/gallery/demos/canvas.rs"]
mod tests;
