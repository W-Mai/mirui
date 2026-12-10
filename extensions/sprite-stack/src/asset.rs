use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::ops::Range;

use crate::format::lod::{LodError, StackLods};
use crate::format::{CHUNK_TYPE as STACK_CHUNK_TYPE, StackDescriptor, StackError};
use mirui::core::cache::Handle;
use mirui::render::RenderError;
use mirui::render::texture::{
    AlignedBytes, ColorFormat, MirxLoadError, MirxTextureOptions, Texture,
};

enum AssetBytes {
    Static(&'static [u8]),
    Owned(Rc<[u8]>),
}

impl AssetBytes {
    #[inline]
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Static(bytes) => bytes,
            Self::Owned(bytes) => bytes,
        }
    }
}

#[derive(Clone, Debug)]
struct LevelsMeta {
    payload: Range<usize>,
    palette: Option<Range<usize>>,
    ramp_end: usize,
    table_end: usize,
    layers: u16,
    stride: u8,
}

fn slice_range(base: &[u8], sub: &[u8]) -> Range<usize> {
    let base_addr = base.as_ptr() as usize;
    let sub_addr = sub.as_ptr() as usize;
    debug_assert!(sub_addr >= base_addr && sub_addr + sub.len() <= base_addr + base.len());
    let start = sub_addr - base_addr;
    start..start + sub.len()
}

/// Shared image and slice placement for a layered sprite.
///
/// Static assets opened via [`Self::from_mirx`] borrow their RAW image samples
/// and placement records with zero copies. Dynamic assets opened via
/// [`Self::from_mirx_owned`] retain an owned `Rc<[u8]>` so hot-reloaded or
/// unloaded modules release their memory cleanly without `unsafe`.
#[mirui::native(opaque(ty_only))]
pub struct SpriteStackAsset {
    bytes: AssetBytes,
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
            Self::Atlas(error) => write!(f, "invalid sprite atlas: {error:?}"),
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
        self.sprite_stack_with(MirxTextureOptions::new())
    }

    fn sprite_stack_with(
        &self,
        options: MirxTextureOptions,
    ) -> Result<SpriteStackAsset, SpriteStackError>;
}

impl SpriteStackReaderExt for mirx::Reader<'static> {
    fn sprite_stack_with(
        &self,
        options: MirxTextureOptions,
    ) -> Result<SpriteStackAsset, SpriteStackError> {
        let source = self.source();
        let (descriptor, image) =
            StackDescriptor::from_reader_with_atlas(self).map_err(SpriteStackError::Placement)?;
        let desc_payload = self
            .chunks()
            .find(|c| c.chunk_type() == STACK_CHUNK_TYPE)
            .expect("validated SSTK chunk")
            .payload();
        let descriptor_range = slice_range(source, desc_payload);
        let levels_meta = StackLods::from_reader(self, descriptor, image)
            .map_err(SpriteStackError::Levels)?
            .map(|levels| {
                let (payload, ramp_end, table_end, layers, stride) = levels.parts();
                let palette = image
                    .color_table()
                    .map(|table| slice_range(source, table.as_bytes()));
                LevelsMeta {
                    payload: slice_range(source, payload),
                    palette,
                    ramp_end,
                    table_end,
                    layers,
                    stride,
                }
            });
        let atlas_extent = (image.surface().width(), image.surface().height());
        let atlas = Texture::from_mirx_image(image, options).map_err(SpriteStackError::Atlas)?;
        SpriteStackAsset::from_atlas(
            AssetBytes::Static(source),
            atlas,
            atlas_extent,
            descriptor_range,
            levels_meta,
        )
    }
}

impl SpriteStackAsset {
    /// Opens a MIRX sprite using embedded image decoding limits.
    pub fn from_mirx(bytes: &'static [u8]) -> Result<Self, SpriteStackError> {
        Self::from_mirx_with(bytes, MirxTextureOptions::new())
    }

    /// Opens a MIRX sprite with explicit texture decoder limits and storage requirements.
    pub fn from_mirx_with(
        bytes: &'static [u8],
        options: MirxTextureOptions,
    ) -> Result<Self, SpriteStackError> {
        mirx::Reader::open(bytes)
            .map_err(|err| SpriteStackError::Placement(StackError::Container(err)))?
            .sprite_stack_with(options)
    }

    /// Opens a MIRX sprite from owned runtime bytes (used by self-contained dynamic `.mirx`
    /// modules so hot-reloading and unloading release memory cleanly).
    pub fn from_mirx_owned(bytes: impl Into<Rc<[u8]>>) -> Result<Self, SpriteStackError> {
        Self::from_mirx_owned_with(bytes, MirxTextureOptions::new())
    }

