//! Standalone `.mirx` packager and inspector for compiled `MRVM` modules.
//!
//! Decouples `.mirx` container packaging from the `mircc` Rust compiler: any verified
//! `MRVM` bytecode buffer (from `mircc`, disk, or [`crate::ModuleBuilder`]) can be
//! packaged alone or alongside co-packaged `mirx` assets (`Font`, `Image`, `Scene`,
//! i18n overlay) into a self-contained `.mirx` file whose `BundleAssets` table stays
//! aligned with container chunk indices.

use alloc::borrow::Cow;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use mirui::core::i18n::Locale;
use mirui::render::FillRule;
use mirui::render::path::Path;
use mirui::render::scene::{MirxColor, Paint, SceneOp};
use mirui::types::Transform;
use mirx::document::{EditError, EncodeError, EncodeOptions};
use mirx::meta::{Meta, MetaEntry};

use crate::error::VerifyError;
use crate::format::{
    BundleAssetKind, CapabilityMask, VerifyLimits, append_bundle_assets, verify_module,
};

/// Errors produced while packaging or inspecting a `.mirx` module bundle.
#[derive(Debug)]
pub enum PackageError {
    Verify(VerifyError),
    Container(mirx::reader::ReadError),
    ModuleChunk(mirx::module::ModuleReadError),
    MissingModuleChunk,
    Edit(EditError),
    Encode(EncodeError),
    InvalidImage(&'static str),
    AlreadyBundled,
    DuplicateAsset(String),
    UnexpectedAssetChunk {
        name: String,
        expected: mirx::ChunkType,
        actual: Option<mirx::ChunkType>,
    },
    AmbiguousAssetChunk {
        name: String,
        expected: mirx::ChunkType,
        count: usize,
    },
    UnsupportedIndexedImage(String),
}

impl fmt::Display for PackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Verify(err) => write!(f, "MRVM verification failed: {err}"),
            Self::Container(err) => write!(f, "invalid MIRX container: {err:?}"),
            Self::ModuleChunk(err) => write!(f, "invalid MODULE chunk: {err:?}"),
            Self::MissingModuleChunk => write!(f, "MIRX file does not contain a MODULE chunk"),
            Self::Edit(err) => write!(f, "MIRX document edit failed: {err:?}"),
            Self::Encode(err) => write!(f, "MIRX encode failed: {err:?}"),
            Self::InvalidImage(msg) => write!(f, "invalid bundled image: {msg}"),
            Self::AlreadyBundled => write!(
                f,
                "MRVM module already contains BundleAssets entries; pass unbundled bytecode to ModulePackage"
            ),
            Self::DuplicateAsset(name) => write!(f, "duplicate bundled asset name: {name}"),
            Self::UnexpectedAssetChunk {
                name,
                expected,
                actual,
            } => match actual {
                Some(actual) => write!(
                    f,
                    "MIRX asset `{name}` expected {expected:?} chunk, found {actual:?}"
                ),
                None => write!(
                    f,
                    "MIRX asset `{name}` does not contain a {expected:?} chunk"
                ),
            },
            Self::AmbiguousAssetChunk {
                name,
                expected,
                count,
            } => write!(
                f,
                "MIRX asset `{name}` contains {count} {expected:?} chunks; expected exactly 1"
            ),
            Self::UnsupportedIndexedImage(name) => write!(
                f,
                "MIRX image asset `{name}` uses an indexed color format, which is not yet supported in ModulePackage"
            ),
        }
    }
}

impl core::error::Error for PackageError {}

impl From<VerifyError> for PackageError {
    fn from(value: VerifyError) -> Self {
        Self::Verify(value)
    }
}

impl From<mirx::reader::ReadError> for PackageError {
    fn from(value: mirx::reader::ReadError) -> Self {
        Self::Container(value)
    }
}

impl From<mirx::module::ModuleReadError> for PackageError {
    fn from(value: mirx::module::ModuleReadError) -> Self {
        Self::ModuleChunk(value)
    }
}

