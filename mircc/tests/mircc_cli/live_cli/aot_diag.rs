//! End-to-end integration tests for pure AOT diagnostics CLI commands
//! (`info`, `perf`, `trace`, `screenshot` unmasked & `--mask-corners`, `node`,
//! `logs --history`, `state` with `#[model(inspect)]` schema names, `crash`, `diag`)
//! AND `mircc preview --device` live framebuffer pull onto the 2D mirror & 3D Exploded View Z=0.

use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mircc::live::{
    CliLogLevel, CrashArgs, DiagArgs, DirectSession, LiveCommand, LogsArgs, PerfArgs,
    ScreenshotArgs, StateAction, StateArgs, TraceArgs,
};
use mircc::preview::{PreviewConfig, PreviewSession};
use mirui::app::App;
use mirui::prelude::*;
use mirui::render::SwRendererFactory;
use mirui::render::texture::ColorFormat;
use mirui::surface::SafeAreaInsets;
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::{FollowContour, IgnoreSafeArea};
use mirui_live::device::{CrashStore, LiveHost, LiveLimits, ModelSyncMode};
use mirui_live::host::{HostClient, TcpByteStream};
use mirui_live::wire::{CobsLink, DeviceShell, FirmwareMeta, ShellFittings, ShellKind, StatusCode};
use mirui_test_support::temp::TempDir;
use serde_json::{Value, json};

use super::{PipeEnd, SharedPipe, run_cmd};

#[model(inspect)]
struct TelemetryHub {
    #[observe]
    pub gain: i32,
    #[observe]
    pub armed: bool,
    #[observe]
    pub label: String,
}

#[model]
impl TelemetryHub {}

#[derive(Clone, Default)]
struct MemCrash(Arc<Mutex<Vec<u8>>>);

impl CrashStore for MemCrash {
    fn has_crash(&self) -> bool {
        !self.0.lock().unwrap().is_empty()
    }

    fn read_crash(&self, offset: u32, out: &mut [u8]) -> Result<(usize, u32), StatusCode> {
        let guard = self.0.lock().unwrap();
        let total = guard.len() as u32;
        let start = offset as usize;
        if start > guard.len() {
            return Err(StatusCode::InvalidPayload);
        }
        let avail = &guard[start..];
        let n = avail.len().min(out.len());
        out[..n].copy_from_slice(&avail[..n]);
        Ok((n, total))
    }

    fn clear_crash(&mut self) -> Result<(), StatusCode> {
        self.0.lock().unwrap().clear();
        Ok(())
    }
}

#[compose]
fn aot_dashboard_card() -> Entity {
    ui! {
        Column (
            id: "aot_root_col",
            frame: Dimension::FULL,
            padding: Padding::all(Fixed::from_int(14)),
            gap: 8,
            bg_color: Color::rgb(11, 15, 24),
        ) [IgnoreSafeArea::all()] {
            Row (
                id: "aot_header",
                width: Dimension::FULL,
                height: 28,
                gap: 8,
                align: AlignItems::Center,
            ) {
                Text (
                    id: "status_badge",
                    width: 102,
                    height: 26,
                    padding: Padding::all(Fixed::from_int(4)),
                    bg_color: Color::rgb(32, 128, 224),
                    border_radius: 8,
                    clip_children: true,
                    "AOT READY"
                ) [FollowContour::new()]
                Text (
                    id: "metric_val",
                    grow: 1,
                    height: 26,
                    padding: Padding::all(Fixed::from_int(4)),
                    bg_color: Color::rgb(24, 158, 108),
                    border_radius: 8,
                    "60 FPS"
                )
            }
            Row (
                id: "kpi_row",
                width: Dimension::FULL,
                grow: 1,
                gap: 8,
            ) {
                Column (
                    id: "card_temp",
                    grow: 1,
                    height: Dimension::FULL,
                    padding: Padding::all(Fixed::from_int(8)),
                    gap: 4,
                    bg_color: Color::rgb(22, 30, 46),
                    border_radius: 12,
                ) {
                    Text (width: Dimension::FULL, height: 18, "TEMP")
                    Text (
                        width: Dimension::FULL,
                        grow: 1,
                        padding: Padding::all(Fixed::from_int(4)),
                        bg_color: Color::rgb(214, 118, 36),
                        border_radius: 8,
                        "27.4 C"
                    )
                }
                Column (
                    id: "card_heap",
                    grow: 1,
                    height: Dimension::FULL,
                    padding: Padding::all(Fixed::from_int(8)),
                    gap: 4,
                    bg_color: Color::rgb(22, 30, 46),
                    border_radius: 12,
                ) {
                    Text (width: Dimension::FULL, height: 18, "HEAP")
                    Text (
                        width: Dimension::FULL,
                        grow: 1,
                        padding: Padding::all(Fixed::from_int(4)),
                        bg_color: Color::rgb(138, 86, 226),
                        border_radius: 8,
                        "192 KB"
                    )
                }
            }
            Row (
                id: "bar_footer",
                width: Dimension::FULL,
                height: 36,
                padding: Padding::all(Fixed::from_int(6)),
                gap: 6,
                bg_color: Color::rgb(18, 25, 38),
                border_radius: 10,
            ) {
                Column (grow: 1, height: Dimension::FULL, bg_color: Color::rgb(56, 189, 248), border_radius: 5) {}
                Column (grow: 1, height: Dimension::FULL, bg_color: Color::rgb(16, 185, 129), border_radius: 5) {}
                Column (grow: 1, height: Dimension::FULL, bg_color: Color::rgb(245, 158, 11), border_radius: 5) {}
                Column (grow: 1, height: Dimension::FULL, bg_color: Color::rgb(236, 72, 153), border_radius: 5) {}
            }
        }
    }
}

