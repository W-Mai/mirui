use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mircc::live::{
    CliLogLevel, CliPowerLevel, DirectSession, InputAction, LiveCommand, LogsArgs, OnOff, PinArgs,
    StateAction, StateArgs, ThemeArgs, UploadArgs,
};
use mirui::app::App;
use mirui::render::SwRendererFactory;
use mirui::render::texture::ColorFormat;
use mirui::surface::SafeAreaInsets;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::Fixed;
use mirui_live::device::{LiveHost, LiveLimits, LivePreview, ModelSyncMode};
use mirui_live::host::HostClient;
use mirui_schema::api::wire;
use mirui_test_support::temp::TempDir;
use mirvm::VmRuntime;
use serde_json::{Value, json};

use super::{DEMO_API_DESC, DemoExtHandler, MemPinStore, PipeEnd, SharedPipe, run_cmd};

#[test]
fn direct_session_executes_all_live_cli_commands_and_cross_invocation_delta() {
    let pipe = Arc::new(Mutex::new(SharedPipe::default()));
    let dev_link = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: false,
    };
    let host_link_1 = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: true,
    };
    let host_link_2 = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: true,
    };

    let pin_store = MemPinStore::default();
    let pin_store_check = pin_store.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let dev_thread = thread::spawn(move || {
        let mut limits = LiveLimits::desktop();
        limits.model_sync = ModelSyncMode::Periodic(50);
        let mut host = LiveHost::new(dev_link)
            .with_device_name("Loopback Display")
            .with_free_heap_fn(|| 262_144)
            .with_limits(limits)
            .with_pin_store(pin_store)
            .export_api_description(&DEMO_API_DESC);

        let build_preview = |h: &mut LiveHost<PipeEnd>, surface| {
            let mut app = App::builder(surface)
                .renderer(SwRendererFactory::affine())
                .manual_clock()
                .build();
            app.add_resource(
                VmRuntime::new()
                    .with_dynamic_native_api(&DEMO_API_DESC, Box::new(DemoExtHandler))
                    .expect("register demo_ext"),
            );
            let _ = h.attach(&mut app);
            app
        };

        let surface = FramebufSurface::builder(160, 120, |_, _| {})
            .format(ColorFormat::RGB565)
            .screen_radius(Fixed::from_int(18))
            .screen_insets(SafeAreaInsets::uniform(Fixed::from_int(2)))
            .build();
        let app = build_preview(&mut host, surface);
        let mut preview = LivePreview::new(app, build_preview);
        let mut now_ns = 16_000_000u64;
        let mut log_sent = false;
        while !stop_bg.load(Ordering::Relaxed) {
            let report = preview.tick(&mut host, now_ns);
            if report.frames_handled > 0 && !log_sent {
                host.send_log(0, "loopback-hello-perf");
                log_sent = true;
            }
            now_ns = now_ns.wrapping_add(16_000_000);
            thread::sleep(Duration::from_millis(2));
        }
    });

    let tmp = TempDir::new("mircc-live-cli-direct");
    let cache_root = tmp.path().join(".mirui-cache");

    let client1 = HostClient::new(host_link_1).with_poll_sleep(Duration::from_millis(1));
    let mut sess1 = DirectSession::from_host_client(
        client1,
        "loopback://1",
        Duration::from_secs(4),
        Some(cache_root.clone()),
    )
    .expect("handshake sess1");

    // 1. info --json
    let (info_out, _) = run_cmd(&LiveCommand::Info, &mut sess1, &cache_root, true);
    let info_json: Value = serde_json::from_str(&info_out).unwrap();
    assert_eq!(info_json["device_name"], "Loopback Display");
    assert_eq!(info_json["viewport"], json!([160, 120]));
    assert_eq!(info_json["screen_radius"], 18);
    assert_eq!(info_json["screen_insets"], json!([2, 2, 2, 2]));
    let caps = info_json["caps"].as_array().unwrap();
    assert!(caps.iter().any(|c| c == "delta_transfer"));
    assert!(caps.iter().any(|c| c == "pin_module"));
    assert!(caps.iter().any(|c| c == "native_manifest"));

    // 2. caps --json
    let (caps_out, _) = run_cmd(&LiveCommand::Caps, &mut sess1, &cache_root, true);
    let caps_json: Value = serde_json::from_str(&caps_out).unwrap();
    assert!(
        caps_json["apis"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["namespace"] == "demo_ext" && a["has_desc"] == true)
    );

    // 3. mrapi -o <dir> --stub --json
    let mrapi_out_dir = tmp.path().join("exported-api");
    let (mrapi_out, _) = run_cmd(
        &LiveCommand::Mrapi {
            out: Some(mrapi_out_dir.clone()),
            stub: true,
            namespace: Some("demo_ext".into()),
        },
        &mut sess1,
        &cache_root,
        true,
    );
    let mrapi_json: Value = serde_json::from_str(&mrapi_out).unwrap();
    assert_eq!(mrapi_json.as_array().unwrap().len(), 1);
    let mrapi_bytes = std::fs::read(mrapi_out_dir.join("demo_ext.mrapi")).unwrap();
    assert_eq!(wire::decode(&mrapi_bytes).unwrap().namespace, "demo_ext");
    let stub_src = std::fs::read_to_string(mrapi_out_dir.join("demo_ext.d.rs")).unwrap();
    assert!(stub_src.contains("pub struct DemoExtState"));
    assert!(!stub_src.contains("/**"));

    // 4. upload v1 (.rs compiled in-process with enough content so delta beats 85% gate)
    let panel_rs = tmp.path().join("panel.rs");
    let make_src = |badge: &str| {
        format!(
            r#"
use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[model(export)]
pub struct Counter {{
    #[observe]
    pub count: i32,
}}

#[model]
impl Counter {{
    pub fn new() -> Self {{
        Self {{ count: 7 }}
    }}
}}

#[compose(export)]
pub fn panel(state: model!(Counter)) -> Entity {{
    ui! {{
        Column(frame: Dimension::FULL, gap: 4) {{
            Text("Primary dashboard header telemetry overview panel alpha")
            Text("Secondary status indicator subsystem diagnostics section beta")
            Text("Tertiary configuration parameters and calibration notes gamma")
            Text("Quaternary runtime inspection summary and layout metadata delta")
            Text("{badge}")
            Text(format!("count={{}}", state.count()))
        }}
    }}
}}

#[preview(name = "Main", size = (160, 120), theme = "dark")]
pub fn preview(state: model!(Counter)) -> Entity {{
    ui! {{ panel(state) }}
}}
"#
        )
    };
    std::fs::write(&panel_rs, make_src("VERSION_ONE_TEXT")).unwrap();

    let (up1_out, _) = run_cmd(
        &LiveCommand::Upload(UploadArgs {
            input: panel_rs.clone(),
            preview: 0,
            theme: String::new(),
            dark: true,
            light: false,
            pin: false,
            full: false,
            apis: Vec::new(),
            icu: None,
            cache_dir: None,
            offline: false,
        }),
        &mut sess1,
        &cache_root,
        true,
    );
    let up1: Value = serde_json::from_str(&up1_out).unwrap();
    assert_eq!(up1["ok"], true);
    assert_eq!(up1["upload_kind"], "full");
    let v1_len = up1["target_bytes"].as_u64().unwrap();
    assert!(v1_len > 200);

    // 5. pin / unpin / layout / state / state set / input / power / theme / locale / xray / playback / logs
    let (pin_out, _) = run_cmd(
        &LiveCommand::Pin(PinArgs {
            input: None,
            preview: 0,
            theme: String::new(),
            dark: true,
            light: false,
            full: false,
            apis: Vec::new(),
            icu: None,
            cache_dir: None,
            offline: false,
        }),
        &mut sess1,
        &cache_root,
        true,
    );
    let pin_json: Value = serde_json::from_str(&pin_out).unwrap();
    assert_eq!(pin_json["pinned"], true);
    assert_eq!(
        pin_store_check.0.lock().unwrap().as_ref().unwrap().len() as u64,
        v1_len
    );

    let (unpin_out, _) = run_cmd(&LiveCommand::Unpin, &mut sess1, &cache_root, true);
    assert_eq!(
        serde_json::from_str::<Value>(&unpin_out).unwrap()["pinned"],
        false
    );
    assert!(pin_store_check.0.lock().unwrap().is_none());

    let (layout_out, _) = run_cmd(&LiveCommand::Layout, &mut sess1, &cache_root, true);
    let layout_json: Value = serde_json::from_str(&layout_out).unwrap();
    assert_eq!(layout_json["viewport"], json!([160, 120]));
    assert!(!layout_json["nodes"].as_array().unwrap().is_empty());

    let (state_out, _) = run_cmd(
        &LiveCommand::State(StateArgs {
            watch: false,
            duration: None,
            action: None,
        }),
        &mut sess1,
        &cache_root,
        true,
    );
    let state_json: Value = serde_json::from_str(&state_out).unwrap();
    let fields = state_json.as_array().unwrap();
    assert!(!fields.is_empty(), "expected exported Counter model field");
    let first_slot = fields[0]["slot"].as_u64().unwrap();
    let first_field = fields[0]["field_idx"].as_u64().unwrap();
    assert_eq!(fields[0]["value"], 7);

    let (set_out, _) = run_cmd(
        &LiveCommand::State(StateArgs {
            watch: false,
            duration: None,
            action: Some(StateAction::Set {
                target: format!("{first_slot}.{first_field}"),
                value: "42".into(),
                kind: "i32".into(),
            }),
        }),
        &mut sess1,
        &cache_root,
        true,
    );
    assert_eq!(serde_json::from_str::<Value>(&set_out).unwrap()["ok"], true);

    let (prev_out, _) = run_cmd(
        &LiveCommand::Preview { index: 0 },
        &mut sess1,
        &cache_root,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&prev_out).unwrap()["ok"],
        true
    );

    let (tap_out, _) = run_cmd(
        &LiveCommand::Input {
            action: InputAction::Tap {
                x: 40,
                y: 40,
                hold_ms: 0,
            },
        },
        &mut sess1,
        &cache_root,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&tap_out).unwrap()["kind"],
        "tap"
    );

    let (drag_out, _) = run_cmd(
        &LiveCommand::Input {
            action: InputAction::Drag {
                x0: 10,
                y0: 10,
                x1: 60,
                y1: 60,
                steps: 3,
                duration_ms: 0,
            },
        },
        &mut sess1,
        &cache_root,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&drag_out).unwrap()["steps"],
        3
    );

    for cmd in [
        LiveCommand::Power {
            level: CliPowerLevel::Dimmed,
        },
        LiveCommand::Theme(ThemeArgs {
            dark: false,
            light: true,
            name: String::new(),
            tokens: vec!["Primary=#112233".into()],
            reset: true,
        }),
        LiveCommand::Locale {
            tag: "zh-CN".into(),
        },
        LiveCommand::Xray {
            mode: OnOff::On,
            all: true,
            padding: true,
        },
        LiveCommand::Playback {
            pause: true,
            resume: false,
            scale: 0.5,
        },
    ] {
        let (out, _) = run_cmd(&cmd, &mut sess1, &cache_root, true);
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["ok"], true);
    }

    let (logs_out, _) = run_cmd(
        &LiveCommand::Logs(LogsArgs {
            level: CliLogLevel::Info,
            grep: Some("loopback-hello".into()),
            duration: Some(0.05),
            telemetry: false,
            history: false,
        }),
        &mut sess1,
        &cache_root,
        true,
    );
    assert!(
        logs_out.contains("loopback-hello-perf"),
        "expected captured device log, got `{logs_out}`"
    );

    // 6. Fresh second CLI invocation proves cross-invocation differential transfer.
    drop(sess1);
    std::fs::write(&panel_rs, make_src("VERSION_TWO_TEXT")).unwrap();

    let client2 = HostClient::new(host_link_2).with_poll_sleep(Duration::from_millis(1));
    let mut sess2 = DirectSession::from_host_client(
        client2,
        "loopback://2",
        Duration::from_secs(4),
        Some(cache_root.clone()),
    )
    .expect("handshake sess2");

    let (up2_out, _) = run_cmd(
        &LiveCommand::Upload(UploadArgs {
            input: panel_rs.clone(),
            preview: 0,
            theme: String::new(),
            dark: true,
            light: false,
            pin: false,
            full: false,
            apis: Vec::new(),
            icu: None,
            cache_dir: None,
            offline: false,
        }),
        &mut sess2,
        &cache_root,
        true,
    );
    let up2: Value = serde_json::from_str(&up2_out).unwrap();
    assert_eq!(up2["ok"], true);
    assert_eq!(
        up2["upload_kind"], "delta_full",
        "fresh CLI invocation must seed local base cache for differential transfer: {up2}"
    );
    assert!(
        up2["wire_bytes"].as_u64().unwrap() < up2["target_bytes"].as_u64().unwrap(),
        "delta wire_bytes must be strictly smaller than full bundle: {up2}"
    );

    // 7. `--full` explicitly overrides differential transfer.
    let (up3_out, _) = run_cmd(
        &LiveCommand::Upload(UploadArgs {
            input: panel_rs,
            preview: 0,
            theme: String::new(),
            dark: true,
            light: false,
            pin: false,
            full: true,
            apis: Vec::new(),
            icu: None,
            cache_dir: None,
            offline: false,
        }),
        &mut sess2,
        &cache_root,
        true,
    );
    let up3: Value = serde_json::from_str(&up3_out).unwrap();
    assert_eq!(up3["ok"], true);
    assert_eq!(up3["upload_kind"], "full");

    stop.store(true, Ordering::Relaxed);
    let _ = dev_thread.join();
}
