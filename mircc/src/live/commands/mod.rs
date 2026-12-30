//! Modular command handlers for `mircc live` and standalone `mirui-live`.
//!
//! Each subcommand lives in its own focused file under `commands/`, while
//! shared CLI parsing and dispatch live here and in [`parse`].

mod caps;
mod crash;
mod devices;
mod diag;
mod info;
mod input;
mod layout;
mod locale;
mod logs;
mod mrapi;
mod node;
mod parse;
mod perf;
mod pin;
mod playback;
mod power;
mod preview;
mod screenshot;
mod state;
mod theme;
mod trace;
mod upload;
mod watch;
mod xray;

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;

use super::args::{LiveArgs, LiveCommand, StandaloneLiveCli};
use super::build::default_cache_root;
use super::session::{LiveSession, connect_session};

/// Output writers injected into command execution so CLI output is 100% testable.
pub struct LiveIo<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

/// Entrypoint for the standalone `mirui-live` binary.
pub fn run_standalone() -> ExitCode {
    let cli = StandaloneLiveCli::parse();
    run_live_args(cli.live)
}

/// Entrypoint shared by `mircc live <subcmd>` and `mirui-live <subcmd>`.
pub fn run_live_args(args: LiveArgs) -> ExitCode {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let mut io_ctx = LiveIo {
        out: &mut stdout,
        err: &mut stderr,
    };
    let timeout = Duration::from_millis(args.timeout_ms.max(200));
    let cache_root = default_cache_root();

    let result = if let LiveCommand::Devices(dev_args) = &args.command {
        devices::run(
            dev_args,
            args.bridge.as_deref(),
            timeout,
            args.json,
            &mut io_ctx,
        )
    } else {
        match connect_session(
            args.device.as_deref(),
            args.bridge.as_deref(),
            timeout,
            Some(cache_root.clone()),
        ) {
            Ok(mut session) => execute_with_session(
                &args.command,
                session.as_mut(),
                &cache_root,
                timeout,
                args.json,
                &mut io_ctx,
            ),
            Err(err) => Err(err),
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let _ = writeln!(io_ctx.err, "error: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Execute any connected [`LiveCommand`] against an abstract [`LiveSession`].
pub fn execute_with_session(
    cmd: &LiveCommand,
    session: &mut dyn LiveSession,
    cache_root: &Path,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    match cmd {
        LiveCommand::Devices(dev_args) => devices::run(dev_args, None, timeout, as_json, io_ctx),
        LiveCommand::Info => info::run(session, as_json, io_ctx),
        LiveCommand::Caps => caps::run(session, timeout, as_json, io_ctx),
        LiveCommand::Mrapi {
            out,
            stub,
            namespace,
        } => mrapi::run(
            session,
            cache_root,
            out.as_deref(),
            *stub,
            namespace.as_deref(),
            timeout,
            as_json,
            io_ctx,
        ),
        LiveCommand::Diag(args) => diag::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Perf(args) => perf::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Trace(args) => trace::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Screenshot(args) => screenshot::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Crash(args) => crash::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Layout => layout::run(session, timeout, as_json, io_ctx),
        LiveCommand::Node { entity_id } => node::run(session, *entity_id, timeout, as_json, io_ctx),
        LiveCommand::State(args) => state::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Upload(args) => {
            upload::run(session, args, cache_root, timeout, as_json, io_ctx)
        }
        LiveCommand::Watch(args) => watch::run(session, args, cache_root, timeout, as_json, io_ctx),
        LiveCommand::Pin(args) => pin::run_pin(session, args, cache_root, timeout, as_json, io_ctx),
        LiveCommand::Unpin => pin::run_unpin(session, timeout, as_json, io_ctx),
        LiveCommand::Preview { index } => preview::run(session, *index, timeout, as_json, io_ctx),
        LiveCommand::Logs(args) => logs::run(session, args, timeout, as_json, io_ctx),
        LiveCommand::Input { action } => input::run(session, action, as_json, io_ctx),
        LiveCommand::Power { level } => power::run(session, *level, as_json, io_ctx),
        LiveCommand::Theme(args) => theme::run(session, args, as_json, io_ctx),
        LiveCommand::Locale { tag } => locale::run(session, tag, as_json, io_ctx),
        LiveCommand::Xray { mode, all, padding } => {
            xray::run(session, *mode, *all, *padding, as_json, io_ctx)
        }
        LiveCommand::Playback {
            pause,
            resume,
            scale,
        } => playback::run(session, *pause, *resume, *scale, as_json, io_ctx),
    }
}
