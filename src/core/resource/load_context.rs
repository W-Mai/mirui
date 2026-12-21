use super::source_read::SourceRead;
use super::{AssetError, AssetReader, AssetSource, LoadError, SharedBytes, SourceInfo};
use core::task::{Context, Poll, Waker};

pub(super) trait ReadStream: 'static {
    fn info(&self) -> Option<SourceInfo>;
    fn has_mapping(&self) -> Result<bool, AssetError> {
        Ok(false)
    }
    fn take_source(&mut self) -> Result<AssetSource, AssetError> {
        Err(AssetError::Unsupported)
    }
    fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>>;
}

impl<R: AssetReader> ReadStream for SourceRead<R> {
    fn info(&self) -> Option<SourceInfo> {
        Some(self.info())
    }
    fn poll_read(
        &mut self,
        offset: u64,
        dst: &mut [u8],
        cx: &mut Context<'_>,
        steps: &mut usize,
    ) -> Poll<Result<usize, AssetError>> {
        self.poll_read(offset, dst, cx, steps)
    }
}

#[derive(Default)]
pub(super) struct ExactRead {
    active: Option<(u64, usize, usize)>,
}

pub(crate) struct LoadBudget {
    pub steps: usize,
    pub bytes: usize,
}

impl Default for LoadBudget {
    fn default() -> Self {
        Self {
            steps: 32,
            bytes: 4096,
        }
    }
}

/// Short-lived access to a loader's token, source and execution allowance.
///
/// `poll_read_exact` may fill a prefix before returning `Pending`. Retain that destination's contents and resume the same offset and length until completion. No destination reference is retained after a call; physical I/O owns separate resource buffers.
pub struct LoadContext<'a> {
    token: &'a str,
    waker: &'a Waker,
    source: Option<&'a mut dyn ReadStream>,
    read: &'a mut ExactRead,
    budget: &'a mut LoadBudget,
}

impl<'a> LoadContext<'a> {
    pub(super) fn new(
        token: &'a str,
        waker: &'a Waker,
        source: Option<&'a mut dyn ReadStream>,
        read: &'a mut ExactRead,
        budget: &'a mut LoadBudget,
    ) -> Self {
        Self {
            token,
            waker,
            source,
            read,
            budget,
        }
    }

    pub fn token(&self) -> &str {
        self.token
    }
    pub fn waker(&self) -> &Waker {
        self.waker
    }
    pub fn source_info(&self) -> Option<SourceInfo> {
        self.source.as_ref().and_then(|source| source.info())
    }

    /// Move the complete stable mapping into this resource. If no mapping
    /// is available the source stays open for sequential or random reads.
    pub fn take_mapping(&mut self) -> Result<Option<SharedBytes>, LoadError> {
        if let Some(source) = self.source.as_ref()
            && source.has_mapping()?
        {
            return Ok(Some(self.take_source()?.try_into()?));
        }
        Ok(None)
    }

    pub(crate) fn using_source<'b>(&'b mut self, source: &'b mut AssetSource) -> LoadContext<'b> {
        LoadContext {
            token: self.token,
            waker: self.waker,
            source: Some(source),
            read: self.read,
            budget: self.budget,
        }
    }

    /// Transfer the opened source into decoder state or the completed resource without reopening or copying it. Finish any `poll_read_exact` operation before taking the source. Further reads through this context fail; the returned owner can be polled independently and retains the prepared provider session until dropped.
    pub fn take_source(&mut self) -> Result<AssetSource, LoadError> {
        if self.read.active.is_some() {
            return Err(AssetError::InvalidSource.into());
        }
        self.source
            .as_mut()
            .ok_or(AssetError::Unsupported)?
            .take_source()
            .map_err(Into::into)
    }

    /// Charge one bounded decoder operation. On exhaustion, schedule another poll and yield.
    pub fn consume_work(&mut self) -> bool {
        if self.budget.steps == 0 {
            self.waker.wake_by_ref();
            false
        } else {
            self.budget.steps -= 1;
            true
        }
    }

    /// Read a bounded prefix using this invocation's shared byte and work allowances. For a nonempty destination, zero means EOF; errors remain errors, including truncation reported by the provider. Empty reads do not establish EOF or perform I/O. A pending exact read must complete before switching to prefix reads.
    ///
    /// No destination borrow is retained. On `Pending`, retry the same offset; on `Ready(Ok(n))`, consume those bytes and advance by `n`. The source's positioning capabilities still apply.
    pub fn poll_read(&mut self, offset: u64, dst: &mut [u8]) -> Poll<Result<usize, LoadError>> {
        if self.read.active.is_some() {
            return Poll::Ready(Err(AssetError::InvalidSource.into()));
        }
        read_prefix(
            *self.source.as_mut().ok_or(AssetError::Unsupported)?,
            self.waker,
            self.budget,
            offset,
            dst,
        )
    }

    pub fn poll_read_exact(&mut self, offset: u64, dst: &mut [u8]) -> Poll<Result<(), LoadError>> {
        let length = u64::try_from(dst.len()).map_err(|_| AssetError::OutOfBounds)?;
        let end = offset.checked_add(length).ok_or(AssetError::OutOfBounds)?;
        let source = self.source.as_mut().ok_or(AssetError::Unsupported)?;
        if source
            .info()
            .ok_or(AssetError::InvalidSource)?
            .len
            .is_some_and(|len| end > len)
        {
            return Poll::Ready(Err(AssetError::Truncated.into()));
        }
        let (_, _, done) = self.read.active.get_or_insert((offset, dst.len(), 0));
        let mut done = *done;
        if self.read.active.map(|(at, len, _)| (at, len)) != Some((offset, dst.len())) {
            return Poll::Ready(Err(AssetError::InvalidSource.into()));
        }
        while done < dst.len() {
            let n = core::task::ready!(read_prefix(
                *source,
                self.waker,
                self.budget,
                offset + done as u64,
                &mut dst[done..],
            ))?;
            if n == 0 {
                return Poll::Ready(Err(AssetError::Truncated.into()));
            }
            done += n;
            self.read.active = Some((offset, dst.len(), done));
        }
        self.read.active = None;
        Poll::Ready(Ok(()))
    }
}

pub(super) fn read_prefix(
    source: &mut dyn ReadStream,
    waker: &Waker,
    budget: &mut LoadBudget,
    offset: u64,
    dst: &mut [u8],
) -> Poll<Result<usize, LoadError>> {
    let length = u64::try_from(dst.len()).map_err(|_| AssetError::OutOfBounds)?;
    offset.checked_add(length).ok_or(AssetError::OutOfBounds)?;
    if dst.is_empty() {
        return Poll::Ready(Ok(0));
    }
    if budget.steps == 0 || budget.bytes == 0 {
        waker.wake_by_ref();
        return Poll::Pending;
    }
    budget.steps -= 1;
    let count = dst.len().min(budget.bytes);
    let n = core::task::ready!(source.poll_read(
        offset,
        &mut dst[..count],
        &mut Context::from_waker(waker),
        &mut budget.steps,
    ))?;
    if n > count {
        return Poll::Ready(Err(AssetError::InvalidSource.into()));
    }
    budget.bytes -= n;
    Poll::Ready(Ok(n))
}

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/load_context.rs"]
mod tests;
