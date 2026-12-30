use std::path::Path;
use std::time::Duration;

use super::*;

#[test]
fn bridge_fallback_is_allowed_only_for_auto_or_serial_ports() {
    assert!(allows_bridge_fallback(None));
    assert!(allows_bridge_fallback(Some("auto")));
    assert!(allows_bridge_fallback(Some("/dev/ttyUSB0")));
    assert!(allows_bridge_fallback(Some("serial:///dev/ttyUSB0")));
    assert!(!allows_bridge_fallback(Some("tcp://10.0.0.5:4175")));
}

#[test]
fn noise_serial_port_filter_hides_virtual_and_bluetooth_ports() {
    assert!(discover::is_noise_serial_port(Path::new(
        "/dev/cu.Bluetooth-Incoming-Port"
    )));
    assert!(discover::is_noise_serial_port(Path::new(
        "/dev/cu.debug-console"
    )));
    assert!(discover::is_noise_serial_port(Path::new(
        "/dev/cu.wlan-debug"
    )));
    assert!(!discover::is_noise_serial_port(Path::new(
        "/dev/cu.usbmodem14201"
    )));
    assert!(!discover::is_noise_serial_port(Path::new("/dev/ttyACM0")));
}

#[test]
fn device_selector_resolves_explicit_schemes_and_paths() {
    let t = Duration::from_millis(50);
    assert_eq!(
        discover::resolve_device_selector("auto", t).unwrap(),
        discover::ResolvedTarget::Uri("auto".into())
    );
    assert_eq!(
        discover::resolve_device_selector("ws://127.0.0.1:4174", t).unwrap(),
        discover::ResolvedTarget::Bridge("ws://127.0.0.1:4174".into())
    );
    assert_eq!(
        discover::resolve_device_selector("tcp://127.0.0.1:4175", t).unwrap(),
        discover::ResolvedTarget::Uri("tcp://127.0.0.1:4175".into())
    );
    assert_eq!(
        discover::resolve_device_selector("/dev/cu.usbmodem101", t).unwrap(),
        discover::ResolvedTarget::Uri("/dev/cu.usbmodem101".into())
    );
}

#[test]
fn fuzzy_serial_selector_ignores_dev_and_cu_directory_prefixes() {
    let p = Path::new("/dev/cu.usbmodem14201");
    assert!(!discover::serial_port_matches_selector(p, "dev"));
    assert!(!discover::serial_port_matches_selector(p, "cu"));
    assert!(discover::serial_port_matches_selector(p, "14201"));
    assert!(discover::serial_port_matches_selector(p, "usbmodem14201"));
}
