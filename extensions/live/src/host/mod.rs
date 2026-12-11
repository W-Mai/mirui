//! Host-side (`std`) live-preview client and built-in Serial / TCP transports.

pub mod client;
pub mod transport;

pub use client::{
    DeviceInfo, DeviceLayoutSnapshot, HostClient, HostError, HostEvent, OwnedWireVal,
};
pub use transport::{
    DynamicLink, SerialByteStream, SerialConfig, SerialLink, TcpByteStream, TcpLink,
    TransportEndpoint, find_serial_ports,
};
