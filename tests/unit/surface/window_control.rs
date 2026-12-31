use super::*;
use crate::surface::{WindowChrome, WindowChromeInsets};
use crate::types::Fixed;

#[test]
fn window_control_coalesces_title_and_drains_actions() {
    let host = WindowControlHost::new(WindowState {
        focused: true,
        chrome: WindowChrome::integrated_height(40),
        chrome_insets: WindowChromeInsets {
            titlebar_height: Fixed::from_int(40),
            leading: Fixed::from_int(78),
            trailing: Fixed::ZERO,
        },
        ..WindowState::default()
    });
    let ctrl = host.control();
    assert!(!host.has_pending());
    assert!(ctrl.state_untracked().available);
    assert!(ctrl.is_focused());
    assert_eq!(ctrl.chrome_insets().titlebar_height, Fixed::from_int(40));
    assert_eq!(ctrl.chrome_insets().leading, Fixed::from_int(78));

    ctrl.set_title("First");
    ctrl.set_title("Second");
    ctrl.minimize();
    ctrl.set_maximized(true);
    ctrl.toggle_maximize();
    ctrl.start_drag();
    ctrl.start_resize(ResizeEdge::SouthEast);
    ctrl.request_close();
    assert!(host.has_pending());

    assert_eq!(host.take_title().as_deref(), Some("Second"));
    assert_eq!(host.take_title(), None);
    assert!(host.take_minimize());
    assert!(!host.take_minimize());
    assert_eq!(host.take_maximize(), Some(MaximizeRequest::Toggle));
    assert_eq!(host.take_maximize(), None);
    ctrl.titlebar_double_click();
    assert_eq!(
        host.take_maximize(),
        Some(MaximizeRequest::TitlebarDoubleClick)
    );
    assert_eq!(host.take_maximize(), None);
    assert!(host.take_drag());
    assert!(!host.take_drag());
    assert_eq!(host.take_resize(), Some(ResizeEdge::SouthEast));
    assert_eq!(host.take_resize(), None);
    assert!(host.take_close());
    assert!(!host.take_close());
    assert!(!host.has_pending());
}

#[test]
fn window_control_publishes_state_and_marks_unavailable_on_drop() {
    let host = WindowControlHost::new(WindowState::default());
    let ctrl = host.control();

    host.observe_state(|state| {
        state.focused = true;
        state.maximized = true;
        state.fullscreen = false;
    });
    assert!(ctrl.is_focused());
    assert!(ctrl.is_maximized());
    assert!(!ctrl.is_fullscreen());

    ctrl.set_title("Ignored after drop");
    ctrl.start_drag();
    drop(host);

    let after = ctrl.state_untracked();
    assert!(!after.available);
    // Calls after drop are silent no-ops and do not panic.
    ctrl.set_title("After drop");
    ctrl.toggle_maximize();
    ctrl.titlebar_double_click();
    ctrl.minimize();
    ctrl.request_close();
    ctrl.start_drag();
    ctrl.start_resize(ResizeEdge::North);
}

#[test]
fn window_chrome_constructors_and_effective_heights() {
    assert_eq!(WindowChrome::Standard.effective_titlebar_height(), 0);
    assert_eq!(WindowChrome::borderless().effective_titlebar_height(), 0);
    assert_eq!(
        WindowChrome::integrated().effective_titlebar_height(),
        WindowChrome::DEFAULT_TITLEBAR_HEIGHT
    );
    assert_eq!(
        WindowChrome::integrated_height(44).effective_titlebar_height(),
        44
    );
    assert_eq!(
        WindowChrome::integrated_height(0).effective_titlebar_height(),
        WindowChrome::DEFAULT_TITLEBAR_HEIGHT
    );
    assert_eq!(
        WindowChrome::integrated_with_offset(42, 16, 14),
        WindowChrome::Integrated {
            titlebar_height: Some(42),
            traffic_light_offset: Some((16, 14)),
        }
    );
    assert!(WindowChromeInsets::ZERO.is_zero());
}
