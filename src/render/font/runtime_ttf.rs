//! Runtime TrueType/OpenType font provider backed by `ttf-parser` and the
//! built-in antialiased scanline rasterizer with dynamic shelf-packed A8 atlas
//! paging.
//!
//! Rasterized glyphs are packed into fixed-budget `A8` atlas pages so GPU
//! backends (`wgpu`, `sdl-gpu`) batch entire glyph runs and consecutive labels
//! into a single instanced draw call under a shared [`FontSurfaceId`].
//!
//! - Appending a new glyph into an existing page keeps its [`FontSurfaceId`]
//!   stable and increments [`GlyphSurface::content_revision`], allowing GPU
//!   backends to upload the updated page texture in place without reallocating.
//! - Evicting and recycling the least-recently-used page increments its page
//!   generation and produces a fresh [`FontSurfaceId`], avoiding mid-frame
//!   aliasing against earlier queued GPU draw commands while reusing the
//!   existing CPU pixel storage with zero heap allocations.

#[cfg(target_has_atomic = "ptr")]
use alloc::sync::Arc;
use alloc::{borrow::Cow, boxed::Box, rc::Rc, vec, vec::Vec};
use core::{
    cell::RefCell,
    fmt,
    num::NonZeroU16,
    ops::{Deref, Range},
};

use hashbrown::HashTable;
use ttf_parser::{Face, FaceParsingError, OutlineBuilder, RawFace, Tag};

use super::{
    Font, FontFaceId, FontMetrics, FontProvider, FontSurfaceId, GlyphId, GlyphSurface, RasterGlyph,
};
use crate::{
    core::resource::SharedBytes,
    render::{
        path::PathCmd,
        raster::{FillRule, LineSeg, ScanlineScratch, flatten_into, scanline_fill_aet},
    },
    types::{Fixed, Point},
};

/// Default glyph atlas byte budget (4 MiB = up to sixteen 512x512 A8 pages).
pub const DEFAULT_BUDGET_BYTES: usize = 4 * 1024 * 1024;

/// Maximum pixel size rasterized directly before the renderer scales up.
const MAX_RASTER_PPEM: u16 = 512;

/// Safety cap on a single rasterized glyph axis in pixels.
const MAX_GLYPH_EXTENT: u32 = 1024;

/// Smallest power-of-two atlas page side in pixels (`64x64` = 4 KiB).
const MIN_PAGE_SIDE: u32 = 64;

/// Largest default power-of-two atlas page side in pixels (`512x512` = 256 KiB).
/// Chosen so 4 full RGBA32-expanded pages fit inside `sdl-gpu`'s 4 MiB surface
/// budget and 64 R8 pages fit inside `wgpu`'s 16 MiB pool.
const MAX_PAGE_SIDE: u32 = 512;

/// Gutter in pixels added to each glyph's packed width and height to prevent
/// bilinear filtering bleed between adjacent glyphs.
const ATLAS_GUTTER: u32 = 1;

/// Maximum shelf height slack (pixels) when matching an existing shelf.
const SHELF_MAX_SLACK: u32 = 8;

/// Shared or owned backing bytes for [`RuntimeTtfFontProvider`].
#[derive(Clone)]
pub struct RuntimeTtfBytes(BytesInner);

#[derive(Clone)]
enum BytesInner {
    Shared(SharedBytes),
    #[cfg(target_has_atomic = "ptr")]
    Arc(Arc<[u8]>),
    #[cfg(target_has_atomic = "ptr")]
    Owner(Arc<dyn AsRef<[u8]> + Send + Sync>),
}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
struct MmapBacking {
    ptr: *mut libc::c_void,
    len: usize,
}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
// SAFETY: `MmapBacking` exclusively owns an immutable private read-only POSIX
// mapping (`PROT_READ | MAP_PRIVATE`) and releases it once in `Drop`.
unsafe impl Send for MmapBacking {}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
// SAFETY: `MmapBacking` only exposes shared immutable `&[u8]` views of a
// `PROT_READ` mapping with no interior mutability.
unsafe impl Sync for MmapBacking {}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
impl MmapBacking {
    /// # Safety
    /// The caller must uphold the `mmap` aliasing invariant documented on
    /// [`RuntimeTtfBytes::from_file_mmap`]: the backing file must not be
    /// concurrently modified or truncated while mapped.
    unsafe fn open(path: &std::path::Path) -> std::io::Result<Self> {
        use std::os::fd::AsRawFd;

        let file = std::fs::File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "font path is not a regular file",
            ));
        }
        let len_u64 = meta.len();
        if len_u64 == 0 {
            return Ok(Self {
                ptr: core::ptr::null_mut(),
                len: 0,
            });
        }
        let len = usize::try_from(len_u64).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "font file exceeds addressable mapping size",
            )
        })?;
        if len > isize::MAX as usize {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "font file exceeds slice length limit",
            ));
        }
        // SAFETY: `file` is an open regular file descriptor valid for the duration
        // of this call, `len` is nonzero and `<= isize::MAX`, and `PROT_READ | MAP_PRIVATE`
        // creates an immutable private mapping at offset 0. `MAP_FAILED` is checked
        // immediately before retaining the pointer; POSIX keeps the mapping alive
        // after `file` is closed.
        let ptr = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                len,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED || ptr.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { ptr, len })
    }
}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
impl AsRef<[u8]> for MmapBacking {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `self.ptr` was returned non-MAP_FAILED by `libc::mmap` for
        // `self.len` readable bytes (`<= isize::MAX`), remains mapped until `Drop`,
        // and the `from_file_mmap` caller guaranteed the file is not mutated or
        // truncated while mapped.
        unsafe { core::slice::from_raw_parts(self.ptr.cast::<u8>(), self.len) }
    }
}

#[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
impl Drop for MmapBacking {
    fn drop(&mut self) {
        if self.len > 0 && !self.ptr.is_null() {
            // SAFETY: `(self.ptr, self.len)` is the exact active mapping returned
            // by `libc::mmap` in `MmapBacking::open` and is unmapped exactly once.
            unsafe {
                let _ = libc::munmap(self.ptr, self.len);
            }
        }
    }
}

impl RuntimeTtfBytes {
    /// Wraps an arbitrary zero-copy byte owner (such as a `memmap2::Mmap`,
    /// `bytes::Bytes`, or custom immutable buffer) without copying font data
    /// onto the Rust heap (`buffer_bytes() == 0`).
    #[cfg(target_has_atomic = "ptr")]
    #[inline]
    pub fn from_owner<B>(owner: B) -> Self
    where
        B: AsRef<[u8]> + Send + Sync + 'static,
    {
        Self(BytesInner::Owner(Arc::new(owner)))
    }

