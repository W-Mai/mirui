//! Declarative `.mirx` module bundling with typed zero-reencode
//! MIRX asset grafting, automatic charset extraction, and optional `W-Mai/icu`
//! transcoding.

mod icu;
pub mod manifest;
mod sha256;

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use mirui::core::i18n::Locale;
use mirvm::format::{CapabilityMask, VerifyLimits, verify_module};
use mirvm::{
    BundleAudio, BundleFont, BundleFrames, BundleImage, BundleVector, ModulePackage, PackageError,
};

use crate::{CompileError, CompiledSummary, Compiler};
use icu::IcuRunner;
use manifest::{Manifest, load_i18n_file, parse_locale, resolve_rel};

/// Options controlling `mircc` bundling output paths, extensions, cache directory, and `icu` discovery.
#[derive(Clone, Debug, Default)]
pub struct PackOptions {
    pub out_mirx: Option<PathBuf>,
    pub out_mrvm: Option<PathBuf>,
    pub out_bind: Option<PathBuf>,
    pub no_bind: bool,
    pub icu_bin: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub no_cache: bool,
    pub offline: bool,
    pub module_name_override: Option<String>,
    pub extensions: Vec<PathBuf>,
    pub strip_previews: bool,
    pub strip_reflection: bool,
    /// Optional explicit MIRX payload limits override (defaults to manifest
    /// `[module].profile` or `PayloadLimits::HOST`).
    pub payload_limits: Option<mirx::reader::PayloadLimits>,
    /// Optional fallback pixel color format (for example `"rgb565"` discovered
    /// from a connected Live-Link device) applied to manifest image entries
    /// that do not explicitly specify `format = "..."`.
    pub default_image_format: Option<String>,
}

/// Direct (non-manifest) single-file packaging request for pre-encoded `.mirx` assets.
#[derive(Clone, Debug)]
pub struct DirectPackRequest {
    pub entry: PathBuf,
    pub images: Vec<(String, PathBuf)>,
    pub fonts: Vec<(String, u16, PathBuf)>,
    pub vectors: Vec<(String, PathBuf)>,
    pub frames: Vec<(String, PathBuf)>,
    pub audio: Vec<(String, PathBuf)>,
    pub i18n: Vec<(String, PathBuf)>,
    pub options: PackOptions,
}

/// Summary returned after successfully packing a `.mirx` module bundle.
#[derive(Debug)]
pub struct PackOutput {
    pub out_mirx: PathBuf,
    pub out_mrvm: Option<PathBuf>,
    pub out_bind: Option<PathBuf>,
    pub mrvm_bytes_len: usize,
    pub mirx_bytes_len: usize,
    pub asset_count: usize,
    pub icu_invocations: usize,
    pub cache_hits: usize,
    pub summary: CompiledSummary,
}

/// In-memory output of packing a `mirvm.toml` manifest (zero output files written to disk).
#[derive(Debug)]
pub struct PackedModule {
    pub mirx_bytes: Vec<u8>,
    pub mrvm_bytes: Vec<u8>,
    pub bind_rs: String,
    pub watched_paths: Vec<PathBuf>,
    pub resolved_extensions: Vec<PathBuf>,
    pub stem: String,
    pub out_mirx_hint: Option<PathBuf>,
    pub out_bind_hint: Option<PathBuf>,
    pub asset_count: usize,
    pub icu_invocations: usize,
    pub cache_hits: usize,
    pub summary: CompiledSummary,
}

