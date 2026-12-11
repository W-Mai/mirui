//! Transport-agnostic link abstractions for UART, USB-CDC, TCP, SPI, BLE, and UDP.

use super::cobs::{CobsStreamDecoder, decode_packet_crc16, encode_cobs_crc16, encode_packet_crc16};

/// Non-blocking byte-stream transport (UART, USB-Serial-JTAG, TCP, Bluetooth SPP, SPI stream).
///
/// Wrap any `ByteStream` in [`CobsLink`] to obtain a CRC16-verified [`LiveLink`].
pub trait ByteStream {
    type Error;

    /// Read available bytes without blocking. Return `Ok(0)` when no bytes are ready.
    fn read_nonblocking(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error>;

    /// Write bytes without blocking indefinitely. Return the number of bytes written.
    fn write_nonblocking(&mut self, data: &[u8]) -> Result<usize, Self::Error>;

    /// Flush pending outgoing bytes if applicable.
    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Non-blocking packet-oriented transport (BLE GATT, UDP, WebSocket binary frames, ESP-NOW).
///
/// Wrap any `PacketStream` in [`PacketLink`] to add CRC16 verification without COBS overhead.
pub trait PacketStream {
    type Error;

    /// Receive one complete raw packet if available. Return `Ok(None)` when idle.
    fn recv_packet(&mut self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error>;

    /// Transmit one complete raw packet.
    fn send_packet(&mut self, packet: &[u8]) -> Result<(), Self::Error>;

    /// Maximum raw packet payload (including 2-byte CRC16) supported by this medium.
    fn mtu(&self) -> usize;
}

/// Error returned by a [`LiveLink`] implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError<E> {
    /// Underlying transport error.
    Transport(E),
    /// Frame exceeded the link's maximum transmission unit.
    FrameTooLarge,
}

/// Unified frame-level transport consumed by both `LiveHost` (device) and `HostClient` (host).
pub trait LiveLink {
    type Error;

    /// Poll for one complete, integrity-checked protocol frame into `buf`.
    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>>;

    /// Send one complete protocol frame.
    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>>;

    /// Maximum unencoded frame body size supported by this link.
    fn max_frame_bytes(&self) -> usize;

    /// Optional leading sync delimiter emitted before critical handshakes/transfers
    /// on noisy byte streams. Packet links can leave this as a no-op.
    fn send_sync_pulse(&mut self) -> Result<(), LinkError<Self::Error>> {
        Ok(())
    }
}

/// Adapts any [`ByteStream`] (UART, USB-CDC, TCP, SPP, SPI) into a [`LiveLink`]
/// using canonical COBS framing + CRC16 checksums with zero heap allocations.
pub struct CobsLink<S, const MAX_ENCODED: usize = 308> {
    stream: S,
    decoder: CobsStreamDecoder<MAX_ENCODED>,
    rx_scratch: [u8; 64],
    rx_pos: usize,
    rx_len: usize,
    tx_buf: [u8; MAX_ENCODED],
}

impl<S, const MAX_ENCODED: usize> CobsLink<S, MAX_ENCODED> {
    pub const fn new(stream: S) -> Self {
        Self {
            stream,
            decoder: CobsStreamDecoder::new(),
            rx_scratch: [0u8; 64],
            rx_pos: 0,
            rx_len: 0,
            tx_buf: [0u8; MAX_ENCODED],
        }
    }

    pub fn inner(&self) -> &S {
        &self.stream
    }

    pub fn inner_mut(&mut self) -> &mut S {
        &mut self.stream
    }

    pub fn into_inner(self) -> S {
        self.stream
    }

    pub fn reset_rx(&mut self) {
        self.decoder.reset();
        self.rx_pos = 0;
        self.rx_len = 0;
    }
}

impl<S: ByteStream, const MAX_ENCODED: usize> LiveLink for CobsLink<S, MAX_ENCODED> {
    type Error = S::Error;

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>> {
        loop {
            if self.rx_pos >= self.rx_len {
                self.rx_pos = 0;
                self.rx_len = self
                    .stream
                    .read_nonblocking(&mut self.rx_scratch)
                    .map_err(LinkError::Transport)?;
                if self.rx_len == 0 {
                    return Ok(None);
                }
            }

            while self.rx_pos < self.rx_len {
                let b = self.rx_scratch[self.rx_pos];
                self.rx_pos += 1;
                if let Some(frame) = self.decoder.push_byte(b, buf) {
                    let len = frame.len();
                    return Ok(Some(&buf[..len]));
                }
            }
        }
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>> {
        let encoded_len =
            encode_cobs_crc16(frame, &mut self.tx_buf).ok_or(LinkError::FrameTooLarge)?;
        let mut off = 0;
        while off < encoded_len {
            let written = self
                .stream
                .write_nonblocking(&self.tx_buf[off..encoded_len])
                .map_err(LinkError::Transport)?;
            if written == 0 {
                break;
            }
            off += written;
        }
        self.stream.flush().map_err(LinkError::Transport)
    }

    fn max_frame_bytes(&self) -> usize {
        // Reserve overhead for COBS framing + 2B CRC16 + delimiter.
        MAX_ENCODED.saturating_sub(MAX_ENCODED / 254 + 5)
    }

    fn send_sync_pulse(&mut self) -> Result<(), LinkError<Self::Error>> {
        let _ = self
            .stream
            .write_nonblocking(&[0x00])
            .map_err(LinkError::Transport)?;
        self.stream.flush().map_err(LinkError::Transport)
    }
}

/// Adapts any [`PacketStream`] (BLE GATT, UDP, WebSocket, ESP-NOW) into a [`LiveLink`]
/// with CRC16 integrity protection and zero COBS stuffing overhead.
pub struct PacketLink<P, const MAX_PACKET: usize = 512> {
    packet: P,
    rx_buf: [u8; MAX_PACKET],
    tx_buf: [u8; MAX_PACKET],
}

impl<P, const MAX_PACKET: usize> PacketLink<P, MAX_PACKET> {
    pub const fn new(packet: P) -> Self {
        Self {
            packet,
            rx_buf: [0u8; MAX_PACKET],
            tx_buf: [0u8; MAX_PACKET],
        }
    }

    pub fn inner(&self) -> &P {
        &self.packet
    }

    pub fn inner_mut(&mut self) -> &mut P {
        &mut self.packet
    }
}

impl<P: PacketStream, const MAX_PACKET: usize> LiveLink for PacketLink<P, MAX_PACKET> {
    type Error = P::Error;

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>> {
        let Some(n) = self
            .packet
            .recv_packet(&mut self.rx_buf)
            .map_err(LinkError::Transport)?
        else {
            return Ok(None);
        };
        let Some(body) = decode_packet_crc16(&self.rx_buf[..n]) else {
            return Ok(None);
        };
        if body.len() > buf.len() {
            return Err(LinkError::FrameTooLarge);
        }
        buf[..body.len()].copy_from_slice(body);
        Ok(Some(&buf[..body.len()]))
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>> {
        let max_pkt = self.packet.mtu().min(MAX_PACKET);
        let n = encode_packet_crc16(frame, &mut self.tx_buf[..max_pkt])
            .ok_or(LinkError::FrameTooLarge)?;
        self.packet
            .send_packet(&self.tx_buf[..n])
            .map_err(LinkError::Transport)
    }

    fn max_frame_bytes(&self) -> usize {
        self.packet.mtu().min(MAX_PACKET).saturating_sub(2)
    }
}