impl From<EditError> for PackageError {
    fn from(value: EditError) -> Self {
        Self::Edit(value)
    }
}

impl From<EncodeError> for PackageError {
    fn from(value: EncodeError) -> Self {
        Self::Encode(value)
    }
}

/// Summary report produced by inspecting an `MRVM` binary or `.mirx` module package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectReport {
    pub module_name: Option<String>,
    pub format_major: u16,
    pub format_minor: u16,
    pub abi_fingerprint: u64,
    pub capabilities: CapabilityMask,
    pub string_count: u16,
    pub const_count: u16,
    pub function_count: u16,
    pub model_count: u16,
    pub import_count: u16,
    pub export_count: u16,
    pub blueprint_count: u16,
    pub bundle_asset_count: u16,
    pub exports: Vec<String>,
}

/// Verify and inspect raw `MRVM` bytecode.
pub fn inspect_mrvm(mrvm_bytes: &[u8]) -> Result<InspectReport, PackageError> {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(mrvm_bytes, &limits)?;
    let mut exports = Vec::new();
    for i in 0..view.export_count() {
        if let Some(exp) = view.get_export(i)
            && let Some(name) = view.get_str(exp.name_str_idx)
        {
            exports.push(name.to_string());
        }
    }
    Ok(InspectReport {
        module_name: view.module_name().map(str::to_string),
        format_major: mirx::module::MODULE_FORMAT_MAJOR,
        format_minor: view.format_minor(),
        abi_fingerprint: view.abi_fingerprint,
        capabilities: view.capabilities,
        string_count: view.string_count(),
        const_count: view.const_count(),
        function_count: view.function_count(),
        model_count: view.model_count(),
        import_count: view.import_count(),
        export_count: view.export_count(),
        blueprint_count: view.blueprint_count(),
        bundle_asset_count: view.bundle_asset_count(),
        exports,
    })
}

/// Verify and inspect a `.mirx` package containing a `ChunkType::MODULE` chunk.
pub fn inspect_mirx(mirx_bytes: &[u8]) -> Result<InspectReport, PackageError> {
    let reader = mirx::Reader::open(mirx_bytes)?;
    let chunk = reader
        .primary()?
        .filter(|c| c.chunk_type() == mirx::ChunkType::MODULE)
        .or_else(|| {
            reader
                .chunks()
                .find(|c| c.chunk_type() == mirx::ChunkType::MODULE)
        })
        .ok_or(PackageError::MissingModuleChunk)?;
    let module = chunk.module()?.ok_or(PackageError::MissingModuleChunk)?;
    inspect_mrvm(module.bytes())
}

#[derive(Clone, Debug)]
enum PackagedAsset {
    Font {
        name: String,
        size_hint: u16,
        font: mirx::font::Font,
    },
    Image {
        name: String,
        width: u32,
        height: u32,
        format: mirx::image::ColorFormat,
        pixels: Vec<u8>,
    },
    Vector {
        name: String,
        scene: mirx::scene::Scene,
    },
    MirxImage {
        name: String,
        mirx_bytes: Vec<u8>,
    },
    MirxFont {
        name: String,
        size_hint: u16,
        mirx_bytes: Vec<u8>,
    },
    MirxVector {
        name: String,
        mirx_bytes: Vec<u8>,
    },
}

