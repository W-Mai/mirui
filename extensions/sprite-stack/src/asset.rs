use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ops::Range;

use crate::format::lod::{LodError, StackLods};
use crate::format::{StackDescriptor, StackError};
use mirui::api::{AssetBudget, ModuleAssetId};
use mirui::core::cache::{Handle, HasSize};
use mirui::core::resource::SharedBytes;
use mirui::render::RenderError;
use mirui::render::mirx::MirxDecodeOptions;
use mirui::render::texture::{ColorFormat, MirxLoadError, Texture};
use mirx::extension::ExtensionSpec;
use mirx::image::ImageView;
use mirx::reader::{ReadOptions, SingleChunkError};
use mirx::{ChunkFlags, Reader};

#[derive(Clone, Debug)]
struct LevelsMeta {
    payload: Range<usize>,
    palette: Option<SharedBytes>,
    ramp_end: usize,
    table_end: usize,
    layers: u16,
    stride: u8,
}

struct ParsedSpriteStack {
    atlas: Texture<'static>,
    atlas_extent: (u32, u32),
    descriptor_range: Range<usize>,
    levels_meta: Option<LevelsMeta>,
}

/// Shared image and slice placement for a layered sprite.
///
/// Static `&'static [u8]` assets opened via [`Self::from_mirx`] borrow their RAW
/// image samples and placement records with zero copies. Owned runtime buffers
/// (`Vec<u8>`, `Rc<[u8]>`, `SharedBytes`) share the same entrypoints and release
/// their memory cleanly on hot-reload or unload without `unsafe`.
#[mirui::native(opaque(ty_only))]
pub struct SpriteStackAsset {
    bytes: SharedBytes,
    atlas: Texture<'static>,
    atlas_extent: (u32, u32),
    descriptor_range: Range<usize>,
    levels_meta: Option<LevelsMeta>,
}

/// Reports malformed placement, unsupported atlas data or nonbinary alpha.
#[derive(Debug, PartialEq, Eq)]
pub enum SpriteStackError {
    Placement(StackError),
    Levels(LodError),
    Atlas(MirxLoadError),
    Pixels(RenderError),
    PartialAlpha { x: u16, y: u16, alpha: u8 },
}

impl core::fmt::Display for SpriteStackError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Placement(error) => core::fmt::Display::fmt(error, f),
            Self::Levels(error) => core::fmt::Display::fmt(error, f),
            Self::Atlas(error) => write!(f, "invalid sprite atlas: {error}"),
            Self::Pixels(error) => write!(f, "sprite atlas pixel access failed: {error:?}"),
            Self::PartialAlpha { x, y, alpha } => write!(
                f,
                "sprite atlas pixel ({x}, {y}) has alpha {alpha}; expected 0 or 255"
            ),
        }
    }
}

impl core::error::Error for SpriteStackError {}

/// Interprets an open MIRX container as a sprite stack using its optional placement descriptor.
pub trait SpriteStackReaderExt {
    fn sprite_stack(&self) -> Result<SpriteStackAsset, SpriteStackError> {
        self.sprite_stack_with(MirxDecodeOptions::new())
    }

    fn sprite_stack_with(
        &self,
        options: MirxDecodeOptions,
    ) -> Result<SpriteStackAsset, SpriteStackError>;
}

impl SpriteStackReaderExt for Reader<'static> {
    fn sprite_stack_with(
        &self,
        options: MirxDecodeOptions,
    ) -> Result<SpriteStackAsset, SpriteStackError> {
        let bytes = SharedBytes::from_static(self.source());
        SpriteStackAsset::from_reader_in(bytes, self, options)
    }
}

impl SpriteStackAsset {
    /// Opens a MIRX sprite stack from static or owned bytes using target-default limits.
    pub fn from_mirx(bytes: impl Into<SharedBytes>) -> Result<Self, SpriteStackError> {
        Self::from_mirx_with(bytes, MirxDecodeOptions::new())
    }

    /// Opens a MIRX sprite stack from static or owned bytes with explicit decode options.
    ///
    /// Links only `IMAGE`, `SSTK`, and `SLOD` validation paths (zero `FONT`, `FRAMES`,
    /// `VECTOR`, or `MODULE` validator code).
    pub fn from_mirx_with(
        bytes: impl Into<SharedBytes>,
        options: MirxDecodeOptions,
    ) -> Result<Self, SpriteStackError> {
        let bytes: SharedBytes = bytes.into();
        let limits = options.limits();
        let read_options = ReadOptions::new().with_payload_limits(&limits);
        let parsed = {
            let reader = Reader::open_for::<(ImageView<'_>, StackDescriptor<'_>, StackLods<'_>)>(
                &bytes,
                &read_options,
            )
            .map_err(|err| SpriteStackError::Placement(StackError::Container(err)))?;
            Self::parse_reader_in(&bytes, &reader, options)?
        };
        Self::from_atlas(bytes, parsed)
    }

