use super::*;
use crate::test_support::source_cells::{Cell, Rc, RefCell};
use core::{
    future::{Future, Ready},
    pin::Pin,
};

#[derive(Default)]
struct Opening {
    ready: Cell<bool>,
    polls: Cell<usize>,
    wake: RefCell<Option<Waker>>,
}
struct Open(Rc<Opening>);
impl Future for Open {
    type Output = Result<&'static [u8], AssetError>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.polls.set(self.0.polls.get() + 1);
        self.0.wake.replace(Some(cx.waker().clone()));
        if self.0.ready.get() {
            Poll::Ready(Ok(b"abcdef"))
        } else {
            Poll::Pending
        }
    }
}

fn config() -> AssetCacheConfig {
    AssetCacheConfig::new()
        .block_size(4)
        .budget(MaxSize::Count(2))
        .max_in_flight(1)
        .max_requests(1)
        .max_key_bytes(8)
        .probe_bytes(4)
}

#[test]
fn unwound_open_is_removed_before_the_session_returns_to_its_pool() {
    struct Fails;
    impl Future for Fails {
        type Output = Result<&'static [u8], AssetError>;
        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
            panic!("open failed");
        }
    }
    let mut sources = AssetSources::new(config()).unwrap();
    sources.register("files", |_| Fails).unwrap();
    let mut source = sources.open("files", "a".into()).unwrap();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            source.poll_open(&mut Context::from_waker(Waker::noop()))
        }))
        .is_err()
    );
    drop(source);
    sources.poll_pending(&mut Context::from_waker(Waker::noop()));
    assert!(sources.open("files", "b".into()).is_ok());
}

#[test]
fn pending_open_retirement_preserves_prepared_capacity_and_sleeps_until_woken() {
    let mut sources = AssetSources::new(config()).unwrap();
    let state = Rc::new(Opening::default());
    let producer = state.clone();
    sources
        .register("files", move |_| Open(producer.clone()))
        .unwrap();
    let mut source = sources.open("files", "a".into()).unwrap();
    let mut cx = Context::from_waker(Waker::noop());
    assert!(source.poll_open(&mut cx).is_pending());
    drop(source);
    sources.poll_pending(&mut cx);
    assert!(matches!(
        sources.open("files", "b".into()),
        Err(AssetError::Capacity)
    ));
    let polled = state.polls.get();
    for _ in 0..5 {
        sources.poll_pending(&mut cx);
    }
    assert_eq!(state.polls.get(), polled);
    state.ready.set(true);
    state.wake.borrow_mut().take().unwrap().wake();
    assert_eq!(
        crate::test_support::tracked_allocations(|| sources.poll_pending(&mut cx)),
        0
    );
    let mut source = sources.open("files", "b".into()).unwrap();
    assert_eq!(source.poll_open(&mut cx), Poll::Ready(Ok(())));
}

#[test]
fn nested_binary_ranges_hold_the_original_provider_until_the_last_drop() {
    use crate::core::resource::SharedBytes;
    let mut sources = AssetSources::new(config()).unwrap();
    sources
        .register("rom", |_| core::future::ready(Ok(b"abcdef".as_slice())))
        .unwrap();
    let mut source = sources.open("rom", "v1".into()).unwrap();
    assert_eq!(
        source.poll_open(&mut Context::from_waker(Waker::noop())),
        Poll::Ready(Ok(()))
    );
    let address = source.mapped().unwrap().unwrap()[2..].as_ptr();
    let mapping = SharedBytes::try_from(source).unwrap();
    assert_eq!(mapping.buffer_bytes(), 0);
    let nested = mapping.slice(1..5).unwrap().slice(1..3).unwrap();
    drop(mapping);
    assert_eq!(nested.as_ptr(), address);
    assert_eq!(nested.as_slice(), b"cd");
    assert!(nested.slice(0..usize::MAX).is_none());
    assert!(nested.slice(1..3).is_none());
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            for _ in 0..64 {
                assert_eq!(nested.slice(0..1).unwrap().as_slice(), b"c");
            }
        }),
        0
    );
    assert!(matches!(
        sources.open("rom", "v2".into()),
        Err(AssetError::Capacity)
    ));
    drop(nested);
    assert!(sources.open("rom", "v2".into()).is_ok());
}

