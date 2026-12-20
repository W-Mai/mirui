use crate::core::threading::{Shared, State};
use alloc::boxed::Box;
use core::task::{Context, Poll};

use super::access::CachedPixels;
use super::identity::TextureIdentity;
use super::source::SourceImage;
use super::{
    ColorFormat, IndexedFormat, IndexedPalette, Region, SampleFormat, TexBuf, Texture,
    TexturePixels,
};
use crate::core::cache::{Entry, Handle, LruLinearCache};
use crate::core::resource::{AssetError, AssetSource, LoadBudget, LoadError, SourceAccess};
use crate::render::budget::{Allocation, MemoryBudget};
use crate::render::{PlaneLayout, RenderError, RenderResource};

mod encoded;
pub(super) use encoded::{EncodedImage, EncodedPreparation};

pub(super) struct DecodeBuffer {
    bytes: alloc::vec::Vec<u8>,
    _allocation: Allocation,
}

fn capacity_error() -> RenderError {
    RenderError::ResourceLimit(RenderResource::Texture)
}

fn source_error(error: LoadError) -> RenderError {
    match error {
        LoadError::Source(AssetError::Capacity) => capacity_error(),
        _ => RenderError::InvalidTexture,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    source: u64,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Key {
    fn new(source: u64, region: Region) -> Self {
        Self {
            source,
            x: region.x(),
            y: region.y(),
            width: region.width(),
            height: region.height(),
        }
    }

    fn contains(self, other: Self) -> bool {
        self.source == other.source
            && other.x >= self.x
            && other.y >= self.y
            && other.x + other.width <= self.x + self.width
            && other.y + other.height <= self.y + self.height
    }

    fn layout(self, format: ColorFormat) -> Result<PlaneLayout, RenderError> {
        PlaneLayout::packed(self.width as u16, self.height as u16, format)
            .map_err(|_| RenderError::InvalidTexture)
    }

    fn byte_aligned(mut self, format: SampleFormat) -> Self {
        if let Some(bits) = format.indexed_bit_depth() {
            // Prepare from the containing byte, then crop the returned lease to the request.
            let alignment = u32::from(8 / bits);
            let extra = self.x % alignment;
            self.x -= extra;
            self.width += extra;
        }
        self
    }

    fn row_bytes(self, format: SampleFormat) -> Result<usize, RenderError> {
        format
            .minimum_stride(self.width)
            .map(|n| n as usize)
            .ok_or(RenderError::InvalidTexture)
    }
}

type Index = LruLinearCache<Key, CachedPixels>;
pub(super) type Pool = Shared<State<DecodePool>>;

pub(super) struct DecodePool {
    cache: Index,
    budget: MemoryBudget,
    _index: Allocation,
    next_source: u64,
    limit: usize,
}

impl DecodePool {
    pub(super) fn new(limit: usize) -> Result<Pool, RenderError> {
        let budget = MemoryBudget::new(limit);
        let count = (limit / 4096).clamp(1, 32);
        let owner = core::mem::size_of::<State<Self>>()
            + 2 * core::mem::size_of::<usize>()
            + MemoryBudget::OWNER_BYTES;
        let reservation = budget
            .reserve(owner + count * Index::INDEX_BYTES_PER_ENTRY)
            .ok_or_else(capacity_error)?;
        let (cache, bytes) = Index::prepared(count).map_err(|_| capacity_error())?;
        let allocation = reservation
            .commit(owner + bytes)
            .map_err(|_| capacity_error())?;
        Ok(Shared::new(State::new(Self {
            cache,
            budget,
            _index: allocation,
            next_source: 1,
            limit,
        })))
    }

    fn make_room(&mut self, bytes: usize) -> Result<(), RenderError> {
        if bytes > self.limit {
            return Err(capacity_error());
        }
        while self.budget.available() < bytes {
            // Eviction releases only the index. Live leases retain their original charge.
            if self.cache.evict_one().is_none() {
                return Err(capacity_error());
            }
        }
        Ok(())
    }

    fn source(&mut self, bytes: usize) -> Result<(u64, Allocation), RenderError> {
        let id = self.next_source;
        let next = id.checked_add(1).ok_or_else(capacity_error)?;
        let allocation = self.workspace(bytes)?;
        self.next_source = next;
        Ok((id, allocation))
    }

    pub(super) fn workspace(&mut self, bytes: usize) -> Result<Allocation, RenderError> {
        self.make_room(bytes)?;
        self.budget
            .reserve(bytes)
            .ok_or_else(capacity_error)?
            .commit(bytes)
            .map_err(|_| capacity_error())
    }

    fn buffer(&mut self, size: usize) -> Result<DecodeBuffer, RenderError> {
        self.make_room(size)?;
        let reservation = self.budget.reserve(size).ok_or_else(capacity_error)?;
        let mut bytes = alloc::vec::Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| capacity_error())?;
        let allocation = reservation
            .commit(bytes.capacity())
            .map_err(|_| capacity_error())?;
        bytes.resize(size, 0);
        Ok(DecodeBuffer {
            bytes,
            _allocation: allocation,
        })
    }

    fn begin(
        &mut self,
        key: Key,
        format: SampleFormat,
    ) -> Result<Handle<CachedPixels>, RenderError> {
        let size = key
            .row_bytes(format)?
            .checked_mul(key.height as usize)
            .ok_or_else(capacity_error)?;
        let bytes = size
            .checked_add(CachedPixels::OWNER_BYTES)
            .ok_or_else(capacity_error)?;
        if bytes > self.limit {
            return Err(capacity_error());
        }
        while self.budget.available() < bytes
            || self.cache.len()
                == match self.cache.max_size() {
                    crate::core::cache::MaxSize::Count(count) => *count,
                    _ => unreachable!("prepared count-bounded index"),
                }
        {
            let Some(mut old) = self.cache.evict_one() else {
                break;
            };
            if let Some(pixels) = old.get_mut()
                && pixels.bytes.capacity() >= size
            {
                pixels.bytes.resize(size, 0);
                return Ok(old);
            }
        }
        self.make_room(bytes)?;
        CachedPixels::shared_bytes(size, &self.budget)
    }

    pub(super) fn palette(&mut self, entries: u16) -> Result<Handle<CachedPixels>, RenderError> {
        let layout = PlaneLayout::packed(entries, 1, ColorFormat::RGBA8888)
            .map_err(|_| RenderError::InvalidTexture)?;
        self.make_room(
            layout
                .required_bytes()
                .checked_add(CachedPixels::OWNER_BYTES)
                .ok_or_else(capacity_error)?,
        )?;
        CachedPixels::shared(layout, &self.budget)
    }

    fn view(
        &mut self,
        key: Key,
        format: ColorFormat,
        indexed: Option<&IndexedPixels>,
    ) -> Result<Option<TexturePixels<'static>>, RenderError> {
        let found = self
            .cache
            .iter()
            .find_map(|(entry, _)| entry.contains(key).then_some(*entry));
        let Some(found) = found else {
            return Ok(None);
        };
        let owner = self
            .cache
            .acquire(&found)
            .ok_or(RenderError::InvalidTexture)?;
        let region = Region::new(key.x - found.x, key.y - found.y, key.width, key.height)
            .map_err(|_| RenderError::InvalidTexture)?;
        let pixels = if let Some(indexed) = indexed {
            TexturePixels::cached_indexed(
                owner,
                indexed.palette.clone(),
                found.width as u16,
                found.height as u16,
                found.row_bytes(SampleFormat::Indexed(indexed.format))?,
                indexed.format,
            )?
        } else {
            TexturePixels::cached(owner, found.layout(format)?)
        };
        pixels.into_region(region).map(Some)
    }

    fn publish(&mut self, key: Key, pixels: Handle<CachedPixels>) -> Result<(), RenderError> {
        match self.cache.entry(key) {
            Entry::Vacant(entry) => {
                entry
                    .reinsert(pixels)
                    .map_err(|_| RenderError::InvalidScope)?;
            }
            Entry::Occupied(_) => return Err(RenderError::InvalidScope),
        }
        Ok(())
    }
}

