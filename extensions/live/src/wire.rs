//! Pure `#![no_std]`, zero-allocation wire protocol and transport abstractions.

pub mod appearance;
pub mod capabilities;
pub mod cobs;
pub mod delta;
pub mod diag;
pub mod geometry;
pub mod io;
pub mod link;
pub mod mirror;
pub mod module;
pub mod session;
pub mod types;

pub use appearance::{ResetColorTokens, SetColorToken, SetLocale, SetTheme};
pub use capabilities::{
    API_FLAG_HAS_DESC, ApiDescPage, CapsManifest, MANIFEST_VERSION, MAX_API_DESC_BYTES,
    MAX_MANIFEST_BYTES, QueryApiDesc, QueryCaps,
};
pub use cobs::{
    CobsStreamDecoder, crc16, crc32, crc32c, decode_cobs_crc16, decode_packet_crc16,
    encode_cobs_crc16, encode_packet_crc16, max_cobs_len,
};
pub use delta::{
    ACTIVE_CHUNK_DIGEST_BYTES, ActiveChunkDigest, DELTA_MAX_RATIO_PCT, DELTA_MIN_TARGET_BYTES,
    DELTA_OP_COPY_BASE, DELTA_OP_LITERAL_LONG, DELTA_OP_ZERO_FILL, DeltaDecoder, DeltaError,
    DeltaFeedError, MAX_ACTIVE_CHUNKS_PER_PAGE, mirx_chunk_count, mirx_chunk_digest_at,
};
#[cfg(feature = "alloc")]
pub use delta::{
    encode_delta, encode_delta_from_chunk_digests, encode_delta_from_chunk_digests_if_smaller,
    encode_delta_if_smaller, parse_mirx_chunk_digests,
};
pub use diag::{
    AOT_MODEL_SLOT_BASE, ClearCrash, CrashPage, FrameEncoding, FramebufferPage,
    MAX_NODE_NAME_BYTES, MAX_NODE_TEXT_BYTES, MAX_PERF_CACHES, ModelSchemaPage, NODE_FLAG_CLIP,
    NODE_FLAG_DISABLED, NODE_FLAG_FOCUSED, NODE_FLAG_FOLLOW_CONTOUR, NODE_FLAG_HOVERED,
    NODE_FLAG_IGNORE_SAFE_AREA, NODE_FLAG_PRESSED, NodeDetail, PerfCacheEntry, PerfSnapshot,
    QueryCrash, QueryFramebuffer, QueryLogHistory, QueryModelSchema, QueryNode, QueryPerf,
    QueryTracePage, TracePage, TraceStart, TraceStop, decode_rle_pixels, stream_rle_pixels,
    wire_format_bpp,
};
pub use geometry::{
    DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, LayoutNodeSlice, MAX_LAYOUT_NODES_PER_FRAME,
    MAX_XRAY_BOXES, XRAY_BOX_BYTES, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED, XRAY_FLAG_SHOW_PADDING,
    XrayBox, XrayBoxSlice, XrayBoxes, XrayFrame, XrayRect, XrayState,
};
pub use io::{
    FrameHeader, WireMessage, WireReader, WireWriter, decode_header, decode_message, encode_message,
};
pub use link::{ByteStream, CobsLink, LinkError, LiveLink, PacketLink, PacketStream};
pub use mirror::{
    DevicePointer, LayoutSnapshot, ModelDelta, Pointer, QueryLayout, QueryModels, SetModelField,
    SetXray, encode_layout_snapshot,
};
pub use module::{
    ActiveChunkDigestSlice, ActiveChunksPage, ModuleAbort, ModuleBegin, ModuleChunk, ModuleCommit,
    ModuleDeltaBegin, ModuleStatus, PinModule, QueryActiveChunks, SelectPreview, TransferId,
    encode_active_chunks_page,
};
pub use session::{
    Ack, DeviceDisplay, DeviceShell, DisplayChanged, Hello, Log, Ping, Pong, RenderStatus,
    SetPlayback, SetPowerLevel, ShellFittings, ShellKind, Telemetry, Welcome, WireColorFormat,
};
pub use types::{
    Caps, DEFAULT_MAX_CHUNK, DEFAULT_MAX_ENCODED_FRAME, DEFAULT_MAX_FRAME, FirmwareMeta,
    PROTOCOL_VERSION, PointerEventKind, RuntimeMode, StatusCode, WireVal,
};