/// Errors produced by `mircc` module bundling.
#[derive(Debug)]
pub enum PackError {
    Io {
        path: PathBuf,
        message: String,
    },
    Manifest(String),
    Extension(String),
    Compile(CompileError),
    Package(PackageError),
    AssetContainer {
        asset: String,
        message: String,
    },
    MissingIcu,
    OfflineCacheMiss {
        asset: String,
    },
    IcuFailed {
        asset: String,
        command: String,
        exit_code: Option<i32>,
        stderr: String,
    },
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => write!(f, "I/O error on `{}`: {message}", path.display()),
            Self::Manifest(msg) => write!(f, "invalid pack manifest: {msg}"),
            Self::Extension(msg) => write!(f, "{msg}"),
            Self::Compile(err) => write!(f, "compile failed: {err}"),
            Self::Package(err) => write!(f, "MIRX packaging failed: {err}"),
            Self::AssetContainer { asset, message } => {
                write!(f, "invalid MIRX container for asset `{asset}`: {message}")
            }
            Self::MissingIcu => write!(
                f,
                "`icu` binary not found in PATH (required to transcode raw media assets). \
                 Install via `cargo install icu_tool`, pass `--icu <path>` (or set `MIRCC_ICU`), \
                 or reference pre-encoded `mirx = \"...\"` assets instead."
            ),
            Self::OfflineCacheMiss { asset } => write!(
                f,
                "offline mode enabled and no cached `.mirx` found for raw asset `{asset}`"
            ),
            Self::IcuFailed {
                asset,
                command,
                exit_code,
                stderr,
            } => {
                write!(
                    f,
                    "`icu` failed for asset `{asset}` (exit {:?}, cmd: {command})",
                    exit_code
                )?;
                if !stderr.is_empty() {
                    write!(f, ": {stderr}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for PackError {}

impl From<CompileError> for PackError {
    fn from(value: CompileError) -> Self {
        Self::Compile(value)
    }
}

impl From<PackageError> for PackError {
    fn from(value: PackageError) -> Self {
        Self::Package(value)
    }
}

/// Extract a sorted, deduplicated UTF-8 character set from a compiled `MRVM`
/// module's string pool, co-packaged i18n entries, and optional `extra_chars`.
pub fn extract_auto_charset(
    mrvm_bytes: &[u8],
    i18n_entries: &[(Locale, String, String)],
    extra_chars: Option<&str>,
) -> Result<String, PackError> {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(mrvm_bytes, &limits).map_err(PackageError::Verify)?;

    let mut chars = BTreeSet::new();
    for idx in 0..view.string_count() {
        if let Some(s) = view.get_str(idx) {
            for ch in s.chars() {
                if !matches!(ch, '\r' | '\n') {
                    chars.insert(ch);
                }
            }
        }
    }
    for (_, _, val) in i18n_entries {
        for ch in val.chars() {
            if !matches!(ch, '\r' | '\n') {
                chars.insert(ch);
            }
        }
    }
    if let Some(extra) = extra_chars {
        for ch in extra.chars() {
            if !matches!(ch, '\r' | '\n') {
                chars.insert(ch);
            }
        }
    }
    if chars.is_empty() {
        chars.insert(' ');
    }
    Ok(chars.into_iter().collect())
}

fn normalize_charset(raw: &str, extra: Option<&str>) -> String {
    let mut chars = BTreeSet::new();
    for ch in raw.chars() {
        if !matches!(ch, '\r' | '\n') {
            chars.insert(ch);
        }
    }
    if let Some(extra) = extra {
        for ch in extra.chars() {
            if !matches!(ch, '\r' | '\n') {
                chars.insert(ch);
            }
        }
    }
    if chars.is_empty() {
        chars.insert(' ');
    }
    chars.into_iter().collect()
}

fn write_output_file(path: &Path, bytes: &[u8]) -> Result<(), PackError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|err| PackError::Io {
            path: parent.to_path_buf(),
            message: err.to_string(),
        })?;
    }
    std::fs::write(path, bytes).map_err(|err| PackError::Io {
        path: path.to_path_buf(),
        message: err.to_string(),
    })
}

fn map_asset_err(asset: &str, err: PackageError) -> PackError {
    PackError::AssetContainer {
        asset: asset.to_string(),
        message: err.to_string(),
    }
}

fn resolve_pack_limits(
    opts: &PackOptions,
    manifest_profile: Option<&str>,
) -> mirx::reader::PayloadLimits {
    if let Some(limits) = opts.payload_limits {
        return limits;
    }
    match manifest_profile {
        Some("embedded") => mirx::reader::PayloadLimits::EMBEDDED,
        _ => mirx::reader::PayloadLimits::HOST,
    }
}

fn validate_ext_mirx(asset: &str, bytes: &[u8]) -> Result<(), PackError> {
    let options = mirx::reader::ReadOptions::host().allow_unknown_critical();
    mirx::Reader::open_with(bytes, &options).map_err(|err| PackError::AssetContainer {
        asset: asset.to_string(),
        message: err.to_string(),
    })?;
    Ok(())
}

fn open_bundle_image<'a>(
    asset: &str,
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<BundleImage<'a>, PackError> {
    BundleImage::from_mirx_with(bytes, limits).map_err(|err| map_asset_err(asset, err))
}

