use super::*;
use crate::core::reactive::Effect;
use core::cell::Cell;

#[test]
fn request_toggle_complete_and_observe_update_state_reactively() {
    let mut world = crate::ecs::World::new();
    let host = WindowModeHost::new(WindowMode::Windowed);
    let control = host.control();

    let observed = Rc::new(Cell::new(WindowMode::Windowed));
    let observed_eff = observed.clone();
    let control_eff = control.clone();
    let _effect = Effect::new(move || {
        observed_eff.set(control_eff.state().actual);
    });

    assert!(!control.is_fullscreen());
    assert_eq!(
        control.toggle_fullscreen(),
        Ok(WindowMode::FullscreenDesktop)
    );
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::FullscreenDesktop)
    );
    let req = host.take_request().expect("pending mode request");
    assert_eq!(req.mode(), WindowMode::FullscreenDesktop);
    assert!(host.take_request().is_none());

    host.complete(req, Ok(WindowMode::FullscreenDesktop));
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(control.is_fullscreen());
    assert_eq!(observed.get(), WindowMode::FullscreenDesktop);
    assert_eq!(control.state_untracked().requested, None);
    assert_eq!(control.state_untracked().error, None);

    // External exit (e.g. Esc in browser fullscreen) updates actual state cleanly.
    host.observe_mode(WindowMode::Windowed);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(!control.is_fullscreen());
    assert_eq!(observed.get(), WindowMode::Windowed);
}

#[test]
fn superseded_requests_and_dropped_host_fail_cleanly() {
    let host = WindowModeHost::new(WindowMode::Windowed);
    let control = host.control();

    control.request_mode(WindowMode::FullscreenDesktop).unwrap();
    let stale = host.take_request().unwrap();
    control.request_mode(WindowMode::Windowed).unwrap();
    // Completing stale request must not overwrite newer request.
    host.complete(stale, Err(WindowModeError::Backend));
    assert_eq!(control.state_untracked().error, None);
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::Windowed)
    );

    let fresh = host.take_request().unwrap();
    host.complete(fresh, Ok(WindowMode::Windowed));
    assert_eq!(control.state_untracked().requested, None);

    drop(host);
    assert_eq!(
        control.request_mode(WindowMode::FullscreenDesktop),
        Err(WindowModeError::Unavailable)
    );
    assert_eq!(
        control.toggle_fullscreen(),
        Err(WindowModeError::Unavailable)
    );
    assert!(!control.state_untracked().available);
}

#[test]
fn dropping_host_publishes_unavailable_reactively() {
    let mut world = crate::ecs::World::new();
    let host = WindowModeHost::new(WindowMode::Windowed);
    let control = host.control();

    let available = Rc::new(Cell::new(true));
    let available_eff = available.clone();
    let control_eff = control.clone();
    let _effect = Effect::new(move || {
        available_eff.set(control_eff.state().available);
    });
    assert!(available.get());

    drop(host);
    crate::core::reactive::flush_signal_dirty(&mut world);
    assert!(!available.get());
    assert!(!control.state_untracked().available);
    assert_eq!(
        control.state_untracked().error,
        Some(WindowModeError::Unavailable)
    );
}

#[test]
fn async_window_mode_stays_pending_until_host_observes_transition() {
    let mut host = WindowModeHost::new(WindowMode::Windowed);
    let mut tracker = WinitWindowModeTracker::default();
    let control = host.control();
    let t0 = web_time::Instant::now();
    let timeout = ASYNC_WINDOW_MODE_TIMEOUT;

    control.request_mode(WindowMode::FullscreenDesktop).unwrap();
    let mut submitted = None;
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0,
        timeout,
        |mode| {
            submitted = Some(mode);
            Ok(())
        },
    );
    assert_eq!(submitted, Some(WindowMode::FullscreenDesktop));
    // Async host (e.g. macOS/Wayland) has not transitioned yet: keep requested pending!
    assert_eq!(control.state_untracked().actual, WindowMode::Windowed);
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::FullscreenDesktop)
    );

    // Next service tick before OS finishes animating must neither re-submit nor clear pending.
    submitted = None;
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0 + ::core::time::Duration::from_millis(200),
        timeout,
        |mode| {
            submitted = Some(mode);
            Ok(())
        },
    );
    assert_eq!(submitted, None);
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::FullscreenDesktop)
    );

    // Once Resized / next service tick observes FullscreenDesktop, pending reconciles cleanly.
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::FullscreenDesktop,
        t0 + ::core::time::Duration::from_millis(400),
        timeout,
        |_| panic!("no pending request should be submitted on observation"),
    );
    assert_eq!(
        control.state_untracked().actual,
        WindowMode::FullscreenDesktop
    );
    assert_eq!(control.state_untracked().requested, None);

    // Failing submission reports error immediately.
    control.request_mode(WindowMode::Windowed).unwrap();
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::FullscreenDesktop,
        t0 + ::core::time::Duration::from_millis(500),
        timeout,
        |_| Err(WindowModeError::Backend),
    );
    assert_eq!(
        control.state_untracked().error,
        Some(WindowModeError::Backend)
    );
    assert_eq!(control.state_untracked().requested, None);
}

