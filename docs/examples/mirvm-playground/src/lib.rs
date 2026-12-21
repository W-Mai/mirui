use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::rc::Rc;

use mircc::{CompiledPreviewInfo, Compiler, StructuredDiagnostic};
use mirui::api::NativeApi;
use mirui::core::cache::MaxSize;
use mirui::core::i18n::{I18n, Locale};
use mirui::core::resource::ResourceManager;
use mirui::prelude::*;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::path::Path as VectorPath;
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::layout::{AlignItems, JustifyContent};
use mirui::ui::theme::ThemeCatalog;
use mirui_sprite_stack::{SpriteStackApi, SpriteStackPlugin};
use mirvm::format::{ExportKind, INIT_MODEL_SLOT, ModuleView, VerifyLimits, verify_module};
use mirvm::{
    BundleFont, CapabilityMask, MirvmAppExt, ModelSlotId, Module, ModuleId, ModulePackage,
    ModuleResourcesPlugin, VmRuntime, mount,
};

use mirui::app::plugins::AudioPlugin;
use mirui::audio::{AudioBank, SilentAudioSink};

static TONE_BANK: AudioBank = AudioBank::new(&[]);

mod model_json;
mod palette;
mod preflight;
pub use preflight::check_device_json;
pub mod presets;
pub mod project;
#[cfg(target_arch = "wasm32")]
mod web;

pub(crate) fn playground_compiler() -> Compiler {
    Compiler::new()
        .with_module_name("playground")
        .with_api(SpriteStackApi::description())
}

const UI_FONT_MIRX: &[u8] = include_bytes!("../../../../src/gallery/demos/assets/ui_geist.mirx");
const FALLBACK_CJK_MIRX: &[u8] =
    include_bytes!("../../../../src/gallery/demos/assets/play_ui.mirx");
const BUNDLE_MONO_MIRX: &[u8] = include_bytes!("../../../../src/render/font/assets/default.mirx");
const NEARBY_PIXEL_MIRX: &[u8] =
    include_bytes!("../../../../src/gallery/demos/assets/nearby-menu.mirx");
const JET_MIRX: &[u8] = include_bytes!("../../../../gallery/pixel-flight/assets/jet.mirx");

static BOLT_PATH: VectorPath = path!("M 14 2 L 5 13 L 11 13 L 10 22 L 19 10 L 13 10 Z");
static APEX_CREST_PATH: VectorPath = path!(
    "M 12 3 L 21 12 L 17 12 L 12 7 L 7 12 L 3 12 Z M 12 11 L 21 20 L 17 20 L 12 15 L 7 20 L 3 20 Z"
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BundleTheme {
    Minimal,
    Telemetry,
    TrackHud,
    MotionLab,
    EcsLab,
    Nearby,
    Flight,
}

impl BundleTheme {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "telemetry" => Self::Telemetry,
            "track" => Self::TrackHud,
            "motion" => Self::MotionLab,
            "ecs" => Self::EcsLab,
            "nearby" => Self::Nearby,
            "flight" => Self::Flight,
            "minimal" => Self::Minimal,
            _ => Self::Minimal,
        }
    }
}

fn build_emblem_rgba(accent: (u8, u8, u8)) -> Vec<u8> {
    const N: usize = 24;
    let mut pixels = vec![0u8; N * N * 4];
    let cx = 11.5f32;
    let cy = 11.5f32;
    let (ar, ag, ab) = accent;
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

fn pulse_frames() -> Result<mirx::frames::EncodedFrames, mirx::frames::FrameWriteError> {
    use mirx::frames::{FrameSequence, FramesEncoder};
    use mirx::image::{ColorDescription, SampleLayout, SurfaceDescriptor};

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
    let mut encoder = FramesEncoder::new(sequence, surface)?.without_tiles()?;
    for radius in RADII {
        let mut rgba = [0u8; SIDE * SIDE * 4];
        for (index, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (index % SIDE).abs_diff(3);
            let y = (index / SIDE).abs_diff(3);
            let distance = x + y;
            if distance == 0 || distance == radius {
                pixel.copy_from_slice(&[59, 206, 174, 255]);
            }
        }
        encoder.push(&rgba)?;
    }
    encoder.finish()
}

fn package_bundle(mrvm_bytes: Vec<u8>, theme: BundleTheme) -> Result<Vec<u8>, String> {
    let pkg = match theme {
        BundleTheme::Minimal => ModulePackage::new(mrvm_bytes),
        BundleTheme::Telemetry => {
            let font = BundleFont::from_mirx(BUNDLE_MONO_MIRX)
                .map_err(|err| format!("open bundled font mirx: {err}"))?;
            ModulePackage::new(mrvm_bytes)
                .with_i18n(Locale::EnUs, "hud.banner", "Telemetry Unit")
                .with_i18n(Locale::ZhCn, "hud.banner", "遥测面板")
                .with_i18n(Locale::EnUs, "bundle.tag", "I18N Telemetry EN")
                .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 遥测 中文")
                .with_font("hud_mono", 8, font)
                .with_image_rgba("emblem_img", 24, 24, build_emblem_rgba((92, 114, 255)))
                .with_path("bolt_vec", &BOLT_PATH)
        }
        BundleTheme::TrackHud => {
            let font = BundleFont::from_mirx(BUNDLE_MONO_MIRX)
                .map_err(|err| format!("open bundled font mirx: {err}"))?;
            ModulePackage::new(mrvm_bytes)
                .with_i18n(Locale::EnUs, "track.banner", "Track Attack")
                .with_i18n(Locale::ZhCn, "track.banner", "高速模式")
                .with_i18n(Locale::EnUs, "bundle.tag", "I18N Track EN")
                .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 高速 中文")
                .with_font("hud_mono", 8, font)
                .with_image_rgba("track_emblem", 24, 24, build_emblem_rgba((52, 178, 84)))
                .with_path("bolt_vec", &APEX_CREST_PATH)
        }
        BundleTheme::EcsLab => ModulePackage::new(mrvm_bytes)
            .with_i18n(Locale::EnUs, "ecs.title", "Signal Beacon")
            .with_i18n(Locale::ZhCn, "ecs.title", "信号灯")
            .with_i18n(Locale::EnUs, "ecs.beat", "Clock")
            .with_i18n(Locale::ZhCn, "ecs.beat", "心跳")
            .with_i18n(Locale::EnUs, "ecs.caption", "A spring shapes each pulse.")
            .with_i18n(Locale::ZhCn, "ecs.caption", "脉冲由弹性动效驱动。")
            .with_i18n(Locale::EnUs, "ecs.pulse", "Send pulse")
            .with_i18n(Locale::ZhCn, "ecs.pulse", "发送脉冲"),
        BundleTheme::Nearby => {
            let nearby_font = BundleFont::from_mirx(NEARBY_PIXEL_MIRX)
                .map_err(|err| format!("open nearby pixel font mirx: {err}"))?;
            ModulePackage::new(mrvm_bytes).with_font("nearby_pixel", 12, nearby_font)
        }
        BundleTheme::MotionLab => {
            let frames = pulse_frames().map_err(|err| format!("encode pulse frames: {err:?}"))?;
            ModulePackage::new(mrvm_bytes)
                .with_i18n(Locale::EnUs, "motion.title", "Motion Lab")
                .with_i18n(Locale::ZhCn, "motion.title", "动效实验室")
                .with_i18n(Locale::EnUs, "motion.toggle", "Toggle alert")
                .with_i18n(Locale::ZhCn, "motion.toggle", "切换提示")
                .with_i18n(Locale::EnUs, "motion.alert", "Signal above threshold")
                .with_i18n(Locale::ZhCn, "motion.alert", "信号已超过上限")
                .with_frames("pulse_frames", frames)
        }
        BundleTheme::Flight => {
            ModulePackage::new(mrvm_bytes).with_ext_asset("sprite-stack", "jet", JET_MIRX)
        }
    };

    pkg.encode_mirx().map_err(|err| err.to_string())
}

pub(crate) fn normalize_asset_path(path: &str) -> String {
    path.trim()
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_owned()
}

pub(crate) fn resolve_asset_bytes<'a>(
    path: &str,
    virtual_assets: &'a BTreeMap<String, Vec<u8>>,
) -> Option<&'a [u8]> {
    let norm = normalize_asset_path(path);
    if let Some(bytes) = virtual_assets.get(&norm) {
        return Some(bytes.as_slice());
    }
    if let Some(stripped) = norm.strip_prefix("assets/")
        && let Some(bytes) = virtual_assets.get(stripped)
    {
        return Some(bytes.as_slice());
    }
    match norm.as_str() {
        "assets/jet.mirx" | "jet.mirx" => Some(JET_MIRX),
        _ => None,
    }
}

/// Render a real-pixel preview thumbnail `(w, h, rgba)` for any `.mirx` asset
/// (SpriteStack renders a 3/4 angled 2.5D view; standard IMAGE renders its pixels).
pub fn render_mirx_asset_preview_rgba(bytes: &[u8]) -> Result<(u16, u16, Vec<u8>), String> {
    // 1. SpriteStack .mirx -> render angled 2.5D preview via `SpriteStack` widget
    if let Ok(asset) = mirui_sprite_stack::SpriteStackAsset::from_mirx(Rc::<[u8]>::from(bytes)) {
        let (cw, ch) = asset.descriptor().canvas();
        let max_dim = cw.max(ch).max(1) as i32;
        let layers = asset.descriptor().layers().len().max(1) as i32;
        let extent = max_dim + layers / 2;
        let scale_num = (96 * 256 / extent.max(1)).clamp(256, 4 * 256);
        let scale = Fixed::from_bits(scale_num);

        let w: u16 = 160;
        let h: u16 = 120;
        let mut app = App::builder(FramebufSurface::headless(w, h))
            .with_config(AppConfig::default().with_offscreen_pool_budget(2 * 1024 * 1024))
            .build();
        app.add_plugin(SpriteStackPlugin);
        let handle = mirui::core::cache::Handle::new(asset);

        #[compose]
        fn asset_card(
            handle: mirui::core::cache::Handle<mirui_sprite_stack::SpriteStackAsset>,
            scale: Fixed,
        ) -> Entity {
            use mirui_sprite_stack::SpriteStack;
            ui! {
                SpriteStack (
                    asset: handle,
                    yaw: 34,
                    pitch: 24,
                    scale: scale,
                    width: Dimension::FULL,
                    height: Dimension::FULL,
                    bg_color: Color::rgb(17, 22, 31)
                )
            }
        }

        let root = app.spawn_root().id();
        app.compose(root, asset_card(handle, scale));
        app.step();
        let _ = app.render_dirty();
        let snap = app
            .snapshot()
            .map_err(|e| format!("snapshot failed: {e:?}"))?
            .ok_or_else(|| "no snapshot available".to_owned())?;
        let view = snap
            .pixels()
            .map_err(|e| format!("pixels failed: {e:?}"))?
            .ok_or_else(|| "no pixels".to_owned())?;
        let stride = view.stride();
        let raw = view.bytes();
        let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for y in 0..usize::from(h) {
            let start = y * stride;
            rgba.extend_from_slice(&raw[start..start + usize::from(w) * 4]);
        }
        return Ok((w, h, rgba));
    }

    // 2. Standard IMAGE .mirx -> decode owned texture and render centered inside 160×120 preview
    if let Ok(reader) = mirx::Reader::open(bytes)
        && let Some(chunk) = reader
            .chunks()
            .find(|c| c.chunk_type() == mirx::ChunkType::IMAGE)
        && let Ok(Some(image_ref)) = chunk.image()
        && let Ok(tex) = mirui::render::texture::Texture::from_image(
            image_ref,
            mirui::render::mirx::MirxDecodeOptions::default(),
        )
    {
        let w: u16 = 160;
        let h: u16 = 120;
        let mut app = App::headless(w, h);
        let src = mirui::ui::widgets::ImageSource::Handle(mirui::core::cache::Handle::new(tex));

        #[compose]
        fn img_card(src: mirui::ui::widgets::ImageSource) -> Entity {
            ui! {
                Column (
                    width: Dimension::FULL,
                    height: Dimension::FULL,
                    padding: 12,
                    align: AlignItems::Center,
                    justify: JustifyContent::Center,
                    bg_color: Color::rgb(17, 22, 31)
                ) {
                    Image (
                        src: src,
                        width: Dimension::FULL,
                        height: Dimension::FULL
                    )
                }
            }
        }

        let root = app.spawn_root().id();
        app.compose(root, img_card(src));
        app.step();
        let _ = app.render_dirty();
        let snap = app
            .snapshot()
            .map_err(|e| format!("snapshot failed: {e:?}"))?
            .ok_or_else(|| "no snapshot available".to_owned())?;
        let view = snap
            .pixels()
            .map_err(|e| format!("pixels failed: {e:?}"))?
            .ok_or_else(|| "no pixels".to_owned())?;
        let stride = view.stride();
        let raw = view.bytes();
        let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for y in 0..usize::from(h) {
            let start = y * stride;
            rgba.extend_from_slice(&raw[start..start + usize::from(w) * 4]);
        }
        return Ok((w, h, rgba));
    }

    Err("asset has no previewable SpriteStack or IMAGE chunk".into())
}

pub(crate) struct CompiledProject {
    pub output: mircc::CompileOutput,
    pub assets_rs: Option<String>,
    pub ext_assets: Vec<project::VirtualExtAsset>,
}

pub(crate) fn compile_project_files(
    files: &BTreeMap<String, String>,
    record_native_uses: bool,
) -> Result<CompiledProject, (String, Vec<StructuredDiagnostic>)> {
    let mut entry_name = String::from("lib.rs");
    let mut assets_rs: Option<String> = None;
    let mut ext_assets: Vec<project::VirtualExtAsset> = Vec::new();

    if let Some(toml_text) = files.get("mirvm.toml") {
        let manifest = project::VirtualManifest::parse(toml_text).map_err(|(line, msg)| {
            let diag = StructuredDiagnostic {
                file: "mirvm.toml".into(),
                line: line as u32,
                col: 1,
                severity: "error",
                code: "MANIFEST".into(),
                message: msg.clone(),
                notes: Vec::new(),
                help: Some(
                    "check `[module]` and `[assets.ext.<name>]` syntax in mirvm.toml".into(),
                ),
            };
            (format!("mirvm.toml:{line}: {msg}"), vec![diag])
        })?;
        entry_name = manifest.entry.clone();
        assets_rs = Some(manifest.generate_assets_rs());
        ext_assets = manifest.ext;
    }

    let (entry_name, root_source) = files
        .get_key_value(&entry_name)
        .or_else(|| files.get_key_value("lib.rs"))
        .or_else(|| files.get_key_value("module.rs"))
        .ok_or_else(|| {
            let msg = format!("missing entry file `{entry_name}` in virtual project");
            let diag = StructuredDiagnostic {
                file: entry_name.clone(),
                line: 1,
                col: 1,
                severity: "error",
                code: "ENTRY".into(),
                message: msg.clone(),
                notes: Vec::new(),
                help: None,
            };
            (msg, vec![diag])
        })?;

    let mut submodules = BTreeMap::new();
    for (k, v) in files {
        if k != entry_name && k != "mirvm.toml" && k.ends_with(".rs") {
            submodules.insert(k.clone(), v.clone());
        }
    }
    if let Some(gen_assets) = &assets_rs {
        submodules
            .entry(String::from("assets.rs"))
            .or_insert_with(|| gen_assets.clone());
    }

    // The compiler names its virtual root "lib.rs". Report the actual tab,
    // and omit generated sources that have no editable buffer.
    let mut compiled = playground_compiler()
        .with_native_uses(record_native_uses)
        .compile_sources(root_source, &submodules)
        .map_err(|err| {
            let mut diagnostics = err.structured_diagnostics();
            for d in &mut diagnostics {
                if d.file == "lib.rs" {
                    d.file.clone_from(entry_name);
                }
            }
            (err.to_string(), diagnostics)
        })?;
    compiled.native_uses.retain_mut(|site| {
        if site.file == "lib.rs" {
            site.file.clone_from(entry_name);
        }
        files.contains_key(&site.file)
    });
    Ok(CompiledProject {
        output: compiled,
        assets_rs,
        ext_assets,
    })
}

