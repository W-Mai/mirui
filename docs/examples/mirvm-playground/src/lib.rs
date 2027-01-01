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
    BundleAudio, BundleFont, BundleFrames, BundleImage, BundleVector, CapabilityMask, MirvmAppExt,
    ModelSlotId, Module, ModuleId, ModulePackage, ModuleResourcesPlugin, VmRuntime, mount,
};

use mirui::app::plugins::AudioPlugin;
use mirui::audio::{AudioBank, SilentAudioSink};

static TONE_BANK: AudioBank = AudioBank::new(&[]);

pub mod bakers;
mod model_json;
mod palette;
mod preflight;
pub use preflight::check_device_json;
pub mod presets;
pub mod project;
#[cfg(any(target_arch = "wasm32", test))]
mod sw_present;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
mod web_backend;

pub(crate) fn playground_compiler() -> Compiler {
    playground_compiler_with_extensions(&[])
}

pub(crate) fn playground_compiler_with_extensions(
    extensions: &[&'static mirui::api::ApiDescription],
) -> Compiler {
    let mut compiler = Compiler::new()
        .with_module_name("playground")
        .with_api(SpriteStackApi::description());
    for &ext in extensions {
        compiler = compiler.with_api(ext);
    }
    compiler
}

const MAX_CACHED_EXT_APIS: usize = 32;

struct CachedExtApi {
    namespace: String,
    version: u32,
    fingerprint: u64,
    desc: &'static mirui::api::ApiDescription,
}

thread_local! {
    static EXT_API_CACHE: RefCell<Vec<CachedExtApi>> = const { RefCell::new(Vec::new()) };
}

fn peek_mrapi_identity(bytes: &[u8]) -> Option<(&str, u32, u64)> {
    if bytes.len() < 8 + 2 + 4 || &bytes[..8] != b"MIRUIAPI" {
        return None;
    }
    let fmt_ver = u16::from_le_bytes([bytes[8], bytes[9]]);
    if fmt_ver != mirui::api::API_FORMAT_VERSION {
        return None;
    }
    let mut at = 10usize;
    let take_str = |at: &mut usize| -> Option<&str> {
        let len_end = at.checked_add(4)?;
        let len = u32::from_le_bytes(bytes.get(*at..len_end)?.try_into().ok()?) as usize;
        let str_end = len_end.checked_add(len)?;
        let s = core::str::from_utf8(bytes.get(len_end..str_end)?).ok()?;
        *at = str_end;
        Some(s)
    };
    let namespace = take_str(&mut at)?;
    let _mount = take_str(&mut at)?;
    let ver_end = at.checked_add(4)?;
    let version = u32::from_le_bytes(bytes.get(at..ver_end)?.try_into().ok()?);
    let fp_end = ver_end.checked_add(8)?;
    let fingerprint = u64::from_le_bytes(bytes.get(ver_end..fp_end)?.try_into().ok()?);
    Some((namespace, version, fingerprint))
}

/// Decode a `.mrapi` byte buffer with strict limits and `(namespace, version, fingerprint)`
/// deduplication so repeated reloads, project switches, and drags never grow WASM heap.
pub fn decode_extension_cached(
    bytes: &[u8],
) -> Result<&'static mirui::api::ApiDescription, String> {
    let identity = peek_mrapi_identity(bytes);
    if let Some((ns, ver, fp)) = identity {
        let hit = EXT_API_CACHE.with(|cache| {
            cache
                .borrow()
                .iter()
                .find(|entry| {
                    entry.namespace == ns && entry.version == ver && entry.fingerprint == fp
                })
                .map(|entry| entry.desc)
        });
        if let Some(desc) = hit {
            // Confirm exact byte equivalence so a forged header can never bypass validation.
            if mirui::api::wire::encode(desc) == bytes {
                return Ok(desc);
            }
        }
    }
    let count = EXT_API_CACHE.with(|cache| cache.borrow().len());
    if count >= MAX_CACHED_EXT_APIS {
        return Err(format!(
            "extension cache limit reached ({MAX_CACHED_EXT_APIS} distinct `.mrapi` descriptions)"
        ));
    }
    let desc = mirui::api::wire::decode_checked(bytes, mirui::api::wire::DecodeLimits::EXTENSION)
        .map_err(|err| format!("invalid `.mrapi` extension: {err:?}"))?;
    EXT_API_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if !cache.iter().any(|e| {
            e.namespace == desc.namespace
                && e.version == desc.version
                && e.fingerprint == desc.fingerprint
        }) {
            cache.push(CachedExtApi {
                namespace: desc.namespace.to_owned(),
                version: desc.version,
                fingerprint: desc.fingerprint,
                desc,
            });
        }
    });
    Ok(desc)
}

pub fn inspect_extension_api_json(bytes: &[u8]) -> String {
    match decode_extension_cached(bytes) {
        Ok(desc) => format_extension_summary_json(desc, bytes.len()),
        Err(err) => {
            let mut out = String::from("{\"valid\":false,\"error\":");
            push_json_str(&mut out, &err);
            let _ = write!(out, ",\"bytes\":{}}}", bytes.len());
            out
        }
    }
}

