//! Compare verified modules with the actual native calls offered by a remote runtime.

use super::{NativeCalls, NativeDependency};
use crate::{Module, VmError, VmRuntime, format::ModuleView};
use alloc::vec::Vec;

/// One namespace reported by a host. IDs are original local IDs, even when
/// the host has a compact linker table. Keep one entry per namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeSupport<'a> {
    dependency: NativeDependency<'a>,
    calls: NativeCalls<'a>,
    components: &'a [u16],
}

impl<'a> NativeSupport<'a> {
    /// Check the sorted call and component lists before using binary search.
    /// A component query must also be an available call.
    pub fn new(
        dependency: NativeDependency<'a>,
        calls: NativeCalls<'a>,
        components: &'a [u16],
    ) -> Option<Self> {
        let sorted = |ids: &[u16]| ids.windows(2).all(|pair| pair[0] < pair[1]);
        let valid = match calls {
            NativeCalls::Dense(count) => count <= u32::from(u16::MAX) + 1,
            NativeCalls::Selected(ids) => sorted(ids),
        };
        (valid && sorted(components) && components.iter().all(|&id| calls.contains(id))).then_some(
            Self {
                dependency,
                calls,
                components,
            },
        )
    }
}

/// A missing or incompatible native dependency, or a call the host cannot link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeIssue<'a> {
    /// The module's required namespace and ABI.
    pub required: NativeDependency<'a>,
    pub reason: NativeMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeMismatch {
    MissingNamespace,
    Version { available: u32 },
    Fingerprint { available: u64 },
    MissingCall { import: u16, local_id: u16 },
    NotComponent { import: u16, local_id: u16 },
}

pub(crate) fn dependency(
    view: ModuleView<'_>,
    index: u16,
) -> Result<NativeDependency<'_>, VmError> {
    let mismatch = || VmError::NativeDependencyMismatch { index };
    let dep = view.get_native_dep(index).ok_or_else(mismatch)?;
    Ok(NativeDependency {
        namespace: view.get_str(dep.namespace_str_idx).ok_or_else(mismatch)?,
        version: dep.version,
        fingerprint: dep.fingerprint,
    })
}

impl Module {
    /// Report all native link failures before sending this module to a host.
    ///
    /// Checks the final dependency and import tables, including namespaces with
    /// no imports, and the same query instructions and View dependencies as
    /// [`VmRuntime::check_native_imports`]. A namespace mismatch is reported once
    /// instead of repeating it for each call. Resources, permissions, memory
    /// and application callbacks still require validation on the host.
    ///
    /// For local installation use the runtime's allocation-free check.
    pub fn native_issues(
        &self,
        available: &[NativeSupport<'_>],
    ) -> Result<Vec<NativeIssue<'_>>, VmError> {
        let view = self.view().ok_or(VmError::MissingModuleChunk)?;
        let mut issues = Vec::new();
        let mut matched = Vec::with_capacity(usize::from(view.native_dep_count()));
        for index in 0..view.native_dep_count() {
            let required = dependency(view, index)?;
            let api = available
                .iter()
                .find(|api| api.dependency.namespace == required.namespace);
            let reason = match api {
                None => NativeMismatch::MissingNamespace,
                Some(api) if api.dependency.version != required.version => {
                    NativeMismatch::Version {
                        available: api.dependency.version,
                    }
                }
                Some(api) if api.dependency.fingerprint != required.fingerprint => {
                    NativeMismatch::Fingerprint {
                        available: api.dependency.fingerprint,
                    }
                }
                Some(api) => {
                    matched.push(Some(api));
                    continue;
                }
            };
            issues.push(NativeIssue { required, reason });
            matched.push(None);
        }
        let mut queries = alloc::vec![false; usize::from(view.native_import_count())];
        VmRuntime::check_native_components(view, |index| {
            if let Some(slot) = queries.get_mut(usize::from(index)) {
                *slot = true;
                true
            } else {
                false
            }
        })?;
        for index in 0..view.native_import_count() {
            let bad = || VmError::ImportNotLinked { index };
            let import = view.get_native_import(index).ok_or_else(bad)?;
            let Some(api) = matched
                .get(usize::from(import.dependency))
                .ok_or_else(bad)?
            else {
                continue;
            };
            let local_id = import.local_id;
            let reason = if !api.calls.contains(local_id) {
                NativeMismatch::MissingCall {
                    import: index,
                    local_id,
                }
            } else if queries[usize::from(index)]
                && api.components.binary_search(&local_id).is_err()
            {
                NativeMismatch::NotComponent {
                    import: index,
                    local_id,
                }
            } else {
                continue;
            };
            issues.push(NativeIssue {
                required: dependency(view, import.dependency)?,
                reason,
            });
        }
        Ok(issues)
    }
}