    /// Opens a MIRX sprite from owned runtime bytes with explicit texture decoder limits.
    pub fn from_mirx_owned_with(
        bytes: impl Into<Rc<[u8]>>,
        options: MirxTextureOptions,
    ) -> Result<Self, SpriteStackError> {
        let rc: Rc<[u8]> = bytes.into();
        let (atlas, atlas_extent, descriptor_range, levels_meta) = {
            let source: &[u8] = &rc;
            let reader = mirx::Reader::open(source)
                .map_err(|err| SpriteStackError::Placement(StackError::Container(err)))?;
            let (descriptor, image) = StackDescriptor::from_reader_with_atlas(&reader)
                .map_err(SpriteStackError::Placement)?;
            let desc_payload = reader
                .chunks()
                .find(|c| c.chunk_type() == STACK_CHUNK_TYPE)
                .expect("validated SSTK chunk")
                .payload();
            let descriptor_range = slice_range(source, desc_payload);
            let levels_meta = StackLods::from_reader(&reader, descriptor, image)
                .map_err(SpriteStackError::Levels)?
                .map(|levels| {
                    let (payload, ramp_end, table_end, layers, stride) = levels.parts();
                    let palette = image
                        .color_table()
                        .map(|table| slice_range(source, table.as_bytes()));
                    LevelsMeta {
                        payload: slice_range(source, payload),
                        palette,
                        ramp_end,
                        table_end,
                        layers,
                        stride,
                    }
                });
            let atlas_extent = (image.surface().width(), image.surface().height());
            let atlas = decode_owned_atlas(image, options).map_err(SpriteStackError::Atlas)?;
            (atlas, atlas_extent, descriptor_range, levels_meta)
        };
        Self::from_atlas(
            AssetBytes::Owned(rc),
            atlas,
            atlas_extent,
            descriptor_range,
            levels_meta,
        )
    }

