//! Native API bindings for dynamic modules.
//!
//! The `#[mirui::native]` annotation turns a type, an `impl` block, a free
//! function, a resource, an event, a widget or a component into two things:
//!
//! - a `'static` description ([`mirui_schema::api`]) that the dynamic-module
//!   compiler type-checks against;
//! - thunks that unpack VM slots, call the native implementation, and pack
//!   the result.
//!
//! Thunks are generic over [`NativeAbi`]; the VM supplies the concrete slot,
//! context and trap types. [`native_manifest!`](crate::native_manifest)
//! collects the annotated items of one crate into one [`ApiDescription`] and
//! one thunk table in callable order.
//!
//! Models and composes use the annotations dynamic modules use:
//! `#[model(export)]` describes the model's fields, `#[model] impl` its
//! methods (called through the model handle), and `#[compose(export)]` a
//! mount callable. Their types are checked when a manifest lists them, so an
//! exported model whose fields cannot cross the boundary still compiles
//! until a manifest names it.
//!
//! Every exported body must not panic on VM input: indexing, unwrapping,
//! division by a value and the panicking macros need a declared
//! `#[native(check = "..", trap = Kind)]` precheck or a
//! `#[native(no_panic = "..")]` justification.
//!
//! Slot layout: `bool`, `char`, integers up to 32 bits, `f32`, `Fixed`,
//! `Color`, strings, `Entity` and opaque handles take one slot; `i64`, `u64`
//! and `f64` take two (low word first); structs and tuples concatenate their
//! fields; enums are one tag slot (declaration index) followed by the widest
//! payload. A `&mut self` method writes the updated receiver to the first
//! result slots, followed by its return value.

mod abi;
mod erased;
mod fmt;
mod impls;
mod manifest;
mod mirx;
mod route;

#[doc(hidden)]
pub use crate::__mirui_native_slots as __check_slots;
pub use abi::CLOSURE_SLOTS as __CLOSURE_SLOTS;
pub use abi::{ApiType, ApiValue, EventHandler, NativeAbi, NativeFragment, NativeTrap, Thunk};
#[doc(hidden)]
pub use abi::{Lent as __Lent, SliceSource as __SliceSource};
pub use erased::DynValue;
pub use manifest::Mirui;
#[cfg(feature = "audio")]
pub use manifest::MiruiAudio;
#[cfg(feature = "persistence")]
pub use manifest::MiruiPersistence;
pub use manifest::Mirx;
pub use mirui_schema::api::*;
pub use route::{
    ApiEventHost, ApiEventOptions, ApiEventSource, ApiRoute, bind_event as __bind_event,
};

/// Per-package allowance for decoded asset buffers. Check scratch space
/// against `remaining` before allocating it, and charge retained bytes once.
/// Immutable input slices borrowed from the package do not consume it.
pub struct AssetBudget {
    remaining: usize,
}

impl AssetBudget {
    pub const fn new(bytes: usize) -> Self {
        Self { remaining: bytes }
    }
    pub const fn remaining(&self) -> usize {
        self.remaining
    }
    pub fn charge(&mut self, bytes: usize) -> Result<(), crate::core::resource::AssetError> {
        self.remaining = self
            .remaining
            .checked_sub(bytes)
            .ok_or(crate::core::resource::AssetError::Capacity)?;
        Ok(())
    }
}

/// Identifies one installed extension asset. Versions of the same module can
/// coexist during reload. Retiring one must leave every other version intact.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ModuleAssetId {
    pub module_id: u32,
    pub revision: u64,
}

