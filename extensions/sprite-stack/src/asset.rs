use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{OnceCell, RefCell};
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
#[derive(Clone, Copy)]
pub(crate) struct OpaqueVoxel {
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) layer: u16,
    pub(crate) rgba: u32,
    pub(crate) pal_idx: u8,
}

pub(crate) struct BakedLayer {
    pub(crate) layer: u16,
    pub(crate) x0: u16,
    pub(crate) y0: u16,
    pub(crate) w: u16,
    pub(crate) h: u16,
    /// Tight row-major LE RGBA (`0` = transparent).
    pub(crate) pixels: Vec<u32>,
}

#[mirui::native(opaque(ty_only))]
pub struct SpriteStackAsset {
    bytes: SharedBytes,
    atlas: Texture<'static>,
    atlas_extent: (u32, u32),
    descriptor_range: Range<usize>,
    levels_meta: Option<LevelsMeta>,
    sparse_opaque: OnceCell<Option<Vec<OpaqueVoxel>>>,
    /// Single-format lazy layer cache `(is_rgb565, layers)` allocated fallibly so
    /// tight-SRAM MCUs fall back to direct atlas reading instead of panicking.
    baked_layers: RefCell<Option<(bool, Vec<BakedLayer>)>>,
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
            sparse_opaque: OnceCell::new(),
            baked_layers: RefCell::new(None),
        })
    }

    fn build_baked_layers(&self, rgb565: bool) -> Result<Option<Vec<BakedLayer>>, RenderError> {
        let d = self.descriptor();
        let image = self.atlas.read_pixels()?;
        let indexed = image.indexed_palette();
        let mut layers = Vec::new();
        if layers.try_reserve_exact(d.layers().len()).is_err() {
            return Ok(None);
        }
        for layer in 0..d.layers().len() {
            let region = d.layers().get(layer).expect("validated layer");
            let rw = region.width() as i32;
            let rh = region.height() as i32;
            let mut min_x = rw;
            let mut max_x = -1i32;
            let mut min_y = rh;
            let mut max_y = -1i32;
            for y in 0..rh {
                let ay = region.y() as i32 + y;
                for x in 0..rw {
                    let ax = region.x() as i32 + x;
                    let a = if let Some(table) = indexed {
                        let idx = image.get_index(ax, ay).expect("atlas sample");
                        table.get(usize::from(idx)).expect("validated palette").a
                    } else {
                        image.get_pixel(ax, ay).a
                    };
                    if a != 0 {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            if max_x < min_x || max_y < min_y {
                continue;
            }
            let bw = (max_x - min_x + 1) as usize;
            let bh = (max_y - min_y + 1) as usize;
            let Some(count) = bw.checked_mul(bh) else {
                return Ok(None);
            };
            let mut pixels = Vec::new();
            if pixels.try_reserve_exact(count).is_err() {
                return Ok(None);
            }
            pixels.resize(count, 0);
            for y in min_y..=max_y {
                let ay = region.y() as i32 + y;
                let row_off = (y - min_y) as usize * bw;
                for x in min_x..=max_x {
                    let ax = region.x() as i32 + x;
                    let c = if let Some(table) = indexed {
                        let idx = image.get_index(ax, ay).expect("atlas sample");
                        table.get(usize::from(idx)).expect("validated palette")
                    } else {
                        image.get_pixel(ax, ay)
                    };
                    if c.a != 0 {
                        pixels[row_off + (x - min_x) as usize] = if rgb565 {
                            let packed = ((u32::from(c.r >> 3)) << 11)
                                | ((u32::from(c.g >> 2)) << 5)
                                | u32::from(c.b >> 3);
                            0x0001_0000 | packed
                        } else {
                            u32::from_le_bytes([c.r, c.g, c.b, c.a])
                        };
                    }
                }
            }
            layers.push(BakedLayer {
                layer: layer as u16,
                x0: min_x as u16,
                y0: min_y as u16,
                w: bw as u16,
                h: bh as u16,
                pixels,
            });
        }
        Ok(Some(layers))
    }

    /// Borrow lazily baked tight-cropped layers in the requested pixel format
    /// (`rgb565` or RGBA8888), caching only one format at a time and returning
    /// `None` gracefully on allocation failure.
    pub(crate) fn with_baked_layers<R>(
        &self,
        rgb565: bool,
        f: impl FnOnce(Option<&[BakedLayer]>) -> R,
    ) -> Result<R, RenderError> {
        let mut slot = self.baked_layers.borrow_mut();
        let needs_build = !matches!(slot.as_ref(), Some((cached_565, _)) if *cached_565 == rgb565);
        if needs_build {
            // Release any prior format before allocating the replacement.
            *slot = None;
            if let Some(layers) = self.build_baked_layers(rgb565)? {
                *slot = Some((rgb565, layers));
            }
        }
        Ok(f(slot.as_ref().map(|(_, layers)| layers.as_slice())))
    }

    pub(crate) fn sparse_opaque(&self) -> Result<Option<&[OpaqueVoxel]>, RenderError> {
        if let Some(cached) = self.sparse_opaque.get() {
            return Ok(cached.as_deref());
        }
        let d = self.descriptor();
        let image = self.atlas.read_pixels()?;
        let indexed = image.indexed_palette();
        let mut voxels = Vec::new();
        for layer in 0..d.layers().len() {
            let region = d.layers().get(layer).expect("validated layer");
            for y in 0..region.height() as i32 {
                for x in 0..region.width() as i32 {
                    let ax = region.x() as i32 + x;
                    let ay = region.y() as i32 + y;
                    let (c, pal_idx) = if let Some(table) = indexed {
                        let idx = image.get_index(ax, ay).expect("atlas sample");
                        (table.get(usize::from(idx)).expect("validated palette"), idx)
                    } else {
                        (image.get_pixel(ax, ay), 0)
                    };
                    if c.a == 0 {
                        continue;
                    }
                    if voxels.try_reserve(1).is_err() {
                        let _ = self.sparse_opaque.set(None);
                        return Ok(None);
                    }
                    voxels.push(OpaqueVoxel {
                        x: x as u16,
                        y: y as u16,
                        layer: layer as u16,
                        rgba: u32::from_le_bytes([c.r, c.g, c.b, c.a]),
                        pal_idx,
                    });
                }
            }
        }
        voxels.shrink_to_fit();
        let _ = self.sparse_opaque.set(Some(voxels));
        Ok(self.sparse_opaque.get().and_then(|v| v.as_deref()))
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