enum ResolvedMirxAsset<'a> {
    Chunk(mirx::ChunkRef<'a>),
    FlatImage(mirx::image::ImageView<'a>),
}

fn resolve_mirx_asset<'a>(
    name: &str,
    expected: mirx::ChunkType,
    mirx_bytes: &'a [u8],
) -> Result<ResolvedMirxAsset<'a>, PackageError> {
    let reader = mirx::Reader::open(mirx_bytes)?;
    if let Some(flat) = reader.flat_image() {
        if expected != mirx::ChunkType::IMAGE {
            return Err(PackageError::UnexpectedAssetChunk {
                name: String::from(name),
                expected,
                actual: Some(mirx::ChunkType::IMAGE),
            });
        }
        if flat.format().indexed_bit_depth().is_some() {
            return Err(PackageError::UnsupportedIndexedImage(String::from(name)));
        }
        return Ok(ResolvedMirxAsset::FlatImage(flat));
    }

    let mut matched: Option<mirx::ChunkRef<'a>> = None;
    let mut match_count: usize = 0;
    for chunk in reader.chunks() {
        if chunk.chunk_type() == expected {
            match_count += 1;
            if matched.is_none() {
                matched = Some(chunk);
            }
        }
    }

    match match_count {
        0 => {
            let actual = reader
                .primary()?
                .map(|c| c.chunk_type())
                .or_else(|| reader.chunks().next().map(|c| c.chunk_type()));
            Err(PackageError::UnexpectedAssetChunk {
                name: String::from(name),
                expected,
                actual,
            })
        }
        1 => {
            let chunk = matched.expect("match_count == 1");
            if expected == mirx::ChunkType::IMAGE {
                let image = chunk
                    .image()
                    .map_err(|_| PackageError::InvalidImage("invalid MIRX image payload"))?
                    .ok_or_else(|| PackageError::UnexpectedAssetChunk {
                        name: String::from(name),
                        expected,
                        actual: Some(chunk.chunk_type()),
                    })?;
                if image
                    .surface()
                    .sample_layout()
                    .color_format()
                    .is_some_and(|fmt| fmt.indexed_bit_depth().is_some())
                {
                    return Err(PackageError::UnsupportedIndexedImage(String::from(name)));
                }
            }
            Ok(ResolvedMirxAsset::Chunk(chunk))
        }
        count => Err(PackageError::AmbiguousAssetChunk {
            name: String::from(name),
            expected,
            count,
        }),
    }
}

/// Builder that packages compiled `MRVM` bytecode and optional co-packaged `mirx`
/// assets (`Font`, `Image`, `Scene`, `Path`, i18n overlay) into a single `.mirx` container.
#[derive(Clone, Debug)]
pub struct ModulePackage {
    mrvm_bytes: Vec<u8>,
    i18n_overlay: Vec<(Locale, String, String)>,
    assets: Vec<PackagedAsset>,
}

impl ModulePackage {
    /// Start packaging a verified `MRVM` bytecode buffer.
    pub fn new(mrvm_bytes: Vec<u8>) -> Self {
        Self {
            mrvm_bytes,
            i18n_overlay: Vec::new(),
            assets: Vec::new(),
        }
    }

    /// Attach one co-packaged i18n overlay entry `(locale, key, value)`.
    pub fn with_i18n(
        mut self,
        locale: Locale,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.i18n_overlay.push((locale, key.into(), value.into()));
        self
    }

    /// Extend the co-packaged i18n overlay with `(locale, key, value)` entries.
    pub fn with_i18n_entries<I, K, V>(mut self, entries: I) -> Self
    where
        I: IntoIterator<Item = (Locale, K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.i18n_overlay
            .extend(entries.into_iter().map(|(l, k, v)| (l, k.into(), v.into())));
        self
    }

    /// Co-package a [`mirx::font::Font`] as `ChunkType::FONT` with nominal pixel `size_hint`.
    pub fn with_font(
        mut self,
        name: impl Into<String>,
        size_hint: u16,
        font: mirx::font::Font,
    ) -> Self {
        self.assets.push(PackagedAsset::Font {
            name: name.into(),
            size_hint,
            font,
        });
        self
    }

    /// Co-package packed RGBA8888 image pixels as `ChunkType::IMAGE`.
    pub fn with_image_rgba(
        self,
        name: impl Into<String>,
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    ) -> Self {
        self.with_image(
            name,
            width,
            height,
            mirx::image::ColorFormat::RGBA8888,
            pixels,
        )
    }

