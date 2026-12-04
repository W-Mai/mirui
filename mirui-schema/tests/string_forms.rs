//! Pins the comma-separated descriptor strings carried by page transitions.

use mirui_schema::anim::{AnimTransitionSpec, PresenceSpec};

const TRANSITION: AnimTransitionSpec = AnimTransitionSpec {
    kind_or_ease: 1,
    pad: 0,
    duration_ms: 200,
    param_raw: -3,
};

const PRESENCE: PresenceSpec = PresenceSpec {
    transition: TRANSITION,
    mask: 63,
    translate_x_raw: 4,
    translate_y_raw: 5,
    scale_x_raw: 6,
    scale_y_raw: 7,
    rotate_deg_raw: 8,
    opacity: 9,
};

#[test]
fn field_order_is_stable() {
    assert_eq!(TRANSITION.to_string(), "1,200,-3");
    assert_eq!(PRESENCE.to_string(), "1,200,-3,63,4,5,6,7,8,9");
    assert_eq!("1,200,-3".parse(), Ok(TRANSITION));
    assert_eq!("1,200,-3,63,4,5,6,7,8,9".parse(), Ok(PRESENCE));
}

#[test]
fn field_count_and_range_are_enforced() {
    for source in ["1,200", "1,200,-3,0", "256,200,0", "1,200,x"] {
        assert!(source.parse::<AnimTransitionSpec>().is_err(), "{source}");
    }
    for source in ["1,200,-3,63,4,5,6,7,8", "1,200,-3,63,4,5,6,7,8,9,0"] {
        assert!(source.parse::<PresenceSpec>().is_err(), "{source}");
    }
}
