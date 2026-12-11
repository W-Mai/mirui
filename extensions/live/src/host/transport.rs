//! Built-in host transports (`Serial`, `TCP`) and dynamic URI endpoint dispatcher.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::wire::{ByteStream, CobsLink, DEFAULT_MAX_ENCODED_FRAME, LinkError, LiveLink};

/// Serial port configuration for [`SerialByteStream`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialConfig {
    pub baud: u32,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self { baud: 115_200 }
    }
}

/// Non-blocking POSIX serial port byte stream (USB-CDC / UART / Bluetooth SPP).
#[cfg(unix)]
pub struct SerialByteStream {
    fd: std::os::fd::RawFd,
    path: PathBuf,
}

#[cfg(unix)]
impl SerialByteStream {
    pub fn open(path: impl AsRef<Path>, cfg: SerialConfig) -> io::Result<Self> {
        use std::ffi::CString;

        let path_ref = path.as_ref();
        let cpath = CString::new(path_ref.to_string_lossy().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid serial path"))?;

        let fd = unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }

        unsafe {
            let mut tio: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut tio) != 0 {
                let err = io::Error::last_os_error();
                libc::close(fd);
                return Err(err);
            }
            libc::cfmakeraw(&mut tio);
            let speed = baud_to_speed(cfg.baud);
            libc::cfsetspeed(&mut tio, speed);
            tio.c_cflag |= libc::CLOCAL | libc::CREAD;
            tio.c_cc[libc::VMIN] = 0;
            tio.c_cc[libc::VTIME] = 0;
            if libc::tcsetattr(fd, libc::TCSANOW, &tio) != 0 {
                let err = io::Error::last_os_error();
                libc::close(fd);
                return Err(err);
            }
            libc::tcflush(fd, libc::TCIOFLUSH);
        }

        Ok(Self {
            fd,
            path: path_ref.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(unix)]
fn baud_to_speed(baud: u32) -> libc::speed_t {
    match baud {
        9_600 => libc::B9600,
        19_200 => libc::B19200,
        38_400 => libc::B38400,
        57_600 => libc::B57600,
        115_200 => libc::B115200,
        230_400 => libc::B230400,
        #[cfg(target_os = "linux")]
        460_800 => libc::B460800,
        #[cfg(target_os = "linux")]
        921_600 => libc::B921600,
        _ => libc::B115200,
    }
}

#[cfg(unix)]
impl ByteStream for SerialByteStream {
    type Error = io::Error;

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::WouldBlock {
                return Ok(0);
            }
            return Err(err);
        }
        Ok(n as usize)
    }

    fn write_nonblocking(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut retries = 0u32;
        loop {
            let n = unsafe { libc::write(self.fd, data.as_ptr().cast(), data.len()) };
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    retries += 1;
                    if retries > 200 {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "serial write timeout",
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                return Err(err);
            }
            return Ok(n as usize);
        }
    }
}

#[cfg(unix)]
impl Drop for SerialByteStream {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}

/// Non-Unix placeholder so `--all-features` compiles cleanly on Windows.
#[cfg(not(unix))]
pub struct SerialByteStream {
    path: PathBuf,
}

#[cfg(not(unix))]
impl SerialByteStream {
    pub fn open(path: impl AsRef<Path>, _cfg: SerialConfig) -> io::Result<Self> {
        let _ = path.as_ref();
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "built-in POSIX SerialByteStream is only supported on Unix targets; use TcpLink or implement ByteStream",
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(not(unix))]
impl ByteStream for SerialByteStream {
    type Error = io::Error;

    fn read_nonblocking(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "serial unsupported on this platform",
        ))
    }

    fn write_nonblocking(&mut self, _data: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "serial unsupported on this platform",
        ))
    }
}

/// Auto-discover connected USB-CDC / UART serial ports on macOS and Linux.
///
/// Honors `MIRUI_LIVE_PORT` and `ESP_PORT` environment variables first.
pub fn find_serial_ports() -> Vec<PathBuf> {
    for var in ["MIRUI_LIVE_PORT", "ESP_PORT"] {
        if let Ok(explicit) = std::env::var(var) {
            let p = PathBuf::from(explicit);
            if p.exists() {
                return vec![p];
            }
        }
    }
    let Ok(entries) = std::fs::read_dir("/dev") else {
        return Vec::new();
    };
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("cu.usbmodem")
                || name.starts_with("cu.usbserial")
                || name.starts_with("ttyACM")
                || name.starts_with("ttyUSB")
        })
        .collect();
    candidates.sort();
    candidates
}