    /// Co-package packed image pixels of the given [`mirx::image::ColorFormat`] as `ChunkType::IMAGE`.
    pub fn with_image(
        mut self,
        name: impl Into<String>,
        width: u32,
        height: u32,
        format: mirx::image::ColorFormat,
        pixels: Vec<u8>,
    ) -> Self {
        self.assets.push(PackagedAsset::Image {
            name: name.into(),
            width,
            height,
            format,
            pixels,
        });
        self
    }

    /// Co-package a [`mirx::scene::Scene`] as `ChunkType::VECTOR`.
    pub fn with_vector(mut self, name: impl Into<String>, scene: mirx::scene::Scene) -> Self {
        self.assets.push(PackagedAsset::Vector {
            name: name.into(),
            scene,
        });
        self
    }

    /// Co-package a mirui vector [`Path`] (e.g. from `path!` or `Path::from_owned`)
    /// directly as a `ChunkType::VECTOR` icon/graphic asset without boilerplate scene wrapping.
    pub fn with_path(self, name: impl Into<String>, path: &Path) -> Self {
        let op: mirx::scene::SceneOp = SceneOp::FillPath {
            path: path.clone(),
            transform: Transform::IDENTITY,
            paint: Paint::Color(MirxColor::rgba(255, 255, 255, 255)),
            opa: 255,
            fill_rule: FillRule::NonZero,
        }
        .into();
        self.with_vector(name, mirx::scene::Scene::from_ops(alloc::vec![op]))
    }

    /// Graft a pre-encoded `.mirx` image container (flat or chunked) directly
    /// into this bundle as `ChunkType::IMAGE` without decoding or re-encoding.
    pub fn with_mirx_image(mut self, name: impl Into<String>, mirx_bytes: Vec<u8>) -> Self {
        self.assets.push(PackagedAsset::MirxImage {
            name: name.into(),
            mirx_bytes,
        });
        self
    }

    /// Graft a pre-encoded `.mirx` font container directly into this bundle as
    /// `ChunkType::FONT` with nominal pixel `size_hint` without re-encoding.
    pub fn with_mirx_font(
        mut self,
        name: impl Into<String>,
        size_hint: u16,
        mirx_bytes: Vec<u8>,
    ) -> Self {
        self.assets.push(PackagedAsset::MirxFont {
            name: name.into(),
            size_hint,
            mirx_bytes,
        });
        self
    }

    /// Graft a pre-encoded `.mirx` vector container directly into this bundle
    /// as `ChunkType::VECTOR` without decoding or re-encoding.
    pub fn with_mirx_vector(mut self, name: impl Into<String>, mirx_bytes: Vec<u8>) -> Self {
        self.assets.push(PackagedAsset::MirxVector {
            name: name.into(),
            mirx_bytes,
        });
        self
    }

    /// Encode this module and all attached assets into a complete `.mirx` file
    /// with `ChunkType::MODULE` as its primary chunk.
    pub fn encode_mirx(self) -> Result<Vec<u8>, PackageError> {
        let limits = VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..VerifyLimits::default()
        };
        let view = verify_module(&self.mrvm_bytes, &limits)?;

        let has_assets = !self.i18n_overlay.is_empty() || !self.assets.is_empty();
        if !has_assets {
            let mut doc = mirx::Document::new();
            let mod_id = doc.push_module(self.mrvm_bytes)?;
            doc.set_primary(mod_id)?;
            return Ok(doc.encode(&EncodeOptions::default())?);
        }

        if view.bundle_asset_count() > 0 {
            return Err(PackageError::AlreadyBundled);
        }

        // Pre-resolve and validate grafted `.mirx` assets before writing `BundleAssets`.
        let mut resolved_mirx: Vec<Option<ResolvedMirxAsset<'_>>> =
            Vec::with_capacity(self.assets.len());
        for asset in &self.assets {
            let resolved = match asset {
                PackagedAsset::MirxImage { name, mirx_bytes } => Some(resolve_mirx_asset(
                    name,
                    mirx::ChunkType::IMAGE,
                    mirx_bytes,
                )?),
                PackagedAsset::MirxFont {
                    name, mirx_bytes, ..
                } => Some(resolve_mirx_asset(name, mirx::ChunkType::FONT, mirx_bytes)?),
                PackagedAsset::MirxVector { name, mirx_bytes } => Some(resolve_mirx_asset(
                    name,
                    mirx::ChunkType::VECTOR,
                    mirx_bytes,
                )?),
                _ => None,
            };
            resolved_mirx.push(resolved);
        }