    /// Memory-maps a font file read-only (`PROT_READ | MAP_PRIVATE`) so large
    /// TrueType/OpenType/TTC faces (such as 30–50 MiB system CJK collections)
    /// are demand-paged by the OS with zero Rust heap copy (`buffer_bytes() == 0`).
    ///
    /// # Safety
    ///
    /// The underlying file at `path` must not be modified or truncated by any
    /// process for the entire lifetime of the returned [`RuntimeTtfBytes`] and
    /// any clones or [`RuntimeTtfFontProvider`] / [`Font`] instances derived
    /// from it. System font files in read-only OS directories satisfy this
    /// requirement.
    #[cfg(all(feature = "std", unix, target_has_atomic = "ptr"))]
    pub unsafe fn from_file_mmap(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        // SAFETY: Caller upholds the read-only non-truncation contract above.
        let backing = unsafe { MmapBacking::open(path.as_ref())? };
        Ok(Self::from_owner(backing))
    }

    /// Borrows the raw TrueType/OpenType bytes.
    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        match &self.0 {
            BytesInner::Shared(bytes) => bytes.as_slice(),
            #[cfg(target_has_atomic = "ptr")]
            BytesInner::Arc(bytes) => bytes.as_ref(),
            #[cfg(target_has_atomic = "ptr")]
            BytesInner::Owner(owner) => (**owner).as_ref(),
        }
    }

    /// Heap bytes owned by this buffer (0 for static or memory-mapped data).
    #[inline]
    pub fn buffer_bytes(&self) -> usize {
        match &self.0 {
            BytesInner::Shared(bytes) => bytes.buffer_bytes(),
            #[cfg(target_has_atomic = "ptr")]
            BytesInner::Arc(bytes) => bytes.len(),
            #[cfg(target_has_atomic = "ptr")]
            BytesInner::Owner(_) => 0,
        }
    }
}

impl AsRef<[u8]> for RuntimeTtfBytes {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Deref for RuntimeTtfBytes {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for RuntimeTtfBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeTtfBytes")
            .field("len", &self.as_slice().len())
            .field("buffer_bytes", &self.buffer_bytes())
            .finish()
    }
}

impl From<&'static [u8]> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: &'static [u8]) -> Self {
        Self(BytesInner::Shared(SharedBytes::from_static(bytes)))
    }
}

impl<const N: usize> From<&'static [u8; N]> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: &'static [u8; N]) -> Self {
        Self(BytesInner::Shared(SharedBytes::from_static(bytes)))
    }
}

impl From<Vec<u8>> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: Vec<u8>) -> Self {
        Self(BytesInner::Shared(SharedBytes::from(bytes)))
    }
}

impl From<Box<[u8]>> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: Box<[u8]>) -> Self {
        Self(BytesInner::Shared(SharedBytes::from(bytes)))
    }
}

impl From<Rc<[u8]>> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: Rc<[u8]>) -> Self {
        Self(BytesInner::Shared(SharedBytes::from(bytes)))
    }
}

impl From<SharedBytes> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: SharedBytes) -> Self {
        Self(BytesInner::Shared(bytes))
    }
}

impl From<Cow<'static, [u8]>> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: Cow<'static, [u8]>) -> Self {
        match bytes {
            Cow::Borrowed(slice) => Self::from(slice),
            Cow::Owned(vec) => Self::from(vec),
        }
    }
}

#[cfg(target_has_atomic = "ptr")]
impl From<Arc<[u8]>> for RuntimeTtfBytes {
    #[inline]
    fn from(bytes: Arc<[u8]>) -> Self {
        Self(BytesInner::Arc(bytes))
    }
}

/// Errors returned when opening a TrueType/OpenType face for runtime rasterization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RuntimeTtfError {
    /// Parsing the SFNT/TTC container or required tables failed.
    Parse(FaceParsingError),
    /// The font declared a zero `units_per_em`.
    InvalidUnitsPerEm,
    /// The font contains zero glyphs.
    EmptyFont,
    /// The font has no usable Unicode `cmap` subtable.
    MissingCmap,
    /// The font has no usable `hmtx` horizontal metrics table.
    MissingHorizontalMetrics,
    /// The font has neither TrueType (`glyf`/`loca`) nor CFF (`CFF `/`CFF2`) outlines.
    MissingOutlines,
    /// Requested logical font size was zero.
    InvalidSize,
}

impl fmt::Display for RuntimeTtfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(err) => write!(f, "failed to parse TTF/OTF face: {err}"),
            Self::InvalidUnitsPerEm => f.write_str("TTF/OTF face has zero units_per_em"),
            Self::EmptyFont => f.write_str("TTF/OTF face contains zero glyphs"),
            Self::MissingCmap => f.write_str("TTF/OTF face has no usable Unicode cmap table"),
            Self::MissingHorizontalMetrics => {
                f.write_str("TTF/OTF face has no usable hmtx horizontal metrics table")
            }
            Self::MissingOutlines => {
                f.write_str("TTF/OTF face has neither TrueType nor CFF glyph outlines")
            }
            Self::InvalidSize => f.write_str("font size must be nonzero"),
        }
    }
}

impl core::error::Error for RuntimeTtfError {}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct GlyphCacheKey {
    glyph_id: u16,
    ppem: u16,
}

#[inline]
fn hash_key(key: GlyphCacheKey) -> u64 {
    let packed = (u64::from(key.ppem) << 16) | u64::from(key.glyph_id);
    let mixed = packed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    mixed ^ (mixed >> 32)
}

#[inline]
fn choose_page_side(budget_bytes: usize) -> u32 {
    let mut side = MAX_PAGE_SIDE;
    while side > MIN_PAGE_SIDE {
        let page_bytes = (side as usize) * (side as usize);
        if page_bytes.saturating_mul(2) <= budget_bytes {
            return side;
        }
        side >>= 1;
    }
    MIN_PAGE_SIDE
}

#[derive(Clone, Copy, Debug)]
struct Shelf {
    y: u32,
    height: u32,
    cursor_x: u32,
}

struct AtlasPage {
    side: u32,
    pixels: Box<[u8]>,
    shelves: Vec<Shelf>,
    next_shelf_y: u32,
    glyph_keys: Vec<GlyphCacheKey>,
    generation: u64,
    content_revision: u64,
    last_used_tick: u64,
}

