#[cfg(test)]
#[path = "../../tests/unit/document/atomic_tests.rs"]
mod atomic_tests;
mod audio;
mod chunk_mut;
mod demotion;
#[cfg(test)]
#[path = "../../tests/unit/document/demotion_tests.rs"]
mod demotion_tests;
mod descriptor;
mod edit;
#[cfg(test)]
#[path = "../../tests/unit/document/flat_tests.rs"]
mod flat_tests;
mod font;
mod frames;
#[cfg(test)]
#[path = "../../tests/unit/document/hint_tests.rs"]
mod hint_tests;
mod image;
mod meta;
mod module;
mod options;
mod palette;
mod payload;
#[cfg(test)]
#[path = "../../tests/unit/document/policy_tests.rs"]
mod policy_tests;
mod primary;
#[cfg(test)]
#[path = "../../tests/unit/document/promotion_tests.rs"]
mod promotion_tests;
mod query;
pub(crate) mod raw;
mod reorder;
mod source;
mod vector;
mod writer;

pub use crate::error::{ChunkAccessError, DocumentError, EditError, EncodeError};
pub use chunk_mut::DocumentChunkMut;
pub use edit::ChunkEdit;
pub use options::{EncodeOptions, LayoutPolicy, OpenOptions};
pub use query::{ChunkIter, ChunksOfType, DocumentChunkRef, PayloadOrigin};
pub(crate) use raw::RawChunkPolicy;
#[cfg(test)]
pub(crate) use raw::{
    CriticalAssumption, PayloadInput, RawChunkInput, RelocationAssumption, ReservedBitsPolicy,
};

use alloc::{borrow::Cow, vec::Vec};

use descriptor::EvaluatedDescriptor;
use primary::open_primary_hint_state;
use source::{Origin, SourceRange};

use crate::payload::image::{ImageAssetParts, ImageMeta, validate_image_planes};
use crate::reader::{PreflightStatus, ReadError, preflight_chunk, require_understood_critical};
use crate::{
    ChunkFlags, ChunkId, ChunkType, FLAT_HEADER_LEN, FlatImageAsset, FlatImageView, Layout,
    PayloadLimits, PrimaryHints, ReadOptions, Reader,
};

#[cfg(test)]
const DEFAULT_MAX_CHUNKS: u16 = OpenOptions::DEFAULT_MAX_CHUNKS;

#[derive(Debug, Eq, PartialEq)]
enum PlaneStorage<'a> {
    SourceRange(SourceRange),
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
}

impl<'a> PlaneStorage<'a> {
    fn from_cow(plane: Cow<'a, [u8]>) -> Self {
        match plane {
            Cow::Borrowed(bytes) => Self::Borrowed(bytes),
            Cow::Owned(bytes) => Self::Owned(bytes),
        }
    }

    fn resolve<'document>(
        &'document self,
        origin: &'document Origin<'_>,
    ) -> Option<&'document [u8]> {
        match self {
            Self::SourceRange(range) => origin.resolve(*range),
            Self::Borrowed(bytes) => Some(bytes),
            Self::Owned(bytes) => Some(bytes.as_slice()),
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum FlatStorage<'a> {
    Planes {
        main: PlaneStorage<'a>,
        extra: Option<PlaneStorage<'a>>,
    },
    Payload {
        backing: PayloadStorage<'a>,
        main: SourceRange,
        extra: Option<SourceRange>,
    },
}

