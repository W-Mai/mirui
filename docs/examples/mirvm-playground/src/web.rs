use crate::preflight::Drawing;
use crate::sw_present::{RenderBackendMode, scale_from_q8};
use crate::web_backend::{PlaygroundRendererFactory, PlaygroundSurface};
use std::{cell::RefCell, rc::Rc};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

use crate::{BundleTheme, PlaygroundHost, api_catalog_json, render_preview_variant_rgba};

fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|w| w.performance())
        .map_or(0.0, |p| p.now())
}

#[wasm_bindgen]
pub struct MirvmPlayground {
    host: PlaygroundHost<PlaygroundSurface, PlaygroundRendererFactory>,
    last_tick_ms: Option<f64>,
    drawing: Rc<RefCell<Drawing>>,
}

#[wasm_bindgen]
impl MirvmPlayground {
    /// Format a Rust buffer independently of the mounted module and preview.
    pub fn format_ui_macros(source: &str) -> String {
        mircc::format_ui_macros(source)
    }

    #[wasm_bindgen(constructor)]
    pub fn new(canvas: HtmlCanvasElement, dark: bool) -> Result<Self, JsError> {
        let surface =
            PlaygroundSurface::new(canvas).map_err(|error| JsError::new(&format!("{error}")))?;
        let drawing = Rc::new(RefCell::new(Drawing::new()));
        let factory = PlaygroundRendererFactory::new(Rc::clone(&drawing));
        let mut host =
            PlaygroundHost::new(surface, factory, dark).map_err(|err| JsError::new(&err))?;
        host.app
            .prepare_text_layout()
            .map_err(|err| JsError::new(&format!("{err:?}")))?;
        Ok(Self {
            host,
            last_tick_ms: None,
            drawing,
        })
    }

    pub fn api_catalog_json() -> String {
        api_catalog_json()
    }

    /// Dynamic completion catalog merging built-in APIs with all `.mrapi`
    /// extensions loaded into this playground instance.
    pub fn active_api_catalog_json(&self) -> String {
        self.host.active_api_catalog_json()
    }

    /// Check the exact package against a connected device without compiling or loading it.
    pub fn check_device_json(mirx: Vec<u8>, manifest: &[u8], limit: u32) -> String {
        crate::check_device_json(mirx, manifest, limit)
    }

    /// Each caller keeps its own revision. Reading the report for one
    /// transfer cannot consume it for another. Unchanged frames allocate nothing.
    pub fn drawing_features_since(&self, revision: u32) -> Option<String> {
        self.drawing.borrow().snapshot_since(revision)
    }

    pub fn initial_report_json(&self) -> String {
        self.host.initial_report().to_json()
    }

    pub fn compile_and_reload(&mut self, source: &str, bundle_theme: &str) -> String {
        let t0 = now_ms();
        self.drawing.borrow_mut().reset();
        let mut report =
            self.host
                .compile_and_reload(source, BundleTheme::parse(bundle_theme), 0.0);
        report.elapsed_ms = (now_ms() - t0).max(0.1);
        let _ = self.host.app.prepare_text_layout();
        report.to_json()
    }

    pub fn compile_and_reload_project(
        &mut self,
        files_json: &str,
        bundle_theme: &str,
        restart: bool,
    ) -> String {
        let t0 = now_ms();
        let files = match crate::project::parse_files_json(files_json) {
            Ok(map) => map,
            Err(err) => {
                let mut report = self.host.failed_report_public(err, 0.0);
                report.elapsed_ms = (now_ms() - t0).max(0.1);
                return report.to_json();
            }
        };
        self.drawing.borrow_mut().reset();
        let mut report =
            self.host
                .run_project(&files, BundleTheme::parse(bundle_theme), 0.0, restart);
        if restart && report.ok {
            self.last_tick_ms = None;
        }
        report.elapsed_ms = (now_ms() - t0).max(0.1);
        let _ = self.host.app.prepare_text_layout();
        report.to_json()
    }

