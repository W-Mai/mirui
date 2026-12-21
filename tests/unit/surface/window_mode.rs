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