/// Extension asset type that can be co-packaged inside a self-contained `.mirx`
/// dynamic module (`BundleAssetKind::Ext`) and loaded/unloaded atomically by `mirvm`.
pub trait ModuleAsset: Sized + 'static {
    /// Stable format tag matching `[assets.ext.<name>] kind = "..."` in `mirvm.toml`
    /// (e.g. `"sprite-stack"`).
    const KIND: &'static str;

    /// Decode and validate raw asset bytes during bundle preflight before mutating `World`.
    fn decode(
        bytes: crate::core::resource::SharedBytes,
        budget: &mut AssetBudget,
    ) -> Result<Self, alloc::string::String>;

    /// Install a preflight-decoded asset into `world` scoped to the exact installation.
    fn install(world: &mut crate::ecs::World, id: ModuleAssetId, name: &str, asset: Self);

    /// Unload a previously installed asset by its installation identity.
    fn unload(world: &mut crate::ecs::World, id: ModuleAssetId, name: &str);
}

/// Type-erased decoded [`ModuleAsset`] value passed from preflight to `install`.
pub type DecodedModuleAsset = alloc::boxed::Box<dyn core::any::Any>;

/// Function pointer decoding a bundled extension asset during module preflight.
pub type ModuleAssetDecodeFn = fn(
    crate::core::resource::SharedBytes,
    &mut AssetBudget,
) -> Result<DecodedModuleAsset, alloc::string::String>;

/// Type-erased registration entry for a [`ModuleAsset`] (zero heap allocation).
#[derive(Clone, Copy)]
pub struct ModuleAssetVtable {
    pub kind: &'static str,
    pub decode: ModuleAssetDecodeFn,
    pub install: fn(&mut crate::ecs::World, ModuleAssetId, &str, DecodedModuleAsset),
    pub unload: fn(&mut crate::ecs::World, ModuleAssetId, &str),
}

/// Construct a static [`ModuleAssetVtable`] for `A`.
pub const fn module_asset_vtable<A: ModuleAsset>() -> ModuleAssetVtable {
    fn decode<A: ModuleAsset>(
        bytes: crate::core::resource::SharedBytes,
        budget: &mut AssetBudget,
    ) -> Result<alloc::boxed::Box<dyn core::any::Any>, alloc::string::String> {
        budget
            .charge(size_of::<A>())
            .map_err(|_| alloc::string::String::from("module asset exceeds budget"))?;
        A::decode(bytes, budget)
            .map(|asset| alloc::boxed::Box::new(asset) as alloc::boxed::Box<dyn core::any::Any>)
    }
    fn install<A: ModuleAsset>(
        world: &mut crate::ecs::World,
        id: ModuleAssetId,
        name: &str,
        asset: alloc::boxed::Box<dyn core::any::Any>,
    ) {
        if let Ok(asset) = asset.downcast::<A>() {
            A::install(world, id, name, *asset);
        }
    }
    fn unload<A: ModuleAsset>(world: &mut crate::ecs::World, id: ModuleAssetId, name: &str) {
        A::unload(world, id, name);
    }
    ModuleAssetVtable {
        kind: A::KIND,
        decode: decode::<A>,
        install: install::<A>,
        unload: unload::<A>,
    }
}

/// One crate's native API: its description and its thunk table in callable
/// order. Implemented by [`native_manifest!`](crate::native_manifest).
pub trait NativeApi {
    #[doc(hidden)]
    const BINDING: NativeBinding;

    fn description() -> &'static ApiDescription {
        Self::BINDING.description
    }

    /// Shared by every runtime using this ABI. Indexed by local callable ID.
    fn thunks<A: NativeAbi>() -> &'static [Thunk<A>];
    fn module_assets() -> &'static [ModuleAssetVtable] {
        &[]
    }
}

/// Visits the APIs of the feature namespaces this build of mirui links (see
/// [`visit_feature_apis`]).
pub trait FeatureApiVisitor {
    /// Include the script-callable MIRX value types. Compilers use the full
    /// catalog even when a particular device omits these native functions.
    const INCLUDE_MIRX: bool = true;

    fn visit<N: NativeApi>(&mut self);
}

