//! Declarative `mirvm.toml` manifest schema, validation, and i18n table loading.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use mirui::core::i18n::Locale;
use serde::Deserialize;

use super::PackError;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub module: ModuleSection,
    #[serde(default)]
    pub i18n: BTreeMap<String, PathBuf>,
    #[serde(default)]
    pub assets: AssetsSection,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModuleSection {
    pub name: Option<String>,
    pub entry: PathBuf,
    pub out_mirx: Option<PathBuf>,
    pub out_bind: Option<PathBuf>,
    #[serde(default)]
    pub extensions: Vec<PathBuf>,
    #[serde(default)]
    pub strip_previews: bool,
    #[serde(default)]
    pub strip_reflection: bool,
    /// Optional MIRX payload limit profile (`"host"` or `"embedded"`).
    /// Defaults to `"host"` when omitted.
    #[serde(default)]
    pub profile: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetsSection {
    #[serde(default)]
    pub images: BTreeMap<String, ImageAssetSpec>,
    #[serde(default)]
    pub vectors: BTreeMap<String, VectorAssetSpec>,
    #[serde(default)]
    pub fonts: BTreeMap<String, FontAssetSpec>,
    #[serde(default)]
    pub frames: BTreeMap<String, FramesAssetSpec>,
    #[serde(default)]
    pub audio: BTreeMap<String, AudioAssetSpec>,
    #[serde(default)]
    pub ext: BTreeMap<String, ExtAssetSpec>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioAssetSpec {
    pub mirx: Option<PathBuf>,
    pub src: Option<PathBuf>,
    pub sample_rate: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtAssetSpec {
    pub kind: String,
    pub mirx: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageAssetSpec {
    pub mirx: Option<PathBuf>,
    pub src: Option<PathBuf>,
    pub format: Option<String>,
    pub coding: Option<String>,
    pub quality: Option<u8>,
    pub stride_align: Option<u32>,
    pub dither: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VectorAssetSpec {
    pub mirx: Option<PathBuf>,
    pub src: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FramesAssetSpec {
    pub mirx: Option<PathBuf>,
    pub src: Option<PathBuf>,
    pub format: Option<String>,
    pub timebase: Option<u32>,
    pub default_duration: Option<u32>,
    pub play_count: Option<u32>,
    pub max_delta_frames: Option<u16>,
    pub tile: Option<String>,
    pub input_align: Option<u32>,
    pub quality: Option<u8>,
}

impl FramesAssetSpec {
    pub(crate) fn options(&self) -> [(&'static str, Option<String>); 8] {
        [
            ("--format", self.format.clone()),
            ("--timebase", self.timebase.map(|v| v.to_string())),
            (
                "--default-duration",
                self.default_duration.map(|v| v.to_string()),
            ),
            ("--play-count", self.play_count.map(|v| v.to_string())),
            (
                "--max-delta-frames",
                self.max_delta_frames.map(|v| v.to_string()),
            ),
            ("--tile", self.tile.clone()),
            ("--input-align", self.input_align.map(|v| v.to_string())),
            ("--quality", self.quality.map(|v| v.to_string())),
        ]
    }

    fn validate(&self, name: &str) -> Result<(), PackError> {
        let invalid = |message: &str| PackError::Manifest(format!("frames `{name}` {message}"));
        if self.mirx.is_some() == self.src.is_some() {
            return Err(invalid("must specify exactly one of `mirx` or `src`"));
        }
        if self.mirx.is_some() && self.options().iter().any(|(_, value)| value.is_some()) {
            return Err(invalid("cannot specify transcoding options with `mirx`"));
        }
        if let Some(format) = self.format.as_deref()
            && !matches!(
                format,
                "rgb565" | "rgb565-swapped" | "rgb888" | "xrgb8888" | "rgba8888" | "bgra8888"
            )
        {
            return Err(invalid("has unsupported `format`"));
        }
        if self.timebase.is_some_and(|v| !(1..=1_000_000).contains(&v)) {
            return Err(invalid("`timebase` must be in 1..=1000000"));
        }
        if self.default_duration == Some(0) {
            return Err(invalid("`default_duration` must be positive"));
        }
        if self.tile.as_deref().is_some_and(|tile| {
            !tile.eq_ignore_ascii_case("none")
                && !tile.split_once(['x', 'X']).is_some_and(|(w, h)| {
                    [w, h].iter().all(|v| v.parse::<u32>().is_ok_and(|v| v > 0))
                })
        }) {
            return Err(invalid(
                "`tile` must be WIDTHxHEIGHT with positive dimensions or none",
            ));
        }
        if self.input_align.is_some_and(|v| !v.is_power_of_two()) {
            return Err(invalid("`input_align` must be a power of two"));
        }
        if self.quality.is_some_and(|v| !(1..=100).contains(&v)) {
            return Err(invalid("`quality` must be in 1..=100"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FontAssetSpec {
    pub mirx: Option<PathBuf>,
    pub src: Option<PathBuf>,
    pub size: u16,
    pub bit_depth: Option<u8>,
    pub format: Option<String>,
    pub spread: Option<u16>,
    pub min_ppem: Option<u16>,
    pub max_ppem: Option<u16>,
    pub charset: Option<String>,
    pub charset_file: Option<PathBuf>,
    pub extra_chars: Option<String>,
}

impl Manifest {
    pub fn from_file(path: &Path) -> Result<Self, PackError> {
        let text = std::fs::read_to_string(path).map_err(|err| PackError::Io {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        Self::from_toml_str(&text, &path.display().to_string())
    }

    pub fn from_toml_str(text: &str, label: &str) -> Result<Self, PackError> {
        let manifest: Self =
            toml::from_str(text).map_err(|err| PackError::Manifest(format!("{label}: {err}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Generate a read-only `assets.rs` constant module from this manifest's `[assets]` tables.
    pub fn generate_assets_rs(&self) -> String {
        let mut out = String::from(
            "// Auto-generated from mirvm.toml — read-only typed asset name constants.\n",
        );
        let emit_group = |out: &mut String, mod_name: &str, names: &[&str]| {
            if names.is_empty() {
                return;
            }
            out.push_str(&format!("\npub mod {mod_name} {{\n"));
            for &name in names {
                let const_name = sanitize_const_ident(name);
                out.push_str(&format!("    pub const {const_name}: &str = {name:?};\n"));
            }
            out.push_str("}\n");
        };
        let images: Vec<&str> = self.assets.images.keys().map(String::as_str).collect();
        let vectors: Vec<&str> = self.assets.vectors.keys().map(String::as_str).collect();
        let fonts: Vec<&str> = self.assets.fonts.keys().map(String::as_str).collect();
        let frames: Vec<&str> = self.assets.frames.keys().map(String::as_str).collect();
        let audio: Vec<&str> = self.assets.audio.keys().map(String::as_str).collect();
        emit_group(&mut out, "images", &images);
        emit_group(&mut out, "vectors", &vectors);
        emit_group(&mut out, "fonts", &fonts);
        emit_group(&mut out, "frames", &frames);
        emit_group(&mut out, "audio", &audio);

        let mut ext_by_kind: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for (name, spec) in &self.assets.ext {
            let group = sanitize_mod_ident(&spec.kind);
            ext_by_kind.entry(group).or_default().push(name.as_str());
        }
        for (group, names) in &ext_by_kind {
            emit_group(&mut out, group, names);
        }
        out
    }

    pub fn validate(&self) -> Result<(), PackError> {
        if self.module.entry.as_os_str().is_empty() {
            return Err(PackError::Manifest(
                "`[module].entry` must not be empty".to_string(),
            ));
        }
        if let Some(profile) = self.module.profile.as_deref()
            && !matches!(profile, "host" | "embedded")
        {
            return Err(PackError::Manifest(format!(
                "`[module].profile` must be \"host\" or \"embedded\", got \"{profile}\""
            )));
        }
        for (name, spec) in &self.assets.images {
            spec.validate(name)?;
        }
        for (name, spec) in &self.assets.vectors {
            spec.validate(name)?;
        }
        for (name, spec) in &self.assets.frames {
            spec.validate(name)?;
        }
        for (name, spec) in &self.assets.fonts {
            spec.validate(name)?;
        }
        for (name, spec) in &self.assets.audio {
            spec.validate(name)?;
        }
        for (name, spec) in &self.assets.ext {
            spec.validate(name)?;
        }
        Ok(())
    }

    pub fn has_raw_sources(&self) -> bool {
        self.assets.images.values().any(|s| s.src.is_some())
            || self.assets.vectors.values().any(|s| s.src.is_some())
            || self.assets.fonts.values().any(|s| s.src.is_some())
            || self.assets.frames.values().any(|s| s.src.is_some())
            || self.assets.audio.values().any(|s| s.src.is_some())
    }
}

impl ImageAssetSpec {
    fn validate(&self, name: &str) -> Result<(), PackError> {
        match (&self.mirx, &self.src) {
            (Some(_), Some(_)) => {
                return Err(PackError::Manifest(format!(
                    "image `{name}` cannot specify both `mirx` and `src`"
                )));
            }
            (None, None) => {
                return Err(PackError::Manifest(format!(
                    "image `{name}` must specify either `mirx` or `src`"
                )));
            }
            (Some(_), None) => {
                if self.format.is_some()
                    || self.coding.is_some()
                    || self.quality.is_some()
                    || self.stride_align.is_some()
                    || self.dither.is_some()
                {
                    return Err(PackError::Manifest(format!(
                        "pre-encoded image `{name}` (`mirx = ...`) cannot specify `icu` transcoding options"
                    )));
                }
            }
            (None, Some(_)) => {
                if let Some(coding) = &self.coding {
                    match coding.as_str() {
                        "raw"
                        | "pixel"
                        | "rle"
                        | "lz4"
                        | "frequency-reversible"
                        | "frequency-quantized" => {}
                        other => {
                            return Err(PackError::Manifest(format!(
                                "image `{name}` has unsupported `coding = \"{other}\"` \
                                 (expected raw|pixel|rle|lz4|frequency-reversible|frequency-quantized)"
                            )));
                        }
                    }
                }
                if let Some(q) = self.quality {
                    if !(1..=100).contains(&q) {
                        return Err(PackError::Manifest(format!(
                            "image `{name}` `quality` must be in 1..=100, got {q}"
                        )));
                    }
                    if self.coding.as_deref() != Some("frequency-quantized") {
                        return Err(PackError::Manifest(format!(
                            "image `{name}` `quality` requires `coding = \"frequency-quantized\"`"
                        )));
                    }
                }
                if let Some(align) = self.stride_align
                    && (align == 0 || !align.is_power_of_two())
                {
                    return Err(PackError::Manifest(format!(
                        "image `{name}` `stride_align` must be a power of two, got {align}"
                    )));
                }
                if let Some(dither) = self.dither
                    && !(1..=30).contains(&dither)
                {
                    return Err(PackError::Manifest(format!(
                        "image `{name}` `dither` must be in 1..=30, got {dither}"
                    )));
                }
            }
        }
        Ok(())
    }
}

impl VectorAssetSpec {
    fn validate(&self, name: &str) -> Result<(), PackError> {
        match (&self.mirx, &self.src) {
            (Some(_), Some(_)) => Err(PackError::Manifest(format!(
                "vector `{name}` cannot specify both `mirx` and `src`"
            ))),
            (None, None) => Err(PackError::Manifest(format!(
                "vector `{name}` must specify either `mirx` or `src`"
            ))),
            _ => Ok(()),
        }
    }
}

impl FontAssetSpec {
    fn validate(&self, name: &str) -> Result<(), PackError> {
        if self.size == 0 {
            return Err(PackError::Manifest(format!(
                "font `{name}` `size` must be greater than 0"
            )));
        }
        match (&self.mirx, &self.src) {
            (Some(_), Some(_)) => {
                return Err(PackError::Manifest(format!(
                    "font `{name}` cannot specify both `mirx` and `src`"
                )));
            }
            (None, None) => {
                return Err(PackError::Manifest(format!(
                    "font `{name}` must specify either `mirx` or `src`"
                )));
            }
            (Some(_), None) => {
                if self.bit_depth.is_some()
                    || self.format.is_some()
                    || self.spread.is_some()
                    || self.min_ppem.is_some()
                    || self.max_ppem.is_some()
                    || self.charset.is_some()
                    || self.charset_file.is_some()
                    || self.extra_chars.is_some()
                {
                    return Err(PackError::Manifest(format!(
                        "pre-encoded font `{name}` (`mirx = ...`) cannot specify `icu` baking options"
                    )));
                }
            }
            (None, Some(_)) => {
                if self.charset.is_some() && self.charset_file.is_some() {
                    return Err(PackError::Manifest(format!(
                        "font `{name}` cannot specify both `charset` and `charset_file`"
                    )));
                }
                let fmt = self.format.as_deref().unwrap_or("sdf");
                match fmt {
                    "sdf" => {
                        if let Some(bd) = self.bit_depth
                            && bd != 8
                        {
                            return Err(PackError::Manifest(format!(
                                "font `{name}` with `format = \"sdf\"` requires `bit_depth = 8`, got {bd}"
                            )));
                        }
                    }
                    "gray" => {
                        if let Some(bd) = self.bit_depth
                            && !matches!(bd, 1 | 2 | 4 | 8)
                        {
                            return Err(PackError::Manifest(format!(
                                "font `{name}` with `format = \"gray\"` requires `bit_depth` in {{1, 2, 4, 8}}, got {bd}"
                            )));
                        }
                    }
                    other => {
                        return Err(PackError::Manifest(format!(
                            "font `{name}` has unsupported `format = \"{other}\"` (expected sdf|gray)"
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn resolve_rel(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

/// Parse a locale tag (e.g. `"en"`, `"en-US"`, `"zh"`, `"zh-CN"`, `"ja"`) into `Locale`.
pub(crate) fn parse_locale(tag: &str) -> Result<Locale, PackError> {
    Locale::from_tag(tag).ok_or_else(|| {
        PackError::Manifest(format!(
            "unsupported i18n locale tag `{tag}` (expected e.g. en, en-US, zh, zh-CN, ja)"
        ))
    })
}

/// Load a `.toml` or `.json` i18n dictionary into sorted `(key, value)` pairs.
/// Nested tables/objects are flattened with `.` separators (e.g. `[hud]\ntitle = "X"` -> `"hud.title"`).
pub(crate) fn load_i18n_file(path: &Path) -> Result<BTreeMap<String, String>, PackError> {
    let text = std::fs::read_to_string(path).map_err(|err| PackError::Io {
        path: path.to_path_buf(),
        message: err.to_string(),
    })?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut out = BTreeMap::new();
    match ext.as_str() {
        "json" => {
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|err| PackError::Manifest(format!("{}: {err}", path.display())))?;
            flatten_json("", &value, &mut out, path)?;
        }
        "toml" | "" => {
            let value: toml::Value = toml::from_str(&text)
                .map_err(|err| PackError::Manifest(format!("{}: {err}", path.display())))?;
            flatten_toml("", &value, &mut out, path)?;
        }
        other => {
            return Err(PackError::Manifest(format!(
                "unsupported i18n file extension `.{other}` on {} (expected .toml or .json)",
                path.display()
            )));
        }
    }
    Ok(out)
}

fn flatten_toml(
    prefix: &str,
    value: &toml::Value,
    out: &mut BTreeMap<String, String>,
    path: &Path,
) -> Result<(), PackError> {
    match value {
        toml::Value::Table(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_toml(&next, v, out, path)?;
            }
            Ok(())
        }
        toml::Value::String(s) => {
            if prefix.is_empty() {
                return Err(PackError::Manifest(format!(
                    "{}: root must be a table of key/value pairs",
                    path.display()
                )));
            }
            out.insert(prefix.to_string(), s.clone());
            Ok(())
        }
        other => Err(PackError::Manifest(format!(
            "{}: i18n key `{prefix}` must be a string or nested table, found {}",
            path.display(),
            other.type_str()
        ))),
    }
}

fn flatten_json(
    prefix: &str,
    value: &serde_json::Value,
    out: &mut BTreeMap<String, String>,
    path: &Path,
) -> Result<(), PackError> {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let next = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_json(&next, v, out, path)?;
            }
            Ok(())
        }
        serde_json::Value::String(s) => {
            if prefix.is_empty() {
                return Err(PackError::Manifest(format!(
                    "{}: root must be a JSON object of key/value pairs",
                    path.display()
                )));
            }
            out.insert(prefix.to_string(), s.clone());
            Ok(())
        }
        _ => Err(PackError::Manifest(format!(
            "{}: i18n key `{prefix}` must be a string or nested object",
            path.display()
        ))),
    }
}

impl ExtAssetSpec {
    fn validate(&self, name: &str) -> Result<(), PackError> {
        if self.kind.trim().is_empty() {
            return Err(PackError::Manifest(format!(
                "ext asset `{name}` must specify a non-empty `kind`"
            )));
        }
        if self.mirx.as_os_str().is_empty() {
            return Err(PackError::Manifest(format!(
                "ext asset `{name}` must specify a non-empty `mirx` path"
            )));
        }
        Ok(())
    }
}

impl AudioAssetSpec {
    fn validate(&self, name: &str) -> Result<(), PackError> {
        match (&self.mirx, &self.src) {
            (Some(_), Some(_)) => Err(PackError::Manifest(format!(
                "audio `{name}` cannot specify both `mirx` and `src`"
            ))),
            (None, None) => Err(PackError::Manifest(format!(
                "audio `{name}` must specify either `mirx` or `src`"
            ))),
            (Some(_), None) => {
                if self.sample_rate.is_some() {
                    return Err(PackError::Manifest(format!(
                        "pre-encoded audio `{name}` (`mirx = ...`) cannot specify `sample_rate`"
                    )));
                }
                Ok(())
            }
            (None, Some(_)) => {
                if let Some(sr) = self.sample_rate
                    && !(8_000..=48_000).contains(&sr)
                {
                    return Err(PackError::Manifest(format!(
                        "audio `{name}` `sample_rate` must be in 8000..=48000, got {sr}"
                    )));
                }
                Ok(())
            }
        }
    }
}

fn sanitize_const_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

fn sanitize_mod_ident(kind: &str) -> String {
    let mut out = String::with_capacity(kind.len());
    for ch in kind.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}
