use super::super::{ReadComplete, ReadProgress};
use super::*;
use crate::core::cache::MaxSize;
use crate::test_support::source_cells::{Cell, Rc, RefCell};
use core::{future::Future, marker::PhantomPinned, pin::Pin, task::Waker};

#[test]
fn unwound_provider_does_not_repoll_or_fabricate_replacement_payload() {
    struct Panics;
    impl AssetReader for Panics {
        type Read = core::future::Ready<ReadComplete>;
        fn info(&self) -> SourceInfo {
            SourceInfo {
                len: Some(4),
                access: SourceAccess::Random,
                consistency: SourceConsistency::Stable,
            }
        }
        fn read(&self, _: ReadPosition, _: AssetBuffer) -> Self::Read {
            panic!("provider failed before returning its operation");
        }
    }
    let pool = Shared::new(State::new(BlockPool::new(4, MaxSize::Count(2), 1).unwrap()));
    let mut reader = SourceRead::new(Panics, Some(pool.clone())).unwrap();
    assert!(
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            reader.poll_read(
                0,
                &mut [0; 1],
                &mut Context::from_waker(Waker::noop()),
                &mut 8,
            )
        }))
        .is_err()
    );
    assert!(reader.has_pending_read());
    assert!(
        reader
            .poll_retire(&mut Context::from_waker(Waker::noop()), &mut 8)
            .is_ready()
    );
    assert!(!reader.has_pending_read());
    let key = BlockKey {
        source: 2,
        offset: 0,
    };
    let (write, buffer) = pool.try_take().unwrap().begin(key).unwrap();
    pool.try_take().unwrap().abort(write, buffer).unwrap();
    // One prepared block remains usable; the missing one cannot be silently replaced.
    let (write, buffer) = pool.try_take().unwrap().begin(key).unwrap();
    assert!(matches!(
        pool.try_take().unwrap().begin(key),
        Err(AssetError::Capacity)
    ));
    pool.try_take().unwrap().abort(write, buffer).unwrap();
}

struct Driver {
    bytes: &'static [u8],
    ready: Cell<bool>,
    short: usize,
    calls: Cell<usize>,
    cursor: Cell<usize>,
    wake: RefCell<Option<Waker>>,
    pool: Shared<State<BlockPool>>,
}

struct Reader {
    driver: Rc<Driver>,
    info: SourceInfo,
}

struct ReadingFuture {
    driver: Rc<Driver>,
    buffer: core::cell::RefCell<Option<AssetBuffer>>,
    offset: usize,
    address: core::cell::Cell<usize>,
    _pin: PhantomPinned,
}

impl Future for ReadingFuture {
    type Output = ReadComplete;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.as_ref().get_ref();
        let address = this as *const Self as usize;
        let original = this.address.replace(address);
        assert!(
            original == 0 || original == address,
            "future moved while pinned"
        );
        assert!(
            this.driver.pool.try_with(|_| ()).is_ok(),
            "provider polled under pool borrow"
        );
        this.driver.wake.replace(Some(cx.waker().clone()));
        if !this.driver.ready.get() {
            return Poll::Pending;
        }
        let mut buffer = this.buffer.borrow_mut().take().unwrap();
        let remaining = &this.driver.bytes[this.offset..];
        let filled = remaining.len().min(buffer.len()).min(this.driver.short);
        buffer.as_mut_slice()[..filled].copy_from_slice(&remaining[..filled]);
        this.driver.cursor.set(this.offset + filled);
        Poll::Ready(ReadComplete {
            buffer,
            result: Ok(ReadProgress {
                filled,
                eof: filled == remaining.len(),
            }),
        })
    }
}

impl AssetReader for Reader {
    type Read = ReadingFuture;
    fn info(&self) -> SourceInfo {
        self.info
    }
    fn read(&self, position: ReadPosition, buffer: AssetBuffer) -> Self::Read {
        assert!(self.driver.pool.try_with(|_| ()).is_ok());
        self.driver.calls.set(self.driver.calls.get() + 1);
        let offset = match position {
            ReadPosition::At(n) => usize::try_from(n).unwrap(),
            ReadPosition::Next => self.driver.cursor.get(),
        };
        ReadingFuture {
            driver: self.driver.clone(),
            buffer: core::cell::RefCell::new(Some(buffer)),
            offset,
            address: core::cell::Cell::new(0),
            _pin: PhantomPinned,
        }
    }
}

fn setup(short: usize, known: bool, access: SourceAccess) -> (Rc<Driver>, SourceRead<Reader>) {
    let pool = Shared::new(State::new(BlockPool::new(4, MaxSize::Bytes(8), 1).unwrap()));
    let driver = Rc::new(Driver {
        bytes: b"abcdefghij",
        ready: Cell::new(false),
        short,
        calls: Cell::new(0),
        cursor: Cell::new(0),
        wake: RefCell::new(None),
        pool: pool.clone(),
    });
    let reader = Reader {
        driver: driver.clone(),
        info: SourceInfo {
            len: known.then_some(10),
            access,
            consistency: SourceConsistency::Stable,
        },
    };
    (driver, SourceRead::new(reader, Some(pool)).unwrap())
}

