//! Byte sources with explicit access, consistency and asynchronous ownership.

use crate::core::threading::{Share, Transfer};
use alloc::borrow::Cow;
use alloc::boxed::Box;
use core::future::{Future, Ready, ready};

/// Failure to open or read a byte source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssetError {
    NotFound,
    Unsupported,
    OutOfBounds,
    Capacity,
    InvalidSource,
    NoProgress,
    Truncated,
    Io(&'static str),
}

/// Positioning supported by one opened object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceAccess {
    Random,
    Sequential,
}

/// Content consistency across reads of one opened object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceConsistency {
    /// All reads refer to the same immutable content version.
    Stable,
    /// The source cannot guarantee a consistent version across reads.
    Unverified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceInfo {
    /// `None` means unknown, not an empty object.
    pub len: Option<u64>,
    pub access: SourceAccess,
    pub consistency: SourceConsistency,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadPosition {
    At(u64),
    Next,
}

/// An exclusive fixed-address buffer issued by resource storage.
///
/// Moving this value does not move its bytes. A read future owns the buffer until completion, including when its logical consumer is cancelled. Providers must stop hardware access before dropping a buffer, or transfer ownership to their physical completion record. The buffer has byte alignment; devices needing stronger alignment must use their own admitted staging.
pub struct AssetBuffer {
    pub(super) bytes: Box<[u8]>,
    pub(super) start: usize,
    pub(super) end: usize,
}

impl AssetBuffer {
    pub fn len(&self) -> usize {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[self.start..self.end]
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.bytes[self.start..self.end]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadProgress {
    /// Number of valid bytes written into the returned buffer.
    pub filled: usize,
    /// Whether the provider has established the end of the source.
    pub eof: bool,
}

/// Completion always returns buffer ownership, including on failure.
pub struct ReadComplete {
    pub buffer: AssetBuffer,
    pub result: Result<ReadProgress, AssetError>,
}

/// Opens one long-lived byte object. Keys belong to the provider's namespace.
///
/// Futures must make bounded, non-blocking progress when polled. Blocking files or decoders require a separate execution facility; wrapping a blocking call in an async block does not satisfy this contract.
/// With shared resource storage enabled, providers and readers must be Send + Sync, while operation futures only need Send. Polling a session still requires exclusive access.
#[cfg_attr(
    feature = "sync",
    doc = r#"
Local captures cannot become shared providers:

```compile_fail,E0277
use mirui::core::resource::{AssetError, AssetProvider};
use std::{future::ready, rc::Rc};
fn register<P: AssetProvider>(_: P) {}
let local = Rc::new(42);
register(move |_| {
    let _ = &local;
    ready(Ok::<&'static [u8], AssetError>(&[]))
});
```
"#
)]
pub trait AssetProvider: Share + 'static {
    type Reader: AssetReader;
    type Open: Future<Output = Result<Self::Reader, AssetError>> + Transfer + 'static;

    fn open(&self, key: Cow<'static, str>) -> Self::Open;
}

/// Reads one opened object without reopening its key for each range.
///
/// `Random` readers accept `At`; `Sequential` readers accept `Next` and are advanced serially. Short reads are valid. A nonempty read returning zero bytes without EOF is an error, not a pending operation. Delayed operations return `Poll::Pending` and register the supplied waker before checking completion again.
///
/// Read futures must retain their session and buffer without borrowing the temporary reader reference. Logical cancellation does not prove that physical I/O has stopped. Dropping a future must remain memory-safe while hardware or workers may still be completing it.
pub trait AssetReader: Share + 'static {
    type Read: Future<Output = ReadComplete> + Transfer + 'static;

    fn info(&self) -> SourceInfo;
    fn read(&self, position: ReadPosition, buffer: AssetBuffer) -> Self::Read;

    /// Borrow the entire immutable object, with a length matching `info().len`.
    ///
    /// The slice is tied to the reader, not to cache-manager storage. Returning `None` means reads are required, not that the object is empty.
    fn mapped(&self) -> Option<&[u8]> {
        None
    }
}

impl<R, F, O> AssetProvider for F
where
    R: AssetReader,
    F: Fn(Cow<'static, str>) -> O + Share + 'static,
    O: Future<Output = Result<R, AssetError>> + Transfer + 'static,
{
    type Reader = R;
    type Open = O;

    fn open(&self, key: Cow<'static, str>) -> Self::Open {
        self(key)
    }
}

fn mapped_info(bytes: &[u8]) -> SourceInfo {
    SourceInfo {
        len: Some(bytes.len() as u64),
        access: SourceAccess::Random,
        consistency: SourceConsistency::Stable,
    }
}

fn read_mapped(
    bytes: &[u8],
    position: ReadPosition,
    mut buffer: AssetBuffer,
) -> Ready<ReadComplete> {
    let result = (|| {
        let ReadPosition::At(offset) = position else {
            return Err(AssetError::Unsupported);
        };
        let offset = usize::try_from(offset).map_err(|_| AssetError::OutOfBounds)?;
        let remaining = bytes.get(offset..).ok_or(AssetError::OutOfBounds)?;
        let filled = remaining.len().min(buffer.len());
        buffer.as_mut_slice()[..filled].copy_from_slice(&remaining[..filled]);
        Ok(ReadProgress {
            filled,
            eof: filled == remaining.len(),
        })
    })();
    ready(ReadComplete { buffer, result })
}

impl AssetReader for &'static [u8] {
    type Read = Ready<ReadComplete>;

    fn info(&self) -> SourceInfo {
        mapped_info(self)
    }

    fn mapped(&self) -> Option<&[u8]> {
        Some(self)
    }

    fn read(&self, position: ReadPosition, buffer: AssetBuffer) -> Self::Read {
        read_mapped(self, position, buffer)
    }
}

impl<S> AssetReader for crate::core::storage::Reader<S>
where
    S: crate::core::storage::StreamingStorage + 'static,
    S::Snapshot: AsRef<[u8]> + Share,
{
    type Read = Ready<ReadComplete>;

    fn info(&self) -> SourceInfo {
        mapped_info(self.as_ref())
    }

    fn mapped(&self) -> Option<&[u8]> {
        Some(self.as_ref())
    }

    fn read(&self, position: ReadPosition, buffer: AssetBuffer) -> Self::Read {
        read_mapped(self.as_ref(), position, buffer)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/source.rs"]
mod tests;
