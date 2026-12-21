//! Bounded polling of one opened reader. External futures never run under a pool borrow.

use super::blocks::{Block, BlockKey, BlockPool, BlockWrite};
use super::future::FutureSlot;
use super::{
    AssetBuffer, AssetError, AssetReader, ReadPosition, SourceAccess, SourceConsistency, SourceInfo,
};
use crate::core::cache::Handle;
use crate::core::threading::{AccessError, Shared, State};
use core::task::{Context, Poll};

fn state_error(error: AccessError) -> AssetError {
    match error {
        AccessError::Reentrant | AccessError::Busy => AssetError::InvalidSource,
        #[cfg(feature = "sync")]
        AccessError::Capacity => AssetError::Capacity,
    }
}

struct Reading {
    write: BlockWrite,
    key: BlockKey,
    address: usize,
    filled: usize,
    end: usize,
    #[cfg(feature = "sync")]
    complete: Option<super::ReadComplete>,
}

pub(super) struct SourceRead<R: AssetReader> {
    reader: R,
    info: SourceInfo,
    identity: u64,
    pool: Option<Shared<State<BlockPool>>>,
    future: Option<FutureSlot<R::Read>>,
    reading: Option<Reading>,
    cursor: u64,
    // This lease also permits streaming when resident caching is disabled.
    last: Option<Handle<Block>>,
}

struct PollGuard<'a, R: AssetReader> {
    source: &'a mut SourceRead<R>,
    completed: bool,
}
impl<R: AssetReader> Drop for PollGuard<'_, R> {
    fn drop(&mut self) {
        if !self.completed {
            if let Some(future) = &mut self.source.future {
                // A provider must make dropping its operation safe even while physical work remains.
                future.set(None);
            }
        }
    }
}

impl<R: AssetReader> SourceRead<R> {
    #[cfg(test)]
    pub fn new(reader: R, pool: Option<Shared<State<BlockPool>>>) -> Result<Self, AssetError> {
        let mut storage = reader.mapped().is_none().then(FutureSlot::new);
        match Self::poll_new(
            &mut Some(reader),
            pool,
            &mut storage,
            &mut Context::from_waker(core::task::Waker::noop()),
        ) {
            Poll::Ready(result) => result,
            Poll::Pending => panic!("test source construction must have available storage"),
        }
    }

