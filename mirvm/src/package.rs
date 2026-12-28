//! Standalone `.mirx` packager and inspector for compiled `MRVM` modules.
//!
//! Decouples `.mirx` container packaging from the `mircc` Rust compiler: any verified
//! `MRVM` bytecode buffer (from `mircc`, disk, or [`crate::format::ModuleBuilder`]) can
//! be packaged alone or alongside typed `mirx` assets ([`BundleFont`], [`BundleImage`],
//! [`BundleVector`], [`BundleFrames`], i18n overlay) into a self-contained `.mirx` file whose
//! `BundleAssets` table stays aligned with container chunk indices.
//!
//! Borrowed MIRX views (`mirx::image::ImageView`, `mirx::image::FlatImageView`,
//! `mirx::font::FontView`, `mirx::scene::VectorView`, `mirx::frames::FramesView`) are grafted directly without
//! decoding, re-encoding, or copying their encoded payloads.

use alloc::borrow::Cow;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use mirui::core::i18n::Locale;
use mirui::render::FillRule;
use mirui::render::frames::FramesPlan;
use mirui::render::paint::Paint;
use mirui::render::path::Path;
use mirui::render::scene::SceneOp;
use mirui::types::{Color, Transform};
use mirx::ChunkFlags;
use mirx::audio::AudioView;
use mirx::document::{EditError, EncodeError, EncodeOptions};
use mirx::extension::{Extension, Policy, Relocation};
use mirx::font::{Font, FontView};
use mirx::frames::{EncodedFrames, FramesView};
use mirx::image::{
    ColorFormat, EncodedImageAsset, FlatImageAsset, FlatImageView, ImageView, SurfaceView,
};
use mirx::meta::{Meta, MetaEntry};
use mirx::reader::PayloadLimits;
use mirx::scene::{Scene, VectorView};
use mirx::{ChunkType, Reader};

use crate::error::VerifyError;
use crate::format::{
    BundleAssetKind, CapabilityMask, SectionKind, VerifyLimits, append_bundle_assets, verify_module,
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
    InvalidFrames(String),
    InvalidImage(&'static str),
    InvalidAsset(String),
    AlreadyBundled,
    DuplicateAsset(String),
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
            Self::InvalidFrames(name) => {
                write!(f, "invalid or unsupported bundled FRAMES asset `{name}`")
            }
            Self::InvalidImage(msg) => write!(f, "invalid bundled image: {msg}"),
            Self::InvalidAsset(msg) => write!(f, "invalid MIRX asset container: {msg}"),
            Self::AlreadyBundled => write!(
                f,
                "MRVM module already contains BundleAssets entries; pass unbundled bytecode to ModulePackage"
            ),
            Self::DuplicateAsset(name) => write!(f, "duplicate bundled asset name: {name}"),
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
    /// Complete executable size including the directory and checksum.
    pub module_bytes: usize,
    /// Nonempty known sections in file order, excluding padding.
    pub section_bytes: Vec<(SectionKind, usize)>,
    /// Instruction words stored in the code section.
    pub instruction_count: usize,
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
    pub reflection_type_count: u16,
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
    let reflection_type_count = crate::reflect::ModelTypesSchema::decode(view.model_types_bytes())
        .map_or(0, |s| s.types.len() as u16);
    Ok(InspectReport {
        module_bytes: view.bytes().len(),
        section_bytes: view.section_sizes().collect(),
        instruction_count: view.code_bytes().len() / 4,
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
        reflection_type_count,
        exports,
    })
}

/// Verify and inspect a `.mirx` package containing a `ChunkType::MODULE` chunk.
pub fn inspect_mirx(mirx_bytes: &[u8]) -> Result<InspectReport, PackageError> {
    let reader = mirx::Reader::open_with(
        mirx_bytes,
        &mirx::reader::ReadOptions::host().allow_unknown_critical(),
    )?;
    let chunk = reader
        .primary()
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

fn single_chunk_from_reader<'a>(
    expected: ChunkType,
    reader: &Reader<'a>,
) -> Result<mirx::ChunkRef<'a>, PackageError> {
    if reader.flat_image().is_some() {
        return Err(PackageError::InvalidAsset(format!(
            "expected {expected:?} chunk, found FLAT IMAGE"
        )));
    }
    let mut matched = None;
    let mut count = 0usize;
    for chunk in reader.chunks() {
        if chunk.chunk_type() == expected {
            count += 1;
            if matched.is_none() {
                matched = Some(chunk);
            }
        }
    }
    match count {
        0 => Err(PackageError::InvalidAsset(format!(
            "missing {expected:?} chunk"
        ))),
        1 => Ok(matched.expect("count == 1")),
        n => Err(PackageError::InvalidAsset(format!(
            "expected 1 {expected:?} chunk, found {n}"
        ))),
    }
}