    pub fn select_preview(&mut self, index: usize) -> bool {
        if index >= self.host.initial_report().previews.len() {
            return false;
        }
        self.drawing.borrow_mut().reset();
        let ok = self.host.select_preview(index);
        let _ = self.host.app.prepare_text_layout();
        ok
    }

    pub fn download_mirx(&self) -> Vec<u8> {
        self.host.last_mirx_bytes().to_vec()
    }

    pub fn frame_stats_json(&self) -> String {
        self.host.frame_stats_json()
    }

    pub fn layout_tree_json(&self) -> String {
        self.host.layout_tree_json()
    }

    pub fn model_tree_json(&self) -> String {
        self.host.model_tree_json()
    }

    pub fn edit_model(
        &mut self,
        slot: u32,
        generation: f64,
        path_spec: &str,
        op_kind: &str,
        raw_value: &str,
    ) -> bool {
        let generation_i64 = if generation.is_finite() {
            generation.trunc() as i64
        } else {
            -1
        };
        let ok = self
            .host
            .edit_model(slot, generation_i64, path_spec, op_kind, raw_value);
        let _ = self.host.app.prepare_text_layout();
        ok
    }

    pub fn model_state_json(&self) -> String {
        self.host.model_state_json()
    }

    pub fn set_model_field(&mut self, slot: u32, field_idx: u16, raw_value: &str) -> bool {
        let ok = self.host.set_model_field(slot, field_idx, raw_value);
        let _ = self.host.app.prepare_text_layout();
        ok
    }

    /// Apply a batch of coalesced `ModelDelta` updates and re-prepare text layout once.
    pub fn set_model_fields_batch(
        &mut self,
        slots: &[u32],
        field_indices: &[u16],
        values: Vec<String>,
    ) -> u32 {
        let applied = self
            .host
            .set_model_fields_batch(slots, field_indices, &values);
        if applied > 0 {
            let _ = self.host.app.prepare_text_layout();
        }
        applied
    }

    /// Inject simulated or connected-device logical safe-area insets into `SafeAreaSignal`.
    /// Passing all zeros clears the override back to browser CSS defaults.
    pub fn set_safe_area_insets(&mut self, top: u16, right: u16, bottom: u16, left: u16) {
        let override_val = if top == 0 && right == 0 && bottom == 0 && left == 0 {
            None
        } else {
            Some(mirui::surface::SafeAreaInsets {
                top: mirui::types::Fixed::from_int(i32::from(top)),
                right: mirui::types::Fixed::from_int(i32::from(right)),
                bottom: mirui::types::Fixed::from_int(i32::from(bottom)),
                left: mirui::types::Fixed::from_int(i32::from(left)),
            })
        };
        self.host.app.backend.set_safe_area_override(override_val);
        self.host.app.request_redraw();
    }

    /// Inject simulated or connected-device physical display corner radius (logical px)
    /// into `ScreenRadiusSignal` and `ConcentricRadius` layout resolution.
    pub fn set_screen_radius(&mut self, radius: u16) {
        self.host
            .app
            .backend
            .set_screen_radius(mirui::types::Fixed::from_int(i32::from(radius)));
        self.host.app.request_redraw();
    }

    /// Inject simulated or connected-device physical straight-edge screen occlusion insets
    /// (logical px) into `ScreenInsetsSignal`, `FollowContour`, and `ConcentricRadius`.
    pub fn set_screen_insets(&mut self, top: u16, right: u16, bottom: u16, left: u16) {
        self.host
            .app
            .backend
            .set_screen_insets(mirui::surface::SafeAreaInsets {
                top: mirui::types::Fixed::from_int(i32::from(top)),
                right: mirui::types::Fixed::from_int(i32::from(right)),
                bottom: mirui::types::Fixed::from_int(i32::from(bottom)),
                left: mirui::types::Fixed::from_int(i32::from(left)),
            });
        self.host.app.request_redraw();
    }

