use core::mem::size_of;

use super::*;
use crate::document::{CriticalAssumption, RelocationAssumption, ReservedBitsPolicy};

#[test]
fn encode_options_are_const_and_keep_layout_policy_explicit() {
    const DEFAULT: EncodeOptions = EncodeOptions::new();
    const FORCED: EncodeOptions = EncodeOptions::new().with_layout_policy(LayoutPolicy::ForceChunk);

    assert_eq!(DEFAULT.layout_policy(), LayoutPolicy::PreserveOrPromote);
    assert_eq!(EncodeOptions::default(), DEFAULT);
    assert_eq!(FORCED.layout_policy(), LayoutPolicy::ForceChunk);
}

const POLICY: SourcePolicy = SourcePolicy::new(
    crate::ChunkType::META,
    RawChunkPolicy {
        relocation: RelocationAssumption::AssumeRelocatable,
        critical_semantics: CriticalAssumption::AssumeCriticalUnderstood,
        reserved_flag_bits: ReservedBitsPolicy::Preserve,
    },
);

#[test]
fn default_and_host_profiles_are_explicit_and_const_constructible() {
    const DEFAULT: OpenOptions<'static> = OpenOptions::new();
    const HOST: OpenOptions<'static> = OpenOptions::host();

    assert_eq!(DEFAULT.max_chunks(), 256);
    assert_eq!(*DEFAULT.payload_limits(), PayloadLimits::EMBEDDED);
    assert_eq!(DEFAULT.trailing_bytes_policy(), TrailingBytesPolicy::Reject);
    assert!(DEFAULT.source_policies().is_empty());
    assert_eq!(OpenOptions::default(), DEFAULT);

    assert_eq!(HOST.max_chunks(), 4_096);
    assert_eq!(*HOST.payload_limits(), PayloadLimits::HOST);
    assert_eq!(HOST.trailing_bytes_policy(), TrailingBytesPolicy::Reject);
    assert!(HOST.source_policies().is_empty());
}

#[test]
fn builders_retain_the_borrowed_policy_slice_without_allocation() {
    const POLICIES: [SourcePolicy; 1] = [POLICY];
    const OPTIONS: OpenOptions<'static> = OpenOptions::new()
        .with_max_chunks(17)
        .with_payload_limits(&PayloadLimits::HOST)
        .with_trailing_bytes(TrailingBytesPolicy::Preserve)
        .with_source_policies(&POLICIES);

    assert_eq!(OPTIONS.max_chunks(), 17);
    assert_eq!(*OPTIONS.payload_limits(), PayloadLimits::HOST);
    assert_eq!(
        OPTIONS.trailing_bytes_policy(),
        TrailingBytesPolicy::Preserve
    );
    assert_eq!(OPTIONS.source_policies(), &POLICIES);
    assert_eq!(OPTIONS.source_policies().as_ptr(), POLICIES.as_ptr());
    assert!(size_of::<SourcePolicy>() <= 8);
    // Includes inline media limits, positioned glyphs and a 64-bit raster work budget.
    #[cfg(target_pointer_width = "32")]
    assert!(size_of::<OpenOptions<'_>>() <= 88);
    #[cfg(target_pointer_width = "64")]
    assert!(size_of::<OpenOptions<'_>>() <= 120);
}
