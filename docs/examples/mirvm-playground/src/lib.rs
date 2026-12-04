use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use mircc::Compiler;
use mirui::app::plugins::StdInstantClockPlugin;
use mirui::core::cache::MaxSize;
use mirui::core::i18n::{I18n, Locale};
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::path::Path as VectorPath;
use mirui::ui::layout::{AlignItems, JustifyContent};
use mirvm::{
    CapabilityMask, MirvmAppExt, Module, ModuleId, ModulePackage, ModuleResourcesPlugin, VmRuntime,
    mount,
};

use mirvm::format::{ExportKind, INIT_MODEL_SLOT, ModuleView};

mod palette;
pub mod presets;
#[cfg(target_arch = "wasm32")]
mod web;

const UI_FONT_MIRX: &[u8] = include_bytes!("../../../../src/gallery/demos/assets/ui_geist.mirx");
const FALLBACK_CJK_MIRX: &[u8] =
    include_bytes!("../../../../src/gallery/demos/assets/play_ui.mirx");
const BUNDLE_MONO_MIRX: &[u8] = include_bytes!("../../../../src/render/font/assets/default.mirx");
const NEARBY_PIXEL_MIRX: &[u8] =
    include_bytes!("../../../../src/gallery/demos/assets/nearby-menu.mirx");

static BOLT_PATH: VectorPath = path!("M 14 2 L 5 13 L 11 13 L 10 22 L 19 10 L 13 10 Z");
static APEX_CREST_PATH: VectorPath = path!(
    "M 12 3 L 21 12 L 17 12 L 12 7 L 7 12 L 3 12 Z M 12 11 L 21 20 L 17 20 L 12 15 L 7 20 L 3 20 Z"
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundleTheme {
    Telemetry,
    TrackHud,
    MotionLab,
    EcsLab,
    Nearby,
}

impl BundleTheme {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "track" => Self::TrackHud,
            "motion" => Self::MotionLab,
            "ecs" => Self::EcsLab,
            "nearby" => Self::Nearby,
            _ => Self::Telemetry,
        }
    }
}

fn build_emblem_rgba(theme: BundleTheme) -> Vec<u8> {
    const N: usize = 24;
    let mut pixels = vec![0u8; N * N * 4];
    let cx = 11.5f32;
    let cy = 11.5f32;
    let (ar, ag, ab) = match theme {
        BundleTheme::Telemetry
        | BundleTheme::MotionLab
        | BundleTheme::EcsLab
        | BundleTheme::Nearby => (92u8, 114u8, 255u8),
        BundleTheme::TrackHud => (52u8, 178u8, 84u8),
    };
    for y in 0..N {
        for x in 0..N {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let ring_cov = (1.35 - (dist - 9.1).abs()).clamp(0.0, 1.0);
            let dot_cov = (3.4 - dist).clamp(0.0, 1.0);
            let axis_x = (0.85 - dx.abs()).clamp(0.0, 1.0);
            let axis_y = (0.85 - dy.abs()).clamp(0.0, 1.0);
            let axis_band = if (4.4..=7.8).contains(&dist) {
                axis_x.max(axis_y) * 0.55
            } else {
                0.0
            };
            let cov = ring_cov.max(dot_cov).max(axis_band);
            if cov <= 0.01 {
                continue;
            }
            let idx = (y * N + x) * 4;
            pixels[idx] = ar;
            pixels[idx + 1] = ag;
            pixels[idx + 2] = ab;
            pixels[idx + 3] = (cov * 255.0).round() as u8;
        }
    }
    pixels
}

fn pulse_frames() -> Result<Vec<u8>, mirx::frames::FramesEncodeError> {
    use mirx::coding::CodingRecord;
    use mirx::frames::{FrameSequence, FramesAsset};
    use mirx::image::{ColorDescription, SampleLayout, SurfaceDescriptor, UnitGroup};

    const SIDE: usize = 8;
    const RADII: [usize; 4] = [1, 2, 3, 2];
    let surface = SurfaceDescriptor::new(
        SIDE as u32,
        SIDE as u32,
        SampleLayout::RGBA8888,
        ColorDescription::SRGB,
    )
    .expect("valid pulse sprite surface");
    let sequence = FrameSequence::new(RADII.len() as u32, 1000, 120)
        .expect("valid pulse sprite timing")
        .with_play_count(0);
    let frames = RADII.map(|radius| {
        let mut rgba = [0; SIDE * SIDE * 4];
        for (index, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (index % SIDE).abs_diff(3);
            let y = (index / SIDE).abs_diff(3);
            let distance = x + y;
            if distance == 0 || distance == radius {
                pixel.copy_from_slice(&[59, 206, 174, 255]);
            }
        }
        rgba
    });
    let groups = frames.each_ref().map(|rgba| {
        UnitGroup::builder(surface, CodingRecord::RAW, rgba)
            .build()
            .expect("one complete raw sprite frame")
    });
    FramesAsset::new(sequence, surface, &groups, &[1; RADII.len()])?.encode()
}

