use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mircc::live::ws::ws_accept_key;
use mircc::live::{
    BridgeSession, CliLogLevel, CliPowerLevel, DirectSession, InputAction, LiveCommand, LiveIo,
    LiveSession, LogsArgs, OnOff, PinArgs, StateAction, StateArgs, ThemeArgs, UploadArgs,
    WatchArgs, execute_with_session,
};
use mirui::app::App;
use mirui::render::SwRendererFactory;
use mirui::render::texture::ColorFormat;
use mirui::surface::SafeAreaInsets;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::Fixed;
use mirui_live::device::{LiveHost, LiveLimits, LivePreview, ModelSyncMode, ModulePinStore};
use mirui_live::host::HostClient;
use mirui_live::wire::{DEFAULT_MAX_FRAME, LinkError, LiveLink, StatusCode};
use mirui_schema::api::{
    ApiDescription, FieldDesc, FieldFlags, ModelDesc, ModelFlags, ModuleDesc, TyRef, wire,
};
use mirui_test_support::temp::TempDir;
use mirvm::VmRuntime;
use mirvm::native::{DynamicNativeHandler, NativeCx, Trap};
use serde_json::{Value, json};

#[derive(Default)]
struct SharedPipe {
    a_to_b: VecDeque<Vec<u8>>,
    b_to_a: VecDeque<Vec<u8>>,
}

#[derive(Clone)]
struct PipeEnd {
    pipe: Arc<Mutex<SharedPipe>>,
    is_host: bool,
}

impl LiveLink for PipeEnd {
    type Error = std::io::Error;

    fn max_frame_bytes(&self) -> usize {
        DEFAULT_MAX_FRAME
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<Self::Error>> {
        let mut p = self.pipe.lock().unwrap();
        if self.is_host {
            p.a_to_b.push_back(frame.to_vec());
        } else {
            p.b_to_a.push_back(frame.to_vec());
        }
        Ok(())
    }

    fn poll_frame<'a>(
        &mut self,
        buf: &'a mut [u8],
    ) -> Result<Option<&'a [u8]>, LinkError<Self::Error>> {
        let mut p = self.pipe.lock().unwrap();
        let next = if self.is_host {
            p.b_to_a.pop_front()
        } else {
            p.a_to_b.pop_front()
        };
        let Some(frame) = next else {
            return Ok(None);
        };
        if frame.len() > buf.len() {
            return Err(LinkError::FrameTooLarge);
        }
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }
}

#[derive(Clone, Default)]
struct MemPinStore(Arc<Mutex<Option<Vec<u8>>>>);

impl ModulePinStore for MemPinStore {
    fn save_pinned(&mut self, mirx_bytes: &[u8]) -> Result<(), StatusCode> {
        *self.0.lock().unwrap() = Some(mirx_bytes.to_vec());
        Ok(())
    }

    fn load_pinned(&mut self) -> Result<Option<Vec<u8>>, StatusCode> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn clear_pinned(&mut self) -> Result<(), StatusCode> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

struct DemoExtHandler;

impl DynamicNativeHandler for DemoExtHandler {
    fn call(
        &mut self,
        _local_id: u16,
        _cx: &mut NativeCx<'_>,
        _args: &[mirvm::Val],
        _out: &mut [mirvm::Val],
    ) -> Result<(), Trap> {
        Ok(())
    }
}

static DEMO_FIELDS: [FieldDesc; 1] = [FieldDesc {
    name: "level",
    ty: TyRef::U8,
    flags: FieldFlags::OBSERVED,
}];
static DEMO_MODELS: [ModelDesc; 1] = [ModelDesc {
    name: "DemoExtState",
    generics: &[],
    fields: &DEMO_FIELDS,
    methods: &[],
    constructors: &[],
    prepared: &[],
    flags: ModelFlags::HOST_SINGLETON,
}];
static DEMO_MODULES: [ModuleDesc; 1] = [ModuleDesc {
    path: "",
    consts: &[],
    fns: &[],
}];
const DEMO_API_UNHASHED: ApiDescription = ApiDescription {
    namespace: "demo_ext",
    mount: "",
    version: 1,
    fingerprint: 0,
    types: &[],
    impls: &[],
    modules: &DEMO_MODULES,
    aliases: &[],
    type_aliases: &[],
    traits: &[],
    widgets: &[],
    components: &[],
    models: &DEMO_MODELS,
    resources: &[],
    commands: &[],
    common_props: &[],
    events: &[],
    composes: &[],
};
const DEMO_FP: u64 = mirui_schema::api::description_fingerprint(&DEMO_API_UNHASHED);
static DEMO_API_DESC: ApiDescription = ApiDescription {
    fingerprint: DEMO_FP,
    ..DEMO_API_UNHASHED
};

fn run_cmd(
    cmd: &LiveCommand,
    session: &mut dyn LiveSession,
    cache_root: &std::path::Path,
    as_json: bool,
) -> (String, String) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    {
        let mut io_ctx = LiveIo {
            out: &mut out,
            err: &mut err,
        };
        execute_with_session(
            cmd,
            session,
            cache_root,
            Duration::from_secs(4),
            as_json,
            &mut io_ctx,
        )
        .unwrap_or_else(|e| panic!("command {cmd:?} failed: {e}"));
    }
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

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

