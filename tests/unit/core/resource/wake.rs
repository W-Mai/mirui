use super::*;
use alloc::{sync::Arc, task::Wake};
use core::sync::atomic::{AtomicUsize, Ordering};

struct Parent(AtomicUsize);
impl Wake for Parent {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }
    fn wake_by_ref(self: &Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
#[expect(
    clippy::waker_clone_wake,
    reason = "Exercise the owned RawWaker callback and its reference-count release"
)]
fn wake_registration_handles_both_race_orders_and_coalesces_notifications() {
    let task = TaskWake::new();
    let parent = Arc::new(Parent(AtomicUsize::new(0)));
    let host: Waker = parent.clone().into();
    assert!(task.take_ready());
    assert!(!task.take_ready());
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            let io = task.register(&host).clone();
            io.wake_by_ref();
            io.clone().wake();
            assert_eq!(parent.0.load(Ordering::Relaxed), 1);
            assert!(task.take_ready());
            task.schedule();
            task.register(&host);
            assert_eq!(parent.0.load(Ordering::Relaxed), 2);
            assert!(task.take_ready());
            drop(task);
            io.wake();
        }),
        0
    );
}

#[cfg(feature = "std")]
#[test]
#[expect(
    clippy::waker_clone_wake,
    reason = "Exercise concurrent owned RawWaker callbacks, including clone and release"
)]
fn concurrent_completions_keep_one_owner_until_all_wakers_retire() {
    let task = TaskWake::new();
    let parent = Arc::new(Parent(AtomicUsize::new(0)));
    let host: Waker = parent.clone().into();
    assert!(task.take_ready());
    let io = task.register(&host).clone();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let io = io.clone();
            scope.spawn(move || {
                for _ in 0..1000 {
                    io.clone().wake();
                }
            });
        }
    });
    assert!(task.take_ready());
    assert_eq!(parent.0.load(Ordering::Relaxed), 1);
    drop(task);
    io.wake();
}

#[test]
fn shared_waiters_deduplicate_reject_overflow_and_survive_owner_drop() {
    let task = WakeSet::<2>::new();
    let parents: [_; 3] = core::array::from_fn(|_| Arc::new(Parent(AtomicUsize::new(0))));
    let wakers = parents.each_ref().map(|parent| Waker::from(parent.clone()));
    assert!(task.take_ready());
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..3 {
                assert!(task.register_shared(&wakers[0]).is_some());
                assert!(task.register_shared(&wakers[1]).is_some());
                assert!(task.register_shared(&wakers[2]).is_none());
                task.schedule();
                assert!(task.take_ready());
            }
            assert!(task.register_shared(&wakers[0]).is_some());
            assert!(task.register_shared(&wakers[1]).is_some());
            let io = task.waker().clone();
            drop(task);
            io.wake();
        }),
        0
    );
    assert_eq!(parents[0].0.load(Ordering::Relaxed), 4);
    assert_eq!(parents[1].0.load(Ordering::Relaxed), 4);
    assert_eq!(parents[2].0.load(Ordering::Relaxed), 0);
}

#[test]
fn shared_registration_after_completion_notifies_each_late_consumer() {
    let task = WakeSet::<2>::new();
    let parent = Arc::new(Parent(AtomicUsize::new(0)));
    let host: Waker = parent.clone().into();
    assert!(task.register_shared(&host).is_some());
    assert_eq!(parent.0.load(Ordering::Relaxed), 1);
    assert!(task.take_ready());
    assert!(task.register_shared(&host).is_some());
    task.schedule();
    assert_eq!(parent.0.load(Ordering::Relaxed), 2);
    assert!(task.register_shared(&host).is_some());
    assert_eq!(parent.0.load(Ordering::Relaxed), 3);
}

#[test]
fn shared_notification_allows_reentrant_registration() {
    struct Reentrant(WakeSet<2>, Waker);
    impl Wake for Reentrant {
        fn wake(self: Arc<Self>) {
            self.0.take_ready();
            assert!(self.0.register_shared(&self.1).is_some());
        }
    }
    let parent = Arc::new(Parent(AtomicUsize::new(0)));
    let shared = Arc::new(Reentrant(WakeSet::new(), parent.clone().into()));
    let host: Waker = shared.clone().into();
    shared.0.take_ready();
    shared.0.register_shared(&host).unwrap();
    shared.0.schedule();
    shared.0.schedule();
    assert_eq!(parent.0.load(Ordering::Relaxed), 1);
}