impl AtlasPage {
    fn new(side: u32, tick: u64) -> Self {
        let len = (side as usize).saturating_mul(side as usize);
        Self {
            side,
            pixels: vec![0u8; len].into_boxed_slice(),
            shelves: Vec::new(),
            next_shelf_y: 0,
            glyph_keys: Vec::new(),
            generation: 1,
            content_revision: 1,
            last_used_tick: tick,
        }
    }

    #[inline]
    fn surface_id(&self, base: u64, page_idx: usize) -> FontSurfaceId {
        let tag = ((page_idx as u64).wrapping_add(1) << 32) ^ self.generation;
        let mixed = tag.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        FontSurfaceId::new(base ^ mixed ^ (mixed >> 32))
    }

    fn try_alloc(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let pw = w.checked_add(ATLAS_GUTTER)?;
        let ph = h.checked_add(ATLAS_GUTTER)?;
        if pw > self.side || ph > self.side {
            return None;
        }

        // First look for the tightest existing shelf that fits horizontally.
        let mut best_shelf: Option<(usize, u32)> = None;
        for (idx, shelf) in self.shelves.iter().enumerate() {
            if shelf.height >= ph
                && shelf.height - ph <= SHELF_MAX_SLACK
                && shelf
                    .cursor_x
                    .checked_add(pw)
                    .is_some_and(|x| x <= self.side)
            {
                let slack = shelf.height - ph;
                if best_shelf.is_none_or(|(_, best_slack)| slack < best_slack) {
                    best_shelf = Some((idx, slack));
                    if slack == 0 {
                        break;
                    }
                }
            }
        }
        if let Some((idx, _)) = best_shelf {
            let shelf = &mut self.shelves[idx];
            let x = shelf.cursor_x;
            let y = shelf.y;
            shelf.cursor_x += pw;
            return Some((x, y));
        }

        // Otherwise open a new shelf if vertical space remains.
        if self
            .next_shelf_y
            .checked_add(ph)
            .is_some_and(|y_end| y_end <= self.side)
        {
            let y = self.next_shelf_y;
            self.shelves.push(Shelf {
                y,
                height: ph,
                cursor_x: pw,
            });
            self.next_shelf_y += ph;
            return Some((0, y));
        }
        None
    }

    fn blit_alpha(&mut self, dst_x: u32, dst_y: u32, w: u32, h: u32, src: &[u8]) {
        let stride = self.side as usize;
        let w_usize = w as usize;
        let h_usize = h as usize;
        for row in 0..h_usize {
            let dst_off = (dst_y as usize + row) * stride + (dst_x as usize);
            let src_off = row * w_usize;
            self.pixels[dst_off..dst_off + w_usize]
                .copy_from_slice(&src[src_off..src_off + w_usize]);
        }
        self.content_revision = self.content_revision.wrapping_add(1);
    }

    fn recycle(&mut self, tick: u64) {
        self.pixels.fill(0);
        self.shelves.clear();
        self.next_shelf_y = 0;
        self.glyph_keys.clear();
        self.generation = self.generation.wrapping_add(1);
        self.content_revision = self.content_revision.wrapping_add(1);
        self.last_used_tick = tick;
    }

    #[inline]
    fn pixel_bytes(&self) -> usize {
        self.pixels.len()
    }
}

struct OversizedGlyph {
    key: GlyphCacheKey,
    surface_id: FontSurfaceId,
    width: u32,
    height: u32,
    bearing_x: i32,
    bearing_y: i32,
    pixels: Box<[u8]>,
    last_used_tick: u64,
}

#[derive(Clone, Copy)]
enum GlyphLocation {
    Empty {
        bearing_x: i32,
        bearing_y: i32,
    },
    Atlas {
        page_idx: usize,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        bearing_x: i32,
        bearing_y: i32,
    },
    Oversized(usize),
}

struct IndexedGlyph {
    key: GlyphCacheKey,
    loc: GlyphLocation,
}

struct RasterScratch {
    cmds: Vec<PathCmd>,
    segs: Vec<LineSeg>,
    acc: Vec<Fixed>,
    crossings: Vec<(Fixed, i8)>,
    edges: ScanlineScratch,
    alpha_buf: Vec<u8>,
}

impl RasterScratch {
    fn new() -> Self {
        Self {
            cmds: Vec::new(),
            segs: Vec::new(),
            acc: Vec::new(),
            crossings: Vec::new(),
            edges: ScanlineScratch::new(),
            alpha_buf: Vec::new(),
        }
    }

    fn memory_bytes(&self) -> usize {
        self.cmds.capacity() * core::mem::size_of::<PathCmd>()
            + self.segs.capacity() * core::mem::size_of::<LineSeg>()
            + self.acc.capacity() * core::mem::size_of::<Fixed>()
            + self.crossings.capacity() * core::mem::size_of::<(Fixed, i8)>()
            + self.alpha_buf.capacity()
    }
}

struct PagedAtlasCache {
    budget_bytes: usize,
    page_side: u32,
    surface_id_base: u64,
    tick: u64,
    pages: Vec<AtlasPage>,
    active_page: usize,
    oversized: Vec<Option<OversizedGlyph>>,
    free_oversized: Vec<usize>,
    oversized_bytes: usize,
    index: HashTable<IndexedGlyph>,
    scratch: RasterScratch,
}

impl PagedAtlasCache {
    fn new(face_id: FontFaceId, budget_bytes: usize) -> Self {
        Self {
            budget_bytes,
            page_side: choose_page_side(budget_bytes),
            surface_id_base: face_id.value().rotate_left(23),
            tick: 0,
            pages: Vec::new(),
            active_page: 0,
            oversized: Vec::new(),
            free_oversized: Vec::new(),
            oversized_bytes: 0,
            index: HashTable::new(),
            scratch: RasterScratch::new(),
        }
    }

    #[inline]
    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    #[inline]
    fn cached_bytes(&self) -> usize {
        let page_bytes: usize = self.pages.iter().map(AtlasPage::pixel_bytes).sum();
        page_bytes.saturating_add(self.oversized_bytes)
    }

    #[inline]
    fn oversized_surface_id(&self, key: GlyphCacheKey) -> FontSurfaceId {
        FontSurfaceId::new(self.surface_id_base ^ (1u64 << 61) ^ hash_key(key))
    }

