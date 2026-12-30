//! Shared `mirui-live` Live-Link host CLI library powering both `mircc live`
//! and the standalone `mirui-live` binary.

pub mod args;
pub mod build;
pub mod commands;
pub mod session;
pub mod ws;

pub use args::{
    CliLogLevel, CliPowerLevel, InputAction, LiveArgs, LiveCommand, LogsArgs, OnOff, PinArgs,
    StateAction, StateArgs, ThemeArgs, UploadArgs, WatchArgs,
};
pub use commands::{LiveIo, execute_with_session, run_live_args, run_standalone};
pub use session::{
    BridgeSession, DEFAULT_BRIDGE_WS_URL, DirectSession, LiveSession, LiveStreamEvent,
    ModelFieldEvent, UploadOutcome, UploadRequest, connect_session, probe_bridge,
};