fn format_ty_ref(ty: &mirui::api::TyRef, current_ns: &str) -> String {
    use mirui::api::TyRef;
    match ty {
        TyRef::Unit => String::from("()"),
        TyRef::Bool => String::from("bool"),
        TyRef::Char => String::from("char"),
        TyRef::I8 => String::from("i8"),
        TyRef::I16 => String::from("i16"),
        TyRef::I32 => String::from("i32"),
        TyRef::I64 => String::from("i64"),
        TyRef::Isize => String::from("isize"),
        TyRef::U8 => String::from("u8"),
        TyRef::U16 => String::from("u16"),
        TyRef::U32 => String::from("u32"),
        TyRef::U64 => String::from("u64"),
        TyRef::Usize => String::from("usize"),
        TyRef::F32 => String::from("f32"),
        TyRef::F64 => String::from("f64"),
        TyRef::Str => String::from("&str"),
        TyRef::String => String::from("String"),
        TyRef::Named(path) => {
            let mut s = if path.namespace.is_empty()
                || path.namespace == current_ns
                || path.namespace == "mirui"
            {
                path.name.to_owned()
            } else {
                format!("{}::{}", path.namespace, path.name)
            };
            if !path.args.is_empty() {
                s.push('<');
                for (i, a) in path.args.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    s.push_str(&format_ty_ref(a, current_ns));
                }
                s.push('>');
            }
            s
        }
        TyRef::Option(inner) => format!("Option<{}>", format_ty_ref(inner, current_ns)),
        TyRef::Result(ok, err) => format!(
            "Result<{}, {}>",
            format_ty_ref(ok, current_ns),
            format_ty_ref(err, current_ns)
        ),
        TyRef::Tuple(items) => {
            let mut s = String::from("(");
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&format_ty_ref(it, current_ns));
            }
            if items.len() == 1 {
                s.push(',');
            }
            s.push(')');
            s
        }
        TyRef::Array(inner, n) => format!("[{}; {n}]", format_ty_ref(inner, current_ns)),
        TyRef::Slice(inner) => format!("[{}]", format_ty_ref(inner, current_ns)),
        TyRef::Ref(inner) => format!("&{}", format_ty_ref(inner, current_ns)),
        TyRef::RefMut(inner) => format!("&mut {}", format_ty_ref(inner, current_ns)),
        TyRef::Vec(inner) => format!("Vec<{}>", format_ty_ref(inner, current_ns)),
        TyRef::BoundedVec(inner, n) => {
            format!("BoundedVec<{}, {n}>", format_ty_ref(inner, current_ns))
        }
        TyRef::FnPtr(args, ret) => {
            let mut s = String::from("fn(");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&format_ty_ref(a, current_ns));
            }
            s.push(')');
            if !matches!(ret, TyRef::Unit) {
                s.push_str(" -> ");
                s.push_str(&format_ty_ref(ret, current_ns));
            }
            s
        }
        TyRef::Closure(args, ret) => {
            let mut s = String::from("impl FnMut(");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&format_ty_ref(a, current_ns));
            }
            s.push(')');
            if !matches!(ret, TyRef::Unit) {
                s.push_str(" -> ");
                s.push_str(&format_ty_ref(ret, current_ns));
            }
            s
        }
        TyRef::Generic(idx) | TyRef::Param(idx) => format!("T{idx}"),
        TyRef::Into(inner) => format!("impl Into<{}>", format_ty_ref(inner, current_ns)),
        TyRef::IntoIter(inner) => {
            format!(
                "impl IntoIterator<Item = {}>",
                format_ty_ref(inner, current_ns)
            )
        }
        TyRef::Cow(inner) => format!("Cow<'static, [{}]>", format_ty_ref(inner, current_ns)),
    }
}

fn format_fn_signature(f: &mirui::api::FnDesc, current_ns: &str) -> String {
    let mut sig = String::from("fn ");
    sig.push_str(f.name);
    sig.push('(');
    let mut need_comma = false;
    match f.receiver {
        mirui::api::Receiver::None => {}
        mirui::api::Receiver::Value => {
            sig.push_str("self");
            need_comma = true;
        }
        mirui::api::Receiver::Ref => {
            sig.push_str("&self");
            need_comma = true;
        }
        mirui::api::Receiver::RefMut => {
            sig.push_str("&mut self");
            need_comma = true;
        }
    }
    for p in f.params {
        if need_comma {
            sig.push_str(", ");
        }
        need_comma = true;
        if !p.name.is_empty() {
            sig.push_str(p.name);
            sig.push_str(": ");
        }
        sig.push_str(&format_ty_ref(&p.ty, current_ns));
    }
    sig.push(')');
    if !matches!(f.ret, mirui::api::TyRef::Unit) {
        sig.push_str(" -> ");
        sig.push_str(&format_ty_ref(&f.ret, current_ns));
    }
    sig
}