    #[inline]
    fn get_and_touch(&mut self, key: GlyphCacheKey) -> Option<GlyphLocation> {
        let hash = hash_key(key);
        let loc = self.index.find(hash, |entry| entry.key == key)?.loc;
        let tick = self.next_tick();
        match loc {
            GlyphLocation::Empty { .. } => {}
            GlyphLocation::Atlas { page_idx, .. } => {
                self.pages[page_idx].last_used_tick = tick;
            }
            GlyphLocation::Oversized(slot) => {
                if let Some(entry) = self.oversized[slot].as_mut() {
                    entry.last_used_tick = tick;
                }
            }
        }
        Some(loc)
    }

    fn remove_key(&mut self, key: GlyphCacheKey) {
        if let Ok(found) = self.index.find_entry(hash_key(key), |e| e.key == key) {
            found.remove();
        }
    }

    fn insert_empty(&mut self, key: GlyphCacheKey) -> GlyphLocation {
        let loc = GlyphLocation::Empty {
            bearing_x: 0,
            bearing_y: 0,
        };
        self.remove_key(key);
        self.index
            .insert_unique(hash_key(key), IndexedGlyph { key, loc }, |e| {
                hash_key(e.key)
            });
        loc
    }

    fn evict_oldest_oversized(&mut self) -> bool {
        let oldest = self
            .oversized
            .iter()
            .enumerate()
            .filter_map(|(idx, slot)| slot.as_ref().map(|entry| (idx, entry.last_used_tick)))
            .min_by_key(|&(_, tick)| tick);
        let Some((slot_idx, _)) = oldest else {
            return false;
        };
        if let Some(entry) = self.oversized[slot_idx].take() {
            self.remove_key(entry.key);
            self.oversized_bytes = self.oversized_bytes.saturating_sub(entry.pixels.len());
            self.free_oversized.push(slot_idx);
            true
        } else {
            false
        }
    }

    fn pick_lru_page(&self) -> usize {
        self.pages
            .iter()
            .enumerate()
            .min_by_key(|(_, page)| page.last_used_tick)
            .map_or(0, |(idx, _)| idx)
    }

    fn recycle_page(&mut self, page_idx: usize) {
        let keys = core::mem::take(&mut self.pages[page_idx].glyph_keys);
        for old_key in &keys {
            self.remove_key(*old_key);
        }
        let tick = self.next_tick();
        let page = &mut self.pages[page_idx];
        page.glyph_keys = keys;
        page.recycle(tick);
    }

    fn insert_atlas(
        &mut self,
        key: GlyphCacheKey,
        w: u32,
        h: u32,
        bearing_x: i32,
        bearing_y: i32,
    ) -> GlyphLocation {
        let tick = self.next_tick();
        let page_bytes = (self.page_side as usize).saturating_mul(self.page_side as usize);

        // 1. Try active page first, then scan other existing pages.
        let mut chosen: Option<(usize, (u32, u32))> = None;
        if !self.pages.is_empty() {
            let active = self.active_page.min(self.pages.len() - 1);
            if let Some(pos) = self.pages[active].try_alloc(w, h) {
                chosen = Some((active, pos));
            } else {
                for idx in 0..self.pages.len() {
                    if idx == active {
                        continue;
                    }
                    if let Some(pos) = self.pages[idx].try_alloc(w, h) {
                        chosen = Some((idx, pos));
                        break;
                    }
                }
            }
        }

        // 2. Allocate a fresh page if budget allows (or if no page exists yet).
        if chosen.is_none() {
            let can_grow = self.pages.is_empty()
                || self.cached_bytes().saturating_add(page_bytes) <= self.budget_bytes;
            if can_grow {
                let mut page = AtlasPage::new(self.page_side, tick);
                let pos = page
                    .try_alloc(w, h)
                    .expect("fresh atlas page must fit normal glyph");
                let idx = self.pages.len();
                self.pages.push(page);
                chosen = Some((idx, pos));
            } else {
                // Evict oversized slots first if they are consuming page budget.
                while self.cached_bytes().saturating_add(page_bytes) > self.budget_bytes {
                    if !self.evict_oldest_oversized() {
                        break;
                    }
                }
                if self.cached_bytes().saturating_add(page_bytes) <= self.budget_bytes {
                    let mut page = AtlasPage::new(self.page_side, tick);
                    let pos = page
                        .try_alloc(w, h)
                        .expect("fresh atlas page must fit normal glyph");
                    let idx = self.pages.len();
                    self.pages.push(page);
                    chosen = Some((idx, pos));
                } else {
                    // Recycle the least-recently-used page in place (zero heap allocs).
                    let victim = self.pick_lru_page();
                    self.recycle_page(victim);
                    let pos = self.pages[victim]
                        .try_alloc(w, h)
                        .expect("recycled atlas page must fit normal glyph");
                    chosen = Some((victim, pos));
                }
            }
        }

        let (page_idx, (x, y)) = chosen.expect("atlas slot chosen");
        self.active_page = page_idx;
        let alpha_src = self.scratch.alpha_buf.as_slice();
        let page = &mut self.pages[page_idx];
        page.blit_alpha(x, y, w, h, alpha_src);
        page.last_used_tick = tick;
        page.glyph_keys.push(key);

        let loc = GlyphLocation::Atlas {
            page_idx,
            x,
            y,
            w,
            h,
            bearing_x,
            bearing_y,
        };
        self.remove_key(key);
        self.index
            .insert_unique(hash_key(key), IndexedGlyph { key, loc }, |e| {
                hash_key(e.key)
            });
        loc
    }

    fn insert_oversized(
        &mut self,
        key: GlyphCacheKey,
        w: u32,
        h: u32,
        bearing_x: i32,
        bearing_y: i32,
    ) -> GlyphLocation {
        let len = (w as usize).saturating_mul(h as usize);
        while self.cached_bytes().saturating_add(len) > self.budget_bytes {
            if !self.evict_oldest_oversized() {
                break;
            }
        }
        let pixels = self.scratch.alpha_buf[..len].to_vec().into_boxed_slice();
        let tick = self.next_tick();
        let surface_id = self.oversized_surface_id(key);
        let entry = OversizedGlyph {
            key,
            surface_id,
            width: w,
            height: h,
            bearing_x,
            bearing_y,
            pixels,
            last_used_tick: tick,
        };
        let slot_idx = if let Some(reused) = self.free_oversized.pop() {
            self.oversized[reused] = Some(entry);
            reused
        } else {
            let idx = self.oversized.len();
            self.oversized.push(Some(entry));
            idx
        };
        self.oversized_bytes = self.oversized_bytes.saturating_add(len);
        let loc = GlyphLocation::Oversized(slot_idx);
        self.remove_key(key);
        self.index
            .insert_unique(hash_key(key), IndexedGlyph { key, loc }, |e| {
                hash_key(e.key)
            });
        loc
    }