    fn from_atlas(
        bytes: AssetBytes,
        atlas: Texture<'static>,
        atlas_extent: (u32, u32),
        descriptor_range: Range<usize>,
        levels_meta: Option<LevelsMeta>,
    ) -> Result<Self, SpriteStackError> {
        let check_alpha = match atlas.indexed_color_table() {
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
        let palette = meta
            .palette
            .as_ref()
            .map_or(&[][..], |range| &source[range.clone()]);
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

fn decode_owned_atlas(
    image: mirx::image::ImageRef<'_>,
    options: MirxTextureOptions,
) -> Result<Texture<'static>, MirxLoadError> {
    let descriptor = image.surface();
    let Some(depth) = descriptor
        .sample_layout()
        .color_format()
        .and_then(|fmt| fmt.indexed_bit_depth())
    else {
        return Texture::from_mirx_image_owned(image, options);
    };
    if descriptor.plane_count() != 1 || !matches!(depth, 1 | 2 | 4 | 8) {
        return Err(MirxLoadError::UnsupportedLayout(descriptor.sample_layout()));
    }
    let width = u16::try_from(descriptor.width())
        .map_err(|_| MirxLoadError::Texture(RenderError::InvalidTexture))?;
    let height = u16::try_from(descriptor.height())
        .map_err(|_| MirxLoadError::Texture(RenderError::InvalidTexture))?;
    if width == 0 || height == 0 {
        return Err(MirxLoadError::Texture(RenderError::InvalidTexture));
    }
    let palette = image
        .color_table()
        .ok_or(MirxLoadError::Texture(RenderError::InvalidTexture))?;
    if palette.len() != (1usize << depth) {
        return Err(MirxLoadError::Texture(RenderError::InvalidTexture));
    }
    let rgba = match image {
        mirx::image::ImageRef::Raw(surface) => {
            let plane = surface
                .plane(0)
                .ok_or(MirxLoadError::Texture(RenderError::InvalidTexture))?;
            if plane.memory().flags().bits() != 0 {
                return Err(MirxLoadError::Texture(RenderError::InvalidTexture));
            }
            expand_indexed_to_rgba(
                plane.bytes(),
                plane.memory().stride() as usize,
                width,
                height,
                depth,
                palette.as_bytes(),
            )?
        }
        mirx::image::ImageRef::Encoded(encoded) => {
            let request = options.decode_request();
            let memory = descriptor.memory_plan(request.requirements())?;
            let mut group_slots = alloc::vec![None; encoded.group_count()];
            let mut budget = mirx::image::CoverageBudget::new(options.limits().max_raster_work());
            let groups = encoded.groups_into(&mut group_slots, &mut budget)?;
            let plan = groups.decode_plan_for(request, &options.limits())?;
            let out_align = usize::try_from(memory.buffer_requirements().base_alignment().get())
                .map_err(|_| MirxLoadError::AllocationSizeOverflow)?;
            let ws_align = usize::try_from(plan.workspace_requirements().base_alignment().get())
                .map_err(|_| MirxLoadError::AllocationSizeOverflow)?;
            let mut output =
                AlignedBytes::zeroed(memory.buffer_requirements().byte_len(), out_align)
                    .ok_or(MirxLoadError::AllocationSizeOverflow)?;
            let mut workspace =
                AlignedBytes::zeroed(plan.workspace_requirements().byte_len(), ws_align)
                    .ok_or(MirxLoadError::AllocationSizeOverflow)?;
            let surface = plan.decode_into(output.as_mut_slice(), workspace.as_mut_slice())?;
            let plane = surface
                .plane(0)
                .ok_or(MirxLoadError::Texture(RenderError::InvalidTexture))?;
            if plane.memory().flags().bits() != 0 {
                return Err(MirxLoadError::Texture(RenderError::InvalidTexture));
            }
            expand_indexed_to_rgba(
                plane.bytes(),
                plane.memory().stride() as usize,
                width,
                height,
                depth,
                palette.as_bytes(),
            )?
        }
    };
    Texture::from_vec(rgba, width, height, ColorFormat::RGBA8888).map_err(MirxLoadError::Texture)
}

fn expand_indexed_to_rgba(
    bytes: &[u8],
    stride: usize,
    width: u16,
    height: u16,
    depth: u8,
    palette_rgba: &[u8],
) -> Result<Vec<u8>, MirxLoadError> {
    let w = usize::from(width);
    let h = usize::from(height);
    let depth_usize = usize::from(depth);
    let min_row = w
        .checked_mul(depth_usize)
        .map(|bits| bits.div_ceil(8))
        .ok_or(MirxLoadError::AllocationSizeOverflow)?;
    if stride < min_row {
        return Err(MirxLoadError::Texture(RenderError::InvalidTexture));
    }
    let required = stride
        .checked_mul(h - 1)
        .and_then(|prefix| prefix.checked_add(min_row))
        .ok_or(MirxLoadError::AllocationSizeOverflow)?;
    if bytes.len() < required {
        return Err(MirxLoadError::Texture(RenderError::InvalidTexture));
    }
    let out_len = w
        .checked_mul(h)
        .and_then(|px| px.checked_mul(4))
        .ok_or(MirxLoadError::AllocationSizeOverflow)?;
    let mut out = Vec::new();
    out.try_reserve_exact(out_len)
        .map_err(|_| MirxLoadError::AllocationSizeOverflow)?;
    let mask = u8::MAX >> (8 - depth);
    for y in 0..h {
        let row = &bytes[y * stride..y * stride + min_row];
        for x in 0..w {
            let bit_pos = x * depth_usize;
            let byte = row[bit_pos / 8];
            let shift = 8 - depth - (bit_pos % 8) as u8;
            let idx = usize::from((byte >> shift) & mask);
            let rgba = palette_rgba
                .get(idx * 4..idx * 4 + 4)
                .ok_or(MirxLoadError::Texture(RenderError::InvalidTexture))?;
            out.extend_from_slice(rgba);
        }
    }
    Ok(out)
}

#[derive(Default)]
struct SpriteStackAssetStore {
    /// Module-scoped assets `(module_id, name, handle)` installed by self-contained `.mirx` modules.
    scoped: Vec<(u32, String, Handle<SpriteStackAsset>)>,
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
        module_id: u32,
        name: &str,
        asset: Handle<SpriteStackAsset>,
    ) {
        let mut store = self.inner.borrow_mut();
        if let Some((_, _, slot)) = store
            .scoped
            .iter_mut()
            .find(|(id, k, _)| *id == module_id && k == name)
        {
            *slot = asset;
        } else {
            store.scoped.push((module_id, String::from(name), asset));
        }
    }

    pub(crate) fn remove_scoped(&self, module_id: u32, name: &str) {
        self.inner
            .borrow_mut()
            .scoped
            .retain(|(id, k, _)| !(*id == module_id && k == name));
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

    fn decode(bytes: Rc<[u8]>) -> Result<Self, String> {
        Self::from_mirx_owned(bytes).map_err(|err| format!("{err}"))
    }

    fn install(world: &mut mirui::ecs::World, module_id: u32, name: &str, asset: Self) {
        let store = if let Some(existing) = world.resource::<SpriteStackAssets>() {
            existing.clone()
        } else {
            let created = SpriteStackAssets::default();
            world.insert_resource(created.clone());
            created
        };
        store.insert_scoped(module_id, name, Handle::new(asset));
    }

    fn unload(world: &mut mirui::ecs::World, module_id: u32, name: &str) {
        if let Some(store) = world.resource::<SpriteStackAssets>() {
            store.remove_scoped(module_id, name);
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/asset.rs"]
mod tests;
