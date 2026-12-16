//! Prepared byte-source sessions shared by typed resource managers.

use super::blocks::BlockPool;
use super::future::FutureSlot;
use super::load_context::{LoadBudget, ReadStream};
use super::source_read::SourceRead;
use super::wake::TaskWake;
use super::{AssetError, AssetProvider, AssetReader, SourceInfo};
use crate::core::cache::MaxSize;
use crate::core::threading::{Gate, Share, Shared, State};
use alloc::{borrow::Cow, boxed::Box, vec::Vec};
use core::task::{Context, Poll, Waker};

// Consumers within one App share a paint waker, independently of its widget count.
type SourceWake = super::wake::WakeSet<8>;

/// Shared byte-cache and prepared request limits. Static resource registrations do not use this storage.
#[derive(Clone, Copy, Debug)]
pub struct AssetCacheConfig {
    block_size: usize,
    budget: MaxSize,
    max_in_flight: usize,
    requests: usize,
    key_bytes: usize,
    prefix_bytes: usize,
}

impl Default for AssetCacheConfig {
    fn default() -> Self {
        Self::new()
    }
}
impl AssetCacheConfig {
    pub const fn new() -> Self {
        Self {
            block_size: 1024,
            budget: MaxSize::Bytes(4096),
            max_in_flight: 2,
            requests: 4,
            key_bytes: 1024,
            prefix_bytes: 256,
        }
    }
    pub const fn block_size(mut self, bytes: usize) -> Self {
        self.block_size = bytes;
        self
    }
    pub const fn budget(mut self, budget: MaxSize) -> Self {
        self.budget = budget;
        self
    }
    pub const fn max_in_flight(mut self, count: usize) -> Self {
        self.max_in_flight = count;
        self
    }
    /// Prepared open/read sessions per registered provider, including retiring operations.
    pub const fn max_requests(mut self, count: usize) -> Self {
        self.requests = count;
        self
    }
    pub const fn max_key_bytes(mut self, bytes: usize) -> Self {
        self.key_bytes = bytes;
        self
    }
    pub const fn probe_bytes(mut self, bytes: usize) -> Self {
        self.prefix_bytes = bytes;
        self
    }
}

