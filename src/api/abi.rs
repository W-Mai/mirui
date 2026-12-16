use alloc::rc::Rc;
use alloc::string::String;
use core::any::Any;

use mirui_schema::api::TyRef;

use crate::__macro_support::DeferredCommands;
use crate::ecs::{Entity, World};
use crate::types::{Color, Fixed};

/// Trap reasons raised by generated thunks and slot codecs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeTrap {
    /// Argument slot `index` does not hold the needed value kind.
    BadSlot(usize),
    /// Argument or result slot count differs from the signature.
    SlotCount {
        expected: usize,
        got: usize,
    },
    MissingResource,
    /// Host storage for the call could not be reserved.
    HeapBudget,
    /// The widget id is already bound to another entity.
    DuplicateWidgetId,
    MissingComponent,
    InvalidHandle,
    OutOfBounds,
    DivideByZero,
    /// Signed `MIN / -1` or another result outside the value range.
    Overflow,
    Unwrap,
    Native(u16),
    /// The VM cannot carry out this call, such as a handler on an event whose
    /// route or options a handler cannot be installed for.
    Unsupported,
}

/// A handler the VM supplies for an event binding: it runs the bound
/// callback for the event being dispatched to `target`, staging commands in
/// `commands` when the callback has a capacity. It returns whether the
/// callback consumed the event, which a consumable route turns into its
/// [`BubbleControl`](crate::input::event::BubbleControl) as a native `bool`
/// result would; other routes ignore it.
#[doc(hidden)]
#[derive(Clone)]
pub struct EventHandler {
    pub name: &'static str,
    pub capacity: Option<crate::ecs::CommandCapacity>,
    #[allow(clippy::type_complexity)]
    pub run:
        alloc::rc::Rc<dyn Fn(&mut World, Entity, &dyn Any, Option<DeferredCommands<'_>>) -> bool>,
    /// Handler for `WidgetConstruction` events (`CreateCell`, etc.), returning
    /// the newly constructed child entity.
    #[allow(clippy::type_complexity)]
    pub construct: Option<alloc::rc::Rc<dyn Fn(&mut World, Entity, &dyn Any) -> Option<Entity>>>,
}

/// A read-only projection from a native handle. The generated implementation
/// keeps the receiver type and method together without a captured closure.
#[doc(hidden)]
pub trait SliceSource: 'static {
    type Owner: 'static;
    type Item: ApiValue + Clone;
    fn items(owner: &Self::Owner) -> &[Self::Item];
}