/// Visit the enabled namespaces beside `mirui`. Selecting the `mirx`
/// namespace is independent of reading MIRX packages, fonts and images.
pub fn visit_feature_apis<V: FeatureApiVisitor>(visitor: &mut V) {
    if V::INCLUDE_MIRX {
        visitor.visit::<Mirx>();
    }
    #[cfg(feature = "persistence")]
    visitor.visit::<MiruiPersistence>();
    #[cfg(feature = "audio")]
    visitor.visit::<MiruiAudio>();
}

/// The description file (`mircc --extension <file>`) of a crate's API.
pub fn encode_description<N: NativeApi>() -> alloc::vec::Vec<u8> {
    wire::encode(N::description())
}

/// Write the description file of a crate's API, e.g. from an example or a
/// build helper of the extension crate.
#[cfg(feature = "std")]
pub fn write_description_file<N: NativeApi>(
    path: impl AsRef<std::path::Path>,
) -> std::io::Result<()> {
    std::fs::write(path, encode_description::<N>())
}

#[doc(hidden)]
pub mod __private {
    pub use super::abi::{NativeThunks, compare, join_thunks, slot_count_error, slot_pair_error};
    pub use super::fmt::{FmtValue, write_formatted};
    pub use crate::__macro_support::DeferredCommands;
    pub use crate::ecs::{Entity, World};
    pub use crate::input::event::contract::{Event, EventSource};
    pub use crate::ui::id::with_widget_batch;
    pub use crate::ui::widget_steps::{complete_requirements, with_widget_requirements};
    pub use ::core::any::Any;
    pub use ::core::result::Result::{self, Err, Ok};
    pub use mirui_schema::prop::PropertyEffectRole;

    use super::{Caps, FnDesc, ImplDesc, ParamDesc, PropDesc, Receiver, TyRef};

    /// Decode a `&[T]` argument, its reference and length slots, into the
    /// elements it refers to.
    pub fn read_slice<A: super::NativeAbi, T: super::ApiValue>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<crate::__alloc::vec::Vec<T>, A::Trap> {
        let len =
            A::get_u32(slots[1]).ok_or_else(|| A::trap(super::NativeTrap::BadSlot(base + 1)))?;
        let n = T::SLOTS;
        let mut items = crate::__alloc::vec::Vec::with_capacity(len as usize);
        let mut buf = crate::__alloc::vec![A::Slot::default(); n];
        for i in 0..len {
            for (k, slot) in buf.iter_mut().enumerate() {
                *slot = A::ref_read(cx, slots[0], element_slot::<A>(i, n, k)?)?;
            }
            items.push(T::read::<A>(cx, &buf, base)?);
        }
        Ok(items)
    }

    /// Decode a `&'static [T]` argument: the runtime's kept copy of the
    /// slice constant it refers to.
    pub fn read_static_slice<
        A: super::NativeAbi,
        T: super::ApiValue + PartialEq + Send + Sync + 'static,
    >(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<&'static [T], A::Trap> {
        A::static_slice::<T>(cx, slots, base)
    }

