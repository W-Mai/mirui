use mirui::app::App;
use mirui::render::ProjectiveFallback;
use mirui::render::web_canvas::WebCanvasRendererFactory;
use mirui::surface::web_canvas::WebCanvasSurface;
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::{BundleTheme, PlaygroundHost};

const PROJECTIVE_FALLBACK_BYTES: usize = 2 * 1024 * 1024;

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

#[wasm_bindgen]
pub struct MirvmPlayground {
    host: PlaygroundHost<WebCanvasSurface, WebCanvasRendererFactory>,
}

#[wasm_bindgen]
impl MirvmPlayground {
    #[wasm_bindgen(constructor)]
    pub fn new(canvas: HtmlCanvasElement, dark: bool) -> Result<Self, JsError> {
        let surface = WebCanvasSurface::new(canvas);
        let factory = WebCanvasRendererFactory::new()
            .with_projective_fallback(ProjectiveFallback::new(vec![0; PROJECTIVE_FALLBACK_BYTES]));
        let app = App::with_factory(surface, factory);
        let mut host = PlaygroundHost::new(app, dark).map_err(|err| JsError::new(&err))?;
        host.app
            .prepare_text_layout()
            .map_err(|err| JsError::new(&format!("{err:?}")))?;
        Ok(Self { host })
    }

    pub fn initial_report_json(&self) -> String {
        self.host.initial_report().to_json()
    }

    pub fn compile_and_reload(&mut self, source: &str, bundle_theme: &str) -> String {
        let t0 = now_ms();
        let mut report =
            self.host
                .compile_and_reload(source, BundleTheme::parse(bundle_theme), 0.0);
        report.elapsed_ms = (now_ms() - t0).max(0.1);
        let _ = self.host.app.prepare_text_layout();
        report.to_json()
    }

    pub fn show_fault_demo(&mut self, missing_target: &str) {
        self.host.show_fault_demo(missing_target);
        let _ = self.host.app.prepare_text_layout();
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.host.set_dark(dark);
    }

    pub fn set_locale(&mut self, zh: bool) {
        self.host.set_locale(zh);
        let _ = self.host.app.prepare_text_layout();
    }

    pub fn tick(&mut self) -> bool {
        self.host.tick()
    }
}
