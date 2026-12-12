use alloc::vec::Vec;

/// A rejected navigation path mutation. Rejection preserves the path.
#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationError {
    /// The prepared number of destinations has been reached.
    Capacity { capacity: usize },
    /// No further distinct path revisions can be represented.
    RevisionExhausted,
}

/// An observable path of pushed destinations, excluding the root page.
///
/// Register through `app.add_model(path).finish()` or store as an owned Model field. Mutations reuse the capacity prepared by [`Self::with_capacity`]; equal destinations remain distinct entries.
#[crate::model]
#[derive(Clone)]
pub struct NavigationPath<R: Clone + 'static> {
    pub(super) entries: Vec<(u64, R)>,
    capacity: usize,
    revision: u64,
}

#[crate::model]
impl<R: Clone + 'static> NavigationPath<R> {
    /// Prepare storage for at most `capacity` pushed destinations.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: Vec::with_capacity(capacity),
            capacity,
            revision: 0,
        }
    }

    /// Number of pushed destinations; the root page is not counted.
    #[observe]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the path selects its root page.
    #[observe]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Prepared limit on pushed destinations.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Revision of the last accepted structural change.
    #[observe]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Push an owned destination without growing storage or cloning its value.
    pub fn push(&mut self, route: R) -> Result<(), NavigationError> {
        if self.entries.len() == self.capacity {
            return Err(NavigationError::Capacity {
                capacity: self.capacity,
            });
        }
        self.advance_revision()?;
        self.entries.push((self.revision, route));
        Ok(())
    }

    /// Remove the last destination. An empty path is unchanged.
    pub fn pop(&mut self) -> Result<(), NavigationError> {
        if self.entries.is_empty() {
            return Ok(());
        }
        self.advance_revision()?;
        self.entries.pop();
        Ok(())
    }

    /// Return to the root page, retaining the prepared path storage.
    pub fn clear(&mut self) -> Result<(), NavigationError> {
        if self.entries.is_empty() {
            return Ok(());
        }
        self.advance_revision()?;
        self.entries.clear();
        Ok(())
    }

    #[model(local)]
    fn advance_revision(&mut self) -> Result<(), NavigationError> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(NavigationError::RevisionExhausted)?;
        Ok(())
    }
}

impl<R: Clone + 'static> NavigationPath<R> {
    /// Top pushed destination, or `None` when on the root page.
    pub fn top(&self) -> Option<R> {
        self.entries.last().map(|(_, route)| route.clone())
    }
}

impl<R: Clone + 'static> NavigationPathHandle<R> {
    /// Top pushed destination, or `None` when on the root page.
    ///
    /// Observes structural path changes via [`Self::revision`] so reactive
    /// readers update on `push`, `pop`, and `clear` without cloning route
    /// payloads during mutations.
    pub fn top(&self) -> Option<R> {
        let _ = self.revision();
        crate::core::model::ModelHandle::read(self, NavigationPath::top)
    }
}

impl<R: Clone + 'static> NavigationPathOwned<R> {
    /// Top pushed destination, or `None` when on the root page.
    pub fn top(&self) -> Option<R> {
        crate::core::model::OwnedModel::read(self, NavigationPath::top)
    }
}

mod native_api {
    use super::{NavigationError, NavigationPath, NavigationPathHandle};
    use crate::api::{
        self, ApiType, ApiValue, Caps, DynValue, FnDesc, ModelDesc, NativeAbi, NativeFragment,
        NativeTrap, ParamDesc, ParamKind, Receiver, Thunk, TyRef, TypeParamDesc, TypePath,
    };
    use crate::core::model::{Model, ModelHandle, ModelRegistration};

    type ErasedRoute = DynValue<0>;
    type ErasedPath = NavigationPath<ErasedRoute>;
    type ErasedHandle = NavigationPathHandle<ErasedRoute>;

    const ROUTE_PARAMS: &[TypeParamDesc] = &[TypeParamDesc {
        name: "R",
        kind: ParamKind::Value {
            eq: false,
            ord: false,
        },
    }];

    const PATH_TY: TyRef = TyRef::Named(TypePath {
        namespace: "mirui",
        name: "NavigationPath",
        args: &[TyRef::Param(0)],
    });

    const OPT_ROUTE_TY: TyRef = TyRef::Option(&TyRef::Param(0));
    const NAV_ERR_TY: TyRef = <NavigationError as ApiType>::TY;
    const NAV_RESULT_TY: TyRef = TyRef::Result(&TyRef::Unit, &NAV_ERR_TY);

    impl ApiType for ErasedHandle {
        const TY: TyRef = PATH_TY;
        const SLOTS: usize = 1;
    }

    impl ApiValue for ErasedHandle {
        fn read<A: NativeAbi>(
            cx: &mut A::Cx<'_>,
            slots: &[A::Slot],
            _base: usize,
        ) -> Result<Self, A::Trap> {
            A::get_handle::<Self>(cx, slots[0])
        }