    /// Write the elements of a `&mut [T]` argument back through its
    /// reference, leaving the slots of unchanged elements untouched.
    pub fn write_slice<A: super::NativeAbi, T: super::ApiValue>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        items: crate::__alloc::vec::Vec<T>,
    ) -> Result<(), A::Trap> {
        let n = T::SLOTS;
        let mut buf = crate::__alloc::vec![A::Slot::default(); n];
        for (i, item) in (0u32..).zip(items) {
            item.write::<A>(cx, &mut buf)?;
            for (k, &value) in buf.iter().enumerate() {
                let at = element_slot::<A>(i, n, k)?;
                if A::ref_read(cx, slots[0], at)? != value {
                    A::ref_write(cx, slots[0], at, value)?;
                }
            }
        }
        Ok(())
    }

    /// Slot `k` of element `index`, counted from the reference.
    fn element_slot<A: super::NativeAbi>(
        index: u32,
        slots: usize,
        k: usize,
    ) -> Result<u32, A::Trap> {
        u32::try_from(slots)
            .ok()
            .and_then(|n| index.checked_mul(n))
            .and_then(|at| at.checked_add(u32::try_from(k).ok()?))
            .ok_or_else(|| A::trap(super::NativeTrap::OutOfBounds))
    }

    /// Stands for a type alias's `N`th type parameter in its described
    /// target.
    pub struct AliasParam<const N: u8>;

    impl<const N: u8> super::ApiType for AliasParam<N> {
        const TY: TyRef = TyRef::Generic(N);
        const SLOTS: usize = 0;
    }

    /// Zero-sized handle payload representing a read-only borrow of a World
    /// resource `T`.
    ///
    /// `ResourceGet` / `ResourceTryGet` verifies that `T` is installed in the
    /// World and returns a handle carrying this marker instead of cloning `T`.
    /// Read-only methods on `T` resolve the receiver directly against
    /// `A::world(cx)?.resource::<T>()` (requiring `Caps::READ_WORLD`), or fall
    /// back to an owned handle when constructed locally. By-value reads copy
    /// cloneable resources. Moving a non-cloneable resource or borrowing the
    /// marker mutably traps `InvalidHandle`.
    pub struct BorrowedResource<T: 'static>(core::marker::PhantomData<fn() -> *const T>);

    impl<T: 'static> BorrowedResource<T> {
        pub const fn new() -> Self {
            Self(core::marker::PhantomData)
        }
    }

    impl<T: 'static> Default for BorrowedResource<T> {
        fn default() -> Self {
            Self::new()
        }
    }

    /// `ResourceGet` thunk helper for a read-only World resource.
    pub fn get_borrowed_resource<A: super::NativeAbi, T: 'static>(
        cx: &mut A::Cx<'_>,
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        if A::world(cx)?.resource::<T>().is_none() {
            return Err(A::trap(super::NativeTrap::MissingResource));
        }
        out[0] = A::put_kept_handle(cx, (0, 0), BorrowedResource::<T>::new)?;
        Ok(())
    }

    /// `ResourceTryGet` thunk helper for a read-only World resource.
    pub fn try_get_borrowed_resource<A: super::NativeAbi, T: 'static>(
        cx: &mut A::Cx<'_>,
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        if A::world(cx)?.resource::<T>().is_some() {
            out[0] = A::put_u32(1);
            out[1] = A::put_kept_handle(cx, (0, 0), BorrowedResource::<T>::new)?;
        } else {
            out[0] = A::put_u32(0);
            out[1] = A::Slot::default();
        }
        Ok(())
    }

    /// Run `f` on `&T` for a receiver slot holding either a
    /// [`BorrowedResource<T>`] handle (borrowing `T` directly from the World)
    /// or an owned opaque handle `T`.
    pub fn with_borrowed_resource<A: super::NativeAbi, T: 'static, R>(
        cx: &mut A::Cx<'_>,
        slot: A::Slot,
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, A::Trap> {
        if A::with_receiver::<BorrowedResource<T>, ()>(cx, slot, |_| ()).is_ok() {
            let resource = A::world(cx)?
                .resource::<T>()
                .ok_or_else(|| A::trap(super::NativeTrap::MissingResource))?;
            return Ok(f(resource));
        }
        A::with_receiver::<T, R>(cx, slot, f)
    }

    /// Methods, framework constructors and prepared-local methods of an
    /// exported model, from its `#[model]` impl.
    #[derive(Clone, Copy)]
    pub struct ModelImplDesc {
        pub methods: &'static [FnDesc],
        pub constructors: &'static [FnDesc],
        pub prepared: &'static [FnDesc],
    }

    /// Constructor parameters and builder methods of a component, from a
    /// `#[native(builders)]` impl block.
    #[derive(Clone, Copy)]
    pub struct BuildersDesc {
        pub ctor: &'static [ParamDesc],
        pub builders: &'static [FnDesc],
    }
    use crate::ui::Children;

    /// Filler for `const` array assembly in `native_manifest!`.
    pub const PLACEHOLDER_FN: FnDesc = FnDesc {
        name: "",
        receiver: Receiver::None,
        params: &[],
        ret: TyRef::Unit,
        caps: Caps::PURE,
        is_const: false,
        erased: &[],
    };

    /// Filler for `const` array assembly in `native_manifest!`.
    pub const PLACEHOLDER_PROP: PropDesc = PropDesc {
        name: "",
        ty: TyRef::Unit,
        reactive: false,
        responsive: false,
        effect_role: mirui_schema::prop::PropertyEffectRole::Ordinary,
    };

    /// Filler for `const` array assembly in `native_manifest!`.
    pub const PLACEHOLDER_IMPL: ImplDesc = ImplDesc {
        self_ty: TyRef::Unit,
        trait_name: None,
        consts: &[],
        fns: &[],
    };

    /// Spawn a widget entity carrying `W::default()` under `parent`.
    pub fn spawn_widget<W: Default + crate::ecs::Component>(
        world: &mut World,
        parent: Entity,
    ) -> Entity {
        crate::ui::UiScope::new(world, parent).spawn(W::default())
    }

    /// Run `f` with a fresh command queue, then apply the staged commands.
    pub fn run_with_commands<R>(
        world: &mut World,
        f: impl FnOnce(&mut World, DeferredCommands<'_>) -> R,
    ) -> Result<R, crate::ecs::CommandError> {
        let mut queue = crate::ecs::commands::CommandQueue::default();
        let mut batch = queue.begin();
        let result = f(world, batch.commands());
        batch.finish(world)?;
        Ok(result)
    }

    /// Slot codec whose `T: ApiValue` requirement is checked where a
    /// manifest lists the item, not where the item is defined.
    ///
    /// `#[model(export)]`, `#[model]` impls and `#[compose(export)]` describe
    /// themselves through this so that a model or compose whose types are
    /// not describable still compiles; listing it in `native_manifest!` is
    /// what requires every type to cross the boundary.
    pub struct Defer<G, T: ?Sized>(core::marker::PhantomData<fn() -> (G, *const T)>);

    pub trait Deferred {
        type Value;
        const TY: TyRef;
        const SLOTS: usize;
        fn read<A: super::NativeAbi>(
            cx: &mut A::Cx<'_>,
            slots: &[A::Slot],
            base: usize,
        ) -> Result<Self::Value, A::Trap>;
        fn write<A: super::NativeAbi>(
            value: Self::Value,
            cx: &mut A::Cx<'_>,
            out: &mut [A::Slot],
        ) -> Result<(), A::Trap>;
        fn clone_value(value: &Self::Value) -> Self::Value;
    }

    impl<G, T: super::ApiValue + Clone> Deferred for Defer<G, T> {
        type Value = T;
        const TY: TyRef = T::TY;
        const SLOTS: usize = T::SLOTS;
        #[inline]
        fn read<A: super::NativeAbi>(
            cx: &mut A::Cx<'_>,
            slots: &[A::Slot],
            base: usize,
        ) -> Result<T, A::Trap> {
            T::read::<A>(cx, slots, base)
        }
        #[inline]
        fn write<A: super::NativeAbi>(
            value: T,
            cx: &mut A::Cx<'_>,
            out: &mut [A::Slot],
        ) -> Result<(), A::Trap> {
            value.write::<A>(cx, out)
        }
        #[inline]
        fn clone_value(value: &T) -> T {
            value.clone()
        }
    }

    /// Clones a prepared local out of its opaque handle slot; `T: Clone` is
    /// required where a manifest lists the model.
    pub trait DeferredHandle {
        type Value;
        fn get<A: super::NativeAbi>(
            cx: &mut A::Cx<'_>,
            slot: A::Slot,
        ) -> Result<Self::Value, A::Trap>;
    }

    impl<G, T: Clone + 'static> DeferredHandle for Defer<G, T> {
        type Value = T;
        #[inline]
        fn get<A: super::NativeAbi>(cx: &mut A::Cx<'_>, slot: A::Slot) -> Result<T, A::Trap> {
            A::get_handle::<T>(cx, slot)
        }
    }

    /// Unparented anchor entity owning forwarded `prop!(T)` signals and reactive
    /// effects for a `()`-returning described `#[compose(export)]` that spawned
    /// zero UI children under its surviving parent.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct ComposeAnchor {
        pub(crate) parent: Entity,
    }

    impl crate::ecs::Component for ComposeAnchor {}

    /// Back-references on a parent entity to unparented [`ComposeAnchor`]s so
    /// despawning the parent directly also cleans up its 0-child compose anchors.
    #[derive(Default)]
    pub(crate) struct ComposeAnchors(pub(crate) alloc::vec::Vec<Entity>);

    impl crate::ecs::Component for ComposeAnchors {}

    /// Spawn an unparented [`ComposeAnchor`] associated with `parent` without
    /// adding a fake child to `parent`'s `Children` list.
    pub fn spawn_compose_anchor(world: &mut World, parent: Entity) -> Entity {
        let anchor = world.spawn_empty();
        world.insert(anchor, ComposeAnchor { parent });
        if world.get::<ComposeAnchors>(parent).is_none() {
            world.insert(parent, ComposeAnchors::default());
        }
        if let Some(anchors) = world.get_mut::<ComposeAnchors>(parent) {
            anchors.0.push(anchor);
        }
        anchor
    }

    /// Whether `entity` is an unparented anchor spawned for a 0-child
    /// `()`-returning described native compose.
    #[inline]
    pub fn is_compose_anchor(world: &World, entity: Entity) -> bool {
        world.get::<ComposeAnchor>(entity).is_some()
    }

    /// Number of active unparented 0-child compose anchors associated with `parent`.
    #[inline]
    pub fn compose_anchor_count(world: &World, parent: Entity) -> usize {
        world
            .get::<ComposeAnchors>(parent)
            .map_or(0, |anchors| anchors.0.len())
    }

    /// Number of forwarded `prop!(T)` signal slots currently attached to `entity`.
    pub fn forwarded_compose_prop_count(world: &World, entity: Entity) -> usize {
        world
            .get::<ForwardedComposeProps>(entity)
            .map_or(0, |props| props.0.len())
    }

    /// The root entity a mounted compose reports: its returned entity, the
    /// first child spawned under `parent` for a compose returning `()`, or an
    /// owned unparented [`ComposeAnchor`] when it spawned no child.
    pub trait ComposeOutput {
        fn entity(self, world: &mut World, parent: Entity, first_spawned: Option<Entity>)
        -> Entity;
    }

    impl ComposeOutput for Entity {
        fn entity(self, _: &mut World, _: Entity, _: Option<Entity>) -> Entity {
            self
        }
    }

    impl ComposeOutput for () {
        fn entity(
            self,
            world: &mut World,
            parent: Entity,
            first_spawned: Option<Entity>,
        ) -> Entity {
            first_spawned.unwrap_or_else(|| spawn_compose_anchor(world, parent))
        }
    }

    /// Number of direct children `parent` currently holds.
    #[inline]
    pub fn child_count(world: &World, parent: Entity) -> usize {
        world.get::<Children>(parent).map_or(0, |c| c.0.len())
    }

    /// First child added to `parent` at or after index `before`.
    #[inline]
    pub fn first_child_from(world: &World, parent: Entity, before: usize) -> Option<Entity> {
        world
            .get::<Children>(parent)
            .and_then(|c| c.0.get(before))
            .copied()
    }

    /// Signals backing `prop!(T)` parameters of a mounted described
    /// `#[compose(export)]`, keyed by `(param_index, claimed, Signal<T>)`.
    #[derive(Default)]
    struct ForwardedComposeProps(
        alloc::vec::Vec<(u16, bool, alloc::boxed::Box<dyn core::any::Any>)>,
    );

    impl crate::ecs::Component for ForwardedComposeProps {}

    /// Deferred `prop!(T)` forwarding for described `#[compose(export)]`
    /// thunks, requiring `T: ApiValue + Clone + 'static` only when listed in a
    /// `native_manifest!`.
    pub trait DeferredProp {
        type Value;
        fn make(
            value: Self::Value,
        ) -> (
            crate::ui::Prop<Self::Value>,
            alloc::boxed::Box<dyn core::any::Any>,
        );
        fn set(
            world: &mut World,
            entity: Entity,
            param_index: u16,
            mode: super::PropMode,
            slot: u32,
            value: Self::Value,
        ) -> u32;
    }

    impl<G, T: super::ApiValue + Clone + 'static> DeferredProp for Defer<G, T> {
        type Value = T;

        fn make(value: T) -> (crate::ui::Prop<T>, alloc::boxed::Box<dyn core::any::Any>) {
            let signal = crate::core::reactive::Signal::new(value);
            let read = signal.clone();
            let prop = crate::ui::Prop::new(move || read.get());
            (prop, alloc::boxed::Box::new(signal))
        }

        fn set(
            world: &mut World,
            entity: Entity,
            param_index: u16,
            mode: super::PropMode,
            slot: u32,
            value: T,
        ) -> u32 {
            let Some(props) = world.get_mut::<ForwardedComposeProps>(entity) else {
                return slot;
            };
            match mode {
                super::PropMode::BindInitial => {
                    for (idx, (p, claimed, sig)) in props.0.iter_mut().enumerate() {
                        if *p == param_index
                            && !*claimed
                            && let Some(signal) =
                                sig.downcast_ref::<crate::core::reactive::Signal<T>>()
                        {
                            *claimed = true;
                            signal.set(value);
                            return idx as u32;
                        }
                    }
                    slot
                }
                super::PropMode::BindUpdate
                | super::PropMode::Set
                | super::PropMode::Initialize => {
                    if let Some((_, _, sig)) = props.0.get(slot as usize)
                        && let Some(signal) = sig.downcast_ref::<crate::core::reactive::Signal<T>>()
                    {
                        signal.set(value);
                    }
                    slot
                }
            }
        }
    }

    /// Attach a forwarded `prop!(T)` signal created during `ComposeMount` to
    /// the mounted root entity.
    pub fn push_compose_prop(
        world: &mut World,
        entity: Entity,
        param_index: u16,
        signal: alloc::boxed::Box<dyn core::any::Any>,
    ) {
        if !world.is_alive(entity) {
            return;
        }
        if world.get::<ForwardedComposeProps>(entity).is_none() {
            world.insert(entity, ForwardedComposeProps::default());
        }
        if let Some(props) = world.get_mut::<ForwardedComposeProps>(entity) {
            props.0.push((param_index, false, signal));
        }
    }

    /// `module_path!()` without the crate name: `"mirui::anim::ease"` →
    /// `"anim::ease"`, `"mirui"` → `""`.
    pub const fn module_in_crate(path: &'static str) -> &'static str {
        let bytes = path.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b':' && bytes[i + 1] == b':' {
                let (_, rest) = bytes.split_at(i + 2);
                return match core::str::from_utf8(rest) {
                    Ok(rest) => rest,
                    Err(_) => "",
                };
            }
            i += 1;
        }
        ""
    }

    /// Largest of `values`, for enum payload widths in `const` context.
    pub const fn max_slots(values: &[usize]) -> usize {
        let mut max = 0;
        let mut i = 0;
        while i < values.len() {
            if values[i] > max {
                max = values[i];
            }
            i += 1;
        }
        max
    }

    pub const fn sum_slots(values: &[usize]) -> usize {
        let mut sum = 0;
        let mut i = 0;
        while i < values.len() {
            sum += values[i];
            i += 1;
        }
        sum
    }
}
