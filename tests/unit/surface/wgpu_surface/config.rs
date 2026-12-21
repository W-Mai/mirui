use super::*;

#[test]
fn explicit_modes_never_silently_fallback_and_invalid_sizes_fail() {
    let mut config = WgpuDeviceOptions::default();
    assert_eq!(
        config.select_present_mode(&[PresentMode::Fifo]),
        Ok(PresentMode::Fifo)
    );
    config.present_mode = Some(PresentMode::Immediate);
    assert_eq!(
        config.select_present_mode(&[PresentMode::Fifo]),
        Err(WgpuSurfaceError::UnsupportedPresentMode(
            PresentMode::Immediate
        ))
    );
    config.present_mode = Some(PresentMode::AutoNoVsync);
    assert_eq!(
        config.select_present_mode(&[PresentMode::Fifo]),
        Ok(PresentMode::AutoNoVsync)
    );
    config.maximum_frame_latency = 0;
    assert_eq!(
        config.validate(),
        Err(WgpuSurfaceError::InvalidFrameLatency)
    );
    config.maximum_frame_latency = 1;
    config.msaa = Msaa::Off;
    assert_eq!(config.validate(), Ok(()));
    for samples in [0, 1, 3, 32] {
        config.msaa = Msaa::Samples(samples);
        assert_eq!(
            config.validate(),
            Err(WgpuSurfaceError::UnsupportedSamples(u32::from(samples)))
        );
    }
}
