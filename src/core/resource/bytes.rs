//! Shared immutable bytes with checked subranges and explicit backing lifetimes.

use super::{AssetError, AssetReader, AssetSource, SourceConsistency, SourceInfo};
use alloc::{boxed::Box, rc::Rc, vec::Vec};
use core::{
    fmt,
    ops::{Deref, Range},
};

/// A cheap clone of a binary value or a range within it. A mapping keeps
/// its original reader (and thus the same version) alive until the last
/// slice drops. A vector retains its allocation without a second copy.
#[derive(Clone)]
pub struct SharedBytes {
    owner: Owner,
    range: Range<usize>,
}

#[derive(Clone)]
enum Owner {
    Static(&'static [u8]),
    Shared(Rc<[u8]>),
    Buffer(Rc<Vec<u8>>),
    Mapped(Rc<dyn Mapping>),
}

// Erase the asynchronous read type only after checking the reader's stable
// mapping. No address or lifetime is extended beyond the backing object.
trait Mapping {
    fn bytes(&self) -> Result<Option<&[u8]>, AssetError>;
}

impl<R: AssetReader> Mapping for R {
    fn bytes(&self) -> Result<Option<&[u8]>, AssetError> {
        Ok(self.mapped())
    }
}

impl Mapping for AssetSource {
    fn bytes(&self) -> Result<Option<&[u8]>, AssetError> {
        self.mapped()
    }
}

impl SharedBytes {
    pub const fn from_static(bytes: &'static [u8]) -> Self {
        Self {
            owner: Owner::Static(bytes),
            range: 0..bytes.len(),
        }
    }

    /// Returns the underlying `'static` slice when this view is backed by static storage.
    pub fn as_static(&self) -> Option<&'static [u8]> {
        match self.owner {
            Owner::Static(bytes) => Some(&bytes[self.range.clone()]),
            _ => None,
        }
    }

    /// Retain a complete immutable mapping with a known length.
    pub fn from_mapped(reader: impl AssetReader) -> Result<Self, AssetError> {
        Self::mapping(reader.info(), reader)
    }

    fn mapping(info: SourceInfo, owner: impl Mapping + 'static) -> Result<Self, AssetError> {
        if info.consistency != SourceConsistency::Stable {
            return Err(AssetError::InvalidSource);
        }
        let owner = Rc::new(owner);
        let len = owner.bytes()?.ok_or(AssetError::Unsupported)?.len();
        if info.len != Some(len as u64) {
            return Err(AssetError::InvalidSource);
        }
        Ok(Self {
            owner: Owner::Mapped(owner),
            range: 0..len,
        })
    }

    /// Borrow this range without opening a source or reading a block.
    pub fn as_slice(&self) -> &[u8] {
        let bytes: &[u8] = match &self.owner {
            Owner::Static(b) => b,
            Owner::Shared(b) => b,
            Owner::Buffer(b) => b,
            Owner::Mapped(mapping) => mapping
                .bytes()
                .ok()
                .flatten()
                .expect("stable reader withdrew its immutable mapping"),
        };
        &bytes[self.range.clone()]
    }

    /// Keep a range relative to this slice. Nested slices never form a chain.
    pub fn slice(&self, range: Range<usize>) -> Option<Self> {
        if range.start > range.end || range.end > self.range.len() {
            return None;
        }
        let base = self.range.start;
        Some(Self {
            owner: self.owner.clone(),
            range: base + range.start..base + range.end,
        })
    }

    /// Retain a parsed payload only if its address range lies within this view.
    /// Equal content in an unrelated allocation is not sufficient.
    pub fn subslice(&self, payload: &[u8]) -> Option<Self> {
        let start = payload.as_ptr().addr().checked_sub(self.as_ptr().addr())?;
        self.slice(start..start.checked_add(payload.len())?)
    }

    /// Payload bytes kept in RAM by the backing allocation, counted once
    /// per owner. Mapped and static bytes need no additional payload buffer.
    pub fn buffer_bytes(&self) -> usize {
        match &self.owner {
            Owner::Static(_) | Owner::Mapped(_) => 0,
            Owner::Shared(b) => b.len(),
            Owner::Buffer(b) => b.capacity(),
        }
    }

    /// Recover a complete, exclusively held input vector for reuse.
    pub fn try_into_vec(self) -> Result<Vec<u8>, Self> {
        let Self {
            owner: Owner::Buffer(bytes),
            range,
        } = self
        else {
            return Err(self);
        };
        if range == (0..bytes.len()) {
            Rc::try_unwrap(bytes).map_err(|bytes| Self {
                owner: Owner::Buffer(bytes),
                range,
            })
        } else {
            Err(Self {
                owner: Owner::Buffer(bytes),
                range,
            })
        }
    }
}

