//! Compile-time selection of native imports for a known set of modules.

use super::{CallPolicy, NativeApi, NativeDependency, NativeRegistry, NativeThunk, VmAbi};
use crate::ModuleRegistry;
use alloc::borrow::Cow;
use mirui::api::{__private::NativeThunks, ModuleAssetVtable};

/// Native calls available to modules on a particular host.
///
/// A profile keeps the original namespace identity and local call IDs. It is
/// sufficient for any module whose imports are a subset of the selected calls.
/// Language intrinsics remain available independently of the profile.
#[derive(Clone, Copy)]
pub struct NativeProfile(pub(crate) Source);

#[derive(Clone, Copy)]
pub(crate) enum Source {
    // Carry the constructor rather than calling it from the selection path.
    // A branch in shared setup code would also link every default thunk.
    Standard(fn() -> ModuleRegistry),
    Selected(&'static [SelectedApi]),
}

#[inline(never)]
fn build_standard_registry() -> ModuleRegistry {
    let mut registry = ModuleRegistry::new();
    registry
        .register_native::<mirui::api::Mirui>()
        .expect("the mirui API description is consistent");
    struct Register<'r>(&'r mut ModuleRegistry);
    impl mirui::api::FeatureApiVisitor for Register<'_> {
        const INCLUDE_MIRX: bool = cfg!(feature = "mirx-api");

        fn visit<N: mirui::api::NativeApi>(&mut self) {
            self.0
                .register_native::<N>()
                .expect("a feature API description is consistent");
        }
    }
    mirui::api::visit_feature_apis(&mut Register(&mut registry));
    registry
}

impl Default for NativeProfile {
    /// All calls from the standard namespaces enabled by this build.
    // Keep out-of-line so generic downstream callers (such as host attach helpers)
    // share the single `mirvm` standard-registry instantiation instead of
    // duplicating all builtin native thunks into the downstream crate.
    #[inline(never)]
    fn default() -> Self {
        Self(Source::Standard(build_standard_registry))
    }
}

impl NativeProfile {
    pub(crate) fn is_default(self) -> bool {
        matches!(self.0, Source::Standard(_))
    }

    #[doc(hidden)]
    pub const fn selected(apis: &'static [SelectedApi]) -> Self {
        let mut i = 0;
        while i < apis.len() {
            let mut j = 0;
            while j < i {
                assert!(
                    !same_name(apis[i].dependency.namespace, apis[j].dependency.namespace),
                    "duplicate native namespace"
                );
                j += 1;
            }
            i += 1;
        }
        Self(Source::Selected(apis))
    }
}

/// Select a sorted list of local call IDs per native manifest. Prefer generating
/// this expression from compiled modules with `mircc link`.
///
/// A stale version or fingerprint, a duplicate or out-of-range ID, or a
/// namespace mismatch fails the firmware build. An empty list keeps the
/// dependency and its module asset decoders without linking any calls.
///
/// ```
/// use mirui::api::{Mirui, NativeApi};
/// const PROFILE: mirvm::NativeProfile = mirvm::native_profile! {
///     Mirui => ("mirui", 1, Mirui::BINDING.description.fingerprint, [0, 2]),
/// };
/// let registry = mirvm::ModuleRegistry::from_profile(PROFILE);
/// assert!(registry.natives().thunk(2).is_none());
/// ```
///
/// ```compile_fail
/// use mirui::api::{Mirui, NativeApi};
/// let stale = mirvm::native_profile! {
///     Mirui => ("mirui", 1, Mirui::BINDING.description.fingerprint ^ 1, [0]),
/// };
/// ```
#[macro_export]
macro_rules! native_profile {
    ($($api:ty => ($namespace:expr, $version:expr, $fingerprint:expr, $ids:expr)),* $(,)?) => {
        const {
            const APIS: &[$crate::native::profile::SelectedApi] = &[$(
                const {
                    &$crate::native::profile::Selection::new::<$api>(
                        $namespace, $version, $fingerprint, $ids
                    )
                }.as_api()
            ),*];
            $crate::NativeProfile::selected(APIS)
        }
    };
}

// A manifest's ID space can be much larger than its selected table. Project
// both parallel arrays in the same constant expression so no pointer to an
// unselected thunk reaches the linked firmware.
#[doc(hidden)]
pub struct Selection<const N: usize> {
    dependency: NativeDependency<'static>,
    ids: [u16; N],
    policies: [CallPolicy; N],
    thunks: [NativeThunk; N],
    assets: fn() -> &'static [ModuleAssetVtable],
    #[cfg(feature = "native-catalog")]
    description: &'static mirui::api::ApiDescription,
}

impl<const N: usize> Selection<N> {
    pub const fn new<M: NativeApi + NativeThunks<VmAbi>>(
        namespace: &str,
        version: u32,
        fingerprint: u64,
        ids: [u16; N],
    ) -> Self {
        let dependency = NativeDependency::from_description(M::BINDING.description);
        assert!(
            same_name(dependency.namespace, namespace),
            "wrong native namespace"
        );
        assert!(
            !same_name(namespace, crate::lang::NAMESPACE),
            "reserved native namespace"
        );
        assert!(dependency.version == version, "native version mismatch");
        assert!(
            dependency.fingerprint == fingerprint,
            "native fingerprint mismatch"
        );
        assert!(M::BINDING.is_sealed(), "unsealed native manifest");
        assert!(
            M::THUNKS.len() == M::BINDING.policies.len(),
            "wrong native thunk count"
        );
        let mut i = 0;
        while i < N {
            assert!((ids[i] as usize) < M::THUNKS.len(), "unknown native ID");
            assert!(
                i == 0 || ids[i - 1] < ids[i],
                "native IDs must be strictly increasing"
            );
            i += 1;
        }
        let thunks = project(M::THUNKS, &ids);
        Self {
            dependency,
            ids,
            policies: project(M::BINDING.policies, &ids),
            thunks,
            assets: M::module_assets,
            #[cfg(feature = "native-catalog")]
            description: M::BINDING.description,
        }
    }

    pub const fn as_api(&'static self) -> SelectedApi {
        SelectedApi {
            dependency: self.dependency,
            ids: &self.ids,
            policies: &self.policies,
            thunks: &self.thunks,
            assets: self.assets,
            #[cfg(feature = "native-catalog")]
            description: self.description,
        }
    }
}

const fn project<T: Copy, const N: usize>(all: &[T], ids: &[u16; N]) -> [T; N] {
    // This also works for an empty manifest and requires no dummy thunk.
    let mut out = *all.first_chunk::<N>().unwrap();
    let mut i = 0;
    while i < N {
        out[i] = all[ids[i] as usize];
        i += 1;
    }
    out
}

const fn same_name(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a.as_bytes()[i] != b.as_bytes()[i] {
            return false;
        }
        i += 1;
    }
    true
}

#[doc(hidden)]
pub struct SelectedApi {
    dependency: NativeDependency<'static>,
    ids: &'static [u16],
    policies: &'static [CallPolicy],
    thunks: &'static [NativeThunk],
    pub(crate) assets: fn() -> &'static [ModuleAssetVtable],
    #[cfg(feature = "native-catalog")]
    description: &'static mirui::api::ApiDescription,
}

impl SelectedApi {
    pub(crate) fn install(&self, registry: &mut NativeRegistry) {
        registry.install(
            self.dependency,
            self.ids,
            Cow::Borrowed(self.policies),
            Cow::Borrowed(self.thunks),
        );
        #[cfg(feature = "native-catalog")]
        registry.descriptions.push(self.description);
    }
}
