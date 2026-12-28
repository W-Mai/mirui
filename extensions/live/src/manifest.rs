//! Bounded decoder for an already reassembled native manifest.
//!
//! The header is a format byte, a drawing mode and a namespace count (u16).
//! Each namespace has a u16-length UTF-8 name, ABI version (u32), fingerprint
//! (u64), flags byte (`API_FLAG_HAS_DESC`), selection byte, call count (u32)
//! and query count (u32). Selected call IDs, if any, precede the query IDs.
//! All integers are little endian.

use crate::wire::{API_FLAG_HAS_DESC, MANIFEST_VERSION, MAX_MANIFEST_BYTES, WireReader};
use alloc::{collections::BTreeSet, vec::Vec};

/// A dense table starts at zero. A selection preserves the original IDs.
#[derive(Debug, PartialEq, Eq)]
pub enum CallSet {
    Dense(u32),
    Selected(Vec<u16>),
}

/// One installed native namespace.
#[derive(Debug, PartialEq, Eq)]
pub struct ApiInfo<'a> {
    pub namespace: &'a str,
    pub version: u32,
    pub fingerprint: u64,
    pub flags: u8,
    pub calls: CallSet,
    pub component_ids: Vec<u16>,
}

impl ApiInfo<'_> {
    /// Returns `true` when the device advertises a downloadable `.mrapi`
    /// description for this namespace via [`crate::wire::QueryApiDesc`].
    pub const fn has_desc(&self) -> bool {
        (self.flags & API_FLAG_HAS_DESC) != 0
    }
}

/// The installed native tables and the renderer's reported drawing mode.
/// A missing drawing mode means the factory did not advertise a guarantee.
#[derive(Debug, PartialEq, Eq)]
pub struct DeviceManifest<'a> {
    pub projective: Option<bool>,
    pub apis: Vec<ApiInfo<'a>>,
}

const MAX_CALLS: u32 = u16::MAX as u32 + 1;

fn ids(r: &mut WireReader<'_>, count: u32) -> Option<Vec<u16>> {
    let bytes = r.take(usize::try_from(count).ok()?.checked_mul(2)?)?;
    let mut out = Vec::with_capacity(count as usize);
    for pair in bytes.chunks_exact(2) {
        let id = u16::from_le_bytes([pair[0], pair[1]]);
        if out.last().is_some_and(|&last| last >= id) {
            return None;
        }
        out.push(id);
    }
    Some(out)
}

impl<'a> DeviceManifest<'a> {
    /// Check length, version, unique namespace names, ID ordering and query
    /// membership. No allocation is based on a count larger than the input.
    pub fn decode(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() > MAX_MANIFEST_BYTES as usize {
            return None;
        }
        let mut r = WireReader::new(bytes);
        (r.u8()? == MANIFEST_VERSION).then_some(())?;
        let projective = match r.u8()? {
            0 => None,
            1 => Some(false),
            2 => Some(true),
            _ => return None,
        };
        let count = usize::from(r.u16()?);
        if count == 0 || count > r.remaining().len() / 25 {
            return None;
        }
        let mut apis = Vec::with_capacity(count);
        let mut names = BTreeSet::new();
        for index in 0..count {
            let len = usize::from(r.u16()?);
            let namespace = core::str::from_utf8(r.take(len)?).ok()?;
            if namespace.is_empty()
                || (index == 0 && namespace != "lang")
                || !names.insert(namespace)
            {
                return None;
            }
            let version = r.u32()?;
            let fingerprint = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
            let flags = r.u8()?;
            if (flags & !API_FLAG_HAS_DESC) != 0 || (index == 0 && flags != 0) {
                return None;
            }
            let selection = r.u8()?;
            let call_count = r.u32()?;
            let query_count = r.u32()?;
            if call_count > MAX_CALLS || query_count > call_count {
                return None;
            }
            let calls = match selection {
                0 => CallSet::Dense(call_count),
                1 if index != 0 => CallSet::Selected(ids(&mut r, call_count)?),
                _ => return None,
            };
            let component_ids = ids(&mut r, query_count)?;
            let valid = match &calls {
                CallSet::Dense(n) => component_ids.last().is_none_or(|&id| u32::from(id) < *n),
                CallSet::Selected(ids) => {
                    component_ids.iter().all(|id| ids.binary_search(id).is_ok())
                }
            };
            if !valid || (index == 0 && query_count != 0) {
                return None;
            }
            apis.push(ApiInfo {
                namespace,
                version,
                fingerprint,
                flags,
                calls,
                component_ids,
            });
        }
        r.remaining()
            .is_empty()
            .then_some(Self { projective, apis })
    }

    /// Borrow the decoded tables for [`mirvm::Module::native_issues`].
    #[cfg(feature = "preflight")]
    pub fn native_support(&self) -> Option<Vec<mirvm::native::NativeSupport<'_>>> {
        use mirvm::native::{NativeCalls, NativeDependency, NativeSupport};
        self.apis
            .iter()
            .map(|api| {
                NativeSupport::new(
                    NativeDependency {
                        namespace: api.namespace,
                        version: api.version,
                        fingerprint: api.fingerprint,
                    },
                    match &api.calls {
                        CallSet::Dense(count) => NativeCalls::Dense(*count),
                        CallSet::Selected(ids) => NativeCalls::Selected(ids),
                    },
                    &api.component_ids,
                )
            })
            .collect()
    }
}