fn format_extension_summary_json(desc: &mirui::api::ApiDescription, byte_len: usize) -> String {
    let ns = desc.namespace;
    let mut out = String::with_capacity(1024);
    out.push_str("{\"valid\":true,\"error\":null,\"namespace\":");
    push_json_str(&mut out, ns);
    out.push_str(",\"mount\":");
    push_json_str(&mut out, desc.mount);
    let _ = write!(
        out,
        ",\"version\":{},\"fingerprint\":\"0x{:016x}\",\"bytes\":{},\"callable_count\":{},\"models\":[",
        desc.version,
        desc.fingerprint,
        byte_len,
        desc.callable_count()
    );
    for (i, m) in desc.models.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, m.name);
        let _ = write!(
            out,
            ",\"singleton\":{},\"fields\":{},\"methods\":{},\"field_list\":[",
            m.is_host_singleton(),
            m.fields.len(),
            m.methods.len()
        );
        for (fi, f) in m.fields.iter().enumerate() {
            if fi > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_str(&mut out, f.name);
            out.push_str(",\"ty\":");
            push_json_str(&mut out, &format_ty_ref(&f.ty, ns));
            let _ = write!(
                out,
                ",\"observed\":{},\"owned_child\":{}}}",
                f.flags.contains(mirui::api::FieldFlags::OBSERVED),
                f.flags.contains(mirui::api::FieldFlags::OWNED_CHILD)
            );
        }
        out.push_str("],\"method_list\":[");
        for (mi, method) in m.methods.iter().enumerate() {
            if mi > 0 {
                out.push(',');
            }
            let sig = format_fn_signature(method, ns);
            out.push_str("{\"name\":");
            push_json_str(&mut out, method.name);
            out.push_str(",\"signature\":");
            push_json_str(&mut out, &sig);
            let _ = write!(
                out,
                ",\"mutates\":{}}}",
                matches!(method.receiver, mirui::api::Receiver::RefMut)
            );
        }
        out.push_str("]}");
    }

    out.push_str("],\"types\":[");
    for (i, t) in desc.types.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, t.name);
        match t.kind {
            mirui::api::TypeKind::Enum { variants } => {
                out.push_str(",\"kind\":\"enum\",\"variants\":[");
                for (vi, v) in variants.iter().enumerate() {
                    if vi > 0 {
                        out.push(',');
                    }
                    let mut label = String::from(v.name);
                    if !v.fields.is_empty() {
                        match v.shape {
                            mirui::api::Shape::Tuple => {
                                label.push('(');
                                for (fi, f) in v.fields.iter().enumerate() {
                                    if fi > 0 {
                                        label.push_str(", ");
                                    }
                                    label.push_str(&format_ty_ref(&f.ty, ns));
                                }
                                label.push(')');
                            }
                            mirui::api::Shape::Named => {
                                label.push_str(" { ");
                                for (fi, f) in v.fields.iter().enumerate() {
                                    if fi > 0 {
                                        label.push_str(", ");
                                    }
                                    label.push_str(f.name);
                                    label.push_str(": ");
                                    label.push_str(&format_ty_ref(&f.ty, ns));
                                }
                                label.push_str(" }");
                            }
                            mirui::api::Shape::Unit => {}
                        }
                    }
                    push_json_str(&mut out, &label);
                }
                out.push(']');
            }
            mirui::api::TypeKind::Struct { fields, .. }
            | mirui::api::TypeKind::Packed { fields, .. } => {
                out.push_str(",\"kind\":\"struct\",\"fields\":[");
                for (fi, f) in fields.iter().enumerate() {
                    if fi > 0 {
                        out.push(',');
                    }
                    out.push_str("{\"name\":");
                    push_json_str(&mut out, f.name);
                    out.push_str(",\"ty\":");
                    push_json_str(&mut out, &format_ty_ref(&f.ty, ns));
                    out.push('}');
                }
                out.push(']');
            }
            mirui::api::TypeKind::Opaque { .. } => {
                out.push_str(",\"kind\":\"opaque\"");
            }
        }
        out.push('}');
    }

    out.push_str("],\"widgets\":[");
    for (i, w) in desc.widgets.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, w.name);
    }
    out.push_str("],\"widget_list\":[");
    for (i, w) in desc.widgets.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, w.name);
        out.push_str(",\"props\":[");
        for (pi, p) in w.props.iter().enumerate() {
            if pi > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_str(&mut out, p.name);
            out.push_str(",\"ty\":");
            push_json_str(&mut out, &format_ty_ref(&p.ty, ns));
            let _ = write!(out, ",\"reactive\":{}}}", p.reactive);
        }
        out.push_str("]}");
    }

    out.push_str("],\"events\":[");
    for (i, e) in desc.events.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(&mut out, e.name);
    }
    out.push_str("],\"event_list\":[");
    for (i, e) in desc.events.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"name\":");
        push_json_str(&mut out, e.name);
        out.push_str(",\"payload\":");
        push_json_str(&mut out, &format_ty_ref(&e.payload, ns));
        let _ = write!(out, ",\"emittable\":{}}}", e.emittable);
    }

    out.push_str("],\"composes\":[");
    for (i, c) in desc.composes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let mut sig = format!("fn {}(", c.name);
        for (pi, p) in c.params.iter().enumerate() {
            if pi > 0 {
                sig.push_str(", ");
            }
            if !p.name.is_empty() {
                sig.push_str(p.name);
                sig.push_str(": ");
            }
            sig.push_str(&format_ty_ref(&p.ty, ns));
        }
        sig.push_str(") -> Entity");
        out.push_str("{\"name\":");
        push_json_str(&mut out, c.name);
        out.push_str(",\"signature\":");
        push_json_str(&mut out, &sig);
        out.push('}');
    }

    let fn_count: usize = desc.modules.iter().map(|m| m.fns.len()).sum();
    let _ = write!(out, "],\"functions\":{fn_count},\"function_list\":[");
    let mut first_fn = true;
    for m in desc.modules {
        for f in m.fns {
            if !first_fn {
                out.push(',');
            }
            first_fn = false;
            out.push_str("{\"path\":");
            push_json_str(&mut out, m.path);
            out.push_str(",\"name\":");
            push_json_str(&mut out, f.name);
            out.push_str(",\"signature\":");
            push_json_str(&mut out, &format_fn_signature(f, ns));
            out.push('}');
        }
    }
    out.push_str("],\"consts\":[");
    let mut first_const = true;
    for m in desc.modules {
        for c in m.consts {
            if !first_const {
                out.push(',');
            }
            first_const = false;
            out.push_str("{\"path\":");
            push_json_str(&mut out, m.path);
            out.push_str(",\"name\":");
            push_json_str(&mut out, c.name);
            out.push_str(",\"ty\":");
            push_json_str(&mut out, &format_ty_ref(&c.ty, ns));
            out.push('}');
        }
    }
    out.push_str("]}");
    out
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
            .config(AppConfig::default().offscreen_pool_budget(2 * 1024 * 1024))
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

