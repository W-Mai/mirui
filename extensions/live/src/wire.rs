//! Pure `#![no_std]`, zero-allocation wire protocol and transport abstractions.

pub mod appearance;
pub mod capabilities;
pub mod cobs;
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
    CobsStreamDecoder, crc16, crc32, decode_cobs_crc16, decode_packet_crc16, encode_cobs_crc16,
    encode_packet_crc16, max_cobs_len,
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
    ModuleAbort, ModuleBegin, ModuleChunk, ModuleCommit, ModuleStatus, PinModule, SelectPreview,
    TransferId,
};
pub use session::{
    Ack, DeviceDisplay, DeviceShell, DisplayChanged, Hello, Log, Ping, Pong, RenderStatus,
    SetPlayback, SetPowerLevel, ShellFittings, ShellKind, Telemetry, Welcome, WireColorFormat,
};
pub use types::{
    Caps, DEFAULT_MAX_CHUNK, DEFAULT_MAX_ENCODED_FRAME, DEFAULT_MAX_FRAME, PROTOCOL_VERSION,
    PointerEventKind, StatusCode, WireVal,
};