/// Concrete slot, context and trap types supplied by a VM.
///
/// Generated thunks are generic over this trait so that a crate below the
/// VM (such as `mirui` itself) can describe and bind its API.
pub trait NativeAbi: Sized + 'static {
    type Cx<'w>;
    type Slot: Copy + Default + PartialEq;
    type Trap;

    fn trap(trap: NativeTrap) -> Self::Trap;

    fn put_bool(value: bool) -> Self::Slot;
    fn get_bool(slot: Self::Slot) -> Option<bool>;
    fn put_i32(value: i32) -> Self::Slot;
    fn get_i32(slot: Self::Slot) -> Option<i32>;
    fn put_u32(value: u32) -> Self::Slot;
    fn get_u32(slot: Self::Slot) -> Option<u32>;
    /// One half of a two-slot `i64`, `u64` or `f64`, low half first.
    fn put_word(bits: u32) -> Self::Slot;
    fn get_word(slot: Self::Slot) -> Option<u32>;
    fn put_f32(value: f32) -> Self::Slot;
    fn get_f32(slot: Self::Slot) -> Option<f32>;
    fn put_char(value: char) -> Self::Slot;
    fn get_char(slot: Self::Slot) -> Option<char>;
    fn put_fixed(value: Fixed) -> Self::Slot;
    fn get_fixed(slot: Self::Slot) -> Option<Fixed>;
    fn put_color(value: Color) -> Self::Slot;
    fn get_color(slot: Self::Slot) -> Option<Color>;
    fn put_entity(value: Entity) -> Self::Slot;

    /// Return a freshly allocated widget to its caller. A module host may mark
    /// ownership here, before subsequent construction steps query its data.
    fn put_new_widget(_cx: &mut Self::Cx<'_>, value: Entity) -> Result<Self::Slot, Self::Trap> {
        Ok(Self::put_entity(value))
    }

    fn get_entity(slot: Self::Slot) -> Option<Entity>;
    /// A slot's bits, kept by native code that holds an erased value
    /// ([`crate::api::DynValue`]) without looking inside.
    fn get_raw(slot: Self::Slot) -> u64;
    /// The slot [`Self::get_raw`] read.
    fn put_raw(bits: u64) -> Self::Slot;

    fn get_str<'c>(cx: &'c mut Self::Cx<'_>, slot: Self::Slot) -> Result<&'c str, Self::Trap>;
    fn put_str(cx: &mut Self::Cx<'_>, value: &str) -> Result<Self::Slot, Self::Trap>;
    /// A copy of the text a string slot refers to, for a `&str` argument:
    /// the call may need the context while it holds the text. A VM copies
    /// it into a buffer it reuses, given back with [`Self::recycle_str`],
    /// so that a call made every frame allocates nothing.
    fn lend_str(cx: &mut Self::Cx<'_>, slot: Self::Slot) -> Result<String, Self::Trap> {
        Self::get_str(cx, slot).map(String::from)
    }
    /// Give back a buffer from [`Self::lend_str`] after the call.
    fn recycle_str(_cx: &mut Self::Cx<'_>, _buf: String) {}
    /// The text of a string slot for a `&'static str` argument: a string
    /// literal of the calling code, which lives as long as the program, or
    /// a static string that came out of native code into that very slot. A
    /// slot holding any other string fails with `BadSlot(index)`.
    fn get_static_str(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        index: usize,
    ) -> Result<&'static str, Self::Trap> {
        Self::try_static_str(cx, slot).ok_or_else(|| Self::trap(NativeTrap::BadSlot(index)))
    }
    /// The text of a string slot when it already holds a native `&'static str`
    /// that crossed out through [`Self::put_static_str`], without promoting or
    /// leaking module string literals; `None` for any other string.
    fn try_static_str(_cx: &mut Self::Cx<'_>, _slot: Self::Slot) -> Option<&'static str> {
        None
    }
    /// A `&'static [T]` argument, its reference and length slots: a slice
    /// constant of the calling code, as the copy of it kept for the life of
    /// the program. Each constant crosses as the same copy every time, and
    /// constants with equal elements share one. Any other slice fails with
    /// `BadSlot`, as does every slice where the runtime keeps no copies.
    fn static_slice<T: ApiValue + PartialEq + Send + Sync + 'static>(
        _cx: &mut Self::Cx<'_>,
        _slots: &[Self::Slot],
        base: usize,
    ) -> Result<&'static [T], Self::Trap> {
        Err(Self::trap(NativeTrap::BadSlot(base)))
    }
    /// The reference and length slots of the slice constant of the calling
    /// code that `slice` was kept for when it crossed as a `&'static [T]`
    /// argument, so a `Cow::Borrowed` result crosses back as that constant;
    /// `None` for a slice that did not come from one.
    fn put_static_slice<T: 'static>(
        _cx: &mut Self::Cx<'_>,
        _slice: &'static [T],
    ) -> Option<[Self::Slot; 2]> {
        None
    }
    /// The elements of a `Vec<T>` argument, the calling code's vector the
    /// slot names, copied out. Fails with `BadSlot` where the runtime has
    /// no vectors.
    fn get_vec<T: ApiValue>(
        _cx: &mut Self::Cx<'_>,
        _slot: Self::Slot,
        base: usize,
    ) -> Result<alloc::vec::Vec<T>, Self::Trap> {
        Err(Self::trap(NativeTrap::BadSlot(base)))
    }
    /// A slot naming a new vector of the calling code holding `items`, for
    /// a `Vec<T>` result. Fails with `Unsupported` where the runtime has no
    /// vectors.
    fn put_vec<T: ApiValue>(
        _cx: &mut Self::Cx<'_>,
        _items: alloc::vec::Vec<T>,
    ) -> Result<Self::Slot, Self::Trap> {
        Err(Self::trap(NativeTrap::Unsupported))
    }
    /// Store `value` in runtime-managed storage and return a `&T` reference
    /// slot pointing to it, for native methods returning `&T` or `Result<&T, E>`.
    /// Fails with `Unsupported` where the runtime does not allocate return
    /// references.
    fn put_ref<T: ApiValue>(_cx: &mut Self::Cx<'_>, _value: T) -> Result<Self::Slot, Self::Trap> {
        Err(Self::trap(NativeTrap::Unsupported))
    }
    /// Borrow the elements of a native receiver for the current call scope.
    fn borrow_slice<S: SliceSource>(
        _cx: &mut Self::Cx<'_>,
        _owner: Self::Slot,
    ) -> Result<[Self::Slot; 2], Self::Trap> {
        Err(Self::trap(NativeTrap::Unsupported))
    }
    /// Store a shared `Rc<T>` opaque handle in runtime-managed borrow storage
    /// and return a `&T` reference slot pointing to it without cloning `T` or
    /// allocating a fresh `Rc`.
    fn put_shared_ref<T: 'static>(
        _cx: &mut Self::Cx<'_>,
        _value: alloc::rc::Rc<T>,
    ) -> Result<Self::Slot, Self::Trap> {
        Err(Self::trap(NativeTrap::Unsupported))
    }
    /// A string slot for a `&'static str` result, which crosses back as a
    /// `&'static str` argument.
    fn put_static_str(
        cx: &mut Self::Cx<'_>,
        value: &'static str,
    ) -> Result<Self::Slot, Self::Trap> {
        Self::put_str(cx, value)
    }
    /// Clone the native object an opaque handle slot refers to.
    fn get_handle<T: Clone + 'static>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
    ) -> Result<T, Self::Trap>;
    /// Store a native object and return its opaque handle slot.
    fn put_handle<T: 'static>(cx: &mut Self::Cx<'_>, value: T) -> Result<Self::Slot, Self::Trap>;
    /// [`Self::put_handle`] for an object built only from a constant the
    /// runtime keeps for the life of the program, such as a path borrowing
    /// a kept slice constant: `key` names that constant (its address and
    /// length). The runtime may keep one object per key and type and hand
    /// out handles sharing it, so building it again allocates nothing, as
    /// a native constant of the type does not. The object is shared: only
    /// for types typed code never changes in place.
    fn put_kept_handle<T: 'static>(
        cx: &mut Self::Cx<'_>,
        key: (usize, usize),
        make: impl FnOnce() -> T,
    ) -> Result<Self::Slot, Self::Trap> {
        let _ = key;
        Self::put_handle(cx, make())
    }
    /// Run `f` on a method receiver of an opaque type where it lives,
    /// without copying it: the object an opaque handle slot names, or, for
    /// an entity slot (a query row), the component `T` on that entity.
    fn with_receiver<T: 'static, R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&T) -> R,
    ) -> Result<R, Self::Trap>;
    /// [`Self::with_receiver`] for a call that also needs its context, to
    /// call a closure argument: `f` gets the receiver where it lives and a
    /// context for the rest of the call. An object in a handle is shared
    /// with the handle. A query row's component is borrowed from the World
    /// in place, so while it is, the context `f` gets reads the World and
    /// stages commands but cannot change the World directly, as a native
    /// closure cannot reach the World a query borrows.
    fn with_receiver_cx<T: 'static, R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&T, &mut Self::Cx<'_>) -> R,
    ) -> Result<R, Self::Trap> {
        let _ = (cx, slot, f);
        Err(Self::trap(NativeTrap::Unsupported))
    }
    /// Whether `slot` names a query row's component rather than an object
    /// in a handle.
    fn is_row(slot: &Self::Slot) -> bool {
        let _ = slot;
        false
    }
    /// [`Self::with_receiver_cx`] for a `&mut self` method on a query row
    /// ([`Self::is_row`]): the component is borrowed from the World in place
    /// and changed there, so while it is, the context `f` gets has no World,
    /// as a native closure cannot reach the World a query borrows mutably.
    fn with_row_mut_cx<T: 'static, R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&mut T, &mut Self::Cx<'_>) -> R,
    ) -> Result<R, Self::Trap> {
        let _ = (cx, slot, f);
        Err(Self::trap(NativeTrap::Unsupported))
    }
    /// [`Self::with_receiver`] for a `&mut self` method: the change lands
    /// in the handle or the component itself.
    fn with_receiver_mut<T: 'static, R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, Self::Trap>;
    /// Read slot `extra` past `reference`, the reference slot of a `&[T]`
    /// argument (its elements' slots in order).
    fn ref_read(
        cx: &mut Self::Cx<'_>,
        reference: Self::Slot,
        extra: u32,
    ) -> Result<Self::Slot, Self::Trap>;
    /// Write slot `extra` past the reference slot of a `&mut [T]` argument.
    fn ref_write(
        cx: &mut Self::Cx<'_>,
        reference: Self::Slot,
        extra: u32,
        value: Self::Slot,
    ) -> Result<(), Self::Trap>;
    /// Move the native object out of an opaque handle slot: a by-value
    /// argument of an `opaque(owned)` type. The handle stays allocated,
    /// empty, until it is released; using it again traps, and so does
    /// moving an object a running call still borrows.
    fn take_handle<T: 'static>(cx: &mut Self::Cx<'_>, slot: Self::Slot) -> Result<T, Self::Trap>;
    /// Share the native object an opaque handle slot names: a `&T`
    /// argument, borrowed for the call. The object stays in its handle, so
    /// other shared borrows of it (`a.m(&a)`, a closure argument reading
    /// it) succeed while an exclusive one traps, as Rust's borrows allow.
    fn share_handle<T: 'static>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
    ) -> Result<Rc<T>, Self::Trap>;

    /// Run `f` on the paint context the running call lends under the
    /// handle `slot`: the receiver of a [`PaintCtx`](crate::ui::view::PaintCtx)
    /// method. A handle the running call does not lend, kept from an
    /// earlier paint call or used outside paint, traps `InvalidHandle`.
    fn with_paint<R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&mut crate::ui::view::PaintCtx<'_>) -> R,
    ) -> Result<R, Self::Trap> {
        let _ = (cx, slot, f);
        Err(Self::trap(NativeTrap::InvalidHandle))
    }
    /// The result of [`PaintCtx::style`](crate::ui::view::PaintCtx::style)
    /// for the paint context lent under the handle `slot`: a `&Style`
    /// reference to the painted widget's style, read where it lives, valid
    /// for the rest of the paint call.
    fn paint_style(cx: &mut Self::Cx<'_>, slot: Self::Slot) -> Result<Self::Slot, Self::Trap> {
        let _ = (cx, slot);
        Err(Self::trap(NativeTrap::InvalidHandle))
    }
    /// [`Self::with_paint`] for a method that runs a closure argument on a
    /// paint context of its own, such as the scope of a clip: `f` gets the
    /// lent context and `body`, which lends the context it is given under
    /// the same handle and calls back the closure `callable` (its
    /// [`TyRef::Closure`] slots) with that handle. A trap in the closure is
    /// returned once `f` is done; `body` does nothing after one.
    fn with_paint_body<R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        callable: &[Self::Slot],
        f: impl FnOnce(
            &mut crate::ui::view::PaintCtx<'_>,
            &mut dyn FnMut(&mut crate::ui::view::PaintCtx<'_>),
        ) -> R,
    ) -> Result<R, Self::Trap> {
        let _ = (cx, slot, callable, f);
        Err(Self::trap(NativeTrap::InvalidHandle))
    }

    fn world<'c>(cx: &'c mut Self::Cx<'_>) -> Result<&'c World, Self::Trap>;
    fn world_mut<'c>(cx: &'c mut Self::Cx<'_>) -> Result<&'c mut World, Self::Trap>;
    /// The command queue of the running callback, for the length of one call.
    fn commands<'c>(cx: &'c mut Self::Cx<'_>) -> Result<DeferredCommands<'c>, Self::Trap>;
    fn entity(cx: &Self::Cx<'_>) -> Result<Entity, Self::Trap>;
    fn event<'w>(cx: &Self::Cx<'w>) -> Result<&'w dyn Any, Self::Trap>;

    /// Call back the closure argument held in `callable` (its
    /// [`TyRef::Closure`] slots) with `args`, writing its result to `out`.
    /// It runs inside the running native call; a trap in it is returned and
    /// stops the whole callback.
    fn call(
        cx: &mut Self::Cx<'_>,
        callable: &[Self::Slot],
        args: &[Self::Slot],
        out: &mut [Self::Slot],
    ) -> Result<(), Self::Trap>;

    /// The handler a binding call installs (`CallableRef::EventBind`).
    fn event_handler(cx: &mut Self::Cx<'_>) -> Result<EventHandler, Self::Trap>;

    /// Report the native type of a component (`CallableRef::ComponentQuery`),
    /// so that the VM iterates and filters on it directly.
    fn component_type(cx: &mut Self::Cx<'_>, ty: core::any::TypeId) -> Result<(), Self::Trap>;
}

/// Most argument or result slots one call of a closure argument passes.
#[doc(hidden)]
pub const CLOSURE_SLOTS: usize = 16;

/// A type usable in a described signature.
pub trait ApiType {
    const TY: TyRef;
    /// Slot width (see the module docs for the layout).
    const SLOTS: usize;
}

/// Slot codec for a type passed by value across the native call boundary.
pub trait ApiValue: ApiType + Sized {
    /// Decode from exactly [`ApiType::SLOTS`] slots; `base` is the index of
    /// `slots[0]` in the argument list, for trap reports.
    fn read<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap>;

    /// Encode into exactly [`ApiType::SLOTS`] slots.
    fn write<A: NativeAbi>(self, cx: &mut A::Cx<'_>, out: &mut [A::Slot]) -> Result<(), A::Trap>;

    /// Decode a `&T` argument or a `&self` receiver the call borrows:
    /// values decode a copy, an opaque object is shared where it lives
    /// ([`NativeAbi::share_handle`]).
    #[doc(hidden)]
    #[inline]
    fn __lend<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Lent<Self>, A::Trap> {
        Self::read::<A>(cx, slots, base).map(Lent::Value)
    }

    /// Run `f` on the receiver of a `&self` method or a field getter.
    /// Values decode a copy; an opaque object is borrowed where it lives
    /// ([`NativeAbi::with_receiver`]): in its handle, or on the entity of
    /// a query row slot.
    #[doc(hidden)]
    #[inline]
    fn __with_ref<A: NativeAbi, R>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
        f: impl FnOnce(&Self) -> R,
    ) -> Result<R, A::Trap> {
        let value = Self::read::<A>(cx, slots, base)?;
        Ok(f(&value))
    }

    /// [`Self::__with_ref`] for a call that also needs its context (a
    /// closure argument): `f` gets the receiver and the context for the
    /// rest of the call ([`NativeAbi::with_receiver_cx`]).
    #[doc(hidden)]
    #[inline]
    fn __with_ref_cx<A: NativeAbi, R>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
        f: impl FnOnce(&Self, &mut A::Cx<'_>) -> R,
    ) -> Result<R, A::Trap> {
        let value = Self::read::<A>(cx, slots, base)?;
        Ok(f(&value, cx))
    }

    /// Run `f` on the receiver of a `&mut self` method or a field setter
    /// and write the receiver's slots to `out`: a value is encoded again,
    /// an opaque object changes in place and `out` names the same object.
    #[doc(hidden)]
    #[inline]
    fn __with_mut<A: NativeAbi, R>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
        out: &mut [A::Slot],
        f: impl FnOnce(&mut Self) -> R,
    ) -> Result<R, A::Trap> {
        let mut value = Self::read::<A>(cx, slots, base)?;
        let result = f(&mut value);
        value.write::<A>(cx, out)?;
        Ok(result)
    }

    /// [`Self::__with_mut`] for a call that also needs its context, to call
    /// a closure argument. An opaque object on a query row changes in place
    /// ([`NativeAbi::with_row_mut_cx`]).
    #[doc(hidden)]
    #[inline]
    fn __with_mut_cx<A: NativeAbi, R>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
        out: &mut [A::Slot],
        f: impl FnOnce(&mut Self, &mut A::Cx<'_>) -> R,
    ) -> Result<R, A::Trap> {
        let mut value = Self::read::<A>(cx, slots, base)?;
        let result = f(&mut value, cx);
        value.write::<A>(cx, out)?;
        Ok(result)
    }
}