    fn set_budget(&mut self, budget_bytes: usize) {
        self.budget_bytes = budget_bytes;
        let new_side = choose_page_side(budget_bytes);
        if new_side != self.page_side || self.cached_bytes() > budget_bytes {
            self.clear_all();
            self.page_side = new_side;
        }
    }

    fn clear_all(&mut self) {
        self.pages.clear();
        self.active_page = 0;
        self.oversized.clear();
        self.free_oversized.clear();
        self.oversized_bytes = 0;
        self.index.clear();
    }

    fn memory_bytes(&self) -> usize {
        self.cached_bytes()
            .saturating_add(self.scratch.memory_bytes())
    }
}

struct OutlineCollector<'a> {
    cmds: &'a mut Vec<PathCmd>,
    scale: f32,
    overflowed: bool,
}

impl OutlineCollector<'_> {
    #[inline]
    fn point(&mut self, x: f32, y: f32) -> Point {
        match (f32_to_fixed(x * self.scale), f32_to_fixed(-y * self.scale)) {
            (Some(px), Some(py)) => Point::new(px, py),
            _ => {
                self.overflowed = true;
                Point::ZERO
            }
        }
    }
}

impl OutlineBuilder for OutlineCollector<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.cmds.push(PathCmd::MoveTo(p));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.point(x, y);
        self.cmds.push(PathCmd::LineTo(p));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ctrl = self.point(x1, y1);
        let end = self.point(x, y);
        self.cmds.push(PathCmd::QuadTo { ctrl, end });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ctrl1 = self.point(x1, y1);
        let ctrl2 = self.point(x2, y2);
        let end = self.point(x, y);
        self.cmds.push(PathCmd::CubicTo { ctrl1, ctrl2, end });
    }

    fn close(&mut self) {
        self.cmds.push(PathCmd::Close);
    }
}

/// Runtime TrueType/OpenType [`FontProvider`] with on-demand antialiased `A8`
/// rasterization into shelf-packed, fixed-budget LRU atlas pages.
///
/// Designed for arbitrary Unicode / CJK fallback faces and user-loaded `.ttf` /
/// `.otf` files where ahead-of-time baking is impractical. Steady-state cache
/// hits allocate zero heap memory and batch glyphs sharing an atlas page into
/// a single GPU draw call.
pub struct RuntimeTtfFontProvider {
    face_id: FontFaceId,
    bytes: RuntimeTtfBytes,
    face_index: u32,
    units_per_em: u16,
    ascender: i16,
    descender: i16,
    line_gap: i16,
    number_of_glyphs: NonZeroU16,
    number_of_hmetrics: u16,
    cmap_range: Range<usize>,
    hmtx_range: Range<usize>,
    kern_range: Option<Range<usize>>,
    cache: RefCell<PagedAtlasCache>,
}

impl fmt::Debug for RuntimeTtfFontProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cache = self.cache.borrow();
        f.debug_struct("RuntimeTtfFontProvider")
            .field("face_id", &self.face_id)
            .field("face_index", &self.face_index)
            .field("units_per_em", &self.units_per_em)
            .field("glyph_count", &self.number_of_glyphs.get())
            .field("budget_bytes", &cache.budget_bytes)
            .field("page_side", &cache.page_side)
            .field("page_count", &cache.pages.len())
            .field("cached_bytes", &cache.cached_bytes())
            .field("cached_glyphs", &cache.index.len())
            .finish()
    }
}

impl RuntimeTtfFontProvider {
    /// Parses and validates a TrueType/OpenType face (or face inside a `.ttc`
    /// collection at `face_index`) using [`DEFAULT_BUDGET_BYTES`] (4 MiB) for
    /// its paged glyph atlas.
    pub fn from_bytes(
        bytes: impl Into<RuntimeTtfBytes>,
        face_index: u32,
    ) -> Result<Self, RuntimeTtfError> {
        let bytes: RuntimeTtfBytes = bytes.into();
        let slice = bytes.as_slice();
        let face = Face::parse(slice, face_index).map_err(RuntimeTtfError::Parse)?;
        let raw = RawFace::parse(slice, face_index).map_err(RuntimeTtfError::Parse)?;

        let units_per_em = face.units_per_em();
        if units_per_em == 0 {
            return Err(RuntimeTtfError::InvalidUnitsPerEm);
        }
        let number_of_glyphs =
            NonZeroU16::new(face.number_of_glyphs()).ok_or(RuntimeTtfError::EmptyFont)?;

        let has_unicode_cmap = face
            .tables()
            .cmap
            .is_some_and(|cmap| cmap.subtables.into_iter().any(|sub| sub.is_unicode()));
        if !has_unicode_cmap {
            return Err(RuntimeTtfError::MissingCmap);
        }
        let cmap_range = raw
            .table(Tag::from_bytes(b"cmap"))
            .and_then(|sub| subslice_range(slice, sub))
            .ok_or(RuntimeTtfError::MissingCmap)?;

        if face.tables().hmtx.is_none() {
            return Err(RuntimeTtfError::MissingHorizontalMetrics);
        }
        let hmtx_range = raw
            .table(Tag::from_bytes(b"hmtx"))
            .and_then(|sub| subslice_range(slice, sub))
            .ok_or(RuntimeTtfError::MissingHorizontalMetrics)?;

        let has_truetype_outlines = raw.table(Tag::from_bytes(b"glyf")).is_some()
            && raw.table(Tag::from_bytes(b"loca")).is_some();
        let has_cff_outlines = raw.table(Tag::from_bytes(b"CFF ")).is_some()
            || raw.table(Tag::from_bytes(b"CFF2")).is_some();
        if !has_truetype_outlines && !has_cff_outlines {
            return Err(RuntimeTtfError::MissingOutlines);
        }

        let has_usable_kern = face.tables().kern.is_some_and(|kern| {
            kern.subtables.into_iter().any(|sub| {
                sub.horizontal && !sub.variable && !sub.has_cross_stream && !sub.has_state_machine
            })
        });
        let kern_range = has_usable_kern
            .then(|| {
                raw.table(Tag::from_bytes(b"kern"))
                    .and_then(|sub| subslice_range(slice, sub))
            })
            .flatten();

        let face_id = derive_face_id(slice, &raw, face_index);
        let ascender = face.ascender();
        let descender = face.descender();
        let line_gap = face.line_gap();
        let number_of_hmetrics = face.tables().hhea.number_of_metrics;

        Ok(Self {
            face_id,
            bytes,
            face_index,
            units_per_em,
            ascender,
            descender,
            line_gap,
            number_of_glyphs,
            number_of_hmetrics,
            cmap_range,
            hmtx_range,
            kern_range,
            cache: RefCell::new(PagedAtlasCache::new(face_id, DEFAULT_BUDGET_BYTES)),
        })
    }

