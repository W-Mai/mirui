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