pub(crate) fn package_bundle_with_ext(
    mrvm_bytes: Vec<u8>,
    theme: BundleTheme,
    ext_assets: &[project::VirtualExtAsset],
    virtual_assets: &BTreeMap<String, Vec<u8>>,
) -> Result<(Vec<u8>, Vec<MirxAssetInfo>), String> {
    if ext_assets.is_empty() {
        let bytes = package_bundle(mrvm_bytes, theme)?;
        return Ok((bytes, bundle_assets_for_theme(theme)));
    }
    // Start from the base theme package (skipping BundleTheme::Flight's hardcoded jet if manifest declares ext assets)
    let base_theme = if theme == BundleTheme::Flight {
        BundleTheme::Minimal
    } else {
        theme
    };
    let mut pkg = match base_theme {
        BundleTheme::Minimal | BundleTheme::Flight => ModulePackage::new(mrvm_bytes),
        BundleTheme::Telemetry => {
            let font = BundleFont::from_mirx(BUNDLE_MONO_MIRX)
                .map_err(|err| format!("open bundled font mirx: {err}"))?;
            ModulePackage::new(mrvm_bytes)
                .with_i18n(Locale::EnUs, "hud.banner", "Telemetry Unit")
                .with_i18n(Locale::ZhCn, "hud.banner", "遥测面板")
                .with_i18n(Locale::EnUs, "bundle.tag", "I18N Telemetry EN")
                .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 遥测 中文")
                .with_font("hud_mono", 8, font)
                .with_image_rgba("emblem_img", 24, 24, build_emblem_rgba((92, 114, 255)))
                .with_path("bolt_vec", &BOLT_PATH)
        }
        BundleTheme::TrackHud => {
            let font = BundleFont::from_mirx(BUNDLE_MONO_MIRX)
                .map_err(|err| format!("open bundled font mirx: {err}"))?;
            ModulePackage::new(mrvm_bytes)
                .with_i18n(Locale::EnUs, "track.banner", "Track Attack")
                .with_i18n(Locale::ZhCn, "track.banner", "高速模式")
                .with_i18n(Locale::EnUs, "bundle.tag", "I18N Track EN")
                .with_i18n(Locale::ZhCn, "bundle.tag", "I18N 高速 中文")
                .with_font("hud_mono", 8, font)
                .with_image_rgba("track_emblem", 24, 24, build_emblem_rgba((52, 178, 84)))
                .with_path("bolt_vec", &APEX_CREST_PATH)
        }
        BundleTheme::EcsLab => ModulePackage::new(mrvm_bytes)
            .with_i18n(Locale::EnUs, "ecs.title", "Signal Beacon")
            .with_i18n(Locale::ZhCn, "ecs.title", "信号灯")
            .with_i18n(Locale::EnUs, "ecs.beat", "Clock")
            .with_i18n(Locale::ZhCn, "ecs.beat", "心跳")
            .with_i18n(Locale::EnUs, "ecs.caption", "A spring shapes each pulse.")
            .with_i18n(Locale::ZhCn, "ecs.caption", "脉冲由弹性动效驱动。")
            .with_i18n(Locale::EnUs, "ecs.pulse", "Send pulse")
            .with_i18n(Locale::ZhCn, "ecs.pulse", "发送脉冲"),
        BundleTheme::Nearby => {
            let nearby_font = BundleFont::from_mirx(NEARBY_PIXEL_MIRX)
                .map_err(|err| format!("open nearby pixel font mirx: {err}"))?;
            ModulePackage::new(mrvm_bytes).with_font("nearby_pixel", 12, nearby_font)
        }
        BundleTheme::MotionLab => {
            let frames = pulse_frames().map_err(|err| format!("encode pulse frames: {err:?}"))?;
            ModulePackage::new(mrvm_bytes)
                .with_i18n(Locale::EnUs, "motion.title", "Motion Lab")
                .with_i18n(Locale::ZhCn, "motion.title", "动效实验室")
                .with_i18n(Locale::EnUs, "motion.toggle", "Toggle alert")
                .with_i18n(Locale::ZhCn, "motion.toggle", "切换提示")
                .with_i18n(Locale::EnUs, "motion.alert", "Signal above threshold")
                .with_i18n(Locale::ZhCn, "motion.alert", "信号已超过上限")
                .with_frames("pulse_frames", frames)
        }
    };
    let mut infos = bundle_assets_for_theme(base_theme);
    for ext in ext_assets {
        let Some(bytes) = resolve_asset_bytes(&ext.mirx, virtual_assets) else {
            return Err(format!(
                "missing bundled asset `{}` declared in mirvm.toml — upload it into assets/ or fix the path",
                ext.mirx
            ));
        };
        let summary = project::summarize_mirx_bytes(bytes);
        pkg = pkg.with_ext_asset(ext.kind.clone(), ext.name.clone(), bytes);
        infos.push(MirxAssetInfo {
            kind: ext.kind.clone(),
            name: ext.name.clone(),
            detail: format!("{summary} ({})", ext.mirx),
            bytes: bytes.len(),
        });
    }
    let encoded = pkg.encode_mirx().map_err(|err| err.to_string())?;
    Ok((encoded, infos))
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
pub struct MirxAssetInfo {
    pub kind: String,
    pub name: String,
    pub detail: String,
    pub bytes: usize,
}

fn bundle_assets_for_theme(theme: BundleTheme) -> Vec<MirxAssetInfo> {
    match theme {
        BundleTheme::Minimal => Vec::new(),
        BundleTheme::Telemetry => vec![
            MirxAssetInfo {
                kind: "font".into(),
                name: "hud_mono".into(),
                detail: "8px bitmap (.mirx)".into(),
                bytes: BUNDLE_MONO_MIRX.len(),
            },
            MirxAssetInfo {
                kind: "image".into(),
                name: "emblem_img".into(),
                detail: "24x24 RGBA8888".into(),
                bytes: 24 * 24 * 4,
            },
            MirxAssetInfo {
                kind: "vector".into(),
                name: "bolt_vec".into(),
                detail: "SVG path (6 cmds)".into(),
                bytes: 96,
            },
            MirxAssetInfo {
                kind: "i18n".into(),
                name: "en-US / zh-CN".into(),
                detail: "hud.banner, bundle.tag".into(),
                bytes: 128,
            },
        ],
        BundleTheme::TrackHud => vec![
            MirxAssetInfo {
                kind: "font".into(),
                name: "hud_mono".into(),
                detail: "8px bitmap (.mirx)".into(),
                bytes: BUNDLE_MONO_MIRX.len(),
            },
            MirxAssetInfo {
                kind: "image".into(),
                name: "track_emblem".into(),
                detail: "24x24 RGBA8888".into(),
                bytes: 24 * 24 * 4,
            },
            MirxAssetInfo {
                kind: "vector".into(),
                name: "bolt_vec".into(),
                detail: "Apex crest vector".into(),
                bytes: 128,
            },
            MirxAssetInfo {
                kind: "i18n".into(),
                name: "en-US / zh-CN".into(),
                detail: "track.banner, bundle.tag".into(),
                bytes: 128,
            },
        ],
        BundleTheme::EcsLab => vec![MirxAssetInfo {
            kind: "i18n".into(),
            name: "en-US / zh-CN".into(),
            detail: "ecs.title, ecs.beat, ecs.caption, ecs.pulse".into(),
            bytes: 192,
        }],
        BundleTheme::Nearby => vec![MirxAssetInfo {
            kind: "font".into(),
            name: "nearby_pixel".into(),
            detail: "12px pixel font (.mirx)".into(),
            bytes: NEARBY_PIXEL_MIRX.len(),
        }],
        BundleTheme::MotionLab => vec![
            MirxAssetInfo {
                kind: "frames".into(),
                name: "pulse_frames".into(),
                detail: "8x8 RGBA x 4 frames @ 120ms".into(),
                bytes: 8 * 8 * 4 * 4,
            },
            MirxAssetInfo {
                kind: "i18n".into(),
                name: "en-US / zh-CN".into(),
                detail: "motion.title, motion.toggle, motion.alert".into(),
                bytes: 160,
            },
        ],
        BundleTheme::Flight => vec![MirxAssetInfo {
            kind: "sprite-stack".into(),
            name: "jet".into(),
            detail: project::summarize_mirx_bytes(JET_MIRX),
            bytes: JET_MIRX.len(),
        }],
    }
}

#[derive(Clone, Debug)]
pub struct CompileReport {
    pub ok: bool,
    pub error: Option<String>,
    pub diagnostics: Vec<StructuredDiagnostic>,
    /// Locations for the current successful bundle. Shared with the host's report.
    pub native_uses: Rc<[mircc::NativeUse]>,
    pub mirx_bytes: usize,
    pub mrvm_bytes: usize,
    pub fn_count: usize,
    pub blueprint_count: usize,
    pub capabilities: Vec<&'static str>,
    pub schedule: ScheduleCounts,
    pub models: Vec<String>,
    pub composes: Vec<String>,
    pub previews: Vec<CompiledPreviewInfo>,
    pub active_preview: Option<usize>,
    pub active_target: String,
    pub bind_rs: String,
    pub assets_rs: Option<String>,
    pub disasm: String,
    pub mirx_assets: Vec<MirxAssetInfo>,
    pub is_reload: bool,
    pub elapsed_ms: f64,
}

impl CompileReport {
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(self.bind_rs.len() + self.disasm.len() + 1024);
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
        out.push_str("\"native_uses\":[");
        for (i, site) in self.native_uses.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            out.push_str("{\"file\":");
            push_json_str(&mut out, &site.file);
            out.push_str(",\"namespace\":");
            push_json_str(&mut out, &site.namespace);
            let _ = write!(
                out,
                ",\"import\":{},\"local_id\":{},\"line\":{},\"col\":{},\"end_line\":{},\"end_col\":{}}}",
                site.import, site.local_id, site.line, site.column, site.end_line, site.end_column,
            );
        }
        out.push_str("],\"diagnostics\":[");
        for (i, d) in self.diagnostics.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"file\":");
            push_json_str(&mut out, &d.file);
            let _ = write!(out, ",\"line\":{},\"col\":{},\"severity\":", d.line, d.col);
            push_json_str(&mut out, d.severity);
            out.push_str(",\"code\":");
            push_json_str(&mut out, &d.code);
            out.push_str(",\"message\":");
            push_json_str(&mut out, &d.message);
            out.push_str(",\"help\":");
            match &d.help {
                Some(h) => push_json_str(&mut out, h),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        out.push_str("],");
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
        out.push_str(",\"previews\":[");
        for (i, p) in self.previews.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_str(&mut out, &p.name);
            out.push_str(",\"fn_name\":");
            push_json_str(&mut out, &p.fn_name);
            out.push_str(",\"source_file\":");
            push_json_str(&mut out, &p.source_file);
            let _ = write!(
                out,
                ",\"width\":{},\"height\":{},\"theme\":",
                p.width, p.height
            );
            match &p.theme {
                Some(t) => push_json_str(&mut out, t),
                None => out.push_str("null"),
            }
            out.push_str(",\"locale\":");
            match &p.locale {
                Some(l) => push_json_str(&mut out, l),
                None => out.push_str("null"),
            }
            out.push_str(",\"install\":");
            match &p.install {
                Some(ins) => push_json_str(&mut out, ins),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        out.push_str("],\"active_preview\":");
        match self.active_preview {
            Some(idx) => {
                let _ = write!(out, "{idx}");
            }
            None => out.push_str("null"),
        }
        out.push_str(",\"active_target\":");
        push_json_str(&mut out, &self.active_target);
        out.push_str(",\"mirx_assets\":[");
        for (i, a) in self.mirx_assets.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"kind\":");
            push_json_str(&mut out, &a.kind);
            out.push_str(",\"name\":");
            push_json_str(&mut out, &a.name);
            out.push_str(",\"detail\":");
            push_json_str(&mut out, &a.detail);
            let _ = write!(out, ",\"bytes\":{}}}", a.bytes);
        }
        out.push_str("],\"bind_rs\":");
        push_json_str(&mut out, &self.bind_rs);
        out.push_str(",\"assets_rs\":");
        match &self.assets_rs {
            Some(src) => push_json_str(&mut out, src),
            None => out.push_str("null"),
        }
        out.push_str(",\"disasm\":");
        push_json_str(&mut out, &self.disasm);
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

pub(crate) fn push_json_str(out: &mut String, s: &str) {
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
    mirx: Rc<RefCell<Option<Rc<[u8]>>>>,
    sync: Rc<RefCell<Option<Result<ModuleId, String>>>>,
}

#[compose]
fn stage_shell(target: String) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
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
    last_mirx: Vec<u8>,
    active_module_id: Option<ModuleId>,
    active_target: String,
    active_preview: Option<usize>,
    showing_fault: bool,
    reloads: u32,
    time_scale: f64,
    paused: bool,
    clock_ns: u64,
    last_frame_us: u32,
    base_theme: Option<mirui::ui::Theme>,
    token_overrides: Vec<(String, Color)>,
    default_dark: bool,
    virtual_assets: BTreeMap<String, Vec<u8>>,
}

impl<B: Surface, F: RendererFactory<B>> PlaygroundHost<B, F> {
    pub fn new(surface: B, factory: F, dark: bool) -> Result<Self, String> {
        #[cfg(target_arch = "wasm32")]
        let sink = mirui::audio::WebAudioSink::new();
        #[cfg(not(target_arch = "wasm32"))]
        let sink = SilentAudioSink::default();
        Self::with_audio(surface, factory, dark, sink)
    }

