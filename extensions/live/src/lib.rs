//! Transport-agnostic live hot-reload and bidirectional mirroring extension for `mirui` & `mirvm`.
//!
//! # Feature layers
//! - **Default (`device`)**: `#![no_std]` + `alloc` runtime [`device::LiveHost`] for ESP32, NuttX,
//!   LinuxFb, SDL, wgpu, or any `mirui::app::App`.
//! - **`--no-default-features`**: Pure `core` zero-allocation wire protocol ([`wire`]) — canonical
//!   COBS framing, CRC16/CRC32, [`wire::ByteStream`] / [`wire::PacketStream`] / [`wire::LiveLink`]
//!   transport traits, and typed [`wire::HostMsg`] / [`wire::DeviceMsg`] codecs.
//! - **`host`**: `std` [`host::HostClient`] with capability negotiation, sliding-window module
//!   streaming, and built-in [`host::SerialLink`] & [`host::TcpLink`] transports.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;
#[cfg(feature = "std")]
extern crate std;

pub mod wire;

#[cfg(feature = "alloc")]
pub mod manifest;

#[cfg(feature = "device")]
pub mod device;

#[cfg(feature = "host")]
pub mod host;
