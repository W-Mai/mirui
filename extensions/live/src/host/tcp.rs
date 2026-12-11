//! Non-blocking TCP byte stream (`TCP_NODELAY`) and `tcp://` transport scheme.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::transport::{BoxedLink, TransportScheme};
use crate::wire::{ByteStream, CobsLink};

/// COBS-framed TCP [`crate::wire::LiveLink`] with 2 KB frame capacity.
pub type TcpLink = CobsLink<TcpByteStream, 2048>;

/// Non-blocking TCP stream with `TCP_NODELAY` enabled for low-latency ACKs.
pub struct TcpByteStream {
    stream: TcpStream,
    peer: String,
}

impl TcpByteStream {
    pub fn connect(addr: &str, timeout: Duration) -> io::Result<Self> {
        let sock_addr: SocketAddr = addr
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid TCP address"))?;
        let stream = TcpStream::connect_timeout(&sock_addr, timeout)?;
        stream.set_nodelay(true)?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            peer: addr.to_string(),
        })
    }

    pub fn from_stream(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_nonblocking(true)?;
        let peer = stream
            .peer_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| String::from("tcp"));
        Ok(Self { stream, peer })
    }

    pub fn peer(&self) -> &str {
        &self.peer
    }
}

impl ByteStream for TcpByteStream {
    type Error = io::Error;

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.stream.read(buf) {
            Ok(0) => Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "TCP peer closed connection",
            )),
            Ok(n) => Ok(n),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(err) => Err(err),
        }
    }

    fn write_nonblocking(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut retries = 0u32;
        loop {
            match self.stream.write(data) {
                Ok(n) => return Ok(n),
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    retries += 1;
                    if retries > 200 {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "TCP write timeout"));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(err) => return Err(err),
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// Built-in `tcp://host:port` transport scheme.
pub struct TcpScheme;

impl TransportScheme for TcpScheme {
    fn scheme(&self) -> &str {
        "tcp"
    }

    fn open(&self, rest: &str) -> io::Result<(BoxedLink, String)> {
        if rest.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "tcp:// requires host:port",
            ));
        }
        let stream = TcpByteStream::connect(rest, Duration::from_millis(1500))?;
        Ok((
            Box::new(CobsLink::<_, 2048>::new(stream)),
            format!("tcp://{rest}"),
        ))
    }
}