/// A `&T` argument decoded by [`ApiValue::__lend`]: a value's copy, or an
/// opaque object shared with its handle for the call.
#[doc(hidden)]
pub enum Lent<T> {
    Value(T),
    Shared(Rc<T>),
}

impl<T> core::ops::Deref for Lent<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        match self {
            Self::Value(value) => value,
            Self::Shared(shared) => shared,
        }
    }
}

/// Thunk generated for one callable entry.
pub type Thunk<A> = for<'w> fn(
    &mut <A as NativeAbi>::Cx<'w>,
    &[<A as NativeAbi>::Slot],
    &mut [<A as NativeAbi>::Slot],
) -> Result<(), <A as NativeAbi>::Trap>;

/// Description contributed by one annotated item, independent of the VM ABI.
pub trait NativeFragment {
    type Desc: Copy + 'static;
    const DESC: Self::Desc;
}

/// Thunks for the same fragment, specialized for the caller's slot ABI.
#[doc(hidden)]
pub trait NativeThunks<A: NativeAbi> {
    /// A component's constructor and builder methods precede its own operations.
    const PREFIX: &'static [Thunk<A>] = &[];
    const THUNKS: &'static [Thunk<A>];
}

/// Flatten the manifest in callable order once, during constant evaluation.
pub const fn join_thunks<A: NativeAbi, const N: usize>(fragments: &[&[Thunk<A>]]) -> [Thunk<A>; N] {
    fn vacant<A: NativeAbi>(
        _: &mut A::Cx<'_>,
        _: &[A::Slot],
        _: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        unreachable!()
    }
    let mut table = [vacant::<A> as Thunk<A>; N];
    let mut at = 0;
    let mut f = 0;
    while f < fragments.len() {
        let fragment = fragments[f];
        let mut i = 0;
        while i < fragment.len() {
            table[at] = fragment[i];
            at += 1;
            i += 1;
        }
        f += 1;
    }
    assert!(at == N, "native manifest and thunk table differ in length");
    table
}