    fn with_audio(
        surface: B,
        factory: F,
        dark: bool,
        sink: impl mirui::audio::AudioSink + 'static,
    ) -> Result<Self, String> {
        let limits = &mirx::reader::PayloadLimits::HOST;
        let base_font = Font::from_mirx_with("Geist Studio", 12, UI_FONT_MIRX, limits)
            .map_err(|err| format!("decode studio font: {err}"))?;
        let fallback_font = Font::from_mirx_with("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits)
            .map_err(|err| format!("decode fallback font: {err}"))?;
        let fonts = FontManager::new(MaxSize::Unbound, base_font.clone());
        fonts.add_static(FontToken::Heading, base_font.clone());
        fonts.add_static(FontToken::Mono, base_font);
        fonts.add_static(FontToken::FALLBACK, fallback_font);
        let mut app = App::builder(surface)
            .with_factory(factory)
            .with_config(AppConfig::default().with_offscreen_pool_budget(4 * 1024 * 1024))
            .with_fonts(fonts)
            .try_build()
            .map_err(|e| format!("playground settings {e:?}"))?;
        app.register_theme(palette::studio(true));
        app.register_theme(palette::studio(false));
        app.with_theme(palette::studio(dark));
        app.with_default_systems();
        app.add_resource(MonoClock::manual(0));
        app.add_plugin(SpriteStackPlugin);

        app.add_plugin(AudioPlugin::new(sink, &TONE_BANK));

        let initial_out = playground_compiler()
            .with_native_uses(true)
            .compile_str(presets::TELEMETRY_HUD)
            .map_err(|err| err.to_string())?;
        let disasm = verify_module(&initial_out.mrvm_bytes, &VerifyLimits::default())
            .map(|v| v.disassemble())
            .unwrap_or_default();
        let mrvm_len = initial_out.mrvm_bytes.len();
        let initial_mirx_vec = package_bundle(initial_out.mrvm_bytes, BundleTheme::Telemetry)?;
        let initial_mirx_len = initial_mirx_vec.len();
        let initial_mirx: Rc<[u8]> = Rc::from(initial_mirx_vec.as_slice());
        let pending = PendingCompile {
            mirx: Rc::new(RefCell::new(Some(initial_mirx))),
            sync: Rc::new(RefCell::new(None)),
        };
        let loader_buf = Rc::clone(&pending.mirx);

        let observed_sync = Rc::clone(&pending.sync);
        app.add_plugin(
            ModuleResourcesPlugin::new()
                .with_native_api::<SpriteStackApi>()
                .with_byte_loader(move |token| {
                    if token != "playground" {
                        return None;
                    }
                    let bytes = Rc::clone(loader_buf.borrow().as_ref()?);
                    Some(Ok::<Rc<[u8]>, String>(bytes))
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

        let initial_preview =
            initial_out.summary.previews.first().ok_or_else(|| {
                "initial preset must declare at least one `#[preview]`".to_owned()
            })?;
        let initial_target = format!("playground::{}", initial_preview.fn_name);
        let initial_preview_idx = Some(0);
        let root = app.spawn_root().id();
        app.compose(root, stage_shell(initial_target.clone()));
        app.step();
        pending.mirx.borrow_mut().take();

        let initial_outcome = pending.sync.borrow_mut().take();
        let active_module_id = initial_outcome
            .as_ref()
            .and_then(|res| res.as_ref().ok().copied());
        let mut host = Self {
            app,
            root,
            pending,
            last_report: CompileReport {
                ok: true,
                error: None,
                diagnostics: Vec::new(),
                native_uses: initial_out.native_uses.into(),
                mirx_bytes: initial_mirx_len,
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
                previews: initial_out.summary.previews,
                active_preview: initial_preview_idx,
                active_target: initial_target.clone(),
                bind_rs: initial_out.bind_rs,
                assets_rs: None,
                disasm,
                mirx_assets: bundle_assets_for_theme(BundleTheme::Telemetry),
                is_reload: false,
                elapsed_ms: 0.0,
            },
            last_mirx: initial_mirx_vec,
            active_module_id,
            active_target: initial_target,
            active_preview: initial_preview_idx,
            showing_fault: false,
            reloads: 0,
            time_scale: 1.0,
            paused: false,
            clock_ns: 0,
            last_frame_us: 0,
            base_theme: None,
            token_overrides: Vec::new(),
            default_dark: dark,
            virtual_assets: BTreeMap::new(),
        };
        if let Some(Ok(id)) = initial_outcome {
            host.last_report.schedule = host.sync_loaded_schedule(id)?;
        }

        Ok(host)
    }

    pub fn failed_report_public(&self, error: String, elapsed_ms: f64) -> CompileReport {
        self.failed_report(error, Vec::new(), elapsed_ms)
    }

    pub fn put_virtual_asset(&mut self, path: &str, bytes: Vec<u8>) -> Result<(), String> {
        const MAX_VIRTUAL_ASSET_BYTES: usize = 512 * 1024;
        if bytes.len() > MAX_VIRTUAL_ASSET_BYTES {
            return Err(format!(
                "asset `{path}` exceeds the {} KB bundled asset limit",
                MAX_VIRTUAL_ASSET_BYTES / 1024
            ));
        }
        let norm = normalize_asset_path(path);
        if norm.is_empty() {
            return Err("asset path must not be empty".into());
        }
        self.virtual_assets.insert(norm, bytes);
        Ok(())
    }

    pub fn remove_virtual_asset(&mut self, path: &str) -> bool {
        let norm = normalize_asset_path(path);
        self.virtual_assets.remove(&norm).is_some()
    }

    pub fn clear_virtual_assets(&mut self) {
        self.virtual_assets.clear();
    }

    pub fn inspect_project_asset_json(&self, path: &str) -> String {
        match resolve_asset_bytes(path, &self.virtual_assets) {
            Some(bytes) => project::inspect_mirx_bytes(bytes).to_json(),
            None => project::MirxInspectInfo {
                valid: false,
                error: Some(format!("asset `{path}` not found in project")),
                bytes: 0,
                detected_kind: None,
                summary: format!("missing asset `{path}`"),
                chunks: Vec::new(),
            }
            .to_json(),
        }
    }

    pub fn render_project_asset_preview(&self, path: &str) -> Result<(u16, u16, Vec<u8>), String> {
        let bytes = resolve_asset_bytes(path, &self.virtual_assets)
            .ok_or_else(|| format!("asset `{path}` not found in project"))?;
        render_mirx_asset_preview_rgba(bytes)
    }

    pub fn initial_report(&self) -> &CompileReport {
        &self.last_report
    }

    fn failed_report(
        &self,
        error: String,
        diagnostics: Vec<StructuredDiagnostic>,
        elapsed_ms: f64,
    ) -> CompileReport {
        CompileReport {
            ok: false,
            error: Some(error),
            diagnostics,
            native_uses: Rc::default(),
            mirx_bytes: self.last_report.mirx_bytes,
            mrvm_bytes: self.last_report.mrvm_bytes,
            fn_count: self.last_report.fn_count,
            blueprint_count: self.last_report.blueprint_count,
            capabilities: self.last_report.capabilities.clone(),
            schedule: self.last_report.schedule,
            models: self.last_report.models.clone(),
            composes: self.last_report.composes.clone(),
            previews: self.last_report.previews.clone(),
            active_preview: self.last_report.active_preview,
            active_target: self.last_report.active_target.clone(),
            bind_rs: self.last_report.bind_rs.clone(),
            assets_rs: self.last_report.assets_rs.clone(),
            disasm: self.last_report.disasm.clone(),
            mirx_assets: self.last_report.mirx_assets.clone(),
            is_reload: false,
            elapsed_ms,
        }
    }

    pub fn compile_and_reload(
        &mut self,
        source: &str,
        theme: BundleTheme,
        elapsed_ms: f64,
    ) -> CompileReport {
        let mut files = BTreeMap::new();
        files.insert(String::from("lib.rs"), String::from(source));
        self.compile_and_reload_project(&files, theme, elapsed_ms)
    }

    pub fn compile_and_reload_project(
        &mut self,
        files: &BTreeMap<String, String>,
        theme: BundleTheme,
        elapsed_ms: f64,
    ) -> CompileReport {
        self.run_project(files, theme, elapsed_ms, false)
    }

    pub fn restart_project(
        &mut self,
        files: &BTreeMap<String, String>,
        theme: BundleTheme,
        elapsed_ms: f64,
    ) -> CompileReport {
        self.run_project(files, theme, elapsed_ms, true)
    }

    fn run_project(
        &mut self,
        files: &BTreeMap<String, String>,
        theme: BundleTheme,
        elapsed_ms: f64,
        restart: bool,
    ) -> CompileReport {
        let CompiledProject {
            output: compiled,
            assets_rs,
            ext_assets,
        } = match compile_project_files(files, true) {
            Ok(out) => out,
            Err((msg, diags)) => return self.failed_report(msg, diags, elapsed_ms),
        };

        let (next_target, next_preview_idx) = if !compiled.summary.previews.is_empty() {
            let idx = self
                .active_preview
                .unwrap_or(0)
                .min(compiled.summary.previews.len() - 1);
            (
                format!("playground::{}", compiled.summary.previews[idx].fn_name),
                Some(idx),
            )
        } else {
            let msg = String::from(
                "missing `#[preview(...)]` entry point — Playground requires at least one `#[preview]` function",
            );
            let diag = StructuredDiagnostic {
                file: "lib.rs".into(),
                line: 1,
                col: 1,
                severity: "error",
                code: "PREVIEW".into(),
                message: msg.clone(),
                notes: Vec::new(),
                help: Some(
                    "add `#[preview(name = \"Default\", size = (320, 240))]` on a function returning `Entity`"
                        .into(),
                ),
            };
            return self.failed_report(msg, vec![diag], elapsed_ms);
        };

        let disasm = verify_module(&compiled.mrvm_bytes, &VerifyLimits::default())
            .map(|v| v.disassemble())
            .unwrap_or_default();
        let mrvm_len = compiled.mrvm_bytes.len();
        let (mirx_vec, mirx_assets) = match package_bundle_with_ext(
            compiled.mrvm_bytes,
            theme,
            &ext_assets,
            &self.virtual_assets,
        ) {
            Ok(out) => out,
            Err(err) => return self.failed_report(err, Vec::new(), elapsed_ms),
        };
        let mirx_bytes: Rc<[u8]> = Rc::from(mirx_vec.as_slice());

        let prev_target = self.active_target.clone();
        let target_changed = restart || self.showing_fault || next_target != prev_target;
        if target_changed {
            // Detach the previous mount target before reloading so VmRuntime::reload
            // migrates live ModelSlots without trying to remount an entry name that
            // does not exist in the new module.
            let placeholder = self.app.spawn_root().id();
            mirui::ui::despawn_subtree(&mut self.app.world, self.root);
            self.root = placeholder;
        }

        let mirx_len = mirx_bytes.len();
        self.pending.sync.borrow_mut().take();
        *self.pending.mirx.borrow_mut() = Some(mirx_bytes);
        if let Err(err) = self.app.reload_module_token("playground") {
            self.pending.mirx.borrow_mut().take();
            if target_changed {
                self.remount_stage(&prev_target);
                self.app.step();
            }
            return self.failed_report(
                format!("schedule reload failed: {err:?}"),
                Vec::new(),
                elapsed_ms,
            );
        }
        // Only retire a live instance after the replacement has compiled,
        // packaged and reached the loader. A syntax error keeps the stage alive.
        self.stop_audio();
        if restart {
            if let Some(id) = self.active_module_id.take() {
                self.app.unload_module(id);
            }
            self.reset_studio_themes(self.default_dark);
        }
        self.app.update_tick();
        self.pending.mirx.borrow_mut().take();
        let outcome = self
            .pending
            .sync
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Err("Preview reload did not complete".to_owned()));
        let is_reload = !restart && outcome.is_ok();
        let (schedule, error) = match outcome {
            Ok(id) => {
                self.active_module_id = Some(id);
                match self.sync_loaded_schedule(id) {
                    Ok(schedule) => (schedule, None),
                    Err(err) => (self.last_report.schedule, Some(err)),
                }
            }
            Err(err) => (self.last_report.schedule, Some(err)),
        };
        if error.is_none() {
            self.active_target = next_target.clone();
            self.active_preview = next_preview_idx;
            if restart
                && let Some(preview) =
                    next_preview_idx.and_then(|i| compiled.summary.previews.get(i))
            {
                self.apply_preview_theme(preview.theme.as_deref());
                if let Some(tag) = preview.locale.as_deref() {
                    let locale = Locale::from_tag(tag).unwrap_or(Locale::EnUs);
                    self.app.set_locale(locale);
                }
            }
            if target_changed {
                self.remount_stage(&next_target);
                self.showing_fault = false;
                self.app.request_redraw();
                self.app.step();
            } else {
                let _ = self.app.render();
            }
            self.last_mirx = mirx_vec;
        } else if target_changed {
            self.remount_stage(&prev_target);
            self.app.step();
        }
        self.reloads = self.reloads.saturating_add(1);

        let report = CompileReport {
            ok: error.is_none(),
            native_uses: if error.is_none() {
                compiled.native_uses.into()
            } else {
                Rc::default()
            },
            error,
            diagnostics: Vec::new(),
            mirx_bytes: mirx_len,
            mrvm_bytes: mrvm_len,
            fn_count: compiled.summary.function_count,
            blueprint_count: compiled.summary.blueprint_count,
            capabilities: format_capabilities(compiled.summary.capabilities),
            schedule,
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
            previews: compiled.summary.previews,
            active_preview: next_preview_idx,
            active_target: next_target,
            bind_rs: compiled.bind_rs,
            assets_rs,
            disasm,
            mirx_assets,
            is_reload,
            elapsed_ms,
        };
        self.last_report = report.clone();
        report
    }

    /// Switch the live stage to a different `#[preview(...)]` variant without losing model state.
    pub fn select_preview(&mut self, index: usize) -> bool {
        let Some(preview) = self.last_report.previews.get(index).cloned() else {
            return false;
        };
        self.active_preview = Some(index);
        self.last_report.active_preview = Some(index);
        self.apply_preview_theme(preview.theme.as_deref());
        if let Some(tag) = preview.locale.as_deref() {
            let locale = Locale::from_tag(tag).unwrap_or(Locale::EnUs);
            self.app.set_locale(locale);
        }
        let target = format!("playground::{}", preview.fn_name);
        if target != self.active_target || self.showing_fault {
            self.active_target = target.clone();
            self.last_report.active_target = target.clone();
            self.showing_fault = false;
            self.stop_audio();
            self.remount_stage(&target);
        }
        self.app.request_redraw();
        self.app.step();
        true
    }

    pub fn last_mirx_bytes(&self) -> &[u8] {
        &self.last_mirx
    }

    pub fn set_time_scale(&mut self, scale: f64) {
        self.time_scale = scale.clamp(0.0, 4.0);
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn step_frame_ms(&mut self, ms: u32) -> bool {
        self.clock_ns = self
            .clock_ns
            .saturating_add(u64::from(ms).saturating_mul(1_000_000));
        if let Some(clock) = self.app.world.resource_mut::<MonoClock>() {
            clock.set_ns(self.clock_ns);
        }
        self.app.step()
    }

    pub fn set_last_frame_us(&mut self, frame_us: u32) {
        self.last_frame_us = frame_us;
    }

    pub fn tick_with_dt(&mut self, dt_ms: f64, frame_us: u32) -> bool {
        self.last_frame_us = frame_us;
        if !self.paused {
            let scaled_ns = (dt_ms.clamp(0.0, 100.0) * self.time_scale * 1_000_000.0) as u64;
            self.clock_ns = self.clock_ns.saturating_add(scaled_ns);
            if let Some(clock) = self.app.world.resource_mut::<MonoClock>() {
                clock.set_ns(self.clock_ns);
            }
        }
        self.app.step()
    }

    pub fn frame_stats_json(&self) -> String {
        let entity_count = self.app.world.query::<mirui::ui::Widget>().iter().count();
        format!(
            "{{\"mirx_bytes\":{},\"mrvm_bytes\":{},\"last_frame_us\":{},\"fn_count\":{},\"blueprint_count\":{},\"entity_count\":{},\"paused\":{},\"time_scale\":{:.2}}}",
            self.last_report.mirx_bytes,
            self.last_report.mrvm_bytes,
            self.last_frame_us,
            self.last_report.fn_count,
            self.last_report.blueprint_count,
            entity_count,
            self.paused,
            self.time_scale,
        )
    }

    /// Snapshot the live widget tree layout rectangles, matched Views, and full
    /// 1-to-1 ECS + VM components for 2D/3D X-Ray and Entity Inspector panels.
    pub fn layout_tree_json(&self) -> String {
        use core::any::TypeId;
        use mirui::ecs::{ComponentKey, EntityComponentInfo};
        use mirui::ui::{
            Children, ComputedRect, NamedId, Style, ViewRegistry, Widget,
            widgets::{Canvas, Text},
        };

        let mut out = String::from("[");
        let mut stack: Vec<(Entity, u32, u16)> = vec![(self.root, 0, 0)];
        let i18n = self.app.world.resource::<I18n>();
        let theme = self.app.theme();
        let view_registry = self.app.world.resource::<ViewRegistry>();
        let vm_runtime = self.app.world.resource::<VmRuntime>();
        let active_module_id = self.active_module_id;
        let module_ns = active_module_id
            .and_then(|id| vm_runtime.and_then(|rt| rt.module_namespace(id)))
            .unwrap_or("module");

        let style_key = ComponentKey::of::<Style>();
        let children_key = ComponentKey::of::<Children>();
        let mut first = true;

        while let Some((entity, parent_id, depth)) = stack.pop() {
            if let Some(children) = self.app.world.get::<Children>(entity) {
                for &child in children.0.iter().rev() {
                    stack.push((child, entity.id, depth + 1));
                }
            }
            if entity == self.root {
                continue;
            }
            let Some(rect) = self.app.world.get::<ComputedRect>(entity).map(|r| r.0) else {
                continue;
            };
            let id = self
                .app
                .world
                .get::<NamedId>(entity)
                .map(|n| n.as_str())
                .unwrap_or("");
            let text = self
                .app
                .world
                .get::<Text>(entity)
                .map(|t| t.resolve(i18n).into_owned());
            let style = self.app.world.get::<Style>(entity);
            let (pad_t, pad_r, pad_b, pad_l, gap, radius, bg_hex, dir) = match style {
                Some(s) => {
                    let bg = s.bg_color.as_ref().map(|c| {
                        let px = c.resolve(theme);
                        format!("#{:02x}{:02x}{:02x}", px.r, px.g, px.b)
                    });
                    (
                        s.layout
                            .padding
                            .top
                            .resolve_or(rect.h, Fixed::ZERO)
                            .to_int(),
                        s.layout
                            .padding
                            .right
                            .resolve_or(rect.w, Fixed::ZERO)
                            .to_int(),
                        s.layout
                            .padding
                            .bottom
                            .resolve_or(rect.h, Fixed::ZERO)
                            .to_int(),
                        s.layout
                            .padding
                            .left
                            .resolve_or(rect.w, Fixed::ZERO)
                            .to_int(),
                        s.layout.row_gap.resolve_or(rect.h, Fixed::ZERO).to_int(),
                        s.border_radius.to_int(),
                        bg,
                        format!("{:?}", s.layout.direction),
                    )
                }
                None => (0, 0, 0, 0, 0, 0, None, String::from("Column")),
            };

            // 1. Query every registered View matching this entity (zero hardcoded widget list).
            let matched_views: Vec<(&'static str, Option<u8>, Option<ComponentKey>)> =
                view_registry
                    .map(|reg| {
                        reg.views_for_entity(&self.app.world, entity)
                            .map(|v| (v.name(), v.paint_priority(), v.component_key()))
                            .collect()
                    })
                    .unwrap_or_default();

            // 2. Query every static & dynamic ECS component attached to this entity (1-to-1 by ComponentKey).
            let entity_components: Vec<EntityComponentInfo> =
                self.app.world.inspect_entity_components(entity);

            // 3. Query VM module-local #[component] snapshots (1-to-1 by DynComponentId).
            let vm_components = match (vm_runtime, active_module_id) {
                (Some(rt), Some(mid)) => rt.inspect_entity_components(&self.app.world, mid, entity),
                _ => Vec::new(),
            };

            // Derive primary `kind` purely from ViewRegistry (dynamic/custom views first,
            // then semantic registered views excluding base `Style`/`Children`, falling back
            // to `Style.layout.direction` such as Column/Row/Stack).
            let kind_owned: String;
            let kind: &str = if let Some((name, _, _)) = matched_views
                .iter()
                .find(|(_, _, key)| matches!(key, Some(ComponentKey::Dynamic(_))))
            {
                name
            } else if let Some((name, _, _)) = matched_views
                .iter()
                .find(|(_, _, key)| *key != Some(style_key) && *key != Some(children_key))
            {
                name
            } else if let Some(vmc) = vm_components.first() {
                kind_owned = vmc.name.clone();
                kind_owned.as_str()
            } else {
                dir.as_str()
            };

            if !first {
                out.push(',');
            }
            first = false;
            let _ = write!(
                out,
                "{{\"entity\":{},\"parent\":{},\"depth\":{},\"id\":",
                entity.id, parent_id, depth
            );
            push_json_str(&mut out, id);
            out.push_str(",\"kind\":");
            push_json_str(&mut out, kind);
            let _ = write!(
                out,
                ",\"x\":{:.1},\"y\":{:.1},\"w\":{:.1},\"h\":{:.1},\"pad\":[{},{},{},{}],\"gap\":{},\"radius\":{},\"bg\":",
                rect.x.to_f32(),
                rect.y.to_f32(),
                rect.w.to_f32(),
                rect.h.to_f32(),
                pad_t,
                pad_r,
                pad_b,
                pad_l,
                gap,
                radius,
            );
            match bg_hex.as_deref() {
                Some(hex) => push_json_str(&mut out, hex),
                None => out.push_str("null"),
            }
            out.push_str(",\"text\":");
            match text.as_deref() {
                Some(t) => push_json_str(&mut out, t),
                None => out.push_str("null"),
            }

            // Export matched Views (1-to-1 linked to component key).
            out.push_str(",\"views\":[");
            for (vi, &(vname, priority, vkey)) in matched_views.iter().enumerate() {
                if vi > 0 {
                    out.push(',');
                }
                out.push_str("{\"name\":");
                push_json_str(&mut out, vname);
                out.push_str(",\"priority\":");
                match priority {
                    Some(p) => {
                        let _ = write!(out, "{p}");
                    }
                    None => out.push_str("null"),
                }
                out.push_str(",\"key\":");
                match vkey.and_then(|k| {
                    entity_components
                        .iter()
                        .find(|c| c.key == k)
                        .map(|c| format_component_key(c.key, c.type_path))
                }) {
                    Some(kstr) => push_json_str(&mut out, &kstr),
                    None => out.push_str("null"),
                }
                out.push('}');
            }
            out.push(']');

            // Export every attached Component (1-to-1 by ComponentKey, native + VM dynamic).
            out.push_str(",\"components\":[");
            for (ci, info) in entity_components.iter().enumerate() {
                if ci > 0 {
                    out.push(',');
                }
                let key_str = format_component_key(info.key, info.type_path);
                let bound_view = matched_views
                    .iter()
                    .find(|(_, _, vk)| *vk == Some(info.key))
                    .map(|(vname, _, _)| *vname);

                let vm_match = match info.key {
                    ComponentKey::Dynamic(dyn_id) => {
                        vm_components.iter().find(|vc| vc.key == dyn_id)
                    }
                    ComponentKey::Type(_) => None,
                };

                let is_internal = match info.key {
                    ComponentKey::Dynamic(_) => false,
                    ComponentKey::Type(tid) => {
                        let is_core_infra = tid == TypeId::of::<Widget>()
                            || tid == TypeId::of::<mirui::ui::Parent>()
                            || tid == TypeId::of::<Children>()
                            || tid == TypeId::of::<ComputedRect>()
                            || tid == TypeId::of::<NamedId>();
                        if is_core_infra {
                            true
                        } else if bound_view.is_some() {
                            false
                        } else {
                            is_internal_component_path(info.type_path)
                        }
                    }
                };

                let (display_name, display_path, origin): (String, String, &'static str) =
                    if let Some(vmc) = vm_match {
                        (
                            vmc.name.clone(),
                            format!("vm::{module_ns}::{}", vmc.name),
                            "vm",
                        )
                    } else {
                        (
                            info.short_name.to_owned(),
                            info.type_path.to_owned(),
                            "native",
                        )
                    };

                // Optional human-friendly value summary (purely additive; discovery never depends on it).
                let summary: Option<String> = match info.key {
                    ComponentKey::Type(tid) if tid == TypeId::of::<Style>() => {
                        let mut parts = vec![dir.clone()];
                        if pad_t != 0 || pad_r != 0 || pad_b != 0 || pad_l != 0 {
                            if pad_t == pad_r && pad_r == pad_b && pad_b == pad_l {
                                parts.push(format!("pad {pad_t}"));
                            } else {
                                parts.push(format!("pad {pad_t}/{pad_r}/{pad_b}/{pad_l}"));
                            }
                        }
                        if gap != 0 {
                            parts.push(format!("gap {gap}"));
                        }
                        if radius != 0 {
                            parts.push(format!("r{radius}"));
                        }
                        if let Some(ref hex) = bg_hex {
                            parts.push(hex.clone());
                        }
                        Some(parts.join(" · "))
                    }
                    ComponentKey::Type(tid) if tid == TypeId::of::<Text>() => {
                        text.as_deref().map(|t| format!("\"{t}\""))
                    }
                    ComponentKey::Type(tid) if tid == TypeId::of::<Canvas>() => self
                        .app
                        .world
                        .get::<Canvas>(entity)
                        .map(|c| format!("{} ops", c.ops.len())),
                    ComponentKey::Type(tid) if tid == TypeId::of::<ComputedRect>() => {
                        Some(format!(
                            "{:.0}×{:.0} @ ({:.0}, {:.0})",
                            rect.w.to_f32(),
                            rect.h.to_f32(),
                            rect.x.to_f32(),
                            rect.y.to_f32()
                        ))
                    }
                    ComponentKey::Type(tid) if tid == TypeId::of::<NamedId>() => {
                        if id.is_empty() {
                            None
                        } else {
                            Some(format!("#{id}"))
                        }
                    }
                    ComponentKey::Type(tid) if tid == TypeId::of::<Children>() => self
                        .app
                        .world
                        .get::<Children>(entity)
                        .map(|c| format!("{} children", c.0.len())),
                    ComponentKey::Dynamic(_) => vm_match.map(|vmc| {
                        if vmc.fields.is_empty() {
                            String::from("tag component")
                        } else {
                            format!("{} fields", vmc.fields.len())
                        }
                    }),
                    _ => None,
                };

                out.push_str("{\"key\":");
                push_json_str(&mut out, &key_str);
                out.push_str(",\"name\":");
                push_json_str(&mut out, &display_name);
                out.push_str(",\"type_path\":");
                push_json_str(&mut out, &display_path);
                out.push_str(",\"origin\":");
                push_json_str(&mut out, origin);
                let _ = write!(out, ",\"internal\":{is_internal},\"view\":");
                match bound_view {
                    Some(v) => push_json_str(&mut out, v),
                    None => out.push_str("null"),
                }
                out.push_str(",\"summary\":");
                match summary.as_deref() {
                    Some(s) => push_json_str(&mut out, s),
                    None => out.push_str("null"),
                }
                if let Some(vmc) = vm_match {
                    out.push_str(",\"fields\":[");
                    for (fi, field) in vmc.fields.iter().enumerate() {
                        if fi > 0 {
                            out.push(',');
                        }
                        let (fkind, fval) = vm_runtime
                            .zip(active_module_id)
                            .and_then(|(rt, mid)| rt.decode_val(mid, field.value))
                            .map(|(ty_name, val, ed)| {
                                let (_, disp, _) = model_json::summarize_value(&val, ed);
                                (ty_name, disp)
                            })
                            .unwrap_or_else(|| {
                                (String::from("val"), format!("0x{:x}", field.value.data))
                            });
                        out.push_str("{\"name\":");
                        push_json_str(&mut out, &field.name);
                        out.push_str(",\"kind\":");
                        push_json_str(&mut out, &fkind);
                        out.push_str(",\"value\":");
                        push_json_str(&mut out, &fval);
                        out.push('}');
                    }
                    out.push(']');
                }
                out.push('}');
            }
            out.push(']');
            out.push('}');
        }
        out.push(']');
        out
    }

    /// Snapshot the full recursive `mirvm::inspect` model tree for the Studio State drawer.
    pub fn model_tree_json(&self) -> String {
        let Some(module_id) = self.active_module_id else {
            return String::from("{\"color_tokens\":[],\"nodes\":[]}");
        };
        let roots = self.app.inspect_models(module_id);
        model_json::encode_model_tree_json(&roots)
    }

    /// Apply a path-addressed model edit or collection mutation and step the reactive UI.
    pub fn edit_model(
        &mut self,
        slot: u32,
        generation: i64,
        path_spec: &str,
        op_kind: &str,
        raw_value: &str,
    ) -> bool {
        let Some(module_id) = self.active_module_id else {
            return false;
        };
        let changed = model_json::parse_and_apply_edit(
            &mut self.app,
            module_id,
            slot,
            generation,
            path_spec,
            op_kind,
            raw_value,
        );
        if changed {
            self.app.step();
            let _ = self.app.render_dirty();
        }
        changed
    }

    /// Snapshot every live root VM model slot and its logical field values.
    pub fn model_state_json(&self) -> String {
        let Some(module_id) = self.active_module_id else {
            return String::from("[]");
        };
        let roots = self.app.inspect_models(module_id);
        let mut out = String::from("[");
        for (mi, model) in roots.iter().enumerate() {
            if mi > 0 {
                out.push(',');
            }
            let _ = write!(out, "{{\"slot\":{},\"name\":", model.slot.0);
            push_json_str(&mut out, &model.name);
            out.push_str(",\"fields\":[");
            for (fi, f) in model.fields.iter().enumerate() {
                if fi > 0 {
                    out.push(',');
                }
                let (kind, val_str, editable) = model_json::summarize_value(&f.value, f.editable);
                let _ = write!(out, "{{\"index\":{},\"name\":", f.slot_offset);
                push_json_str(&mut out, &f.name);
                let _ = write!(
                    out,
                    ",\"observed\":{},\"editable\":{},\"kind\":",
                    f.observed, editable
                );
                push_json_str(&mut out, kind);
                out.push_str(",\"value\":");
                push_json_str(&mut out, &val_str);
                out.push('}');
            }
            out.push_str("]}");
        }
        out.push(']');
        out
    }

    /// Edit a top-level field (addressed by physical `slot_offset`) on a live VM model slot.
    pub fn set_model_field(&mut self, slot: u32, field_idx: u16, raw_value: &str) -> bool {
        let Some(module_id) = self.active_module_id else {
            return false;
        };
        let roots = self.app.inspect_models(module_id);
        let Some(node) = model_json::find_node_by_slot(&roots, ModelSlotId(slot)) else {
            return false;
        };
        let Some(field) = node.fields.iter().find(|f| f.slot_offset == field_idx) else {
            return false;
        };
        let Some((op_kind, arg)) = model_json::op_kind_for_value(&field.value, raw_value) else {
            return false;
        };
        let path_spec = format!("f:{}", field.index);
        self.edit_model(slot, i64::from(node.generation), &path_spec, op_kind, &arg)
    }

    fn sync_loaded_schedule(&mut self, id: ModuleId) -> Result<ScheduleCounts, String> {
        let Some(module) = self
            .app
            .world
            .resource::<ResourceManager<Module>>()
            .map(|rm| rm.resolve("playground"))
        else {
            return Ok(ScheduleCounts::default());
        };
        let Some(view) = module.view() else {
            return Ok(ScheduleCounts::default());
        };
        let schedule = ScheduleCounts::from_view(view);
        let installs: Vec<String> = scheduled_exports(view)
            .filter(|&(kind, _, can_autobind)| kind == ExportKind::Install && can_autobind)
            .map(|(_, name, _)| name.to_owned())
            .collect();
        drop(module);
        for name in installs {
            self.app
                .install_module((id, name.clone()))
                .map_err(|err| format!("install {name}: {err}"))?;
        }
        VmRuntime::install_scheduler_exports(&mut self.app, id)
            .map_err(|err| format!("register scheduler exports: {err}"))?;
        Ok(schedule)
    }

    pub fn show_fault_demo(&mut self, missing_target: &str) {
        self.stop_audio();
        self.remount_stage(missing_target);
        self.showing_fault = true;
        self.app.step();
    }

    /// Prepare for switching to a different project/preset: records the
    /// studio's default dark/light polarity and resets the active preview
    /// index without stepping the outgoing module.
    pub fn prepare_project_switch(&mut self, dark: bool) {
        self.default_dark = dark;
        self.active_preview = None;
    }

    fn reset_studio_themes(&mut self, dark: bool) {
        self.base_theme = None;
        self.token_overrides.clear();
        let mut catalog = ThemeCatalog::new();
        catalog.insert(palette::studio(true));
        catalog.insert(palette::studio(false));
        self.app.world.insert_resource(catalog);
        self.app.with_theme(palette::studio(dark));
    }

    fn apply_preview_theme(&mut self, theme: Option<&str>) {
        let Some(theme) = theme else {
            return;
        };
        self.base_theme = None;
        self.token_overrides.clear();
        if theme == "dark" {
            self.app.with_theme(palette::studio(true));
        } else if theme == "light" {
            self.app.with_theme(palette::studio(false));
        } else {
            let _ = self.app.set_theme(theme.to_owned());
        }
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.default_dark = dark;
        self.base_theme = None;
        self.token_overrides.clear();
        self.app.with_theme(palette::studio(dark));
        self.app.step();
        let _ = self.app.render_dirty();
    }

    /// Snapshot the live active `Theme`'s resolved `ColorToken` palette (including custom themes & live overrides).
    pub fn active_theme_palette_json(&self) -> String {
        let theme = self.app.theme();
        let theme_id = theme.id().as_str();
        let surface = theme.resolve(ColorToken::Surface);
        let luma =
            (u32::from(surface.r) * 299 + u32::from(surface.g) * 587 + u32::from(surface.b) * 114)
                / 1000;
        let is_dark = luma < 128;

        let builtins: &[(&str, ColorToken)] = &[
            ("Primary", ColorToken::Primary),
            ("OnPrimary", ColorToken::OnPrimary),
            ("Secondary", ColorToken::Secondary),
            ("OnSecondary", ColorToken::OnSecondary),
            ("Tertiary", ColorToken::Tertiary),
            ("OnTertiary", ColorToken::OnTertiary),
            ("Surface", ColorToken::Surface),
            ("OnSurface", ColorToken::OnSurface),
            ("SurfaceVariant", ColorToken::SurfaceVariant),
            ("OnSurfaceVariant", ColorToken::OnSurfaceVariant),
            ("Success", ColorToken::Success),
            ("Error", ColorToken::Error),
            ("Outline", ColorToken::Outline),
            ("Shadow", ColorToken::Shadow),
        ];

        let mut theme_ids: Vec<String> = Vec::new();
        for t in self.app.themes().iter() {
            let id = t.id().as_str();
            if !theme_ids.iter().any(|existing| existing == id) {
                theme_ids.push(id.to_owned());
            }
        }
        if !theme_ids.iter().any(|existing| existing == theme_id) {
            theme_ids.push(theme_id.to_owned());
        }

        let mut out = String::with_capacity(1400);
        out.push_str("{\"theme_id\":");
        push_json_str(&mut out, theme_id);
        let _ = write!(out, ",\"is_dark\":{is_dark},\"available_themes\":[");
        for (i, id) in theme_ids.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_json_str(&mut out, id);
        }
        out.push_str("],\"tokens\":[");
        let mut first = true;
        for &(name, tok) in builtins {
            let c = theme.resolve(tok);
            let overridden = self.token_overrides.iter().any(|(n, _)| n == name);
            if !first {
                out.push(',');
            }
            first = false;
            let hex = if c.a < 255 {
                format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
            } else {
                format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
            };
            out.push_str("{\"name\":");
            push_json_str(&mut out, name);
            out.push_str(",\"hex\":");
            push_json_str(&mut out, &hex);
            let _ = write!(
                out,
                ",\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"overridden\":{},\"custom\":false}}",
                c.r, c.g, c.b, c.a, overridden
            );
        }
        // Include any custom ColorToken overrides injected at runtime
        for (name, c) in &self.token_overrides {
            if builtins.iter().any(|&(b, _)| b == name.as_str()) {
                continue;
            }
            if !first {
                out.push(',');
            }
            first = false;
            let hex = if c.a < 255 {
                format!("#{:02x}{:02x}{:02x}{:02x}", c.r, c.g, c.b, c.a)
            } else {
                format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
            };
            out.push_str("{\"name\":");
            push_json_str(&mut out, name);
            out.push_str(",\"hex\":");
            push_json_str(&mut out, &hex);
            let _ = write!(
                out,
                ",\"r\":{},\"g\":{},\"b\":{},\"a\":{},\"overridden\":true,\"custom\":true}}",
                c.r, c.g, c.b, c.a
            );
        }
        out.push_str("]}");
        out
    }

    /// Inject or override a `ColorToken` (builtin or custom) directly in the active live `Theme`.
    pub fn set_theme_token(&mut self, token_name: &str, r: u8, g: u8, b: u8, a: u8) -> bool {
        let name = token_name.trim();
        if name.is_empty() {
            return false;
        }
        let color = Color::rgba(r, g, b, a);
        let current = self.app.theme().clone();
        if self
            .base_theme
            .as_ref()
            .is_none_or(|base| base.id().as_str() != current.id().as_str())
        {
            self.base_theme = Some(current.clone());
            self.token_overrides.clear();
        }
        let mut next = current;
        match parse_builtin_color_token(name) {
            Some(tok) => {
                next.set(tok, color);
            }
            None => {
                next.set_custom(name, color);
            }
        }
        if let Some(entry) = self.token_overrides.iter_mut().find(|(n, _)| n == name) {
            entry.1 = color;
        } else {
            self.token_overrides.push((String::from(name), color));
        }
        self.app.with_theme(next);
        self.app.step();
        let _ = self.app.render_dirty();
        true
    }

    /// Switch the active preview `Theme` by registered `ThemeId` (`"dark"`, `"light"`, `"forest"`, ...).
    pub fn select_theme_id(&mut self, theme_id: &str) -> bool {
        let id = theme_id.trim();
        if id.is_empty() {
            return false;
        }
        if id == "dark" {
            self.set_dark(true);
            return true;
        }
        if id == "light" {
            self.set_dark(false);
            return true;
        }
        self.base_theme = None;
        self.token_overrides.clear();
        let ok = self.app.set_theme(id.to_owned()).is_ok();
        if ok {
            self.app.step();
            let _ = self.app.render_dirty();
        }
        ok
    }

    /// Clear all live `ColorToken` overrides and restore the active base `Theme`.
    pub fn reset_theme_tokens(&mut self) -> bool {
        self.token_overrides.clear();
        if let Some(base) = self.base_theme.take() {
            self.app.with_theme(base);
            self.app.step();
            let _ = self.app.render_dirty();
            return true;
        }
        false
    }

    pub fn set_locale(&mut self, zh: bool) {
        let locale = if zh { Locale::ZhCn } else { Locale::EnUs };
        if let Some(i18n) = self.app.world.resource_mut::<I18n>() {
            i18n.set_locale(locale);
        }
        self.app.step();
    }

    pub fn tick(&mut self) -> bool {
        self.tick_with_dt(16.0, self.last_frame_us)
    }

    fn stop_audio(&self) {
        if let Some(audio) = self.app.audio() {
            audio.stop_all();
        }
    }

    fn remount_stage(&mut self, target: &str) {
        let new_root = self.app.spawn_root().id();
        mirui::ui::despawn_subtree(&mut self.app.world, self.root);
        self.app
            .compose(new_root, stage_shell(String::from(target)));
        self.root = new_root;
    }
}

fn parse_builtin_color_token(name: &str) -> Option<ColorToken> {
    match name {
        "Primary" => Some(ColorToken::Primary),
        "OnPrimary" => Some(ColorToken::OnPrimary),
        "Secondary" => Some(ColorToken::Secondary),
        "OnSecondary" => Some(ColorToken::OnSecondary),
        "Tertiary" => Some(ColorToken::Tertiary),
        "OnTertiary" => Some(ColorToken::OnTertiary),
        "Surface" => Some(ColorToken::Surface),
        "OnSurface" => Some(ColorToken::OnSurface),
        "SurfaceVariant" => Some(ColorToken::SurfaceVariant),
        "OnSurfaceVariant" => Some(ColorToken::OnSurfaceVariant),
        "Success" => Some(ColorToken::Success),
        "Error" => Some(ColorToken::Error),
        "Outline" => Some(ColorToken::Outline),
        "Shadow" => Some(ColorToken::Shadow),
        _ => None,
    }
}

fn format_component_key(key: mirui::ecs::ComponentKey, type_path: &str) -> String {
    match key {
        mirui::ecs::ComponentKey::Type(_) => format!("type:{type_path}"),
        mirui::ecs::ComponentKey::Dynamic(id) => format!("dyn:{}", id.index()),
    }
}

fn is_internal_component_path(type_path: &str) -> bool {
    type_path.starts_with("mirui::ecs::")
        || type_path.starts_with("mirui::core::")
        || type_path.starts_with("mirui::ui::dirty::")
        || type_path.starts_with("mirui::ui::render_system::")
        || type_path.starts_with("mirui::ui::lifecycle::")
        || type_path.starts_with("mirui::ui::layout::")
        || type_path.starts_with("mirui::ui::prepared_layout::")
        || type_path.starts_with("mirui::input::event::")
        || type_path.starts_with("mirvm::runtime::")
}

/// Auto-generated editor completion & color swatch catalog derived from `Mirui` + `SpriteStackApi`.
pub fn api_catalog_json() -> String {
    let apis = [
        mirui::api::Mirui::description(),
        SpriteStackApi::description(),
    ];
    let dark = palette::studio(true);
    let light = palette::studio(false);

    let mut out = String::with_capacity(4096);
    out.push_str("{\"widgets\":[");
    let mut first_widget = true;
    for api in &apis {
        for w in api.widgets {
            if !first_widget {
                out.push(',');
            }
            first_widget = false;
            out.push_str("{\"name\":");
            push_json_str(&mut out, w.name);
            out.push_str(",\"props\":[");
            for (pi, p) in w.props.iter().enumerate() {
                if pi > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, p.name);
            }
            out.push_str("],\"events\":[");
            let source = if api.namespace == apis[0].namespace
                && mirui::schema::widget::widget_by_name(w.name)
                    .is_some_and(|desc| desc.is_text_editing_widget())
            {
                "TextEditing"
            } else {
                w.name
            };
            let events=api.events.iter().filter(|event| {
                matches!(event.source,mirui::schema::api::EventSourceDesc::Widget(owner) if owner==source)
            });
            for (ei, e) in events.enumerate() {
                if ei > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, e.name);
            }
            out.push_str("]}");
        }
    }
    let api = apis[0];
    out.push_str("],\"icons\":[");
    for (i, icon) in mirui::schema::icon::IconId::ALL.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, icon.const_name());
    }
    out.push_str("],\"common_props\":[");
    for (i, p) in api.common_props.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, p.name);
    }
    out.push_str("],\"enums\":{");
    let mut first_enum = true;
    for ty in api.types {
        if let mirui::schema::api::TypeKind::Enum { variants } = ty.kind {
            if !first_enum {
                out.push(',');
            }
            first_enum = false;
            push_json_str(&mut out, ty.name);
            out.push_str(":[");
            for (vi, v) in variants.iter().enumerate() {
                if vi > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, v.name);
            }
            out.push(']');
        }
    }
    out.push_str("},\"color_tokens\":[");
    let tokens: &[(&str, ColorToken)] = &[
        ("Primary", ColorToken::Primary),
        ("OnPrimary", ColorToken::OnPrimary),
        ("Secondary", ColorToken::Secondary),
        ("OnSecondary", ColorToken::OnSecondary),
        ("Tertiary", ColorToken::Tertiary),
        ("OnTertiary", ColorToken::OnTertiary),
        ("Surface", ColorToken::Surface),
        ("OnSurface", ColorToken::OnSurface),
        ("SurfaceVariant", ColorToken::SurfaceVariant),
        ("OnSurfaceVariant", ColorToken::OnSurfaceVariant),
        ("Success", ColorToken::Success),
        ("Error", ColorToken::Error),
        ("Outline", ColorToken::Outline),
        ("Shadow", ColorToken::Shadow),
    ];
    for (i, &(name, tok)) in tokens.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let dc = dark.resolve(tok);
        let lc = light.resolve(tok);
        let _ = write!(
            out,
            "{{\"name\":\"{name}\",\"dark\":\"#{:02x}{:02x}{:02x}\",\"light\":\"#{:02x}{:02x}{:02x}\"}}",
            dc.r, dc.g, dc.b, lc.r, lc.g, lc.b
        );
    }
    out.push_str("]}");
    out
}