/// Encode packed RGBA8888 pixels into a canonical `ChunkType::IMAGE` `.mirx` container
/// using the requested target [`mirx::image::ColorFormat`].
pub fn encode_image_mirx_bytes(
    rgba: &[u8],
    width: u32,
    height: u32,
    format_name: &str,
) -> Result<Vec<u8>, String> {
    use mirx::document::EncodeOptions;
    use mirx::image::{ColorFormat, FlatImageAsset};
    use std::borrow::Cow;

    if width == 0 || height == 0 || width > 2048 || height > 2048 {
        return Err(format!(
            "image dimensions {width}x{height} out of bounds (1..=2048)"
        ));
    }
    let pixel_count = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .ok_or_else(|| String::from("image pixel count overflow"))?;
    let expected_rgba = pixel_count
        .checked_mul(4)
        .ok_or_else(|| String::from("image RGBA byte length overflow"))?;
    if rgba.len() != expected_rgba {
        return Err(format!(
            "RGBA byte length mismatch: expected {expected_rgba}, got {}",
            rgba.len()
        ));
    }

    let format = match format_name.trim().to_ascii_lowercase().as_str() {
        "rgba8888" | "rgba" | "web" | "" => ColorFormat::RGBA8888,
        "bgra8888" | "bgra" => ColorFormat::BGRA8888,
        "rgb888" | "rgb" => ColorFormat::RGB888,
        "rgb565" => ColorFormat::RGB565,
        "rgb565_swapped" | "rgb565-swapped" | "rgb565be" => ColorFormat::RGB565Swapped,
        other => {
            return Err(format!(
                "unsupported image format `{other}` (expected rgba8888|bgra8888|rgb888|rgb565|rgb565_swapped)"
            ));
        }
    };

    // Preserve alpha automatically when encoding to an opaque format would destroy transparency.
    let has_alpha = rgba.chunks_exact(4).any(|px| px[3] != 255);
    let effective_format = if has_alpha
        && matches!(
            format,
            ColorFormat::RGB888 | ColorFormat::RGB565 | ColorFormat::RGB565Swapped
        ) {
        ColorFormat::RGBA8888
    } else {
        format
    };

    let stride = effective_format
        .minimum_stride(width)
        .ok_or_else(|| String::from("image stride overflow"))?;
    let converted: Cow<'_, [u8]> = match effective_format {
        ColorFormat::RGBA8888 => Cow::Borrowed(rgba),
        ColorFormat::BGRA8888 => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for px in rgba.chunks_exact(4) {
                out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            Cow::Owned(out)
        }
        ColorFormat::RGB888 => {
            let mut out = Vec::with_capacity(pixel_count * 3);
            for px in rgba.chunks_exact(4) {
                out.extend_from_slice(&[px[0], px[1], px[2]]);
            }
            Cow::Owned(out)
        }
        ColorFormat::RGB565 | ColorFormat::RGB565Swapped => {
            let mut out = Vec::with_capacity(pixel_count * 2);
            let swap = effective_format == ColorFormat::RGB565Swapped;
            for px in rgba.chunks_exact(4) {
                let r = u16::from(px[0] >> 3);
                let g = u16::from(px[1] >> 2);
                let b = u16::from(px[2] >> 3);
                let rgb565 = (r << 11) | (g << 5) | b;
                let bytes = if swap {
                    rgb565.to_be_bytes()
                } else {
                    rgb565.to_le_bytes()
                };
                out.extend_from_slice(&bytes);
            }
            Cow::Owned(out)
        }
        _ => Cow::Borrowed(rgba),
    };

    let flat = FlatImageAsset::new(width, height, effective_format, stride, converted);
    let mut doc = mirx::Document::new_with_limits(&mirx::reader::PayloadLimits::HOST);
    let id = doc
        .push_image(&flat)
        .map_err(|err| format!("push IMAGE chunk failed: {err:?}"))?;
    doc.set_primary(id)
        .map_err(|err| format!("set primary IMAGE failed: {err:?}"))?;
    doc.encode(&EncodeOptions::default())
        .map_err(|err| format!("encode IMAGE .mirx failed: {err:?}"))
}

/// Encode interleaved 16-bit PCM audio samples into a canonical QOA `ChunkType::AUDIO` `.mirx` container.
pub fn encode_audio_qoa_mirx_bytes(
    samples: &[i16],
    channels: u8,
    sample_rate: u32,
) -> Result<Vec<u8>, String> {
    mirx::audio::encode_audio_mirx(samples, channels, sample_rate)
        .map_err(|err| format!("encode QOA AUDIO .mirx failed: {err:?}"))
}

/// Compile a bounded SVG string into a canonical `ChunkType::VECTOR` `.mirx` container.
pub fn encode_svg_vector_mirx_bytes(svg_text: &str) -> Result<Vec<u8>, String> {
    bakers::svg::encode_svg_vector_mirx(svg_text)
}

/// Bake a `.ttf` or `.otf` font into a canonical `ChunkType::FONT` `.mirx` container.
pub fn encode_ttf_font_mirx_bytes(
    font_bytes: &[u8],
    px_size: u16,
    charset: &str,
) -> Result<Vec<u8>, String> {
    bakers::font::encode_ttf_font_mirx(font_bytes, px_size, charset)
}

pub(crate) struct CompiledProject {
    pub output: mircc::CompileOutput,
    pub assets_rs: Option<String>,
    pub project_assets: project::VirtualProjectAssets,
    pub resolved_extensions: Vec<&'static mirui::api::ApiDescription>,
}

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn compile_project_files(
    files: &BTreeMap<String, String>,
    record_native_uses: bool,
) -> Result<CompiledProject, (String, Vec<StructuredDiagnostic>)> {
    compile_project_files_with_extensions(files, &BTreeMap::new(), record_native_uses)
}

pub(crate) fn compile_project_files_with_extensions(
    files: &BTreeMap<String, String>,
    virtual_extensions: &BTreeMap<String, Vec<u8>>,
    record_native_uses: bool,
) -> Result<CompiledProject, (String, Vec<StructuredDiagnostic>)> {
    let mut entry_name = String::from("lib.rs");
    let mut assets_rs: Option<String> = None;
    let mut project_assets = project::VirtualProjectAssets::default();
    let mut declared_extensions: Vec<String> = Vec::new();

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
                help: Some("check `[module]` and `[assets.*]` syntax in mirvm.toml".into()),
            };
            (format!("mirvm.toml:{line}: {msg}"), vec![diag])
        })?;
        entry_name = manifest.entry.clone();
        assets_rs = Some(manifest.generate_assets_rs());
        declared_extensions = manifest.extensions.clone();
        project_assets = manifest.into_assets();
    }

    let mut resolved_extensions: Vec<&'static mirui::api::ApiDescription> = Vec::new();
    for ext_path in &declared_extensions {
        let norm = normalize_asset_path(ext_path);
        let bytes = virtual_extensions
            .get(&norm)
            .or_else(|| {
                norm.strip_prefix("extensions/")
                    .and_then(|s| virtual_extensions.get(s))
            })
            .ok_or_else(|| {
                let msg = format!(
                    "missing `.mrapi` extension `{ext_path}` declared in `[module].extensions`"
                );
                let diag = StructuredDiagnostic {
                    file: "mirvm.toml".into(),
                    line: 1,
                    col: 1,
                    severity: "error",
                    code: "EXT_MISSING".into(),
                    message: msg.clone(),
                    notes: Vec::new(),
                    help: Some(
                        "import the `.mrapi` descriptor from a connected device or drop it into the project"
                            .into(),
                    ),
                };
                (msg, vec![diag])
            })?;
        let desc = decode_extension_cached(bytes).map_err(|err| {
            let diag = StructuredDiagnostic {
                file: "mirvm.toml".into(),
                line: 1,
                col: 1,
                severity: "error",
                code: "EXT_INVALID".into(),
                message: format!("extension `{ext_path}`: {err}"),
                notes: Vec::new(),
                help: None,
            };
            (format!("extension `{ext_path}`: {err}"), vec![diag])
        })?;
        if !resolved_extensions
            .iter()
            .any(|existing| existing.namespace == desc.namespace)
        {
            resolved_extensions.push(desc);
        }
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
    let mut compiled = playground_compiler_with_extensions(&resolved_extensions)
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
        project_assets,
        resolved_extensions,
    })
}

