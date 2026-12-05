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
    fn get_entity(slot: Self::Slot) -> Option<Entity>;

    fn get_str<'c>(cx: &'c mut Self::Cx<'_>, slot: Self::Slot) -> Result<&'c str, Self::Trap>;
    fn put_str(cx: &mut Self::Cx<'_>, value: &str) -> Result<Self::Slot, Self::Trap>;
    /// Clone the native object an opaque handle slot refers to.
    fn get_handle<T: Clone + 'static>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
    ) -> Result<T, Self::Trap>;
    /// Store a native object and return its opaque handle slot.
    fn put_handle<T: 'static>(cx: &mut Self::Cx<'_>, value: T) -> Result<Self::Slot, Self::Trap>;
    /// Shared access to the opaque objects one native call borrows, while
    /// its receiver is borrowed too: handed to the call by
    /// [`Self::with_shared`] and the `with_receiver` methods.
    type Shared<'c>;
    /// The object of type `T` an opaque handle slot names, borrowed
    /// through `shared`: a `&T` argument that is read where it lives, so
    /// that two shared borrows of one object (`a.m(&a)`) both succeed.
    fn shared<'s, T: 'static>(
        shared: &'s Self::Shared<'_>,
        slot: Self::Slot,
    ) -> Result<&'s T, Self::Trap>;
    /// Run `f` with shared access to the opaque objects of the call.
    fn with_shared<R>(
        cx: &mut Self::Cx<'_>,
        f: impl FnOnce(&Self::Shared<'_>) -> R,
    ) -> Result<R, Self::Trap>;
    /// Run `f` on a method receiver of an opaque type where it lives,
    /// without copying it: the object an opaque handle slot names, or, for
    /// an entity slot (a query row), the component `T` on that entity.
    /// `f` also gets shared access to the call's other opaque arguments.
    fn with_receiver<T: 'static, R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&T, &Self::Shared<'_>) -> R,
    ) -> Result<R, Self::Trap>;
    /// [`Self::with_receiver`] for a `&mut self` method: the change lands
    /// in the handle or the component itself. A shared argument naming the
    /// receiver's own handle traps; typed code rejects that alias at
    /// compile time, as Rust does.
    fn with_receiver_mut<T: 'static, R>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        f: impl FnOnce(&mut T, &Self::Shared<'_>) -> R,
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
    /// empty, until it is released; using it again traps.
    fn take_handle<T: 'static>(cx: &mut Self::Cx<'_>, slot: Self::Slot) -> Result<T, Self::Trap>;
    /// Put an object lent by [`Self::take_handle`] back into its slot.
    fn restore_handle<T: 'static>(
        cx: &mut Self::Cx<'_>,
        slot: Self::Slot,
        value: T,
    ) -> Result<(), Self::Trap>;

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

    /// Decode a value a `&T` argument or `&self` receiver borrows, to be
    /// handed back with [`Self::give_back`] after the call. Values decode a
    /// copy; an `opaque(owned)` object is moved out of its handle and back.
    #[inline]
    fn lend<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Self, A::Trap> {
        Self::read::<A>(cx, slots, base)
    }

    /// Return a value decoded by [`Self::lend`] to the slots it came from.
    #[inline]
    fn give_back<A: NativeAbi>(
        self,
        _cx: &mut A::Cx<'_>,
        _slots: &[A::Slot],
    ) -> Result<(), A::Trap> {
        Ok(())
    }

    /// Decode a `&T` argument of a call that borrows its opaque objects
    /// where they live: a value decodes a copy, an opaque object keeps its
    /// handle slot, read through [`NativeAbi::shared`] during the call.
    #[doc(hidden)]
    #[inline]
    fn __lend<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
    ) -> Result<Lent<Self, A::Slot>, A::Trap> {
        Self::read::<A>(cx, slots, base).map(Lent::Value)
    }

    /// Run `f` on the receiver of a `&self` method or a field getter.
    /// Values decode a copy; an opaque object is borrowed where it lives
    /// ([`NativeAbi::with_receiver`]): in its handle, or on the entity of
    /// a query row slot. `f` also gets shared access to the call's
    /// [`Lent`] arguments.
    #[doc(hidden)]
    #[inline]
    fn __with_ref<A: NativeAbi, R>(
        cx: &mut A::Cx<'_>,
        slots: &[A::Slot],
        base: usize,
        f: impl FnOnce(&Self, &A::Shared<'_>) -> R,
    ) -> Result<R, A::Trap> {
        let value = Self::read::<A>(cx, slots, base)?;
        A::with_shared(cx, |shared| f(&value, shared))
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
        f: impl FnOnce(&mut Self, &A::Shared<'_>) -> R,
    ) -> Result<R, A::Trap> {
        let mut value = Self::read::<A>(cx, slots, base)?;
        let result = A::with_shared(cx, |shared| f(&mut value, shared))?;
        value.write::<A>(cx, out)?;
        Ok(result)
    }
}

/// A `&T` argument decoded by [`ApiValue::__lend`]: a value's copy, or the
/// handle slot of an opaque object borrowed during the call.
#[doc(hidden)]
pub enum Lent<T, S> {
    Value(T),
    Handle(S),
}

impl<T: 'static, S: Copy> Lent<T, S> {
    /// The borrowed argument, through the call's shared access.
    #[inline]
    pub fn get<'s, A: NativeAbi<Slot = S>>(
        &'s self,
        shared: &'s A::Shared<'_>,
    ) -> Result<&'s T, A::Trap> {
        match self {
            Self::Value(value) => Ok(value),
            Self::Handle(slot) => A::shared::<T>(shared, *slot),
        }
    }
}

/// Thunk generated for one callable entry.
pub type Thunk<A> = for<'w> fn(
    &mut <A as NativeAbi>::Cx<'w>,
    &[<A as NativeAbi>::Slot],
    &mut [<A as NativeAbi>::Slot],
) -> Result<(), <A as NativeAbi>::Trap>;

/// What one annotated item contributes to its crate's description: a
/// description entry and its thunks in callable order.
pub trait NativeFragment {
    type Desc: Copy + 'static;
    const DESC: Self::Desc;
    fn thunks<A: NativeAbi>() -> &'static [Thunk<A>];

    /// Append this fragment's thunks in callable order; a fragment that
    /// interleaves another fragment's thunks overrides this.
    fn push_thunks<A: NativeAbi>(out: &mut alloc::vec::Vec<Thunk<A>>) {
        out.extend_from_slice(Self::thunks::<A>());
    }
}

#[doc(hidden)]
pub fn check_slots<A: NativeAbi>(expected: usize, got: usize) -> Result<(), A::Trap> {
    if expected == got {
        Ok(())
    } else {
        Err(A::trap(NativeTrap::SlotCount { expected, got }))
    }
}
