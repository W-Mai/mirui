use clap::{CommandFactory, Parser};

use super::*;

#[test]
fn standalone_clap_definition_passes_debug_assert() {
    StandaloneLiveCli::command().debug_assert();
}

#[test]
fn help_lists_all_five_command_groups() {
    let mut cmd = StandaloneLiveCli::command();
    let help = cmd.render_long_help().to_string();
    for heading in [
        "Discovery & Device:",
        "Diagnostics & Profiling:",
        "Inspection & State:",
        "Module & Hot-Reload (MRVM):",
        "Input & Simulation:",
    ] {
        assert!(help.contains(heading), "missing group `{heading}` in help");
    }
    assert!(help.contains("-s, --device"));
    assert!(help.contains("MIRUI_LIVE_DEVICE"));
}

#[test]
fn parses_adb_selector_and_diagnostic_subcommands() {
    let cli = StandaloneLiveCli::try_parse_from([
        "mirui-live",
        "-s",
        "tcp://127.0.0.1:4175",
        "screenshot",
        "-o",
        "screen.png",
    ])
    .unwrap();
    assert_eq!(cli.live.device.as_deref(), Some("tcp://127.0.0.1:4175"));
    match cli.live.command {
        LiveCommand::Screenshot(s) => {
            assert_eq!(s.out, PathBuf::from("screen.png"));
            assert!(!s.mask_corners, "--mask-corners must default to OFF");
            assert!(!s.raw);
        }
        other => panic!("unexpected subcommand: {other:?}"),
    }

    let diag = StandaloneLiveCli::try_parse_from([
        "mirui-live",
        "diag",
        "-o",
        "./bundle",
        "--trace-secs",
        "1.5",
        "--mask-corners",
    ])
    .unwrap();
    match diag.live.command {
        LiveCommand::Diag(d) => {
            assert_eq!(d.out, PathBuf::from("./bundle"));
            assert_eq!(d.trace_secs, Some(1.5));
            assert!(d.mask_corners);
            assert!(!d.no_screenshot);
            assert!(!d.no_crash);
        }
        other => panic!("unexpected subcommand: {other:?}"),
    }

    let dev = StandaloneLiveCli::try_parse_from(["mirui-live", "devices", "-l", "--all"]).unwrap();
    match dev.live.command {
        LiveCommand::Devices(d) => {
            assert!(d.probe);
            assert!(d.all);
        }
        other => panic!("unexpected subcommand: {other:?}"),
    }
}