fn package_bundle(mrvm_bytes: Vec<u8>, theme: BundleTheme) -> Result<Vec<u8>, String> {
    let font = mirx::font::Font::from_mirx(BUNDLE_MONO_MIRX)
        .map_err(|err| format!("decode bundled font mirx: {err}"))?;
    let icon_path = match theme {
        BundleTheme::Telemetry
        | BundleTheme::MotionLab
        | BundleTheme::EcsLab
        | BundleTheme::Nearby => &BOLT_PATH,
        BundleTheme::TrackHud => &APEX_CREST_PATH,
    };
    let pulse_bytes;
    let mut pkg = ModulePackage::new(mrvm_bytes)
        .with_i18n(Locale::EnUs, "hud.banner", "Telemetry Unit")
        .with_i18n(Locale::ZhCn, "hud.banner", "遥测面板")
        .with_font("hud_mono", 8, font)
        .with_image_rgba(
            "emblem_img",
            24,
            24,
            build_emblem_rgba(BundleTheme::Telemetry),
        )
        .with_path("bolt_vec", icon_path);

    pkg = match theme {
        BundleTheme::Telemetry => pkg
            .with_i18n(Locale::EnUs, "bundle.tag", "I18N Telemetry EN")
            .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 遥测 中文"),
        BundleTheme::TrackHud => pkg
            .with_i18n(Locale::EnUs, "track.banner", "Track Attack")
            .with_i18n(Locale::ZhCn, "track.banner", "高速模式")
            .with_i18n(Locale::EnUs, "bundle.tag", "I18N Track EN")
            .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 高速 中文")
            .with_image_rgba(
                "track_emblem",
                24,
                24,
                build_emblem_rgba(BundleTheme::TrackHud),
            ),
        BundleTheme::EcsLab => pkg
            .with_i18n(Locale::EnUs, "ecs.title", "Signal Beacon")
            .with_i18n(Locale::ZhCn, "ecs.title", "信号灯")
            .with_i18n(Locale::EnUs, "ecs.beat", "Clock")
            .with_i18n(Locale::ZhCn, "ecs.beat", "心跳")
            .with_i18n(Locale::EnUs, "ecs.caption", "A spring shapes each pulse.")
            .with_i18n(Locale::ZhCn, "ecs.caption", "脉冲由弹性动效驱动。")
            .with_i18n(Locale::EnUs, "ecs.pulse", "Send pulse")
            .with_i18n(Locale::ZhCn, "ecs.pulse", "发送脉冲"),
        BundleTheme::Nearby => {
            let nearby_font = mirx::font::Font::from_mirx(NEARBY_PIXEL_MIRX)
                .map_err(|err| format!("decode nearby pixel font mirx: {err}"))?;
            pkg.with_font("nearby_pixel", 12, nearby_font)
        }
        BundleTheme::MotionLab => {
            pulse_bytes = pulse_frames().map_err(|err| format!("encode pulse frames: {err:?}"))?;
            let frames = mirx::frames::FramesView::open(
                &pulse_bytes,
                &mirx::reader::PayloadLimits::EMBEDDED,
            )
            .map_err(|err| format!("open pulse frames: {err:?}"))?;
            pkg.with_i18n(Locale::EnUs, "motion.title", "Motion Lab")
                .with_i18n(Locale::ZhCn, "motion.title", "动效实验室")
                .with_i18n(Locale::EnUs, "motion.toggle", "Toggle alert")
                .with_i18n(Locale::ZhCn, "motion.toggle", "切换提示")
                .with_i18n(Locale::EnUs, "motion.alert", "Signal above threshold")
                .with_i18n(Locale::ZhCn, "motion.alert", "信号已超过上限")
                .with_frames("pulse_frames", frames)
        }
    };

    pkg.encode_mirx().map_err(|err| err.to_string())
}

fn format_capabilities(mask: CapabilityMask) -> Vec<&'static str> {
    let mut caps = Vec::new();
    let table: &[(CapabilityMask, &'static str)] = &[
        (CapabilityMask::UI_TREE, "UI_TREE"),
        (CapabilityMask::MODELS, "MODELS"),
        (CapabilityMask::HOST_READ, "HOST_READ"),
        (CapabilityMask::HOST_WRITE, "HOST_WRITE"),
        (CapabilityMask::BUNDLE_ASSETS, "BUNDLE_ASSETS"),
        (CapabilityMask::ECS_SYSTEMS, "ECS_SYSTEMS"),
    ];
    for &(flag, name) in table {
        if mask.allows(flag) {
            caps.push(name);
        }
    }
    caps
}

fn scheduled_exports(view: ModuleView<'_>) -> impl Iterator<Item = (ExportKind, &str, bool)> {
    (0..view.export_count()).filter_map(move |index| {
        let export = view.get_export(index)?;
        if !matches!(
            export.kind,
            ExportKind::System | ExportKind::Timer | ExportKind::Install
        ) {
            return None;
        }
        let name = view.get_str(export.name_str_idx)?;
        let desc = view.get_system(export.target_idx)?;
        let can_autobind = desc.init_param_types[..usize::from(desc.init_param_count)]
            .iter()
            .all(|&tag| tag == INIT_MODEL_SLOT);
        Some((export.kind, name, can_autobind))
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScheduleCounts {
    pub systems: usize,
    pub timers: usize,
    pub installs: usize,
}

impl ScheduleCounts {
    fn from_view(view: ModuleView<'_>) -> Self {
        let mut counts = Self::default();
        for (kind, _, _) in scheduled_exports(view) {
            match kind {
                ExportKind::System => counts.systems += 1,
                ExportKind::Timer => counts.timers += 1,
                ExportKind::Install => counts.installs += 1,
                _ => {}
            }
        }
        counts
    }
}

#[derive(Clone, Debug)]
pub struct CompileReport {
    pub ok: bool,
    pub error: Option<String>,
    pub mirx_bytes: usize,
    pub mrvm_bytes: usize,
    pub fn_count: usize,
    pub blueprint_count: usize,
    pub capabilities: Vec<&'static str>,
    pub schedule: ScheduleCounts,
    pub models: Vec<String>,
    pub composes: Vec<String>,
    pub bind_rs: String,
    pub is_reload: bool,
    pub elapsed_ms: f64,
}

impl CompileReport {
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(self.bind_rs.len() + 512);
        out.push('{');
        let _ = write!(out, "\"ok\":{},", self.ok);
        match &self.error {
            Some(err) => {
                out.push_str("\"error\":");
                push_json_str(&mut out, err);
                out.push(',');
            }
            None => out.push_str("\"error\":null,"),
        }
        let _ = write!(
            out,
            "\"mirx_bytes\":{},\"mrvm_bytes\":{},\"fn_count\":{},\"blueprint_count\":{},\"is_reload\":{},\"elapsed_ms\":{:.2},",
            self.mirx_bytes,
            self.mrvm_bytes,
            self.fn_count,
            self.blueprint_count,
            self.is_reload,
            self.elapsed_ms,
        );
        let _ = write!(
            out,
            "\"systems\":{},\"timers\":{},\"installs\":{},",
            self.schedule.systems, self.schedule.timers, self.schedule.installs,
        );
        out.push_str("\"capabilities\":");
        push_json_str_array(&mut out, &self.capabilities);
        out.push_str(",\"models\":");
        push_json_str_array(&mut out, &self.models);
        out.push_str(",\"composes\":");
        push_json_str_array(&mut out, &self.composes);
        out.push_str(",\"bind_rs\":");
        push_json_str(&mut out, &self.bind_rs);
        out.push('}');
        out
    }
}

fn push_json_str_array<S: AsRef<str>>(out: &mut String, items: &[S]) {
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(out, item.as_ref());
    }
    out.push(']');
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct PendingCompile {
    mirx: Rc<RefCell<Option<Vec<u8>>>>,
    sync: Rc<RefCell<Option<Result<ModuleId, String>>>>,
}

#[compose]
fn stage_shell(target: String) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 14,
            align: AlignItems::Stretch,
            justify: JustifyContent::Center,
            bg_color: ColorToken::SurfaceVariant
        ) {
            mount (target)
        }
    }
}

