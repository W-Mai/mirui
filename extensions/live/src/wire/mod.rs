//! Pure `#![no_std]`, zero-allocation wire protocol and transport abstractions.

pub mod cobs;
pub mod codec;
pub mod link;
pub mod types;

pub use cobs::{
    CobsStreamDecoder, crc16, crc32, decode_cobs_crc16, decode_packet_crc16, encode_cobs_crc16,
    encode_packet_crc16, max_cobs_len,
};
pub use codec::{
    decode_device_msg, decode_host_msg, encode_device_msg, encode_host_msg, encode_layout_snapshot,
};
pub use link::{ByteStream, CobsLink, LinkError, LiveLink, PacketLink, PacketStream};
pub use types::{
    Caps, DEFAULT_MAX_CHUNK, DEFAULT_MAX_ENCODED_FRAME, DEFAULT_MAX_FRAME,
    DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, DeviceMsg, HostMsg, LayoutNodeSlice,
    MAX_LAYOUT_NODES_PER_FRAME, MAX_XRAY_BOXES, PROTOCOL_VERSION, PointerEventKind, StatusCode,
    WireVal, XRAY_BOX_BYTES, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED, XRAY_FLAG_SHOW_PADDING,
    XrayBox, XrayBoxSlice, XrayBoxes, XrayFrame, XrayRect, XrayState, msg_id,
};