/// Render one stacked `#[preview]` variant in an isolated headless framebuffer for matrix tiles.
pub fn render_preview_variant_rgba(
    mirx_bytes: &[u8],
    variant_index: usize,
    inherited: Theme,
) -> Result<(u16, u16, Vec<u8>), String> {
    let module = Module::from_mirx(mirx_bytes.to_vec()).map_err(|e| format!("{e:?}"))?;
    let view = module.view().ok_or_else(|| "empty module".to_owned())?;
    let previews = mirvm::PreviewSummary::from_view(view);
    let preview = previews
        .get(variant_index)
        .ok_or_else(|| "preview index out of range".to_owned())?;

    let w = preview.width.clamp(64, 640);
    let h = preview.height.clamp(64, 480);
    let theme = match preview.theme.as_deref() {
        Some("light") => palette::studio(false),
        Some("dark") => palette::studio(true),
        _ => inherited,
    };

    let mut builder = App::builder(FramebufSurface::headless(w, h))
        .with_config(AppConfig::default().with_offscreen_pool_budget(2 * 1024 * 1024));
    let limits = &mirx::reader::PayloadLimits::HOST;
    if let Ok(base_font) = Font::from_mirx_with("Geist Studio", 12, UI_FONT_MIRX, limits) {
        let fonts = FontManager::new(MaxSize::Unbound, base_font.clone());
        fonts.add_static(FontToken::Heading, base_font.clone());
        fonts.add_static(FontToken::Mono, base_font);
        if let Ok(fb) = Font::from_mirx_with("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits) {
            fonts.add_static(FontToken::FALLBACK, fb);
        }
        builder = builder.with_fonts(fonts);
    }
    let mut app = builder.build();
    app.with_theme(theme);
    app.with_default_systems();
    app.add_resource(MonoClock::manual(0));
    app.add_plugin(SpriteStackPlugin);
    app.add_plugin(AudioPlugin::new(SilentAudioSink::default(), &TONE_BANK));
    let vm_runtime = VmRuntime::new()
        .with_native_api::<SpriteStackApi>()
        .map_err(|e| format!("{e:?}"))?;
    app.add_resource(vm_runtime);
    if let Some(tag) = preview.locale.as_deref() {
        app.set_locale(Locale::from_tag(tag).unwrap_or(Locale::EnUs));
    }

    let handle = app.load_module(&module).map_err(|e| format!("{e:?}"))?;
    let installs: Vec<String> = scheduled_exports(view)
        .filter(|&(kind, _, can_autobind)| kind == ExportKind::Install && can_autobind)
        .map(|(_, name, _)| name.to_owned())
        .collect();
    for name in installs {
        let _ = app.install_module((handle.id(), name));
    }
    let _ = VmRuntime::install_scheduler_exports(&mut app, handle.id());
    let root = app.spawn_root().id();
    app.compose(root, handle.mount(preview.fn_name.clone()));
    // Step 1 mounts & populates flight stage; Step 2 binds StackViewport & runs animation/paint; Step 3 paints 2.5D scene.
    app.step();
    app.step();
    app.step();
    let tex = app
        .snapshot()
        .map_err(|e| format!("{e:?}"))?
        .ok_or_else(|| "empty snapshot".to_owned())?;
    let pixels = tex.read_pixels().map_err(|e| format!("{e:?}"))?;
    let row_bytes = usize::from(w) * 4;
    let mut out = Vec::with_capacity(row_bytes * usize::from(h));
    for y in 0..usize::from(h) {
        let start = y * pixels.stride();
        out.extend_from_slice(&pixels.bytes()[start..start + row_bytes]);
    }
    Ok((w, h, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headless_host(
        width: u16,
        height: u16,
        dark: bool,
    ) -> Result<
        PlaygroundHost<FramebufSurface<mirui::app::HeadlessFlush>, mirui::app::SwRendererFactory>,
        String,
    > {
        PlaygroundHost::new(
            FramebufSurface::headless(width, height),
            mirui::app::SwRendererFactory::projective(),
            dark,
        )
    }
    use mirui::ui::{Children, widgets::Text};
    use mirvm::Val;

    // The old and candidate modules can coexist during reload. Resolve the
    // live slot and field index exactly as the inspector does.
    fn edit_field<B: Surface, F: RendererFactory<B>>(
        host: &mut PlaygroundHost<B, F>,
        model: &str,
        field: &str,
        value: &str,
    ) {
        let slot = host
            .app
            .world
            .resource::<VmRuntime>()
            .unwrap()
            .inspect_module_models(host.active_module_id.unwrap())
            .into_iter()
            .find(|m| m.name == model)
            .unwrap();
        let index = slot.fields.iter().find(|f| f.name == field).unwrap().index;
        assert!(
            host.set_model_field(slot.slot.0, index, value),
            "{model}.{field}"
        );
    }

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
        use mirvm::runtime::local_component;

        let source = r#"
            #[component]
            struct Start;

            #[system(export)]
            fn launch(rows: query!(Entity, Start), commands: commands!()) {
                for (entity, _) in rows {
                    commands.insert(entity, Pulse(SNAPPY.motion(Fixed::from_int(8), Fixed::from_int(24))));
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
        let handle = app.load_module(&module).unwrap();
        let id = handle.id();
        app.compose(root, handle.mount("panel"));
        let entity = app.world.resource::<IdMap>().unwrap().get("pulse").unwrap();
        app.step();
        assert!(local_component(&app.world, entity, id, 0).is_some());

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
        assert!(local_component(&app.world, entity, id, 0).is_none());
        assert!(local_component(&app.world, entity, id, 1).is_none());
    }

    #[test]
    fn ecs_lab_runs_and_rebinds_across_preview_reloads() {
        use mirui::input::event::gesture::GestureEvent;
        use mirui::ui::Style;
        use mirui::ui::widgets::drop_shadow::DropShadow;
        use mirvm::runtime::local_components_of;

        let mut host = headless_host(380, 280, true).unwrap();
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
        let module = host.app.module("playground").unwrap().id();
        let field = |host: &PlaygroundHost<_, _>, name, index| {
            let entity = host.app.world.find_by_id(name).unwrap();
            local_components_of(&host.app.world, entity, module)
                .next()
                .unwrap()
                .fields
                .as_slice()[index]
        };
        let radius = |host: &PlaygroundHost<_, _>| {
            let card = host.app.world.find_by_id("beacon-card").unwrap();
            host.app.world.get::<Style>(card).unwrap().border_radius
        };
        let report = reload(&mut host, presets::ECS_LAB, BundleTheme::EcsLab);
        assert!(report.capabilities.contains(&"ECS_SYSTEMS"));
        assert_eq!(
            (
                report.schedule.systems,
                report.schedule.timers,
                report.schedule.installs
            ),
            (3, 1, 1)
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
            fn new_timer(pace: model!(Pace)) {{
                pace.beat();
            }}
        "#
        );
        reload(&mut host, extended.as_str(), BundleTheme::EcsLab);
        let pulses = field(&host, "beacon", 1).as_i32().unwrap();
        let beats = field(&host, "beat", 0).as_i32().unwrap();
        tick(&mut host, 16);
        assert_eq!(field(&host, "beacon", 1), Val::i32(pulses + 10));
        tick(&mut host, 16);
        assert!(field(&host, "beat", 0).as_i32().unwrap() > beats);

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

        let mut host = headless_host(380, 280, true).unwrap();
        host.app.add_resource(MonoClock::manual(0));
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
        assert!(initial.as_chunks::<4>().0.contains(&[59, 206, 174, 255]));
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
        let mut host = headless_host(380, 280, true).expect("boot playground host");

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
        assert!(bad.native_uses.is_empty());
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
    fn report_maps_native_uses_to_the_entry_tab_only_for_the_active_build() {
        let mut host = headless_host(260, 240, false).unwrap();
        let mut files = BTreeMap::from([
            ("mirvm.toml".into(), "[module]\nentry = \"main.rs\"".into()),
            ("main.rs".into(), presets::TELEMETRY_HUD.into()),
        ]);
        let report = host.compile_and_reload_project(&files, BundleTheme::Telemetry, 0.0);
        assert!(report.ok, "{:?}", report.error);
        assert!(!report.native_uses.is_empty());
        assert!(report.native_uses.iter().all(|s| s.file == "main.rs"));
        assert!(
            report
                .to_json()
                .contains("\"native_uses\":[{\"file\":\"main.rs\"")
        );
        assert!(
            compile_project_files(&files, false)
                .unwrap()
                .output
                .native_uses
                .is_empty()
        );
        files.insert("main.rs".into(), "fn bad() { unsafe {} }".into());
        let failed = host.compile_and_reload_project(&files, BundleTheme::Telemetry, 0.0);
        assert!(!failed.ok);
        assert!(failed.native_uses.is_empty());
        assert!(
            failed.diagnostics.iter().all(|d| d.file == "main.rs"),
            "{:?}",
            failed.diagnostics
        );
    }

    #[test]
    fn hud_panel_adapts_layout_and_font_size_to_viewport_width() {
        use mirui::ui::{ComputedRect, FontSize};

        let mut narrow_host = headless_host(260, 240, false).expect("narrow boot");
        let mut wide_host = headless_host(540, 360, false).expect("wide boot");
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

        assert_eq!(narrow_w, 260);
        assert_eq!(wide_w, 540);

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
        let base_font = Font::from_mirx_with("Geist Studio", 12, UI_FONT_MIRX, limits).unwrap();
        let fallback_font =
            Font::from_mirx_with("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits).unwrap();

        let mut missing = Vec::new();
        for (name, project, theme) in [
            ("flight_pid", presets::FLIGHT_PID_FILES, BundleTheme::Flight),
            ("pace", presets::PACE_FILES, BundleTheme::Minimal),
            (
                "telemetry",
                &[("lib.rs", presets::TELEMETRY_HUD)],
                BundleTheme::Telemetry,
            ),
            (
                "track",
                &[("lib.rs", presets::TRACK_HUD)],
                BundleTheme::TrackHud,
            ),
            (
                "motion",
                &[("lib.rs", presets::MOTION_LAB)],
                BundleTheme::MotionLab,
            ),
            ("ecs", &[("lib.rs", presets::ECS_LAB)], BundleTheme::EcsLab),
            (
                "nearby",
                &[("lib.rs", presets::NEARBY)],
                BundleTheme::Nearby,
            ),
            (
                "orbit_console",
                &[("lib.rs", presets::ORBIT_CONSOLE)],
                BundleTheme::Minimal,
            ),
            (
                "tabbar_widgets",
                &[("lib.rs", presets::TABBAR_WIDGETS)],
                BundleTheme::Minimal,
            ),
            (
                "glass_theme",
                &[("lib.rs", presets::GLASS_THEME)],
                BundleTheme::Minimal,
            ),
            (
                "three_body",
                &[("lib.rs", presets::THREE_BODY)],
                BundleTheme::Minimal,
            ),
        ] {
            // Different projects can export unrelated callbacks with the same name.
            let mut host = headless_host(431, 420, false).unwrap();
            let files = project
                .iter()
                .map(|&(path, src)| (path.to_owned(), src.to_owned()))
                .collect();
            let report = host.compile_and_reload_project(&files, theme, 0.0);
            assert!(report.ok, "{name}: {:?}", report.error);
            if name == "motion" {
                let module = host.app.module("playground").unwrap().id();
                let slot = host.app.module_model_slot(module, "MotionLab").unwrap();
                host.app
                    .call_model_method(module, slot, "toggle_alert", &[])
                    .unwrap();
                host.app.step();
            }
            for index in 0..report.previews.len().max(1) {
                if index != 0 {
                    assert!(host.select_preview(index), "{name} preview {index}");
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
        }

        assert!(
            missing.is_empty(),
            "unmapped playground characters (would render as blank .notdef): {missing:?}"
        );
    }

    #[test]
    fn ecs_lab_renders_beacon_drop_shadow_caption_and_button() {
        use mirui::ui::ComputedRect;

        let mut host = headless_host(431, 420, false).unwrap();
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
        use mirvm::runtime::local_components_of;

        let mut host = headless_host(380, 280, true).unwrap();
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
        // A reload keeps the module's id.
        let module = host.app.module("playground").unwrap().id();
        let beats = |host: &PlaygroundHost<_, _>| {
            let entity = host.app.world.find_by_id("beat").unwrap();
            local_components_of(&host.app.world, entity, module)
                .next()
                .unwrap()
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

        // Hot-reload `every = 25` -> `every = 2000`: the count carries over and the cadence slows immediately.
        let slower = presets::ECS_LAB.replace("every = 250", "every = 2000");
        let report = host.compile_and_reload(&slower, BundleTheme::EcsLab, 0.0);
        assert!(report.ok, "{:?}", report.error);
        for _ in 0..4 {
            tick(&mut host, 25);
        }
        assert_eq!(beats(&host), 4);
        tick(&mut host, 1900);
        assert_eq!(beats(&host), 5);
    }

    #[test]
    fn resizing_presets_keeps_controls_on_screen() {
        use mirui::ui::widgets::{Button, Canvas, Checkbox, Slider, Switch, TabBar};
        use mirui::ui::{ComputedRect, branch::is_hidden_in_tree};

        for (name, source, theme) in [
            ("nearby", presets::NEARBY, BundleTheme::Nearby),
            ("motion", presets::MOTION_LAB, BundleTheme::MotionLab),
            ("beacon", presets::ECS_LAB, BundleTheme::EcsLab),
            ("telemetry", presets::TELEMETRY_HUD, BundleTheme::Telemetry),
            ("track", presets::TRACK_HUD, BundleTheme::TrackHud),
            ("chimes", presets::CHIMES, BundleTheme::Minimal),
            ("glass", presets::GLASS_THEME, BundleTheme::Minimal),
            ("widgets", presets::TABBAR_WIDGETS, BundleTheme::Minimal),
            ("scope", presets::THREE_BODY, BundleTheme::Minimal),
            ("orbit", presets::ORBIT_CONSOLE, BundleTheme::Minimal),
        ] {
            let mut host = headless_host(320, 240, true).unwrap();
            let report = host.compile_and_reload(source, theme, 0.0);
            assert!(report.ok, "{name}: {:?}", report.error);
            for (w, h) in [(320, 240), (128, 128), (480, 160), (240, 240), (128, 128)] {
                host.app.resize(w, h);
                for _ in 0..3 {
                    host.step_frame_ms(16);
                }
                let world = &host.app.world;
                let mut controls = 0;
                for (entity, rect) in world.query::<ComputedRect>().iter() {
                    if is_hidden_in_tree(world, entity) {
                        continue;
                    }
                    let bounds = rect.0;
                    if let Some(canvas) = world.get::<Canvas>(entity) {
                        assert!(
                            !canvas.ops.is_empty(),
                            "empty canvas in {name} at {w}x{h}: {bounds:?}"
                        );
                    }
                    if world.has::<Button>(entity)
                        || world.has::<Slider>(entity)
                        || world.has::<Switch>(entity)
                        || world.has::<Checkbox>(entity)
                        || world.has::<TabBar>(entity)
                    {
                        controls += 1;
                        assert!(
                            bounds.x >= 0
                                && bounds.y >= 0
                                && bounds.w > 0
                                && bounds.h > 0
                                && bounds.x + bounds.w <= i32::from(w)
                                && bounds.y + bounds.h <= i32::from(h),
                            "{name} at {w}x{h}: {bounds:?}"
                        );
                    }
                }
                assert!(controls > 0, "no controls in {name} at {w}x{h}");
            }
        }
    }

    #[test]
    fn all_gallery_and_nearby_presets_compile_mount_and_render_cleanly() {
        use mirui::ui::widgets::{BackgroundBlur, Canvas, TabBar, WidgetTransform3D};

        let mut host = headless_host(400, 320, true).unwrap();
        host.app.add_resource(MonoClock::manual(0));

        for (name, source, theme) in [
            ("nearby", presets::NEARBY, BundleTheme::Nearby),
            (
                "orbit_console",
                presets::ORBIT_CONSOLE,
                BundleTheme::Minimal,
            ),
            (
                "tabbar_widgets",
                presets::TABBAR_WIDGETS,
                BundleTheme::Minimal,
            ),
            ("chimes", presets::CHIMES, BundleTheme::Minimal),
            ("glass_theme", presets::GLASS_THEME, BundleTheme::Minimal),
            ("three_body", presets::THREE_BODY, BundleTheme::Minimal),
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
                    // The initial Forest palette registers under its own id.
                    assert_eq!(
                        host.app.theme().resolve(ColorToken::Surface),
                        Color::rgb(20, 32, 26),
                        "nearby should apply initial Forest palette on mount"
                    );
                    assert_eq!(host.app.theme().id().as_str(), "forest");
                    assert!(host.app.themes().get("forest").is_some());
                    let dark_catalog_surface = host
                        .app
                        .world
                        .resource::<mirui::ui::theme::ThemeCatalog>()
                        .and_then(|cat| cat.get("dark"))
                        .map(|t| t.resolve(ColorToken::Surface));
                    assert_ne!(
                        dark_catalog_surface,
                        Some(Color::rgb(20, 32, 26)),
                        "a palette with its own id must not overwrite ThemeCatalog[\"dark\"]"
                    );
                }
                "orbit_console" | "three_body" => {
                    let canvas_ops = {
                        let q = host.app.world.query::<Canvas>();
                        q.iter().next().expect("canvas").1.ops.len()
                    };
                    assert!(canvas_ops >= 6, "`{name}` canvas should paint ops");
                    let tree = host.layout_tree_json();
                    assert!(
                        tree.contains("\"kind\":\"Canvas\"")
                            && tree.contains("\"name\":\"Canvas\"")
                            && tree.contains("\"view\":\"Canvas\""),
                        "`{name}` layout_tree_json must dynamically discover Canvas view & component: {tree}"
                    );
                }
                "tabbar_widgets" => {
                    assert!(host.app.world.query::<TabBar>().iter().count() >= 1);
                }
                "glass_theme" => {
                    assert!(host.app.world.query::<BackgroundBlur>().iter().count() >= 1);
                    assert!(host.app.world.query::<WidgetTransform3D>().iter().count() >= 1);
                    let tree = host.layout_tree_json();
                    assert!(
                        tree.contains("\"name\":\"BackgroundBlur\"")
                            && tree.contains("\"name\":\"WidgetTransform3D\""),
                        "`glass_theme` layout_tree_json must expose BackgroundBlur & WidgetTransform3D: {tree}"
                    );
                }
                "ecs_lab" => {
                    let tree = host.layout_tree_json();
                    assert!(
                        tree.contains("\"origin\":\"vm\"") && tree.contains("\"fields\":["),
                        "`ecs_lab` layout_tree_json must expose VM dynamic #[component] with live fields: {tree}"
                    );
                }
                _ => {}
            }
        }
    }

    const EXPLICIT_PREVIEW: &str = r#"
use mirui::prelude::*;
#[model(export)]
pub struct LogLab { #[observe] pub value:i32 }
#[model]
impl LogLab {
    pub fn new(value:i32) -> Self { Self { value } }
    pub fn step(&mut self) { self.value += 1; }
}
#[compose(export)]
pub fn lab(state:model!(LogLab)) -> Entity {
    ui! { Text("{}", ${ state.value() }) on Tap { state.step(); } }
}
#[preview(name="Log Lab", size=(156,156), theme="dark")]
#[preview(name="Log Lab2", size=(156,156), theme="dark")]
pub fn preview() -> Entity {
    let state = LogLab::new({ let a = 3; let b = 4; a + b });
    ui! { lab(&state) }
}
"#;

    #[test]
    fn tiles_inherit_the_live_palette_unless_a_preview_chooses_its_own() {
        let mut host = headless_host(80, 80, false).unwrap();
        let source = r#"use mirui::prelude::*;
#[preview(name = "Auto", size = (80, 80))]
#[preview(name = "Night", size = (80, 80), theme = "dark")]
#[preview(name = "Day", size = (80, 80), theme = "light")]
pub fn preview() -> Entity {
    ui! { View(frame: Dimension::FULL, bg_color: ColorToken::Surface) }
}"#;
        let report = host.compile_and_reload(source, BundleTheme::Minimal, 0.0);
        assert!(report.ok, "{:?}", report.error);
        assert_eq!(report.previews.len(), 3);
        for dark in [false, true] {
            host.set_dark(dark);
            assert!(host.set_theme_token("Surface", 17, 18, 19, 255));
            for (index, p) in report.previews.iter().enumerate() {
                let (_, _, rgba) = render_preview_variant_rgba(
                    host.last_mirx_bytes(),
                    index,
                    host.app.theme().clone(),
                )
                .unwrap();
                let color = match p.name.as_str() {
                    "Auto" => Color::rgb(17, 18, 19),
                    name => palette::studio(name == "Night").resolve(ColorToken::Surface),
                };
                assert_eq!(
                    &rgba[..4],
                    &[color.r, color.g, color.b, color.a],
                    "{}",
                    p.name
                );
            }
        }
    }

    #[test]
    fn chimes_reaches_the_installed_audio_resource() {
        use mirui::audio::{AudioCommand, AudioSink, AudioTone, Waveform};
        use mirui::input::event::input::{InputEvent, PointerKind};

        #[derive(Clone, Default)]
        struct Output(Rc<RefCell<Vec<AudioCommand>>>);
        impl AudioSink for Output {
            type Error = core::convert::Infallible;

            fn start(&mut self, _: &'static AudioBank) -> Result<(), Self::Error> {
                Ok(())
            }

            fn submit(&mut self, command: AudioCommand) -> Result<(), Self::Error> {
                self.0.borrow_mut().push(command);
                Ok(())
            }
        }

        let output = Output::default();
        let mut host = PlaygroundHost::with_audio(
            FramebufSurface::headless(208, 104),
            mirui::app::SwRendererFactory::projective(),
            false,
            output.clone(),
        )
        .unwrap();
        let report = host.compile_and_reload(presets::CHIMES, BundleTheme::Minimal, 0.0);
        assert!(report.ok, "{:?}", report.error);
        output.0.borrow_mut().clear();
        let y = Fixed::from_int(50);
        let kind = PointerKind::Touch;
        for (x, pitch) in [(36, 60), (104, 64), (172, 67)] {
            let x = Fixed::from_int(x);
            host.app.send_input(InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            });
            host.step_frame_ms(50);
            host.app.send_input(InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            });
            host.step_frame_ms(16);
            assert_eq!(
                output.0.take(),
                [
                    AudioCommand::Tone(AudioTone::new(pitch, Waveform::Sine, 240, 128)),
                    AudioCommand::Tone(
                        AudioTone::new(pitch + 12, Waveform::Triangle, 180, 60).with_delay_ms(80)
                    ),
                ]
            );
        }
        let bad = host.compile_and_reload("not rust", BundleTheme::Minimal, 0.0);
        assert!(!bad.ok);
        host.step_frame_ms(16);
        assert!(output.0.borrow().is_empty());
        let good = host.compile_and_reload(presets::CHIMES, BundleTheme::Minimal, 0.0);
        assert!(good.ok);
        host.step_frame_ms(16);
        assert_eq!(output.0.take(), [AudioCommand::StopAll]);
    }

    mod pace {
        use super::*;
        use mirui::input::event::input::{InputEvent, PointerKind};
        use mirui::ui::widgets::{Canvas, CanvasOp, WidgetTransform};

        type Watch = PlaygroundHost<
            FramebufSurface<mirui::app::HeadlessFlush>,
            mirui::app::SwRendererFactory,
        >;
        fn tap(host: &mut Watch, x: i32, y: i32) {
            let (x, y) = (Fixed::from_int(x), Fixed::from_int(y));
            let kind = PointerKind::Touch;
            host.app.send_input(InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            });
            host.step_frame_ms(50);
            host.app.send_input(InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            });
            for _ in 0..5 {
                host.step_frame_ms(16);
            }
        }
        fn visible(host: &Watch, expected: &str) {
            let texts = collect_texts(&host.app.world, host.root);
            assert!(
                texts.iter().any(|s| s == expected),
                "missing {expected} in {texts:?}"
            );
        }

        fn mounted(host: &Watch, id: &str) -> Option<Entity> {
            host.app
                .world
                .resource::<mirui::ui::IdMap>()
                .unwrap()
                .get(id)
        }

        fn watch() -> Watch {
            let mut host = headless_host(348, 436, true).unwrap();
            host.app
                .world
                .resource_mut::<VmRuntime>()
                .unwrap()
                .set_vm_limits(mirvm::VmLimits::mcu_standard());
            let files = presets::PACE_FILES
                .iter()
                .map(|&(name, source)| (name.to_owned(), source.to_owned()))
                .collect();
            let report = host.compile_and_reload_project(&files, BundleTheme::Minimal, 0.0);
            assert!(report.ok, "{:?}", report.error);
            assert_eq!(report.previews.len(), 8);
            let entry: Vec<_> = report
                .previews
                .iter()
                .filter(|preview| preview.source_file == "lib.rs")
                .map(|preview| (preview.name.as_str(), preview.width, preview.height))
                .collect();
            assert_eq!(entry, [("Pace", 348, 436), ("Pace Mini", 128, 128)]);
            let bytes = host.last_mirx_bytes().len();
            let limit = mirui_live::device::LiveLimits::mcu_256k().max_module_bytes;
            assert!(
                bytes <= limit,
                "Pace needs {bytes} bytes, MCU limit is {limit}"
            );
            host
        }

        fn show(host: &mut Watch, source: &str, name: &str) {
            let index = host
                .initial_report()
                .previews
                .iter()
                .position(|preview| preview.source_file == source && preview.name == name)
                .unwrap_or_else(|| panic!("missing {source} preview {name}"));
            let preview = &host.initial_report().previews[index];
            host.app.resize(preview.width, preview.height);
            assert!(host.select_preview(index), "{source} / {name}");
            host.step_frame_ms(16);
        }

        fn pixels_with(host: &mut Watch, color: Color) -> usize {
            let snap = host.app.snapshot().unwrap().unwrap();
            let view = snap.pixels().unwrap().unwrap();
            view.bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| **pixel == [color.r, color.g, color.b, color.a])
                .count()
        }

        #[test]
        fn pace_previews_inherit_the_selected_theme_and_repaint_while_paused() {
            let mut host = watch();
            for i in 0..host.initial_report().previews.len() {
                let preview = host.initial_report().previews[i].clone();
                let name = &preview.name;
                host.set_dark(false);
                show(&mut host, &preview.source_file, name);
                for _ in 0..16 {
                    host.step_frame_ms(50);
                }
                let model = host.model_state_json();
                let root = host.root;
                let min_area = usize::from(preview.width) * usize::from(preview.height) / 10;
                assert_eq!(host.app.theme().id().as_str(), "light", "{name}");
                for dark in [true, false] {
                    host.set_dark(dark);
                    let surface = palette::studio(dark).resolve(ColorToken::Surface);
                    assert!(
                        pixels_with(&mut host, surface) > min_area,
                        "{name}: dark={dark}"
                    );
                    assert_eq!(root, host.root);
                    assert_eq!(model, host.model_state_json(), "{name}");
                }
            }
        }

        #[test]
        fn paused_pace_artwork_recolors_without_rebuilding_the_canvas() {
            let mut host = watch();
            let highlight = Color::rgb(223, 96, 37);
            for (file, name, canvas, token) in [
                ("lib.rs", "Pace", "dial", "Success"),
                ("lib.rs", "Pace Mini", "dial", "Success"),
                ("dashboard.rs", "Run", "trace", "Primary"),
                ("activity.rs", "Session", "chart", "Success"),
            ] {
                show(&mut host, file, name);
                for _ in 0..18 {
                    host.step_frame_ms(50);
                }
                let before = drawing(&host, canvas).to_vec();
                assert!(!before.is_empty());
                assert!(host.set_theme_token(
                    token,
                    highlight.r,
                    highlight.g,
                    highlight.b,
                    highlight.a
                ));
                assert!(pixels_with(&mut host, highlight) > 0, "{name}");
                assert_eq!(drawing(&host, canvas), before);
                host.reset_theme_tokens();
                assert_eq!(pixels_with(&mut host, highlight), 0);
            }
        }

        #[test]
        fn preview_viewport_only_insets_content_by_the_authored_padding() {
            let mut host = watch();
            let bounds = |host: &Watch, id| {
                let rect = host
                    .app
                    .world
                    .get::<mirui::ui::ComputedRect>(mounted(host, id).unwrap())
                    .unwrap()
                    .0;
                [rect.x, rect.y, rect.w, rect.h].map(Fixed::to_int)
            };
            show(&mut host, "controls.rs", "Run control");
            assert_eq!(bounds(&host, "action"), [12, 12, 204, 48]);
            show(&mut host, "lib.rs", "Pace Mini");
            assert_eq!(bounds(&host, "pocket"), [0, 0, 128, 128]);
            show(&mut host, "lib.rs", "Pace");
            assert_eq!(bounds(&host, "watch"), [0, 0, 348, 436]);
        }

        fn settle(host: &mut Watch) {
            for _ in 0..9 {
                host.step_frame_ms(40);
            }
        }

        fn tap_control(host: &mut Watch, id: &str) {
            let entity = mounted(host, id).unwrap_or_else(|| panic!("missing {id}"));
            let world = &host.app.world;
            assert!(!mirui::ui::branch::is_hidden_in_tree(world, entity), "{id}");
            let rect = world.get::<mirui::ui::ComputedRect>(entity).unwrap().0;
            let x = (rect.x + rect.w / 2).to_int();
            let y = (rect.y + rect.h / 2).to_int();
            tap(host, x, y);
            settle(host);
        }

        #[test]
        fn activity_is_reachable_on_every_device_and_in_both_watch_previews() {
            let mut host = watch();
            for name in ["Pace", "Pace Mini"] {
                show(&mut host, "lib.rs", name);
                for (w, h, split) in [
                    (128, 128, false),
                    (240, 240, false),
                    (320, 240, true),
                    (480, 160, true),
                    (800, 480, true),
                    (228, 72, true),
                    (64, 64, false),
                ] {
                    host.app.resize(w, h);
                    settle(&mut host);
                    if !split {
                        tap_control(&mut host, "history");
                    }
                    for i in 0..6 {
                        assert!(
                            mounted(&host, &format!("session-{i}")).is_some(),
                            "{name} {w}×{h}"
                        );
                    }
                    let dial = mounted(&host, "dial");
                    tap_control(&mut host, "session-0");
                    if split {
                        assert!(dial.is_some());
                        assert_eq!(mounted(&host, "dial"), dial);
                    }
                    visible(&host, "Riverside");
                    tap_control(&mut host, "session-back");
                    if !split {
                        tap_control(&mut host, "history-back");
                    }
                    visible(&host, "18:42");
                    if !split {
                        tap_control(&mut host, "history");
                    }
                    tap_control(&mut host, "session-0");
                    tap_control(&mut host, "use");
                    visible(&host, "28m");
                }
            }
        }

        #[test]
        fn activity_keeps_the_selected_session_when_changing_watch_layout() {
            let mut host = watch();
            tap_control(&mut host, "history");
            host.app.resize(128, 128);
            settle(&mut host);
            tap_control(&mut host, "session-1");
            visible(&host, "Hill repeats");
            for (width, height) in [(240, 240), (348, 436), (320, 240), (128, 128)] {
                host.app.resize(width, height);
                settle(&mut host);
                assert!(mounted(&host, "use").is_some(), "{width}×{height}");
                assert!(
                    collect_texts(&host.app.world, host.root)
                        .iter()
                        .any(|s| s.contains("41"))
                );
            }
            tap_control(&mut host, "use");
            visible(&host, "41m");
            visible(&host, "18:42");
        }

        #[test]
        fn activity_scrolls_to_the_last_session_on_small_and_split_screens() {
            use mirui::input::event::scroll::{ScrollBounds, ScrollOffset};
            let mut host = watch();
            for (w, h) in [(128, 128), (64, 64), (228, 72), (320, 240), (480, 160)] {
                host.app.resize(w, h);
                settle(&mut host);
                if mounted(&host, "history").is_some() {
                    tap_control(&mut host, "history");
                }
                let list = mounted(&host, "sessions").unwrap();
                let rect = host
                    .app
                    .world
                    .get::<mirui::ui::ComputedRect>(list)
                    .unwrap()
                    .0;
                for _ in 0..6 {
                    host.app.send_input(InputEvent::Wheel {
                        dx: Fixed::ZERO,
                        dy: Fixed::from_int(-40),
                        x: rect.x + rect.w / 2,
                        y: rect.y + rect.h / 2,
                    });
                    host.step_frame_ms(16);
                }
                // Let the elastic scroll settle before tapping the last row.
                for _ in 0..90 {
                    host.step_frame_ms(16);
                }
                let offset = host.app.world.get::<ScrollOffset>(list).unwrap().y;
                let last = mounted(&host, "session-5").unwrap();
                let row = host
                    .app
                    .world
                    .get::<mirui::ui::ComputedRect>(last)
                    .unwrap()
                    .0;
                let bounds = host.app.world.get::<ScrollBounds>(list).unwrap();
                assert_eq!(bounds.content_height, row.y + row.h - rect.y, "{w}×{h}");
                let y = row.y - offset + row.h / 2;
                assert!(y >= rect.y && y < rect.y + rect.h, "{w}×{h}");
                tap(&mut host, (row.x + row.w / 2).to_int(), y.to_int());
                settle(&mut host);
                visible(&host, "Hill repeats");
                tap_control(&mut host, "use");
                visible(&host, "29m");
            }
        }

        #[test]
        fn landscape_keeps_the_live_dial_beside_the_active_panel() {
            let mut host = watch();
            for (width, height) in [(320, 240), (480, 160), (228, 72), (800, 480)] {
                host.app.resize(width, height);
                settle(&mut host);
                let dial = mounted(&host, "dial").unwrap();
                let rect = |host: &Watch, id| {
                    let node = mounted(host, id).unwrap();
                    host.app
                        .world
                        .get::<mirui::ui::ComputedRect>(node)
                        .unwrap()
                        .0
                };
                let left = rect(&host, "dial");
                let list = rect(&host, "sessions");
                assert!(left.x + left.w <= list.x);
                assert!(left.w >= i32::from(width) * 2 / 5);
                assert!(list.w >= i32::from(width) / 3);
                tap_control(&mut host, "action");
                tap_control(&mut host, "session-0");
                assert!(rect(&host, "use").x >= left.x + left.w);
                let elapsed = mounted(&host, "elapsed").unwrap();
                let before = collect_texts(&host.app.world, elapsed);
                for _ in 0..30 {
                    host.step_frame_ms(50);
                }
                assert_ne!(collect_texts(&host.app.world, elapsed), before);
                tap_control(&mut host, "action");
                tap_control(&mut host, "tune");
                assert!(rect(&host, "goal").x >= left.x + left.w);
                tap_control(&mut host, "save");
                assert_eq!(mounted(&host, "dial"), Some(dial));
                assert!(mounted(&host, "sessions").is_some());
            }
        }

        #[test]
        fn resizing_the_watch_keeps_the_run_and_its_controls() {
            let mut host = watch();
            let resize = |host: &mut Watch, w, h| {
                host.app.resize(w, h);
                for _ in 0..4 {
                    host.step_frame_ms(16);
                }
            };
            let check = |host: &Watch, id, w, h| {
                let e = mounted(host, id).unwrap_or_else(|| panic!("missing {id}"));
                let world = &host.app.world;
                assert!(!mirui::ui::branch::is_hidden_in_tree(world, e), "{id}");
                let bounds = world.get::<mirui::ui::ComputedRect>(e).unwrap().0;
                assert!(bounds.x >= 0 && bounds.y >= 0 && bounds.w > 0 && bounds.h > 0);
                assert!(
                    bounds.x + bounds.w <= w && bounds.y + bounds.h <= h,
                    "{id} {bounds:?}"
                );
            };
            for (w, h) in [
                (128, 128),
                (64, 64),
                (228, 72),
                (240, 240),
                (299, 436),
                (348, 391),
            ] {
                resize(&mut host, w, h);
                for id in ["elapsed", "action", "tune"] {
                    check(&host, id, i32::from(w), i32::from(h));
                }
                resize(&mut host, 300, 392);
                for id in ["elapsed", "action", "settings"] {
                    check(&host, id, 300, 392);
                }
            }
            resize(&mut host, 128, 128);
            tap(&mut host, 36, 108);
            resize(&mut host, 348, 436);
            visible(&host, "Pause");
            resize(&mut host, 64, 64);
            tap(&mut host, 48, 46);
            for _ in 0..20 {
                host.step_frame_ms(16);
            }
            for id in ["minutes", "goal", "save"] {
                check(&host, id, 64, 64);
            }
        }

        #[test]
        fn trackpad_scrolls_lists_and_undersized_previews_without_moving_the_watch() {
            use mirui::input::event::scroll::ScrollOffset;
            use mirui::ui::Parent;

            fn scroll(host: &mut Watch, dx: i32, dy: i32) {
                host.app.send_input(InputEvent::Wheel {
                    dx: Fixed::from_int(dx),
                    dy: Fixed::from_int(dy),
                    x: Fixed::from_int(120),
                    y: Fixed::from_int(154),
                });
                host.step_frame_ms(16);
            }

            fn offset(host: &Watch, id: &str) -> ScrollOffset {
                let world = &host.app.world;
                let mut entity = mounted(host, id).unwrap();
                loop {
                    if let Some(offset) = world.get::<ScrollOffset>(entity) {
                        return *offset;
                    }
                    let Some(parent) = world.get::<Parent>(entity) else {
                        return ScrollOffset::default();
                    };
                    entity = parent.0;
                }
            }

            let mut host = watch();
            host.app.resize(381, 412);
            host.step_frame_ms(16);
            for (dx, dy) in [(48, 96), (-64, -80)] {
                scroll(&mut host, dx, dy);
                assert_eq!(offset(&host, "dial"), ScrollOffset::default());
            }

            navigate(&mut host, 310, 36, "run", "sessions", false);
            scroll(&mut host, 0, -48);
            assert!(offset(&host, "sessions").y > Fixed::ZERO);

            show(&mut host, "dashboard.rs", "Run");
            scroll(&mut host, 48, 96);
            assert_eq!(offset(&host, "dial"), ScrollOffset::default());
            host.app.resize(240, 240);
            host.step_frame_ms(16);
            scroll(&mut host, 24, -64);
            let moved = offset(&host, "dial");
            assert!(moved.x > Fixed::ZERO && moved.y > Fixed::ZERO);
            for _ in 0..30 {
                host.step_frame_ms(16);
            }
            host.app.resize(381, 412);
            host.step_frame_ms(16);
            assert_eq!(offset(&host, "dial"), ScrollOffset::default());
        }

        #[test]
        fn repeated_watch_resizes_keep_constructing_the_selected_page() {
            let mut host = watch();
            let counts = |host: &Watch| {
                host.app
                    .world
                    .resource::<VmRuntime>()
                    .unwrap()
                    .native_handle_counts()
            };
            let baseline = counts(&host);
            for change in 0..20 {
                let compact = change % 2 == 0;
                let width = if compact { 299 } else { 300 };
                host.app.resize(width, 392);
                for _ in 0..3 {
                    host.step_frame_ms(16);
                }
                let control = if compact { "tune" } else { "settings" };
                assert!(
                    mounted(&host, control).is_some(),
                    "missing {control} after resize {change}"
                );
                assert_eq!(
                    counts(&host),
                    baseline,
                    "capture leak after resize {change}"
                );
            }
        }

        #[test]
        fn resizing_within_a_watch_layout_preserves_the_page_and_its_controls() {
            let mut host = watch();
            for (width, height, control) in [(348, 436, "settings"), (240, 240, "tune")] {
                host.app.resize(width, height);
                host.step_frame_ms(16);
                let initial = mounted(&host, control).unwrap();
                for delta in 1..8 {
                    host.app.resize(width + delta, height - delta);
                    host.step_frame_ms(16);
                    assert_eq!(mounted(&host, control), Some(initial), "{control}");
                }
            }
        }

        #[test]
        fn each_page_previews_in_its_own_file_without_redirecting_the_watch() {
            let mut host = watch();
            assert!(mounted(&host, "watch").is_some());
            show(&mut host, "controls.rs", "Run control");
            visible(&host, "Resume");
            tap(&mut host, 120, 36);
            visible(&host, "Pause");
            tap(&mut host, 120, 36);
            show(&mut host, "dashboard.rs", "Run");
            visible(&host, "OUTDOOR RUN");
            show(&mut host, "activity.rs", "Activity");
            visible(&host, "Hill repeats");
            for index in 0..6 {
                assert!(mounted(&host, &format!("session-{index}")).is_some());
            }
            show(&mut host, "activity.rs", "Session");
            visible(&host, "Set 41 min goal");
            show(&mut host, "tune.rs", "Tune");
            visible(&host, "25 min");
            show(&mut host, "compact.rs", "Goal");
            visible(&host, "25 min");
            show(&mut host, "lib.rs", "Pace");
            visible(&host, "OUTDOOR RUN");
            assert!(mounted(&host, "watch").is_some());
        }

        fn drawing<'a>(host: &'a Watch, id: &str) -> &'a [CanvasOp] {
            &host
                .app
                .world
                .get::<Canvas>(mounted(host, id).unwrap())
                .unwrap()
                .ops
        }

        #[test]
        fn compact_run_shows_the_live_metrics_and_moves_the_marker_with_the_goal() {
            let mut host = watch();
            show(&mut host, "lib.rs", "Pace Mini");
            for _ in 0..14 {
                host.step_frame_ms(50);
            }
            for text in ["OUTDOOR RUN", "18:42", "3.36 km", "139", "25m"] {
                visible(&host, text);
            }
            assert!(
                drawing(&host, "trace").is_empty(),
                "hidden waveform was drawn"
            );
            let marker = drawing(&host, "dial").last().cloned().unwrap();
            edit_field(&mut host, "Pace", "goal", "54");
            host.step_frame_ms(16);
            visible(&host, "54m");
            assert_ne!(drawing(&host, "dial").last(), Some(&marker));

            host.app.resize(296, 404);
            for _ in 0..3 {
                host.step_frame_ms(16);
            }
            assert!(!drawing(&host, "trace").is_empty());
        }

        #[test]
        fn round_watch_keeps_controls_inside_the_bezel() {
            let mut host = watch();
            host.app.resize(240, 240);
            settle(&mut host);
            let check = |host: &Watch, id: &str, radius| {
                let entity = mounted(host, id).unwrap();
                let rect = host
                    .app
                    .world
                    .get::<mirui::ui::ComputedRect>(entity)
                    .unwrap()
                    .0;
                // The farthest point of a rounded corner is one radius
                // farther from the screen centre than the corner centre.
                let r = Fixed::from_int(radius);
                let edge = Fixed::from_int(120);
                let x = (rect.x + rect.w / 2 - edge).abs() + rect.w / 2 - r;
                let y = (rect.y + rect.h / 2 - edge).abs() + rect.h / 2 - r;
                assert!(x * x + y * y <= (edge - r) * (edge - r), "{id} {rect:?}");
            };
            for moving in [false, true] {
                check(&host, "action", if moving { 9 } else { 15 });
                check(&host, "tune", 15);
                tap_control(&mut host, "action");
            }
            tap_control(&mut host, "history");
            tap_control(&mut host, "session-1");
            check(&host, "use", 18);
            tap_control(&mut host, "use");
            tap_control(&mut host, "tune");
            check(&host, "save", 13);
        }

        #[test]
        fn board_and_round_watch_resize_without_displacing_the_clock_or_controls() {
            use mirui::ui::ComputedRect;
            let mut host = watch();
            let mut previous = None::<[Fixed; 2]>;
            let mut peak = Fixed::ZERO;
            let mut middle = Fixed::ZERO;
            for edge in (128..=240).chain((128..240).rev()) {
                host.app.resize(edge, edge);
                host.step_frame_ms(16);
                let positions = ["elapsed", "action"].map(|id| {
                    let entity = mounted(&host, id).unwrap();
                    host.app.world.get::<ComputedRect>(entity).unwrap().0.y
                });
                if let Some(last) = previous {
                    for (before, after) in last.into_iter().zip(positions) {
                        assert!(
                            (after - before).abs() <= Fixed::from_int(3),
                            "{edge}px: {before:?} to {after:?}"
                        );
                    }
                }
                previous = Some(positions);

                // Canvas systems see the completed layout on the following frame.
                if matches!(edge, 128 | 200 | 240) {
                    host.step_frame_ms(16);
                    let amplitude = drawing(&host, "trace")
                        .iter()
                        .filter_map(|op| match op {
                            CanvasOp::Line { y1, y2, .. } => Some(*y2 - *y1),
                            _ => None,
                        })
                        .max()
                        .unwrap_or(Fixed::ZERO);
                    match edge {
                        128 => assert_eq!(amplitude, Fixed::ZERO),
                        240 => peak = amplitude,
                        _ if peak == Fixed::ZERO => middle = amplitude,
                        _ => assert_eq!(amplitude, middle),
                    }
                }
            }
            assert!(Fixed::ZERO < middle && middle < peak);
            visible(&host, "18:42");
        }

        #[test]
        fn compact_dial_tracks_the_available_space_even_when_paused() {
            let mut host = watch();
            show(&mut host, "lib.rs", "Pace Mini");
            for (w, h) in [
                (128, 128),
                (296, 404),
                (240, 240),
                (120, 120),
                (96, 96),
                (228, 72),
                (64, 64),
                (128, 128),
            ] {
                host.app.resize(w, h);
                for _ in 0..15 {
                    host.step_frame_ms(50);
                }
                let dial = mounted(&host, "dial").expect("compact run needs its dial");
                let rect = host
                    .app
                    .world
                    .get::<mirui::ui::ComputedRect>(dial)
                    .unwrap()
                    .0;
                let (cx, cy) = (rect.w / 2, rect.h / 2);
                let radius = cx.min(cy);
                let ops = drawing(&host, "dial");
                let Some(CanvasOp::FillCircle {
                    cx: x, cy: y, r, ..
                }) = ops.last()
                else {
                    panic!("missing goal marker at {w} × {h}");
                };
                assert!(*r > 0 && *x >= *r && *x + *r <= rect.w && *y >= *r && *y + *r <= rect.h);
                let mut ticks = 0;
                for op in ops {
                    if let CanvasOp::Line { x2, y2, .. } = op {
                        let dx = *x2 - cx;
                        let dy = *y2 - cy;
                        if h < 96 {
                            assert!(dy <= 0, "tick enters the controls at {w} × {h}");
                        }
                        let distance_squared = dx * dx + dy * dy;
                        assert!(
                            distance_squared <= radius * radius
                                && distance_squared >= radius * radius * 3 / 4,
                            "stale dial at {w} × {h}: {rect:?} {op:?}"
                        );
                        ticks += 1;
                    }
                }
                assert_eq!(ticks, 36);
            }
        }

        #[test]
        fn instruments_follow_the_run_and_settle() {
            fn beat(host: &Watch) -> Fixed {
                host.app
                    .world
                    .get::<WidgetTransform>(mounted(host, "heart").unwrap())
                    .unwrap()
                    .0
                    .m00
            }

            let mut host = watch();
            host.step_frame_ms(100);
            let early = drawing(&host, "dial").to_vec();
            assert!(matches!(early.last(), Some(CanvasOp::FillCircle { .. })));
            for _ in 0..12 {
                host.step_frame_ms(50);
            }
            let dial = drawing(&host, "dial");
            assert_ne!(early, dial);
            assert_eq!(
                early.last(),
                dial.last(),
                "the actual goal marker moved during the sweep"
            );

            tap(&mut host, 110, 380);
            let running = drawing(&host, "trace").to_vec();
            let pulse = beat(&host);
            host.step_frame_ms(100);
            assert_ne!(running, drawing(&host, "trace"));
            assert_ne!(pulse, beat(&host));
            tap(&mut host, 110, 380);
            let frozen = drawing(&host, "trace").to_vec();
            for _ in 0..12 {
                host.step_frame_ms(50);
            }
            assert_eq!(frozen, drawing(&host, "trace"));
            assert_eq!(beat(&host), Fixed::ONE);

            navigate(&mut host, 276, 47, "run", "sessions", false);
            navigate(&mut host, 160, 188, "sessions", "chart", false);
            let partial = drawing(&host, "chart").to_vec();
            assert_eq!(partial.len(), 30);
            for _ in 0..10 {
                host.step_frame_ms(50);
            }
            let full = drawing(&host, "chart").to_vec();
            assert_ne!(partial, full);
            host.step_frame_ms(50);
            assert_eq!(full, drawing(&host, "chart"));
        }

        fn action_size(host: &Watch) -> (Fixed, Fixed) {
            use mirui::ui::ComputedRect;
            let world = &host.app.world;
            let action = mounted(host, "action").unwrap();
            let width = world.get::<ComputedRect>(action).unwrap().0.w;
            let scale = world
                .get::<WidgetTransform>(action)
                .map_or(Fixed::ONE, |pose| pose.0.m00);
            (width, scale)
        }

        fn page_offset(host: &Watch, id: &str) -> (Fixed, Fixed) {
            use mirui::ui::Parent;
            let world = &host.app.world;
            let mut node = mounted(host, id).unwrap_or_else(|| panic!("missing {id}"));
            let mut offset = (Fixed::ZERO, Fixed::ZERO);
            loop {
                if let Some(pose) = world.get::<WidgetTransform>(node) {
                    offset.0 += pose.0.tx;
                    offset.1 += pose.0.ty;
                }
                let Some(parent) = world.get::<Parent>(node) else {
                    return offset;
                };
                node = parent.0;
            }
        }

        fn navigate(host: &mut Watch, x: i32, y: i32, from: &str, to: &str, back: bool) {
            tap(host, x, y);
            host.step_frame_ms(48);
            let (outgoing, _) = page_offset(host, from);
            let (incoming, _) = page_offset(host, to);
            assert_eq!(outgoing > Fixed::ZERO, back, "{from} -> {to}");
            assert_eq!(incoming < Fixed::ZERO, back, "{from} -> {to}");
            for _ in 0..16 {
                host.step_frame_ms(16);
            }
            assert!(
                mounted(host, from).is_none(),
                "old page {from} was retained"
            );
            assert!(mounted(host, to).is_some());
        }

        fn compact_change(host: &mut Watch, x: i32, from: &str, to: &str, back: bool) {
            tap(host, x, 108);
            assert!(
                mounted(host, from).is_none(),
                "old page {from} was retained"
            );
            let (_, dy) = page_offset(host, to);
            assert!(
                if back {
                    dy < Fixed::ZERO
                } else {
                    dy > Fixed::ZERO
                },
                "{to} {dy:?}"
            );
            settle(host);
            assert_eq!(page_offset(host, to).1, Fixed::ZERO);
        }

        #[test]
        fn runs_a_session_and_shares_the_goal_with_the_small_watch() {
            let mut host = watch();
            visible(&host, "18:42");
            let (wide, _) = action_size(&host);
            let (kind, id, x, y) = (PointerKind::Touch, 0, 110.into(), 380.into());
            host.app.send_input(InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id,
                x,
                y,
            });
            for _ in 0..6 {
                host.step_frame_ms(16);
            }
            let (width, scale) = action_size(&host);
            assert_eq!(width, wide);
            assert!(scale < Fixed::ONE);
            host.app
                .send_input(InputEvent::PointerCancel { kind, id, x, y });
            for _ in 0..25 {
                host.step_frame_ms(16);
            }
            assert_eq!(action_size(&host), (wide, Fixed::ONE));
            visible(&host, "Resume");
            tap(&mut host, 110, 380);
            visible(&host, "Pause");
            let (intermediate, _) = action_size(&host);
            for _ in 0..20 {
                host.step_frame_ms(50);
            }
            visible(&host, "18:43");
            let (narrow, _) = action_size(&host);
            assert!(narrow < intermediate && intermediate < wide);
            tap(&mut host, 110, 380);
            for _ in 0..25 {
                host.step_frame_ms(16);
            }
            assert_eq!(action_size(&host), (wide, Fixed::ONE));
            navigate(&mut host, 276, 47, "run", "sessions", false);
            visible(&host, "Hill repeats");
            navigate(&mut host, 160, 188, "sessions", "chart", false);
            navigate(&mut host, 48, 50, "chart", "sessions", true);
            navigate(&mut host, 160, 188, "sessions", "chart", false);
            visible(&host, "Set 41 min goal");
            navigate(&mut host, 150, 380, "chart", "run", true);
            navigate(&mut host, 270, 380, "run", "duration", false);
            visible(&host, "41 min");
            tap(&mut host, 280, 147);
            visible(&host, "46 min");
            tap(&mut host, 275, 300);
            visible(&host, "8:20 /km");
            navigate(&mut host, 145, 380, "duration", "run", true);
            visible(&host, "RECOVERY");
            show(&mut host, "lib.rs", "Pace Mini");
            visible(&host, "46m");
            visible(&host, "RECOVERY");
            visible(&host, "3.36 km");
            assert!(mounted(&host, "tune").is_some());
            assert!(mounted(&host, "goal").is_none());
            let (wide, _) = action_size(&host);
            tap(&mut host, 36, 108);
            let (intermediate, _) = action_size(&host);
            for _ in 0..25 {
                host.step_frame_ms(16);
            }
            let (narrow, _) = action_size(&host);
            assert!(narrow < intermediate && intermediate < wide);
            compact_change(&mut host, 96, "play", "goal", false);
            visible(&host, "46 min");
            compact_change(&mut host, 64, "goal", "play", true);
        }
    }

    #[test]
    fn preview_initializes_from_the_local_model_and_preserves_edits_on_reload() {
        let mut host = headless_host(156, 156, true).unwrap();
        let report = host.compile_and_reload(EXPLICIT_PREVIEW, BundleTheme::parse("minimal"), 0.0);
        assert!(report.ok, "{:?}", report.error);
        assert_eq!(report.previews.len(), 2);
        let values = collect_texts(&host.app.world, host.root);
        assert!(values.iter().any(|s| s == "7"), "{values:?}");
        assert!(host.select_preview(1));
        edit_field(&mut host, "LogLab", "value", "19");
        let changed = EXPLICIT_PREVIEW.replace("a + b", "a * b");
        let report = host.compile_and_reload(&changed, BundleTheme::parse("minimal"), 0.0);
        assert!(report.ok, "{:?}", report.error);
        assert_eq!(report.active_preview, Some(1));
        let values = collect_texts(&host.app.world, host.root);
        assert!(values.iter().any(|s| s == "19"), "{values:?}");

        let mut project = BTreeMap::from([("lib.rs".to_owned(), String::from("fn incomplete("))]);
        let report = host.run_project(&project, BundleTheme::Minimal, 0.0, true);
        assert!(!report.ok);
        assert_eq!(collect_texts(&host.app.world, host.root), values);
        project.insert("lib.rs".to_owned(), changed);
        for _ in 0..3 {
            let previous = host.active_module_id;
            let report = host.run_project(&project, BundleTheme::Minimal, 0.0, true);
            assert!(report.ok, "{:?}", report.error);
            assert!(!report.is_reload);
            assert_ne!(previous, host.active_module_id);
            assert_eq!(report.active_preview, Some(1));
            assert_eq!(collect_texts(&host.app.world, host.root), ["12"]);
        }
    }

    #[test]
    fn failing_rebuilt_arm_shows_the_fault_then_releases_it_on_recovery() {
        let mut host = headless_host(348, 436, true).unwrap();
        let src = EXPLICIT_PREVIEW.replace(
            r#"Text("{}", ${ state.value() }) on Tap { state.step(); }"#,
            r#"Column {
                match $ state.value() {
                    7 => { Text("ready") }
                    8 => { walk 0..1000 with i { View } }
                    count => {
                        walk 0..count with i { Text("row", id: "repeated") }
                    }
                }
            }"#,
        );
        let report = host.compile_and_reload(&src, BundleTheme::Minimal, 0.0);
        assert!(report.ok, "{:?}", report.error);
        assert_eq!(collect_texts(&host.app.world, host.root), ["ready"]);
        edit_field(&mut host, "LogLab", "value", "8");
        let fault = collect_texts(&host.app.world, host.root);
        assert!(
            fault.iter().any(|s| s.contains("fuel budget exhausted")),
            "{fault:?}"
        );
        edit_field(&mut host, "LogLab", "value", "2");
        let fault = collect_texts(&host.app.world, host.root);
        assert!(
            fault.iter().any(|s| s.contains("DuplicateWidgetId")),
            "{fault:?}"
        );
        assert!(!fault.iter().any(|s| s == "row"));
        edit_field(&mut host, "LogLab", "value", "1");
        assert_eq!(collect_texts(&host.app.world, host.root), ["row"]);
        edit_field(&mut host, "LogLab", "value", "7");
        assert_eq!(collect_texts(&host.app.world, host.root), ["ready"]);
    }

    #[test]
    fn preview_variants_live_model_xray_and_matrix_tiles_work_end_to_end() {
        let mut host = headless_host(440, 260, true).unwrap();
        let initial = host.initial_report().clone();
        assert_eq!(initial.previews.len(), 3);
        assert_eq!(initial.previews[0].name, "HUD · Default");
        assert!(initial.disasm.contains("hud_preview"));
        assert!(!initial.mirx_assets.is_empty());

        // API catalog generated from Mirui::description()
        let catalog = api_catalog_json();
        assert!(catalog.contains("\"Text\""));
        for (owner, event) in [
            ("Slider", "SliderValueChanged"),
            ("TextInput", "TextEditingChanged"),
            ("LazyList", "CreateCell"),
        ] {
            let entry = catalog
                .split_once(&format!("\"name\":\"{owner}\""))
                .unwrap()
                .1
                .split_once("]}")
                .unwrap()
                .0;
            assert!(entry.contains(event), "{owner} {entry}");
        }
        assert!(catalog.contains("\"ColorToken\""));
        assert!(catalog.contains("\"Primary\""));
        for icon in mirui::schema::icon::IconId::ALL {
            assert!(catalog.contains(icon.const_name()));
        }

        // Layout X-Ray JSON contains mounted widget ids & rects
        let layout = host.layout_tree_json();
        assert!(layout.contains("\"hud\""), "layout: {layout}");

        // Live Model state inspection & live field mutation (must notify reactive UI!)
        let state_before = host.model_state_json();
        assert!(state_before.contains("\"rpm\""), "state: {state_before}");
        assert!(state_before.contains("\"4800\""), "state: {state_before}");
        edit_field(&mut host, "Telemetry", "rpm", "7200");
        let state_after = host.model_state_json();
        assert!(state_after.contains("\"7200\""), "state: {state_after}");
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "7200"),
            "set_model_field must propagate reactively to live UI Text"
        );

        // Switching preview variant updates theme while preserving live rpm = 7200
        assert!(host.select_preview(2)); // Daylight · Light
        assert_eq!(host.app.theme().id().as_str(), "light");
        assert!(host.model_state_json().contains("\"7200\""));

        // Multi-variant matrix tile rendering produces valid RGBA8888 frames
        let (w, h, rgba) =
            render_preview_variant_rgba(host.last_mirx_bytes(), 1, host.app.theme().clone())
                .unwrap();
        assert_eq!((w, h), (240, 240));
        assert_eq!(rgba.len(), 240 * 240 * 4);

        // Live Theme ColorToken inspection, live override injection, custom token injection & reset
        let palette_before = host.active_theme_palette_json();
        assert!(palette_before.contains("\"Primary\""), "{palette_before}");
        assert!(host.set_theme_token("Primary", 255, 64, 128, 255));
        assert_eq!(
            host.app.theme().resolve(ColorToken::Primary),
            Color::rgba(255, 64, 128, 255)
        );
        let palette_over = host.active_theme_palette_json();
        assert!(palette_over.contains("\"#ff4080\""), "{palette_over}");
        assert!(palette_over.contains("\"overridden\":true"));
        assert!(host.set_theme_token("accent_glow", 0, 220, 180, 255));
        assert!(host.active_theme_palette_json().contains("\"accent_glow\""));
        assert!(host.reset_theme_tokens());
        assert_ne!(
            host.app.theme().resolve(ColorToken::Primary),
            Color::rgba(255, 64, 128, 255)
        );

        // Motion time controls: pause + single-frame +16ms step
        host.set_paused(true);
        host.set_time_scale(0.25);
        assert!(!host.step_frame_ms(16));
        let stats = host.frame_stats_json();
        assert!(stats.contains("\"paused\":true"));

        // Pure #[preview]-only module (without `panel`) compiles and mounts cleanly
        let preview_only = r#"
            use mirui::prelude::*;
            use mirui::ui::widgets::Text;

            #[preview(name = "Solo", size = (200, 120), theme = "dark")]
            pub fn solo_card() -> Entity {
                ui! { Column (id: "solo") { Text ("Solo Preview") } }
            }
        "#;
        let rep = host.compile_and_reload(preview_only, BundleTheme::Minimal, 1.0);
        assert!(rep.ok, "preview-only failed: {:?}", rep.error);
        assert_eq!(rep.previews.len(), 1);
        assert_eq!(rep.active_target, "playground::solo_card");
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "Solo Preview")
        );

        // Module without #[preview] (even with `#[compose(export)] pub fn panel`) is rejected
        let no_preview = r#"
            use mirui::prelude::*;
            use mirui::ui::widgets::Text;

            #[compose(export)]
            pub fn panel() -> Entity {
                ui! { Text ("No Preview") }
            }
        "#;
        let err_rep = host.compile_and_reload(no_preview, BundleTheme::Minimal, 1.0);
        assert!(!err_rep.ok);
        assert_eq!(err_rep.diagnostics[0].code, "PREVIEW");
    }

    #[test]
    fn multifile_flight_pid_compiles_assets_rs_and_per_file_previews() {
        use mirui::ui::widgets::Canvas;

        let mut host = headless_host(640, 420, true).unwrap();
        host.app.add_resource(MonoClock::manual(0));

        let files: BTreeMap<String, String> = presets::FLIGHT_PID_FILES
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let report = host.compile_and_reload_project(&files, BundleTheme::Flight, 0.0);
        assert!(
            report.ok,
            "multi-file flight_pid failed: {:?}\ndiags={:?}",
            report.error, report.diagnostics
        );

        // Generated `assets.rs` driven by `mirvm.toml` `[assets.ext.jet]`
        let assets_rs = report
            .assets_rs
            .as_deref()
            .expect("mirvm.toml should emit generated assets.rs");
        assert!(
            assets_rs.contains("pub const JET: &str = \"jet\";"),
            "unexpected assets.rs:\n{assets_rs}"
        );
        assert!(
            report
                .mirx_assets
                .iter()
                .any(|a| a.kind == "sprite-stack" && a.name == "jet"),
            "mirx_assets should include ext sprite-stack `jet`: {:?}",
            report.mirx_assets
        );

        // Verify all 7 SwiftUI-style per-file previews & exact `source_file` mapping
        let preview_pairs: Vec<(&str, &str)> = report
            .previews
            .iter()
            .map(|p| (p.source_file.as_str(), p.name.as_str()))
            .collect();
        assert_eq!(
            preview_pairs.len(),
            7,
            "expected 7 per-file previews across lib.rs / terrain.rs / scope.rs, got {preview_pairs:?}"
        );
        assert!(preview_pairs.contains(&("lib.rs", "GCS · Wide")));
        assert!(preview_pairs.contains(&("lib.rs", "Cockpit · Daylight")));
        assert!(preview_pairs.contains(&("lib.rs", "Handheld · Compact")));
        assert!(preview_pairs.contains(&("terrain.rs", "Canyon Chase")));
        assert!(preview_pairs.contains(&("terrain.rs", "Overhead Map")));
        assert!(preview_pairs.contains(&("scope.rs", "Roll Scope · Dark")));
        assert!(preview_pairs.contains(&("scope.rs", "Roll Scope · Light")));

        // Default preview mounts 1 StackViewport + 1 PID Canvas
        host.app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(100);
        host.app.step();
        assert_eq!(
            host.app
                .world
                .query::<mirui_sprite_stack::StackViewport>()
                .iter()
                .count(),
            1
        );
        let total_ops: usize = host
            .app
            .world
            .query::<Canvas>()
            .iter()
            .map(|(_, c)| c.ops.len())
            .sum();
        assert!(
            total_ops >= 15,
            "expected PID curve canvas ops >= 15, got {total_ops}"
        );

        // Switch to `terrain.rs` per-file preview (`Canyon Chase`) -> 0 ms preview swap, mounts StackViewport
        let chase_idx = report
            .previews
            .iter()
            .position(|p| p.source_file == "terrain.rs" && p.name == "Canyon Chase")
            .unwrap();
        assert!(host.select_preview(chase_idx));
        assert!(
            host.app.world.find_by_id("flight_viewport").is_some(),
            "Canyon Chase preview must mount #flight_viewport cleanly without IdMap collision"
        );
        host.app
            .world
            .resource_mut::<MonoClock>()
            .unwrap()
            .advance_ms(32);
        host.app.step();
        assert_eq!(
            host.app
                .world
                .query::<mirui_sprite_stack::StackViewport>()
                .iter()
                .count(),
            1
        );

        // Switch to `scope.rs` per-file preview (`Roll Scope · Light`) -> switches theme to light & mounts Canvas
        let scope_idx = report
            .previews
            .iter()
            .position(|p| p.source_file == "scope.rs" && p.name == "Roll Scope · Light")
            .unwrap();
        assert!(host.select_preview(scope_idx));
        assert_eq!(host.app.theme().id().as_str(), "light");
        let scope = host.app.world.find_by_id("pid_scope").unwrap();
        for (width, height) in [(320, 200), (64, 64), (228, 72), (128, 128), (640, 420)] {
            host.app.resize(width, height);
            for _ in 0..3 {
                host.step_frame_ms(16);
            }
            let ops = host.app.world.get::<Canvas>(scope).unwrap().ops.len();
            assert!(
                ops >= 15,
                "missing PID curve at {width}x{height}, got {ops} drawing commands"
            );
        }

        // Switch back to `lib.rs` full console (`GCS · Wide`) -> restores full dual-pane HUD cleanly
        let gcs_idx = report
            .previews
            .iter()
            .position(|p| p.source_file == "lib.rs" && p.name == "GCS · Wide")
            .unwrap();
        assert!(host.select_preview(gcs_idx));
        assert!(host.app.world.find_by_id("flight_deck").is_some());
        assert!(host.app.world.find_by_id("flight_viewport").is_some());
        assert!(host.app.world.find_by_id("pid_scope").is_some());

        for (w, h) in [(128, 128), (320, 260), (480, 160), (540, 320)] {
            host.app.resize(w, h);
            for _ in 0..3 {
                host.step_frame_ms(16);
            }
            let world = &host.app.world;
            for id in ["flight_viewport", "kp_slider", "kd_slider"] {
                let entity = world.find_by_id(id).unwrap();
                assert!(!mirui::ui::branch::is_hidden_in_tree(world, entity));
                let rect = world.get::<mirui::ui::ComputedRect>(entity).unwrap().0;
                assert!(
                    rect.w > 0
                        && rect.h > 0
                        && rect.x >= 0
                        && rect.y >= 0
                        && rect.x + rect.w <= i32::from(w)
                        && rect.y + rect.h <= i32::from(h),
                    "{id} at {w}x{h}: {rect:?}"
                );
            }
        }

        // Inspect built-in `assets/jet.mirx` dynamically via mirx::Reader (no hardcoded prose!)
        let inspected = host.inspect_project_asset_json("assets/jet.mirx");
        assert!(
            inspected.contains("\"valid\":true")
                && inspected.contains("\"detected_kind\":\"sprite-stack\"")
                && inspected.contains("\"tag\":\"SSTK\"")
                && inspected.contains("\"tag\":\"IMAGE\""),
            "expected dynamic .mirx chunk inspection, got: {inspected}"
        );
        let (pw, ph, rgba) = host
            .render_project_asset_preview("assets/jet.mirx")
            .expect("SpriteStack asset preview thumbnail");
        assert_eq!((pw, ph), (160, 120));
        assert_eq!(rgba.len(), 160 * 120 * 4);

        // Upload a custom binary asset path (`assets/wingman.mirx`) and reference it in mirvm.toml
        host.put_virtual_asset("assets/wingman.mirx", JET_MIRX.to_vec())
            .expect("put virtual asset");
        let mut custom_files = files.clone();
        custom_files.insert(
            "mirvm.toml".into(),
            files["mirvm.toml"].replace("assets/jet.mirx", "assets/wingman.mirx"),
        );
        let custom_rep = host.compile_and_reload_project(&custom_files, BundleTheme::Flight, 0.0);
        assert!(
            custom_rep.ok,
            "uploaded custom .mirx asset must bundle cleanly: {:?}",
            custom_rep.error
        );
        assert!(
            custom_rep
                .mirx_assets
                .iter()
                .any(|a| a.name == "jet" && a.detail.contains("assets/wingman.mirx")),
            "expected custom asset path in mirx_assets: {:?}",
            custom_rep.mirx_assets
        );
    }

    #[test]
    fn model_tree_json_and_edit_model_support_all_nested_types_and_collections() {
        const ALL_TYPES_SRC: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::{Text, TextDocument};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    Idle,
    Boost(i32),
}