impl FlatStorage<'_> {
    fn resolve_planes<'document>(
        &'document self,
        origin: &'document Origin<'_>,
    ) -> Option<(&'document [u8], Option<&'document [u8]>)> {
        match self {
            Self::Planes { main, extra } => {
                let main = main.resolve(origin)?;
                let extra = match extra {
                    Some(plane) => Some(plane.resolve(origin)?),
                    None => None,
                };
                Some((main, extra))
            }
            Self::Payload {
                backing,
                main,
                extra,
            } => {
                let payload = backing.resolve_contiguous(origin)?;
                let main = main.get(payload)?;
                let extra = match extra {
                    Some(range) => Some(range.get(payload)?),
                    None => None,
                };
                Some((main, extra))
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
struct FlatRecord<'a> {
    image: ImageMeta,
    storage: FlatStorage<'a>,
}

impl FlatRecord<'_> {
    fn from_planes<'a>(
        image: ImageMeta,
        main: PlaneStorage<'a>,
        extra: Option<PlaneStorage<'a>>,
    ) -> FlatRecord<'a> {
        FlatRecord {
            image,
            storage: FlatStorage::Planes { main, extra },
        }
    }

    fn from_payload<'a>(
        image: ImageMeta,
        backing: PayloadStorage<'a>,
        main: SourceRange,
        extra: Option<SourceRange>,
    ) -> FlatRecord<'a> {
        debug_assert!(!matches!(backing, PayloadStorage::PromotedFlat));
        FlatRecord {
            image,
            storage: FlatStorage::Payload {
                backing,
                main,
                extra,
            },
        }
    }

    fn resolve_planes<'document>(
        &'document self,
        origin: &'document Origin<'_>,
    ) -> Option<(&'document [u8], Option<&'document [u8]>)> {
        self.storage.resolve_planes(origin)
    }

    #[cfg(test)]
    fn plane_storage(&self) -> Option<(&PlaneStorage<'_>, Option<&PlaneStorage<'_>>)> {
        match &self.storage {
            FlatStorage::Planes { main, extra } => Some((main, extra.as_ref())),
            FlatStorage::Payload { .. } => None,
        }
    }

    #[cfg(test)]
    fn main_storage(&self) -> &PlaneStorage<'_> {
        self.plane_storage()
            .expect("expected plane-backed FLAT storage")
            .0
    }

    #[cfg(test)]
    fn extra_storage(&self) -> Option<&PlaneStorage<'_>> {
        self.plane_storage()
            .expect("expected plane-backed FLAT storage")
            .1
    }
}

#[derive(Debug, Eq, PartialEq)]
struct ChunkNode<'a> {
    id: ChunkId,
    chunk_type: ChunkType,
    flags: ChunkFlags,
    payload: PayloadStorage<'a>,
    capability: RewriteCapability,
}

#[derive(Debug, Eq, PartialEq)]
struct ChunkSet<'a> {
    chunks: Vec<ChunkNode<'a>>,
    primary: Option<ChunkId>,
    primary_hints: PrimaryHintState,
    promoted_flat: Option<FlatRecord<'a>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PrimaryHintState {
    Derived,
    Explicit(PrimaryHints),
    PreservedOpaque(PrimaryHints),
    KnownNonImageDefault,
    Missing,
}

#[derive(Debug, Eq, PartialEq)]
enum DocumentState<'a> {
    Flat(FlatRecord<'a>),
    Chunk(ChunkSet<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TrailingState {
    None,
    Preserved,
    Discarded,
}

impl DocumentState<'_> {
    const fn layout(&self) -> Layout {
        match self {
            Self::Flat(_) => Layout::Flat,
            Self::Chunk(_) => Layout::Chunk,
        }
    }
}

struct OpenedDocument<'a> {
    logical_len: usize,
    state: DocumentState<'a>,
    trailing: TrailingState,
    dirty: bool,
    next_id: u32,
}

#[derive(Debug, Eq, PartialEq)]
enum PayloadStorage<'a> {
    SourceRange(SourceRange),
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
    PromotedFlat,
}

impl PayloadStorage<'_> {
    fn resolve_contiguous<'document>(
        &'document self,
        origin: &'document Origin<'_>,
    ) -> Option<&'document [u8]> {
        match self {
            Self::SourceRange(range) => origin.resolve(*range),
            Self::Borrowed(bytes) => Some(bytes),
            Self::Owned(bytes) => Some(bytes.as_slice()),
            Self::PromotedFlat => None,
        }
    }
}

/// Capabilities established for rewriting one raw payload.
///
/// Opaque opened source nodes default to preserve-only. Typed preflight and
/// explicit policy grant only the individual properties they establish.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
struct RewriteCapability(u8);

impl RewriteCapability {
    #[cfg(test)]
    const PRESERVE_ONLY: Self = Self(0);
    const RELOCATABLE: u8 = 1 << 0;
    const CRITICAL_UNDERSTOOD: u8 = 1 << 1;
    const PRESERVE_RESERVED_BITS: u8 = 1 << 2;

    const fn new(
        relocatable: bool,
        critical_understood: bool,
        preserve_reserved_bits: bool,
    ) -> Self {
        let mut bits = 0;
        if relocatable {
            bits |= Self::RELOCATABLE;
        }
        if critical_understood {
            bits |= Self::CRITICAL_UNDERSTOOD;
        }
        if preserve_reserved_bits {
            bits |= Self::PRESERVE_RESERVED_BITS;
        }
        Self(bits)
    }

