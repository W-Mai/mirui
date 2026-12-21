use super::*;

#[test]
fn placements_expose_access_without_invalid_combinations() {
    assert!(MemoryPlacement::Flash.is_cpu_readable());
    assert!(!MemoryPlacement::Flash.is_cpu_writable());
    assert!(!MemoryPlacement::Flash.is_device_visible());
    assert!(MemoryPlacement::SharedCoherent.is_device_visible());
    assert!(MemoryPlacement::SharedNoncoherent.requires_explicit_sync());
    assert!(!MemoryPlacement::Device.is_cpu_readable());
}

#[test]
fn request_reports_directional_cache_boundaries() {
    let request = DecodeRequest::default()
        .with_input(MemoryPlacement::SharedNoncoherent)
        .with_output(MemoryPlacement::SharedNoncoherent);
    assert_eq!(request.input_sync(), CacheSync::InvalidateBeforeRead);
    assert_eq!(request.output_sync(), CacheSync::CleanAfterWrite);
    assert_eq!(request.validate_reconstruction(), Ok(()));
}

#[test]
fn reconstruction_rejects_unreachable_buffers_and_other_execution() {
    assert_eq!(
        DecodeRequest::default()
            .with_execution(DecodeExecution::Compute)
            .validate_reconstruction(),
        Err(DecodeRequestError::UnsupportedExecution(
            DecodeExecution::Compute
        ))
    );
    assert_eq!(
        DecodeRequest::default()
            .with_input(MemoryPlacement::Device)
            .validate_reconstruction(),
        Err(DecodeRequestError::InputNotReadable(
            MemoryPlacement::Device
        ))
    );
    assert_eq!(
        DecodeRequest::default()
            .with_output(MemoryPlacement::Flash)
            .validate_reconstruction(),
        Err(DecodeRequestError::OutputNotWritable(
            MemoryPlacement::Flash
        ))
    );
    assert_eq!(
        DecodeRequest::default()
            .with_workspace(MemoryPlacement::Device)
            .validate_reconstruction(),
        Err(DecodeRequestError::WorkspaceNotWritable(
            MemoryPlacement::Device
        ))
    );
    assert!(crate::ByteAlignment::new(3).is_err());
}
