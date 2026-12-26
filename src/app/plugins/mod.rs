#[cfg(feature = "audio")]
pub mod audio;
pub mod auto_suspend;
pub mod budget;
pub mod cache_report;
pub mod fps_summary;
#[cfg(feature = "gamepad")]
pub mod gamepad;
pub mod image_resources;
pub mod input_feedback;
pub mod keyboard_focus;
pub mod keymap;
pub mod perf_report;
#[cfg(feature = "persistence")]
mod persistence;
pub mod resources;
mod style_sheet;

#[cfg(feature = "persistence")]
pub use crate::core::persistence::PersistencePlugin;
#[cfg(feature = "audio")]
pub use audio::AudioPlugin;
pub use auto_suspend::AutoSuspendPlugin;
pub use budget::{BudgetReportPlugin, BudgetViolation};
pub use cache_report::{CacheReport, CacheReportPlugin};
pub use fps_summary::{FpsSummary, FpsSummaryPlugin};
#[cfg(feature = "gamepad")]
pub use gamepad::GamepadPlugin;
pub use image_resources::ImageResourcesPlugin;
pub use input_feedback::InputFeedbackPlugin;
pub use keyboard_focus::{ArrowFocus, KeyboardFocusPlugin};
pub use keymap::{
    KeyBinding, KeyChord, KeyStroke, KeymapPlugin, KeymapState, KeymapTriggered, MAX_CHORD_KEYS,
};
pub use perf_report::{
    PerfReport, PerfReportPlugin, PerfettoLineSink, SystemPerfSnapshot, SystemStat,
};
pub use resources::ResourcePlugin;
