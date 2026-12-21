use super::BackbufferInvalidation;
use crate::types::Fixed;

#[test]
fn initial_and_changed_backing_stores_require_one_full_frame() {
    let state = BackbufferInvalidation::new((480, 320, Fixed::ONE));
    assert!(state.needs_redraw());
    assert!(state.needs_redraw());
    state.acknowledge();
    assert!(!state.needs_redraw());

    state.observe((480, 320, Fixed::ONE), false);
    assert!(!state.needs_redraw());

    state.observe((640, 320, Fixed::ONE), false);
    assert!(state.needs_redraw());
    assert!(state.needs_redraw());
    state.acknowledge();
    assert!(!state.needs_redraw());

    state.observe((640, 320, Fixed::from_int(2)), false);
    assert!(state.needs_redraw());

    state.observe((640, 320, Fixed::from_int(2)), true);
    assert!(state.needs_redraw());
    state.acknowledge();
    assert!(!state.needs_redraw());
}