    // First CLI invocation: inspect device, pull .mrapi + .d.rs stub, upload v1 (.rs).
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

    // 4. upload v1 (.rs compiled in-process with multiple texts so delta beats 85% gate)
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
        }),
        &mut sess1,
        &cache_root,
        true,
    );
    assert!(
        logs_out.contains("loopback-hello-perf"),
        "expected captured device log, got `{logs_out}`"
    );

    // 6. Fresh second CLI invocation (new DirectSession, same cache_root):
    //    modify 1 string in panel.rs and prove cross-invocation differential transfer!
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

fn send_ws_server_text(stream: &mut std::net::TcpStream, text: &str) {
    let payload = text.as_bytes();
    let mut frame = Vec::with_capacity(10 + payload.len());
    frame.push(0x81);
    if payload.len() < 126 {
        frame.push(payload.len() as u8);
    } else if payload.len() <= usize::from(u16::MAX) {
        frame.push(126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    let _ = stream.write_all(&frame);
    let _ = stream.flush();
}

fn read_ws_client_text(stream: &mut std::net::TcpStream) -> Option<String> {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).ok()?;
    let opcode = hdr[0] & 0x0F;
    if opcode == 0x8 {
        return None;
    }
    let masked = (hdr[1] & 0x80) != 0;
    let len = match hdr[1] & 0x7F {
        n @ 0..=125 => usize::from(n),
        126 => {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext).ok()?;
            usize::from(u16::from_be_bytes(ext))
        }
        127 => {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext).ok()?;
            u64::from_be_bytes(ext) as usize
        }
        _ => unreachable!(),
    };
    let mask = if masked {
        let mut m = [0u8; 4];
        stream.read_exact(&mut m).ok()?;
        Some(m)
    } else {
        None
    };
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).ok()?;
    if let Some(m) = mask {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= m[i & 3];
        }
    }
    String::from_utf8(payload).ok()
}

