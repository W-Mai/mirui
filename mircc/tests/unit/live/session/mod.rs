use super::*;

#[test]
fn bridge_fallback_is_allowed_only_for_auto_or_serial_ports() {
    assert!(allows_bridge_fallback(None));
    assert!(allows_bridge_fallback(Some("auto")));
    assert!(allows_bridge_fallback(Some("/dev/ttyUSB0")));
    assert!(allows_bridge_fallback(Some("serial:///dev/ttyUSB0")));
    assert!(!allows_bridge_fallback(Some("tcp://10.0.0.5:4175")));
}