struct ReadRegion {
    key: Key,
    pixels: Handle<CachedPixels>,
    filled: usize,
    group: usize,
    ordinal: usize,
}

struct ReadState {
    source: AssetSource,
    pending: Option<ReadRegion>,
    encoded: Option<Box<EncodedImage>>,
}

struct IndexedPixels {
    format: IndexedFormat,
    stride: usize,
    palette: Handle<CachedPixels>,
}

// Only a decoded source should keep the regional reader and its codecs
// reachable from the renderer. Static and mapped textures never construct one.
struct RegionReader {
    cached: fn(&DecodedTexture, Region) -> Result<Option<TexturePixels<'static>>, RenderError>,
    poll: fn(
        &DecodedTexture,
        Region,
        &mut Context<'_>,
    ) -> Poll<Result<TexturePixels<'static>, RenderError>>,
}

pub(super) struct DecodedTexture {
    reader: &'static RegionReader,
    state: State<ReadState>,
    pool: Pool,
    source: u64,
    start: usize,
    layout: PlaneLayout,
    indexed: Option<IndexedPixels>,
    _storage: Allocation,
    #[allow(dead_code)]
    // Read by TextureKey when upload-cache capability is active (ZST otherwise).
    pub(super) identity: TextureIdentity,
}

impl DecodedTexture {
    pub(super) fn into_texture(
        source: AssetSource,
        image: SourceImage,
        pool: Pool,
        storage: &mut DecodePool,
        palette: Option<Handle<CachedPixels>>,
    ) -> Result<Texture<'static>, LoadError> {
        let info = source.info().ok_or(AssetError::InvalidSource)?;
        if info.access != SourceAccess::Random {
            return Err(AssetError::Unsupported.into());
        }
        let bytes = core::mem::size_of::<Self>() + TextureIdentity::HEAP_OVERHEAD_BYTES;
        let (id, allocation) = storage.source(bytes).map_err(|_| AssetError::Capacity)?;
        let layout = image.layout;
        let indexed = match (image.indexed, palette) {
            (Some(indexed), Some(palette)) => Some(IndexedPixels {
                format: indexed.format,
                stride: indexed.stride,
                palette,
            }),
            (None, None) => None,
            _ => return Err(AssetError::InvalidSource.into()),
        };
        Ok(Texture::from_layout(
            TexBuf::Decoded(Box::new(Self {
                reader: &RegionReader {
                    cached: Self::cached_region,
                    poll: Self::poll_source,
                },
                state: State::new(ReadState {
                    source,
                    pending: None,
                    encoded: image.encoded,
                }),
                pool,
                source: id,
                start: image.range.start,
                layout,
                indexed,
                _storage: allocation,
                identity: TextureIdentity::new(),
            })),
            layout,
            false,
        ))
    }

    pub(super) fn layout(&self) -> PlaneLayout {
        self.layout
    }

    pub(super) fn sample_format(&self) -> SampleFormat {
        self.indexed.as_ref().map_or_else(
            || self.layout.format().sample_format(),
            |p| SampleFormat::Indexed(p.format),
        )
    }

    pub(super) fn indexed_palette(&self) -> Option<IndexedPalette<'_>> {
        IndexedPalette::from_rgba_bytes(&self.indexed.as_ref()?.palette.bytes)
    }

    pub(super) fn cache_size(&self) -> usize {
        self._storage.bytes()
    }

    pub(super) fn pixels_in(
        &self,
        region: Region,
    ) -> Result<Option<TexturePixels<'static>>, RenderError> {
        (self.reader.cached)(self, region)
    }

    fn cached_region(&self, region: Region) -> Result<Option<TexturePixels<'static>>, RenderError> {
        self.pool
            .try_with(|pool| {
                pool.view(
                    Key::new(self.source, region),
                    self.layout.format(),
                    self.indexed.as_ref(),
                )
            })
            .map_err(super::state_error)?
    }

    pub(super) fn poll_pixels_in(
        &self,
        region: Region,
        cx: &mut Context<'_>,
    ) -> Poll<Result<TexturePixels<'static>, RenderError>> {
        (self.reader.poll)(self, region, cx)
    }

    fn poll_source(
        &self,
        region: Region,
        cx: &mut Context<'_>,
    ) -> Poll<Result<TexturePixels<'static>, RenderError>> {
        {
            let mut pool =
                core::task::ready!(self.pool.poll_take(cx)).map_err(super::state_error)?;
            if let Some(pixels) = pool.view(
                Key::new(self.source, region),
                self.layout.format(),
                self.indexed.as_ref(),
            )? {
                return Poll::Ready(Ok(pixels));
            }
        }
        let mut reading =
            core::task::ready!(self.state.poll_take(cx)).map_err(super::state_error)?;
        let state = &mut *reading;
        let wanted = Key::new(self.source, region);
        if state.pending.is_none() {
            let mut pool =
                core::task::ready!(self.pool.poll_take(cx)).map_err(super::state_error)?;
            if let Some(pixels) = pool.view(wanted, self.layout.format(), self.indexed.as_ref())? {
                return Poll::Ready(Ok(pixels));
            }
            let format = self.sample_format();
            let key = wanted.byte_aligned(format);
            let pixels = pool.begin(key, format)?;
            state.pending = Some(ReadRegion {
                key,
                pixels,
                filled: 0,
                group: 0,
                ordinal: 0,
            });
        }
        let result = self.poll_region(state, cx);
        match result {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => {
                state.pending = None;
                Poll::Ready(Err(error))
            }
            Poll::Ready(Ok(())) => {
                let mut pool =
                    core::task::ready!(self.pool.poll_take(cx)).map_err(super::state_error)?;
                let complete = state.pending.take().expect("completed region");
                pool.publish(complete.key, complete.pixels)?;
                if let Some(pixels) =
                    pool.view(wanted, self.layout.format(), self.indexed.as_ref())?
                {
                    Poll::Ready(Ok(pixels))
                } else {
                    // Finish an already submitted read before admitting a changed region.
                    drop(pool);
                    drop(reading);
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            }
        }
    }

    fn poll_region(
        &self,
        state: &mut ReadState,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), RenderError>> {
        let pending = state.pending.as_mut().expect("admitted region");
        if let Some(encoded) = state.encoded.as_mut() {
            return encoded.poll_region(&mut state.source, pending, &self.pool, cx);
        }
        let format = self.sample_format();
        let row_bytes = pending.key.row_bytes(format)?;
        let source_stride = self
            .indexed
            .as_ref()
            .map_or(self.layout.stride_bytes(), |i| i.stride);
        let x_offset = format
            .minimum_stride(pending.key.x)
            .ok_or(RenderError::InvalidTexture)? as usize;
        let pixels = &mut pending
            .pixels
            .get_mut()
            .ok_or(RenderError::InvalidScope)?
            .bytes;
        let mut budget = LoadBudget::default();
        loop {
            if pending.filled == pixels.len() {
                return Poll::Ready(Ok(()));
            }
            let row = pending.filled / row_bytes;
            let column = pending.filled % row_bytes;
            let count = row_bytes - column;
            let offset =
                self.start + (pending.key.y as usize + row) * source_stride + x_offset + column;
            let count = core::task::ready!(state.source.poll_read_budgeted(
                offset as u64,
                &mut pixels[pending.filled..pending.filled + count],
                cx,
                &mut budget
            ))
            .map_err(source_error)?;
            if count == 0 {
                return Poll::Ready(Err(RenderError::InvalidTexture));
            }
            pending.filled += count;
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/render/texture/decoded.rs"]
mod tests;