#[test]
fn async_window_mode_times_out_when_host_ignores_fullscreen_and_unblocks_retry() {
    let mut host = WindowModeHost::new(WindowMode::Windowed);
    let mut tracker = WinitWindowModeTracker::default();
    let control = host.control();
    let t0 = web_time::Instant::now();
    let timeout = ASYNC_WINDOW_MODE_TIMEOUT;

    control.request_mode(WindowMode::FullscreenDesktop).unwrap();
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0,
        timeout,
        |_| Ok(()),
    );
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::FullscreenDesktop)
    );

    // Still within timeout window: keep waiting.
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0 + ::core::time::Duration::from_millis(1_500),
        timeout,
        |_| panic!("should not re-submit while in flight"),
    );
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::FullscreenDesktop)
    );
    assert_eq!(control.state_untracked().error, None);

    // Once timeout elapses without OS transitioning, fail cleanly and unblock toggle/retry.
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0 + timeout,
        timeout,
        |_| panic!("should time out instead of re-submitting"),
    );
    assert_eq!(control.state_untracked().actual, WindowMode::Windowed);
    assert_eq!(control.state_untracked().requested, None);
    assert_eq!(
        control.state_untracked().error,
        Some(WindowModeError::Backend)
    );

    // Subsequent toggle_fullscreen is unblocked and submits a fresh request.
    assert_eq!(
        control.toggle_fullscreen(),
        Ok(WindowMode::FullscreenDesktop)
    );
    let mut retried = None;
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0 + timeout + ::core::time::Duration::from_millis(100),
        timeout,
        |mode| {
            retried = Some(mode);
            Ok(())
        },
    );
    assert_eq!(retried, Some(WindowMode::FullscreenDesktop));
}

#[test]
fn observe_mode_does_not_drop_queued_cancellation_while_transition_in_flight() {
    let mut host = WindowModeHost::new(WindowMode::Windowed);
    let mut tracker = WinitWindowModeTracker::default();
    let control = host.control();
    let t0 = web_time::Instant::now();
    let timeout = ASYNC_WINDOW_MODE_TIMEOUT;

    control.request_mode(WindowMode::FullscreenDesktop).unwrap();
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0,
        timeout,
        |_| Ok(()),
    );
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::FullscreenDesktop)
    );

    // Cancel back to Windowed while FullscreenDesktop is still in flight.
    control.request_mode(WindowMode::Windowed).unwrap();
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::Windowed)
    );

    // Observing Windowed before servicing the queued cancellation must NOT drop it.
    tracker.observe(&host, WindowMode::Windowed);
    assert_eq!(
        control.state_untracked().requested,
        Some(WindowMode::Windowed)
    );

    let mut submitted = None;
    service_async_window_mode(
        &mut tracker,
        &mut host,
        WindowMode::Windowed,
        t0 + ::core::time::Duration::from_millis(50),
        timeout,
        |mode| {
            submitted = Some(mode);
            Ok(())
        },
    );
    assert_eq!(submitted, Some(WindowMode::Windowed));

    // Once observed as Windowed after submitting cancellation, state settles cleanly.
    tracker.observe(&host, WindowMode::Windowed);
    assert_eq!(control.state_untracked().actual, WindowMode::Windowed);
    assert_eq!(control.state_untracked().requested, None);
    assert_eq!(control.state_untracked().error, None);
}

#[test]
fn take_request_if_defers_fullscreen_while_servicing_windowed() {
    let host = WindowModeHost::new(WindowMode::Windowed);
    let control = host.control();

    control.request_mode(WindowMode::FullscreenDesktop).unwrap();
    assert!(
        host.take_request_if(|mode| mode == WindowMode::Windowed)
            .is_none()
    );
    // Request remains queued for the next user gesture.
    assert_eq!(
        host.take_request().map(WindowModeRequest::mode),
        Some(WindowMode::FullscreenDesktop)
    );

    host.observe_mode(WindowMode::FullscreenDesktop);
    control.request_mode(WindowMode::Windowed).unwrap();
    let exit_req = host
        .take_request_if(|mode| mode == WindowMode::Windowed)
        .expect("programmatic exit should service without user gesture");
    assert_eq!(exit_req.mode(), WindowMode::Windowed);
}

#[test]
fn window_mode_requests_and_completions_do_not_allocate() {
    let host = WindowModeHost::new(WindowMode::Windowed);
    let control = host.control();
    for _ in 0..2 {
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                control.request_mode(WindowMode::FullscreenDesktop).unwrap();
                let req = host.take_request().unwrap();
                host.complete(req, Ok(WindowMode::FullscreenDesktop));
                control.request_mode(WindowMode::Windowed).unwrap();
                let req = host.take_request().unwrap();
                host.complete(req, Ok(WindowMode::Windowed));
            }),
            0
        );
    }
}

#[test]
fn complete_err_followed_by_observe_mode_preserves_both_error_and_actual_mode() {
    let host = WindowModeHost::new(WindowMode::Windowed);
    let control = host.control();

    control.request_mode(WindowMode::FullscreenDesktop).unwrap();
    let req = host.take_request().unwrap();
    host.complete(req, Err(WindowModeError::Backend));
    host.observe_mode(WindowMode::FullscreenDesktop);

    let state = control.state_untracked();
    assert_eq!(state.actual, WindowMode::FullscreenDesktop);
    assert_eq!(state.requested, None);
    assert_eq!(state.error, Some(WindowModeError::Backend));
}
