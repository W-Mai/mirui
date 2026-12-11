//! Extensible URI-based transport registry (`serial://`, `tcp://`, plus user-defined schemes
//! such as `ble://`, `spi://`, or `unix://`) backed by `Box<dyn LiveLink>`.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use std::io;

use super::serial::SerialScheme;
use super::tcp::TcpScheme;
use crate::wire::LiveLink;

/// Type-erased host [`LiveLink`] allowing arbitrary transport schemes without a hardcoded enum.
pub type BoxedLink = Box<dyn LiveLink<Error = io::Error> + Send>;

/// Pluggable URI scheme factory registered in [`TransportRegistry`].
pub trait TransportScheme: Send + Sync {
    /// Scheme prefix without `://` (e.g. `"serial"`, `"tcp"`, `"ble"`, `"spi"`).
    fn scheme(&self) -> &str;

    /// Open a link given the portion of the URI after `<scheme>://` and return `(link, label)`.
    fn open(&self, rest: &str) -> io::Result<(BoxedLink, String)>;
}

/// Extensible transport opener mapping URI strings to [`BoxedLink`] instances.
pub struct TransportRegistry {
    schemes: Vec<Box<dyn TransportScheme>>,
    default_scheme: String,
}

impl Default for TransportRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl TransportRegistry {
    pub fn empty() -> Self {
        Self {
            schemes: Vec::new(),
            default_scheme: String::from("serial"),
        }
    }

    /// Registry pre-populated with built-in `serial://` and `tcp://` schemes.
    pub fn with_defaults() -> Self {
        let mut reg = Self::empty();
        reg.register(SerialScheme);
        reg.register(TcpScheme);
        reg
    }

    /// Register a custom transport scheme (replaces any existing scheme with the same name).
    pub fn register(&mut self, scheme: impl TransportScheme + 'static) -> &mut Self {
        let name = scheme.scheme();
        if let Some(slot) = self.schemes.iter_mut().find(|s| s.scheme() == name) {
            *slot = Box::new(scheme);
        } else {
            self.schemes.push(Box::new(scheme));
        }
        self
    }

    /// Open a transport from a URI such as `"auto"`, `"serial:///dev/ttyUSB0?baud=921600"`,
    /// `"tcp://192.168.1.50:4175"`, or any custom registered `"<scheme>://..."`.
    pub fn open(&self, uri: &str) -> io::Result<(BoxedLink, String)> {
        let trimmed = uri.trim();
        let (scheme, rest) = if trimmed.is_empty() || trimmed == "auto" {
            (self.default_scheme.as_str(), "auto")
        } else if let Some((s, r)) = trimmed.split_once("://") {
            (s, r)
        } else {
            (self.default_scheme.as_str(), trimmed)
        };

        let handler = self
            .schemes
            .iter()
            .find(|s| s.scheme() == scheme)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unknown transport scheme `{scheme}://`"),
                )
            })?;
        handler.open(rest)
    }
}
