use super::*;

#[test]
fn host_builder_and_monitor_refresh_periods() {
    let host = SoftbufferHost::builder()
        .title("Preview")
        .size(640, 480)
        .resizable(false)
        .min_size(160, 120)
        .max_size(1920, 1080)
        .window_mode(WindowMode::FullscreenDesktop)
        .window_chrome(crate::surface::WindowChrome::integrated_height(40))
        .redraw_strategy(RedrawStrategy::BoundingBox);
    assert_eq!(host.window.title, "Preview");
    assert_eq!((host.window.width, host.window.height), (640, 480));
    assert!(!host.window.resizable);
    assert_eq!(host.window.min_size, Some((160, 120)));
    assert_eq!(host.window.max_size, Some((1920, 1080)));
    assert_eq!(host.window.mode, WindowMode::FullscreenDesktop);
    assert_eq!(
        host.window.chrome,
        crate::surface::WindowChrome::integrated_height(40)
    );
    assert_eq!(host.redraw_strategy, RedrawStrategy::BoundingBox);

    // 120 Hz ProMotion -> 8_333_333 ns; 144 Hz -> 6_944_444 ns; unreported -> 60 Hz.
    assert_eq!(
        refresh_period_from_millihertz(Some(120_000)),
        Duration::from_nanos(8_333_333)
    );
    assert_eq!(
        refresh_period_from_millihertz(Some(144_000)),
        Duration::from_nanos(6_944_444)
    );
    assert_eq!(
        refresh_period_from_millihertz(None),
        Duration::from_nanos(16_666_666)
    );
}

#[test]
fn phase_deadline_eliminates_jitter_drift_and_reanchors_after_stall() {
    let t0 = Instant::now();
    let period = Duration::from_nanos(8_333_333); // 120 Hz

    // First frame anchors to t0 + period even if render took time after t0.
    let d1 = next_phase_deadline(None, t0, period);
    assert_eq!(d1, t0 + period);

    // OS wakes 300 us late: next deadline still steps cleanly from d1 (zero drift!).
    let late_wake = d1 + Duration::from_micros(300);
    let d2 = next_phase_deadline(Some(d1), late_wake, period);
    assert_eq!(d2, t0 + period * 2);

    // Multi-frame stall (>= 1 period late) re-anchors to stall_end + period.
    let stall_wake = d2 + Duration::from_millis(40);
    let d3 = next_phase_deadline(Some(d2), stall_wake, period);
    assert_eq!(d3, stall_wake + period);
}

#[test]
fn zero_window_size_returns_invalid_size() {
    let err = SoftbufferHost::new("test", 0, 100)
        .run(|surface| App::new(surface))
        .unwrap_err();
    assert_eq!(err, SoftbufferError::InvalidSize);
}

#[test]
fn softbuffer_host_accepts_custom_renderer_factory() {
    let err = SoftbufferHost::new("test", 0, 100)
        .run(|surface| App::builder(surface).affine().build())
        .unwrap_err();
    assert_eq!(err, SoftbufferError::InvalidSize);
}
