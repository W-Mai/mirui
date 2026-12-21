use super::*;

#[cfg(feature = "std")]
#[test]
fn third_party_hosts_keep_size_control_through_nested_surface_wrappers() {
    use crate::surface::{DisplayInfo, Surface};
    struct Host(SurfaceSizeHost);
    impl Surface for Host {
        fn display_info(&self) -> DisplayInfo {
            let (width, height) = self.0.control().state_untracked().actual;
            DisplayInfo {
                width,
                height,
                scale: crate::types::Fixed::ONE,
                format: crate::render::texture::ColorFormat::RGBA8888,
            }
        }
        fn size_control(&mut self) -> Option<SurfaceSizeControl> {
            Some(self.0.control())
        }
        fn flush(
            &mut self,
            _: crate::types::PhysicalRect,
        ) -> Result<(), crate::render::RenderError> {
            Ok(())
        }
        fn poll_event(&mut self) -> Option<crate::surface::InputEvent> {
            if let Some(request) = self.0.take_request() {
                self.0.complete(request, Ok(request.size()));
            }
            None
        }
    }
    let host = Host(SurfaceSizeHost::new(640, 480));
    let mut wrapped =
        crate::surface::slow::SlowSurface::new(crate::surface::slow::SlowSurface::new(host, 0), 0);
    let control = wrapped.size_control().unwrap();
    control.request_size(940, 480).unwrap();
    wrapped.poll_event();
    assert_eq!(wrapped.viewport().logical_size(), (940, 480));
    drop(wrapped);
    assert!(!control.state().available);
}

#[test]
fn requests_coalesce_and_old_completions_cannot_acknowledge_the_latest_intent() {
    let host = SurfaceSizeHost::new(640, 480);
    let control = host.control();
    control.request_size(940, 480).unwrap();
    let old = host.take_request().unwrap();
    assert_eq!(control.state().actual, (640, 480));
    control.request_size(1100, 600).unwrap();
    let latest = host.take_request().unwrap();
    host.defer(old);
    assert!(host.take_request().is_none());
    host.defer(latest);
    assert_eq!(host.take_request(), Some(latest));
    host.complete(old, Ok((940, 480)));
    assert_eq!(control.state().requested, Some((1100, 600)));
    host.complete(latest, Ok((1100, 600)));
    assert_eq!(control.state().actual, (1100, 600));
    assert_eq!(control.state().requested, None);
    assert!(host.take_request().is_none());
}

#[test]
fn cancellation_restriction_and_owner_retirement_are_observable() {
    let host = SurfaceSizeHost::new(640, 480);
    let control = host.control();
    assert_eq!(
        control.request_size(0, 480),
        Err(SurfaceSizeError::InvalidSize)
    );
    control.request_size(940, 480).unwrap();
    let old = host.take_request().unwrap();
    control.request_size(640, 480).unwrap();
    host.complete(old, Ok((940, 480)));
    assert_eq!(control.state().actual, (640, 480));
    assert_eq!(control.state().requested, Some((640, 480)));
    let closed = host.take_request().unwrap();
    host.complete(closed, Ok((640, 480)));
    control.request_size(1100, 480).unwrap();
    let request = host.take_request().unwrap();
    host.complete(request, Ok((900, 480)));
    assert_eq!(control.state().error, Some(SurfaceSizeError::Restricted));
    assert_eq!(control.state().actual, (900, 480));
    drop(host);
    assert!(!control.state().available);
    assert_eq!(
        control.request_size(940, 480),
        Err(SurfaceSizeError::Unavailable)
    );
}

#[test]
fn metadata_requests_and_feedback_reuse_their_storage() {
    let host = SurfaceSizeHost::new(640, 480);
    let control = host.control();
    for _ in 0..2 {
        assert_eq!(
            crate::test_support::tracked_allocations(|| {
                control.request_size(940, 480).unwrap();
                let request = host.take_request().unwrap();
                host.observe_size(940, 480);
                host.complete(request, Ok((940, 480)));
                control.request_size(640, 480).unwrap();
                let request = host.take_request().unwrap();
                host.complete(request, Ok((640, 480)));
            }),
            0
        );
    }
}