fn open_single_chunk<'a>(
    expected: ChunkType,
    bytes: &'a [u8],
    limits: &PayloadLimits,
) -> Result<mirx::ChunkRef<'a>, PackageError> {
    let options = mirx::reader::ReadOptions::new().with_payload_limits(limits);
    let reader = Reader::open_with(bytes, &options)?;
    single_chunk_from_reader(expected, &reader)
}

#[derive(Clone, Debug)]
enum FontPayload<'a> {
    Owned(Font),
    View(FontView<'a>),
}

/// Typed `FONT` asset input for [`ModulePackage::with_font`].
#[derive(Clone, Debug)]
pub struct BundleFont<'a> {
    payload: FontPayload<'a>,
    flags: ChunkFlags,
}

impl<'a> BundleFont<'a> {
    /// Open a pre-encoded `.mirx` font container for zero-reencode grafting
    /// using [`PayloadLimits::EMBEDDED`].
    pub fn from_mirx(bytes: &'a [u8]) -> Result<Self, PackageError> {
        Self::from_mirx_with(bytes, &PayloadLimits::EMBEDDED)
    }

    /// Open a pre-encoded `.mirx` font container for zero-reencode grafting
    /// with explicit [`PayloadLimits`].
    pub fn from_mirx_with(bytes: &'a [u8], limits: &PayloadLimits) -> Result<Self, PackageError> {
        let chunk = open_single_chunk(ChunkType::FONT, bytes, limits)?;
        let font = chunk
            .font(limits)
            .map_err(|err| PackageError::InvalidAsset(format!("invalid FONT payload: {err:?}")))?
            .ok_or_else(|| PackageError::InvalidAsset(String::from("missing FONT payload")))?;
        Ok(Self::from(font).with_flags(chunk.flags()))
    }

    /// Override the MIRX chunk flags written for this font chunk.
    pub const fn with_flags(mut self, flags: ChunkFlags) -> Self {
        self.flags = flags;
        self
    }
}

