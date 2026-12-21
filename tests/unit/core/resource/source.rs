use super::*;
use crate::test_support::source_cells::{Cell, Rc, RefCell};
use alloc::vec;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

fn buffer(len: usize) -> AssetBuffer {
    AssetBuffer {
        bytes: vec![0; len].into_boxed_slice(),
        start: 0,
        end: len,
    }
}

fn complete(reader: &'static [u8], offset: ReadPosition, buffer: AssetBuffer) -> ReadComplete {
    let mut read = pin!(reader.read(offset, buffer));
    let Poll::Ready(result) = read.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("static source cannot suspend");
    };
    result
}

#[test]
fn mapped_source_and_owned_reads_preserve_storage_and_boundaries() {
    let source: &'static [u8] = b"abcdef";
    assert_eq!(source.mapped().unwrap().as_ptr(), source.as_ptr());
    assert_eq!(source.info().len, Some(6));
    let buffer = buffer(4);
    let address = buffer.as_slice().as_ptr();
    let mut result = None;
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            result = Some(complete(source, ReadPosition::At(3), buffer));
        }),
        0
    );
    let result = result.unwrap();
    assert_eq!(
        result.result,
        Ok(ReadProgress {
            filled: 3,
            eof: true
        })
    );
    assert_eq!(result.buffer.as_slice().as_ptr(), address);
    assert_eq!(&result.buffer.as_slice()[..3], b"def");
    let result = complete(source, ReadPosition::At(0), result.buffer);
    assert_eq!(
        result.result,
        Ok(ReadProgress {
            filled: 4,
            eof: false
        })
    );
    let result = complete(source, ReadPosition::At(u64::MAX), result.buffer);
    assert_eq!(result.result, Err(AssetError::OutOfBounds));
    assert_eq!(result.buffer.as_slice().as_ptr(), address);
    let result = complete(source, ReadPosition::Next, result.buffer);
    assert_eq!(result.result, Err(AssetError::Unsupported));
    let result = complete(source, ReadPosition::At(6), result.buffer);
    assert_eq!(
        result.result,
        Ok(ReadProgress {
            filled: 0,
            eof: true
        })
    );
}

#[test]
fn a_read_can_outlive_the_provider_and_keep_the_same_buffer() {
    fn assert_send<T: Send>() {}
    assert_send::<AssetBuffer>();
    let provider = |key: Cow<'static, str>| {
        ready(match key.as_ref() {
            "asset" => Ok(b"abc".as_slice()),
            _ => Err(AssetError::NotFound),
        })
    };
    let mut opening = pin!(provider.open("asset".into()));
    let Poll::Ready(Ok(reader)) = opening
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("immediate open");
    };
    let buffer = buffer(3);
    let address = buffer.as_slice().as_ptr();
    let result = complete(reader, ReadPosition::At(0), buffer);
    assert_eq!(result.buffer.as_slice().as_ptr(), address);
    assert_eq!(result.buffer.as_slice(), b"abc");
}

#[test]
fn pending_read_retains_session_and_buffer_until_physical_completion() {
    struct Session {
        complete: Cell<bool>,
        wake: RefCell<Option<Waker>>,
    }
    struct Reader(Rc<Session>);
    struct Read {
        session: Rc<Session>,
        buffer: Option<AssetBuffer>,
    }
    impl Future for Read {
        type Output = ReadComplete;

        fn poll(mut self: core::pin::Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            self.session.wake.replace(Some(cx.waker().clone()));
            if !self.session.complete.get() {
                return Poll::Pending;
            }
            let mut buffer = self.buffer.take().expect("poll after completion");
            buffer.as_mut_slice()[0] = 42;
            Poll::Ready(ReadComplete {
                buffer,
                result: Ok(ReadProgress {
                    filled: 1,
                    eof: true,
                }),
            })
        }
    }
    impl AssetReader for Reader {
        type Read = Read;

        fn info(&self) -> SourceInfo {
            SourceInfo {
                len: None,
                access: SourceAccess::Sequential,
                consistency: SourceConsistency::Stable,
            }
        }

        fn read(&self, position: ReadPosition, buffer: AssetBuffer) -> Read {
            assert_eq!(position, ReadPosition::Next);
            Read {
                session: self.0.clone(),
                buffer: Some(buffer),
            }
        }
    }
    let session = Rc::new(Session {
        complete: Cell::new(false),
        wake: RefCell::new(None),
    });
    let reader = Reader(session.clone());
    let buffer = buffer(4);
    let address = buffer.as_slice().as_ptr();
    let mut read = pin!(reader.read(ReadPosition::Next, buffer));
    drop(reader);
    let weak = Rc::downgrade(&session);
    let mut cx = Context::from_waker(Waker::noop());
    assert_eq!(
        crate::test_support::tracked_allocations(|| {
            assert!(read.as_mut().poll(&mut cx).is_pending());
            assert!(read.as_mut().poll(&mut cx).is_pending());
        }),
        0
    );
    session.complete.set(true);
    session.wake.borrow_mut().take().unwrap().wake();
    drop(session);
    assert!(weak.upgrade().is_some());
    let Poll::Ready(result) = read.as_mut().poll(&mut cx) else {
        panic!("completion missing")
    };
    assert_eq!(result.buffer.as_slice().as_ptr(), address);
    assert_eq!(result.buffer.as_slice()[0], 42);
    assert_eq!(
        result.result,
        Ok(ReadProgress {
            filled: 1,
            eof: true
        })
    );
    // The operation itself, not the temporary reader, owns the session.
    assert_eq!(Rc::strong_count(&weak.upgrade().unwrap()), 2);
}