    const fn is_relocatable(self) -> bool {
        self.0 & Self::RELOCATABLE != 0
    }

    const fn critical_understood(self) -> bool {
        self.0 & Self::CRITICAL_UNDERSTOOD != 0
    }

    const fn preserves_reserved_bits(self) -> bool {
        self.0 & Self::PRESERVE_RESERVED_BITS != 0
    }
}

/// Source-backed editable MIRX document.
///
/// Opening from a slice borrows the exact input. Opening from a `Vec` moves the
/// allocation into the document. Neither path copies source bytes.
pub struct Document<'a> {
    origin: Origin<'a>,
    logical_len: usize,
    state: DocumentState<'a>,
    trailing: TrailingState,
    payload_limits: PayloadLimits,
    dirty: bool,
    next_id: u32,
}

impl<'a> Document<'a> {
    /// Opens a document while borrowing its exact source bytes.
    pub fn open(source: &'a [u8]) -> Result<Self, DocumentError> {
        Self::open_with(source, &OpenOptions::new())
    }

    /// Opens a borrowed document with explicit resource and rewrite policies.
    ///
    /// Payload limits are copied into the document for later typed access and
    /// edits. Trailing bytes and raw capabilities follow the corresponding
    /// open options.
    pub fn open_with(source: &'a [u8], options: &OpenOptions<'_>) -> Result<Self, DocumentError> {
        Self::from_origin(Origin::Borrowed(source), options)
    }

    /// Opens a document by moving its exact source allocation without copying.
    pub fn from_vec(source: Vec<u8>) -> Result<Self, DocumentError> {
        Self::from_vec_with(source, &OpenOptions::new())
    }

    /// Opens an owned document with explicit resource and rewrite policies.
    ///
    /// Payload limits are copied into the document for later typed access and
    /// edits. Trailing bytes and raw capabilities follow the corresponding
    /// open options.
    pub fn from_vec_with(
        source: Vec<u8>,
        options: &OpenOptions<'_>,
    ) -> Result<Self, DocumentError> {
        Self::from_origin(Origin::Owned(source), options)
    }

    /// Creates a MIRX 1.0 FLAT document from validated image metadata and planes.
    ///
    /// Borrowed planes remain borrowed and owned planes move into the document
    /// without changing their allocations.
    pub fn new_flat(image: FlatImageAsset<'a>) -> Result<Self, EditError> {
        Self::new_flat_with_limits(image, &PayloadLimits::EMBEDDED)
    }

    /// Creates a MIRX 1.0 FLAT document with an explicit typed-operation budget.
    pub fn new_flat_with_limits(
        image: FlatImageAsset<'a>,
        payload_limits: &PayloadLimits,
    ) -> Result<Self, EditError> {
        let record = prepare_flat_record(image)?;
        Ok(Self {
            origin: Origin::New,
            logical_len: 0,
            state: DocumentState::Flat(record),
            trailing: TrailingState::None,
            payload_limits: *payload_limits,
            dirty: true,
            next_id: 0,
        })
    }

    /// Creates an empty MIRX 1.0 CHUNK document.
    pub const fn new() -> Self {
        Self::new_with_limits(&PayloadLimits::EMBEDDED)
    }

    /// Creates an empty MIRX 1.0 CHUNK document with an explicit typed-operation budget.
    pub const fn new_with_limits(payload_limits: &PayloadLimits) -> Self {
        Self {
            origin: Origin::New,
            logical_len: 0,
            state: DocumentState::Chunk(ChunkSet {
                chunks: Vec::new(),
                primary: None,
                primary_hints: PrimaryHintState::Missing,
                promoted_flat: None,
            }),
            trailing: TrailingState::None,
            payload_limits: *payload_limits,
            dirty: true,
            next_id: 0,
        }
    }

    /// Converts a current FLAT document to an editable CHUNK document.
    ///
    /// The image planes remain in their existing source-backed, borrowed, or
    /// owned storage. A successful conversion returns the stable identity of
    /// the promoted IMAGE node. A document that already uses CHUNK layout is
    /// left unchanged and returns `None`.
    pub fn promote_to_chunk(&mut self) -> Result<Option<ChunkId>, EditError> {
        self.promote_to_chunk_with(reserve_promoted_nodes)
    }