impl From<Font> for BundleFont<'_> {
    fn from(font: Font) -> Self {
        Self {
            payload: FontPayload::Owned(font),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<FontView<'a>> for BundleFont<'a> {
    fn from(view: FontView<'a>) -> Self {
        Self {
            payload: FontPayload::View(view),
            flags: ChunkFlags::NONE,
        }
    }
}

#[derive(Debug)]
enum ImagePayload<'a> {
    View(ImageView<'a>),
    Flat(FlatImageView<'a>),
    Surface(SurfaceView<'a>),
    Asset(FlatImageAsset<'a>),
    Encoded(EncodedImageAsset<'a>),
}

/// Typed `IMAGE` asset input for [`ModulePackage::with_image`].
#[derive(Debug)]
pub struct BundleImage<'a> {
    payload: ImagePayload<'a>,
    flags: ChunkFlags,
}

impl<'a> BundleImage<'a> {
    /// Open a pre-encoded `.mirx` image container (flat or chunked) for
    /// zero-reencode grafting using [`PayloadLimits::EMBEDDED`] while
    /// preserving original chunk flags.
    pub fn from_mirx(bytes: &'a [u8]) -> Result<Self, PackageError> {
        Self::from_mirx_with(bytes, &PayloadLimits::EMBEDDED)
    }

    /// Open a pre-encoded `.mirx` image container (flat or chunked) for
    /// zero-reencode grafting with explicit [`PayloadLimits`].
    pub fn from_mirx_with(bytes: &'a [u8], limits: &PayloadLimits) -> Result<Self, PackageError> {
        let options = mirx::reader::ReadOptions::new().with_payload_limits(limits);
        let reader = Reader::open_with(bytes, &options)?;
        if let Some(flat) = reader.flat_image() {
            return Ok(Self::from(flat));
        }
        let chunk = single_chunk_from_reader(ChunkType::IMAGE, &reader)?;
        let img = chunk
            .image()
            .map_err(|err| PackageError::InvalidAsset(format!("invalid IMAGE payload: {err:?}")))?
            .ok_or_else(|| PackageError::InvalidAsset(String::from("missing IMAGE payload")))?;
        Ok(Self::from(img).with_flags(chunk.flags()))
    }

    /// Override the MIRX chunk flags written for this image chunk.
    pub const fn with_flags(mut self, flags: ChunkFlags) -> Self {
        self.flags = flags;
        self
    }
}

impl<'a> From<ImageView<'a>> for BundleImage<'a> {
    fn from(image: ImageView<'a>) -> Self {
        Self {
            payload: ImagePayload::View(image),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<FlatImageView<'a>> for BundleImage<'a> {
    fn from(flat: FlatImageView<'a>) -> Self {
        Self {
            payload: ImagePayload::Flat(flat),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<SurfaceView<'a>> for BundleImage<'a> {
    fn from(surface: SurfaceView<'a>) -> Self {
        Self {
            payload: ImagePayload::Surface(surface),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<FlatImageAsset<'a>> for BundleImage<'a> {
    fn from(asset: FlatImageAsset<'a>) -> Self {
        Self {
            payload: ImagePayload::Asset(asset),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<EncodedImageAsset<'a>> for BundleImage<'a> {
    fn from(encoded: EncodedImageAsset<'a>) -> Self {
        Self {
            payload: ImagePayload::Encoded(encoded),
            flags: ChunkFlags::NONE,
        }
    }
}

#[derive(Clone, Debug)]
enum VectorPayload<'a> {
    Scene(Scene),
    View(VectorView<'a>),
    Path(&'a Path),
}

/// Typed `VECTOR` asset input for [`ModulePackage::with_vector`].
#[derive(Clone, Debug)]
pub struct BundleVector<'a> {
    payload: VectorPayload<'a>,
    flags: ChunkFlags,
}

impl<'a> BundleVector<'a> {
    /// Open a pre-encoded `.mirx` vector container for zero-reencode grafting
    /// using [`PayloadLimits::EMBEDDED`].
    pub fn from_mirx(bytes: &'a [u8]) -> Result<Self, PackageError> {
        Self::from_mirx_with(bytes, &PayloadLimits::EMBEDDED)
    }

    /// Open a pre-encoded `.mirx` vector container for zero-reencode grafting
    /// with explicit [`PayloadLimits`].
    pub fn from_mirx_with(bytes: &'a [u8], limits: &PayloadLimits) -> Result<Self, PackageError> {
        let chunk = open_single_chunk(ChunkType::VECTOR, bytes, limits)?;
        let vector = chunk
            .vector(limits)
            .map_err(|err| PackageError::InvalidAsset(format!("invalid VECTOR payload: {err:?}")))?
            .ok_or_else(|| PackageError::InvalidAsset(String::from("missing VECTOR payload")))?;
        Ok(Self::from(vector).with_flags(chunk.flags()))
    }

    /// Override the MIRX chunk flags written for this vector chunk.
    pub const fn with_flags(mut self, flags: ChunkFlags) -> Self {
        self.flags = flags;
        self
    }
}

impl From<Scene> for BundleVector<'_> {
    fn from(scene: Scene) -> Self {
        Self {
            payload: VectorPayload::Scene(scene),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<VectorView<'a>> for BundleVector<'a> {
    fn from(view: VectorView<'a>) -> Self {
        Self {
            payload: VectorPayload::View(view),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<&'a Path> for BundleVector<'a> {
    fn from(path: &'a Path) -> Self {
        Self {
            payload: VectorPayload::Path(path),
            flags: ChunkFlags::NONE,
        }
    }
}

#[derive(Clone, Debug)]
enum FramesPayload<'a> {
    Encoded(EncodedFrames),
    View(alloc::boxed::Box<FramesView<'a>>),
}

/// Typed FRAMES asset input for [`ModulePackage::with_frames`].
#[derive(Clone, Debug)]
pub struct BundleFrames<'a> {
    payload: FramesPayload<'a>,
    flags: ChunkFlags,
}

impl<'a> BundleFrames<'a> {
    /// Open a pre-encoded `.mirx` `FRAMES` container for zero-reencode grafting
    /// using [`PayloadLimits::EMBEDDED`].
    pub fn from_mirx(bytes: &'a [u8]) -> Result<Self, PackageError> {
        Self::from_mirx_with(bytes, &PayloadLimits::EMBEDDED)
    }

    /// Open a pre-encoded `.mirx` `FRAMES` container for zero-reencode grafting
    /// with explicit [`PayloadLimits`].
    pub fn from_mirx_with(bytes: &'a [u8], limits: &PayloadLimits) -> Result<Self, PackageError> {
        let chunk = open_single_chunk(ChunkType::FRAMES, bytes, limits)?;
        let frames = chunk
            .frames(limits)
            .map_err(|err| PackageError::InvalidAsset(format!("invalid FRAMES payload: {err:?}")))?
            .ok_or_else(|| PackageError::InvalidAsset(String::from("missing FRAMES payload")))?;
        Ok(Self::from(frames).with_flags(chunk.flags()))
    }

    /// Override the flags written for this FRAMES chunk.
    pub const fn with_flags(mut self, flags: ChunkFlags) -> Self {
        self.flags = flags;
        self
    }

    fn view(&self, limits: &PayloadLimits) -> Result<FramesView<'_>, mirx::frames::FramesError> {
        match &self.payload {
            FramesPayload::View(view) => Ok(**view),
            FramesPayload::Encoded(encoded) => FramesView::open(encoded.payload(), limits),
        }
    }
}

impl From<EncodedFrames> for BundleFrames<'_> {
    fn from(encoded: EncodedFrames) -> Self {
        Self {
            payload: FramesPayload::Encoded(encoded),
            flags: ChunkFlags::NONE,
        }
    }
}

impl<'a> From<FramesView<'a>> for BundleFrames<'a> {
    fn from(view: FramesView<'a>) -> Self {
        Self {
            payload: FramesPayload::View(alloc::boxed::Box::new(view)),
            flags: ChunkFlags::NONE,
        }
    }
}

#[derive(Clone, Debug)]
enum AudioPayload<'a> {
    View(AudioView<'a>),
    Owned(Vec<u8>),
}

/// Typed `AUDIO` asset input for [`ModulePackage::with_audio`].
#[derive(Clone, Debug)]
pub struct BundleAudio<'a> {
    payload: AudioPayload<'a>,
    flags: ChunkFlags,
}

impl<'a> BundleAudio<'a> {
    /// Open a pre-encoded `.mirx` `AUDIO` container for zero-reencode grafting
    /// using [`PayloadLimits::EMBEDDED`].
    pub fn from_mirx(bytes: &'a [u8]) -> Result<Self, PackageError> {
        Self::from_mirx_with(bytes, &PayloadLimits::EMBEDDED)
    }

    /// Open a pre-encoded `.mirx` `AUDIO` container for zero-reencode grafting
    /// with explicit [`PayloadLimits`].
    pub fn from_mirx_with(bytes: &'a [u8], limits: &PayloadLimits) -> Result<Self, PackageError> {
        let chunk = open_single_chunk(ChunkType::AUDIO, bytes, limits)?;
        let audio = chunk
            .audio(limits)
            .map_err(|err| PackageError::InvalidAsset(format!("invalid AUDIO payload: {err:?}")))?
            .ok_or_else(|| PackageError::InvalidAsset(String::from("missing AUDIO payload")))?;
        Ok(Self::from(audio).with_flags(chunk.flags()))
    }

    /// Adopt an already-encoded canonical `MRAU` audio payload (`mirx::audio::encode_audio_payload`).
    pub fn from_owned_payload(bytes: Vec<u8>) -> Result<Self, PackageError> {
        AudioView::open(&bytes, &PayloadLimits::HOST)
            .map_err(|err| PackageError::InvalidAsset(format!("invalid AUDIO payload: {err:?}")))?;
        Ok(Self {
            payload: AudioPayload::Owned(bytes),
            flags: ChunkFlags::NONE,
        })
    }

    /// Override the MIRX chunk flags written for this audio chunk.
    pub const fn with_flags(mut self, flags: ChunkFlags) -> Self {
        self.flags = flags;
        self
    }
}

impl<'a> From<AudioView<'a>> for BundleAudio<'a> {
    fn from(view: AudioView<'a>) -> Self {
        Self {
            payload: AudioPayload::View(view),
            flags: ChunkFlags::NONE,
        }
    }
}

/// Non-critical MIRX extension chunk storing one co-packaged module extension asset
/// (`BundleAssetKind::Ext`, e.g. `"sprite-stack"` `.mirx` payload).
pub const EXT_ASSET_CHUNK_TYPE: ChunkType = ChunkType::new(0x4D41).unwrap();

#[derive(Debug)]
enum PackagedAsset<'a> {
    Font {
        name: String,
        size_hint: u16,
        font: BundleFont<'a>,
    },
    Image {
        name: String,
        image: BundleImage<'a>,
    },
    ImagePixels {
        name: String,
        width: u32,
        height: u32,
        format: ColorFormat,
        pixels: Cow<'a, [u8]>,
    },
    Frames {
        name: String,
        frames: BundleFrames<'a>,
    },
    Vector {
        name: String,
        vector: BundleVector<'a>,
    },
    Audio {
        name: String,
        audio: BundleAudio<'a>,
    },
    Ext {
        kind: String,
        name: String,
        bytes: Cow<'a, [u8]>,
    },
}

/// Builder that packages compiled `MRVM` bytecode and optional typed `mirx`
/// assets ([`BundleFont`], [`BundleImage`], [`BundleVector`], [`BundleFrames`], i18n overlay) into
/// a single `.mirx` container.
#[derive(Debug)]
pub struct ModulePackage<'a> {
    mrvm_bytes: Cow<'a, [u8]>,
    i18n_overlay: Vec<(Locale, String, String)>,
    assets: Vec<PackagedAsset<'a>>,
    payload_limits: PayloadLimits,
}

impl<'a> ModulePackage<'a> {
    /// Start packaging a verified `MRVM` bytecode buffer (borrowed or owned).
    ///
    /// Defaults to target-appropriate MIRX payload limits (`PayloadLimits::HOST`
    /// with `std`, `PayloadLimits::EMBEDDED` on `no_std`).
    pub fn new(mrvm_bytes: impl Into<Cow<'a, [u8]>>) -> Self {
        Self {
            mrvm_bytes: mrvm_bytes.into(),
            i18n_overlay: Vec::new(),
            assets: Vec::new(),
            payload_limits: mirui::render::mirx::MirxDecodeOptions::new().limits(),
        }
    }

    /// Override the MIRX [`PayloadLimits`] used while validating and encoding
    /// bundled assets into the container.
    pub const fn with_payload_limits(mut self, limits: &PayloadLimits) -> Self {
        self.payload_limits = *limits;
        self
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

    /// Co-package a typed `FONT` asset (`mirx::font::Font` or zero-copy `mirx::font::FontView`)
    /// as `ChunkType::FONT` with nominal pixel `size_hint`.
    pub fn with_font(
        mut self,
        name: impl Into<String>,
        size_hint: u16,
        font: impl Into<BundleFont<'a>>,
    ) -> Self {
        self.assets.push(PackagedAsset::Font {
            name: name.into(),
            size_hint,
            font: font.into(),
        });
        self
    }

    /// Co-package a typed `IMAGE` asset (`ImageRef`, `ImageView`, `ImageAsset`,
    /// `EncodedImageAsset`, or `SurfaceView`) as `ChunkType::IMAGE`.
    pub fn with_image(
        mut self,
        name: impl Into<String>,
        image: impl Into<BundleImage<'a>>,
    ) -> Self {
        self.assets.push(PackagedAsset::Image {
            name: name.into(),
            image: image.into(),
        });
        self
    }

    /// Co-package packed RGBA8888 image pixels (borrowed or owned) as `ChunkType::IMAGE`.
    pub fn with_image_rgba(
        mut self,
        name: impl Into<String>,
        width: u32,
        height: u32,
        pixels: impl Into<Cow<'a, [u8]>>,
    ) -> Self {
        self.assets.push(PackagedAsset::ImagePixels {
            name: name.into(),
            width,
            height,
            format: ColorFormat::RGBA8888,
            pixels: pixels.into(),
        });
        self
    }

    /// Co-package a typed `VECTOR` asset (`mirx::scene::Scene`, zero-copy
    /// `mirx::scene::VectorView`, or `&Path`) as `ChunkType::VECTOR`.
    pub fn with_vector(
        mut self,
        name: impl Into<String>,
        vector: impl Into<BundleVector<'a>>,
    ) -> Self {
        self.assets.push(PackagedAsset::Vector {
            name: name.into(),
            vector: vector.into(),
        });
        self
    }

    /// Co-package an animated FRAMES asset addressed by an image token.
    pub fn with_frames(
        mut self,
        name: impl Into<String>,
        frames: impl Into<BundleFrames<'a>>,
    ) -> Self {
        self.assets.push(PackagedAsset::Frames {
            name: name.into(),
            frames: frames.into(),
        });
        self
    }

    /// Co-package a mirui vector [`Path`] directly as a `ChunkType::VECTOR` asset.
    pub fn with_path(self, name: impl Into<String>, path: &'a Path) -> Self {
        self.with_vector(name, path)
    }

    /// Co-package a typed `AUDIO` asset (`ChunkType::AUDIO`, QOA-encoded) addressed by name.
    pub fn with_audio(
        mut self,
        name: impl Into<String>,
        audio: impl Into<BundleAudio<'a>>,
    ) -> Self {
        self.assets.push(PackagedAsset::Audio {
            name: name.into(),
            audio: audio.into(),
        });
        self
    }

    /// Co-package an extension asset payload (e.g. a `"sprite-stack"` `.mirx` file)
    /// decoded at load time by the matching [`mirui::api::ModuleAsset`] registered on `VmRuntime`.
    pub fn with_ext_asset(
        mut self,
        kind: impl Into<String>,
        name: impl Into<String>,
        bytes: impl Into<Cow<'a, [u8]>>,
    ) -> Self {
        self.assets.push(PackagedAsset::Ext {
            kind: kind.into(),
            name: name.into(),
            bytes: bytes.into(),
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
            let mut doc = mirx::Document::new_with_limits(&self.payload_limits);
            let mod_id = doc.push_module(&self.mrvm_bytes)?;
            doc.set_primary(mod_id)?;
            return Ok(doc.encode(&EncodeOptions::default())?);
        }

        if view.bundle_asset_count() > 0 {
            return Err(PackageError::AlreadyBundled);
        }

        // Chunk 0 is MODULE; subsequent chunks are numbered 1, 2, ... in push order.
        let mut entries: Vec<(BundleAssetKind, &str, u16, u16, Option<&str>)> = Vec::new();
        let mut next_chunk_idx: u16 = 1;
        if !self.i18n_overlay.is_empty() {
            entries.push((
                BundleAssetKind::I18n,
                "i18n_overlay",
                next_chunk_idx,
                0,
                None,
            ));
            next_chunk_idx = next_chunk_idx
                .checked_add(1)
                .ok_or(PackageError::Verify(VerifyError::InvalidSectionTable))?;
        }
        for asset in &self.assets {
            let (kind, name, size_hint, ext_kind) = match asset {
                PackagedAsset::Font {
                    name, size_hint, ..
                } => (BundleAssetKind::Font, name.as_str(), *size_hint, None),
                PackagedAsset::Image { name, .. } => {
                    (BundleAssetKind::Image, name.as_str(), 0, None)
                }
                PackagedAsset::ImagePixels { name, .. } => {
                    (BundleAssetKind::Image, name.as_str(), 0, None)
                }
                PackagedAsset::Frames { name, frames } => {
                    let view = frames
                        .view(&self.payload_limits)
                        .map_err(|_| PackageError::InvalidFrames(name.clone()))?;
                    crate::frames::validate_layout(view)
                        .map_err(|_| PackageError::InvalidFrames(name.clone()))?;
                    let mut groups = alloc::vec![None; view.group_workspace_len()];
                    FramesPlan::from_frames_view(
                        view,
                        mirui::render::mirx::MirxDecodeOptions::new()
                            .with_limits(&self.payload_limits),
                        &mut groups,
                    )
                    .map_err(|_| PackageError::InvalidFrames(name.clone()))?;
                    (BundleAssetKind::Frames, name.as_str(), 0, None)
                }
                PackagedAsset::Vector { name, .. } => {
                    (BundleAssetKind::Vector, name.as_str(), 0, None)
                }
                PackagedAsset::Audio { name, .. } => {
                    (BundleAssetKind::Audio, name.as_str(), 0, None)
                }
                PackagedAsset::Ext { kind, name, .. } => {
                    if kind.is_empty() {
                        return Err(PackageError::InvalidAsset(String::from(
                            "extension asset kind must be non-empty",
                        )));
                    }
                    (BundleAssetKind::Ext, name.as_str(), 0, Some(kind.as_str()))
                }
            };
            if entries.iter().any(|(k, n, _, _, ek)| {
                *n == name
                    && ((*k == kind && *ek == ext_kind)
                        || matches!(
                            (*k, kind),
                            (BundleAssetKind::Image, BundleAssetKind::Frames)
                                | (BundleAssetKind::Frames, BundleAssetKind::Image)
                        ))
            }) {
                return Err(PackageError::DuplicateAsset(String::from(name)));
            }
            entries.push((kind, name, next_chunk_idx, size_hint, ext_kind));
            next_chunk_idx = next_chunk_idx
                .checked_add(1)
                .ok_or(PackageError::Verify(VerifyError::InvalidSectionTable))?;
        }

        let patched_mrvm = append_bundle_assets(&self.mrvm_bytes, &entries)?;

        let mut doc = mirx::Document::new_with_limits(&self.payload_limits);
        let mod_id = doc.push_module(&patched_mrvm)?;
        doc.set_primary(mod_id)?;

        if !self.i18n_overlay.is_empty() {
            let meta_entries = self
                .i18n_overlay
                .iter()
                .map(|(loc, k, v)| MetaEntry::text(format!("{}:{k}", loc.code()), v.clone()))
                .collect();
            doc.push_meta(&Meta::from_entries(meta_entries))?;
        }

        for asset in &self.assets {
            match asset {
                PackagedAsset::Font { font, .. } => match &font.payload {
                    FontPayload::Owned(owned) => {
                        doc.push_font_with_flags(owned, font.flags)?;
                    }
                    FontPayload::View(view) => {
                        doc.push_font_view_with_flags(*view, font.flags)?;
                    }
                },
                PackagedAsset::Image { image, .. } => match &image.payload {
                    ImagePayload::View(img_view) => {
                        doc.push_image_view_with_flags(*img_view, image.flags)?;
                    }
                    ImagePayload::Flat(flat) => {
                        doc.push_image_with_flags(flat, image.flags)?;
                    }
                    ImagePayload::Surface(surface) => {
                        doc.push_image_with_flags(surface, image.flags)?;
                    }
                    ImagePayload::Asset(img_asset) => {
                        doc.push_image_with_flags(img_asset, image.flags)?;
                    }
                    ImagePayload::Encoded(encoded) => {
                        doc.push_encoded_image_with_flags(encoded, image.flags)?;
                    }
                },
                PackagedAsset::ImagePixels {
                    width,
                    height,
                    format,
                    pixels,
                    ..
                } => {
                    let stride = format
                        .minimum_stride(*width)
                        .ok_or(PackageError::InvalidImage("image stride overflow"))?;
                    let img = FlatImageAsset::new(
                        *width,
                        *height,
                        *format,
                        stride,
                        Cow::Borrowed(pixels.as_ref()),
                    );
                    doc.push_image(&img)?;
                }
                PackagedAsset::Frames { frames, .. } => {
                    let view = frames
                        .view(&self.payload_limits)
                        .expect("validated FRAMES layout");
                    doc.push_frames_view_with_flags(view, frames.flags)?;
                }
                PackagedAsset::Vector { vector, .. } => match &vector.payload {
                    VectorPayload::Scene(scene) => {
                        doc.push_vector_with_flags(scene, vector.flags)?;
                    }
                    VectorPayload::View(view) => {
                        doc.push_vector_view_with_flags(*view, vector.flags)?;
                    }
                    VectorPayload::Path(path) => {
                        let op: mirx::scene::SceneOp = SceneOp::FillPath {
                            path: (*path).clone(),
                            transform: Transform::IDENTITY,
                            paint: Paint::Color(Color::rgba(255, 255, 255, 255)),
                            opa: 255,
                            fill_rule: FillRule::NonZero,
                        }
                        .into();
                        let scene = Scene::from_ops(alloc::vec![op]);
                        doc.push_vector_with_flags(&scene, vector.flags)?;
                    }
                },
                PackagedAsset::Audio { audio, .. } => match &audio.payload {
                    AudioPayload::View(view) => {
                        doc.push_audio_view_with_flags(*view, audio.flags)?;
                    }
                    AudioPayload::Owned(bytes) => {
                        doc.push_audio_with_flags(bytes, audio.flags)?;
                    }
                },
                PackagedAsset::Ext { bytes, .. } => {
                    let ext = Extension::borrowed(EXT_ASSET_CHUNK_TYPE, bytes.as_ref())
                        .with_policy(
                            Policy::infer().with_relocation(Relocation::AssumeRelocatable),
                        );
                    doc.push_extension(ext)?;
                }
            }
        }

        Ok(doc.encode(&EncodeOptions::default())?)
    }
}