fn open_bundle_font<'a>(
    asset: &str,
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<BundleFont<'a>, PackError> {
    BundleFont::from_mirx_with(bytes, limits).map_err(|err| map_asset_err(asset, err))
}

fn open_bundle_vector<'a>(
    asset: &str,
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<BundleVector<'a>, PackError> {
    BundleVector::from_mirx_with(bytes, limits).map_err(|err| map_asset_err(asset, err))
}

fn open_bundle_frames<'a>(
    asset: &str,
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<BundleFrames<'a>, PackError> {
    BundleFrames::from_mirx_with(bytes, limits).map_err(|err| map_asset_err(asset, err))
}

fn open_bundle_audio<'a>(
    asset: &str,
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<BundleAudio<'a>, PackError> {
    BundleAudio::from_mirx_with(bytes, limits).map_err(|err| map_asset_err(asset, err))
}

/// Pure-Rust PCM WAV -> canonical MIRX QOA `AUDIO` transcoder for `[assets.audio.*] src = "*.wav"`.
fn encode_wav_to_audio_mirx(
    asset: &str,
    wav_path: &Path,
    target_rate: Option<u32>,
) -> Result<Vec<u8>, PackError> {
    let raw = std::fs::read(wav_path).map_err(|err| PackError::Io {
        path: wav_path.to_path_buf(),
        message: err.to_string(),
    })?;
    if raw.len() < 44 || &raw[0..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
        return Err(PackError::AssetContainer {
            asset: asset.to_string(),
            message: format!("`{}` is not a RIFF/WAVE file", wav_path.display()),
        });
    }
    let mut pos = 12usize;
    let mut channels = 0u16;
    let mut sample_rate = 0u32;
    let mut bits_per_sample = 0u16;
    let mut audio_format = 0u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= raw.len() {
        let id = &raw[pos..pos + 4];
        let size = u32::from_le_bytes(raw[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(raw.len());
        let body = &raw[body_start..body_end];
        if id == b"fmt " && body.len() >= 16 {
            audio_format = u16::from_le_bytes([body[0], body[1]]);
            channels = u16::from_le_bytes([body[2], body[3]]);
            sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            bits_per_sample = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            data_slice = Some(body);
        }
        pos = body_start.saturating_add(size).saturating_add(size & 1);
    }

    if audio_format != 1
        || bits_per_sample != 16
        || !(1..=2).contains(&channels)
        || sample_rate == 0
    {
        return Err(PackError::AssetContainer {
            asset: asset.to_string(),
            message: format!(
                "`{}` must be 16-bit PCM mono/stereo WAV (got fmt={audio_format}, ch={channels}, bits={bits_per_sample}, rate={sample_rate})",
                wav_path.display()
            ),
        });
    }
    let Some(data) = data_slice else {
        return Err(PackError::AssetContainer {
            asset: asset.to_string(),
            message: format!("`{}` is missing WAV `data` chunk", wav_path.display()),
        });
    };

    let ch = channels as usize;
    let frame_bytes = ch * 2;
    let frame_count = data.len() / frame_bytes;
    let mut pcm = Vec::with_capacity(frame_count * ch);
    for chunk in data[..frame_count * frame_bytes].chunks_exact(2) {
        pcm.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }

    let (final_pcm, final_rate) = if let Some(dst_rate) = target_rate
        && dst_rate != sample_rate
        && frame_count > 1
    {
        let out_frames =
            ((frame_count as u64 * u64::from(dst_rate)) / u64::from(sample_rate)).max(1) as usize;
        let mut resampled = Vec::with_capacity(out_frames * ch);
        for i in 0..out_frames {
            let src_pos =
                (i as u64 * ((frame_count - 1) as u64) * 65536) / out_frames.max(1) as u64;
            let idx = (src_pos >> 16) as usize;
            let frac = (src_pos & 0xFFFF) as i32;
            let next = (idx + 1).min(frame_count - 1);
            for c in 0..ch {
                let a = i32::from(pcm[idx * ch + c]);
                let b = i32::from(pcm[next * ch + c]);
                resampled.push((a + (((b - a) * frac) >> 16)) as i16);
            }
        }
        (resampled, dst_rate)
    } else {
        (pcm, sample_rate)
    };

    mirx::audio::encode_audio_mirx(&final_pcm, channels as u8, final_rate).map_err(|err| {
        PackError::AssetContainer {
            asset: asset.to_string(),
            message: format!("QOA audio encode failed: {err:?}"),
        }
    })
}

fn build_compiler(
    module_name: Option<String>,
    strip_previews: bool,
    strip_reflection: bool,
    extensions: impl IntoIterator<Item = PathBuf>,
) -> Result<Compiler, PackError> {
    let mut compiler = Compiler::new()
        .with_strip_previews(strip_previews)
        .with_strip_reflection(strip_reflection);
    if let Some(name) = module_name {
        compiler = compiler.with_module_name(name);
    }
    for ext in extensions {
        compiler = compiler.with_api_file(ext).map_err(PackError::Extension)?;
    }
    Ok(compiler)
}

/// Validate a `mirvm.toml` manifest, referenced asset/i18n paths, and type-check its module
/// source without invoking `icu` or writing any output files.
pub fn check_manifest(
    manifest_path: &Path,
    opts: &PackOptions,
) -> Result<CompiledSummary, PackError> {
    let manifest = Manifest::from_file(manifest_path)?;
    let base_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let entry_path = resolve_rel(base_dir, &manifest.module.entry);
    let module_name = opts
        .module_name_override
        .clone()
        .or_else(|| manifest.module.name.clone());
    let extensions = manifest
        .module
        .extensions
        .iter()
        .map(|p| resolve_rel(base_dir, p))
        .chain(opts.extensions.iter().cloned());

    let compiler = build_compiler(
        module_name,
        opts.strip_previews || manifest.module.strip_previews,
        opts.strip_reflection || manifest.module.strip_reflection,
        extensions,
    )?;

    for (loc_tag, rel_path) in &manifest.i18n {
        let _ = parse_locale(loc_tag)?;
        let full_path = resolve_rel(base_dir, rel_path);
        let _ = load_i18n_file(&full_path)?;
    }
    let require_file = |rel: &Path| -> Result<(), PackError> {
        let full = resolve_rel(base_dir, rel);
        if full.is_file() {
            Ok(())
        } else {
            Err(PackError::Io {
                path: full,
                message: "file not found".to_string(),
            })
        }
    };
    for spec in manifest.assets.images.values() {
        if let Some(p) = spec.mirx.as_deref().or(spec.src.as_deref()) {
            require_file(p)?;
        }
    }
    for spec in manifest.assets.vectors.values() {
        if let Some(p) = spec.mirx.as_deref().or(spec.src.as_deref()) {
            require_file(p)?;
        }
    }
    for spec in manifest.assets.frames.values() {
        if let Some(p) = spec.mirx.as_deref().or(spec.src.as_deref()) {
            require_file(p)?;
        }
    }
    for spec in manifest.assets.fonts.values() {
        if let Some(p) = spec.mirx.as_deref().or(spec.src.as_deref()) {
            require_file(p)?;
        }
        if let Some(cf) = spec.charset_file.as_deref() {
            require_file(cf)?;
        }
    }
    for spec in manifest.assets.audio.values() {
        if let Some(p) = spec.mirx.as_deref().or(spec.src.as_deref()) {
            require_file(p)?;
        }
    }
    for spec in manifest.assets.ext.values() {
        require_file(&spec.mirx)?;
    }

    Ok(compiler.check_file(&entry_path)?)
}

/// Pack a declarative `mirvm.toml` manifest entirely in memory without writing
/// `.mirx`, `.mrvm`, or `.bind.rs` output files to disk (still reuses the
/// `.mircc-cache` transcoding cache when enabled).
pub fn pack_manifest_in_memory(
    manifest_path: &Path,
    opts: &PackOptions,
) -> Result<PackedModule, PackError> {
    let manifest = Manifest::from_file(manifest_path)?;
    let base_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mut watched_paths: Vec<PathBuf> = vec![manifest_path.to_path_buf()];

    let entry_path = resolve_rel(base_dir, &manifest.module.entry);
    watched_paths.push(entry_path.clone());
    let module_name = opts
        .module_name_override
        .clone()
        .or_else(|| manifest.module.name.clone());
    let resolved_extensions: Vec<PathBuf> = manifest
        .module
        .extensions
        .iter()
        .map(|p| resolve_rel(base_dir, p))
        .chain(opts.extensions.iter().cloned())
        .collect();
    watched_paths.extend(resolved_extensions.iter().cloned());

    let compiler = build_compiler(
        module_name,
        opts.strip_previews || manifest.module.strip_previews,
        opts.strip_reflection || manifest.module.strip_reflection,
        resolved_extensions.iter().cloned(),
    )?;
    let compiled = compiler.compile_file(&entry_path)?;
    let mrvm_snapshot = compiled.mrvm_bytes.clone();

    // 1. Load i18n tables in deterministic locale + key order.
    let mut i18n_entries: Vec<(Locale, String, String)> = Vec::new();
    for (loc_tag, rel_path) in &manifest.i18n {
        let locale = parse_locale(loc_tag)?;
        let full_path = resolve_rel(base_dir, rel_path);
        watched_paths.push(full_path.clone());
        let map = load_i18n_file(&full_path)?;
        for (k, v) in map {
            i18n_entries.push((locale, k, v));
        }
    }

    // 2. Collect or transcode all MIRX asset buffers first (so auto-charset reads
    //    `&compiled.mrvm_bytes` before moving it into `ModulePackage`).
    let cache_dir = if opts.no_cache {
        None
    } else {
        Some(
            opts.cache_dir
                .clone()
                .unwrap_or_else(|| base_dir.join(".mircc-cache")),
        )
    };
    let pack_limits = resolve_pack_limits(opts, manifest.module.profile.as_deref());
    let mut icu = IcuRunner::new(opts.icu_bin.clone(), cache_dir, opts.offline);

    let mut image_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(manifest.assets.images.len());
    for (name, spec) in &manifest.assets.images {
        let bytes = if let Some(mirx_rel) = &spec.mirx {
            let full = resolve_rel(base_dir, mirx_rel);
            watched_paths.push(full.clone());
            std::fs::read(&full).map_err(|err| PackError::Io {
                path: full,
                message: err.to_string(),
            })?
        } else {
            let src_full = resolve_rel(base_dir, spec.src.as_ref().expect("validated src"));
            watched_paths.push(src_full.clone());
            icu.convert_image(name, &src_full, spec, opts.default_image_format.as_deref())?
        };
        image_bufs.push((name.clone(), bytes));
    }

    let mut frames_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(manifest.assets.frames.len());
    for (name, spec) in &manifest.assets.frames {
        let bytes = if let Some(mirx_rel) = &spec.mirx {
            let full = resolve_rel(base_dir, mirx_rel);
            watched_paths.push(full.clone());
            std::fs::read(&full).map_err(|err| PackError::Io {
                path: full,
                message: err.to_string(),
            })?
        } else {
            let src_full = resolve_rel(base_dir, spec.src.as_ref().expect("validated src"));
            watched_paths.push(src_full.clone());
            icu.encode_frames(
                name,
                &src_full,
                spec,
                &pack_limits,
                opts.default_image_format.as_deref(),
            )?
        };
        frames_bufs.push((name.clone(), bytes));
    }

    let mut vector_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(manifest.assets.vectors.len());
    for (name, spec) in &manifest.assets.vectors {
        let bytes = if let Some(mirx_rel) = &spec.mirx {
            let full = resolve_rel(base_dir, mirx_rel);
            watched_paths.push(full.clone());
            std::fs::read(&full).map_err(|err| PackError::Io {
                path: full,
                message: err.to_string(),
            })?
        } else {
            let src_full = resolve_rel(base_dir, spec.src.as_ref().expect("validated src"));
            watched_paths.push(src_full.clone());
            icu.convert_vector(name, &src_full)?
        };
        vector_bufs.push((name.clone(), bytes));
    }

    let mut font_bufs: Vec<(String, u16, Vec<u8>)> =
        Vec::with_capacity(manifest.assets.fonts.len());
    for (name, spec) in &manifest.assets.fonts {
        let bytes = if let Some(mirx_rel) = &spec.mirx {
            let full = resolve_rel(base_dir, mirx_rel);
            watched_paths.push(full.clone());
            std::fs::read(&full).map_err(|err| PackError::Io {
                path: full,
                message: err.to_string(),
            })?
        } else {
            let src_full = resolve_rel(base_dir, spec.src.as_ref().expect("validated src"));
            watched_paths.push(src_full.clone());
            let resolved_charset = if let Some(cf_rel) = &spec.charset_file {
                let cf_full = resolve_rel(base_dir, cf_rel);
                watched_paths.push(cf_full.clone());
                let text = std::fs::read_to_string(&cf_full).map_err(|err| PackError::Io {
                    path: cf_full,
                    message: err.to_string(),
                })?;
                normalize_charset(&text, spec.extra_chars.as_deref())
            } else {
                match spec.charset.as_deref() {
                    None | Some("auto") => extract_auto_charset(
                        &compiled.mrvm_bytes,
                        &i18n_entries,
                        spec.extra_chars.as_deref(),
                    )?,
                    Some(explicit) => normalize_charset(explicit, spec.extra_chars.as_deref()),
                }
            };
            icu.bake_font(name, &src_full, spec, &resolved_charset)?
        };
        font_bufs.push((name.clone(), spec.size, bytes));
    }

    let mut audio_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(manifest.assets.audio.len());
    for (name, spec) in &manifest.assets.audio {
        let bytes = if let Some(mirx_rel) = &spec.mirx {
            let full = resolve_rel(base_dir, mirx_rel);
            watched_paths.push(full.clone());
            std::fs::read(&full).map_err(|err| PackError::Io {
                path: full,
                message: err.to_string(),
            })?
        } else {
            let src_full = resolve_rel(base_dir, spec.src.as_ref().expect("validated src"));
            watched_paths.push(src_full.clone());
            encode_wav_to_audio_mirx(name, &src_full, spec.sample_rate)?
        };
        audio_bufs.push((name.clone(), bytes));
    }

    let mut ext_bufs: Vec<(String, String, Vec<u8>)> =
        Vec::with_capacity(manifest.assets.ext.len());
    for (name, spec) in &manifest.assets.ext {
        let full = resolve_rel(base_dir, &spec.mirx);
        watched_paths.push(full.clone());
        let bytes = std::fs::read(&full).map_err(|err| PackError::Io {
            path: full,
            message: err.to_string(),
        })?;
        validate_ext_mirx(name, &bytes)?;
        ext_bufs.push((spec.kind.clone(), name.clone(), bytes));
    }

    // 3. Open typed zero-copy MIRX views at the boundary and graft into ModulePackage.
    let mut pkg = ModulePackage::new(compiled.mrvm_bytes).with_payload_limits(&pack_limits);
    let mut asset_count = 0usize;
    if !i18n_entries.is_empty() {
        pkg = pkg.with_i18n_entries(i18n_entries);
        asset_count += 1;
    }
    for (name, bytes) in &image_bufs {
        pkg = pkg.with_image(name.clone(), open_bundle_image(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (name, bytes) in &frames_bufs {
        pkg = pkg.with_frames(name.clone(), open_bundle_frames(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (name, bytes) in &vector_bufs {
        pkg = pkg.with_vector(name.clone(), open_bundle_vector(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (name, size, bytes) in &font_bufs {
        pkg = pkg.with_font(
            name.clone(),
            *size,
            open_bundle_font(name, bytes, &pack_limits)?,
        );
        asset_count += 1;
    }
    for (name, bytes) in &audio_bufs {
        pkg = pkg.with_audio(name.clone(), open_bundle_audio(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (kind, name, bytes) in &ext_bufs {
        pkg = pkg.with_ext_asset(kind.clone(), name.clone(), bytes.as_slice());
        asset_count += 1;
    }

    let mirx_bytes = pkg.encode_mirx()?;
    let stem = manifest
        .module
        .name
        .as_deref()
        .or_else(|| entry_path.file_stem().and_then(|s| s.to_str()))
        .unwrap_or("module")
        .to_string();

    let out_mirx_hint = manifest
        .module
        .out_mirx
        .as_ref()
        .map(|p| resolve_rel(base_dir, p));
    let out_bind_hint = manifest
        .module
        .out_bind
        .as_ref()
        .map(|p| resolve_rel(base_dir, p));

    Ok(PackedModule {
        mirx_bytes,
        mrvm_bytes: mrvm_snapshot,
        bind_rs: compiled.bind_rs,
        watched_paths,
        resolved_extensions,
        stem,
        out_mirx_hint,
        out_bind_hint,
        asset_count,
        icu_invocations: icu.invocations,
        cache_hits: icu.cache_hits,
        summary: compiled.summary,
    })
}

/// Pack a declarative `mirvm.toml` manifest into a self-contained `.mirx` module bundle.
pub fn pack_manifest(manifest_path: &Path, opts: &PackOptions) -> Result<PackOutput, PackError> {
    if opts.no_bind && opts.out_bind.is_some() {
        return Err(PackError::Manifest(
            "`--no-bind` cannot be combined with `--bind`".to_string(),
        ));
    }

    let base_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let packed = pack_manifest_in_memory(manifest_path, opts)?;

    let out_mirx = opts
        .out_mirx
        .clone()
        .or(packed.out_mirx_hint)
        .unwrap_or_else(|| base_dir.join(format!("{}.mirx", packed.stem)));

    let out_bind = if opts.no_bind {
        None
    } else {
        opts.out_bind.clone().or(packed.out_bind_hint).or_else(|| {
            let mut p = out_mirx.clone();
            let bind_stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&packed.stem)
                .to_string();
            p.set_file_name(format!("{bind_stem}.bind.rs"));
            Some(p)
        })
    };

    write_output_file(&out_mirx, &packed.mirx_bytes)?;
    if let Some(mrvm_path) = &opts.out_mrvm {
        write_output_file(mrvm_path, &packed.mrvm_bytes)?;
    }
    if let Some(bind_path) = &out_bind {
        write_output_file(bind_path, packed.bind_rs.as_bytes())?;
    }

    Ok(PackOutput {
        out_mirx,
        out_mrvm: opts.out_mrvm.clone(),
        out_bind,
        mrvm_bytes_len: packed.mrvm_bytes.len(),
        mirx_bytes_len: packed.mirx_bytes.len(),
        asset_count: packed.asset_count,
        icu_invocations: packed.icu_invocations,
        cache_hits: packed.cache_hits,
        summary: packed.summary,
    })
}

/// Pack a single `.rs` entry directly with pre-encoded `.mirx` assets and i18n files.
pub fn pack_direct(req: &DirectPackRequest) -> Result<PackOutput, PackError> {
    if req.options.no_bind && req.options.out_bind.is_some() {
        return Err(PackError::Manifest(
            "`--no-bind` cannot be combined with `--bind`".to_string(),
        ));
    }
    let compiler = build_compiler(
        req.options.module_name_override.clone(),
        req.options.strip_previews,
        req.options.strip_reflection,
        req.options.extensions.iter().cloned(),
    )?;
    let compiled = compiler.compile_file(&req.entry)?;
    let mrvm_bytes_len = compiled.mrvm_bytes.len();
    let mrvm_snapshot = req
        .options
        .out_mrvm
        .is_some()
        .then(|| compiled.mrvm_bytes.clone());

    let mut i18n_entries: Vec<(Locale, String, String)> = Vec::new();
    for (loc_tag, path) in &req.i18n {
        let locale = parse_locale(loc_tag)?;
        let map = load_i18n_file(path)?;
        for (k, v) in map {
            i18n_entries.push((locale, k, v));
        }
    }

    let mut image_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(req.images.len());
    for (name, path) in &req.images {
        let bytes = std::fs::read(path).map_err(|err| PackError::Io {
            path: path.clone(),
            message: err.to_string(),
        })?;
        image_bufs.push((name.clone(), bytes));
    }
    let mut frames_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(req.frames.len());
    for (name, path) in &req.frames {
        let bytes = std::fs::read(path).map_err(|err| PackError::Io {
            path: path.clone(),
            message: err.to_string(),
        })?;
        frames_bufs.push((name.clone(), bytes));
    }
    let mut vector_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(req.vectors.len());
    for (name, path) in &req.vectors {
        let bytes = std::fs::read(path).map_err(|err| PackError::Io {
            path: path.clone(),
            message: err.to_string(),
        })?;
        vector_bufs.push((name.clone(), bytes));
    }
    let mut font_bufs: Vec<(String, u16, Vec<u8>)> = Vec::with_capacity(req.fonts.len());
    for (name, size_hint, path) in &req.fonts {
        let bytes = std::fs::read(path).map_err(|err| PackError::Io {
            path: path.clone(),
            message: err.to_string(),
        })?;
        font_bufs.push((name.clone(), *size_hint, bytes));
    }
    let mut audio_bufs: Vec<(String, Vec<u8>)> = Vec::with_capacity(req.audio.len());
    for (name, path) in &req.audio {
        let bytes = std::fs::read(path).map_err(|err| PackError::Io {
            path: path.clone(),
            message: err.to_string(),
        })?;
        audio_bufs.push((name.clone(), bytes));
    }

    let pack_limits = resolve_pack_limits(&req.options, None);
    let mut pkg = ModulePackage::new(compiled.mrvm_bytes).with_payload_limits(&pack_limits);
    let mut asset_count = 0usize;
    if !i18n_entries.is_empty() {
        pkg = pkg.with_i18n_entries(i18n_entries);
        asset_count += 1;
    }
    for (name, bytes) in &image_bufs {
        pkg = pkg.with_image(name.clone(), open_bundle_image(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (name, bytes) in &frames_bufs {
        pkg = pkg.with_frames(name.clone(), open_bundle_frames(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (name, bytes) in &vector_bufs {
        pkg = pkg.with_vector(name.clone(), open_bundle_vector(name, bytes, &pack_limits)?);
        asset_count += 1;
    }
    for (name, size_hint, bytes) in &font_bufs {
        pkg = pkg.with_font(
            name.clone(),
            *size_hint,
            open_bundle_font(name, bytes, &pack_limits)?,
        );
        asset_count += 1;
    }
    for (name, bytes) in &audio_bufs {
        pkg = pkg.with_audio(name.clone(), open_bundle_audio(name, bytes, &pack_limits)?);
        asset_count += 1;
    }

    let mirx_bytes = pkg.encode_mirx()?;
    let stem = req
        .entry
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");
    let out_mirx = req
        .options
        .out_mirx
        .clone()
        .unwrap_or_else(|| req.entry.with_extension("mirx"));
    let out_bind = if req.options.no_bind {
        None
    } else {
        req.options.out_bind.clone().or_else(|| {
            let mut p = out_mirx.clone();
            let bind_stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(stem)
                .to_string();
            p.set_file_name(format!("{bind_stem}.bind.rs"));
            Some(p)
        })
    };

    write_output_file(&out_mirx, &mirx_bytes)?;
    if let (Some(mrvm_path), Some(mrvm_bytes)) = (&req.options.out_mrvm, &mrvm_snapshot) {
        write_output_file(mrvm_path, mrvm_bytes)?;
    }
    if let Some(bind_path) = &out_bind {
        write_output_file(bind_path, compiled.bind_rs.as_bytes())?;
    }

    Ok(PackOutput {
        out_mirx,
        out_mrvm: req.options.out_mrvm.clone(),
        out_bind,
        mrvm_bytes_len,
        mirx_bytes_len: mirx_bytes.len(),
        asset_count,
        icu_invocations: 0,
        cache_hits: 0,
        summary: compiled.summary,
    })
}