    fn promote_to_chunk_with<R>(&mut self, reserve: R) -> Result<Option<ChunkId>, EditError>
    where
        R: FnOnce(&mut Vec<ChunkNode<'a>>, usize) -> Result<(), EditError>,
    {
        self.ensure_mutable()?;
        match &self.state {
            DocumentState::Chunk(_) => return Ok(None),
            DocumentState::Flat(_) => {}
        }

        let ids = raw::ChunkIdPlan::new(self.next_id, 1)?;
        let id = ids.get(0).expect("one planned chunk ID must exist");
        let mut nodes = Vec::new();
        reserve(&mut nodes, 1)?;
        nodes.push(promoted_flat_node(id));

        let previous = core::mem::replace(
            &mut self.state,
            DocumentState::Chunk(ChunkSet {
                chunks: Vec::new(),
                primary: None,
                primary_hints: PrimaryHintState::Missing,
                promoted_flat: None,
            }),
        );
        let DocumentState::Flat(record) = previous else {
            unreachable!("FLAT layout was checked before promotion")
        };
        self.state = DocumentState::Chunk(promoted_chunk_set(record, nodes, id));
        self.next_id = ids.next_counter();
        self.dirty = true;
        Ok(Some(id))
    }

    #[cfg(test)]
    fn promote_to_chunk_with_reserve<R>(&mut self, reserve: R) -> Result<Option<ChunkId>, EditError>
    where
        R: FnOnce(&mut Vec<ChunkNode<'a>>, usize) -> Result<(), EditError>,
    {
        self.promote_to_chunk_with(reserve)
    }

    pub const fn layout(&self) -> Layout {
        self.state.layout()
    }

    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Returns the per-payload resource profile used by typed operations.
    pub const fn payload_limits(&self) -> &PayloadLimits {
        &self.payload_limits
    }

    /// Replaces the sole image of a current FLAT document without changing layout.
    ///
    /// An image with identical metadata and plane bytes is a no-op that retains
    /// the original source and plane storage.
    pub fn replace_flat_image(&mut self, image: FlatImageAsset<'a>) -> Result<(), EditError> {
        self.ensure_mutable()?;
        if !matches!(&self.state, DocumentState::Flat(_)) {
            return Err(EditError::FlatLayoutRequired);
        }

        let candidate = prepare_flat_record(image)?;
        let unchanged = {
            let DocumentState::Flat(current) = &self.state else {
                unreachable!("FLAT layout checked before preparing replacement");
            };
            flat_records_equal(&self.origin, current, &candidate)
        };
        if unchanged {
            return Ok(());
        }

        self.state = DocumentState::Flat(candidate);
        self.dirty = true;
        Ok(())
    }

    /// Explicitly discards preserved bytes after the logical MIRX boundary.
    ///
    /// The source allocation is retained. This removes the trailing-byte edit
    /// blocker and marks the document for a later rewrite.
    pub fn discard_trailing_bytes(&mut self) -> Result<(), EditError> {
        if matches!(self.trailing, TrailingState::Preserved) {
            self.trailing = TrailingState::Discarded;
            self.dirty = true;
        }
        Ok(())
    }

    /// Returns the validated image planes of a FLAT document.
    pub fn flat_image(&self) -> Option<FlatImageView<'_>> {
        let DocumentState::Flat(record) = &self.state else {
            return None;
        };
        let (main, extra) = record.resolve_planes(&self.origin)?;
        Some(FlatImageView::from_validated_planes(
            record.image,
            main,
            extra,
        ))
    }

    fn from_origin(origin: Origin<'a>, options: &OpenOptions<'_>) -> Result<Self, DocumentError> {
        let opened = {
            let source = origin
                .source()
                .ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
            inspect_source(source, options)?
        };
        let document = Self {
            origin,
            logical_len: opened.logical_len,
            state: opened.state,
            trailing: opened.trailing,
            payload_limits: *options.payload_limits(),
            dirty: opened.dirty,
            next_id: opened.next_id,
        };

        if let DocumentState::Chunk(chunks) = &document.state {
            debug_assert_eq!(
                usize::try_from(document.next_id).ok(),
                Some(chunks.chunks.len())
            );
        }

        if !document.origin_contains_logical_source() {
            return Err(DocumentError::Read(ReadError::SizeOverflow));
        }
        Ok(document)
    }

    pub(super) const fn ensure_mutable(&self) -> Result<(), EditError> {
        if matches!(self.trailing, TrailingState::Preserved) {
            return Err(EditError::PreservedTrailingBytesReadOnly);
        }
        Ok(())
    }

    fn origin_contains_logical_source(&self) -> bool {
        let Some(source) = self.origin.source() else {
            return self.logical_len == 0;
        };
        let Some(range) = SourceRange::checked(0, self.logical_len, source.len()) else {
            return false;
        };
        self.origin.resolve(range).is_some()
    }
}

impl Default for Document<'_> {
    fn default() -> Self {
        Self::new()
    }
}

