use super::PayloadLimits;
use crate::ChunkType;

/// Handling for bytes after the MIRX logical file boundary.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TrailingBytesPolicy {
    #[default]
    Reject,
    Preserve,
}

/// Handling for unrecognized `CRITICAL` chunks while opening a MIRX source.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UnknownCriticalPolicy {
    /// Reject unrecognized `CRITICAL` chunks with [`super::ReadError::UnknownCriticalChunk`].
    #[default]
    Reject,
    /// Allow unrecognized `CRITICAL` chunks (intended for diagnostic inspectors).
    Allow,
}

/// Limits and preservation policy applied while opening a MIRX source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadOptions<'p> {
    payload_limits: PayloadLimits,
    critical_chunks: &'p [ChunkType],
    max_chunks: u16,
    trailing_bytes: TrailingBytesPolicy,
    unknown_critical: UnknownCriticalPolicy,
}

impl<'p> ReadOptions<'p> {
    pub const DEFAULT_MAX_CHUNKS: u16 = 256;
    pub const HOST_MAX_CHUNKS: u16 = 4_096;

    pub const fn new() -> Self {
        Self {
            payload_limits: PayloadLimits::EMBEDDED,
            critical_chunks: &[],
            max_chunks: Self::DEFAULT_MAX_CHUNKS,
            trailing_bytes: TrailingBytesPolicy::Reject,
            unknown_critical: UnknownCriticalPolicy::Reject,
        }
    }

    /// Creates an explicit larger profile for host-side tools and applications.
    pub const fn host() -> Self {
        Self {
            payload_limits: PayloadLimits::HOST,
            critical_chunks: &[],
            max_chunks: Self::HOST_MAX_CHUNKS,
            trailing_bytes: TrailingBytesPolicy::Reject,
            unknown_critical: UnknownCriticalPolicy::Reject,
        }
    }

    pub const fn with_max_chunks(mut self, max_chunks: u16) -> Self {
        self.max_chunks = max_chunks;
        self
    }

    pub const fn max_chunks(&self) -> u16 {
        self.max_chunks
    }

    pub const fn with_payload_limits(mut self, limits: &PayloadLimits) -> Self {
        self.payload_limits = *limits;
        self
    }

    pub const fn payload_limits(&self) -> &PayloadLimits {
        &self.payload_limits
    }

    pub const fn with_trailing_bytes(mut self, policy: TrailingBytesPolicy) -> Self {
        self.trailing_bytes = policy;
        self
    }

    pub const fn trailing_bytes_policy(&self) -> TrailingBytesPolicy {
        self.trailing_bytes
    }

    /// Declares additional `CRITICAL` chunk types recognized by the caller.
    pub const fn with_critical_chunks(mut self, chunks: &'p [ChunkType]) -> Self {
        self.critical_chunks = chunks;
        self
    }

    pub const fn critical_chunks(&self) -> &'p [ChunkType] {
        self.critical_chunks
    }

    /// Configures handling of unrecognized `CRITICAL` chunks.
    pub const fn with_unknown_critical(mut self, policy: UnknownCriticalPolicy) -> Self {
        self.unknown_critical = policy;
        self
    }

    /// Allows opening files that contain unrecognized `CRITICAL` chunks.
    ///
    /// Intended for container inspectors and diagnostic tooling.
    pub const fn allow_unknown_critical(self) -> Self {
        self.with_unknown_critical(UnknownCriticalPolicy::Allow)
    }

    pub const fn unknown_critical_policy(&self) -> UnknownCriticalPolicy {
        self.unknown_critical
    }
}

impl Default for ReadOptions<'_> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/reader/options.rs"]
mod tests;