    /// Switch live between native HTML5 Canvas 2D (`"web"`) and genuine `mirui`
    /// CPU `SwRenderer` targeting a hardware `ColorFormat` (`"sw:rgba8888"`,
    /// `"sw:bgra8888"`, `"sw:rgb888"`, `"sw:rgb565"`, `"sw:rgb565_swapped"`).
    /// Preserves the running VM and `Model` state without restarting.
    pub fn set_render_mode(&mut self, mode: &str) -> bool {
        let Some(parsed) = RenderBackendMode::parse(mode) else {
            return false;
        };
        self.host.app.backend.set_mode(parsed);
        if matches!(parsed, RenderBackendMode::WebCanvas) {
            self.host.app.backend.release_sw_buffers();
        }
        self.host.app.request_redraw();
        let _ = self.host.app.prepare_text_layout();
        true
    }

    /// Override physical backing scale factor using Q8.8 fixed-point (`256 = 1x`,
    /// `512 = 2x`, `0 = follow browser DPR`).
    pub fn set_scale_override(&mut self, scale_q8: u16) {
        self.host
            .app
            .backend
            .set_scale_override(scale_from_q8(scale_q8));
        self.host.app.request_redraw();
        let _ = self.host.app.prepare_text_layout();
    }

    /// Set simulated display rotation (`0` = 0°, `1` = 90° CW, `2` = 180°, `3` = 270° CW).
    pub fn set_display_rotation(&mut self, rotation: u8) -> bool {
        let Some(rot) = mirui::surface::DisplayRotation::from_u8(rotation) else {
            return false;
        };
        let ok = self.host.app.set_display_rotation(rot);
        if ok {
            self.host.app.request_redraw();
            let _ = self.host.app.prepare_text_layout();
        }
        ok
    }

    /// Current display rotation (`0..=3`).
    pub fn display_rotation(&self) -> u8 {
        self.host.app.display_rotation() as u8
    }

    /// Preview a system [`PowerLevel`] (`0 = Active`, `1 = Dimmed`, `2 = Ambient`, `3 = Standby`, `4 = DeepSleep`).
    pub fn set_power_level(&mut self, level: u8) -> bool {
        let Some(parsed) = mirui::app::power::PowerLevel::from_u8(level) else {
            return false;
        };
        self.host.app.set_power_level(parsed);
        if !parsed.is_suspended() {
            self.host.app.request_redraw();
            let _ = self.host.app.prepare_text_layout();
        }
        true
    }

    /// Current system [`PowerLevel`] (`0..=4`).
    pub fn power_level(&self) -> u8 {
        self.host.app.power_level() as u8
    }

    pub fn set_time_scale(&mut self, scale: f64) {
        self.host.set_time_scale(scale);
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.host.set_paused(paused);
    }

    pub fn step_frame_ms(&mut self, ms: u32) -> bool {
        self.host.step_frame_ms(ms)
    }

    /// Render variant `index` of the current compiled `.mirx` bundle into `[w_lo, w_hi, h_lo, h_hi, rgba...]`.
    pub fn render_variant_tile(&self, index: usize) -> Result<Vec<u8>, JsError> {
        let (w, h, rgba) = render_preview_variant_rgba(
            self.host.last_mirx_bytes(),
            index,
            self.host.app.theme().clone(),
            &self.host.active_extensions,
        )
        .map_err(|e| JsError::new(&e))?;
        let mut out = Vec::with_capacity(4 + rgba.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&rgba);
        Ok(out)
    }

    /// Compile any mirui module source and render its first `#[preview]` into `[w_lo, w_hi, h_lo, h_hi, rgba...]`
    /// for real-pixel card thumbnails in the centered Studio Project & Example gallery modal.
    pub fn render_source_thumbnail(
        source: &str,
        bundle_theme: &str,
        dark: bool,
    ) -> Result<Vec<u8>, JsError> {
        let compiled = crate::playground_compiler()
            .compile_str(source)
            .map_err(|e| JsError::new(&e.to_string()))?;
        let mirx = crate::package_bundle(compiled.mrvm_bytes, BundleTheme::parse(bundle_theme))
            .map_err(|e| JsError::new(&e))?;
        let (w, h, rgba) = render_preview_variant_rgba(&mirx, 0, crate::palette::studio(dark), &[])
            .map_err(|e| JsError::new(&e))?;
        let mut out = Vec::with_capacity(4 + rgba.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&rgba);
        Ok(out)
    }

