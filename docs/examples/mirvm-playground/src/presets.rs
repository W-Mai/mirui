pub const TELEMETRY_HUD: &str = include_str!("presets/telemetry_hud.rs");
pub const TRACK_HUD: &str = include_str!("presets/track_hud.rs");
pub const MOTION_LAB: &str = include_str!("presets/motion_lab.rs");
pub const ECS_LAB: &str = include_str!("presets/ecs_lab.rs");
pub const NEARBY: &str = include_str!("presets/nearby.rs");
pub const PACE_FILES: &[(&str, &str)] = &[
    ("lib.rs", include_str!("presets/pace/lib.rs")),
    ("session.rs", include_str!("presets/pace/session.rs")),
    ("controls.rs", include_str!("presets/pace/controls.rs")),
    ("dashboard.rs", include_str!("presets/pace/dashboard.rs")),
    ("activity.rs", include_str!("presets/pace/activity.rs")),
    ("tune.rs", include_str!("presets/pace/tune.rs")),
    ("compact.rs", include_str!("presets/pace/compact.rs")),
];
pub const ORBIT_CONSOLE: &str = include_str!("presets/orbit_console.rs");
pub const TABBAR_WIDGETS: &str = include_str!("presets/tabbar_widgets.rs");
pub const CHIMES: &str = include_str!("presets/chimes.rs");
pub const GLASS_THEME: &str = include_str!("presets/glass_theme.rs");
pub const THREE_BODY: &str = include_str!("presets/three_body.rs");
pub const FLIGHT_PID_FILES: &[(&str, &str)] = &[
    ("mirvm.toml", include_str!("presets/flight_pid/mirvm.toml")),
    ("lib.rs", include_str!("presets/flight_pid/lib.rs")),
    ("control.rs", include_str!("presets/flight_pid/control.rs")),
    ("terrain.rs", include_str!("presets/flight_pid/terrain.rs")),
    ("scope.rs", include_str!("presets/flight_pid/scope.rs")),
];