pub(crate) fn package_bundle_with_assets(
    mrvm_bytes: Vec<u8>,
    theme: BundleTheme,
    project_assets: &project::VirtualProjectAssets,
    virtual_assets: &BTreeMap<String, Vec<u8>>,
) -> Result<(Vec<u8>, Vec<MirxAssetInfo>), String> {
    let has_declared_assets = project_assets
        .images
        .iter()
        .any(|a| !a.mirx.trim().is_empty())
        || project_assets
            .vectors
            .iter()
            .any(|a| !a.mirx.trim().is_empty())
        || project_assets
            .fonts
            .iter()
            .any(|a| !a.mirx.trim().is_empty())
        || project_assets
            .frames
            .iter()
            .any(|a| !a.mirx.trim().is_empty())
        || project_assets
            .audio
            .iter()
            .any(|a| !a.mirx.trim().is_empty())
        || !project_assets.ext.is_empty();
    if !has_declared_assets {
        let bytes = package_bundle(mrvm_bytes, theme)?;
        return Ok((bytes, bundle_assets_for_theme(theme)));
    }
    // Start from the base theme package (skipping BundleTheme::Flight's hardcoded jet if manifest declares ext assets)
    let base_theme = if theme == BundleTheme::Flight && !project_assets.ext.is_empty() {
        BundleTheme::Minimal
    } else {
        theme
    };
    let mut pkg = match base_theme {
        BundleTheme::Minimal => ModulePackage::new(mrvm_bytes),
        BundleTheme::Flight => {
            ModulePackage::new(mrvm_bytes).with_ext_asset("sprite-stack", "jet", JET_MIRX)
        }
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
    let limits = mirx::reader::PayloadLimits::HOST;
    let mut infos = bundle_assets_for_theme(base_theme);

    for img in &project_assets.images {
        if img.mirx.trim().is_empty() {
            continue;
        }
        let Some(bytes) = resolve_asset_bytes(&img.mirx, virtual_assets) else {
            return Err(format!(
                "missing bundled image `{}` declared in mirvm.toml — import it into assets/ or fix the path",
                img.mirx
            ));
        };
        let summary = project::summarize_mirx_bytes(bytes);
        let bundle = BundleImage::from_mirx_with(bytes, &limits)
            .map_err(|err| format!("invalid image asset `{}`: {err}", img.name))?;
        pkg = pkg.with_image(img.name.clone(), bundle);
        infos.push(MirxAssetInfo {
            kind: String::from("image"),
            name: img.name.clone(),
            detail: format!("{summary} ({})", img.mirx),
            bytes: bytes.len(),
        });
    }
    for vec_asset in &project_assets.vectors {
        if vec_asset.mirx.trim().is_empty() {
            continue;
        }
        let Some(bytes) = resolve_asset_bytes(&vec_asset.mirx, virtual_assets) else {
            return Err(format!(
                "missing bundled vector `{}` declared in mirvm.toml — import it into assets/ or fix the path",
                vec_asset.mirx
            ));
        };
        let summary = project::summarize_mirx_bytes(bytes);
        let bundle = BundleVector::from_mirx_with(bytes, &limits)
            .map_err(|err| format!("invalid vector asset `{}`: {err}", vec_asset.name))?;
        pkg = pkg.with_vector(vec_asset.name.clone(), bundle);
        infos.push(MirxAssetInfo {
            kind: String::from("vector"),
            name: vec_asset.name.clone(),
            detail: format!("{summary} ({})", vec_asset.mirx),
            bytes: bytes.len(),
        });
    }
    for font_asset in &project_assets.fonts {
        if font_asset.mirx.trim().is_empty() {
            continue;
        }
        let Some(bytes) = resolve_asset_bytes(&font_asset.mirx, virtual_assets) else {
            return Err(format!(
                "missing bundled font `{}` declared in mirvm.toml — import it into assets/ or fix the path",
                font_asset.mirx
            ));
        };
        let summary = project::summarize_mirx_bytes(bytes);
        let bundle = BundleFont::from_mirx_with(bytes, &limits)
            .map_err(|err| format!("invalid font asset `{}`: {err}", font_asset.name))?;
        pkg = pkg.with_font(font_asset.name.clone(), font_asset.size, bundle);
        infos.push(MirxAssetInfo {
            kind: String::from("font"),
            name: font_asset.name.clone(),
            detail: format!("{summary} ({}px, {})", font_asset.size, font_asset.mirx),
            bytes: bytes.len(),
        });
    }
    for frame_asset in &project_assets.frames {
        if frame_asset.mirx.trim().is_empty() {
            continue;
        }
        let Some(bytes) = resolve_asset_bytes(&frame_asset.mirx, virtual_assets) else {
            return Err(format!(
                "missing bundled frames `{}` declared in mirvm.toml — import it into assets/ or fix the path",
                frame_asset.mirx
            ));
        };
        let summary = project::summarize_mirx_bytes(bytes);
        let bundle = BundleFrames::from_mirx_with(bytes, &limits)
            .map_err(|err| format!("invalid frames asset `{}`: {err}", frame_asset.name))?;
        pkg = pkg.with_frames(frame_asset.name.clone(), bundle);
        infos.push(MirxAssetInfo {
            kind: String::from("frames"),
            name: frame_asset.name.clone(),
            detail: format!("{summary} ({})", frame_asset.mirx),
            bytes: bytes.len(),
        });
    }
    for audio_asset in &project_assets.audio {
        if audio_asset.mirx.trim().is_empty() {
            continue;
        }
        let Some(bytes) = resolve_asset_bytes(&audio_asset.mirx, virtual_assets) else {
            return Err(format!(
                "missing bundled audio `{}` declared in mirvm.toml — import it into assets/ or fix the path",
                audio_asset.mirx
            ));
        };
        let summary = project::summarize_mirx_bytes(bytes);
        let bundle = BundleAudio::from_mirx_with(bytes, &limits)
            .map_err(|err| format!("invalid audio asset `{}`: {err}", audio_asset.name))?;
        pkg = pkg.with_audio(audio_asset.name.clone(), bundle);
        infos.push(MirxAssetInfo {
            kind: String::from("audio"),
            name: audio_asset.name.clone(),
            detail: format!("{summary} ({})", audio_asset.mirx),
            bytes: bytes.len(),
        });
    }
    for ext in &project_assets.ext {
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
            let effective_q8 = if p.scale_q8 > 0 { p.scale_q8 } else { 256 };
            let _ = write!(
                out,
                ",\"scale_q8\":{},\"dpr\":{:.3},\"screen_radius\":{},\"screen_insets\":[{},{},{},{}],\"safe_insets\":",
                p.scale_q8,
                f32::from(effective_q8) / 256.0,
                p.screen_radius,
                p.screen_insets[0],
                p.screen_insets[1],
                p.screen_insets[2],
                p.screen_insets[3],
            );
            match p.safe_insets {
                Some([t, r, b, l]) => {
                    let _ = write!(out, "[{t},{r},{b},{l}]");
                }
                None => out.push_str("null"),
            }
            out.push_str(",\"color_format\":");
            match &p.color_format {
                Some(fmt) => push_json_str(&mut out, fmt),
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
        Stack (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 0,
            align: AlignItems::Stretch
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
    virtual_extensions: BTreeMap<String, Vec<u8>>,
    active_extensions: Vec<&'static mirui::api::ApiDescription>,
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
            .renderer(factory)
            .config(AppConfig::default().offscreen_pool_budget(4 * 1024 * 1024))
            .fonts(fonts)
            .try_build()
            .map_err(|e| format!("playground settings {e:?}"))?;
        app.register_theme(palette::studio(true));
        app.register_theme(palette::studio(false));
        app.with_theme(palette::studio(dark));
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
            virtual_extensions: BTreeMap::new(),
            active_extensions: Vec::new(),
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

    /// Validate and store a binary `.mrapi` extension descriptor in the active virtual project.
    pub fn put_extension_api(&mut self, path: &str, bytes: Vec<u8>) -> Result<String, String> {
        let norm = normalize_asset_path(path);
        if norm.is_empty() {
            return Err("extension path must not be empty".into());
        }
        let desc = decode_extension_cached(&bytes)?;
        let summary = format_extension_summary_json(desc, bytes.len());
        self.virtual_extensions.insert(norm, bytes);
        Ok(summary)
    }

    /// Remove a previously loaded `.mrapi` extension from the active virtual project.
    pub fn remove_extension_api(&mut self, path: &str) -> bool {
        let norm = normalize_asset_path(path);
        self.virtual_extensions.remove(&norm).is_some()
    }

    /// Clear all uploaded `.mrapi` extensions (called on project switch).
    pub fn clear_extension_apis(&mut self) {
        self.virtual_extensions.clear();
    }

    /// Build the live editor completion catalog merging built-in APIs with all
    /// `.mrapi` extensions currently loaded in the virtual project.
    pub fn active_api_catalog_json(&self) -> String {
        let mut extra: Vec<&'static mirui::api::ApiDescription> = Vec::new();
        for bytes in self.virtual_extensions.values() {
            if let Ok(desc) = decode_extension_cached(bytes)
                && !extra.iter().any(|e| e.namespace == desc.namespace)
            {
                extra.push(desc);
            }
        }
        api_catalog_json_with_extensions(&extra)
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
            project_assets,
            resolved_extensions,
        } = match compile_project_files_with_extensions(files, &self.virtual_extensions, true) {
            Ok(out) => out,
            Err((msg, diags)) => return self.failed_report(msg, diags, elapsed_ms),
        };

        let extensions_changed = self.active_extensions.len() != resolved_extensions.len()
            || self
                .active_extensions
                .iter()
                .zip(&resolved_extensions)
                .any(|(a, b)| {
                    a.namespace != b.namespace
                        || a.version != b.version
                        || a.fingerprint != b.fingerprint
                });
        let force_restart = restart || extensions_changed;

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
        let (mirx_vec, mirx_assets) = match package_bundle_with_assets(
            compiled.mrvm_bytes,
            theme,
            &project_assets,
            &self.virtual_assets,
        ) {
            Ok(out) => out,
            Err(err) => return self.failed_report(err, Vec::new(), elapsed_ms),
        };
        let mirx_bytes: Rc<[u8]> = Rc::from(mirx_vec.as_slice());

        let prev_target = self.active_target.clone();
        let target_changed = force_restart || self.showing_fault || next_target != prev_target;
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
        if force_restart {
            if let Some(id) = self.active_module_id.take() {
                self.app.unload_module(id);
            }
            if restart {
                self.reset_studio_themes(self.default_dark);
            }
            if let Some(vm) = self.app.world.resource_mut::<VmRuntime>() {
                vm.clear_dynamic_native_apis();
                vm.clear_host_reflectors();
                for &desc in &resolved_extensions {
                    let stub = mircc::stub::stub_extension_from_description(desc);
                    if vm
                        .register_dynamic_native_api(stub.description, stub.handler)
                        .is_ok()
                    {
                        vm.register_host_reflector(stub.store);
                    }
                }
            }
            self.active_extensions = resolved_extensions;
        }
        self.app.update_tick();
        self.pending.mirx.borrow_mut().take();
        let outcome = self
            .pending
            .sync
            .borrow_mut()
            .take()
            .unwrap_or_else(|| Err("Preview reload did not complete".to_owned()));
        let is_reload = !force_restart && outcome.is_ok();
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

    /// Edit a top-level field (addressed by physical `slot_offset`) on a live VM or host model slot.
    pub fn set_model_field(&mut self, slot: u32, field_idx: u16, raw_value: &str) -> bool {
        let Some(module_id) = self.active_module_id else {
            return false;
        };
        let roots = self.app.inspect_models(module_id);
        let changed =
            self.apply_model_field_with_roots(module_id, &roots, slot, field_idx, raw_value);
        if changed {
            self.app.step();
            let _ = self.app.render_dirty();
        }
        changed
    }

    /// Apply a batch of coalesced `ModelDelta` edits using a single model-tree
    /// snapshot and step/render the app once.
    pub fn set_model_fields_batch(
        &mut self,
        slots: &[u32],
        field_indices: &[u16],
        values: &[String],
    ) -> u32 {
        let Some(module_id) = self.active_module_id else {
            return 0;
        };
        let count = slots.len().min(field_indices.len()).min(values.len());
        if count == 0 {
            return 0;
        }
        let roots = self.app.inspect_models(module_id);
        let mut applied = 0u32;
        for i in 0..count {
            if self.apply_model_field_with_roots(
                module_id,
                &roots,
                slots[i],
                field_indices[i],
                &values[i],
            ) {
                applied += 1;
            }
        }
        if applied > 0 {
            self.app.step();
            let _ = self.app.render_dirty();
        }
        applied
    }

    fn apply_model_field_with_roots(
        &mut self,
        module_id: ModuleId,
        roots: &[mirvm::inspect::ModelNodeSnapshot],
        slot: u32,
        field_idx: u16,
        raw_value: &str,
    ) -> bool {
        let Some(node) = model_json::find_node_by_slot(roots, ModelSlotId(slot)) else {
            return false;
        };
        let Some(field) = node.fields.iter().find(|f| f.slot_offset == field_idx) else {
            return false;
        };
        let Some((op_kind, arg)) = model_json::op_kind_for_value(&field.value, raw_value) else {
            return false;
        };
        let path_spec = format!("f:{}", field.index);
        model_json::parse_and_apply_edit(
            &mut self.app,
            module_id,
            slot,
            i64::from(node.generation),
            &path_spec,
            op_kind,
            &arg,
        )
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
    api_catalog_json_with_extensions(&[])
}

/// Auto-generated editor completion & color swatch catalog derived from built-in APIs
/// plus any runtime-loaded `.mrapi` extension descriptions.
pub fn api_catalog_json_with_extensions(
    extensions: &[&'static mirui::api::ApiDescription],
) -> String {
    let mut apis: Vec<&'static mirui::api::ApiDescription> = vec![
        mirui::api::Mirui::description(),
        SpriteStackApi::description(),
    ];
    for &ext in extensions {
        if !apis
            .iter()
            .any(|existing| existing.namespace == ext.namespace)
        {
            apis.push(ext);
        }
    }
    let dark = palette::studio(true);
    let light = palette::studio(false);

    let mut out = String::with_capacity(4096);
    out.push_str("{\"widgets\":[");
    let mut first_widget = true;
    for &api in &apis {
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
            let events = api.events.iter().filter(|event| {
                matches!(event.source, mirui::schema::api::EventSourceDesc::Widget(owner) if owner == source)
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
    for &ext_api in &apis {
        for ty in ext_api.types {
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
    }
    out.push_str("},\"extensions\":[");
    for (ei, &ext_api) in extensions.iter().enumerate() {
        if ei > 0 {
            out.push(',');
        }
        out.push_str("{\"namespace\":");
        push_json_str(&mut out, ext_api.namespace);
        out.push_str(",\"models\":[");
        for (mi, m) in ext_api.models.iter().enumerate() {
            if mi > 0 {
                out.push(',');
            }
            out.push_str("{\"name\":");
            push_json_str(&mut out, m.name);
            let _ = write!(out, ",\"singleton\":{},\"fields\":[", m.is_host_singleton());
            for (fi, f) in m.fields.iter().enumerate() {
                if fi > 0 {
                    out.push(',');
                }
                out.push_str("{\"name\":");
                push_json_str(&mut out, f.name);
                out.push_str(",\"ty\":");
                let ty_str = format_api_ty(&f.ty);
                push_json_str(&mut out, &ty_str);
                let _ = write!(
                    out,
                    ",\"owned_child\":{}}}",
                    f.flags.contains(mirui::api::FieldFlags::OWNED_CHILD)
                );
            }
            out.push_str("],\"methods\":[");
            for (fni, fn_desc) in m.methods.iter().enumerate() {
                if fni > 0 {
                    out.push(',');
                }
                push_json_str(&mut out, fn_desc.name);
            }
            out.push_str("]}");
        }
        out.push_str("],\"events\":[");
        for (evi, ev) in ext_api.events.iter().enumerate() {
            if evi > 0 {
                out.push(',');
            }
            push_json_str(&mut out, ev.name);
        }
        out.push_str("],\"components\":[");
        for (ci, c) in ext_api.components.iter().enumerate() {
            if ci > 0 {
                out.push(',');
            }
            push_json_str(&mut out, c.name);
        }
        out.push_str("],\"functions\":[");
        let mut first_fn = true;
        for m in ext_api.modules {
            for f in m.fns {
                if !first_fn {
                    out.push(',');
                }
                first_fn = false;
                if m.path.is_empty() {
                    push_json_str(&mut out, f.name);
                } else {
                    let full = format!("{}::{}", m.path, f.name);
                    push_json_str(&mut out, &full);
                }
            }
        }
        out.push_str("]}");
    }
    out.push_str("],\"color_tokens\":[");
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

fn format_api_ty(ty: &mirui::api::TyRef) -> String {
    use mirui::api::TyRef;
    match ty {
        TyRef::Unit => String::from("()"),
        TyRef::Bool => String::from("bool"),
        TyRef::Char => String::from("char"),
        TyRef::I8 => String::from("i8"),
        TyRef::I16 => String::from("i16"),
        TyRef::I32 => String::from("i32"),
        TyRef::I64 => String::from("i64"),
        TyRef::Isize => String::from("isize"),
        TyRef::U8 => String::from("u8"),
        TyRef::U16 => String::from("u16"),
        TyRef::U32 => String::from("u32"),
        TyRef::U64 => String::from("u64"),
        TyRef::Usize => String::from("usize"),
        TyRef::F32 => String::from("f32"),
        TyRef::F64 => String::from("f64"),
        TyRef::Str => String::from("&str"),
        TyRef::String => String::from("String"),
        TyRef::Named(path) => path.name.to_owned(),
        TyRef::Option(inner) => format!("Option<{}>", format_api_ty(inner)),
        TyRef::Result(ok, err) => format!("Result<{}, {}>", format_api_ty(ok), format_api_ty(err)),
        TyRef::Tuple(items) => {
            let parts: Vec<String> = items.iter().map(format_api_ty).collect();
            format!("({})", parts.join(", "))
        }
        TyRef::Array(inner, n) => format!("[{}; {n}]", format_api_ty(inner)),
        TyRef::Slice(inner) => format!("[{}]", format_api_ty(inner)),
        TyRef::Ref(inner) => format!("&{}", format_api_ty(inner)),
        TyRef::RefMut(inner) => format!("&mut {}", format_api_ty(inner)),
        TyRef::Vec(inner) => format!("Vec<{}>", format_api_ty(inner)),
        TyRef::BoundedVec(inner, n) => format!("BoundedVec<{}, {n}>", format_api_ty(inner)),
        TyRef::FnPtr(_, _) | TyRef::Closure(_, _) => String::from("fn(...)"),
        TyRef::Into(inner) => format_api_ty(inner),
        TyRef::IntoIter(inner) => format!("IntoIterator<Item = {}>", format_api_ty(inner)),
        TyRef::Cow(inner) => format!("Cow<{}>", format_api_ty(inner)),
        TyRef::Generic(_) | TyRef::Param(_) => String::from("T"),
    }
}

/// Render one stacked `#[preview]` variant in an isolated headless framebuffer for matrix tiles.
pub fn render_preview_variant_rgba(
    mirx_bytes: &[u8],
    variant_index: usize,
    inherited: Theme,
    extensions: &[&'static mirui::api::ApiDescription],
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
    let scale = if preview.scale_q8 > 0 {
        Fixed::from_bits(i32::from(preview.scale_q8))
    } else {
        Fixed::ONE
    };
    let phys_w = (Fixed::from_int(i32::from(w)) * scale)
        .round()
        .to_int()
        .clamp(64, 960) as u16;
    let phys_h = (Fixed::from_int(i32::from(h)) * scale)
        .round()
        .to_int()
        .clamp(64, 960) as u16;
    let color_fmt = match preview.color_format {
        Some(1) => mirui::render::texture::ColorFormat::BGRA8888,
        Some(2) => mirui::render::texture::ColorFormat::RGB888,
        Some(3) => mirui::render::texture::ColorFormat::RGB565,
        Some(4) => mirui::render::texture::ColorFormat::RGB565Swapped,
        _ => mirui::render::texture::ColorFormat::RGBA8888,
    };
    let mut surface_builder =
        FramebufSurface::builder(phys_w, phys_h, (|_, _| {}) as mirui::app::HeadlessFlush)
            .headless(true)
            .scale(scale)
            .format(color_fmt)
            .screen_radius(Fixed::from_int(i32::from(preview.screen_radius)))
            .screen_insets(mirui::surface::SafeAreaInsets {
                top: Fixed::from_int(i32::from(preview.screen_insets[0])),
                right: Fixed::from_int(i32::from(preview.screen_insets[1])),
                bottom: Fixed::from_int(i32::from(preview.screen_insets[2])),
                left: Fixed::from_int(i32::from(preview.screen_insets[3])),
            });
    if let Some(s) = preview.safe_insets {
        surface_builder = surface_builder.safe_area_insets(mirui::surface::SafeAreaInsets {
            top: Fixed::from_int(i32::from(s[0])),
            right: Fixed::from_int(i32::from(s[1])),
            bottom: Fixed::from_int(i32::from(s[2])),
            left: Fixed::from_int(i32::from(s[3])),
        });
    }
    let surface = surface_builder.build();

    let builder =
        App::builder(surface).config(AppConfig::default().offscreen_pool_budget(2 * 1024 * 1024));
    let limits = &mirx::reader::PayloadLimits::HOST;
    let mut app =
        if let Ok(base_font) = Font::from_mirx_with("Geist Studio", 12, UI_FONT_MIRX, limits) {
            let fonts = FontManager::new(MaxSize::Unbound, base_font.clone());
            fonts.add_static(FontToken::Heading, base_font.clone());
            fonts.add_static(FontToken::Mono, base_font);
            if let Ok(fb) = Font::from_mirx_with("MiSans Studio", 12, FALLBACK_CJK_MIRX, limits) {
                fonts.add_static(FontToken::FALLBACK, fb);
            }
            builder.fonts(fonts).build()
        } else {
            builder.build()
        };
    app.with_theme(theme);
    app.add_resource(MonoClock::manual(0));
    app.add_plugin(SpriteStackPlugin);
    app.add_plugin(AudioPlugin::new(SilentAudioSink::default(), &TONE_BANK));
    let mut vm_runtime = VmRuntime::new()
        .with_native_api::<SpriteStackApi>()
        .map_err(|e| format!("{e:?}"))?;
    for &desc in extensions {
        let stub = mircc::stub::stub_extension_from_description(desc);
        if vm_runtime
            .register_dynamic_native_api(stub.description, stub.handler)
            .is_ok()
        {
            vm_runtime.register_host_reflector(stub.store);
        }
    }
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
    let src_pixels = tex.read_pixels().map_err(|e| format!("{e:?}"))?;
    let out_w = src_pixels.width();
    let out_h = src_pixels.height();
    let mut out = vec![0u8; usize::from(out_w) * usize::from(out_h) * 4];
    let mut dst_tex = mirui::render::texture::Texture::new(
        &mut out,
        out_w,
        out_h,
        mirui::render::texture::ColorFormat::RGBA8888,
    )
    .map_err(|e| format!("{e:?}"))?;
    let region = mirui::render::texture::Region::new(0, 0, u32::from(out_w), u32::from(out_h))
        .map_err(|e| format!("{e:?}"))?;
    dst_tex
        .pixels_mut()
        .and_then(|mut dst| dst.copy_region_from(&src_pixels, region, [0, 0]))
        .map_err(|e| format!("{e:?}"))?;
    Ok((out_w, out_h, out))
}

#[cfg(test)]
#[path = "../tests/unit/lib_tests.rs"]
mod tests;