/// Check slice lengths before decoding any slot. The branch at the call site
/// lets the compiler prove subsequent indexing is in bounds. Only the error
/// path needs to construct and return an ABI-specific trap.
#[doc(hidden)]
#[macro_export]
macro_rules! __mirui_native_slots {
    ($abi:ty, $args:ident => $input:expr, $out:ident => $output:expr $(,)?) => {{
        let inputs: usize = $input;
        let outputs: usize = $output;
        if $args.len() != inputs || $out.len() != outputs {
            return $crate::api::__private::slot_pair_error::<$abi>(
                inputs, $args.len(), outputs, $out.len(),
            );
        }
    }};
    ($abi:ty, $($slots:ident => $expected:expr),+ $(,)?) => {
        $({
            let expected: usize = $expected;
            let got = $slots.len();
            if got != expected {
                return $crate::api::__private::slot_count_error::<$abi>(expected, got);
            }
        })+
    };
}

#[cold]
#[inline(never)]
pub fn slot_count_error<A: NativeAbi>(expected: usize, got: usize) -> Result<(), A::Trap> {
    Err(A::trap(NativeTrap::SlotCount { expected, got }))
}

// Share the choice of which count to report across all two-slice thunks.
// The caller still checks both lengths before decoding or consuming a handle.
#[cold]
#[inline(never)]
pub fn slot_pair_error<A: NativeAbi>(
    expected_in: usize,
    actual_in: usize,
    expected_out: usize,
    actual_out: usize,
) -> Result<(), A::Trap> {
    if expected_in != actual_in {
        slot_count_error::<A>(expected_in, actual_in)
    } else {
        slot_count_error::<A>(expected_out, actual_out)
    }
}

/// Share one decoder for all derived comparisons on a type. Lend the
/// argument before borrowing the receiver, as in an ordinary method thunk.
/// Keeping the method behind a function pointer lets each operator reuse
/// both the slot checks and the cleanup of shared handles.
#[inline(never)]
pub fn compare<A: NativeAbi, T: ApiValue>(
    cx: &mut A::Cx<'_>,
    args: &[A::Slot],
    out: &mut [A::Slot],
    method: fn(&T, &T) -> bool,
) -> Result<(), A::Trap> {
    crate::api::__check_slots!(A, args => T::SLOTS * 2, out => 1);
    let other = T::__lend::<A>(cx, &args[T::SLOTS..], T::SLOTS)?;
    let result = T::__with_ref::<A, _>(cx, &args[..T::SLOTS], 0, |this| method(this, &other))?;
    out[0] = A::put_bool(result);
    Ok(())
}