pub struct PlaygroundHost<B: Surface, F: RendererFactory<B>> {
    pub app: App<B, F>,
    root: Entity,
    pending: PendingCompile,
    last_report: CompileReport,
    showing_fault: bool,
    reloads: u32,
}

impl<B: Surface, F: RendererFactory<B>> PlaygroundHost<B, F> {
    pub fn new(mut app: App<B, F>, dark: bool) -> Result<Self, String> {
        app.with_theme(palette::studio(dark));
        app.with_default_widgets().with_default_systems();
        app.with_offscreen_pool_budget(4 * 1024 * 1024);
        let limits = &mirx::reader::PayloadLimits::HOST;
        let base_font = Font::from_mirx("Geist Studio", 12, UI_FONT_MIRX, limits)
            .map_err(|err| format!("decode studio font: {err:?}"))?;
        let fallback_font = Font::from_mirx("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits)
            .map_err(|err| format!("decode fallback font: {err:?}"))?;
        let fonts = FontManager::new(MaxSize::Unbound, base_font.clone());
        fonts.add_static(FontToken::Heading, base_font.clone());
        fonts.add_static(FontToken::Mono, base_font);
        fonts.add_static(FontToken::FALLBACK, fallback_font);
        app.with_fonts(fonts);
        app.add_plugin(StdInstantClockPlugin);

        let initial_out = Compiler::new()
            .with_module_name("playground")
            .compile_str(presets::TELEMETRY_HUD)
            .map_err(|err| err.to_string())?;
        let mrvm_len = initial_out.mrvm_bytes.len();
        let initial_mirx = package_bundle(initial_out.mrvm_bytes, BundleTheme::Telemetry)?;
        let initial_report = CompileReport {
            ok: true,
            error: None,
            mirx_bytes: initial_mirx.len(),
            mrvm_bytes: mrvm_len,
            fn_count: initial_out.summary.function_count,
            blueprint_count: initial_out.summary.blueprint_count,
            capabilities: format_capabilities(initial_out.summary.capabilities),
            schedule: ScheduleCounts::default(),
            models: initial_out
                .summary
                .models
                .iter()
                .map(|m| m.name.clone())
                .collect(),
            composes: initial_out
                .summary
                .composes
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            bind_rs: initial_out.bind_rs,
            is_reload: false,
            elapsed_ms: 0.0,
        };

        let pending = PendingCompile {
            mirx: Rc::new(RefCell::new(Some(initial_mirx))),
            sync: Rc::new(RefCell::new(None)),
        };
        let loader_buf = Rc::clone(&pending.mirx);

        let observed_sync = Rc::clone(&pending.sync);
        app.add_plugin(
            ModuleResourcesPlugin::new()
                .with_byte_loader(move |token| {
                    if token != "playground" {
                        return None;
                    }
                    let bytes = loader_buf.borrow().clone()?;
                    Some(Ok::<Vec<u8>, String>(bytes))
                })
                .on_sync(move |event| {
                    if event.token == "playground" {
                        let outcome = match &event.error {
                            Some(error) => Err(error.clone()),
                            None => event
                                .module_id
                                .ok_or_else(|| "Missing preview module".to_owned()),
                        };
                        *observed_sync.borrow_mut() = Some(outcome);
                    }
                }),
        );

        let root = app.spawn_root().id();
        app.compose(root, stage_shell(String::from("playground::panel")));
        app.step();

        Ok(Self {
            app,
            root,
            pending,
            last_report: initial_report,
            showing_fault: false,
            reloads: 0,
        })
    }

    pub fn initial_report(&self) -> &CompileReport {
        &self.last_report
    }

    pub fn compile_and_reload(
        &mut self,
        source: &str,
        theme: BundleTheme,
        elapsed_ms: f64,
    ) -> CompileReport {
        let compiled = match Compiler::new()
            .with_module_name("playground")
            .compile_str(source)
        {
            Ok(out) => out,
            Err(err) => {
                return CompileReport {
                    ok: false,
                    error: Some(err.to_string()),
                    mirx_bytes: self.last_report.mirx_bytes,
                    mrvm_bytes: self.last_report.mrvm_bytes,
                    fn_count: self.last_report.fn_count,
                    blueprint_count: self.last_report.blueprint_count,
                    capabilities: self.last_report.capabilities.clone(),
                    schedule: self.last_report.schedule,
                    models: self.last_report.models.clone(),
                    composes: self.last_report.composes.clone(),
                    bind_rs: self.last_report.bind_rs.clone(),
                    is_reload: false,
                    elapsed_ms,
                };
            }
        };

        if !compiled.summary.composes.iter().any(|c| c.name == "panel") {
            return CompileReport {
                ok: false,
                error: Some(String::from(
                    "missing exported `#[compose(export)] pub fn panel(...)` entry point",
                )),
                mirx_bytes: self.last_report.mirx_bytes,
                mrvm_bytes: self.last_report.mrvm_bytes,
                fn_count: compiled.summary.function_count,
                blueprint_count: compiled.summary.blueprint_count,
                capabilities: format_capabilities(compiled.summary.capabilities),
                schedule: ScheduleCounts::default(),
                models: compiled
                    .summary
                    .models
                    .iter()
                    .map(|m| m.name.clone())
                    .collect(),
                composes: compiled
                    .summary
                    .composes
                    .iter()
                    .map(|c| c.name.clone())
                    .collect(),
                bind_rs: compiled.bind_rs,
                is_reload: false,
                elapsed_ms,
            };
        }

        let mrvm_len = compiled.mrvm_bytes.len();
        let mirx_bytes = match package_bundle(compiled.mrvm_bytes, theme) {
            Ok(bytes) => bytes,
            Err(err) => {
                return CompileReport {
                    ok: false,
                    error: Some(err),
                    mirx_bytes: self.last_report.mirx_bytes,
                    mrvm_bytes: self.last_report.mrvm_bytes,
                    fn_count: self.last_report.fn_count,
                    blueprint_count: self.last_report.blueprint_count,
                    capabilities: self.last_report.capabilities.clone(),
                    schedule: self.last_report.schedule,
                    models: self.last_report.models.clone(),
                    composes: self.last_report.composes.clone(),
                    bind_rs: compiled.bind_rs,
                    is_reload: false,
                    elapsed_ms,
                };
            }
        };

        // Pre-verify the complete MIRX module before committing the hot reload.
        let module = match Module::from_mirx(mirx_bytes.clone()) {
            Ok(module) => module,
            Err(err) => {
                return CompileReport {
                    ok: false,
                    error: Some(err.to_string()),
                    mirx_bytes: self.last_report.mirx_bytes,
                    mrvm_bytes: self.last_report.mrvm_bytes,
                    fn_count: self.last_report.fn_count,
                    blueprint_count: self.last_report.blueprint_count,
                    capabilities: self.last_report.capabilities.clone(),
                    schedule: self.last_report.schedule,
                    models: self.last_report.models.clone(),
                    composes: self.last_report.composes.clone(),
                    bind_rs: compiled.bind_rs,
                    is_reload: false,
                    elapsed_ms,
                };
            }
        };

        if self.showing_fault {
            self.remount_stage("playground::panel");
            self.showing_fault = false;
        }

        let mirx_len = mirx_bytes.len();
        self.pending.sync.borrow_mut().take();
        *self.pending.mirx.borrow_mut() = Some(mirx_bytes);
        if let Err(err) = self.app.reload_module_token("playground") {
            return CompileReport {
                ok: false,
                error: Some(format!("schedule reload failed: {err:?}")),
                mirx_bytes: self.last_report.mirx_bytes,
                mrvm_bytes: self.last_report.mrvm_bytes,
                fn_count: self.last_report.fn_count,
                blueprint_count: self.last_report.blueprint_count,
                capabilities: self.last_report.capabilities.clone(),
                schedule: self.last_report.schedule,
                models: self.last_report.models.clone(),
                composes: self.last_report.composes.clone(),
                bind_rs: compiled.bind_rs,
                is_reload: false,
                elapsed_ms,
            };
        }
        self.app.step();
        let outcome = self
            .pending
            .sync
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Err("Preview reload did not complete".to_owned()));
        let view = module.view().expect("verified module");
        let is_reload = outcome.is_ok();
        let error = outcome.and_then(|id| self.activate_exports(id, view)).err();
        if error.is_none() {
            // Re-run layout/paint so StyleSheet updates installed by `setup()` appear
            // immediately without running user systems/timers a second time.
            let _ = self.app.render_dirty();
        }
        self.reloads = self.reloads.saturating_add(1);

        let report = CompileReport {
            ok: error.is_none(),
            error,
            mirx_bytes: mirx_len,
            mrvm_bytes: mrvm_len,
            fn_count: compiled.summary.function_count,
            blueprint_count: compiled.summary.blueprint_count,
            capabilities: format_capabilities(compiled.summary.capabilities),
            schedule: ScheduleCounts::from_view(view),
            models: compiled
                .summary
                .models
                .iter()
                .map(|m| m.name.clone())
                .collect(),
            composes: compiled
                .summary
                .composes
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            bind_rs: compiled.bind_rs,
            is_reload,
            elapsed_ms,
        };
        self.last_report = report.clone();
        report
    }