/// Non-blocking TCP byte stream with `TCP_NODELAY` enabled for low-latency ACKs.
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

/// COBS-framed serial [`LiveLink`].
pub type SerialLink = CobsLink<SerialByteStream, DEFAULT_MAX_ENCODED_FRAME>;

/// COBS-framed TCP [`LiveLink`] with 2 KB frame capacity.
pub type TcpLink = CobsLink<TcpByteStream, 2048>;

/// Parsed CLI/config transport endpoint URI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransportEndpoint {
    /// Auto-scan serial ports (`cu.usbmodem*`, `cu.usbserial*`, `ttyACM*`, `ttyUSB*`).
    AutoSerial(SerialConfig),
    /// Explicit serial device path (`serial:///dev/cu.usbmodem101?baud=921600`).
    Serial { path: PathBuf, cfg: SerialConfig },
    /// TCP socket (`tcp://192.168.1.50:4175`).
    Tcp { addr: String },
}

impl TransportEndpoint {
    /// Parse a transport URI such as `serial:///dev/ttyUSB0?baud=921600`, `tcp://127.0.0.1:4175`,
    /// or a bare path `/dev/cu.usbmodem101`.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let s = raw.trim();
        if s.is_empty() || s == "auto" || s == "serial://auto" {
            return Ok(Self::AutoSerial(SerialConfig::default()));
        }
        if let Some(rest) = s.strip_prefix("tcp://") {
            if rest.is_empty() {
                return Err(String::from("tcp:// requires host:port"));
            }
            return Ok(Self::Tcp {
                addr: rest.to_string(),
            });
        }
        if let Some(rest) = s.strip_prefix("serial://") {
            let (path_str, query) = match rest.split_once('?') {
                Some((p, q)) => (p, Some(q)),
                None => (rest, None),
            };
            let mut cfg = SerialConfig::default();
            if let Some(q) = query {
                for pair in q.split('&') {
                    if let Some(b) = pair.strip_prefix("baud=") {
                        cfg.baud = b
                            .parse::<u32>()
                            .map_err(|_| format!("invalid baud rate: {b}"))?;
                    }
                }
            }
            if path_str.is_empty() || path_str == "auto" {
                return Ok(Self::AutoSerial(cfg));
            }
            return Ok(Self::Serial {
                path: PathBuf::from(path_str),
                cfg,
            });
        }
        Ok(Self::Serial {
            path: PathBuf::from(s),
            cfg: SerialConfig::default(),
        })
    }

    /// Open a connected [`DynamicLink`] and return `(link, display_label)`.
    pub fn open(&self) -> io::Result<(DynamicLink, String)> {
        match self {
            Self::AutoSerial(cfg) => {
                let path = find_serial_ports().into_iter().next().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "no serial device found")
                })?;
                let label = path.display().to_string();
                let stream = SerialByteStream::open(&path, *cfg)?;
                Ok((DynamicLink::Serial(Box::new(CobsLink::new(stream))), label))
            }
            Self::Serial { path, cfg } => {
                let label = path.display().to_string();
                let stream = SerialByteStream::open(path, *cfg)?;
                Ok((DynamicLink::Serial(Box::new(CobsLink::new(stream))), label))
            }
            Self::Tcp { addr } => {
                let stream = TcpByteStream::connect(addr, Duration::from_millis(1500))?;
                let label = format!("tcp://{addr}");
                Ok((DynamicLink::Tcp(Box::new(CobsLink::new(stream))), label))
            }
        }
    }
}

/// Runtime-dispatched host [`LiveLink`] supporting Serial and TCP out of the box.
pub enum DynamicLink {
    Serial(Box<SerialLink>),
    Tcp(Box<TcpLink>),
}

impl LiveLink for DynamicLink {
    type Error = io::Error;

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>> {
        match self {
            Self::Serial(l) => l.poll_frame(buf),
            Self::Tcp(l) => l.poll_frame(buf),
        }
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>> {
        match self {
            Self::Serial(l) => l.send_frame(frame),
            Self::Tcp(l) => l.send_frame(frame),
        }
    }

    fn max_frame_bytes(&self) -> usize {
        match self {
            Self::Serial(l) => l.max_frame_bytes(),
            Self::Tcp(l) => l.max_frame_bytes(),
        }
    }

    fn send_sync_pulse(&mut self) -> Result<(), LinkError<Self::Error>> {
        match self {
            Self::Serial(l) => l.send_sync_pulse(),
            Self::Tcp(l) => l.send_sync_pulse(),
        }
    }
}
