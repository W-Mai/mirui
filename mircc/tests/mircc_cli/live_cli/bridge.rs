use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mircc::live::ws::ws_accept_key;
use mircc::live::{
    BridgeSession, CliLogLevel, LiveCommand, LogsArgs, PinArgs, StateArgs, UploadArgs,
};
use mirui_test_support::temp::TempDir;
use serde_json::{Value, json};

use super::run_cmd;

fn send_ws_server_text(stream: &mut TcpStream, text: &str) {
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

fn read_ws_client_text(stream: &mut TcpStream) -> Option<String> {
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
                _ => {}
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
}
