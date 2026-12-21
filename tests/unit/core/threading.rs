use super::*;

#[test]
fn shared_bounds_reject_local_owners_and_nontransferable_operations() {
    trait AmbiguousShare<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousShare<()> for T {}
    struct SharedBound;
    impl<T: Share + ?Sized> AmbiguousShare<SharedBound> for T {}
    let _ = <alloc::rc::Rc<()> as AmbiguousShare<_>>::check;
    let _ = <core::cell::Cell<u32> as AmbiguousShare<_>>::check;

    trait AmbiguousTransfer<A> {
        fn check() {}
    }
    impl<T: ?Sized> AmbiguousTransfer<()> for T {}
    struct TransferBound;
    impl<T: Transfer + ?Sized> AmbiguousTransfer<TransferBound> for T {}
    let _ = <core::future::Ready<alloc::rc::Rc<()>> as AmbiguousTransfer<_>>::check;
    let _ = <state::Lease<'_, u32> as AmbiguousTransfer<_>>::check;
}
