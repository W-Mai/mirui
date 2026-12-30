use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use mircc::live::ws::ws_accept_key;
use mircc::live::{
    BridgeSession, CliLogLevel, CliPowerLevel, InputAction, LiveCommand, LiveSession, LogsArgs,
    PinArgs, StateAction, StateArgs, ThemeArgs, UploadArgs,
};
use mirui_live::wire::{
    API_FLAG_HAS_DESC, MANIFEST_VERSION, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED, XrayBox, XrayRect,
    XrayState,
};
use mirui_schema::api::wire;
use mirui_test_support::temp::TempDir;
use serde_json::{Value, json};

use super::{DEMO_API_DESC, run_cmd};

fn b64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n =
            (u32::from(input[i]) << 16) | (u32::from(input[i + 1]) << 8) | u32::from(input[i + 2]);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        out.push(TABLE[(n & 0x3F) as usize] as char);
        i += 3;
    }
    match input.len() - i {
        1 => {
            let n = u32::from(input[i]) << 16;
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = (u32::from(input[i]) << 16) | (u32::from(input[i + 1]) << 8);
            out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn send_ws_server_frame(stream: &mut TcpStream, fin: bool, opcode: u8, payload: &[u8]) {
    let mut frame = Vec::with_capacity(10 + payload.len());
    frame.push((if fin { 0x80 } else { 0x00 }) | (opcode & 0x0F));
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

fn send_ws_server_text(stream: &mut TcpStream, text: &str) {
    send_ws_server_frame(stream, true, 0x1, text.as_bytes());
}

fn read_ws_client_frame(stream: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).ok()?;
    let opcode = hdr[0] & 0x0F;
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
    Some((opcode, payload))
}

fn accept_ws_handshake(stream: &mut TcpStream) -> bool {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut req_buf = Vec::new();
    let mut byte = [0u8; 1];
    while !req_buf.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return false;
        }
        req_buf.push(byte[0]);
    }
    let req_str = String::from_utf8_lossy(&req_buf);
    let Some(key) = req_str
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("sec-websocket-key"))
        .map(|(_, v)| v.trim().to_string())
    else {
        return false;
    };
    let accept = ws_accept_key(&key);
    let resp = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    stream.write_all(resp.as_bytes()).is_ok() && stream.flush().is_ok()
}