    pub fn poll_new(
        reader: &mut Option<R>,
        pool: Option<Shared<State<BlockPool>>>,
        storage: &mut Option<FutureSlot<R::Read>>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Self, AssetError>> {
        let reader_ref = reader.as_ref().ok_or(AssetError::InvalidSource)?;
        let info = reader_ref.info();
        if info.consistency != SourceConsistency::Stable {
            return Poll::Ready(Err(AssetError::Unsupported));
        }
        let mapped = reader_ref.mapped();
        if let Some(bytes) = mapped {
            if info.len != u64::try_from(bytes.len()).ok() {
                return Poll::Ready(Err(AssetError::InvalidSource));
            }
        }
        if mapped.is_none() && pool.is_none() {
            return Poll::Ready(Err(AssetError::Capacity));
        }
        let identity = match (&pool, mapped.is_none()) {
            (Some(pool), true) => core::task::ready!(pool.poll_take(cx))
                .map_err(state_error)?
                .new_source()?,
            _ => 0,
        };
        let future = if mapped.is_none() {
            Some(storage.take().ok_or(AssetError::Capacity)?)
        } else {
            None
        };
        Poll::Ready(Ok(Self {
            reader: reader.take().unwrap(),
            info,
            identity,
            pool,
            future,
            reading: None,
            cursor: 0,
            last: None,
        }))
    }

    pub fn into_storage(self) -> Option<FutureSlot<R::Read>> {
        assert!(
            self.reading.is_none(),
            "physical read must retire before reusing its slot"
        );
        self.future
    }

    pub fn info(&self) -> SourceInfo {
        self.info
    }

    pub fn has_pending_read(&self) -> bool {
        self.reading.is_some()
    }

    fn abandoned(&self) -> bool {
        if self.reading.is_none() {
            return false;
        }
        #[cfg(feature = "sync")]
        if self.reading.as_ref().unwrap().complete.is_some() {
            return false;
        }
        !self.future.as_ref().is_some_and(FutureSlot::is_active)
    }

    fn pool(&self) -> &State<BlockPool> {
        self.pool
            .as_ref()
            .expect("unmapped reader has block storage")
    }

    pub(super) fn mapped(&self) -> Result<Option<&[u8]>, AssetError> {
        let bytes = self.reader.mapped();
        if let Some(bytes) = bytes
            && self.info.len != u64::try_from(bytes.len()).ok()
        {
            return Err(AssetError::InvalidSource);
        }
        Ok(bytes)
    }

    fn copy_block(block: &Block, offset: u64, dst: &mut [u8]) -> Option<usize> {
        let start = usize::try_from(offset.checked_sub(block.key().offset)?).ok()?;
        let remaining = block.bytes().get(start..)?;
        if remaining.is_empty() && !block.eof() {
            return None;
        }
        let n = remaining.len().min(dst.len());
        dst[..n].copy_from_slice(&remaining[..n]);
        Some(n)
    }

    /// Return a bounded prefix, retaining no borrow of the caller's destination across Pending.
    pub fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>> {
        let mut guard = PollGuard {
            source: self,
            completed: false,
        };
        let result = guard.source.poll_read_inner(offset, dst, cx, steps);
        guard.completed = true;
        result
    }

    fn poll_read_inner(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>> {
        let length = u64::try_from(dst.len()).map_err(|_| AssetError::OutOfBounds)?;
        offset.checked_add(length).ok_or(AssetError::OutOfBounds)?;
        if dst.is_empty() {
            return Poll::Ready(Ok(0));
        }
        if self.info.len.is_some_and(|len| offset > len) {
            return Poll::Ready(Err(AssetError::OutOfBounds));
        }
        if let Some(bytes) = self.mapped()? {
            let start = usize::try_from(offset).map_err(|_| AssetError::OutOfBounds)?;
            let remaining = bytes.get(start..).ok_or(AssetError::OutOfBounds)?;
            let n = remaining.len().min(dst.len());
            dst[..n].copy_from_slice(&remaining[..n]);
            return Poll::Ready(Ok(n));
        }
        if self.future.is_none() {
            return Poll::Ready(Err(AssetError::InvalidSource));
        }
        if self.abandoned() {
            return Poll::Ready(Err(AssetError::InvalidSource));
        }
        if let Some(block) = &self.last {
            if let Some(n) = Self::copy_block(block, offset, dst) {
                return Poll::Ready(Ok(n));
            }
        }
        self.last = None;
        let cached = core::task::ready!(self.pool().poll_take(cx))
            .map_err(state_error)?
            .acquire(self.identity, offset);
        if let Some(block) = cached {
            let n = Self::copy_block(&block, offset, dst).ok_or(AssetError::InvalidSource)?;
            self.last = Some(block);
            return Poll::Ready(Ok(n));
        }
        if self.reading.is_none() {
            if self.info.len == Some(offset) {
                return Poll::Ready(Ok(0));
            }
            if *steps == 0 {
                cx.waker().wake_by_ref();
                return Poll::Pending;
            }
            let mut pool = core::task::ready!(self.pool().poll_take(cx)).map_err(state_error)?;
            *steps -= 1;
            let size = pool.block_size();
            let start = match self.info.access {
                SourceAccess::Random => {
                    offset - offset % u64::try_from(size).map_err(|_| AssetError::OutOfBounds)?
                }
                SourceAccess::Sequential if offset == self.cursor => offset,
                SourceAccess::Sequential => return Poll::Ready(Err(AssetError::Unsupported)),
            };
            let key = BlockKey {
                source: self.identity,
                offset: start,
            };
            let end = usize::try_from(
                (self.info.len.unwrap_or(u64::MAX) - start)
                    .min(u64::try_from(size).map_err(|_| AssetError::OutOfBounds)?),
            )
            .map_err(|_| AssetError::OutOfBounds)?;
            let (write, mut buffer) = pool.begin(key)?;
            drop(pool);
            buffer.end = end;
            let reading = Reading {
                write,
                key,
                address: buffer.bytes.as_ptr() as usize,
                filled: 0,
                end: buffer.end,
                #[cfg(feature = "sync")]
                complete: None,
            };
            self.reading = Some(reading);
            self.start_read(buffer);
        }
        let block = core::task::ready!(self.poll_physical(cx, steps, false))?
            .expect("active read publishes a block");
        let n = Self::copy_block(&block, offset, dst).ok_or(AssetError::InvalidSource)?;
        self.last = Some(block);
        Poll::Ready(Ok(n))
    }

    fn start_read(&mut self, buffer: AssetBuffer) {
        let reading = self.reading.as_ref().unwrap();
        let position = match self.info.access {
            SourceAccess::Random => ReadPosition::At(reading.key.offset + reading.filled as u64),
            SourceAccess::Sequential => ReadPosition::Next,
        };
        let future = self.reader.read(position, buffer);
        self.future.as_mut().unwrap().set(Some(future));
    }

    fn poll_physical(
        &mut self,
        cx: &mut Context<'_>,
        steps: &mut usize,
        retiring: bool,
    ) -> Poll<Result<Option<Handle<Block>>, AssetError>> {
        loop {
            if self.abandoned() {
                let pool = self
                    .pool
                    .as_deref()
                    .expect("unmapped reader has block storage");
                let mut pool = core::task::ready!(pool.poll_take(cx)).map_err(state_error)?;
                // The provider owns any physically retained bytes; this slot cannot be reused.
                let reading = self.reading.take().unwrap();
                pool.abandon(reading.write);
                return Poll::Ready(Err(AssetError::InvalidSource));
            }
            #[cfg(feature = "sync")]
            if self.reading.as_ref().unwrap().complete.is_none() {
                if *steps == 0 {
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                *steps -= 1;
                let future = self.future.as_mut().unwrap();
                let complete = core::task::ready!(future.poll(cx));
                self.reading.as_mut().unwrap().complete = Some(complete);
            }
            #[cfg(not(feature = "sync"))]
            let complete = {
                if *steps == 0 {
                    cx.waker().wake_by_ref();
                    return Poll::Pending;
                }
                *steps -= 1;
                core::task::ready!(self.future.as_mut().unwrap().poll(cx))
            };
            let pool = self
                .pool
                .as_deref()
                .expect("unmapped reader has block storage");
            let mut pool = core::task::ready!(pool.poll_take(cx)).map_err(state_error)?;
            let mut reading = self.reading.take().unwrap();
            #[cfg(feature = "sync")]
            let complete = reading.complete.take().unwrap();
            let mut buffer = complete.buffer;
            if retiring {
                return Poll::Ready(pool.abort(reading.write, buffer).map(|()| None));
            }
            let result = complete.result.and_then(|progress| {
                if buffer.bytes.as_ptr() as usize != reading.address
                    || buffer.start != reading.filled
                    || buffer.end != reading.end
                    || progress.filled > buffer.len()
                {
                    return Err(AssetError::InvalidSource);
                }
                if progress.filled == 0 && !progress.eof {
                    return Err(AssetError::NoProgress);
                }
                reading.filled += progress.filled;
                let end = reading
                    .key
                    .offset
                    .checked_add(
                        u64::try_from(reading.filled).map_err(|_| AssetError::OutOfBounds)?,
                    )
                    .ok_or(AssetError::OutOfBounds)?;
                if let Some(len) = self.info.len {
                    if end > len {
                        return Err(AssetError::InvalidSource);
                    }
                    if progress.eof && end < len {
                        return Err(AssetError::Truncated);
                    }
                }
                self.cursor = end;
                Ok(progress.eof || self.info.len == Some(end))
            });
            match result {
                Ok(false) if reading.filled < reading.end => {
                    buffer.start = reading.filled;
                    drop(pool);
                    self.reading = Some(reading);
                    self.start_read(buffer);
                }
                result => {
                    return Poll::Ready(
                        pool.finish(
                            reading.write,
                            buffer,
                            result.map(|eof| (reading.filled, eof)),
                        )
                        .map(Some),
                    );
                }
            }
        }
    }

    /// Retire physical work after logical cancellation without publishing its data.
    pub fn poll_retire(&mut self, cx: &mut Context<'_>, steps: &mut usize) -> Poll<()> {
        self.last = None;
        if self.reading.is_none() {
            return Poll::Ready(());
        }
        let mut guard = PollGuard {
            source: self,
            completed: false,
        };
        let result = guard.source.poll_physical(cx, steps, true);
        guard.completed = true;
        match result {
            Poll::Pending => Poll::Pending,
            Poll::Ready(_) => Poll::Ready(()),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/source_read.rs"]
mod tests;