    /// Sets the fixed byte budget for the paged glyph atlas.
    #[must_use]
    pub fn with_budget_bytes(self, budget_bytes: usize) -> Self {
        self.cache.borrow_mut().set_budget(budget_bytes);
        self
    }

    /// Returns the face index within the backing font file or collection.
    #[inline]
    pub const fn face_index(&self) -> u32 {
        self.face_index
    }

    /// Returns the font's design `units_per_em`.
    #[inline]
    pub const fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// Returns the total number of glyphs declared in `maxp`.
    #[inline]
    pub const fn glyph_count(&self) -> u16 {
        self.number_of_glyphs.get()
    }

    /// Returns the configured atlas byte budget.
    #[inline]
    pub fn budget_bytes(&self) -> usize {
        self.cache.borrow().budget_bytes
    }

    /// Returns the side length (in pixels) of each square atlas page.
    #[inline]
    pub fn page_side(&self) -> u32 {
        self.cache.borrow().page_side
    }

    /// Returns the number of currently allocated atlas pages.
    #[inline]
    pub fn page_count(&self) -> usize {
        self.cache.borrow().pages.len()
    }

    /// Returns the bytes currently allocated for live atlas pages and oversized glyphs.
    #[inline]
    pub fn cached_bytes(&self) -> usize {
        self.cache.borrow().cached_bytes()
    }

    /// Returns the number of glyphs currently resident in the atlas index.
    #[inline]
    pub fn cached_glyph_count(&self) -> usize {
        self.cache.borrow().index.len()
    }

    /// Clears all atlas pages and frees retained pixel buffers.
    pub fn clear_cache(&mut self) {
        self.cache.get_mut().clear_all();
    }

    /// Scoped access to a rasterized glyph in the paged atlas.
    pub fn with_raster_glyph<R>(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
        visit: impl FnOnce(RasterGlyph<'_>) -> R,
    ) -> Option<R> {
        let mut visit = Some(visit);
        let mut out = None;
        let called = self.with_raster(glyph, layout_ppem, output_ppem, &mut |raster| {
            if let Some(f) = visit.take() {
                out = Some(f(raster));
            }
        });
        if called { out } else { None }
    }

    /// Wraps this provider in a [`Font`] handle at the given logical pixel size.
    pub fn into_font(self, family: impl Into<Cow<'static, str>>, size: u16) -> Font {
        Font::from_provider(family, size, Rc::new(self))
    }

    fn rasterize_miss(
        &self,
        cache: &mut PagedAtlasCache,
        glyph: GlyphId,
        raster_ppem: u16,
    ) -> Option<GlyphLocation> {
        let face = Face::parse(self.bytes.as_slice(), self.face_index).ok()?;
        let ttf_glyph = ttf_parser::GlyphId(glyph.value());
        let key = GlyphCacheKey {
            glyph_id: glyph.value(),
            ppem: raster_ppem,
        };

        let scratch = &mut cache.scratch;
        scratch.cmds.clear();
        let scale = f32::from(raster_ppem) / f32::from(self.units_per_em);
        let mut collector = OutlineCollector {
            cmds: &mut scratch.cmds,
            scale,
            overflowed: false,
        };
        let has_outline = face.outline_glyph(ttf_glyph, &mut collector).is_some();
        if !has_outline || collector.overflowed || scratch.cmds.is_empty() {
            return Some(cache.insert_empty(key));
        }

        flatten_into(&scratch.cmds, None, &mut scratch.segs);
        if scratch.segs.is_empty() {
            return Some(cache.insert_empty(key));
        }

        let mut min_x = Fixed::MAX;
        let mut min_y = Fixed::MAX;
        let mut max_x = Fixed::MIN;
        let mut max_y = Fixed::MIN;
        for seg in &scratch.segs {
            for p in [seg.p1, seg.p2] {
                if p.x < min_x {
                    min_x = p.x;
                }
                if p.y < min_y {
                    min_y = p.y;
                }
                if p.x > max_x {
                    max_x = p.x;
                }
                if p.y > max_y {
                    max_y = p.y;
                }
            }
        }

        let bx0 = min_x.floor().to_int();
        let by0 = min_y.floor().to_int();
        let bx1 = max_x.ceil().to_int();
        let by1 = max_y.ceil().to_int();
        if bx1 <= bx0 || by1 <= by0 {
            return Some(cache.insert_empty(key));
        }

        let width = u32::try_from(bx1 - bx0).ok()?;
        let height = u32::try_from(by1 - by0).ok()?;
        if width > MAX_GLYPH_EXTENT || height > MAX_GLYPH_EXTENT {
            return None;
        }
        let width_usize = usize::try_from(width).ok()?;
        let height_usize = usize::try_from(height).ok()?;
        let byte_len = width_usize.checked_mul(height_usize)?;

        scratch.alpha_buf.clear();
        scratch.alpha_buf.try_reserve(byte_len).ok()?;
        scratch.alpha_buf.resize(byte_len, 0u8);

        let mut has_ink = false;
        scanline_fill_aet(
            &scratch.segs,
            bx0,
            by0,
            bx1,
            by1,
            FillRule::NonZero,
            &mut scratch.acc,
            &mut scratch.crossings,
            &mut scratch.edges,
            |px, py, cov| {
                let Some(lx) = px.checked_sub(bx0).and_then(|v| usize::try_from(v).ok()) else {
                    return;
                };
                let Some(ly) = py.checked_sub(by0).and_then(|v| usize::try_from(v).ok()) else {
                    return;
                };
                if lx >= width_usize || ly >= height_usize {
                    return;
                }
                let alpha = ((cov.to_bits().clamp(0, 256) * 255 + 128) >> 8) as u8;
                if alpha != 0 {
                    has_ink = true;
                    scratch.alpha_buf[ly * width_usize + lx] = alpha;
                }
            },
        );

        if !has_ink {
            return Some(cache.insert_empty(key));
        }

        let bearing_x = bx0;
        let bearing_y = by0.saturating_neg();
        if width.saturating_add(ATLAS_GUTTER) <= cache.page_side
            && height.saturating_add(ATLAS_GUTTER) <= cache.page_side
        {
            Some(cache.insert_atlas(key, width, height, bearing_x, bearing_y))
        } else {
            Some(cache.insert_oversized(key, width, height, bearing_x, bearing_y))
        }
    }
}

impl FontProvider for RuntimeTtfFontProvider {
    fn face_id(&self) -> FontFaceId {
        self.face_id
    }