fn welcome_payload(session: u32) -> Value {
    json!({
        "type": "welcome",
        "session": session,
        "proto_version": 4,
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
}

#[test]
fn bridge_session_multiplexes_all_commands_reconnect_and_ws_framing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_uploads = Arc::new(Mutex::new(Vec::<(u64, bool)>::new()));
    let seen_xray = Arc::new(Mutex::new(None::<Value>));
    let seen_controls = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_pong = Arc::new(Mutex::new(Vec::<u8>::new()));

    let seen_uploads_srv = Arc::clone(&seen_uploads);
    let seen_xray_srv = Arc::clone(&seen_xray);
    let seen_controls_srv = Arc::clone(&seen_controls);
    let seen_pong_srv = Arc::clone(&seen_pong);

    let srv = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        if !accept_ws_handshake(&mut stream) {
            return;
        }

        // Initial serial_status(connected: true) + welcome(session=9) + log + telemetry.
        send_ws_server_text(
            &mut stream,
            &json!({ "type": "serial_status", "connected": true, "port": "mock", "error": null })
                .to_string(),
        );
        // Deliver welcome split across 2 WebSocket fragments with an interleaved Ping!
        let welcome_str = welcome_payload(9).to_string();
        let welcome_bytes = welcome_str.as_bytes();
        let mid = welcome_bytes.len() / 2;
        send_ws_server_frame(&mut stream, false, 0x1, &welcome_bytes[..mid]);
        send_ws_server_frame(&mut stream, true, 0x9, b"hb42");
        send_ws_server_frame(&mut stream, true, 0x0, &welcome_bytes[mid..]);

        send_ws_server_text(
            &mut stream,
            &json!({ "type": "log", "session": 9, "level": 0, "msg": "bridge-bench-line" })
                .to_string(),
        );
        send_ws_server_text(
            &mut stream,
            &json!({
                "type": "telemetry",
                "free_heap": 490_000,
                "fps": 59.8,
                "reloads": 2,
                "last_frame_us": 4200,
                "mirx_bytes": 1024,
                "xray_on": false,
            })
            .to_string(),
        );

        let mut manifest_bytes = Vec::new();
        manifest_bytes.push(MANIFEST_VERSION);
        manifest_bytes.push(1); // projective = Some(false)
        manifest_bytes.extend_from_slice(&2u16.to_le_bytes());
        for (ns, fp, flags) in [
            ("lang", 0u64, 0u8),
            ("demo_ext", DEMO_API_DESC.fingerprint, API_FLAG_HAS_DESC),
        ] {
            manifest_bytes.extend_from_slice(&(ns.len() as u16).to_le_bytes());
            manifest_bytes.extend_from_slice(ns.as_bytes());
            manifest_bytes.extend_from_slice(&1u32.to_le_bytes());
            manifest_bytes.extend_from_slice(&fp.to_le_bytes());
            manifest_bytes.push(flags);
            manifest_bytes.push(0); // Dense
            manifest_bytes.extend_from_slice(&1u32.to_le_bytes());
            manifest_bytes.extend_from_slice(&0u32.to_le_bytes());
        }
        let manifest_b64 = b64_encode(&manifest_bytes);
        let desc_b64 = b64_encode(&wire::encode(&DEMO_API_DESC));

        let mut active_session = 9u64;
        let mut upload_count = 0usize;

        while let Some((opcode, payload)) = read_ws_client_frame(&mut stream) {
            if opcode == 0x8 {
                break;
            }
            if opcode == 0xA {
                *seen_pong_srv.lock().unwrap() = payload;
                continue;
            }
            let text = String::from_utf8(payload).unwrap();
            let v: Value = serde_json::from_str(&text).unwrap();
            let req = v.get("request").and_then(|x| x.as_u64()).unwrap_or(0);
            let sess = v.get("session").and_then(|x| x.as_u64()).unwrap_or(0);
            match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "query_caps" => {
                    assert_eq!(sess, active_session);
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "caps_manifest",
                            "session": active_session,
                            "request": req,
                            "manifest_b64": manifest_b64,
                        })
                        .to_string(),
                    );
                }
                "query_api_desc" => {
                    assert_eq!(sess, active_session);
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "api_desc",
                            "session": active_session,
                            "request": req,
                            "namespace": "demo_ext",
                            "desc_b64": desc_b64,
                        })
                        .to_string(),
                    );
                }
                "upload_mirx" => {
                    assert_eq!(sess, active_session);
                    let full = v.get("full").and_then(|x| x.as_bool()).unwrap_or(false);
                    seen_uploads_srv.lock().unwrap().push((sess, full));
                    upload_count += 1;
                    let (kind, wire_bytes) = if full {
                        ("full", 1024u64)
                    } else {
                        ("delta_full", 96u64)
                    };
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "module_status",
                            "session": active_session,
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
                    // Simulate a device reboot/reconnect right after upload #1 so
                    // Bridge broadcasts a new `welcome` with session=10!
                    if upload_count == 1 {
                        active_session = 10;
                        send_ws_server_text(&mut stream, &welcome_payload(10).to_string());
                    }
                }
                "pin_module" => {
                    assert_eq!(sess, active_session);
                    let pin = v.get("pin").and_then(|x| x.as_bool()).unwrap_or(false);
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "pin_status",
                            "session": active_session,
                            "request": req,
                            "ok": true,
                            "pinned": pin,
                            "bytes": if pin { 1024 } else { 0 },
                        })
                        .to_string(),
                    );
                }
                "select_preview" => {
                    assert_eq!(sess, active_session);
                    send_ws_server_text(
                        &mut stream,
                        &json!({
                            "type": "preview_status",
                            "session": active_session,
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
                "set_xray" => {
                    *seen_xray_srv.lock().unwrap() = Some(v);
                }
                other => {
                    seen_controls_srv.lock().unwrap().push(other.to_string());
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
    assert_eq!(info["session"], 9);
    assert_eq!(info["active_mirx_len"], 1024);
    assert_eq!(info["active_mirx_crc32"], "0x11223344");

    // caps + mrapi over Bridge
    let (caps_out, _) = run_cmd(&LiveCommand::Caps, &mut sess, &cache_root, true);
    let caps_json: Value = serde_json::from_str(&caps_out).unwrap();
    assert!(
        caps_json["apis"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["namespace"] == "demo_ext" && a["has_desc"] == true)
    );
    let mrapi_dir = tmp.path().join("bridge-mrapi");
    let (mrapi_out, _) = run_cmd(
        &LiveCommand::Mrapi {
            out: Some(mrapi_dir.clone()),
            stub: true,
            namespace: Some("demo_ext".into()),
        },
        &mut sess,
        &cache_root,
        true,
    );
    assert_eq!(
        serde_json::from_str::<Value>(&mrapi_out).unwrap()[0]["namespace"],
        "demo_ext"
    );
    assert!(mrapi_dir.join("demo_ext.mrapi").is_file());
    assert!(mrapi_dir.join("demo_ext.d.rs").is_file());

    let bundle_path = tmp.path().join("sample.mirx");
    std::fs::write(&bundle_path, vec![0xAA; 1024]).unwrap();

    // Upload #1 (session=9) triggers mid-session `welcome(session=10)` from Bridge.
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

    // Drain logs + telemetry (also ingests the queued mid-session `welcome(session=10)`!).
    let (logs_out, _) = run_cmd(
        &LiveCommand::Logs(LogsArgs {
            level: CliLogLevel::Info,
            grep: Some("bench".into()),
            duration: Some(0.08),
            telemetry: true,
            history: false,
        }),
        &mut sess,
        &cache_root,
        true,
    );
    assert!(logs_out.contains("bridge-bench-line"));
    assert!(logs_out.contains("\"type\":\"telemetry\""));
    assert_eq!(
        sess.device_info().session,
        10,
        "mid-session welcome must update session id"
    );

    // Upload #2 MUST use updated session=10 (mock server asserts sess == active_session!).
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
            icu: None,
            cache_dir: None,
            offline: false,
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

    // Control commands + rich XrayState (selected, hovered, boxes) over Bridge
    for cmd in [
        LiveCommand::State(StateArgs {
            watch: false,
            duration: None,
            action: Some(StateAction::Set {
                target: "1.0".into(),
                value: "77".into(),
                kind: "i32".into(),
            }),
        }),
        LiveCommand::Input {
            action: InputAction::Tap {
                x: 12,
                y: 34,
                hold_ms: 0,
            },
        },
        LiveCommand::Power {
            level: CliPowerLevel::Ambient,
        },
        LiveCommand::Theme(ThemeArgs {
            dark: false,
            light: false,
            name: "studio".into(),
            tokens: vec!["Primary=#112233".into()],
            reset: true,
        }),
        LiveCommand::Locale {
            tag: "en-US".into(),
        },
        LiveCommand::Playback {
            pause: true,
            resume: false,
            scale: 0.25,
        },
    ] {
        let (out, _) = run_cmd(&cmd, &mut sess, &cache_root, true);
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["ok"], true);
    }

    let mut xray = XrayState::empty();
    xray.flags = XRAY_FLAG_ENABLED | XRAY_FLAG_ALL_BOXES;
    xray.selected = XrayRect {
        x: 10,
        y: 20,
        w: 30,
        h: 40,
    };
    xray.hovered = XrayRect {
        x: 1,
        y: 2,
        w: 3,
        h: 4,
    };
    xray.pad = [2, 3, 4, 5];
    xray.box_count = 1;
    xray.boxes[0] = XrayBox {
        rect: XrayRect {
            x: 5,
            y: 6,
            w: 70,
            h: 80,
        },
        kind: 2,
    };
    sess.set_xray(&xray).expect("set_xray over bridge");

    drop(sess);
    let _ = srv.join();

    assert_eq!(*seen_pong.lock().unwrap(), b"hb42");
    assert_eq!(*seen_uploads.lock().unwrap(), vec![(9, false), (10, true)]);
    let xray_msg = seen_xray
        .lock()
        .unwrap()
        .clone()
        .expect("bridge received set_xray");
    assert_eq!(
        xray_msg["selected"],
        json!({"x": 10, "y": 20, "w": 30, "h": 40})
    );
    assert_eq!(xray_msg["hovered"], json!({"x": 1, "y": 2, "w": 3, "h": 4}));
    assert_eq!(
        xray_msg["boxes"],
        json!([{"x": 5, "y": 6, "w": 70, "h": 80, "kind": 2}])
    );
    let controls = seen_controls.lock().unwrap();
    for expected in [
        "set_model_field",
        "pointer",
        "set_power_level",
        "reset_color_tokens",
        "set_theme",
        "set_color_token",
        "set_locale",
        "set_playback",
    ] {
        assert!(
            controls.iter().any(|c| c == expected),
            "expected bridge command `{expected}`, got {controls:?}"
        );
    }
}

#[test]
fn bridge_session_fails_fast_on_serial_status_disconnected_on_connect_and_mid_session() {
    // 1. Idle bridge emitting `serial_status { connected: false }` on connect must fail immediately.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        if !accept_ws_handshake(&mut stream) {
            return;
        }
        send_ws_server_text(
            &mut stream,
            &json!({
                "type": "serial_status",
                "connected": false,
                "port": null,
                "error": "Device not connected",
            })
            .to_string(),
        );
        thread::sleep(Duration::from_millis(200));
    });

    let t0 = Instant::now();
    let err = BridgeSession::connect(&format!("ws://{addr}"), Duration::from_secs(4))
        .err()
        .expect("idle bridge must fail connect");
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "must fail fast on serial_status connected=false, took {:?}",
        t0.elapsed()
    );
    assert!(
        err.contains("Device not connected"),
        "unexpected err: {err}"
    );
    let _ = srv.join();

    // 2. Mid-session `serial_status { connected: false }` must immediately abort pending RPCs.
    let listener2 = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr2 = listener2.local_addr().unwrap();
    let srv2 = thread::spawn(move || {
        let (mut stream, _) = listener2.accept().unwrap();
        if !accept_ws_handshake(&mut stream) {
            return;
        }
        send_ws_server_text(&mut stream, &welcome_payload(4).to_string());
        if let Some((_, _)) = read_ws_client_frame(&mut stream) {
            send_ws_server_text(
                &mut stream,
                &json!({
                    "type": "serial_status",
                    "connected": false,
                    "port": null,
                    "error": "USB unplugged",
                })
                .to_string(),
            );
        }
        thread::sleep(Duration::from_millis(200));
    });

    let mut sess =
        BridgeSession::connect(&format!("ws://{addr2}"), Duration::from_secs(3)).expect("connect");
    let t1 = Instant::now();
    let err2 = sess
        .query_caps(Duration::from_secs(5))
        .expect_err("mid-session disconnect must abort query_caps");
    assert!(
        t1.elapsed() < Duration::from_secs(1),
        "must fail fast on mid-session disconnect, took {:?}",
        t1.elapsed()
    );
    assert!(err2.contains("USB unplugged"), "unexpected err: {err2}");
    let _ = srv2.join();

    // BridgeSession clearly reports that Tier 1-3 direct diagnostic commands require `-s <device>`.
    let listener3 = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr3 = listener3.local_addr().unwrap();
    let srv3 = thread::spawn(move || {
        let (mut stream, _) = listener3.accept().unwrap();
        if !accept_ws_handshake(&mut stream) {
            return;
        }
        send_ws_server_text(&mut stream, &welcome_payload(5).to_string());
        thread::sleep(Duration::from_millis(200));
    });
    let mut sess3 =
        BridgeSession::connect(&format!("ws://{addr3}"), Duration::from_secs(3)).expect("connect");
    let t = Duration::from_millis(100);
    assert!(sess3.query_perf(false, t).unwrap_err().contains("-s"));
    assert!(sess3.query_node(1, t).unwrap_err().contains("-s"));
    assert!(
        sess3
            .query_framebuffer(mirui_live::wire::FrameEncoding::Rle, t)
            .unwrap_err()
            .contains("-s")
    );
    assert!(sess3.query_crash(t).unwrap_err().contains("-s"));
    let _ = srv3.join();
}
