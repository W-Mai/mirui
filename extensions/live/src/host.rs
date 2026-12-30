//! Host-side (`std`) live-preview client and extensible transport registry.

mod capabilities;
pub mod client;
pub mod events;
pub mod serial;
pub mod tcp;
pub mod transport;
mod uploader;

pub use client::{HostClient, HostError};
pub use events::{
    DeviceInfo, DeviceLayoutSnapshot, HostEvent, OwnedWireVal, UploadKind, UploadStats,
};
pub use serial::{SerialByteStream, SerialConfig, SerialLink, SerialScheme, find_serial_ports};
pub use tcp::{TcpByteStream, TcpLink, TcpScheme};
pub use transport::{BoxedLink, TransportRegistry, TransportScheme};