    fn map_char(&self, ch: char) -> Option<GlyphId> {
        let cmap = ttf_parser::cmap::Table::parse(&self.bytes.as_slice()[self.cmap_range.clone()])?;
        for subtable in cmap.subtables {
            if !subtable.is_unicode() {
                continue;
            }
            if let Some(id) = subtable.glyph_index(u32::from(ch))
                && id.0 != 0
            {
                return Some(GlyphId::new(id.0));
            }
        }
        None
    }

    fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<Fixed> {
        if glyph.value() >= self.number_of_glyphs.get() {
            return None;
        }
        let hmtx = ttf_parser::hmtx::Table::parse(
            self.number_of_hmetrics,
            self.number_of_glyphs,
            &self.bytes.as_slice()[self.hmtx_range.clone()],
        )?;
        let advance = hmtx.advance(ttf_parser::GlyphId(glyph.value()))?;
        Some(scale_font_units(
            i32::from(advance),
            ppem.max(1),
            self.units_per_em,
        ))
    }

    /// Interior-mutable paged atlas storage cannot hand out a long-lived
    /// [`RasterGlyph<'_>`] tied only to `&self`; callers must use
    /// [`FontProvider::with_raster`] (or [`Font::with_raster`]).
    fn raster(
        &self,
        _glyph: GlyphId,
        _layout_ppem: u16,
        _output_ppem: u16,
    ) -> Option<RasterGlyph<'_>> {
        None
    }

