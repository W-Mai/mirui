use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mircc::live::{DirectSession, LiveCommand, WatchArgs};
use mirui::app::App;
use mirui::render::SwRendererFactory;
use mirui::surface::framebuf::FramebufSurface;
use mirui_live::device::{LiveHost, LivePreview};
use mirui_live::host::HostClient;
use mirui_test_support::temp::TempDir;
use mirvm::VmRuntime;
use serde_json::Value;

use super::{PipeEnd, SharedPipe, run_cmd};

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