#[model]
pub struct SubCfg {
    #[observe]
    pub label: String,
}

#[model]
impl SubCfg {
    pub fn new() -> Self {
        Self { label: String::from("sub") }
    }
}

#[model]
pub struct RowItem {
    #[observe]
    pub title: String,
}

#[model]
impl RowItem {
    pub fn new() -> Self {
        Self { title: String::from("row-0") }
    }
}

#[model(export)]
pub struct StudioState {
    #[observe]
    pub pilot: String,
    #[observe]
    pub tint: Color,
    #[observe]
    pub maybe_rpm: Option<i32>,
    #[observe]
    pub mode: Mode,
    #[observe]
    pub pos: Pair,
    #[observe]
    pub samples: Vec<i32>,
    pub notes: model!(owned TextDocument),
    pub sub: model!(owned SubCfg),
    pub rows: model!(owned ModelList<RowItem>),
    pub peers: model!(owned ModelMap<String, RowItem>),
    pub tags: model!(owned ModelSet<String>),
}

#[model]
impl StudioState {
    pub fn new() -> Self {
        let mut doc = TextDocument::new();
        let _ = doc.set_capacity(64);
        let _ = doc.set_text("hello");
        Self {
            pilot: String::from("Ada"),
            tint: Color::rgba(0x12, 0x34, 0x56, 0x80),
            maybe_rpm: None,
            mode: Mode::Idle,
            pos: Pair { x: 10, y: 20 },
            samples: vec![1, 2],
            notes: doc.into(),
            sub: SubCfg::new().into(),
            rows: ModelList::new().into(),
            peers: ModelMap::new().into(),
            tags: ModelSet::new().into(),
        }
    }
}