        fn write<A: NativeAbi>(
            self,
            cx: &mut A::Cx<'_>,
            out: &mut [A::Slot],
        ) -> Result<(), A::Trap> {
            out[0] = A::put_handle::<Self>(cx, self)?;
            Ok(())
        }
    }

    const fn method_desc(
        name: &'static str,
        receiver: Receiver,
        params: &'static [ParamDesc],
        ret: TyRef,
        caps: Caps,
    ) -> FnDesc {
        FnDesc {
            name,
            receiver,
            params,
            ret,
            caps,
            is_const: false,
            erased: ROUTE_PARAMS,
        }
    }

    const CAP_PARAMS: &[ParamDesc] = &[ParamDesc {
        name: "capacity",
        ty: TyRef::Usize,
    }];
    const PUSH_PARAMS: &[ParamDesc] = &[ParamDesc {
        name: "route",
        ty: TyRef::Param(0),
    }];

    const READ_WRITE: Caps = Caps::READ_WORLD.union(Caps::WRITE_WORLD);

    const METHODS: &[FnDesc] = &[
        method_desc("len", Receiver::Ref, &[], TyRef::Usize, Caps::READ_WORLD),
        method_desc(
            "is_empty",
            Receiver::Ref,
            &[],
            TyRef::Bool,
            Caps::READ_WORLD,
        ),
        method_desc(
            "capacity",
            Receiver::Ref,
            &[],
            TyRef::Usize,
            Caps::READ_WORLD,
        ),
        method_desc("revision", Receiver::Ref, &[], TyRef::U64, Caps::READ_WORLD),
        method_desc("top", Receiver::Ref, &[], OPT_ROUTE_TY, Caps::READ_WORLD),
        method_desc(
            "push",
            Receiver::RefMut,
            PUSH_PARAMS,
            NAV_RESULT_TY,
            READ_WRITE,
        ),
        method_desc("pop", Receiver::RefMut, &[], NAV_RESULT_TY, READ_WRITE),
        method_desc("clear", Receiver::RefMut, &[], NAV_RESULT_TY, READ_WRITE),
    ];

    const CONSTRUCTORS: &[FnDesc] = &[method_desc(
        "with_capacity",
        Receiver::None,
        CAP_PARAMS,
        PATH_TY,
        Caps::PURE,
    )];

    const PREPARED: &[FnDesc] = &[
        method_desc("len", Receiver::Ref, &[], TyRef::Usize, Caps::PURE),
        method_desc("is_empty", Receiver::Ref, &[], TyRef::Bool, Caps::PURE),
        method_desc("capacity", Receiver::Ref, &[], TyRef::Usize, Caps::PURE),
        method_desc("revision", Receiver::Ref, &[], TyRef::U64, Caps::PURE),
        method_desc("top", Receiver::Ref, &[], OPT_ROUTE_TY, Caps::PURE),
        method_desc(
            "push",
            Receiver::RefMut,
            PUSH_PARAMS,
            NAV_RESULT_TY,
            Caps::PURE,
        ),
        method_desc("pop", Receiver::RefMut, &[], NAV_RESULT_TY, Caps::PURE),
        method_desc("clear", Receiver::RefMut, &[], NAV_RESULT_TY, Caps::PURE),
    ];

