//! Borrowed native call sets, independent of the optional reflection catalog.

use super::{NativeDependency, NativeRange, NativeRegistry};
use core::any::TypeId;

/// Original, namespace-local call IDs. A contiguous table starts at zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeCalls<'a> {
    /// IDs in `0..count`. A namespace with no calls has count zero.
    Dense(u32),
    /// Strictly increasing original IDs from a selected profile.
    Selected(&'a [u16]),
}

impl NativeCalls<'_> {
    pub(super) fn slot(self, local_id: u16) -> Option<u32> {
        match self {
            Self::Dense(count) => {
                let offset = u32::from(local_id);
                (offset < count).then_some(offset)
            }
            Self::Selected(ids) => ids.binary_search(&local_id).ok().map(|i| i as u32),
        }
    }

    /// Whether this API supplies the given original ID.
    pub fn contains(self, local_id: u16) -> bool {
        self.slot(local_id).is_some()
    }
}

/// A namespace available to the module linker, including its component queries.
/// Borrowed directly from a registry without copying any table or retaining
/// reflection data, thunk addresses or type IDs in the wire representation.
#[derive(Clone, Copy)]
pub struct InstalledApi<'a> {
    dependency: NativeDependency<'static>,
    range: NativeRange,
    components: &'a [(u32, TypeId)],
}

impl InstalledApi<'_> {
    pub fn dependency(&self) -> NativeDependency<'static> {
        self.dependency
    }

    pub fn calls(&self) -> NativeCalls<'static> {
        self.range.calls()
    }

    /// Original local IDs which the VM actually resolved as component types.
    /// These are a subset of [`Self::calls`], in increasing order.
    pub fn component_ids(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        self.components.iter().map(|&(at, _)| {
            let index = at - self.range.base;
            match self.calls() {
                NativeCalls::Dense(_) => index as u16,
                NativeCalls::Selected(ids) => ids[index as usize],
            }
        })
    }
}

impl NativeRegistry {
    /// Enumerate the language intrinsics followed by each registered namespace
    /// in installation order. Includes empty selections and later extensions.
    pub fn installed(&self) -> impl ExactSizeIterator<Item = InstalledApi<'_>> + '_ {
        (0..self.tables.len() + 1).map(|i| {
            if i == 0 {
                return InstalledApi {
                    dependency: NativeDependency::LANG,
                    range: NativeRange::LANG,
                    components: &[],
                };
            }
            let table = &self.tables[i - 1];
            let range = table.range;
            let begin = self
                .component_types
                .partition_point(|(at, _)| *at < range.base);
            let rest = &self.component_types[begin..];
            let len = rest.partition_point(|(at, _)| *at < range.base + range.count);
            InstalledApi {
                dependency: table.dependency,
                range,
                components: &rest[..len],
            }
        })
    }
}
