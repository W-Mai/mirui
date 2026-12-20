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
mod tests {
    use core::mem::size_of;

    use super::*;

    #[test]
    fn embedded_payload_limits_are_the_default() {
        let options = ReadOptions::default();
        assert_eq!(*options.payload_limits(), PayloadLimits::EMBEDDED);
        assert_eq!(options.max_chunks(), ReadOptions::DEFAULT_MAX_CHUNKS);
        assert_eq!(options.trailing_bytes_policy(), TrailingBytesPolicy::Reject);
        assert_eq!(
            options.unknown_critical_policy(),
            UnknownCriticalPolicy::Reject
        );
        assert!(options.critical_chunks().is_empty());

        let host = ReadOptions::host();
        assert_eq!(*host.payload_limits(), PayloadLimits::HOST);
        assert_eq!(host.max_chunks(), ReadOptions::HOST_MAX_CHUNKS);
        assert_eq!(
            host.allow_unknown_critical().unknown_critical_policy(),
            UnknownCriticalPolicy::Allow
        );
    }

    #[test]
    fn payload_limits_compose_with_structural_options() {
        const CRIT: [ChunkType; 1] = [ChunkType::from_tag(*b"AB").unwrap()];
        let custom = PayloadLimits::HOST.with_max_decoded_bytes(512);
        let options = ReadOptions::new()
            .with_max_chunks(7)
            .with_payload_limits(&custom)
            .with_trailing_bytes(TrailingBytesPolicy::Preserve)
            .with_critical_chunks(&CRIT);
        assert_eq!(options.max_chunks(), 7);
        assert_eq!(*options.payload_limits(), custom);
        assert_eq!(
            options.trailing_bytes_policy(),
            TrailingBytesPolicy::Preserve
        );
        assert_eq!(options.critical_chunks(), &CRIT);
        #[cfg(target_pointer_width = "32")]
        assert!(size_of::<ReadOptions<'_>>() <= 96);
        #[cfg(target_pointer_width = "64")]
        assert!(size_of::<ReadOptions<'_>>() <= 128);
    }
}