impl TryFrom<AssetSource> for SharedBytes {
    type Error = AssetError;
    fn try_from(source: AssetSource) -> Result<Self, Self::Error> {
        Self::mapping(source.info().ok_or(AssetError::InvalidSource)?, source)
    }
}

impl From<&'static [u8]> for SharedBytes {
    fn from(bytes: &'static [u8]) -> Self {
        Self::from_static(bytes)
    }
}

impl<const N: usize> From<&'static [u8; N]> for SharedBytes {
    fn from(bytes: &'static [u8; N]) -> Self {
        Self::from_static(bytes.as_slice())
    }
}

impl From<Box<[u8]>> for SharedBytes {
    fn from(bytes: Box<[u8]>) -> Self {
        Self::from(Rc::<[u8]>::from(bytes))
    }
}

impl From<Vec<u8>> for SharedBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            range: 0..bytes.len(),
            owner: Owner::Buffer(Rc::new(bytes)),
        }
    }
}

impl From<Rc<[u8]>> for SharedBytes {
    fn from(bytes: Rc<[u8]>) -> Self {
        Self {
            range: 0..bytes.len(),
            owner: Owner::Shared(bytes),
        }
    }
}

impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl Deref for SharedBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl fmt::Debug for SharedBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedBytes")
            .field("range", &self.range)
            .field("buffer_bytes", &self.buffer_bytes())
            .finish()
    }
}

impl PartialEq for SharedBytes {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl Eq for SharedBytes {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::resource::{AssetBuffer, ReadComplete, ReadPosition, SourceAccess};
    use core::future::{Ready, ready};

    struct Source(SourceInfo, Option<&'static [u8]>);
    impl AssetReader for Source {
        type Read = Ready<ReadComplete>;
        fn info(&self) -> SourceInfo {
            self.0
        }
        fn mapped(&self) -> Option<&[u8]> {
            self.1
        }
        fn read(&self, _: ReadPosition, buffer: AssetBuffer) -> Self::Read {
            ready(ReadComplete {
                buffer,
                result: Err(AssetError::Unsupported),
            })
        }
    }

    #[test]
    fn reader_mapping_requires_an_immutable_object_of_known_length() {
        let info = SourceInfo {
            len: Some(4),
            access: SourceAccess::Random,
            consistency: SourceConsistency::Stable,
        };
        let mapped = |info| SharedBytes::from_mapped(Source(info, Some(b"data")));
        assert_eq!(mapped(info).unwrap().as_slice(), b"data");
        assert_eq!(
            mapped(SourceInfo { len: None, ..info }),
            Err(AssetError::InvalidSource)
        );
        assert_eq!(
            mapped(SourceInfo {
                len: Some(3),
                ..info
            }),
            Err(AssetError::InvalidSource)
        );
        assert_eq!(
            mapped(SourceInfo {
                consistency: SourceConsistency::Unverified,
                ..info
            }),
            Err(AssetError::InvalidSource)
        );
        assert_eq!(
            SharedBytes::from_mapped(Source(info, None)),
            Err(AssetError::Unsupported)
        );
    }

    #[test]
    fn parsed_subslices_are_confined_to_the_parent_view() {
        let owner = SharedBytes::from(vec![3, 4, 5, 6]);
        let parent = owner.slice(1..3).unwrap();
        assert!(parent.subslice(&owner[..2]).is_none());
        assert!(parent.subslice(&owner[2..]).is_none());
        assert!(parent.subslice(&[4, 5]).is_none());
        assert_eq!(
            parent.subslice(&owner[2..3]).unwrap().as_ptr(),
            owner[2..].as_ptr()
        );
        assert!(parent.subslice(&owner[3..3]).unwrap().is_empty());
    }

    #[test]
    fn only_the_sole_owner_of_a_whole_vector_can_reuse_its_allocation() {
        let mut data = Vec::with_capacity(4096);
        data.extend_from_slice(b"window");
        let address = data.as_ptr();
        let capacity = data.capacity();
        let value = SharedBytes::from(data);
        let window = value.slice(1..6).unwrap();
        assert_eq!(window.buffer_bytes(), capacity);
        let value = value.try_into_vec().unwrap_err();
        drop(window);
        let recovered = value.try_into_vec().unwrap();
        assert_eq!(recovered.as_ptr(), address);
        let inner = SharedBytes::from(b"abc".to_vec()).slice(1..2).unwrap();
        assert_eq!(inner.try_into_vec().unwrap_err().as_slice(), b"b");
    }
}