trait Session: Share {
    fn start(&mut self, key: Cow<'static, str>);
    fn poll_open(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), AssetError>>;
    fn info(&self) -> Option<SourceInfo>;
    fn mapped(&self) -> Result<Option<&[u8]>, AssetError>;
    fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>>;
    fn poll_prefix(
        &mut self,
        length: usize,
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<(), AssetError>>;
    fn prefix(&self) -> (&[u8], bool);
    fn poll_retire(&mut self, cx: &mut Context<'_>, steps: &mut usize) -> Poll<()>;
    fn reset(&mut self);
    fn has_pending(&self) -> bool;
    fn wake(&self) -> &SourceWake;
}

type ReadSlot<R> = Option<FutureSlot<<R as AssetReader>::Read>>;

struct TypedSession<P: AssetProvider> {
    provider: Shared<P>,
    pool: Shared<State<BlockPool>>,
    opening: FutureSlot<P::Open>,
    read_slot: ReadSlot<P::Reader>,
    reader: Option<SourceRead<P::Reader>>,
    #[cfg(feature = "sync")]
    opened: Option<P::Reader>,
    prefix: Box<[u8]>,
    filled: usize,
    eof: bool,
    wake: SourceWake,
}

impl<P: AssetProvider> Session for TypedSession<P> {
    fn start(&mut self, key: Cow<'static, str>) {
        self.opening.set(Some(self.provider.open(key)));
    }
    fn poll_open(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), AssetError>> {
        if self.reader.is_some() {
            return Poll::Ready(Ok(()));
        }
        #[cfg(feature = "sync")]
        if self.opened.is_none() {
            if !self.opening.is_active() {
                return Poll::Ready(Err(AssetError::InvalidSource));
            }
            self.opened = Some(core::task::ready!(self.opening.poll(cx))?);
        }
        #[cfg(feature = "sync")]
        let opened = &mut self.opened;
        #[cfg(not(feature = "sync"))]
        let mut opened = {
            if !self.opening.is_active() {
                return Poll::Ready(Err(AssetError::InvalidSource));
            }
            Some(core::task::ready!(self.opening.poll(cx))?)
        };
        #[cfg(not(feature = "sync"))]
        let opened = &mut opened;
        self.reader = Some(core::task::ready!(SourceRead::poll_new(
            opened,
            Some(self.pool.clone()),
            &mut self.read_slot,
            cx,
        ))?);
        Poll::Ready(Ok(()))
    }
    fn info(&self) -> Option<SourceInfo> {
        self.reader.as_ref().map(SourceRead::info)
    }
    fn mapped(&self) -> Result<Option<&[u8]>, AssetError> {
        self.reader
            .as_ref()
            .ok_or(AssetError::InvalidSource)?
            .mapped()
    }
    fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>> {
        let length = u64::try_from(dst.len()).map_err(|_| AssetError::OutOfBounds)?;
        offset.checked_add(length).ok_or(AssetError::OutOfBounds)?;
        if let Ok(start) = usize::try_from(offset) {
            if start < self.filled {
                let count = dst.len().min(self.filled - start);
                dst[..count].copy_from_slice(&self.prefix[start..start + count]);
                return Poll::Ready(Ok(count));
            }
        }
        let reader = self.reader.as_mut().ok_or(AssetError::InvalidSource)?;
        self.wake.take_ready();
        let mut io = Context::from_waker(self.wake.waker());
        let result = reader.poll_read(offset, dst, &mut io, steps);
        if result.is_pending() && self.wake.register_shared(cx.waker()).is_none() {
            return Poll::Ready(Err(AssetError::Capacity));
        }
        result
    }
    fn poll_prefix(
        &mut self,
        length: usize,
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<(), AssetError>> {
        if length > self.prefix.len() {
            return Poll::Ready(Err(AssetError::Capacity));
        }
        let reader = self.reader.as_mut().ok_or(AssetError::InvalidSource)?;
        let target = reader
            .info()
            .len
            .and_then(|len| usize::try_from(len).ok())
            .map_or(length, |len| len.min(length));
        while self.filled < target && !self.eof {
            if *steps == 0 {
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            *steps -= 1;
            let count = core::task::ready!(reader.poll_read(
                self.filled as u64,
                &mut self.prefix[self.filled..target],
                cx,
                steps
            ))?;
            if count > target - self.filled {
                return Poll::Ready(Err(AssetError::InvalidSource));
            }
            self.filled += count;
            self.eof = count == 0;
        }
        self.eof |= reader.info().len == Some(self.filled as u64);
        Poll::Ready(Ok(()))
    }
    fn prefix(&self) -> (&[u8], bool) {
        (&self.prefix[..self.filled], self.eof)
    }
    fn poll_retire(&mut self, cx: &mut Context<'_>, steps: &mut usize) -> Poll<()> {
        if self.opening.is_active() {
            let result = core::task::ready!(self.opening.poll(cx));
            drop(result);
        }
        if let Some(reader) = &mut self.reader {
            core::task::ready!(reader.poll_retire(cx, steps));
        }
        Poll::Ready(())
    }
    fn reset(&mut self) {
        #[cfg(feature = "sync")]
        {
            self.opened = None;
        }
        if let Some(reader) = self.reader.take() {
            if let Some(storage) = reader.into_storage() {
                self.read_slot = Some(storage);
            }
        }
        self.filled = 0;
        self.eof = false;
    }
    fn has_pending(&self) -> bool {
        self.opening.is_active()
            || self
                .reader
                .as_ref()
                .is_some_and(SourceRead::has_pending_read)
    }
    fn wake(&self) -> &SourceWake {
        &self.wake
    }
}

struct SessionSlot {
    session: Option<Box<dyn Session>>,
    retiring: bool,
}
type SessionSlots = Gate<Vec<SessionSlot>>;

struct ProviderSlots {
    sessions: SessionSlots,
    wake: Shared<TaskWake>,
    key_bytes: usize,
}

impl ProviderSlots {
    fn take(self: &Shared<Self>, key: Cow<'static, str>) -> Result<AssetSource, AssetError> {
        if key.len() > self.key_bytes {
            return Err(AssetError::Capacity);
        }
        let session = self
            .sessions
            .with(|sessions| {
                let slot = sessions
                    .iter_mut()
                    .find(|slot| slot.session.is_some() && !slot.retiring)
                    .ok_or(AssetError::Capacity)?;
                Ok(slot.session.take().unwrap())
            })
            .expect("source slot metadata is not reentrant")?;
        let mut source = AssetSource {
            provider: self.clone(),
            session: Some(session),
        };
        source.session.as_mut().unwrap().start(key);
        Ok(source)
    }
    fn put(&self, session: Box<dyn Session>, retiring: bool) {
        // Keep ownership outside the gate even if an invariant fails while locating its slot.
        let mut returning = Some(session);
        self.sessions
            .with(|slots| {
                let slot = slots
                    .iter_mut()
                    .find(|slot| slot.session.is_none())
                    .expect("leased source slot");
                slot.retiring = retiring;
                slot.session = returning.take();
            })
            .expect("source slot metadata is not reentrant");
    }
    fn poll_retired(&self, parent: &Waker) {
        let count = self
            .sessions
            .with(|slots| slots.len())
            .expect("source slot metadata is not reentrant");
        for index in 0..count {
            let session = self
                .sessions
                .with(|slots| {
                    slots[index]
                        .retiring
                        .then(|| slots[index].session.take())
                        .flatten()
                })
                .expect("source slot metadata is not reentrant");
            let Some(session) = session else { continue };
            let mut lease = Retiring {
                provider: self,
                session: Some(session),
                retiring: true,
            };
            let session = lease.session.as_mut().unwrap();
            let ready = session.wake().take_ready();
            let waker = session.wake().register(parent).clone();
            if ready
                && session
                    .poll_retire(&mut Context::from_waker(&waker), &mut 32)
                    .is_ready()
            {
                session.reset();
                lease.retiring = false;
            }
        }
    }
}

struct Retiring<'a> {
    provider: &'a ProviderSlots,
    session: Option<Box<dyn Session>>,
    retiring: bool,
}
impl Drop for Retiring<'_> {
    fn drop(&mut self) {
        self.provider
            .put(self.session.take().unwrap(), self.retiring);
    }
}

/// One opened byte object retained independently of the path used to open it.
///
/// Obtained with [`super::LoadContext::take_source`]. This owner keeps its original provider, read session and cache alive; moving it does not move pending I/O. Dropping it retires submitted reads through the same prepared source storage.
pub struct AssetSource {
    provider: Shared<ProviderSlots>,
    session: Option<Box<dyn Session>>,
}

impl AssetSource {
    /// Borrow the opened reader's complete immutable mapping without I/O or copying. `None` means reads are required; invalid mappings return an error. The borrow cannot outlive this source owner, which retains the provider and session.
    pub fn mapped(&self) -> Result<Option<&[u8]>, AssetError> {
        self.session
            .as_ref()
            .ok_or(AssetError::InvalidSource)?
            .mapped()
    }

    /// The opened object's length, access and consistency guarantees.
    pub fn info(&self) -> Option<SourceInfo> {
        self.session.as_ref().and_then(|session| session.info())
    }

    /// Read a bounded prefix of `dst`, returning its initialized byte count. `Pending` retains no destination borrow. Resume with the same offset until ready, then advance by the returned count; zero means EOF for a nonempty destination. Reads use the original shared cache and execution allowance, and never reopen the provider key. One pending read supports eight distinct waiting contexts; duplicate wakers share a slot, and excess waiters receive [`AssetError::Capacity`] without replacing earlier registrations.
    pub fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
    ) -> Poll<Result<usize, AssetError>> {
        let length = u64::try_from(dst.len()).map_err(|_| AssetError::OutOfBounds)?;
        offset.checked_add(length).ok_or(AssetError::OutOfBounds)?;
        let mut budget = LoadBudget::default();
        let count = dst.len().min(budget.bytes);
        ReadStream::poll_read(self, offset, &mut dst[..count], cx, &mut budget.steps)
    }

    pub(crate) fn poll_read_budgeted(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        budget: &mut LoadBudget,
    ) -> Poll<Result<usize, super::LoadError>> {
        super::load_context::read_prefix(self, cx.waker(), budget, offset, dst)
    }

    pub(super) fn poll_open(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), AssetError>> {
        self.session
            .as_mut()
            .ok_or(AssetError::InvalidSource)?
            .poll_open(cx)
    }
    pub(super) fn poll_prefix(
        &mut self,
        length: usize,
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<(), AssetError>> {
        self.session
            .as_mut()
            .unwrap()
            .poll_prefix(length, cx, steps)
    }
    pub(super) fn prefix(&self) -> (&[u8], bool) {
        self.session.as_ref().unwrap().prefix()
    }
}
impl ReadStream for AssetSource {
    fn has_mapping(&self) -> Result<bool, AssetError> {
        Ok(self.mapped()?.is_some())
    }
    fn info(&self) -> Option<SourceInfo> {
        self.info()
    }
    fn take_source(&mut self) -> Result<AssetSource, AssetError> {
        let session = self.session.as_ref().ok_or(AssetError::InvalidSource)?;
        if session.info().is_none() || session.has_pending() {
            return Err(AssetError::InvalidSource);
        }
        Ok(Self {
            provider: self.provider.clone(),
            session: self.session.take(),
        })
    }
    fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>> {
        self.session
            .as_mut()
            .ok_or(AssetError::InvalidSource)?
            .poll_read(offset, dst, cx, steps)
    }
}
impl Drop for AssetSource {
    fn drop(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        let retiring = session.has_pending();
        if retiring {
            session.wake().schedule();
        } else {
            session.reset();
        }
        self.provider.put(session, retiring);
        if retiring {
            self.provider.wake.schedule();
        }
    }
}

pub(crate) struct AssetSources {
    entries: Vec<(&'static str, Shared<ProviderSlots>)>,
    config: AssetCacheConfig,
    pool: Shared<State<BlockPool>>,
    wake: Shared<TaskWake>,
}
impl AssetSources {
    pub fn max_requests(&self) -> usize {
        self.config.requests
    }
    pub fn contains(&self, name: &str) -> bool {
        self.entries.iter().any(|(key, _)| *key == name)
    }
    pub fn new(config: AssetCacheConfig) -> Result<Self, AssetError> {
        if config.requests == 0 || config.key_bytes == 0 || config.prefix_bytes == 0 {
            return Err(AssetError::Capacity);
        }
        Ok(Self {
            entries: Vec::new(),
            config,
            pool: Shared::new(State::new(BlockPool::new(
                config.block_size,
                config.budget,
                config.max_in_flight,
            )?)),
            wake: Shared::new(TaskWake::new()),
        })
    }
    pub fn register<P: AssetProvider>(
        &mut self,
        name: &'static str,
        provider: P,
    ) -> Result<(), AssetError> {
        if self.entries.iter().any(|(key, _)| *key == name) {
            return Err(AssetError::InvalidSource);
        }
        let provider = Shared::new(provider);
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(self.config.requests)
            .map_err(|_| AssetError::Capacity)?;
        for _ in 0..self.config.requests {
            let mut prefix = Vec::new();
            prefix
                .try_reserve_exact(self.config.prefix_bytes)
                .map_err(|_| AssetError::Capacity)?;
            prefix.resize(self.config.prefix_bytes, 0);
            slots.push(SessionSlot {
                session: Some(Box::new(TypedSession {
                    provider: provider.clone(),
                    pool: self.pool.clone(),
                    opening: FutureSlot::new(),
                    read_slot: Some(FutureSlot::new()),
                    reader: None,
                    #[cfg(feature = "sync")]
                    opened: None,
                    prefix: prefix.into_boxed_slice(),
                    filled: 0,
                    eof: false,
                    wake: SourceWake::new(),
                }) as Box<dyn Session>),
                retiring: false,
            });
        }
        self.entries.push((
            name,
            Shared::new(ProviderSlots {
                sessions: Gate::new(slots),
                wake: self.wake.clone(),
                key_bytes: self.config.key_bytes,
            }),
        ));
        Ok(())
    }
    pub(super) fn open(
        &self,
        name: &str,
        key: Cow<'static, str>,
    ) -> Result<AssetSource, AssetError> {
        self.entries
            .iter()
            .find(|(key, _)| *key == name)
            .ok_or(AssetError::NotFound)?
            .1
            .take(key)
    }
    pub fn poll_pending(&self, cx: &mut Context<'_>) {
        let ready = self.wake.take_ready();
        self.wake.register(cx.waker());
        if !ready {
            return;
        }
        for (_, provider) in &self.entries {
            provider.poll_retired(self.wake.waker());
        }
    }
}

#[cfg(test)]
mod tests {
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
}
