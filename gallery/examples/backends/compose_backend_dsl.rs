//! End-to-end wiring of compose_backend!, App generics, and plugins:
//!
//! - the scene (banner + 8 drifting Images) is declared with `ui!`
//! - `HybridFactory` routes blits through a logging engine on one target
//! - `drift_system` moves each Image along a sine path
//! - `FpsSummaryPlugin` prints render timing

use mirui::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::plugins::FpsSummaryPlugin;
use mirui::app::{App, RendererFactory};
use mirui::render::engine::RenderEngine;
use mirui::render::renderer::{RenderError, Renderer};
use mirui::render::sw::SwRenderer;
use mirui::surface::sdl::SdlSurface;
use mirui::types::{Color, Dimension, Fixed, Viewport};
use mirui::ui::widgets::assets::*;
use mirui::ui::widgets::{Image, ParagraphStyle, Text};
use mirui_macros::{compose_backend, ui};

const W: u16 = 480;
const H: u16 = 320;

struct Logging {
    calls: Rc<RefCell<u32>>,
}

impl<T: Renderer> RenderEngine<T> for Logging {
    fn submit(
        &mut self,
        target: &mut T,
        draw: &::mirui::render::PreparedDraw<'_>,
    ) -> Result<(), RenderError> {
        *self.calls.borrow_mut() += 1;
        target.submit(draw)
    }
}

compose_backend! {
    pub struct Hybrid {
        sw: SwRenderer,
        gpu: Logging,
    }
    route {
        default => sw,
        blit => gpu,
    }
}

struct HybridFactory {
    calls: Rc<RefCell<u32>>,
}

impl HybridFactory {
    fn new(calls: Rc<RefCell<u32>>) -> Self {
        Self { calls }
    }
}

impl<B: mirui::surface::FramebufferAccess> mirui::render::FullFrameFactory<B> for HybridFactory {
    type Renderer<'a>
        = Hybrid<SwRenderer<'a>, Logging>
    where
        Self: 'a,
        B: 'a;

    fn make<'a>(&'a mut self, backend: &'a mut B, transform: &Viewport) -> Self::Renderer<'a> {
        let tex = backend.framebuffer();
        let mut sw = SwRenderer::new(tex);
        sw.viewport = *transform;
        let gpu = Logging {
            calls: Rc::clone(&self.calls),
        };
        Hybrid::new(sw, gpu)
    }
}

impl<B: mirui::surface::FramebufferAccess> RendererFactory<B> for HybridFactory {
    fn present_frame(
        &mut self,
        flush: mirui::render::ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        physical: &[PhysicalRect],
        clock_ns: Option<fn() -> u64>,
        paint: &mut mirui::render::FramePaintContext<'_>,
    ) -> Result<mirui::render::PresentTimings, mirui::render::PresentError> {
        mirui::render::present_full_frame(self, flush, viewport, plan, physical, clock_ns, paint)
    }

    fn snapshot_frame<R>(
        &mut self,
        flush: mirui::render::ActiveFlush<'_, B>,
        viewport: &Viewport,
        plan: &mirui::ui::dirty::DirtyRegions,
        area: PhysicalRect,
        clock_ns: Option<fn() -> u64>,
        paint: &mut mirui::render::FramePaintContext<'_>,
        readback: impl FnOnce(
            &mut dyn mirui::render::Renderer,
            &Viewport,
        ) -> Result<R, mirui::render::RenderError>,
    ) -> Result<
        (
            mirui::render::PresentTimings,
            Result<R, mirui::render::RenderError>,
        ),
        mirui::render::PresentError,
    > {
        mirui::render::snapshot_full_frame(
            self, flush, viewport, plan, area, clock_ns, paint, readback,
        )
    }
}

#[mirui::component]
struct Drift {
    t: f32,
    start_x: Fixed,
    start_y: Fixed,
    speed: f32,
    amplitude: Fixed,
}

#[mirui::system]
fn drift_system(drifters: query!(mut Drift, mut Style)) {
    for (mut drift, mut style) in drifters {
        drift.t += 0.016;
        let ox = Fixed::from_f32((drift.t * drift.speed).sin()) * drift.amplitude;
        let oy = Fixed::from_f32((drift.t * drift.speed * 0.7).cos())
            * drift.amplitude
            * Fixed::from_f32(0.5);
        style.layout.left = Dimension::Px(drift.start_x + ox);
        style.layout.top = Dimension::Px(drift.start_y + oy);
    }
}

fn main() {
    let backend = SdlSurface::new("mirui - compose_backend DSL demo", W, H).expect("SDL surface");

    let calls = Rc::new(RefCell::new(0u32));
    let factory = HybridFactory::new(Rc::clone(&calls));

    let mut app = App::builder(backend).renderer(factory).build();
    app.add_system(drift_system::system());

    let root = app
        .spawn_root()
        .bg_color(Color::rgb(30, 30, 46))
        .layout(LayoutStyle {
            direction: FlexDirection::Column,
            width: Dimension::px(W as i32),
            height: Dimension::px(H as i32),
            ..Default::default()
        })
        .ignore_safe_area()
        .id();
    app.compose(root, drifting_scene());

    // FpsSummaryPlugin consumes frame timing samples and prints avg
    // render cost every 60 frames.
    app.add_plugin(FpsSummaryPlugin::default())
        .add_plugin(mirui::app::plugins::ImageResourcesPlugin::default());

    app.run();

    eprintln!("[final] routed blits: {}", calls.borrow());
}

#[compose]
fn drifting_scene() {
    let iw = IMG_THUMBS_UP.width() as i32;
    let ih = IMG_THUMBS_UP.height() as i32;
    let drifters: [(i32, i32, f32); 8] = [
        (40, 80, 0.80),
        (140, 80, 1.05),
        (240, 80, 1.30),
        (340, 80, 1.55),
        (40, 180, 1.80),
        (140, 180, 2.05),
        (240, 180, 2.30),
        (340, 180, 2.55),
    ];

    ui! {
        View (grow: 1) {
            View (
                bg_color: Color::rgb(88, 166, 255),
                height: 40,
                border_radius: 6
            ) {
                Text ("compose_backend DSL demo", paragraph: ParagraphStyle::label())
            }
            walk drifters.iter() with d {
                View (
                    left: d.0,
                    top: d.1,
                    frame: (iw, ih),
                    image: Image::new("thumbs_up")
                ) [
                    Drift {
                        t: 0.0,
                        start_x: Fixed::from_int(d.0),
                        start_y: Fixed::from_int(d.1),
                        speed: d.2,
                        amplitude: Fixed::from_int(60),
                    },
                ]
            }
        }
    };
}