    fn activate_exports(&mut self, id: ModuleId, view: ModuleView<'_>) -> Result<(), String> {
        for (kind, name, can_autobind) in scheduled_exports(view) {
            if kind == ExportKind::Install && can_autobind {
                self.app
                    .install_module((id, name.to_owned()))
                    .map_err(|err| format!("install {name}: {err}"))?;
            }
        }
        VmRuntime::install_scheduler_exports(&mut self.app, id)
            .map_err(|err| format!("register scheduler exports: {err}"))
    }

    pub fn show_fault_demo(&mut self, missing_target: &str) {
        self.remount_stage(missing_target);
        self.showing_fault = true;
        self.app.step();
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.app.with_theme(palette::studio(dark));
    }

    pub fn set_locale(&mut self, zh: bool) {
        let locale = if zh { Locale::ZhCn } else { Locale::EnUs };
        if let Some(i18n) = self.app.world.resource_mut::<I18n>() {
            i18n.set_locale(locale);
        }
        self.app.step();
    }

    pub fn tick(&mut self) -> bool {
        self.app.tick()
    }

    fn remount_stage(&mut self, target: &str) {
        let new_root = self.app.spawn_root().id();
        self.app
            .compose(new_root, stage_shell(String::from(target)));
        mirui::ui::despawn_subtree(&mut self.app.world, self.root);
        self.root = new_root;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirui::ui::{Children, widgets::Text};
    use mirvm::Val;

    fn collect_texts(world: &mirui::ecs::World, root: Entity) -> Vec<String> {
        let i18n = world.resource::<I18n>();
        let mut out = Vec::new();
        let mut stack = vec![root];
        while let Some(e) = stack.pop() {
            if let Some(text) = world.get::<Text>(e) {
                out.push(text.resolve(i18n).into_owned());
            }
            if let Some(children) = world.get::<Children>(e) {
                for &c in children.0.iter().rev() {
                    stack.push(c);
                }
            }
        }
        out
    }

    #[test]
    fn exported_motion_runs_after_explicit_registration() {
        use mirui::ui::{IdMap, Style};
        use mirvm::runtime::VmLocalComponents;

        let source = r#"
            #[component]
            struct Start;

            #[system(export)]
            fn launch(rows: query!(Entity, Start), commands: commands!()) {
                for (entity, _) in rows {
                    commands.insert(entity, Pulse(SNAPPY.motion(8, 24)));
                    commands.remove::<Start>(entity);
                }
            }

            #[animate(component = Pulse, export)]
            fn apply_width(value: motion!(), style: component!(mut Style)) {
                style.layout.width = Dimension::Px(value);
            }

            #[install(export)]
            fn setup(app: &mut Setup<'_>) {
                app.add_system(launch::system());
            }

            #[compose(export)]
            fn panel() -> Entity {
                ui! {
                    View (id: "pulse", width: 8, height: 12) [
                        Start,
                    ]
                }
            }
        "#;
        let compiled = Compiler::new().compile_str(source).unwrap();
        let module = Module::from_mrvm(compiled.mrvm_bytes).unwrap();
        let mut app = App::headless(40, 20);
        app.with_default_systems();
        app.add_resource(MonoClock::manual(0));
        let root = app.spawn_root().id();
        let id = app.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
        let entity = app.world.resource::<IdMap>().unwrap().get("pulse").unwrap();
        app.step();
        assert!(
            app.world
                .get::<VmLocalComponents>(entity)
                .unwrap()
                .get(id, 0)
                .is_some()
        );

        app.install_module(id).unwrap();
        let pulse = app.module_system((id, "Pulse")).unwrap();
        app.add_system(pulse);
        for _ in 0..60 {
            app.world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(16);
            app.step();
        }
        assert_eq!(
            app.world.get::<Style>(entity).unwrap().layout.width,
            Dimension::Px(Fixed::from_int(24))
        );
        let components = app.world.get::<VmLocalComponents>(entity).unwrap();
        assert!(components.get(id, 0).is_none());
        assert!(components.get(id, 1).is_none());
    }

    #[test]
    fn ecs_lab_runs_and_rebinds_across_preview_reloads() {
        use mirui::input::event::gesture::GestureEvent;
        use mirui::ui::Style;
        use mirui::ui::widgets::drop_shadow::DropShadow;
        use mirvm::runtime::VmLocalComponents;

        let mut host = PlaygroundHost::new(App::headless(380, 280), true).unwrap();
        host.app.add_resource(MonoClock::manual(0));
        let reload = |host: &mut PlaygroundHost<_, _>, source, theme| {
            let report = host.compile_and_reload(source, theme, 0.0);
            assert!(report.ok, "{:?}", report.error);
            report
        };
        let tick = |host: &mut PlaygroundHost<_, _>, ms| {
            host.app
                .world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(ms);
            host.app.step();
        };
        let field = |host: &PlaygroundHost<_, _>, name, index| {
            let entity = host.app.world.find_by_id(name).unwrap();
            host.app.world.get::<VmLocalComponents>(entity).unwrap().0[0]
                .fields
                .as_slice()[index]
        };
        let radius = |host: &PlaygroundHost<_, _>| {
            let card = host.app.world.find_by_id("beacon-card").unwrap();
            host.app.world.get::<Style>(card).unwrap().border_radius
        };
        let module = host.app.module("playground").unwrap().id();
        let report = reload(&mut host, presets::ECS_LAB, BundleTheme::EcsLab);
        assert!(report.capabilities.contains(&"ECS_SYSTEMS"));
        assert_eq!(
            (
                report.schedule.systems,
                report.schedule.timers,
                report.schedule.installs
            ),
            (2, 1, 1)
        );
        tick(&mut host, 16);
        assert_eq!(radius(&host), Fixed::from_int(14));
        assert_eq!(field(&host, "beacon", 1), Val::i32(1));
        assert_eq!(host.app.world.query::<DropShadow>().iter().count(), 1);

        let beacon = host.app.world.find_by_id("beacon").unwrap();
        for _ in 0..24 {
            tick(&mut host, 16);
        }
        let width = host.app.world.get::<Style>(beacon).unwrap().layout.width;
        assert!(matches!(width, Dimension::Px(width) if width > Fixed::from_int(100)));
        mirui::__macro_support::dispatch_entity_gesture(
            &mut host.app.world,
            &GestureEvent::Tap {
                x: Fixed::ONE,
                y: Fixed::ONE,
                target: beacon,
            },
            1,
        )
        .unwrap();
        tick(&mut host, 16);
        assert_eq!(field(&host, "beacon", 1), Val::i32(2));

        reload(&mut host, presets::ECS_LAB, BundleTheme::EcsLab);
        let updated = presets::ECS_LAB.replace("border_radius: 14", "border_radius: 19");
        reload(&mut host, updated.as_str(), BundleTheme::EcsLab);
        let elapsed = field(&host, "beacon", 0).as_i32().unwrap();
        let beats = field(&host, "beat", 0).as_i32().unwrap();
        tick(&mut host, 16);
        assert_eq!(radius(&host), Fixed::from_int(19));
        assert_eq!(field(&host, "beacon", 0), Val::i32(elapsed + 16));
        for _ in 0..15 {
            tick(&mut host, 16);
        }
        assert_eq!(field(&host, "beat", 0), Val::i32(beats + 1));

        let extended = format!(
            r#"{updated}
            #[system(export)]
            fn new_system(rows: query!(Entity, mut Beacon)) {{
                for (_, beacon) in rows {{
                    beacon.pulses = beacon.pulses + 10;
                }}
            }}
            #[timer(every = 16, export)]
            fn new_timer(rows: query!(Entity, mut Beat)) {{
                for (_, beat) in rows {{
                    beat.count = beat.count + 100;
                }}
            }}
        "#
        );
        reload(&mut host, extended.as_str(), BundleTheme::EcsLab);
        let pulses = field(&host, "beacon", 1).as_i32().unwrap();
        let beats = field(&host, "beat", 0).as_i32().unwrap();
        tick(&mut host, 16);
        assert_eq!(field(&host, "beacon", 1), Val::i32(pulses + 10));
        tick(&mut host, 16);
        assert_eq!(field(&host, "beat", 0), Val::i32(beats + 100));

        for (source, theme) in [
            (presets::TELEMETRY_HUD, BundleTheme::Telemetry),
            (presets::ECS_LAB, BundleTheme::EcsLab),
            (presets::MOTION_LAB, BundleTheme::MotionLab),
            (presets::ECS_LAB, BundleTheme::EcsLab),
        ] {
            reload(&mut host, source, theme);
            tick(&mut host, 16);
            assert_eq!(
                host.app.module("playground").map(|handle| handle.id()),
                Some(module)
            );
        }
        assert_eq!(field(&host, "beacon", 1), Val::i32(1));

        for dark in [true, false] {
            host.set_dark(dark);
            for (zh, title) in [(false, "Signal Beacon"), (true, "信号灯")] {
                host.set_locale(zh);
                let labels = collect_texts(&host.app.world, host.root);
                assert!(labels.iter().any(|label| label == title));
                assert!(host.app.snapshot().unwrap().is_some());
            }
        }
    }

    #[test]
    fn motion_lab_plays_frames_and_animates_alert_presence() {
        use mirui::anim::{TransformState, is_exiting};
        use mirui::ui::OffscreenRender;

        let mut host = PlaygroundHost::new(App::headless(380, 280), true).unwrap();
        host.app.world.insert_resource(MonoClock::manual(0));
        let report = host.compile_and_reload(presets::MOTION_LAB, BundleTheme::MotionLab, 0.0);
        assert!(report.ok, "{:?}", report.error);
        let module = host.app.module("playground").unwrap().id();
        let slot = host.app.module_model_slot(module, "MotionLab").unwrap();
        let tick = |host: &mut PlaygroundHost<_, _>, ms| {
            host.app
                .world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(ms);
            host.app.step();
        };
        let pixels = |host: &mut PlaygroundHost<_, _>| {
            host.app
                .snapshot()
                .unwrap()
                .unwrap()
                .pixels()
                .unwrap()
                .unwrap()
                .bytes()
                .to_vec()
        };
        let readout = |host: &PlaygroundHost<_, _>| {
            let world = &host.app.world;
            let entity = world.find_by_id("motion_readout").unwrap();
            let text = world.get::<Text>(entity).unwrap().resolve(None);
            text.trim_end_matches('%').parse::<i32>().unwrap()
        };
        let tile = host.app.world.find_by_id("motion_tile").unwrap();
        let tile_style = |host: &PlaygroundHost<_, _>| {
            let world = &host.app.world;
            let style = world.get::<Style>(tile).unwrap();
            let scale = world
                .get::<TransformState>(tile)
                .copied()
                .unwrap_or_default()
                .sx;
            (style.bg_color, style.border_radius, scale)
        };
        tick(&mut host, 16);
        assert_eq!(readout(&host), 24);
        let resting_tile = tile_style(&host);
        let initial = pixels(&mut host);
        assert!(
            initial
                .chunks_exact(4)
                .any(|pixel| pixel == [59, 206, 174, 255])
        );
        tick(&mut host, 120);
        assert_ne!(pixels(&mut host), initial, "only the sprite is running");

        host.app
            .call_model_method(module, slot, "toggle_alert", &[])
            .unwrap();
        host.app.step();
        let alert = host.app.world.find_by_id("motion_alert").unwrap();
        let opacity = |host: &PlaygroundHost<_, _>| {
            host.app
                .world
                .get::<OffscreenRender>(alert)
                .unwrap()
                .opacity
        };
        assert_eq!(opacity(&host), 0);
        tick(&mut host, 48);
        assert!((24..86).contains(&readout(&host)));
        assert!(opacity(&host) > 0 && opacity(&host) < 255);
        let moving_tile = tile_style(&host);
        assert_ne!(moving_tile.0, resting_tile.0);
        assert!((Fixed::from_int(6)..Fixed::from_int(16)).contains(&moving_tile.1));
        assert_ne!(moving_tile.2, resting_tile.2);
        for _ in 0..60 {
            tick(&mut host, 16);
        }
        assert_eq!(readout(&host), 86);
        assert_eq!(opacity(&host), 255);
        assert_ne!(tile_style(&host).0, moving_tile.0);
        assert_eq!(tile_style(&host).1, Fixed::from_int(16));
        assert_eq!(tile_style(&host).2, Fixed::from_f32(1.12));

        host.app
            .call_model_method(module, slot, "toggle_alert", &[])
            .unwrap();
        host.app.step();
        assert!(is_exiting(&host.app.world, alert));
        tick(&mut host, 48);
        assert!(opacity(&host) > 0 && opacity(&host) < 255);
        for _ in 0..60 {
            tick(&mut host, 16);
        }
        assert!(!is_exiting(&host.app.world, alert));
        assert_eq!(readout(&host), 24);
        assert!(mirui::ui::branch::is_hidden_in_tree(&host.app.world, alert));
    }

    #[test]
    fn telemetry_to_track_hot_reload_preserves_rpm_and_blocks_unsafe() {
        let app = App::headless(380, 280);
        let mut host = PlaygroundHost::new(app, true).expect("boot playground host");

        // Initial Telemetry HUD mounts with RPM 4800 and EN i18n banner
        let texts = collect_texts(&host.app.world, host.root);
        assert!(texts.iter().any(|t| t == "4800"), "texts: {texts:?}");
        assert!(
            texts.iter().any(|t| t == "Telemetry Unit"),
            "texts: {texts:?}"
        );

        // Mutate Telemetry::rpm via rev(400) -> 4800 + 400 + 300 (Sport bonus) = 5500
        let mod_id = host
            .app
            .module("playground")
            .expect("playground module")
            .id();
        let slot = host
            .app
            .module_model_slot(mod_id, "Telemetry")
            .expect("Telemetry slot");
        host.app
            .call_model_method(mod_id, slot, "rev", &[Val::i32(400)])
            .expect("rev");
        host.app.step();
        assert_eq!(host.app.read_model_field(slot, "rpm"), Ok(Val::i32(5500)));

        // Hot-reload to Track HUD -> UI changes, RPM 5500 MUST be preserved!
        let track_report = host.compile_and_reload(presets::TRACK_HUD, BundleTheme::TrackHud, 1.5);
        assert!(
            track_report.ok,
            "track reload error: {:?}",
            track_report.error
        );
        assert!(track_report.is_reload);
        assert!(track_report.capabilities.contains(&"UI_TREE"));
        assert!(track_report.capabilities.contains(&"MODELS"));
        assert!(track_report.bind_rs.contains("pub struct TelemetryHandle"));
        assert_eq!(host.app.read_model_field(slot, "rpm"), Ok(Val::i32(5500)));
        let track_texts = collect_texts(&host.app.world, host.root);
        assert!(track_texts.iter().any(|t| t == "5500"));
        assert!(track_texts.iter().any(|t| t == "Track Attack"));

        // Switch locale to ZH -> co-packaged i18n overlay updates immediately
        host.set_locale(true);
        let zh_texts = collect_texts(&host.app.world, host.root);
        assert!(zh_texts.iter().any(|t| t == "高速模式"), "zh: {zh_texts:?}");

        // Denylist check: compiling `unsafe {}` fails cleanly while preserving RPM 5500!
        let bad =
            host.compile_and_reload("pub fn bad() { unsafe { } }", BundleTheme::Telemetry, 0.5);
        assert!(!bad.ok);
        assert!(bad.error.as_deref().unwrap_or("").contains("unsafe"));
        assert_eq!(host.app.read_model_field(slot, "rpm"), Ok(Val::i32(5500)));

        // Mount fault demo renders `[MRVM // MOUNT FAULT]` without panicking!
        host.show_fault_demo("playground::missing_panel");
        let fault_texts = collect_texts(&host.app.world, host.root);
        assert!(
            fault_texts.iter().any(|t| t.contains("MOUNT FAULT")),
            "fault_texts: {fault_texts:?}"
        );

        // Recovering via compile_and_reload restores live module cleanly
        let recovered =
            host.compile_and_reload(presets::TELEMETRY_HUD, BundleTheme::Telemetry, 1.0);
        assert!(recovered.ok);
        let json = recovered.to_json();
        assert!(json.contains("\"ok\":true"));
        assert!(json.contains("\"UI_TREE\""));
    }

    #[test]
    fn hud_panel_adapts_layout_and_font_size_to_viewport_width() {
        use mirui::ui::{ComputedRect, FontSize};

        let mut narrow_host =
            PlaygroundHost::new(App::headless(260, 240), false).expect("narrow boot");
        let mut wide_host = PlaygroundHost::new(App::headless(540, 360), false).expect("wide boot");
        // Second step settles responsive @(id(hud).width) bindings after initial layout pass.
        narrow_host.app.step();
        wide_host.app.step();

        let narrow_hud = narrow_host.app.world.find_by_id("hud").expect("narrow hud");
        let wide_hud = wide_host.app.world.find_by_id("hud").expect("wide hud");

        let narrow_w = narrow_host
            .app
            .world
            .get::<ComputedRect>(narrow_hud)
            .expect("narrow rect")
            .0
            .w
            .to_int();
        let wide_w = wide_host
            .app
            .world
            .get::<ComputedRect>(wide_hud)
            .expect("wide rect")
            .0
            .w
            .to_int();

        assert!(
            (210..=240).contains(&narrow_w),
            "narrow_w={narrow_w} should fill 260px viewport minus padding"
        );
        assert!(
            (490..=520).contains(&wide_w),
            "wide_w={wide_w} should fill 540px viewport minus padding"
        );

        let find_rpm_font = |world: &mirui::ecs::World, root: Entity| -> Option<FontSize> {
            let i18n = world.resource::<I18n>();
            let mut stack = vec![root];
            while let Some(e) = stack.pop() {
                if let Some(t) = world.get::<Text>(e)
                    && t.resolve(i18n) == "4800"
                {
                    return world.get::<Style>(e).map(|s| s.font_size);
                }
                if let Some(children) = world.get::<Children>(e) {
                    stack.extend(children.0.iter().copied());
                }
            }
            None
        };

        assert_eq!(
            find_rpm_font(&narrow_host.app.world, narrow_host.root),
            Some(FontSize::pixels(24))
        );
        assert_eq!(
            find_rpm_font(&wide_host.app.world, wide_host.root),
            Some(FontSize::pixels(44))
        );
    }

    #[test]
    fn all_playground_texts_have_mapped_glyphs_in_studio_fonts() {
        let limits = &mirx::reader::PayloadLimits::HOST;
        let base_font = Font::from_mirx("Geist Studio", 12, UI_FONT_MIRX, limits).unwrap();
        let fallback_font =
            Font::from_mirx("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits).unwrap();

        let mut host = PlaygroundHost::new(App::headless(431, 420), false).unwrap();
        let mut missing = Vec::new();

        for (name, source, theme) in [
            ("telemetry", presets::TELEMETRY_HUD, BundleTheme::Telemetry),
            ("track", presets::TRACK_HUD, BundleTheme::TrackHud),
            ("motion", presets::MOTION_LAB, BundleTheme::MotionLab),
            ("ecs", presets::ECS_LAB, BundleTheme::EcsLab),
            ("nearby", presets::NEARBY, BundleTheme::Nearby),
            (
                "orbit_console",
                presets::ORBIT_CONSOLE,
                BundleTheme::Telemetry,
            ),
            (
                "tabbar_widgets",
                presets::TABBAR_WIDGETS,
                BundleTheme::Telemetry,
            ),
            ("glass_theme", presets::GLASS_THEME, BundleTheme::Telemetry),
            ("three_body", presets::THREE_BODY, BundleTheme::Telemetry),
        ] {
            let report = host.compile_and_reload(source, theme, 0.0);
            assert!(report.ok, "{name}: {:?}", report.error);
            if name == "motion" {
                let module = host.app.module("playground").unwrap().id();
                let slot = host.app.module_model_slot(module, "MotionLab").unwrap();
                host.app
                    .call_model_method(module, slot, "toggle_alert", &[])
                    .unwrap();
                host.app.step();
            }
            for zh in [false, true] {
                host.set_locale(zh);
                for text in collect_texts(&host.app.world, host.root) {
                    for ch in text.chars().filter(|ch| !ch.is_whitespace()) {
                        let mapped = base_font.map_char(ch).is_some()
                            || fallback_font.map_char(ch).is_some();
                        if !mapped {
                            missing.push((name, zh, ch, text.clone()));
                        }
                    }
                }
            }
        }

        assert!(
            missing.is_empty(),
            "unmapped playground characters (would render as blank .notdef): {missing:?}"
        );
    }

    #[test]
    fn ecs_lab_renders_beacon_drop_shadow_caption_and_button() {
        use mirui::ui::ComputedRect;

        let mut host = PlaygroundHost::new(App::headless(431, 420), false).unwrap();
        host.app.add_resource(MonoClock::manual(0));
        let report = host.compile_and_reload(presets::ECS_LAB, BundleTheme::EcsLab, 0.0);
        assert!(report.ok, "{:?}", report.error);
        host.set_locale(true);
        host.app.step();

        let snap = host.app.snapshot().unwrap().unwrap();
        let view = snap.pixels().unwrap().unwrap();
        let stride = view.stride();
        let bytes = view.bytes();
        let pixel = |x: i32, y: i32| -> [u8; 4] {
            let offset = y as usize * stride + x as usize * 4;
            [
                bytes[offset],
                bytes[offset + 1],
                bytes[offset + 2],
                bytes[offset + 3],
            ]
        };

        let beacon = host.app.world.find_by_id("beacon").unwrap();
        let beacon_rect = host.app.world.get::<ComputedRect>(beacon).unwrap().0;
        let bx = (beacon_rect.x + beacon_rect.w / Fixed::from_int(2)).to_int();
        let by = (beacon_rect.y + beacon_rect.h / Fixed::from_int(2)).to_int();
        let beacon_px = pixel(bx, by);
        assert!(
            beacon_px[2] > 200 && beacon_px[0] < 80,
            "expected primary blue beacon pixel at ({bx},{by}), got {beacon_px:?}"
        );

        // Drop shadow sits just below the beacon inside the SurfaceVariant stage.
        let stage_bg = pixel(beacon_rect.x.to_int() - 24, by);
        let shadow_y = (beacon_rect.y + beacon_rect.h).to_int() + 3;
        let shadow_px = pixel(bx, shadow_y);
        assert!(
            shadow_px[0] < stage_bg[0] && shadow_px[1] < stage_bg[1] && shadow_px[2] < stage_bg[2],
            "expected drop shadow darker than stage bg {stage_bg:?} at ({bx},{shadow_y}), got {shadow_px:?}"
        );

        // Verify caption and button text rects contain dark ink pixels (frame did not abort).
        let i18n = host.app.world.resource::<I18n>();
        let mut stack = vec![host.root];
        let mut checked = 0usize;
        while let Some(entity) = stack.pop() {
            if let Some(text) = host.app.world.get::<Text>(entity) {
                let resolved = text.resolve(i18n);
                if matches!(
                    resolved.as_ref(),
                    "脉冲由弹性动效驱动。" | "发送脉冲" | "心跳"
                ) {
                    let rect = host.app.world.get::<ComputedRect>(entity).unwrap().0;
                    let x0 = rect.x.to_int().max(0);
                    let y0 = rect.y.to_int().max(0);
                    let x1 = (rect.x + rect.w).to_int().min(430);
                    let y1 = (rect.y + rect.h).to_int().min(419);
                    let has_ink = (y0..=y1).any(|y| (x0..=x1).any(|x| pixel(x, y)[0] < 180));
                    assert!(
                        has_ink,
                        "expected rendered ink pixels for {:?} in rect {:?}",
                        resolved.as_ref(),
                        rect
                    );
                    checked += 1;
                }
            }
            if let Some(children) = host.app.world.get::<Children>(entity) {
                stack.extend(children.0.iter().copied());
            }
        }
        assert_eq!(checked, 3);
    }

    #[test]
    fn ecs_lab_reschedules_timer_period_on_hot_reload() {
        use mirvm::runtime::VmLocalComponents;

        let mut host = PlaygroundHost::new(App::headless(380, 280), true).unwrap();
        host.app.add_resource(MonoClock::manual(0));
        let report = host.compile_and_reload(presets::ECS_LAB, BundleTheme::EcsLab, 0.0);
        assert!(report.ok, "{:?}", report.error);

        let tick = |host: &mut PlaygroundHost<_, _>, ms| {
            host.app
                .world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(ms);
            host.app.step();
        };
        let beats = |host: &PlaygroundHost<_, _>| {
            let entity = host.app.world.find_by_id("beat").unwrap();
            host.app.world.get::<VmLocalComponents>(entity).unwrap().0[0]
                .fields
                .as_slice()[0]
                .as_i32()
                .unwrap()
        };

        // Arm the initial 250ms timer and advance 100ms: should not fire yet.
        tick(&mut host, 0);
        for _ in 0..4 {
            tick(&mut host, 25);
        }
        assert_eq!(beats(&host), 0);

        // Hot-reload `every = 250` -> `every = 25`: cadence must update immediately.
        let faster = presets::ECS_LAB.replace("every = 250", "every = 25");
        let report = host.compile_and_reload(&faster, BundleTheme::EcsLab, 0.0);
        assert!(report.ok, "{:?}", report.error);
        for _ in 0..4 {
            tick(&mut host, 25);
        }
        assert_eq!(beats(&host), 4);

        // Hot-reload `every = 25` -> `every = 2000`: remount resets Beat to 0 and slows cadence immediately.
        let slower = presets::ECS_LAB.replace("every = 250", "every = 2000");
        let report = host.compile_and_reload(&slower, BundleTheme::EcsLab, 0.0);
        assert!(report.ok, "{:?}", report.error);
        for _ in 0..4 {
            tick(&mut host, 25);
        }
        assert_eq!(beats(&host), 0);
        tick(&mut host, 1900);
        assert_eq!(beats(&host), 1);
    }

    #[test]
    fn all_gallery_and_nearby_presets_compile_mount_and_render_cleanly() {
        use mirui::ui::widgets::{BackgroundBlur, Canvas, TabBar, WidgetTransform3D};

        let mut host = PlaygroundHost::new(App::headless(400, 320), true).unwrap();
        host.app.add_resource(MonoClock::manual(0));

        for (name, source, theme) in [
            ("nearby", presets::NEARBY, BundleTheme::Nearby),
            (
                "orbit_console",
                presets::ORBIT_CONSOLE,
                BundleTheme::Telemetry,
            ),
            (
                "tabbar_widgets",
                presets::TABBAR_WIDGETS,
                BundleTheme::Telemetry,
            ),
            ("glass_theme", presets::GLASS_THEME, BundleTheme::Telemetry),
            ("three_body", presets::THREE_BODY, BundleTheme::Telemetry),
        ] {
            let report = host.compile_and_reload(source, theme, 0.0);
            assert!(report.ok, "preset `{name}` failed: {:?}", report.error);
            host.app
                .world
                .resource_mut::<MonoClock>()
                .unwrap()
                .advance_ms(100);
            host.app.step();

            match name {
                "nearby" => {
                    let canvas_ops = {
                        let q = host.app.world.query::<Canvas>();
                        q.iter().next().expect("nearby canvas").1.ops.len()
                    };
                    assert!(canvas_ops >= 8, "nearby canvas should paint pixel scene");
                    assert!(host.app.world.query::<TabBar>().iter().count() >= 1);
                    // Initial Forest palette should be active without mutating ThemeCatalog["dark"].
                    assert_eq!(
                        host.app.theme().resolve(ColorToken::Surface),
                        Color::rgb(20, 32, 26),
                        "nearby should apply initial Forest palette on mount"
                    );
                    assert_eq!(host.app.theme().id().as_str(), "dynamic");
                    let dark_catalog_surface = host
                        .app
                        .world
                        .resource::<mirui::ui::theme::ThemeCatalog>()
                        .and_then(|cat| cat.get("dark"))
                        .map(|t| t.resolve(ColorToken::Surface));
                    assert_ne!(
                        dark_catalog_surface,
                        Some(Color::rgb(20, 32, 26)),
                        "ephemeral palette must not overwrite ThemeCatalog[\"dark\"]"
                    );
                }
                "orbit_console" | "three_body" => {
                    let canvas_ops = {
                        let q = host.app.world.query::<Canvas>();
                        q.iter().next().expect("canvas").1.ops.len()
                    };
                    assert!(canvas_ops >= 6, "`{name}` canvas should paint ops");
                }
                "tabbar_widgets" => {
                    assert!(host.app.world.query::<TabBar>().iter().count() >= 1);
                }
                "glass_theme" => {
                    assert!(host.app.world.query::<BackgroundBlur>().iter().count() >= 1);
                    assert!(host.app.world.query::<WidgetTransform3D>().iter().count() >= 1);
                }
                _ => {}
            }
        }
    }
}