    /// Compile a multi-file virtual project JSON (`{"lib.rs": "...", ...}`) and render its
    /// first `#[preview]` into `[w_lo, w_hi, h_lo, h_hi, rgba...]`.
    pub fn render_project_thumbnail(
        files_json: &str,
        bundle_theme: &str,
        dark: bool,
    ) -> Result<Vec<u8>, JsError> {
        let files = crate::project::parse_files_json(files_json).map_err(|e| JsError::new(&e))?;
        let crate::CompiledProject {
            output: compiled,
            project_assets,
            ..
        } = crate::compile_project_files(&files, false).map_err(|(e, _)| JsError::new(&e))?;
        let empty_assets = std::collections::BTreeMap::new();
        let (mirx, _) = crate::package_bundle_with_assets(
            compiled.mrvm_bytes,
            BundleTheme::parse(bundle_theme),
            &project_assets,
            &empty_assets,
        )
        .map_err(|e| JsError::new(&e))?;
        let (w, h, rgba) = render_preview_variant_rgba(&mirx, 0, crate::palette::studio(dark), &[])
            .map_err(|e| JsError::new(&e))?;
        let mut out = Vec::with_capacity(4 + rgba.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&rgba);
        Ok(out)
    }

    /// Upload or replace a binary `.mirx` asset in the active virtual project.
    pub fn put_virtual_asset(&mut self, path: &str, bytes: &[u8]) -> Result<(), JsError> {
        self.host
            .put_virtual_asset(path, bytes.to_vec())
            .map_err(|e| JsError::new(&e))
    }

    /// Remove a previously uploaded binary `.mirx` asset from the active virtual project.
    pub fn remove_virtual_asset(&mut self, path: &str) -> bool {
        self.host.remove_virtual_asset(path)
    }

    /// Clear all uploaded virtual assets (called when switching projects or presets).
    pub fn clear_virtual_assets(&mut self) {
        self.host.clear_virtual_assets();
    }

    /// Validate and register a binary `.mrapi` extension descriptor in the virtual project.
    pub fn put_extension_api(&mut self, path: &str, bytes: &[u8]) -> Result<String, JsError> {
        self.host
            .put_extension_api(path, bytes.to_vec())
            .map_err(|e| JsError::new(&e))
    }

    /// Remove a previously uploaded `.mrapi` extension descriptor.
    pub fn remove_extension_api(&mut self, path: &str) -> bool {
        self.host.remove_extension_api(path)
    }

    /// Clear all uploaded `.mrapi` extension descriptors (called when switching projects).
    pub fn clear_extension_apis(&mut self) {
        self.host.clear_extension_apis();
    }

    /// Inspect raw `.mrapi` bytes and return structured JSON metadata (validated & cached).
    pub fn inspect_extension_api_json(bytes: &[u8]) -> String {
        crate::inspect_extension_api_json(bytes)
    }

    /// Inspect any raw `.mirx` byte slice and return structured JSON metadata (chunks, kind, summary).
    pub fn inspect_mirx_asset_json(bytes: &[u8]) -> String {
        crate::project::inspect_mirx_bytes(bytes).to_json()
    }

    /// Encode packed RGBA8888 pixels into a canonical `ChunkType::IMAGE` `.mirx` container.
    pub fn encode_image_mirx(
        rgba: &[u8],
        width: u32,
        height: u32,
        format: &str,
    ) -> Result<Vec<u8>, JsError> {
        crate::encode_image_mirx_bytes(rgba, width, height, format).map_err(|e| JsError::new(&e))
    }

    /// Encode interleaved 16-bit PCM samples into a canonical QOA `ChunkType::AUDIO` `.mirx` container.
    pub fn encode_audio_qoa_mirx(
        samples: &[i16],
        channels: u8,
        sample_rate: u32,
    ) -> Result<Vec<u8>, JsError> {
        crate::encode_audio_qoa_mirx_bytes(samples, channels, sample_rate)
            .map_err(|e| JsError::new(&e))
    }