#[test]
fn pending_short_reads_reuse_pinned_future_and_preserve_requested_offsets() {
    let (driver, mut source) = setup(2, false, SourceAccess::Random);
    assert_eq!(source.info().len, None);
    let mut cx = Context::from_waker(Waker::noop());
    let mut dst = [0; 6];
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert!(source.poll_read(1, &mut dst, &mut cx, &mut 8).is_pending());
            assert!(source.poll_read(1, &mut dst, &mut cx, &mut 8).is_pending());
            assert_eq!(driver.calls.get(), 1);
            driver.ready.set(true);
            driver.wake.borrow_mut().take().unwrap().wake();
            assert_eq!(
                source.poll_read(1, &mut dst, &mut cx, &mut 8),
                Poll::Ready(Ok(3))
            );
            assert_eq!(&dst[..3], b"bcd");
            assert_eq!(driver.calls.get(), 2);
            assert_eq!(
                source.poll_read(2, &mut dst[..1], &mut cx, &mut 8),
                Poll::Ready(Ok(1))
            );
            assert_eq!(driver.calls.get(), 2);
            assert_eq!(
                source.poll_read(4, &mut dst, &mut cx, &mut 8),
                Poll::Ready(Ok(4))
            );
            assert_eq!(&dst[..4], b"efgh");
            assert_eq!(
                source.poll_read(8, &mut dst, &mut cx, &mut 8),
                Poll::Ready(Ok(2))
            );
            assert_eq!(&dst[..2], b"ij");
            assert_eq!(
                source.poll_read(10, &mut dst, &mut cx, &mut 8),
                Poll::Ready(Ok(0))
            );
        }),
        0
    );
}

#[test]
fn cancellation_drains_only_submitted_io_and_does_not_publish_or_continue_short_reads() {
    let (driver, mut source) = setup(1, true, SourceAccess::Random);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        source
            .poll_read(0, &mut [0; 4], &mut cx, &mut 8)
            .is_pending()
    );
    assert!(source.poll_retire(&mut cx, &mut 8).is_pending());
    assert!(
        driver
            .pool
            .try_take()
            .unwrap()
            .begin(BlockKey {
                source: 9,
                offset: 0
            })
            .is_err()
    );
    driver.ready.set(true);
    assert!(source.poll_retire(&mut cx, &mut 8).is_ready());
    assert_eq!(driver.calls.get(), 1);
    assert!(
        driver
            .pool
            .try_take()
            .unwrap()
            .acquire(source.identity, 0)
            .is_none()
    );
    let (write, bytes) = driver
        .pool
        .try_take()
        .unwrap()
        .begin(BlockKey {
            source: 9,
            offset: 0,
        })
        .unwrap();
    driver.pool.try_take().unwrap().abort(write, bytes).unwrap();
}

#[test]
fn work_quota_errors_and_sequential_access_are_explicit() {
    let (driver, mut source) = setup(1, true, SourceAccess::Sequential);
    driver.ready.set(true);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        source
            .poll_read(0, &mut [0; 4], &mut cx, &mut 2)
            .is_pending()
    );
    assert_eq!(driver.calls.get(), 2);
    assert_eq!(
        source.poll_read(0, &mut [0; 4], &mut cx, &mut 8),
        Poll::Ready(Ok(4))
    );
    assert_eq!(
        source.poll_read(8, &mut [0; 1], &mut cx, &mut 8),
        Poll::Ready(Err(AssetError::Unsupported))
    );
    assert_eq!(
        source.poll_read(u64::MAX, &mut [0; 1], &mut cx, &mut 8),
        Poll::Ready(Err(AssetError::OutOfBounds))
    );
    let (driver, mut source) = setup(0, true, SourceAccess::Random);
    driver.ready.set(true);
    assert_eq!(
        source.poll_read(0, &mut [0; 4], &mut cx, &mut 8),
        Poll::Ready(Err(AssetError::NoProgress))
    );
    assert!(source.poll_retire(&mut cx, &mut 8).is_ready());
}

#[test]
fn mapped_sources_need_neither_block_storage_nor_future_allocation() {
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            let mut source = SourceRead::new(b"mapped".as_slice(), None).unwrap();
            let mut cx = Context::from_waker(Waker::noop());
            let mut bytes = [0; 3];
            assert_eq!(
                source.poll_read(1, &mut bytes, &mut cx, &mut 8),
                Poll::Ready(Ok(3))
            );
            assert_eq!(&bytes, b"app");
            assert!(source.future.is_none());
            assert!(source.pool.is_none());
            assert_eq!(
                source.poll_read(6, &mut bytes, &mut cx, &mut 8),
                Poll::Ready(Ok(0))
            );
        }),
        0
    );
}