    fn read_handle<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        slot: A::Slot,
        write: bool,
    ) -> Result<ErasedHandle, A::Trap> {
        let handle = A::get_handle::<ErasedHandle>(cx, slot)?;
        if !ModelHandle::ready(&handle, write) {
            return Err(A::trap(NativeTrap::InvalidHandle));
        }
        Ok(handle)
    }

    fn handle_len<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<usize as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], false)?;
        handle.len().write::<A>(cx, out)
    }

    fn handle_is_empty<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<bool as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], false)?;
        handle.is_empty().write::<A>(cx, out)
    }

    fn handle_capacity<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<usize as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], false)?;
        handle.capacity().write::<A>(cx, out)
    }

    fn handle_revision<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<u64 as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], false)?;
        handle.revision().write::<A>(cx, out)
    }

    fn handle_top<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<Option<ErasedRoute> as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], false)?;
        handle.top().write::<A>(cx, out)
    }

    fn handle_push<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1 + <ErasedRoute as ApiType>::SLOTS, args.len())?;
        api::__check_slots::<A>(<Result<(), NavigationError> as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], true)?;
        let route = <ErasedRoute as ApiValue>::read::<A>(cx, &args[1..], 1)?;
        handle.push(route).write::<A>(cx, out)
    }

    fn handle_pop<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<Result<(), NavigationError> as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], true)?;
        handle.pop().write::<A>(cx, out)
    }

    fn handle_clear<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<Result<(), NavigationError> as ApiType>::SLOTS, out.len())?;
        let handle = read_handle::<A>(cx, args[0], true)?;
        handle.clear().write::<A>(cx, out)
    }

    fn ctor_with_capacity<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(<usize as ApiType>::SLOTS, args.len())?;
        api::__check_slots::<A>(1, out.len())?;
        let capacity = <usize as ApiValue>::read::<A>(cx, args, 0)?;
        out[0] = A::put_handle::<ErasedPath>(cx, ErasedPath::with_capacity(capacity))?;
        Ok(())
    }

    fn prepared_len<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<usize as ApiType>::SLOTS, out.len())?;
        let path = A::get_handle::<ErasedPath>(cx, args[0])?;
        path.len().write::<A>(cx, out)
    }

    fn prepared_is_empty<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<bool as ApiType>::SLOTS, out.len())?;
        let path = A::get_handle::<ErasedPath>(cx, args[0])?;
        path.is_empty().write::<A>(cx, out)
    }

    fn prepared_capacity<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<usize as ApiType>::SLOTS, out.len())?;
        let path = A::get_handle::<ErasedPath>(cx, args[0])?;
        path.capacity().write::<A>(cx, out)
    }

    fn prepared_revision<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<u64 as ApiType>::SLOTS, out.len())?;
        let path = A::get_handle::<ErasedPath>(cx, args[0])?;
        path.revision().write::<A>(cx, out)
    }

    fn prepared_top<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(<Option<ErasedRoute> as ApiType>::SLOTS, out.len())?;
        let path = A::get_handle::<ErasedPath>(cx, args[0])?;
        path.top().write::<A>(cx, out)
    }

    fn prepared_push<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1 + <ErasedRoute as ApiType>::SLOTS, args.len())?;
        api::__check_slots::<A>(
            1 + <Result<(), NavigationError> as ApiType>::SLOTS,
            out.len(),
        )?;
        let mut path = A::get_handle::<ErasedPath>(cx, args[0])?;
        let route = <ErasedRoute as ApiValue>::read::<A>(cx, &args[1..], 1)?;
        let result = path.push(route);
        out[0] = A::put_handle::<ErasedPath>(cx, path)?;
        result.write::<A>(cx, &mut out[1..])
    }

    fn prepared_pop<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(
            1 + <Result<(), NavigationError> as ApiType>::SLOTS,
            out.len(),
        )?;
        let mut path = A::get_handle::<ErasedPath>(cx, args[0])?;
        let result = path.pop();
        out[0] = A::put_handle::<ErasedPath>(cx, path)?;
        result.write::<A>(cx, &mut out[1..])
    }

    fn prepared_clear<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(
            1 + <Result<(), NavigationError> as ApiType>::SLOTS,
            out.len(),
        )?;
        let mut path = A::get_handle::<ErasedPath>(cx, args[0])?;
        let result = path.clear();
        out[0] = A::put_handle::<ErasedPath>(cx, path)?;
        result.write::<A>(cx, &mut out[1..])
    }

    fn adopt<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        api::__check_slots::<A>(1, args.len())?;
        api::__check_slots::<A>(1, out.len())?;
        let path = A::get_handle::<ErasedPath>(cx, args[0])?;
        let handle =
            <<ErasedPath as Model>::Persistence as ModelRegistration<ErasedPath>>::register(
                A::world_mut(cx)?,
                path,
                None,
            );
        handle.write::<A>(cx, out)
    }

    #[doc(hidden)]
    #[allow(non_camel_case_types)]
    pub struct __native_model_NavigationPath;

    impl NativeFragment for __native_model_NavigationPath {
        type Desc = ModelDesc;
        const DESC: ModelDesc = ModelDesc {
            name: "NavigationPath",
            generics: ROUTE_PARAMS,
            fields: &[],
            methods: &[],
            constructors: &[],
            prepared: &[],
        };
    }

    impl<A: NativeAbi> crate::api::__private::NativeThunks<A> for __native_model_NavigationPath {
        const THUNKS: &'static [Thunk<A>] = &[];
    }

    #[doc(hidden)]
    #[allow(non_camel_case_types)]
    pub struct __native_model_methods_NavigationPath;

    impl NativeFragment for __native_model_methods_NavigationPath {
        type Desc = api::__private::ModelImplDesc;
        const DESC: api::__private::ModelImplDesc = api::__private::ModelImplDesc {
            methods: METHODS,
            constructors: CONSTRUCTORS,
            prepared: PREPARED,
        };
    }

    impl<A: NativeAbi> crate::api::__private::NativeThunks<A>
        for __native_model_methods_NavigationPath
    {
        const THUNKS: &'static [Thunk<A>] = &[
            handle_len::<A>,
            handle_is_empty::<A>,
            handle_capacity::<A>,
            handle_revision::<A>,
            handle_top::<A>,
            handle_push::<A>,
            handle_pop::<A>,
            handle_clear::<A>,
            ctor_with_capacity::<A>,
            prepared_len::<A>,
            prepared_is_empty::<A>,
            prepared_capacity::<A>,
            prepared_revision::<A>,
            prepared_top::<A>,
            prepared_push::<A>,
            prepared_pop::<A>,
            prepared_clear::<A>,
            adopt::<A>,
        ];
    }
}

#[doc(hidden)]
pub use native_api::{__native_model_NavigationPath, __native_model_methods_NavigationPath};

#[cfg(test)]
mod tests;