#[preview(name = "All", size = (240, 180), theme = "dark")]
pub fn preview_all(s: model!(StudioState)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL) {
            Text ("{}", ${ s.pilot().clone() })
            Text ("{},{}", ${ s.pos().x }, ${ s.pos().y })
            Text ("rows:{}", ${ s.rows().len() })
            Text ("tags:{}", ${ s.tags().len() })
        }
    }
}
"#;

        let mut host = headless_host(240, 180, true).unwrap();
        let rep = host.compile_and_reload(ALL_TYPES_SRC, BundleTheme::Minimal, 0.0);
        assert!(rep.ok, "compile error: {:?}", rep.error);

        let tree_before = host.model_tree_json();
        // Only root singleton `StudioState` appears at top level (no phantom `RowItem` card!)
        assert!(
            tree_before.contains("\"name\":\"StudioState\""),
            "{tree_before}"
        );
        assert!(
            !tree_before
                .contains("\"slot\":2,\"generation\":0,\"exported\":false,\"name\":\"RowItem\""),
            "item-only RowItem must not leak as a root node: {tree_before}"
        );
        // Color LE RGBA check: #12345680, NOT #80563412!
        assert!(
            tree_before.contains("\"hex8\":\"#12345680\""),
            "{tree_before}"
        );
        assert!(
            tree_before.contains("\"tag\":\"text_document\""),
            "{tree_before}"
        );

        let root_slot = host
            .app
            .inspect_models(host.active_module_id.unwrap())
            .into_iter()
            .find(|n| n.name == "StudioState")
            .unwrap()
            .slot
            .0;

        // 1. String edit updates live UI Text
        assert!(host.edit_model(root_slot, -1, "f:0", "string", "Grace Hopper"));
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "Grace Hopper")
        );

        // 2. Color edit (#ff4080cc)
        assert!(host.edit_model(root_slot, -1, "f:1", "color", "#ff4080cc"));

        // 3. Option None -> Some -> edit inner payload
        assert!(host.edit_model(root_slot, -1, "f:2", "option_some", "true"));
        assert!(host.edit_model(root_slot, -1, "f:2/opt", "signed", "6500"));

        // 4. Enum Idle -> Boost(0) -> edit payload
        assert!(host.edit_model(root_slot, -1, "f:3", "enum_variant", "1"));
        assert!(host.edit_model(root_slot, -1, "f:3/var:0", "signed", "99"));

        // 5. Nested struct field edit updates live UI Text
        assert!(host.edit_model(root_slot, -1, "f:4/s:1", "signed", "77"));
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "10,77")
        );

        // 6. Vec push / edit / remove
        assert!(host.edit_model(root_slot, -1, "f:5", "vec_push", ""));
        assert!(host.edit_model(root_slot, -1, "f:5/v:2", "signed", "42"));

        // 7. TextDocument live edit
        assert!(host.edit_model(root_slot, -1, "f:6", "string", "updated doc"));

        // 8. ModelList / ModelMap / ModelSet add & remove
        assert!(host.edit_model(root_slot, -1, "c:1", "col_push", ""));
        assert!(host.edit_model(root_slot, -1, "c:2", "col_push_key", "peer-a"));
        assert!(host.edit_model(root_slot, -1, "c:3", "col_push_key", "vip"));
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "rows:1")
        );
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "tags:1")
        );

        let tree_after = host.model_tree_json();
        assert!(tree_after.contains("\"Grace Hopper\""), "{tree_after}");
        assert!(tree_after.contains("\"#ff4080cc\""), "{tree_after}");
        assert!(tree_after.contains("\"6500\""), "{tree_after}");
        assert!(
            tree_after.contains("\"variant_name\":\"Boost\""),
            "{tree_after}"
        );
        assert!(tree_after.contains("\"updated doc\""), "{tree_after}");
        assert!(tree_after.contains("\"peer-a\""), "{tree_after}");
        assert!(tree_after.contains("\"vip\""), "{tree_after}");

        // Remove list item 0
        assert!(host.edit_model(root_slot, -1, "c:1", "col_remove_idx", "0"));
        assert!(
            collect_texts(&host.app.world, host.root)
                .iter()
                .any(|t| t == "rows:0")
        );
    }

    #[test]
    fn restart_project_isolates_theme_catalog_and_active_theme_across_projects() {
        let mut host = headless_host(360, 260, true).expect("boot host");

        // 1. Switch into Nearby Handheld: its system registers and activates `forest`.
        let nearby_files = BTreeMap::from([(String::from("lib.rs"), presets::NEARBY.to_owned())]);
        let r_nearby = host.restart_project(&nearby_files, BundleTheme::Nearby, 0.0);
        assert!(r_nearby.ok, "nearby failed: {:?}", r_nearby.error);
        assert_eq!(host.app.theme().id().as_str(), "forest");
        assert!(host.app.themes().get("forest").is_some());

        // Inject a custom token override on top of Nearby to verify overrides also clear.
        assert!(host.set_theme_token("Primary", 255, 0, 128, 255));
        assert!(
            host.active_theme_palette_json()
                .contains("\"overridden\":true")
        );

        // 2. Switch to Chimes (whose #[preview] omits `theme = ...`) with studio dark = true.
        //    Nearby's `theme_nearby` system must NOT fire and re-apply `forest`,
        //    `ThemeCatalog` must drop `forest`, and `token_overrides` must be cleared.
        host.prepare_project_switch(true);
        let chimes_files = BTreeMap::from([(String::from("lib.rs"), presets::CHIMES.to_owned())]);
        let r_chimes = host.restart_project(&chimes_files, BundleTheme::Minimal, 0.0);
        assert!(r_chimes.ok, "chimes failed: {:?}", r_chimes.error);
        assert_eq!(host.app.theme().id().as_str(), "dark");
        assert_eq!(
            host.app.theme().resolve(ColorToken::Surface),
            palette::studio(true).resolve(ColorToken::Surface)
        );
        assert!(
            host.app.themes().get("forest").is_none(),
            "stale custom theme from previous project must be evicted from ThemeCatalog"
        );
        assert_eq!(host.app.themes().len(), 2);
        let pal_chimes = host.active_theme_palette_json();
        assert!(!pal_chimes.contains("\"forest\""), "{pal_chimes}");
        assert!(!pal_chimes.contains("\"overridden\":true"), "{pal_chimes}");

        // 3. Switch to Telemetry HUD and select Daylight · Light (preview index 2).
        host.prepare_project_switch(true);
        let tele_files =
            BTreeMap::from([(String::from("lib.rs"), presets::TELEMETRY_HUD.to_owned())]);
        let r_tele = host.restart_project(&tele_files, BundleTheme::Telemetry, 0.0);
        assert!(r_tele.ok, "telemetry failed: {:?}", r_tele.error);
        assert!(host.select_preview(2));
        assert_eq!(host.app.theme().id().as_str(), "light");

        // 4. Switch to Chimes again with studio dark = true: must NOT inherit Telemetry's Light
        //    theme or active preview index 2.
        host.prepare_project_switch(true);
        let r_chimes_2 = host.restart_project(&chimes_files, BundleTheme::Minimal, 0.0);
        assert!(r_chimes_2.ok, "chimes 2 failed: {:?}", r_chimes_2.error);
        assert_eq!(r_chimes_2.active_preview, Some(0));
        assert_eq!(host.app.theme().id().as_str(), "dark");

        // 5. Switch to Chimes with studio dark = false (Light Studio polarity):
        //    preview without explicit `theme` must follow studio light polarity.
        host.prepare_project_switch(false);
        let r_chimes_light = host.restart_project(&chimes_files, BundleTheme::Minimal, 0.0);
        assert!(r_chimes_light.ok);
        assert_eq!(host.app.theme().id().as_str(), "light");
        assert_eq!(
            host.app.theme().resolve(ColorToken::Surface),
            palette::studio(false).resolve(ColorToken::Surface)
        );

        // 6. Switch from Light Chimes to Glass & 3D Theme (preview 0 declares `theme = "dark"`):
        //    explicit preview theme must win over studio light polarity.
        host.prepare_project_switch(false);
        let glass_files =
            BTreeMap::from([(String::from("lib.rs"), presets::GLASS_THEME.to_owned())]);
        let r_glass = host.restart_project(&glass_files, BundleTheme::Minimal, 0.0);
        assert!(r_glass.ok, "glass failed: {:?}", r_glass.error);
        assert_eq!(host.app.theme().id().as_str(), "dark");
    }
}
