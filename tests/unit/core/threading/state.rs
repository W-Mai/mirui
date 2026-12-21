use super::*;

#[test]
fn state_work_does_not_hold_metadata_and_warm_access_does_not_allocate() {
    let state = State::new(1_u32);
    let allocations = crate::test_support::tracked_allocations(|| {
        let mut lease = state.try_take().unwrap();
        assert!(state.metadata_available());
        assert!(state.try_take().is_err());
        *lease = 2;
        drop(lease);
        assert_eq!(state.try_with(|value| *value).unwrap(), 2);
    });
    assert_eq!(allocations, 0);
    #[cfg(not(feature = "sync"))]
    assert_eq!(State::<u32>::EXTRA_BYTES, 0);
}

#[cfg(feature = "std")]
#[test]
fn unwinding_restores_the_state_without_rolling_back_completed_changes() {
    let state = State::new(1_u32);
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut lease = state.try_take().unwrap();
            *lease = 2;
            panic!("external operation failed");
        }))
        .is_err()
    );
    assert_eq!(state.try_with(|value| *value).unwrap(), 2);
}

#[cfg(all(feature = "std", feature = "sync"))]
#[test]
fn bounded_waiters_deduplicate_and_wake_after_restoring_the_state() {
    use alloc::sync::{Arc, Weak};
    use alloc::task::Wake;
    use core::sync::atomic::{AtomicUsize, Ordering};

    struct Observer {
        state: Weak<State<u32>>,
        calls: AtomicUsize,
    }
    impl Wake for Observer {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            let state = self.state.upgrade().unwrap();
            assert_eq!(state.try_with(|value| *value).unwrap(), 7);
            self.calls.fetch_add(1, Ordering::Relaxed);
        }
    }

    let state = Arc::new(State::new(7));
    let observers: [_; 9] = core::array::from_fn(|_| {
        Arc::new(Observer {
            state: Arc::downgrade(&state),
            calls: AtomicUsize::new(0),
        })
    });
    let lease = state.try_take().unwrap();
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                for observer in &observers[..8] {
                    let waker = Waker::from(observer.clone());
                    let mut cx = Context::from_waker(&waker);
                    assert!(state.poll_take(&mut cx).is_pending());
                    assert!(state.poll_take(&mut cx).is_pending());
                }
                let waker = Waker::from(observers[8].clone());
                let mut cx = Context::from_waker(&waker);
                assert!(matches!(
                    state.poll_take(&mut cx),
                    Poll::Ready(Err(AccessError::Capacity))
                ));
            })
            .join()
            .unwrap();
    });
    drop(lease);
    for observer in &observers[..8] {
        assert_eq!(observer.calls.load(Ordering::Relaxed), 1);
    }
    assert_eq!(observers[8].calls.load(Ordering::Relaxed), 0);
}
