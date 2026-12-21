use super::{BoundLoader, LoadContext, SourceBinding};
use crate::core::resource::probe::HasProbe;
use alloc::borrow::Cow;
use core::task::Poll;

/// Outcome of [`Loader::poll_load`] (and [`ProbeLoader::poll_probe`]) when the
/// loader did not return a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    /// Token doesn't belong to this loader's domain. The manager continues
    /// walking the loader chain.
    NotMine,
    /// The loader claimed the token but failed to produce a value. The
    /// manager marks the token as failed (no retry
    /// until [`crate::core::resource::ResourceManager::clear_failed`] is called).
    Failed(&'static str),
    /// Opening or reading the claimed byte source failed.
    Source(super::AssetError),
}

impl LoadError {
    /// Human-readable failure detail, when this is a [`LoadError::Failed`].
    pub fn message(&self) -> Option<&'static str> {
        match self {
            LoadError::NotMine => None,
            LoadError::Failed(m) => Some(m),
            LoadError::Source(_) => Some("resource source failed"),
        }
    }
}

impl From<super::AssetError> for LoadError {
    fn from(error: super::AssetError) -> Self {
        Self::Source(error)
    }
}

/// Resolves a token into an owned `T`. Implementors return
/// [`LoadError::NotMine`] for tokens outside their domain (so the manager
/// keeps walking its loader chain) and [`LoadError::Failed`] for tokens they
/// claim but cannot produce.
///
/// `Fn(&str) -> Result<T, LoadError>` is automatically a [`Loader<T>`] via a
/// blanket impl, so simple loaders can be passed as closures.
pub trait Loader<T>: 'static {
    /// Prepared once per concurrent invocation slot. Reuse owned scratch in `reset` when possible.
    type State: Default + 'static;

    /// Optional explicit source binding. Wrappers forward this descriptor when retaining a bound decoder.
    fn source_binding(&self) -> Option<&SourceBinding> {
        None
    }

    /// Bind this decoder to a named source and token resolver. Matching tokens bypass format recognition; the decoder must validate its own input. Conflicting source claims fail before opening the source. Binding prepares one resolver allocation at registration, not per poll.
    fn for_source(
        self,
        name: &'static str,
        resolve: impl Fn(&str) -> Option<Cow<'static, str>> + 'static,
    ) -> BoundLoader<Self>
    where
        Self: Sized,
    {
        BoundLoader::new(self, SourceBinding::new(name, resolve))
    }

    /// Reject unrelated tokens without decoding. Byte recognition consumes only the supplied prefix.
    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch;
    /// Retain progress in `state` and arrange a wake through `cx.waker()` before returning `Pending`. No reference to `cx` may escape this call.
    fn poll_load(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<T, LoadError>>;
    /// Retire an invocation after completion, failure or invalidation. Any externally owned I/O must remain memory-safe when this state is reset.
    fn reset(&self, state: &mut Self::State) {
        *state = Self::State::default();
    }
}

/// Bounded content recognition. `Need` requests a prefix length, not a full decode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatMatch {
    NoMatch,
    Need(usize),
    Match,
}

#[derive(Clone, Copy, Debug)]
pub enum LoadInput<'a> {
    Token(&'a str),
    Bytes {
        token: &'a str,
        prefix: &'a [u8],
        eof: bool,
    },
}

/// Metadata access without producing the decoded resource. Register this capability with [`super::ResourceManager::add_probed_loader`].
pub trait ProbeLoader<T: HasProbe>: Loader<T> {
    fn poll_probe(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<T::Meta, LoadError>>;
}

impl<T, F> Loader<T> for F
where
    F: Fn(&str) -> Result<T, LoadError> + 'static,
{
    type State = ();

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token(_) => FormatMatch::Match,
            LoadInput::Bytes { .. } => FormatMatch::NoMatch,
        }
    }

    fn poll_load(&self, _: &mut (), cx: &mut LoadContext<'_>) -> Poll<Result<T, LoadError>> {
        Poll::Ready(self(cx.token()))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/resource/loader.rs"]
mod tests;