#[test]
fn bridge_session_multiplexes_all_commands_over_websocket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_full_flags = Arc::new(Mutex::new(Vec::<bool>::new()));
    let seen_full_srv = Arc::clone(&seen_full_flags);

    let srv = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut req_buf = Vec::new();
        let mut byte = [0u8; 1];
        while !req_buf.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            req_buf.push(byte[0]);
        }
        let req_str = String::from_utf8_lossy(&req_buf);
        let key = req_str
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("sec-websocket-key"))
            .map(|(_, v)| v.trim().to_string())
            .unwrap();
        let accept = ws_accept_key(&key);
        let resp = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        );
        stream.write_all(resp.as_bytes()).unwrap();
        stream.flush().unwrap();

        // Send initial welcome + one buffered log line.
        send_ws_server_text(
            &mut stream,
            &json!({
                "type": "welcome",
                "session": 9,
                "proto_version": 3,
                "device_name": "Bridge Mock Display",
                "w": 240,
                "h": 240,
                "scale_q8": 512,
                "color_format": 3,
                "rotation": 0,
                "safe_insets": [8, 8, 8, 8],
                "screen_insets": [1, 1, 1, 1],
                "screen_radius": 24,
                "max_frame": 299,
                "max_chunk": 224,
                "max_module_bytes": 1_048_576,
                "window_size": 8,
                "caps": 4095,
                "free_heap": 524_288,
                "active_mirx_len": 1024,
                "active_mirx_crc32": 0x1122_3344u32,
            })
            .to_string(),
        );
        send_ws_server_text(
            &mut stream,
            &json!({ "type": "log", "session": 9, "level": 0, "msg": "bridge-bench-line" })
                .to_string(),
        );

        while let Some(text) = read_ws_client_text(&mut stream) {
            let v: Value = serde_json::from_str(&text).unwrap();
            let req = v.get("request").and_then(|x| x.as_u64()).unwrap_or(0);
            match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "upload_mirx" => {
                    let full = v.get("full").and_then(|x| x.as_bool()).unwrap_or(false);
                    seen_full_srv.lock().unwrap().push(full);
                    let (kind, wire_bytes) = if full {
                        ("full", 1024u64)
                    } else {
                        ("delta_full", 96u64)
                    };
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "module_status",
                            "session": 9,
                            "request": req,
                            "ok": true,
                            "load_ms": 14,
                            "free_heap": 500_000,
                            "preview_count": 2,
                            "msg": "ok",
                            "upload_kind": kind,
                            "wire_bytes": wire_bytes,
                        })
                        .to_string(),
                    );
                }
                "pin_module" => {
                    let pin = v.get("pin").and_then(|x| x.as_bool()).unwrap_or(false);
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "pin_status",
                            "session": 9,
                            "request": req,
                            "ok": true,
                            "pinned": pin,
                            "bytes": if pin { 1024 } else { 0 },
                        })
                        .to_string(),
                    );
                }
                "select_preview" => {
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "preview_status",
                            "session": 9,
                            "request": req,
                            "ok": true,
                        })
                        .to_string(),
                    );
                }
                "query_layout" => {
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "layout_snapshot",
                            "w": 240,
                            "h": 240,
                            "nodes": [
                                {"entity_id": 1, "parent_id": 0, "x": 0, "y": 0, "w": 240, "h": 240, "pad": [0,0,0,0], "kind": 0}
                            ],
                        })
                        .to_string(),
                    );
                }
                "query_models" => {
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "model_delta",
                            "slot": 1,
                            "field_idx": 0,
                            "kind": "I32",
                            "value": 99,
                        })
                        .to_string(),
                    );
                }
                _ => {
                    // Fire-and-forget control messages (`pointer`, `set_theme`, `set_power_level`, etc.)
                }
            }
        }
        let _ = stream.set_read_timeout(None);
    });

    let ws_url = format!("ws://{addr}");
    let mut sess = BridgeSession::connect(&ws_url, Duration::from_secs(3)).expect("bridge connect");
    let tmp = TempDir::new("mircc-live-cli-bridge");
    let cache_root = tmp.path().join(".mirui-cache");

    let (info_out, _) = run_cmd(&LiveCommand::Info, &mut sess, &cache_root, true);
    let info: Value = serde_json::from_str(&info_out).unwrap();
    assert_eq!(info["device_name"], "Bridge Mock Display");
    assert_eq!(info["active_mirx_len"], 1024);
    assert_eq!(info["active_mirx_crc32"], "0x11223344");

    let bundle_path = tmp.path().join("sample.mirx");
    std::fs::write(&bundle_path, vec![0xAA; 1024]).unwrap();

    // Auto-delta upload via bridge
    let (up_delta_out, _) = run_cmd(
        &LiveCommand::Upload(UploadArgs {
            input: bundle_path.clone(),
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
        &mut sess,
        &cache_root,
        true,
    );
    let up_delta: Value = serde_json::from_str(&up_delta_out).unwrap();
    assert_eq!(up_delta["upload_kind"], "delta_full");
    assert_eq!(up_delta["wire_bytes"], 96);

    // Forced `--full` upload via bridge
    let (up_full_out, _) = run_cmd(
        &LiveCommand::Upload(UploadArgs {
            input: bundle_path,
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
        &mut sess,
        &cache_root,
        true,
    );
    let up_full: Value = serde_json::from_str(&up_full_out).unwrap();
    assert_eq!(up_full["upload_kind"], "full");
    assert_eq!(up_full["wire_bytes"], 1024);

    let (pin_out, _) = run_cmd(
        &LiveCommand::Pin(PinArgs {
            input: None,
            preview: 0,
            theme: String::new(),
            dark: true,
            light: false,
            full: false,
            apis: Vec::new(),
        }),
        &mut sess,
        &cache_root,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&pin_out).unwrap()["bytes"],
        1024
    );

    let (prev_out, _) = run_cmd(
        &LiveCommand::Preview { index: 1 },
        &mut sess,
        &cache_root,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&prev_out).unwrap()["ok"],
        true
    );

    let (layout_out, _) = run_cmd(&LiveCommand::Layout, &mut sess, &cache_root, true);
    assert_eq!(
        serde_json::from_str::<Value>(&layout_out).unwrap()["nodes"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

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
    assert_eq!(
        serde_json::from_str::<Value>(&state_out).unwrap()[0]["value"],
        99
    );

    let (logs_out, _) = run_cmd(
        &LiveCommand::Logs(LogsArgs {
            level: CliLogLevel::Info,
            grep: Some("bench".into()),
            duration: Some(0.0),
            telemetry: false,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    assert!(logs_out.contains("bridge-bench-line"));

    drop(sess);
    let _ = srv.join();
    assert_eq!(*seen_full_flags.lock().unwrap(), vec![false, true]);
    let _ = ErrorKind::WouldBlock;
}

#[test]
fn watch_reloads_modified_source_via_delta_and_streams_logs() {
    let pipe = Arc::new(Mutex::new(SharedPipe::default()));
    let dev_link = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: false,
    };
    let host_link = PipeEnd {
        pipe: Arc::clone(&pipe),
        is_host: true,
    };
    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);

    let dev_thread = thread::spawn(move || {
        let mut host = LiveHost::new(dev_link)
            .with_device_name("Watch Loopback")
            .with_free_heap_fn(|| 131_072);
        let build_preview = |h: &mut LiveHost<PipeEnd>, surface| {
            let mut app = App::builder(surface)
                .renderer(SwRendererFactory::affine())
                .manual_clock()
                .build();
            app.add_resource(VmRuntime::new());
            let _ = h.attach(&mut app);
            app
        };
        let surface = FramebufSurface::builder(128, 128, |_, _| {}).build();
        let app = build_preview(&mut host, surface);
        let mut preview = LivePreview::new(app, build_preview);
        let mut now_ns = 16_000_000u64;
        while !stop_bg.load(Ordering::Relaxed) {
            let _ = preview.tick(&mut host, now_ns);
            now_ns = now_ns.wrapping_add(16_000_000);
            thread::sleep(Duration::from_millis(2));
        }
    });

    let tmp = TempDir::new("mircc-live-cli-watch");
    let cache_root = tmp.path().join(".mirui-cache");
    let src_path = tmp.path().join("watch_panel.rs");
    let make_src = |tag: &str| {
        format!(
            r#"
use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[compose(export)]
pub fn panel() -> Entity {{
    ui! {{
        Column(frame: Dimension::FULL) {{
            Text("Watch mode steady banner line alpha one two three four")
            Text("Watch mode steady banner line beta five six seven eight")
            Text("Watch mode steady banner line gamma nine ten eleven twelve")
            Text("{tag}")
        }}
    }}
}}
"#
        )
    };
    std::fs::write(&src_path, make_src("WATCH_REV_A")).unwrap();

    let writer_path = src_path.clone();
    let writer_src = make_src("WATCH_REV_B_EDITED");
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(350));
        std::fs::write(&writer_path, writer_src).unwrap();
    });

    let client = HostClient::new(host_link).with_poll_sleep(Duration::from_millis(1));
    let mut sess = DirectSession::from_host_client(
        client,
        "loopback://watch",
        Duration::from_secs(4),
        Some(cache_root.clone()),
    )
    .expect("handshake watch");

    let (watch_out, watch_err) = run_cmd(
        &LiveCommand::Watch(WatchArgs {
            input: src_path,
            preview: 0,
            theme: String::new(),
            dark: true,
            light: false,
            full: false,
            apis: Vec::new(),
            icu: None,
            cache_dir: None,
            offline: false,
            no_logs: false,
            duration: Some(1.6),
        }),
        &mut sess,
        &cache_root,
        true,
    );
    let _ = writer.join();
    stop.store(true, Ordering::Relaxed);
    let _ = dev_thread.join();

    assert!(watch_err.is_empty(), "unexpected watch stderr: {watch_err}");
    let uploads: Vec<Value> = watch_out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["event"] == "upload")
        .collect();
    assert!(
        uploads.len() >= 2,
        "expected initial upload + debounced reload, got: {watch_out}"
    );
    assert_eq!(uploads[0]["upload_kind"], "full");
    assert_eq!(uploads[1]["upload_kind"], "delta_full");
    assert!(
        uploads[1]["wire_bytes"].as_u64().unwrap() < uploads[1]["target_bytes"].as_u64().unwrap(),
        "watch reload must use smaller differential wire payload: {:?}",
        uploads[1]
    );
}