#[test]
fn mapped_prefix_and_session_reuse_stay_bounded_without_poll_allocations() {
    let mut sources = AssetSources::new(config()).unwrap();
    fn open(_: Cow<'static, str>) -> Ready<Result<&'static [u8], AssetError>> {
        core::future::ready(Ok(b"abcdef"))
    }
    sources.register("rom", open).unwrap();
    assert_eq!(
        sources.register("rom", open),
        Err(AssetError::InvalidSource)
    );
    assert!(matches!(
        sources.open("rom", "too-long-key".into()),
        Err(AssetError::Capacity)
    ));
    let mut cx = Context::from_waker(Waker::noop());
    let allocations = crate::test_support::tracked_allocations(|| {
        for _ in 0..8 {
            let mut source = sources.open("rom", "a".into()).unwrap();
            assert_eq!(source.poll_open(&mut cx), Poll::Ready(Ok(())));
            assert_eq!(
                source.poll_prefix(5, &mut cx, &mut 8),
                Poll::Ready(Err(AssetError::Capacity))
            );
            assert_eq!(source.poll_prefix(4, &mut cx, &mut 8), Poll::Ready(Ok(())));
            assert_eq!(source.prefix(), (b"abcd".as_slice(), false));
            let mut bytes = [0; 2];
            assert_eq!(source.poll_read(4, &mut bytes, &mut cx), Poll::Ready(Ok(2)));
            assert_eq!(&bytes, b"ef");
        }
    });
    assert_eq!(allocations, 0);
}

#[cfg(all(feature = "std", feature = "sync"))]
#[test]
fn pending_source_dropped_on_worker_retires_through_the_original_prepared_slots() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<AssetSource>();

    let mut sources = AssetSources::new(config()).unwrap();
    let state = Rc::new(Opening::default());
    let producer = state.clone();
    sources
        .register("files", move |_| Open(producer.clone()))
        .unwrap();
    let mut source = sources.open("files", "a".into()).unwrap();
    let mut cx = Context::from_waker(Waker::noop());
    assert!(source.poll_open(&mut cx).is_pending());
    std::thread::spawn(move || drop(source)).join().unwrap();
    sources.poll_pending(&mut cx);
    assert!(matches!(
        sources.open("files", "b".into()),
        Err(AssetError::Capacity)
    ));
    state.ready.set(true);
    let wake = state.wake.borrow_mut().take().unwrap();
    wake.wake();
    sources.poll_pending(&mut cx);
    let mut source = sources.open("files", "b".into()).unwrap();
    assert_eq!(source.poll_open(&mut cx), Poll::Ready(Ok(())));
}

#[cfg(all(feature = "std", feature = "sync"))]
#[test]
fn stable_mapping_is_shared_directly_after_its_manager_has_exited() {
    let mut sources = AssetSources::new(config()).unwrap();
    sources
        .register("rom", |_| core::future::ready(Ok(b"mapped".as_slice())))
        .unwrap();
    let mut source = sources.open("rom", "a".into()).unwrap();
    assert_eq!(
        source.poll_open(&mut Context::from_waker(Waker::noop())),
        Poll::Ready(Ok(()))
    );
    drop(sources);
    let address = source.mapped().unwrap().unwrap().as_ptr() as usize;
    std::thread::scope(|scope| {
        for _ in 0..4 {
            let source = &source;
            scope.spawn(move || {
                let bytes = source.mapped().unwrap().unwrap();
                assert_eq!(bytes, b"mapped");
                assert_eq!(bytes.as_ptr() as usize, address);
            });
        }
    });
    let mut source = std::thread::spawn(move || {
        assert_eq!(source.mapped().unwrap().unwrap().as_ptr() as usize, address);
        source
    })
    .join()
    .unwrap();
    let mut bytes = [0; 3];
    assert_eq!(
        source.poll_read(1, &mut bytes, &mut Context::from_waker(Waker::noop())),
        Poll::Ready(Ok(3))
    );
    assert_eq!(&bytes, b"app");
}

#[cfg(all(feature = "std", feature = "sync"))]
#[test]
fn physical_completion_keeps_its_buffer_after_app_and_last_source_exit() {
    use super::super::{
        AssetBuffer, ReadComplete, ReadPosition, ReadProgress, SourceAccess, SourceConsistency,
    };
    struct Physical {
        buffer: RefCell<Option<AssetBuffer>>,
        operation_drops: Cell<usize>,
    }
    struct Reader(Rc<Physical>);
    struct Read(Rc<Physical>);
    impl Future for Read {
        type Output = ReadComplete;
        fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<ReadComplete> {
            Poll::Pending
        }
    }
    impl Drop for Read {
        fn drop(&mut self) {
            self.0.operation_drops.set(self.0.operation_drops.get() + 1);
            // Physical I/O retains its buffer independently of the cancelled poll future.
        }
    }
    impl AssetReader for Reader {
        type Read = Read;
        fn info(&self) -> SourceInfo {
            SourceInfo {
                len: Some(4),
                access: SourceAccess::Random,
                consistency: SourceConsistency::Stable,
            }
        }
        fn read(&self, _: ReadPosition, buffer: AssetBuffer) -> Read {
            assert!(self.0.buffer.replace(Some(buffer)).is_none());
            Read(self.0.clone())
        }
    }
    let physical = Rc::new(Physical {
        buffer: RefCell::new(None),
        operation_drops: Cell::new(0),
    });
    let producer = physical.clone();
    let mut sources = AssetSources::new(config()).unwrap();
    sources
        .register("files", move |_| {
            core::future::ready(Ok(Reader(producer.clone())))
        })
        .unwrap();
    let mut source = sources.open("files", "a".into()).unwrap();
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(source.poll_open(&mut cx), Poll::Ready(Ok(())));
    assert!(source.poll_read(0, &mut [0; 4], &mut cx).is_pending());
    let address = physical
        .buffer
        .borrow()
        .as_ref()
        .unwrap()
        .as_slice()
        .as_ptr() as usize;
    drop(sources);
    std::thread::spawn(move || drop(source)).join().unwrap();
    assert_eq!(physical.operation_drops.get(), 1);
    let mut buffer = physical.buffer.borrow_mut().take().unwrap();
    assert_eq!(buffer.as_slice().as_ptr() as usize, address);
    buffer.as_mut_slice().copy_from_slice(b"done");
    let complete = ReadComplete {
        buffer,
        result: Ok(ReadProgress {
            filled: 4,
            eof: true,
        }),
    };
    assert_eq!(complete.buffer.as_slice(), b"done");
    drop(complete);
}
