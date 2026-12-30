//! Host-side (`std`) live-preview client and extensible transport registry.

mod capabilities;
pub mod client;
pub mod diag;
pub mod events;
pub mod serial;
pub mod tcp;
pub mod transport;
mod uploader;

pub use client::{HostClient, HostError};
pub use diag::{
    CapturedFramebuffer, LogHistoryEntry, ModelSchemaEntry, ModelSchemaField, OwnedNodeDetail,
    OwnedPerfCacheEntry, OwnedPerfSnapshot, unpack_wire_pixels_to_rgba,
};
pub use events::{
    DeviceInfo, DeviceLayoutSnapshot, HostEvent, OwnedWireVal, UploadKind, UploadStats,
};
pub use serial::{SerialByteStream, SerialConfig, SerialLink, SerialScheme, find_serial_ports};
pub use tcp::{TcpByteStream, TcpLink, TcpScheme};
pub use transport::{BoxedLink, TransportRegistry, TransportScheme};