fn promoted_flat_node<'a>(id: ChunkId) -> ChunkNode<'a> {
    ChunkNode {
        id,
        chunk_type: ChunkType::IMAGE,
        flags: ChunkFlags::NONE,
        payload: PayloadStorage::PromotedFlat,
        capability: RewriteCapability::new(true, true, false),
    }
}

fn promoted_chunk_set<'a>(
    record: FlatRecord<'a>,
    chunks: Vec<ChunkNode<'a>>,
    primary: ChunkId,
) -> ChunkSet<'a> {
    debug_assert_eq!(
        chunks
            .iter()
            .filter(|node| matches!(node.payload, PayloadStorage::PromotedFlat))
            .count(),
        1
    );
    ChunkSet {
        chunks,
        primary: Some(primary),
        primary_hints: PrimaryHintState::Derived,
        promoted_flat: Some(record),
    }
}

fn reserve_promoted_nodes(
    chunks: &mut Vec<ChunkNode<'_>>,
    additional: usize,
) -> Result<(), EditError> {
    chunks
        .try_reserve_exact(additional)
        .map_err(|_| EditError::AllocationFailed)
}

fn prepare_flat_record<'a>(image: FlatImageAsset<'a>) -> Result<FlatRecord<'a>, EditError> {
    let sizes = validate_image_planes(image.meta(), image.main(), image.extra())
        .map_err(EditError::InvalidPayload)?;
    let ImageAssetParts { meta, main, extra } = image.into_parts();
    let extra = if sizes.extra == 0 {
        None
    } else {
        Some(PlaneStorage::from_cow(
            extra.expect("validated nonempty extra plane must be present"),
        ))
    };
    Ok(FlatRecord::from_planes(
        meta,
        PlaneStorage::from_cow(main),
        extra,
    ))
}

fn flat_records_equal(
    origin: &Origin<'_>,
    current: &FlatRecord<'_>,
    candidate: &FlatRecord<'_>,
) -> bool {
    if current.image != candidate.image {
        return false;
    }
    let Some((current_main, current_extra)) = current.resolve_planes(origin) else {
        return false;
    };
    let Some((candidate_main, candidate_extra)) = candidate.resolve_planes(origin) else {
        return false;
    };
    if current_main != candidate_main {
        return false;
    }
    match (current_extra, candidate_extra) {
        (None, None) => true,
        (Some(current), Some(candidate)) => current == candidate,
        _ => false,
    }
}

fn inspect_source<'document>(
    source: &[u8],
    options: &OpenOptions<'_>,
) -> Result<OpenedDocument<'document>, DocumentError> {
    let read_options = ReadOptions::new()
        .with_max_chunks(options.max_chunks())
        .with_payload_limits(options.payload_limits())
        .with_trailing_bytes(options.trailing_bytes_policy());
    let reader = Reader::open_structural_with(source, &read_options)?;
    let trailing = if reader.has_trailing_bytes() {
        TrailingState::Preserved
    } else {
        TrailingState::None
    };
    let (state, next_id, state_dirty) = match (reader.layout(), reader.flat_image()) {
        (Layout::Flat, Some(image)) => (
            DocumentState::Flat(inspect_flat_image(image, reader.logical_len())?),
            0,
            false,
        ),
        (Layout::Flat, None) => unreachable!("validated FLAT documents expose an image"),
        (Layout::Chunk, _) => {
            let (chunks, next_id, dirty) = inspect_chunks(&reader, options, true, true)?;
            (DocumentState::Chunk(chunks), next_id, dirty)
        }
    };
    Ok(OpenedDocument {
        logical_len: reader.logical_len(),
        state,
        trailing,
        dirty: state_dirty,
        next_id,
    })
}