    fn from_reader_in(
        bytes: SharedBytes,
        reader: &Reader<'_>,
        options: MirxDecodeOptions,
    ) -> Result<Self, SpriteStackError> {
        let parsed = Self::parse_reader_in(&bytes, reader, options)?;
        Self::from_atlas(bytes, parsed)
    }

    fn parse_reader_in(
        bytes: &SharedBytes,
        reader: &Reader<'_>,
        options: MirxDecodeOptions,
    ) -> Result<ParsedSpriteStack, SpriteStackError> {
        let desc_chunk = reader
            .single_chunk(StackDescriptor::CHUNK_TYPE)
            .map_err(|err| {
                SpriteStackError::Placement(match err {
                    SingleChunkError::Missing { .. } => StackError::MissingDescriptor,
                    SingleChunkError::Duplicate { .. } => StackError::DuplicateDescriptor,
                })
            })?;
        if desc_chunk.flags() != ChunkFlags::NONE {
            return Err(SpriteStackError::Placement(StackError::InvalidFlags));
        }
        let limits = options.limits();
        let image = reader
            .open_primary::<ImageView<'_>>(&limits)
            .map_err(|err| SpriteStackError::Placement(StackError::Image(err)))?
            .ok_or(SpriteStackError::Placement(StackError::MissingPrimaryImage))?;
        let atlas_extent = (image.surface().width(), image.surface().height());
        let descriptor =
            StackDescriptor::open(atlas_extent.0, atlas_extent.1, desc_chunk.payload())
                .map_err(SpriteStackError::Placement)?;
        let descriptor_range = desc_chunk.payload_range();

        let levels_meta = match reader
            .optional_single_chunk(StackLods::CHUNK_TYPE)
            .map_err(|_| SpriteStackError::Levels(LodError::Duplicate))?
        {
            Some(lod_chunk) => {
                if lod_chunk.flags() != ChunkFlags::NONE {
                    return Err(SpriteStackError::Levels(LodError::InvalidHeader));
                }
                let levels = StackLods::open(lod_chunk.payload(), descriptor, image)
                    .map_err(SpriteStackError::Levels)?;
                let (_, ramp_end, table_end, layers, stride) = levels.parts();
                let palette = image
                    .color_table()
                    .and_then(|table| bytes.subslice(table.as_bytes()));
                Some(LevelsMeta {
                    payload: lod_chunk.payload_range(),
                    palette,
                    ramp_end,
                    table_end,
                    layers,
                    stride,
                })
            }
            None => None,
        };

        let atlas =
            Texture::from_image_in(bytes, image, options).map_err(SpriteStackError::Atlas)?;
        Ok(ParsedSpriteStack {
            atlas,
            atlas_extent,
            descriptor_range,
            levels_meta,
        })
    }

    fn from_atlas(bytes: SharedBytes, parsed: ParsedSpriteStack) -> Result<Self, SpriteStackError> {
        let ParsedSpriteStack {
            atlas,
            atlas_extent,
            descriptor_range,
            levels_meta,
        } = parsed;
        let check_alpha = match atlas.indexed_palette() {
            Some(table) => table.iter().any(|color| !matches!(color.a, 0 | 255)),
            None => matches!(
                atlas.format(),
                ColorFormat::RGBA8888 | ColorFormat::BGRA8888
            ),
        };
        if check_alpha {
            let pixels = atlas.read_pixels().map_err(SpriteStackError::Pixels)?;
            for y in 0..pixels.height() {
                for x in 0..pixels.width() {
                    let alpha = pixels.get_pixel(i32::from(x), i32::from(y)).a;
                    if alpha != 0 && alpha != 255 {
                        return Err(SpriteStackError::PartialAlpha { x, y, alpha });
                    }
                }
            }
        }
        Ok(Self {
            bytes,
            atlas,
            atlas_extent,
            descriptor_range,
            levels_meta,
        })
    }

