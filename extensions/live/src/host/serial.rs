//! POSIX raw serial (`USB-CDC`, `UART`, `Bluetooth SPP`) transport and `serial://` scheme.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use std::io;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::time::Duration;

use super::transport::{BoxedLink, TransportScheme};
use crate::wire::{ByteStream, CobsLink, DEFAULT_MAX_ENCODED_FRAME};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SerialConfig {
    pub baud: u32,
}

impl Default for SerialConfig {
    fn default() -> Self {
        Self { baud: 115_200 }
    }
}

/// COBS-framed serial [`crate::wire::LiveLink`].
pub type SerialLink = CobsLink<SerialByteStream, DEFAULT_MAX_ENCODED_FRAME>;

/// Non-blocking POSIX serial byte stream (USB-CDC / UART / Bluetooth SPP).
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
            let mut tio: libc::termios = core::mem::zeroed();
            if libc::tcgetattr(fd, &mut tio) != 0 {
                let err = io::Error::last_os_error();
                libc::close(fd);
                return Err(err);
            }
            libc::cfmakeraw(&mut tio);
            libc::cfsetspeed(&mut tio, baud_to_speed(cfg.baud));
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
    const TABLE: &[(u32, libc::speed_t)] = &[
        (9_600, libc::B9600),
        (19_200, libc::B19200),
        (38_400, libc::B38400),
        (57_600, libc::B57600),
        (115_200, libc::B115200),
        (230_400, libc::B230400),
        #[cfg(target_os = "linux")]
        (460_800, libc::B460800),
        #[cfg(target_os = "linux")]
        (921_600, libc::B921600),
    ];
    TABLE
        .iter()
        .find_map(|&(b, s)| (b == baud).then_some(s))
        .unwrap_or(libc::B115200)
}

#[cfg(unix)]
impl ByteStream for SerialByteStream {
    type Error = io::Error;

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            let err = io::Error::last_os_error();
            return if err.kind() == io::ErrorKind::WouldBlock {
                Ok(0)
            } else {
                Err(err)
            };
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

#[cfg(not(unix))]
pub struct SerialByteStream {
    path: PathBuf,
}

#[cfg(not(unix))]
impl SerialByteStream {
    pub fn open(_path: impl AsRef<Path>, _cfg: SerialConfig) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "built-in POSIX SerialByteStream requires a Unix target",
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
            "serial unsupported",
        ))
    }

    fn write_nonblocking(&mut self, _data: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "serial unsupported",
        ))
    }
}

/// Auto-discover USB-CDC / UART serial ports on macOS and Linux.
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
    const PREFIXES: &[&str] = &["cu.usbmodem", "cu.usbserial", "ttyACM", "ttyUSB"];
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            PREFIXES.iter().any(|pfx| name.starts_with(pfx))
        })
        .collect();
    candidates.sort();
    candidates
}

/// Built-in `serial://` scheme handler (`serial://auto`, `serial:///dev/ttyUSB0?baud=921600`).
pub struct SerialScheme;

impl TransportScheme for SerialScheme {
    fn scheme(&self) -> &str {
        "serial"
    }

    fn open(&self, rest: &str) -> io::Result<(BoxedLink, String)> {
        let (path_str, query) = rest.split_once('?').unwrap_or((rest, ""));
        let mut cfg = SerialConfig::default();
        for pair in query.split('&') {
            if let Some(b) = pair.strip_prefix("baud=") {
                cfg.baud = b.parse::<u32>().map_err(|_| {
                    io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("invalid baud rate: {b}"),
                    )
                })?;
            }
        }
        let path = if path_str.is_empty() || path_str == "auto" {
            find_serial_ports()
                .into_iter()
                .next()
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no serial device found"))?
        } else {
            PathBuf::from(path_str)
        };
        let label = path.display().to_string();
        let stream = SerialByteStream::open(&path, cfg)?;
        Ok((Box::new(SerialLink::new(stream)), label))
    }
}
