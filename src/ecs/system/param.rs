use crate::ecs::resource::{ResourceMut, ResourceRef};
use core::any::type_name;
use core::marker::PhantomData;

use crate::ecs::query::system::{
    QueryData, QueryDriver, QueryFilter, QueryMutability, QueryReadScope, SharedQueryData,
    SharedQueryDriver, SharedQueryFilter, SystemQuery,
};
use crate::ecs::world::{SystemWorldCell, World};

mod sealed {
    pub trait SystemParam {}
    pub trait SystemParamSet {}
}

pub struct Res<T>(PhantomData<fn() -> T>);
pub struct ResMut<T>(PhantomData<fn() -> T>);
pub struct OptionalRes<T>(PhantomData<fn() -> T>);

impl<T: 'static> OptionalRes<T> {
    #[doc(hidden)]
    pub fn read_for_view(world: &World) -> Option<ResourceRef<'_, T>> {
        world
            .resource::<T>()
            .map(|value| ResourceRef::new(value, world.id()))
    }
}
pub struct QueryParam<D, Q, F>(
    PhantomData<fn() -> D>,
    PhantomData<fn() -> Q>,
    PhantomData<fn() -> F>,
);

impl<D, Q, F> QueryParam<D, Q, F>
where
    D: SharedQueryDriver,
    Q: SharedQueryData,
    F: SharedQueryFilter,
{
    #[doc(hidden)]
    pub fn read_for_view<'world>(
        world: &'world World,
        scope: &'world QueryReadScope,
    ) -> SystemQuery<'world, D, Q, F> {
        SystemQuery::from_shared(world).track_reads(scope)
    }
}

/// One generated system parameter.
///
/// # Safety
///
/// Implementations must only borrow data declared by the parameter's static
/// access metadata. Returned values may not expose structural World mutation.
pub unsafe trait SystemParam: sealed::SystemParam {
    type Item<'world>;

    /// Return the conservative component-change budget needed before this
    /// parameter is fetched. Most parameter kinds produce no changes.
    ///
    /// # Safety
    ///
    /// The complete system metadata must have been validated and `cell` must
    /// own the running system's exclusive World window.
    unsafe fn pending_changes<'world>(_cell: &SystemWorldCell<'world>) -> usize {
        0
    }

    /// # Safety
    ///
    /// The complete system metadata must have been validated before any parameter is fetched, and it must describe every access performed here. The aggregate change budget must already be reserved for this window.
    unsafe fn fetch<'world>(
        cell: &SystemWorldCell<'world>,
        system_name: &'static str,
    ) -> Self::Item<'world>;
}

impl<T> sealed::SystemParam for Res<T> {}

unsafe impl<T: 'static> SystemParam for Res<T> {
    type Item<'world> = ResourceRef<'world, T>;

    unsafe fn fetch<'world>(
        cell: &SystemWorldCell<'world>,
        system_name: &'static str,
    ) -> Self::Item<'world> {
        // SAFETY: delegated from SystemParam::fetch.
        let value = unsafe { cell.resource::<T>() }.unwrap_or_else(|| {
            panic!(
                "callback `{system_name}` requires resource `{}`",
                type_name::<T>()
            )
        });
        ResourceRef::new(value, cell.owner())
    }
}

impl<T> sealed::SystemParam for ResMut<T> {}

unsafe impl<T: 'static> SystemParam for ResMut<T> {
    type Item<'world> = ResourceMut<'world, T>;

    unsafe fn fetch<'world>(
        cell: &SystemWorldCell<'world>,
        system_name: &'static str,
    ) -> Self::Item<'world> {
        // SAFETY: delegated from SystemParam::fetch.
        let value = unsafe { cell.resource_mut::<T>() }.unwrap_or_else(|| {
            panic!(
                "callback `{system_name}` requires resource `{}`",
                type_name::<T>()
            )
        });
        ResourceMut::new(value, cell.owner())
    }
}

impl<T> sealed::SystemParam for OptionalRes<T> {}

unsafe impl<T: 'static> SystemParam for OptionalRes<T> {
    type Item<'world> = Option<ResourceRef<'world, T>>;

    unsafe fn fetch<'world>(
        cell: &SystemWorldCell<'world>,
        _system_name: &'static str,
    ) -> Self::Item<'world> {
        // SAFETY: delegated from SystemParam::fetch.
        unsafe { cell.resource::<T>() }.map(|value| ResourceRef::new(value, cell.owner()))
    }
}

impl<D, Q, F> sealed::SystemParam for QueryParam<D, Q, F> {}

unsafe impl<D, Q, F> SystemParam for QueryParam<D, Q, F>
where
    D: QueryDriver,
    Q: QueryData,
    F: QueryFilter,
{
    type Item<'world> = SystemQuery<'world, D, Q, F>;

    unsafe fn pending_changes<'world>(cell: &SystemWorldCell<'world>) -> usize {
        if !Q::Mutability::WRITES {
            return 0;
        }
        // SAFETY: the aggregate access plan was validated before preflight.
        let driver = unsafe { D::init(cell) };
        // SAFETY: the same validated World window brands both states.
        unsafe { Q::pending_changes(cell, D::len(&driver)) }
    }

    unsafe fn fetch<'world>(
        cell: &SystemWorldCell<'world>,
        _system_name: &'static str,
    ) -> Self::Item<'world> {
        // SAFETY: delegated from SystemParam::fetch for the complete parameter
        // set, not merely this individual query.
        unsafe { SystemQuery::from_reserved(cell, D::init(cell)) }
    }
}