fn inspect_chunks<'document>(
    reader: &Reader<'_>,
    options: &OpenOptions<'_>,
    allow_reserved_normalize: bool,
    preserve_current_opaque_hints: bool,
) -> Result<(ChunkSet<'document>, u32, bool), DocumentError> {
    let entries = reader.chunks();
    let count = entries.len();
    let primary_index = reader.primary().map(|chunk| chunk.index());
    let wire_primary_hints = reader.primary_hints();
    let mut chunks = Vec::new();
    reserve_chunk_nodes(&mut chunks, count)?;

    let mut next_id = 0;
    let mut dirty = false;
    let mut primary_hints = PrimaryHintState::Missing;
    for chunk in entries {
        let preflight = preflight_chunk(chunk, options.payload_limits());
        let known_contract = matches!(preflight, Ok(PreflightStatus::Validated));
        let policy = extension_policy(options, chunk.chunk_type());
        let (descriptor, normalized) = EvaluatedDescriptor::for_open(
            chunk.chunk_type(),
            chunk.flags(),
            known_contract,
            policy,
            allow_reserved_normalize,
        );
        if chunk.flags().is_critical() && !descriptor.capability.critical_understood() {
            require_understood_critical(chunk, preflight)?;
        }

        let id =
            take_next_chunk_id(&mut next_id).ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
        let payload_start = usize::try_from(chunk.payload_offset())
            .map_err(|_| DocumentError::Read(ReadError::SizeOverflow))?;
        let payload =
            SourceRange::checked(payload_start, chunk.payload().len(), reader.logical_len())
                .ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
        chunks.push(ChunkNode {
            id,
            chunk_type: descriptor.chunk_type,
            flags: descriptor.flags,
            payload: PayloadStorage::SourceRange(payload),
            capability: descriptor.capability,
        });
        if primary_index == Some(chunk.index()) {
            primary_hints = if allow_reserved_normalize {
                open_primary_hint_state(
                    chunk.chunk_type(),
                    known_contract,
                    preserve_current_opaque_hints,
                    wire_primary_hints,
                )
            } else {
                PrimaryHintState::PreservedOpaque(wire_primary_hints)
            };
        }
        dirty |= normalized;
    }

    let primary = primary_index.and_then(|index| chunks.get(index).map(|node| node.id));
    Ok((
        ChunkSet {
            chunks,
            primary,
            primary_hints,
            promoted_flat: None,
        },
        next_id,
        dirty,
    ))
}

fn extension_policy(options: &OpenOptions<'_>, chunk_type: ChunkType) -> Option<RawChunkPolicy> {
    options
        .source_policies()
        .iter()
        .rev()
        .find(|entry| entry.chunk_type == chunk_type)
        .map(|entry| entry.policy)
}

fn reserve_chunk_nodes(
    chunks: &mut Vec<ChunkNode<'_>>,
    additional: usize,
) -> Result<(), DocumentError> {
    chunks
        .try_reserve_exact(additional)
        .map_err(|_| DocumentError::AllocationFailed)
}

fn take_next_chunk_id(next_id: &mut u32) -> Option<ChunkId> {
    let following = next_id.checked_add(1)?;
    let id = ChunkId::new(*next_id);
    *next_id = following;
    Some(id)
}

fn inspect_flat_image<'document>(
    image: FlatImageView<'_>,
    logical_len: usize,
) -> Result<FlatRecord<'document>, DocumentError> {
    let main_len = image.main().len();
    let main = SourceRange::checked(FLAT_HEADER_LEN, main_len, logical_len)
        .ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
    let extra_start = FLAT_HEADER_LEN
        .checked_add(main_len)
        .ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
    let (extra, end) = match image.extra() {
        Some(bytes) => {
            let range = SourceRange::checked(extra_start, bytes.len(), logical_len)
                .ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
            let end = extra_start
                .checked_add(bytes.len())
                .ok_or(DocumentError::Read(ReadError::SizeOverflow))?;
            (Some(range), end)
        }
        None => (None, extra_start),
    };
    if end != logical_len {
        return Err(DocumentError::Read(ReadError::SizeOverflow));
    }

    Ok(FlatRecord::from_planes(
        ImageMeta {
            width: image.width(),
            height: image.height(),
            stride: image.stride(),
            format: image.format(),
        },
        PlaneStorage::SourceRange(main),
        extra.map(PlaneStorage::SourceRange),
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/document/tests.rs"]
mod tests;
