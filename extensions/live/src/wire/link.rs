//! Transport-agnostic link abstractions for UART, USB-CDC, TCP, SPI, BLE, and UDP.

use super::cobs::{CobsStreamDecoder, decode_packet_crc16, encode_cobs_crc16, encode_packet_crc16};

/// Non-blocking byte-stream transport (UART, USB-CDC, TCP, Bluetooth SPP, SPI stream).
pub trait ByteStream {
    type Error;

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error>;
    fn write_nonblocking(&mut self, data: &[u8]) -> Result<usize, Self::Error>;
    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Non-blocking packet-oriented transport (BLE GATT, UDP, WebSocket binary frames, ESP-NOW).
pub trait PacketStream {
    type Error;

    fn recv_packet(&mut self, buf: &mut [u8]) -> Result<Option<usize>, Self::Error>;
    fn send_packet(&mut self, packet: &[u8]) -> Result<(), Self::Error>;
    fn mtu(&self) -> usize;
}

/// Error returned by a [`LiveLink`] implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError<E> {
    Transport(E),
    FrameTooLarge,
}

/// Dyn-compatible frame-level transport shared by device and host runtimes.
pub trait LiveLink {
    type Error;

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>>;
    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>>;
    fn max_frame_bytes(&self) -> usize;

    fn send_sync_pulse(&mut self) -> Result<(), LinkError<Self::Error>> {
        Ok(())
    }
}

/// Blanket impl so `Box<dyn LiveLink<Error = E>>` works seamlessly as a [`LiveLink`].
#[cfg(feature = "alloc")]
impl<L: LiveLink + ?Sized> LiveLink for alloc::boxed::Box<L> {
    type Error = L::Error;

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>> {
        (**self).poll_frame(buf)
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>> {
        (**self).send_frame(frame)
    }

    fn max_frame_bytes(&self) -> usize {
        (**self).max_frame_bytes()
    }

    fn send_sync_pulse(&mut self) -> Result<(), LinkError<Self::Error>> {
        (**self).send_sync_pulse()
    }
}

/// Adapts any [`ByteStream`] into a CRC16-verified [`LiveLink`] via canonical COBS framing.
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

/// Adapts any [`PacketStream`] into a CRC16-verified [`LiveLink`] without COBS overhead.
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