    fn with_raster(
        &self,
        glyph: GlyphId,
        layout_ppem: u16,
        output_ppem: u16,
        visit: &mut dyn FnMut(RasterGlyph<'_>),
    ) -> bool {
        if glyph.value() >= self.number_of_glyphs.get() {
            return false;
        }
        let layout_ppem = layout_ppem.max(1);
        let raster_ppem = output_ppem.clamp(1, MAX_RASTER_PPEM);
        let key = GlyphCacheKey {
            glyph_id: glyph.value(),
            ppem: raster_ppem,
        };

        let loc = {
            let mut cache = self.cache.borrow_mut();
            if let Some(hit) = cache.get_and_touch(key) {
                hit
            } else {
                let Some(inserted) = self.rasterize_miss(&mut cache, glyph, raster_ppem) else {
                    return false;
                };
                inserted
            }
        };

        let Ok(representation) = ::mirx::font::FontRepresentation::coverage(8, raster_ppem, 0)
        else {
            return false;
        };

        let cache = self.cache.borrow();
        let raster = match loc {
            GlyphLocation::Empty {
                bearing_x,
                bearing_y,
            } => {
                let Ok(surface) = GlyphSurface::new(
                    &[],
                    0,
                    0,
                    0,
                    ::mirx::image::SampleLayout::A8,
                    ::mirx::types::ByteAlignment::ONE,
                    FontSurfaceId::new(cache.surface_id_base),
                ) else {
                    return false;
                };
                RasterGlyph {
                    surface,
                    region: None,
                    offset_x: scale_px(bearing_x, layout_ppem, raster_ppem),
                    offset_y: scale_px(bearing_y, layout_ppem, raster_ppem),
                    representation,
                }
            }
            GlyphLocation::Atlas {
                page_idx,
                x,
                y,
                w,
                h,
                bearing_x,
                bearing_y,
            } => {
                let Some(page) = cache.pages.get(page_idx) else {
                    return false;
                };
                let surface_id = page.surface_id(cache.surface_id_base, page_idx);
                let Ok(surface) = GlyphSurface::new(
                    &page.pixels,
                    page.side,
                    page.side,
                    page.side,
                    ::mirx::image::SampleLayout::A8,
                    ::mirx::types::ByteAlignment::ONE,
                    surface_id,
                ) else {
                    return false;
                };
                let surface = surface.with_content_revision(page.content_revision);
                let Ok(region) = ::mirx::image::Region::new(x, y, w, h) else {
                    return false;
                };
                RasterGlyph {
                    surface,
                    region: Some(region),
                    offset_x: scale_px(bearing_x, layout_ppem, raster_ppem),
                    offset_y: scale_px(bearing_y, layout_ppem, raster_ppem),
                    representation,
                }
            }
            GlyphLocation::Oversized(slot_idx) => {
                let Some(entry) = cache.oversized.get(slot_idx).and_then(Option::as_ref) else {
                    return false;
                };
                let Ok(surface) = GlyphSurface::new(
                    &entry.pixels,
                    entry.width,
                    entry.height,
                    entry.width,
                    ::mirx::image::SampleLayout::A8,
                    ::mirx::types::ByteAlignment::ONE,
                    entry.surface_id,
                ) else {
                    return false;
                };
                let Ok(region) = ::mirx::image::Region::new(0, 0, entry.width, entry.height) else {
                    return false;
                };
                RasterGlyph {
                    surface,
                    region: Some(region),
                    offset_x: scale_px(entry.bearing_x, layout_ppem, raster_ppem),
                    offset_y: scale_px(entry.bearing_y, layout_ppem, raster_ppem),
                    representation,
                }
            }
        };
        visit(raster);
        true
    }

    fn metrics(&self, ppem: u16) -> FontMetrics {
        let ppem = ppem.max(1);
        let ascender = scale_font_units(i32::from(self.ascender), ppem, self.units_per_em);
        let descender = scale_font_units(i32::from(self.descender), ppem, self.units_per_em);
        let line_gap = scale_font_units(i32::from(self.line_gap), ppem, self.units_per_em);
        let line_height_bits = ascender
            .to_bits()
            .saturating_sub(descender.to_bits())
            .saturating_add(line_gap.to_bits())
            .max(0);
        FontMetrics {
            ascender,
            descender,
            line_height: Fixed::from_bits(line_height_bits),
        }
    }

    fn notdef_glyph(&self) -> Option<GlyphId> {
        Some(GlyphId::new(0))
    }

    fn pair_kerning(&self, left: GlyphId, right: GlyphId, ppem: u16) -> Fixed {
        let Some(range) = self.kern_range.as_ref() else {
            return Fixed::ZERO;
        };
        let Some(kern) = ttf_parser::kern::Table::parse(&self.bytes.as_slice()[range.clone()])
        else {
            return Fixed::ZERO;
        };
        let left = ttf_parser::GlyphId(left.value());
        let right = ttf_parser::GlyphId(right.value());
        let mut total: i32 = 0;
        for subtable in kern.subtables {
            if subtable.horizontal
                && !subtable.variable
                && !subtable.has_cross_stream
                && !subtable.has_state_machine
                && let Some(value) = subtable.glyphs_kerning(left, right)
            {
                total = total.saturating_add(i32::from(value));
            }
        }
        if total == 0 {
            Fixed::ZERO
        } else {
            scale_font_units(total, ppem.max(1), self.units_per_em)
        }
    }

    fn supports_complex_shaping(&self) -> bool {
        false
    }

    fn has_kerning(&self) -> bool {
        self.kern_range.is_some()
    }

    fn memory_bytes(&self) -> usize {
        self.bytes
            .buffer_bytes()
            .saturating_add(self.cache.borrow().memory_bytes())
    }
}

impl Font {
    /// Opens a TrueType/OpenType font at `face_index` for runtime rasterization
    /// using [`DEFAULT_BUDGET_BYTES`] for its paged glyph atlas.
    pub fn from_runtime_ttf(
        family: impl Into<Cow<'static, str>>,
        size: u16,
        bytes: impl Into<RuntimeTtfBytes>,
        face_index: u32,
    ) -> Result<Self, RuntimeTtfError> {
        if size == 0 {
            return Err(RuntimeTtfError::InvalidSize);
        }
        let provider = RuntimeTtfFontProvider::from_bytes(bytes, face_index)?;
        Ok(provider.into_font(family, size))
    }
}

#[inline]
fn subslice_range(full: &[u8], sub: &[u8]) -> Option<Range<usize>> {
    let base = full.as_ptr() as usize;
    let start = (sub.as_ptr() as usize).checked_sub(base)?;
    let end = start.checked_add(sub.len())?;
    (end <= full.len()).then_some(start..end)
}

#[inline]
fn f32_to_fixed(value: f32) -> Option<Fixed> {
    if !value.is_finite() {
        return None;
    }
    let scaled = value * 256.0;
    if !(-16_777_216.0..=16_777_216.0).contains(&scaled) {
        return None;
    }
    Some(Fixed::from_bits(scaled as i32))
}

#[inline]
fn scale_font_units(units: i32, ppem: u16, upem: u16) -> Fixed {
    let raw = units.saturating_mul(256);
    match crate::types::fixed::checked_scale_q24_8(raw, ppem, upem) {
        Some(scaled) => Fixed::from_bits(scaled),
        None if raw < 0 => Fixed::MIN,
        None => Fixed::MAX,
    }
}

#[inline]
fn scale_px(value: i32, requested_ppem: u16, design_ppem: u16) -> Fixed {
    let raw = value.saturating_mul(256);
    match crate::types::fixed::checked_scale_q24_8(raw, requested_ppem, design_ppem) {
        Some(scaled) => Fixed::from_bits(scaled),
        None if raw < 0 => Fixed::MIN,
        None => Fixed::MAX,
    }
}

fn sfnt_directory_slice(bytes: &[u8], face_index: u32) -> Option<&[u8]> {
    let sfnt_offset = if bytes.get(0..4) == Some(b"ttcf") {
        let num_fonts = u32::from_be_bytes(bytes.get(8..12)?.try_into().ok()?);
        if face_index >= num_fonts {
            return None;
        }
        let entry_off = 12usize.checked_add((face_index as usize).checked_mul(4)?)?;
        let off_bytes: [u8; 4] = bytes
            .get(entry_off..entry_off.checked_add(4)?)?
            .try_into()
            .ok()?;
        u32::from_be_bytes(off_bytes) as usize
    } else if face_index == 0 {
        0
    } else {
        return None;
    };

    let num_tables_bytes: [u8; 2] = bytes
        .get(sfnt_offset.checked_add(4)?..sfnt_offset.checked_add(6)?)?
        .try_into()
        .ok()?;
    let num_tables = usize::from(u16::from_be_bytes(num_tables_bytes));
    let dir_len = 12usize.checked_add(num_tables.checked_mul(16)?)?;
    bytes.get(sfnt_offset..sfnt_offset.checked_add(dir_len)?)
}

fn derive_face_id(bytes: &[u8], raw: &RawFace<'_>, face_index: u32) -> FontFaceId {
    const FULL_HASH_THRESHOLD: usize = 64 * 1024;
    const EDGE_SAMPLE_BYTES: usize = 4096;
    const TABLE_SAMPLE_BYTES: usize = 4096;

    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut feed = |slice: &[u8]| {
        for &byte in slice {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(b"mirui-runtime-ttf\0");
    feed(&face_index.to_le_bytes());
    feed(&(bytes.len() as u64).to_le_bytes());
    if bytes.len() <= FULL_HASH_THRESHOLD {
        feed(bytes);
    } else {
        // Avoid faulting every page of multi-megabyte mmapped fonts at startup:
        // hash header/tail edges, the face's SFNT table directory (which includes
        // every table's OpenType checksum/offset/length), and small identity tables.
        feed(&bytes[..EDGE_SAMPLE_BYTES]);
        feed(&bytes[bytes.len() - EDGE_SAMPLE_BYTES..]);
        if let Some(dir) = sfnt_directory_slice(bytes, face_index) {
            feed(dir);
        }
        for tag in [b"head", b"hhea", b"maxp", b"OS/2", b"name"] {
            if let Some(tbl) = raw.table(Tag::from_bytes(tag)) {
                feed(&tbl[..tbl.len().min(TABLE_SAMPLE_BYTES)]);
            }
        }
    }
    // Use bit 62 (leaving bit 63 to MIRX faces) so face IDs stay disjoint.
    FontFaceId::new((hash & !(1 << 63)) | (1 << 62))
}

#[cfg(test)]
#[path = "../../../tests/unit/render/font/runtime_ttf.rs"]
mod tests;
