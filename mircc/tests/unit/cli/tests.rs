use super::*;

#[test]
fn clap_definition_passes_debug_assert() {
    Cli::command().debug_assert();
}

#[test]
fn parses_default_compile_with_flags_before_or_after_input() {
    let a = Cli::try_parse_from(["mircc", "-o", "out.mirx", "--no-bind", "panel.rs"]).unwrap();
    assert!(a.command.is_none());
    assert_eq!(a.compile.input, Some(PathBuf::from("panel.rs")));
    assert_eq!(a.compile.out, Some(PathBuf::from("out.mirx")));
    assert!(a.compile.no_bind);

    let b = Cli::try_parse_from(["mircc", "panel.rs", "-e=ext.mrapi", "--strip-previews"]).unwrap();
    assert_eq!(b.compile.extensions, vec![PathBuf::from("ext.mrapi")]);
    assert!(b.compile.strip_previews);
}

#[test]
fn direct_assets_allow_multiple_but_conflict_with_manifest_opts() {
    let ok = Cli::try_parse_from([
        "mircc",
        "panel.rs",
        "--image",
        "bg=bg.mirx",
        "--font",
        "hud:16=hud.mirx",
        "--i18n",
        "en=en.toml",
    ]);
    assert!(ok.is_ok(), "{ok:?}");

    let conflict = Cli::try_parse_from(["mircc", "panel.rs", "--image", "bg=bg.mirx", "--offline"]);
    assert!(conflict.is_err());

    let check_conflict = Cli::try_parse_from(["mircc", "--check", "panel.rs", "-o", "a.mirx"]);
    assert!(check_conflict.is_err());
}