#[cfg(all(feature = "std", feature = "sync"))]
#[test]
fn opening_waits_for_pool_admission_without_losing_the_reader_or_future_storage() {
    use std::sync::{Arc, Barrier};
    struct Reader;
    impl AssetReader for Reader {
        type Read = core::future::Ready<ReadComplete>;
        fn info(&self) -> SourceInfo {
            SourceInfo {
                len: Some(0),
                access: SourceAccess::Random,
                consistency: SourceConsistency::Stable,
            }
        }
        fn read(&self, _: ReadPosition, buffer: AssetBuffer) -> Self::Read {
            core::future::ready(ReadComplete {
                buffer,
                result: Ok(ReadProgress {
                    filled: 0,
                    eof: true,
                }),
            })
        }
    }
    let pool = Shared::new(State::new(BlockPool::new(4, MaxSize::Count(1), 1).unwrap()));
    let acquired = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let mut reader = Some(Reader);
    let mut storage = Some(FutureSlot::new());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let lease = pool.try_take().unwrap();
            acquired.wait();
            release.wait();
            drop(lease);
        });
        acquired.wait();
        assert!(
            SourceRead::poll_new(
                &mut reader,
                Some(pool.clone()),
                &mut storage,
                &mut Context::from_waker(Waker::noop())
            )
            .is_pending()
        );
        assert!(reader.is_some());
        assert!(storage.is_some());
        release.wait();
    });
    assert!(matches!(
        SourceRead::poll_new(
            &mut reader,
            Some(pool),
            &mut storage,
            &mut Context::from_waker(Waker::noop())
        ),
        Poll::Ready(Ok(_))
    ));
    assert!(reader.is_none());
    assert!(storage.is_none());
}

#[cfg(all(feature = "std", feature = "sync"))]
#[test]
fn completed_reads_survive_pool_contention_without_repolling_and_retire_without_publication() {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    struct Reader {
        polls: Arc<AtomicUsize>,
        start: Arc<Barrier>,
        acquired: Arc<Barrier>,
    }
    struct Read {
        buffer: Option<AssetBuffer>,
        polls: Arc<AtomicUsize>,
        start: Arc<Barrier>,
        acquired: Arc<Barrier>,
    }
    impl Future for Read {
        type Output = ReadComplete;
        fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<ReadComplete> {
            assert_eq!(self.polls.fetch_add(1, Ordering::Relaxed), 0);
            self.start.wait();
            self.acquired.wait();
            let mut buffer = self.buffer.take().unwrap();
            buffer.as_mut_slice().copy_from_slice(b"read");
            Poll::Ready(ReadComplete {
                buffer,
                result: Ok(ReadProgress {
                    filled: 4,
                    eof: true,
                }),
            })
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
            Read {
                buffer: Some(buffer),
                polls: self.polls.clone(),
                start: self.start.clone(),
                acquired: self.acquired.clone(),
            }
        }
    }

    for retire in [false, true] {
        let pool = Shared::new(State::new(BlockPool::new(4, MaxSize::Count(1), 1).unwrap()));
        let start = Arc::new(Barrier::new(2));
        let acquired = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let polls = Arc::new(AtomicUsize::new(0));
        let mut source = SourceRead::new(
            Reader {
                polls: polls.clone(),
                start: start.clone(),
                acquired: acquired.clone(),
            },
            Some(pool.clone()),
        )
        .unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                start.wait();
                let lease = pool.try_take().unwrap();
                acquired.wait();
                release.wait();
                drop(lease);
            });
            let mut cx = Context::from_waker(Waker::noop());
            assert!(
                source
                    .poll_read(0, &mut [0; 4], &mut cx, &mut 8)
                    .is_pending()
            );
            assert!(source.reading.as_ref().unwrap().complete.is_some());
            release.wait();
        });
        let mut cx = Context::from_waker(Waker::noop());
        if retire {
            assert!(source.poll_retire(&mut cx, &mut 8).is_ready());
            assert!(
                pool.try_take()
                    .unwrap()
                    .acquire(source.identity, 0)
                    .is_none()
            );
            let (write, buffer) = pool
                .try_take()
                .unwrap()
                .begin(BlockKey {
                    source: 99,
                    offset: 0,
                })
                .unwrap();
            pool.try_take().unwrap().abort(write, buffer).unwrap();
        } else {
            let mut bytes = [0; 4];
            assert_eq!(
                source.poll_read(0, &mut bytes, &mut cx, &mut 8),
                Poll::Ready(Ok(4))
            );
            assert_eq!(&bytes, b"read");
        }
        assert_eq!(polls.load(Ordering::Relaxed), 1);
    }
}