/// Complete generated parameter set for one system callback.
///
/// # Safety
///
/// Implementations must fetch every parameter exactly once from the same
/// `SystemWorldCell` and preserve source order.
pub unsafe trait SystemParamSet: sealed::SystemParamSet {
    type Item<'world>;

    /// # Safety
    ///
    /// The System descriptor must have validated the complete access metadata.
    unsafe fn pending_changes<'world>(cell: &SystemWorldCell<'world>) -> usize;

    /// # Safety
    ///
    /// The System descriptor must have validated the complete access metadata and reserved the aggregate change budget before this method is called.
    unsafe fn fetch<'world>(
        cell: &SystemWorldCell<'world>,
        system_name: &'static str,
    ) -> Self::Item<'world>;
}

impl sealed::SystemParamSet for () {}

unsafe impl SystemParamSet for () {
    type Item<'world> = ();

    unsafe fn pending_changes<'world>(_cell: &SystemWorldCell<'world>) -> usize {
        0
    }

    unsafe fn fetch<'world>(
        _cell: &SystemWorldCell<'world>,
        _system_name: &'static str,
    ) -> Self::Item<'world> {
    }
}

macro_rules! impl_system_param_set {
    ($(($param:ident, $index:tt)),+ $(,)?) => {
        impl<$($param: SystemParam),+> sealed::SystemParamSet for ($($param,)+) {}

        unsafe impl<$($param: SystemParam),+> SystemParamSet for ($($param,)+) {
            type Item<'world> = ($($param::Item<'world>,)+);

            unsafe fn pending_changes<'world>(cell: &SystemWorldCell<'world>) -> usize {
                let mut pending = 0usize;
                $(
                    pending = pending.checked_add(unsafe {
                        $param::pending_changes(cell)
                    }).expect("component change budget overflow");
                )+
                pending
            }

            unsafe fn fetch<'world>(
                cell: &SystemWorldCell<'world>,
                system_name: &'static str,
            ) -> Self::Item<'world> {
                // SAFETY: the caller validated metadata and reserved the aggregate
                // change budget before fetching fields. Tuple fields preserve source
                // order and each parameter is initialized exactly once.
                ($(unsafe { $param::fetch(cell, system_name) },)+)
            }
        }
    };
}

impl_system_param_set!((A, 0));
impl_system_param_set!((A, 0), (B, 1));
impl_system_param_set!((A, 0), (B, 1), (C, 2));
impl_system_param_set!((A, 0), (B, 1), (C, 2), (D, 3));
impl_system_param_set!((A, 0), (B, 1), (C, 2), (D, 3), (E, 4));
impl_system_param_set!((A, 0), (B, 1), (C, 2), (D, 3), (E, 4), (F, 5));
impl_system_param_set!((A, 0), (B, 1), (C, 2), (D, 3), (E, 4), (F, 5), (G, 6));
impl_system_param_set!(
    (A, 0),
    (B, 1),
    (C, 2),
    (D, 3),
    (E, 4),
    (F, 5),
    (G, 6),
    (H, 7)
);

/// Build every generated parameter from one exclusive World window.
///
/// # Safety
///
/// `P` must exactly match metadata already validated for the running System.
pub unsafe fn fetch_system_params<'world, P: SystemParamSet>(
    world: &'world mut World,
    system_name: &'static str,
) -> P::Item<'world> {
    let cell = SystemWorldCell::new(world);
    // SAFETY: delegated from this function's caller. No parameter has been
    // fetched from this exclusive window yet.
    unsafe { reserve_param_budget::<P>(&cell) };
    // SAFETY: delegated from this function's caller.
    unsafe { P::fetch(&cell, system_name) }
}

/// Reserve the aggregate component-change budget without borrowing parameters.
///
/// # Safety
///
/// `P` must match a validated, immutable callback access plan.
pub(crate) unsafe fn reserve_system_params<P: SystemParamSet>(world: &mut World) {
    let cell = SystemWorldCell::new(world);
    // SAFETY: the caller validated the plan; no parameters have been fetched.
    unsafe { reserve_param_budget::<P>(&cell) };
}

unsafe fn reserve_param_budget<P: SystemParamSet>(cell: &SystemWorldCell<'_>) {
    // SAFETY: the caller validated the plan and has not fetched parameters.
    let pending = unsafe { P::pending_changes(cell) };
    // SAFETY: no parameter has been fetched from this exclusive window.
    unsafe { cell.reserve_component_change_records(pending) };
}

#[cfg(test)]
#[path = "../../../tests/unit/ecs/system/param.rs"]
mod tests;
