#[test]
fn sdl_native_clipboard_requires_a_supported_display_protocol() {
    for driver in ["x11", "wayland"] {
        assert!(super::sdl_native_driver(driver));
    }
    for driver in [
        "KMSDRM",
        "kmsdrm",
        "directfb",
        "vivante",
        "dummy",
        "offscreen",
        "",
        "unknown",
    ] {
        assert!(!super::sdl_native_driver(driver));
    }
}