type AotTestFlush = fn(&[u8], mirui::types::PhysicalRect);
type AotTestApp = App<FramebufSurface<AotTestFlush>>;

fn noop_flush(_: &[u8], _: mirui::types::PhysicalRect) {}

fn build_aot_device_app(size: u16, radius: i32) -> (AotTestApp, TelemetryHubHandle) {
    let surface = FramebufSurface::builder(size, size, noop_flush as AotTestFlush)
        .format(ColorFormat::RGB565)
        .screen_radius(Fixed::from_int(radius))
        .screen_insets(SafeAreaInsets::uniform(Fixed::from_int(1)))
        .build();
    let mut app = App::builder(surface)
        .renderer(SwRendererFactory::affine())
        .build();
    let hub = app
        .add_model(TelemetryHub {
            gain: 15,
            armed: true,
            label: String::from("nominal"),
        })
        .finish();
    let root = app.spawn_root().bg_color(Color::rgb(10, 14, 22)).id();
    let _ = app.compose(root, aot_dashboard_card());
    (app, hub)
}

#[test]
fn aot_cli_commands_cover_all_three_diagnostic_tiers_and_diag_bundle() {
    let pipe = Arc::new(Mutex::new(SharedPipe::default()));
    let dev_link = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: false,
    };
    let host_link = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: true,
    };

    let crash_store = MemCrash(Arc::new(Mutex::new(
        b"panic at sensor_task: bus stall (reset_reason=WDT)\nframe 0: poll_i2c".to_vec(),
    )));
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let dev_thread = thread::spawn(move || {
        let (mut app, hub) = build_aot_device_app(128, 28);
        let mut limits = LiveLimits::desktop();
        limits.telemetry_interval_ms = 0;
        limits.model_sync = ModelSyncMode::Periodic(25);
        let mut host = LiveHost::new(dev_link)
            .with_device_name("AOT Bench Unit")
            .with_firmware_meta(FirmwareMeta {
                version: "2.4.0",
                build: "g90210-rel",
            })
            .with_free_heap_fn(|| 196_608)
            .with_limits(limits)
            .with_screenshot_enabled(true)
            .with_crash_store(crash_store);
        host.attach_diagnostics(&mut app);
        host.register_inspect_model("TelemetryHub", hub);

        mirui::info!(target: "boot", "aot-cli-boot-ok");
        app.tick();
        app.tick();

        let mut now_ms = 100u64;
        while !stop_bg.load(Ordering::Relaxed) {
            host.poll_with_framebuffer(&mut app, now_ms);
            app.tick();
            now_ms = now_ms.wrapping_add(16);
            thread::sleep(Duration::from_millis(2));
        }
    });

    let tmp = TempDir::new("mircc-live-aot-diag");
    let cache_root = tmp.path().join(".cache");
    let client = HostClient::new(host_link).with_poll_sleep(Duration::from_millis(1));
    let mut sess = DirectSession::from_host_client(
        client,
        "loopback://aot",
        Duration::from_secs(4),
        Some(cache_root.clone()),
    )
    .expect("AOT handshake");

    // 1. info --json reports AOT mode, firmware version/build, and diagnostic caps
    let (info_out, _) = run_cmd(&LiveCommand::Info, &mut sess, &cache_root, true);
    let info_json: Value = serde_json::from_str(&info_out).unwrap();
    assert_eq!(info_json["mode"], "AOT");
    assert_eq!(info_json["fw_version"], "2.4.0");
    assert_eq!(info_json["fw_build"], "g90210-rel");
    let caps = info_json["caps"].as_array().unwrap();
    for expected in [
        "perf_stats",
        "perf_trace",
        "screenshot",
        "node_inspect",
        "log_history",
        "crash_log",
        "model_schema",
    ] {
        assert!(
            caps.iter().any(|c| c == expected),
            "expected cap `{expected}` in {caps:?}"
        );
    }

    // 2. perf --json
    let (perf_out, _) = run_cmd(
        &LiveCommand::Perf(PerfArgs { reset: false }),
        &mut sess,
        &cache_root,
        true,
    );
    let perf_json: Value = serde_json::from_str(&perf_out).unwrap();
    assert!(perf_json["stats"]["count"].as_u64().unwrap() >= 1);
    assert!(perf_json["ecs"]["layout_nodes"].as_u64().unwrap() >= 3);

    // 3. layout + node <entity_id> --json
    let (layout_out, _) = run_cmd(&LiveCommand::Layout, &mut sess, &cache_root, true);
    let layout_json: Value = serde_json::from_str(&layout_out).unwrap();
    let nodes = layout_json["nodes"].as_array().unwrap();
    let mut found_badge = false;
    for n in nodes {
        let eid = n["entity_id"].as_u64().unwrap() as u32;
        let (node_out, _) = run_cmd(
            &LiveCommand::Node { entity_id: eid },
            &mut sess,
            &cache_root,
            true,
        );
        let nd: Value = serde_json::from_str(&node_out).unwrap();
        if nd["named_id"] == "status_badge" {
            assert_eq!(nd["text"], "AOT READY");
            assert_eq!(nd["border_radius"], 8);
            assert_eq!(nd["bg_rgba"], json!([32, 128, 224, 255]));
            found_badge = true;
            break;
        }
    }
    assert!(found_badge, "expected `status_badge` via `node` command");

    // 4. screenshot unmasked (default OFF) vs --mask-corners (opt-in)
    let unmasked_png = tmp.path().join("screen-raw.png");
    let (shot_out, _) = run_cmd(
        &LiveCommand::Screenshot(ScreenshotArgs {
            out: unmasked_png.clone(),
            raw: false,
            mask_corners: false,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let shot_json: Value = serde_json::from_str(&shot_out).unwrap();
    assert_eq!(shot_json["width"], 128);
    assert_eq!(shot_json["height"], 128);
    assert_eq!(shot_json["encoding"], "rle");
    assert_eq!(shot_json["mask_corners"], false);
    assert!(shot_json["wire_bytes"].as_u64().unwrap() < shot_json["raw_bytes"].as_u64().unwrap());
    let unmasked_bytes = std::fs::read(&unmasked_png).unwrap();
    assert_eq!(&unmasked_bytes[..8], b"\x89PNG\r\n\x1a\n");

    let masked_png = tmp.path().join("screen-masked.png");
    let (masked_out, _) = run_cmd(
        &LiveCommand::Screenshot(ScreenshotArgs {
            out: masked_png.clone(),
            raw: false,
            mask_corners: true,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let masked_json: Value = serde_json::from_str(&masked_out).unwrap();
    assert_eq!(masked_json["mask_corners"], true);
    let masked_bytes = std::fs::read(&masked_png).unwrap();
    assert_eq!(&masked_bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_ne!(
        unmasked_bytes, masked_bytes,
        "masked PNG should differ from unmasked raw framebuffer PNG on R=28 display"
    );

    // 5. trace -o trace.json
    let trace_path = tmp.path().join("trace.json");
    let (trace_out, _) = run_cmd(
        &LiveCommand::Trace(TraceArgs {
            out: Some(trace_path.clone()),
            duration: 0.05,
            budget: 16384,
            cpu_time: false,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let trace_json: Value = serde_json::from_str(&trace_out).unwrap();
    assert!(trace_json["bytes"].as_u64().unwrap() > 0);
    let trace_text = std::fs::read_to_string(&trace_path).unwrap();
    assert!(trace_text.contains("\"ph\""));

    // 6. logs --history --duration 0
    let (hist_out, _) = run_cmd(
        &LiveCommand::Logs(LogsArgs {
            level: CliLogLevel::Info,
            grep: Some("aot-cli-boot-ok".into()),
            duration: Some(0.0),
            telemetry: false,
            history: true,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    assert!(
        hist_out.contains("aot-cli-boot-ok") && hist_out.contains("\"history\":true"),
        "expected pre-connect history line in `{hist_out}`"
    );

    // 7. state (schema-enriched Model.field) & state set by name!
    let (state_out, _) = run_cmd(
        &LiveCommand::State(StateArgs {
            watch: false,
            duration: None,
            action: None,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let state_json: Value = serde_json::from_str(&state_out).unwrap();
    assert!(
        state_json
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "TelemetryHub.gain" && f["value"] == 15),
        "expected schema-named TelemetryHub.gain in {state_json}"
    );
    let (set_out, _) = run_cmd(
        &LiveCommand::State(StateArgs {
            watch: false,
            duration: None,
            action: Some(StateAction::Set {
                target: "TelemetryHub.gain".into(),
                value: "77".into(),
                kind: String::new(),
            }),
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let set_json: Value = serde_json::from_str(&set_out).unwrap();
    assert_eq!(set_json["ok"], true);
    assert_eq!(set_json["name"], "TelemetryHub.gain");

    let (state2_out, _) = run_cmd(
        &LiveCommand::State(StateArgs {
            watch: false,
            duration: None,
            action: None,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let state2_json: Value = serde_json::from_str(&state2_out).unwrap();
    assert!(
        state2_json
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "TelemetryHub.gain" && f["value"] == 77)
    );

    // Invalid value type on AOT model field must be rejected via Ack (never silently ok).
    {
        use mircc::live::LiveSession;
        let bad = sess.set_model_field(
            mirui_live::wire::AOT_MODEL_SLOT_BASE,
            0,
            "not-an-int",
            "str",
        );
        assert!(
            bad.is_err(),
            "DirectSession::set_model_field must propagate device Ack rejection"
        );
    }

    // 8. diag -o bundle/ collects every artifact in one shot
    let bundle_dir = tmp.path().join("diag-bundle");
    let (diag_out, _) = run_cmd(
        &LiveCommand::Diag(DiagArgs {
            out: bundle_dir.clone(),
            trace_secs: Some(0.05),
            trace_budget: 16384,
            no_screenshot: false,
            mask_corners: false,
            no_crash: false,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let diag_json: Value = serde_json::from_str(&diag_out).unwrap();
    assert_eq!(diag_json["ok"], true);
    assert_eq!(diag_json["has_crash"], true);
    for file in [
        "info.json",
        "perf.json",
        "layout.json",
        "logs.txt",
        "state.json",
        "screen.png",
        "trace.json",
        "crash.txt",
    ] {
        assert!(
            bundle_dir.join(file).exists(),
            "expected `{file}` in diag bundle"
        );
    }

    // 9. crash --clear fetches and clears persisted panic report
    let (crash_out, _) = run_cmd(
        &LiveCommand::Crash(CrashArgs { clear: true }),
        &mut sess,
        &cache_root,
        true,
    );
    let crash_json: Value = serde_json::from_str(&crash_out).unwrap();
    assert_eq!(crash_json["has_crash"], true);
    assert_eq!(crash_json["cleared"], true);
    let (crash2_out, _) = run_cmd(
        &LiveCommand::Crash(CrashArgs { clear: false }),
        &mut sess,
        &cache_root,
        true,
    );
    let crash2_json: Value = serde_json::from_str(&crash2_out).unwrap();
    assert_eq!(crash2_json["has_crash"], false);

    stop.store(true, Ordering::Relaxed);
    dev_thread.join().unwrap();
}

#[test]
fn preview_live_device_pulls_real_framebuffer_for_2d_and_3d_exploded_view() {
    let dump_dir = std::env::var_os("MIRCC_STUDIO_DUMP_DIR").map(std::path::PathBuf::from);
    let tmp = TempDir::new("mircc-preview-live3d");
    let out_dir = match &dump_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir).expect("create dump dir");
            dir.clone()
        }
        None => tmp.path().to_path_buf(),
    };

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback TCP");
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    // Accept up to 2 sequential sessions (2D ceramic Studio shot + 3D Exploded View Studio shot).
    let dev_thread = thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        let (mut app, _hub) = build_aot_device_app(240, 34);
        app.tick();
        app.tick();

        while !stop_bg.load(Ordering::Relaxed) {
            let Ok((stream, _)) = listener.accept() else {
                thread::sleep(Duration::from_millis(5));
                continue;
            };
            let _ = stream.set_nonblocking(true);
            let link = CobsLink::<_, 308>::new(
                TcpByteStream::from_stream(stream).expect("wrap tcp stream"),
            );
            let mut host = LiveHost::new(link)
                .with_device_name("AOT Sensor Console")
                .with_firmware_meta(FirmwareMeta {
                    version: "2.4.0",
                    build: "aot-diag",
                })
                .with_shell(DeviceShell {
                    kind: ShellKind::Parametric,
                    bezel_insets: [14, 14, 14, 14],
                    housing_radius: 48,
                    ring_width: 6,
                    housing_rgba: [232, 228, 218, 255],
                    accent_rgba: [48, 52, 60, 255],
                    fittings: ShellFittings::USB_BOTTOM.union(ShellFittings::SIDE_BUTTON_RIGHT),
                })
                .with_screenshot_enabled(true);
            host.attach_diagnostics(&mut app);
            let mut now_ms = 100u64;
            let mut idle_ticks = 0u32;
            while !stop_bg.load(Ordering::Relaxed) && idle_ticks < 200 {
                let r = host.poll_with_framebuffer(&mut app, now_ms);
                if r.frames_handled > 0 {
                    idle_ticks = 0;
                } else {
                    idle_ticks += 1;
                }
                now_ms = now_ms.wrapping_add(16);
                thread::sleep(Duration::from_millis(2));
            }
        }
    });

    // Session 1: verify live framebuffer pixels + raw/masked PNG + 2D ceramic mirror Studio HUD.
    let mut cfg1 = PreviewConfig::live_device(format!("tcp://{addr}"));
    cfg1.mask_corners = false;
    let mut session1 = PreviewSession::open(cfg1).expect("open live device preview #1");
    assert!(session1.is_live_device_mirror());
    assert!(
        session1.has_live_framebuffer(),
        "PreviewSession must pull live QueryFramebuffer when Caps::SCREENSHOT is advertised"
    );
    assert!(session1.inspect_nodes().len() >= 8);
    let (w, h, rgba) = session1.guest_rgba_pixels();
    assert_eq!((w, h), (240, 240));
    let has_blue_badge = rgba
        .chunks_exact(4)
        .any(|px| px[2] > 190 && px[1] > 100 && px[0] < 60 && px[3] == 255);
    assert!(
        has_blue_badge,
        "live mirrored framebuffer must contain the rendered blue status badge pixels"
    );

    let raw_png = out_dir.join("spec-b-aot-screenshot-raw.png");
    session1
        .snapshot_to_png(&raw_png, 0)
        .expect("snapshot unmasked live device framebuffer");
    assert_eq!(&std::fs::read(&raw_png).unwrap()[..8], b"\x89PNG\r\n\x1a\n");

    let masked_png = out_dir.join("spec-b-aot-screenshot-masked.png");
    session1.set_mask_corners(true);
    session1
        .snapshot_to_png(&masked_png, 0)
        .expect("snapshot masked live device framebuffer");
    assert_eq!(
        &std::fs::read(&masked_png).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n"
    );
    assert_ne!(
        std::fs::read(&raw_png).unwrap(),
        std::fs::read(&masked_png).unwrap(),
        "masked live screenshot must clip rounded corners"
    );

    let live_2d_png = out_dir.join("spec-b-live-2d-ceramic-mirror.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        session1,
        960,
        640,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            show_safe_area: true,
            ..Default::default()
        },
        &live_2d_png,
    )
    .expect("render 2D live ceramic mirror Studio HUD");
    assert_eq!(
        &std::fs::read(&live_2d_png).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n"
    );

    // Session 2: 3D Exploded View WITH real live hardware framebuffer pixels on Z=0!
    let cfg2 = PreviewConfig::live_device(format!("tcp://{addr}"));
    let session2 = PreviewSession::open(cfg2).expect("open live device preview #2");
    assert!(session2.has_live_framebuffer());
    let live_3d_png = out_dir.join("spec-b-live-3d-exploded-fb.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        session2,
        960,
        640,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            explode_3d: true,
            show_safe_area: true,
            ..Default::default()
        },
        &live_3d_png,
    )
    .expect("render 3D exploded view with live hardware framebuffer");
    assert_eq!(
        &std::fs::read(&live_3d_png).unwrap()[..8],
        b"\x89PNG\r\n\x1a\n"
    );

    stop.store(true, Ordering::Relaxed);
    dev_thread.join().unwrap();
}
