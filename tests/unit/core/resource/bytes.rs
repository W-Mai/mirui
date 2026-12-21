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