        // Chunk 0 is MODULE; subsequent chunks are numbered 1, 2, ... in push order.
        let mut entries: Vec<(BundleAssetKind, &str, u16, u16)> = Vec::new();
        let mut next_chunk_idx: u16 = 1;
        if !self.i18n_overlay.is_empty() {
            entries.push((BundleAssetKind::I18n, "i18n_overlay", next_chunk_idx, 0));
            next_chunk_idx = next_chunk_idx
                .checked_add(1)
                .ok_or(PackageError::Verify(VerifyError::InvalidSectionTable))?;
        }
        for asset in &self.assets {
            let (kind, name, size_hint) = match asset {
                PackagedAsset::Font {
                    name, size_hint, ..
                }
                | PackagedAsset::MirxFont {
                    name, size_hint, ..
                } => (BundleAssetKind::Font, name.as_str(), *size_hint),
                PackagedAsset::Image { name, .. } | PackagedAsset::MirxImage { name, .. } => {
                    (BundleAssetKind::Image, name.as_str(), 0)
                }
                PackagedAsset::Vector { name, .. } | PackagedAsset::MirxVector { name, .. } => {
                    (BundleAssetKind::Vector, name.as_str(), 0)
                }
            };
            if entries.iter().any(|(k, n, _, _)| *k == kind && *n == name) {
                return Err(PackageError::DuplicateAsset(String::from(name)));
            }
            entries.push((kind, name, next_chunk_idx, size_hint));
            next_chunk_idx = next_chunk_idx
                .checked_add(1)
                .ok_or(PackageError::Verify(VerifyError::InvalidSectionTable))?;
        }

        let patched_mrvm = append_bundle_assets(&self.mrvm_bytes, &entries)?;

        let mut doc = mirx::Document::new();
        let mod_id = doc.push_module(patched_mrvm)?;
        doc.set_primary(mod_id)?;

        if !self.i18n_overlay.is_empty() {
            let meta_entries = self
                .i18n_overlay
                .iter()
                .map(|(loc, k, v)| MetaEntry::text(format!("{}:{k}", loc.code()), v.clone()))
                .collect();
            doc.push_meta(&Meta::from_entries(meta_entries))?;
        }

        for (asset, grafted) in self.assets.iter().zip(resolved_mirx) {
            match asset {
                PackagedAsset::Font { font, .. } => {
                    doc.push_font(font)?;
                }
                PackagedAsset::Image {
                    width,
                    height,
                    format,
                    pixels,
                    ..
                } => {
                    let stride = format
                        .minimum_stride(*width)
                        .ok_or(PackageError::InvalidImage("image stride overflow"))?;
                    let img = mirx::image::ImageAsset::new(
                        *width,
                        *height,
                        *format,
                        stride,
                        Cow::Borrowed(pixels.as_slice()),
                    );
                    doc.push_image(&img)?;
                }
                PackagedAsset::Vector { scene, .. } => {
                    doc.push_vector(scene)?;
                }
                PackagedAsset::MirxImage { .. }
                | PackagedAsset::MirxFont { .. }
                | PackagedAsset::MirxVector { .. } => {
                    match grafted.expect("pre-resolved MIRX asset") {
                        ResolvedMirxAsset::Chunk(chunk) => {
                            doc.push_chunk_ref(chunk)?;
                        }
                        ResolvedMirxAsset::FlatImage(flat) => {
                            doc.push_image(&flat)?;
                        }
                    }
                }
            }
        }

        Ok(doc.encode(&EncodeOptions::default())?)
    }
}