    pub fn descriptor(&self) -> StackDescriptor<'_> {
        let payload = &self.bytes.as_slice()[self.descriptor_range.clone()];
        StackDescriptor::open(self.atlas_extent.0, self.atlas_extent.1, payload)
            .expect("validated descriptor payload")
    }

    pub(crate) fn levels(&self) -> Option<(StackLods<'_>, &[u8])> {
        let meta = self.levels_meta.as_ref()?;
        let source = self.bytes.as_slice();
        let lods = StackLods::from_validated_parts(
            &source[meta.payload.clone()],
            meta.ramp_end,
            meta.table_end,
            meta.layers,
            meta.stride,
        );
        let palette = meta.palette.as_deref().unwrap_or(&[]);
        Some((lods, palette))
    }

    /// Borrows the image shared by all slices.
    pub fn atlas(&self) -> &Texture<'static> {
        &self.atlas
    }

    /// The validated descriptor reserves at least one immutable file byte per
    /// layer. Its address distinguishes layers and survives decoded atlas eviction.
    pub(crate) fn layer_revision(&self, index: usize) -> u64 {
        core::ptr::from_ref(&self.bytes.as_slice()[index]) as usize as u64
    }
}

#[derive(Default)]
struct SpriteStackAssetStore {
    /// Module-scoped assets `(installation, name, handle)` installed by self-contained `.mirx` modules.
    scoped: Vec<(ModuleAssetId, String, Handle<SpriteStackAsset>)>,
    /// App-level shared assets registered directly by the host.
    shared: Vec<(String, Handle<SpriteStackAsset>)>,
}

/// Shared registry of named [`SpriteStackAsset`] handles (app-level + module-scoped).
///
/// Installed automatically by [`crate::SpriteStackPlugin`]. Self-contained `.mirx`
/// modules bundling `[assets.ext.<name>] kind = "sprite-stack"` register their decoded
/// assets here on load and remove them cleanly on unload without colliding across modules.
#[mirui::native(opaque, resource)]
#[derive(Clone, Default)]
pub struct SpriteStackAssets {
    inner: Rc<RefCell<SpriteStackAssetStore>>,
}

impl SpriteStackAssets {
    /// Register an app-level shared sprite-stack asset under `name`.
    pub fn insert(&self, name: impl Into<String>, asset: Handle<SpriteStackAsset>) {
        let name = name.into();
        let mut store = self.inner.borrow_mut();
        if let Some((_, slot)) = store.shared.iter_mut().find(|(k, _)| k == &name) {
            *slot = asset;
        } else {
            store.shared.push((name, asset));
        }
    }

    pub(crate) fn insert_scoped(
        &self,
        id: ModuleAssetId,
        name: &str,
        asset: Handle<SpriteStackAsset>,
    ) {
        self.inner
            .borrow_mut()
            .scoped
            .push((id, String::from(name), asset));
    }

    pub(crate) fn remove_scoped(&self, id: ModuleAssetId) {
        self.inner
            .borrow_mut()
            .scoped
            .retain(|(key, _, _)| *key != id);
    }
}

#[mirui::native]
impl SpriteStackAssets {
    /// Look up a named sprite-stack asset (preferring module-bundled assets, falling back to app-level assets).
    pub fn get(&self, name: &str) -> Option<Handle<SpriteStackAsset>> {
        let store = self.inner.borrow();
        if let Some((_, _, handle)) = store.scoped.iter().rev().find(|(_, k, _)| k == name) {
            return Some(handle.clone());
        }
        store
            .shared
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, handle)| handle.clone())
    }
}

impl mirui::api::ModuleAsset for SpriteStackAsset {
    const KIND: &'static str = "sprite-stack";

    fn decode(bytes: SharedBytes, budget: &mut AssetBudget) -> Result<Self, String> {
        let options = MirxDecodeOptions::new().with_memory_limit(budget.remaining());
        let asset = Self::from_mirx_with(bytes, options).map_err(|err| format!("{err}"))?;
        budget
            .charge(asset.atlas.cache_size())
            .map_err(|_| String::from("sprite atlas exceeds budget"))?;
        Ok(asset)
    }

    fn install(world: &mut mirui::ecs::World, id: ModuleAssetId, name: &str, asset: Self) {
        let store = if let Some(existing) = world.resource::<SpriteStackAssets>() {
            existing.clone()
        } else {
            let created = SpriteStackAssets::default();
            world.insert_resource(created.clone());
            created
        };
        store.insert_scoped(id, name, Handle::new(asset));
    }

    fn unload(world: &mut mirui::ecs::World, id: ModuleAssetId, _: &str) {
        if let Some(store) = world.resource::<SpriteStackAssets>() {
            store.remove_scoped(id);
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/asset.rs"]
mod tests;