    /// Compile a bounded SVG document into a canonical `ChunkType::VECTOR` `.mirx` container.
    pub fn encode_svg_vector_mirx(svg_text: &str) -> Result<Vec<u8>, JsError> {
        crate::encode_svg_vector_mirx_bytes(svg_text).map_err(|e| JsError::new(&e))
    }

    /// Bake a `.ttf`/`.otf` font file into a canonical `ChunkType::FONT` `.mirx` container.
    pub fn encode_ttf_font_mirx(
        font_bytes: &[u8],
        px_size: u16,
        charset: &str,
    ) -> Result<Vec<u8>, JsError> {
        crate::encode_ttf_font_mirx_bytes(font_bytes, px_size, charset)
            .map_err(|e| JsError::new(&e))
    }

    /// Inspect a `.mirx` asset by virtual project path (uploaded or built-in preset asset).
    pub fn inspect_project_asset_json(&self, path: &str) -> String {
        self.host.inspect_project_asset_json(path)
    }

    /// Render a real-pixel preview thumbnail `[w_lo, w_hi, h_lo, h_hi, rgba...]` for raw `.mirx` bytes.
    pub fn render_mirx_asset_preview(bytes: &[u8]) -> Result<Vec<u8>, JsError> {
        let (w, h, rgba) =
            crate::render_mirx_asset_preview_rgba(bytes).map_err(|e| JsError::new(&e))?;
        let mut out = Vec::with_capacity(4 + rgba.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&rgba);
        Ok(out)
    }

    /// Render a real-pixel preview thumbnail `[w_lo, w_hi, h_lo, h_hi, rgba...]` for a virtual project asset path.
    pub fn render_project_asset_preview(&self, path: &str) -> Result<Vec<u8>, JsError> {
        let (w, h, rgba) = self
            .host
            .render_project_asset_preview(path)
            .map_err(|e| JsError::new(&e))?;
        let mut out = Vec::with_capacity(4 + rgba.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(&rgba);
        Ok(out)
    }

    pub fn show_fault_demo(&mut self, missing_target: &str) {
        self.host.show_fault_demo(missing_target);
        let _ = self.host.app.prepare_text_layout();
    }

    pub fn prepare_project_switch(&mut self, dark: bool) {
        self.host.prepare_project_switch(dark);
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.host.set_dark(dark);
        let _ = self.host.app.prepare_text_layout();
    }

    pub fn active_theme_palette_json(&self) -> String {
        self.host.active_theme_palette_json()
    }

    pub fn set_theme_token(&mut self, token_name: &str, r: u8, g: u8, b: u8, a: u8) -> bool {
        let ok = self.host.set_theme_token(token_name, r, g, b, a);
        let _ = self.host.app.prepare_text_layout();
        ok
    }

    pub fn reset_theme_tokens(&mut self) -> bool {
        let ok = self.host.reset_theme_tokens();
        let _ = self.host.app.prepare_text_layout();
        ok
    }

    pub fn select_theme_id(&mut self, theme_id: &str) -> bool {
        let ok = self.host.select_theme_id(theme_id);
        let _ = self.host.app.prepare_text_layout();
        ok
    }

    pub fn set_locale(&mut self, zh: bool) {
        self.host.set_locale(zh);
        let _ = self.host.app.prepare_text_layout();
    }

    /// Called synchronously while the browser still has user activation.
    pub fn notify_host_interaction(&mut self) {
        self.host.app.notify_host_interaction();
    }

    pub fn tick(&mut self) -> bool {
        let now = now_ms();
        let dt = self
            .last_tick_ms
            .map_or(16.0, |prev| (now - prev).clamp(0.0, 100.0));
        self.last_tick_ms = Some(now);
        let t0 = now_ms();
        let quit = self.host.tick_with_dt(dt, 0);
        let elapsed_us = ((now_ms() - t0).max(0.0) * 1000.0) as u32;
        self.host.set_last_frame_us(elapsed_us);
        quit
    }
}