#[test]
fn parses_subcommands_cleanly() {
    let link = Cli::try_parse_from([
        "mircc",
        "link",
        "hud.mirx",
        "settings.mrvm",
        "-o",
        "device.rs",
        "--api",
        "my_ext=::my_ext::MyExt",
    ])
    .unwrap();
    assert!(matches!(link.command, Some(Command::Link { .. })));

    let comp = Cli::try_parse_from(["mircc", "completions", "zsh"]).unwrap();
    assert!(matches!(comp.command, Some(Command::Completions { .. })));

    let previews = Cli::try_parse_from(["mircc", "preview", "--list", "--json"]).unwrap();
    match previews.command {
        Some(Command::Preview(args)) => {
            assert!(args.list);
            assert!(args.json);
            assert!(args.input.is_none());
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let snap = Cli::try_parse_from([
        "mircc",
        "preview",
        "panel.rs",
        "--size",
        "240x320",
        "--format",
        "rgb565",
        "--theme",
        "light",
        "--snapshot",
        "out.png",
        "--at",
        "250",
    ])
    .unwrap();
    match snap.command {
        Some(Command::Preview(args)) => {
            assert_eq!(args.input, Some(PathBuf::from("panel.rs")));
            assert_eq!(args.size, Some((240, 320)));
            assert_eq!(
                args.format,
                Some(mircc::preview::PreviewColorFormat::Rgb565)
            );
            assert_eq!(args.theme, Some(mircc::preview::PreviewTheme::Light));
            assert_eq!(args.snapshot, Some(PathBuf::from("out.png")));
            assert_eq!(args.at_ms, 250);
            assert!(!args.mask_corners);
            assert!(args.dpr.is_none());
            assert!(args.radius.is_none());
            assert!(args.screen_insets.is_none());
            assert!(args.safe_insets.is_none());
        }
        other => panic!("unexpected command: {other:?}"),
    }
}

#[test]
fn parses_preview_physical_display_and_device_sync_flags() {
    let parsed = Cli::try_parse_from([
        "mircc",
        "preview",
        "panel.rs",
        "--size",
        "240x240",
        "--dpr",
        "2.0",
        "--radius",
        "34",
        "--screen-insets",
        "1",
        "--safe-insets",
        "10,8,12,8",
        "--format",
        "rgb565-swapped",
        "--mask-corners",
        "--device",
        "/dev/cu.usbmodemTEST",
        "--bridge",
        "ws://127.0.0.1:4174",
    ])
    .unwrap();
    match parsed.command {
        Some(Command::Preview(args)) => {
            assert_eq!(args.dpr, Some(512));
            assert_eq!(args.radius, Some(34));
            assert_eq!(args.screen_insets, Some([1, 1, 1, 1]));
            assert_eq!(args.safe_insets, Some([10, 8, 12, 8]));
            assert_eq!(
                args.format,
                Some(mircc::preview::PreviewColorFormat::Rgb565Swapped)
            );
            assert!(args.mask_corners);
            assert_eq!(args.device.as_deref(), Some("/dev/cu.usbmodemTEST"));
            assert_eq!(args.bridge.as_deref(), Some("ws://127.0.0.1:4174"));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    // Standalone live hardware mirror without <INPUT> using `--from-device` alias
    let live_only = Cli::try_parse_from(["mircc", "preview", "--from-device"]).unwrap();
    match live_only.command {
        Some(Command::Preview(mut args)) => {
            tools::disambiguate_preview_device_and_input(&mut args);
            assert!(args.input.is_none());
            assert_eq!(args.device.as_deref(), Some("auto"));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    // `--device panel.rs` (device flag before input file) must disambiguate `<INPUT>` vs URI
    let dev_before_file =
        Cli::try_parse_from(["mircc", "preview", "--device", "panel.rs"]).unwrap();
    match dev_before_file.command {
        Some(Command::Preview(mut args)) => {
            tools::disambiguate_preview_device_and_input(&mut args);
            assert_eq!(args.input, Some(PathBuf::from("panel.rs")));
            assert_eq!(args.device.as_deref(), Some("auto"));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    // Explicit `/dev/...` and `serial://...` stay bound as device URI
    let dev_serial = Cli::try_parse_from(["mircc", "preview", "--device", "/dev/cu.usb0"]).unwrap();
    match dev_serial.command {
        Some(Command::Preview(mut args)) => {
            tools::disambiguate_preview_device_and_input(&mut args);
            assert!(args.input.is_none());
            assert_eq!(args.device.as_deref(), Some("/dev/cu.usb0"));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    // All 5 color format names must parse cleanly
    for (raw, expected) in [
        ("rgba8888", mircc::preview::PreviewColorFormat::Rgba8888),
        ("bgra8888", mircc::preview::PreviewColorFormat::Bgra8888),
        ("rgb888", mircc::preview::PreviewColorFormat::Rgb888),
        ("rgb565", mircc::preview::PreviewColorFormat::Rgb565),
        (
            "rgb565-swapped",
            mircc::preview::PreviewColorFormat::Rgb565Swapped,
        ),
    ] {
        let cli = Cli::try_parse_from(["mircc", "preview", "a.rs", "--format", raw]).unwrap();
        match cli.command {
            Some(Command::Preview(args)) => assert_eq!(args.format, Some(expected)),
            other => panic!("unexpected command: {other:?}"),
        }
    }
}

#[test]
fn suggests_close_subcommand_for_missing_extensionless_input() {
    assert_eq!(
        build::suggest_subcommand(Path::new("inspec")),
        Some("inspect")
    );
    assert_eq!(build::suggest_subcommand(Path::new("lnik")), Some("link"));
    assert_eq!(build::suggest_subcommand(Path::new("lve")), Some("live"));
    assert_eq!(build::suggest_subcommand(Path::new("panel.rs")), None);
}

#[cfg(feature = "live")]
#[test]
fn parses_mircc_live_subcommands() {
    let info = Cli::try_parse_from(["mircc", "live", "info", "--json"]).unwrap();
    match info.command {
        Some(Command::Live(args)) => {
            assert!(args.json);
            assert!(matches!(args.command, mircc::live::LiveCommand::Info));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let upload = Cli::try_parse_from([
        "mircc",
        "live",
        "--bridge",
        "ws://127.0.0.1:4174",
        "upload",
        "panel.rs",
        "--preview",
        "2",
        "--light",
        "--pin",
        "--full",
    ])
    .unwrap();
    match upload.command {
        Some(Command::Live(args)) => {
            assert_eq!(args.bridge.as_deref(), Some("ws://127.0.0.1:4174"));
            match args.command {
                mircc::live::LiveCommand::Upload(u) => {
                    assert_eq!(u.input, PathBuf::from("panel.rs"));
                    assert_eq!(u.preview, 2);
                    assert!(u.light);
                    assert!(u.pin);
                    assert!(u.full);
                }
                other => panic!("unexpected live subcommand: {other:?}"),
            }
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let perf = Cli::try_parse_from([
        "mircc",
        "live",
        "-s",
        "tcp://127.0.0.1:4175",
        "perf",
        "--reset",
    ])
    .unwrap();
    match perf.command {
        Some(Command::Live(args)) => {
            assert_eq!(args.device.as_deref(), Some("tcp://127.0.0.1:4175"));
            assert!(matches!(
                args.command,
                mircc::live::LiveCommand::Perf(mircc::live::PerfArgs { reset: true })
            ));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let node = Cli::try_parse_from(["mircc", "live", "node", "42"]).unwrap();
    match node.command {
        Some(Command::Live(args)) => {
            assert!(matches!(
                args.command,
                mircc::live::LiveCommand::Node { entity_id: 42 }
            ));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let crash = Cli::try_parse_from(["mircc", "live", "crash", "--clear"]).unwrap();
    match crash.command {
        Some(Command::Live(args)) => {
            assert!(matches!(
                args.command,
                mircc::live::LiveCommand::Crash(mircc::live::CrashArgs { clear: true })
            ));
        }
        other => panic!("unexpected command: {other:?}"),
    }

    let logs =
        Cli::try_parse_from(["mircc", "live", "logs", "--history", "--duration", "0"]).unwrap();
    match logs.command {
        Some(Command::Live(args)) => match args.command {
            mircc::live::LiveCommand::Logs(l) => {
                assert!(l.history);
                assert_eq!(l.duration, Some(0.0));
            }
            other => panic!("unexpected live subcommand: {other:?}"),
        },
        other => panic!("unexpected command: {other:?}"),
    }
}
