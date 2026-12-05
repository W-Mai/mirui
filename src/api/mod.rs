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
mod route;

pub use abi::CLOSURE_SLOTS as __CLOSURE_SLOTS;
#[doc(hidden)]
pub use abi::Lent as __Lent;
#[doc(hidden)]
pub use abi::check_slots as __check_slots;
pub use abi::{ApiType, ApiValue, EventHandler, NativeAbi, NativeFragment, NativeTrap, Thunk};
pub use erased::DynValue;
pub use manifest::Mirui;
#[cfg(feature = "audio")]
pub use manifest::MiruiAudio;
#[cfg(feature = "persistence")]
pub use manifest::MiruiPersistence;
pub use mirui_schema::api::*;
pub use route::{
    ApiEventHost, ApiEventOptions, ApiEventSource, ApiRoute, bind_event as __bind_event,
};

/// One crate's native API: its description and its thunk table in callable
/// order. Implemented by [`native_manifest!`](crate::native_manifest).
pub trait NativeApi {
    fn description() -> &'static ApiDescription;
    fn thunks<A: NativeAbi>() -> alloc::vec::Vec<Thunk<A>>;
}

/// Visits the APIs of the feature namespaces this build of mirui links (see
/// [`visit_feature_apis`]).
pub trait FeatureApiVisitor {
    fn visit<N: NativeApi>(&mut self);
}

/// Visit each feature namespace this build links (`mirui_persistence` with
/// the `persistence` feature), so a compiler's catalog and a runtime's
/// registry hold the same namespaces as the native build.
pub fn visit_feature_apis(visitor: &mut impl FeatureApiVisitor) {
    #[cfg(feature = "persistence")]
    visitor.visit::<MiruiPersistence>();
    let _ = visitor;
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
    pub use super::fmt::{FmtValue, format_spec};
    pub use crate::__macro_support::DeferredCommands;
    pub use crate::ecs::{Entity, World};
    pub use crate::input::event::contract::{Event, EventSource};
    pub use ::core::any::Any;
    pub use ::core::result::Result::{self, Err, Ok};
    pub use mirui_schema::prop::PropertyEffectRole;
    pub use mirui_schema::widget::DefaultDirection;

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
    /// slice literal it refers to.
    pub fn read_static_slice<A: super::NativeAbi, T: super::ApiValue + PartialEq + 'static>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<&'static [T], A::Trap> {
        A::static_slice::<T>(cx, slots, base)
    }

    /// Where a runtime keeps the slices behind `&'static [T]` arguments.
    pub type StaticSliceTable<A> = for<'a, 'b> fn(
        &'a mut <A as super::NativeAbi>::Cx<'b>,
    ) -> Option<
        &'a mut crate::__alloc::vec::Vec<crate::__alloc::boxed::Box<dyn Any>>,
    >;

    /// The kept copy of a `&'static [T]` argument among those in the table
    /// `table` gives: an equal slice kept before, or a new copy kept from
    /// now on. Comparing reads the elements one at a time, so an argument
    /// equal to a kept slice allocates nothing.
    pub fn keep_static_slice<A: super::NativeAbi, T: super::ApiValue + PartialEq + 'static>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
        table: StaticSliceTable<A>,
    ) -> Result<&'static [T], A::Trap> {
        const MAX_INLINE_SLOTS: usize = 16;
        let bad = || A::trap(super::NativeTrap::BadSlot(base));
        let len = A::get_u32(slots[1])
            .ok_or_else(|| A::trap(super::NativeTrap::BadSlot(base + 1)))?
            as usize;
        let n = T::SLOTS;
        let mut next = 0;
        if n <= MAX_INLINE_SLOTS {
            loop {
                let found = table(cx).ok_or_else(bad)?[next..]
                    .iter()
                    .enumerate()
                    .find_map(|(i, kept)| {
                        kept.downcast_ref::<&'static [T]>()
                            .filter(|kept| kept.len() == len)
                            .map(|kept| (next + i, *kept))
                    });
                let Some((at, kept)) = found else {
                    break;
                };
                next = at + 1;
                let mut buf = [A::Slot::default(); MAX_INLINE_SLOTS];
                let mut equal = true;
                for (i, item) in (0u32..).zip(kept) {
                    for (k, slot) in buf[..n].iter_mut().enumerate() {
                        *slot = A::ref_read(cx, slots[0], element_slot::<A>(i, n, k)?)?;
                    }
                    if T::read::<A>(cx, &buf[..n], base)? != *item {
                        equal = false;
                        break;
                    }
                }
                if equal {
                    return Ok(kept);
                }
            }
        }
        let items = read_slice::<A, T>(cx, slots, base)?;
        if n > MAX_INLINE_SLOTS
            && let Some(kept) = table(cx).ok_or_else(bad)?.iter().find_map(|kept| {
                kept.downcast_ref::<&'static [T]>()
                    .copied()
                    .filter(|kept| **kept == *items)
            })
        {
            return Ok(kept);
        }
        let kept: &'static [T] = crate::__alloc::boxed::Box::leak(items.into_boxed_slice());
        table(cx)
            .ok_or_else(bad)?
            .push(crate::__alloc::boxed::Box::new(kept));
        Ok(kept)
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
    use crate::ui::layout::FlexDirection;
    use crate::ui::{Children, Parent, Style, Widget};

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
        apply_first: false,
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
    pub fn spawn_widget<W: Default + 'static>(
        world: &mut World,
        parent: Entity,
        direction: DefaultDirection,
        greedy_viewport: bool,
    ) -> Entity {
        let entity = world.spawn_empty();
        world.insert(entity, Widget);
        world.insert(entity, Children(alloc::vec::Vec::new()));
        let mut style = Style::default();
        style.layout.direction = match direction {
            DefaultDirection::Row => FlexDirection::Row,
            DefaultDirection::Column => FlexDirection::Column,
            DefaultDirection::Stack => FlexDirection::Stack,
        };
        if greedy_viewport {
            style.layout.grow = crate::types::Fixed::ONE;
            style.layout.min_width = crate::types::Dimension::ZERO;
            style.layout.min_height = crate::types::Dimension::ZERO;
        }
        world.insert(entity, style);
        world.insert(entity, W::default());
        world.insert(entity, Parent(parent));
        if let Some(children) = world.get_mut::<Children>(parent) {
            children.0.push(entity);
        } else {
            world.insert(parent, Children(alloc::vec![entity]));
        }
        crate::ui::attach_handlers_for(world, entity);
        entity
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

    /// The root entity a mounted compose reports: its returned entity, or
    /// the parent for a compose returning `()`.
    pub trait ComposeOutput {
        fn entity(self, parent: Entity) -> Entity;
    }

    impl ComposeOutput for Entity {
        fn entity(self, _: Entity) -> Entity {
            self
        }
    }

    impl ComposeOutput for () {
        fn entity(self, parent: Entity) -> Entity {
            parent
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
