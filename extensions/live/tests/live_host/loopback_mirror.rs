use mirui_test_support::alloc_track as tracking_allocator;

use std::net::TcpListener;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::MonoClock;
use mirui::types::Color;
use mirui::ui::theme::ColorToken;
use mirui_live::device::{LiveHost, LiveLimits, LivePollReport, LivePreview, LiveXray};
use mirui_live::host::{HostClient, HostEvent, OwnedWireVal, TcpByteStream, TransportRegistry};
use mirui_live::wire::{
    ByteStream, Caps, CobsLink, DEFAULT_MAX_ENCODED_FRAME, ModuleBegin, PointerEventKind, WireVal,
    XRAY_FLAG_ENABLED, XrayRect, XrayState,
};
use mirvm::{ModelSlotId, ModulePackage, Val, VmLimits, VmRuntime};

const SOURCE_V1: &str = r#"
use mirui::prelude::*;
use mirui::info;
use mirui::ui::widgets::{Button, Text};

#[model(export)]
pub struct Counter {
    #[observe]
    pub value: i32,
}

#[model]
impl Counter {
    pub fn new() -> Self {
        info!(target: "counter", "initial value {}", 42);
        Self { value: 42 }
    }

    pub fn inc(&mut self) {
        self.value = self.value + 10;
    }
}

#[compose(export)]
pub fn counter_card(counter: model!(Counter)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 8,
            gap: 4
        ) {
            Text (id: "title", "RPM")
            Text (id: "val", "{}", ${ counter.value() })
            Button (id: "inc", height: 24, "+10") on Tap {
                counter.inc();
            }
        }
    }
}

#[preview(name = "Main", size = (128, 128), theme = "dark")]
pub fn preview_main(counter: model!(Counter)) -> Entity {
    ui! { counter_card(counter) }
}
"#;

const SOURCE_V2: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

#[model(export)]
pub struct Counter {
    #[observe]
    pub value: i32,
}

#[model]
impl Counter {
    pub fn new() -> Self {
        Self { value: 42 }
    }

    pub fn inc(&mut self) {
        self.value = self.value + 10;
    }
}

#[compose(export)]
pub fn counter_card(counter: model!(Counter)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 8,
            gap: 4
        ) {
            Text (id: "title", "RPM2")
            Text (id: "val", "{}", ${ counter.value() })
            Button (id: "inc", height: 24, "+10") on Tap {
                counter.inc();
            }
        }
    }
}

#[preview(name = "Main", size = (128, 128), theme = "dark")]
pub fn preview_main(counter: model!(Counter)) -> Entity {
    ui! { counter_card(counter) }
}
"#;

fn compile_demo(source: &str) -> Vec<u8> {
    let compiled = Compiler::new()
        .with_module_name("playground")
        .compile_str(source)
        .expect("compile demo");
    ModulePackage::new(compiled.mrvm_bytes)
        .encode_mirx()
        .expect("encode mirx")
}

#[derive(Clone, Default)]
struct PipeEnd {
    rx: Arc<Mutex<std::collections::VecDeque<u8>>>,
    tx: Arc<Mutex<std::collections::VecDeque<u8>>>,
}

fn memory_pipe_pair() -> (PipeEnd, PipeEnd) {
    let a_to_b = Arc::new(Mutex::new(std::collections::VecDeque::new()));
    let b_to_a = Arc::new(Mutex::new(std::collections::VecDeque::new()));
    (
        PipeEnd {
            rx: Arc::clone(&b_to_a),
            tx: Arc::clone(&a_to_b),
        },
        PipeEnd {
            rx: a_to_b,
            tx: b_to_a,
        },
    )
}

impl ByteStream for PipeEnd {
    type Error = std::io::Error;

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut q = self.rx.lock().unwrap();
        let mut n = 0;
        while n < buf.len() {
            let Some(b) = q.pop_front() else {
                break;
            };
            buf[n] = b;
            n += 1;
        }
        Ok(n)
    }

    fn write_nonblocking(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut q = self.tx.lock().unwrap();
        q.extend(data);
        Ok(data.len())
    }
}

#[cfg(feature = "preflight")]
// #region live-package-check
fn check_package(
    device: &mirui_live::manifest::DeviceManifest<'_>,
    limit: u32,
    mirx: Vec<u8>,
) -> Result<mirvm::Module, Box<dyn std::error::Error>> {
    if mirx.len() > limit as usize {
        return Err("Package exceeds the device limit".into());
    }
    let module = mirvm::Module::from_mirx(mirx)?;
    let support = device.native_support().ok_or("Invalid native call table")?;
    let issues = module.native_issues(&support)?;
    if !issues.is_empty() {
        return Err(format!("Unavailable native imports {issues:?}").into());
    }
    Ok(module)
}
// #endregion live-package-check

#[test]
fn full_bidirectional_session_over_tcp_socket() {
    let v1_bytes = compile_demo(SOURCE_V1);
    let v2_bytes = compile_demo(SOURCE_V2);

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind tcp");
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_device = Arc::clone(&stop);
    let device_mutate_flag = Arc::new(AtomicBool::new(false));
    let device_mutate_rx = Arc::clone(&device_mutate_flag);

    let device_thread = thread::spawn(move || {
        let (stream, _) = listener.accept().expect("accept");
        let link = CobsLink::<TcpByteStream, 2048>::new(
            TcpByteStream::from_stream(stream).expect("tcp stream"),
        );

        let mut app = App::headless(128, 128);
        app.add_resource(MonoClock::manual(0));

        let mut limits = LiveLimits::desktop();
        limits.telemetry_interval_ms = 0;
        limits.model_sync = mirui_live::device::ModelSyncMode::Periodic(5);

        let mut live = LiveHost::new(link)
            .with_device_name("Headless-TCP")
            .with_limits(limits);
        live.attach(&mut app);

        let mut now_ms: u64 = 0;
        while !stop_device.load(Ordering::Relaxed) {
            let report = live.poll(&mut app, now_ms);
            if report.force_full_render {
                let _ = app.render();
            }

            if device_mutate_rx.swap(false, Ordering::SeqCst) {
                let _ =
                    VmRuntime::set_model_field(&mut app.world, ModelSlotId(0), 0, Val::i32(777));
                app.step();
                let _ = app.render();
                live.notify_device_pointer(PointerEventKind::Down, 64, 64);
            }

            now_ms += 5;
            thread::sleep(Duration::from_millis(2));
        }

        let title_text = app
            .find_by_id("title")
            .and_then(|e| app.text_of(e))
            .map(|c| c.into_owned());
        let primary = app.theme().resolve(ColorToken::Primary);
        let shadow = app.theme().resolve(ColorToken::Shadow);
        let xray = app
            .world
            .resource::<LiveXray>()
            .map(|r| r.0)
            .unwrap_or_default();
        (title_text, primary, shadow, xray)
    });

    // Host connects via extensible `TransportRegistry` (zero hardcoded transport enum!)
    let registry = TransportRegistry::with_defaults();
    let (link, _label) = registry.open(&format!("tcp://{addr}")).expect("open tcp");
    let mut client = HostClient::new(link);

    let info = client.hello(Duration::from_secs(2)).expect("hello");
    assert_eq!(info.device_name, "Headless-TCP");
    assert_eq!((info.viewport_w, info.viewport_h), (128, 128));
    assert!(info.caps.contains(Caps::MODEL_MIRROR));
    assert!(info.caps.contains(Caps::LAYOUT_MIRROR));
    assert!(info.window_size >= 4);
    assert!(info.caps.contains(Caps::NATIVE_MANIFEST));
    let snapshot = client.query_caps(Duration::from_secs(2)).unwrap();
    let manifest = mirui_live::manifest::DeviceManifest::decode(&snapshot).unwrap();
    assert!(manifest.apis.iter().any(|api| api.namespace == "mirui"));
    #[cfg(feature = "preflight")]
    let checked = {
        let limit = u32::try_from(v1_bytes.len()).unwrap();
        assert!(limit <= info.max_module_bytes);
        assert!(check_package(&manifest, limit - 1, v1_bytes.clone()).is_err());
        check_package(&manifest, limit, v1_bytes).expect("accept the exact limit")
    };
    #[cfg(feature = "preflight")]
    let package = checked.raw_bytes();
    #[cfg(not(feature = "preflight"))]
    let package = v1_bytes.as_slice();

    let st1 = client
        .upload_module("playground", package, 0, true, "")
        .expect("upload v1");
    assert!(
        matches!(st1, HostEvent::ModuleStatus { ok: true, .. }),
        "unexpected st1: {st1:?}"
    );

    client
        .set_model_field(0, 0, WireVal::I32(500))
        .expect("set model");
    thread::sleep(Duration::from_millis(30));

    let mut events = Vec::new();
    client.drain_events(&mut events).unwrap();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, HostEvent::ModelDelta { .. })),
        "host-originated model edit must be echo-suppressed"
    );

    assert!(events.iter().any(|event| matches!(
        event, HostEvent::Log { level, msg }
        if *level == mirui::core::log::Level::Info as u8 && msg == "[counter] initial value 42"
    )));

    let st2 = client
        .upload_module("playground", &v2_bytes, 0, true, "")
        .expect("upload v2");
    assert!(matches!(st2, HostEvent::ModuleStatus { ok: true, .. }));

    // Bidirectional real ECS LayoutSnapshot
    client.query_layout().expect("query layout");
    let mut layout = None;
    for _ in 0..100 {
        events.clear();
        client.drain_events(&mut events).unwrap();
        if let Some(HostEvent::LayoutSnapshot(snap)) = events
            .drain(..)
            .find(|e| matches!(e, HostEvent::LayoutSnapshot(_)))
        {
            layout = Some(snap);
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let layout = layout.expect("must receive real device LayoutSnapshot");
    assert_eq!((layout.viewport_w, layout.viewport_h), (128, 128));
    assert!(layout.nodes.len() >= 3);

    // Bidirectional ModelDelta & DevicePointer
    device_mutate_flag.store(true, Ordering::SeqCst);
    let mut saw_model_777 = false;
    let mut saw_device_pointer = false;
    for _ in 0..100 {
        events.clear();
        client.drain_events(&mut events).unwrap();
        for ev in events.drain(..) {
            match ev {
                HostEvent::ModelDelta {
                    slot: 0,
                    field_idx: 0,
                    value: OwnedWireVal::I32(777),
                } => saw_model_777 = true,
                HostEvent::DevicePointer {
                    kind: PointerEventKind::Down,
                    x: 64,
                    y: 64,
                } => saw_device_pointer = true,
                _ => {}
            }
        }
        if saw_model_777 && saw_device_pointer {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(saw_model_777);
    assert!(saw_device_pointer);

    // Schema-backed ColorToken override (including Shadow!) + X-Ray push
    client
        .set_color_token("Primary", [0x12, 0x34, 0x56, 0xFF])
        .expect("set primary");
    client
        .set_color_token("Shadow", [0x01, 0x02, 0x03, 0x80])
        .expect("set shadow");
    let mut xray = XrayState::empty();
    xray.flags = XRAY_FLAG_ENABLED;
    xray.selected = XrayRect {
        x: 8,
        y: 8,
        w: 64,
        h: 24,
    };
    client.set_xray(&xray).expect("set xray");
    thread::sleep(Duration::from_millis(30));

    stop.store(true, Ordering::Relaxed);
    let (title_text, primary, shadow, final_xray) = device_thread.join().expect("device thread");
    assert_eq!(title_text.as_deref(), Some("RPM2"));
    assert_eq!(primary, Color::rgba(0x12, 0x34, 0x56, 0xFF));
    assert_eq!(shadow, Color::rgba(0x01, 0x02, 0x03, 0x80));
    assert_eq!(final_xray, xray);
}

#[test]
fn live_reuses_the_configured_app_vm_without_changing_its_limits() {
    let (_, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(32, 32);
    let limits = VmLimits {
        value_stack_slots: 321,
        ..VmLimits::mcu_standard()
    };
    app.add_resource(VmRuntime::new().with_vm_limits(limits));
    let mut device = LiveHost::new(CobsLink::<PipeEnd, DEFAULT_MAX_ENCODED_FRAME>::new(
        dev_pipe,
    ));
    let vm = device.attach(&mut app);
    assert_eq!(vm.vm_limits(), limits);
    vm.set_vm_limits(VmLimits::mcu_standard());
    assert_eq!(
        app.world.resource::<VmRuntime>().unwrap().vm_limits(),
        VmLimits::mcu_standard()
    );
}

#[test]
fn a_new_hello_discards_only_the_incomplete_upload() {
    use mirui_live::wire::{Hello, ModuleChunk, PROTOCOL_VERSION, StatusCode, WireMessage};
    type Link = CobsLink<PipeEnd, DEFAULT_MAX_ENCODED_FRAME>;

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(128, 128);
    let limits = LiveLimits {
        model_sync: mirui_live::device::ModelSyncMode::Periodic(80),
        ..LiveLimits::default()
    };
    let mut device = LiveHost::new(Link::new(dev_pipe)).with_limits(limits);
    device.attach(&mut app);
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);

    connect(&mut host, &mut device, &mut app);
    let transfer = host.next_transfer_id().unwrap();
    let begin = ModuleBegin {
        transfer,
        total_len: 8,
        crc32: 0,
        token: "playground",
    };
    let chunk = ModuleChunk {
        transfer,
        offset: 0,
        data: &[1, 2, 3, 4],
    };
    let timeout = Duration::from_secs(1);
    host.send(&begin).unwrap();
    let first = host.send(&chunk).unwrap();
    assert!(device.poll(&mut app, 10).transfer_active);
    assert_eq!(
        host.wait_ack(first, ModuleChunk::ID, timeout).unwrap(),
        (StatusCode::Ok, 4)
    );

    host.send(&Hello {
        proto_version: PROTOCOL_VERSION,
        max_frame: 256,
        window_size: 1,
    })
    .unwrap();
    let stale = host.send(&ModuleChunk { offset: 4, ..chunk }).unwrap();
    assert!(!device.poll(&mut app, 11).transfer_active);
    host.poll().unwrap();
    assert!(
        host.wait_ack(stale, ModuleChunk::ID, Duration::ZERO)
            .is_err()
    );
    let transfer = host.next_transfer_id().unwrap();
    host.send(&ModuleBegin { transfer, ..begin }).unwrap();
    let retry = host.send(&ModuleChunk { transfer, ..chunk }).unwrap();
    assert!(device.poll(&mut app, 12).transfer_active);
    assert_eq!(
        host.wait_ack(retry, ModuleChunk::ID, timeout).unwrap(),
        (StatusCode::Ok, 4)
    );
}

#[test]
fn transfer_watchdog_aborts_stalled_upload_and_recovers() {
    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));

    let mut limits = LiveLimits::mcu_256k();
    limits.transfer_timeout_ms = 500;
    let mut device = LiveHost::new(CobsLink::<PipeEnd, DEFAULT_MAX_ENCODED_FRAME>::new(
        dev_pipe,
    ))
    .with_limits(limits);
    device.attach(&mut app);

    let mut host = HostClient::new(CobsLink::<PipeEnd, DEFAULT_MAX_ENCODED_FRAME>::new(
        host_pipe,
    ))
    .with_poll_sleep(Duration::ZERO);

    connect(&mut host, &mut device, &mut app);
    // Send a ModuleBegin via generic `HostClient::send()` with no chunks following.
    host.send(&ModuleBegin {
        transfer: host.next_transfer_id().unwrap(),
        total_len: 1024,
        crc32: 0x1234_5678,
        token: "playground",
    })
    .unwrap();

    assert!(device.poll(&mut app, 100).transfer_active);
    assert!(device.poll(&mut app, 400).transfer_active);
    assert!(!device.poll(&mut app, 650).transfer_active);

    let mut events = Vec::new();
    host.drain_events(&mut events).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, HostEvent::Log { msg, .. } if msg.contains("timeout"))),
        "device should emit timeout abort log"
    );
}

#[test]
fn incompatible_native_api_preserves_splash_and_running_preview_until_retry() {
    check_native_rejection(mirvm::native_profile! {}, false);
}

#[test]
fn omitted_call_preserves_splash_and_running_preview_until_retry() {
    use mirui::api::{Mirx, NativeApi};
    let profile = mirvm::native_profile! {
        Mirx => ("mirx", Mirx::BINDING.description.version, Mirx::BINDING.description.fingerprint, [0]),
    };
    check_native_rejection(profile, true);
}

type Link = CobsLink<PipeEnd, DEFAULT_MAX_ENCODED_FRAME>;

fn connect(
    host: &mut HostClient<Link>,
    device: &mut LiveHost<Link>,
    app: &mut App<mirui::surface::framebuf::FramebufSurface<mirui::app::HeadlessFlush>>,
) {
    host.send(&mirui_live::wire::Hello {
        proto_version: mirui_live::wire::PROTOCOL_VERSION,
        max_frame: 300,
        window_size: 4,
    })
    .unwrap();
    device.poll(app, 0);
    host.poll().unwrap();
    assert!(host.device_info().is_some());
}

#[test]
fn stale_frames_and_replayed_receipts_never_replace_the_live_generation() {
    use mirui_live::wire::{
        Hello, ModuleAbort, ModuleChunk, ModuleCommit, PROTOCOL_VERSION, StatusCode, TransferId,
        WireMessage,
    };
    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    let mut device = LiveHost::new(Link::new(dev_pipe))
        .with_module_storage(mirui::core::storage::MemoryStorage::new(), 0);
    device.attach(&mut app);
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let bytes = compile_demo(SOURCE_V1);
    connect(&mut host, &mut device, &mut app);
    let first = host.next_transfer_id().unwrap();
    transfer(&mut host, &mut device, &mut app, "counter", &bytes, false).unwrap();
    let installed = device.active_module_id();
    let commit = ModuleCommit {
        transfer: first,
        preview_idx: 0,
        dark: false,
        theme: "",
    };
    for (msg, ok) in [
        (commit, true),
        (
            ModuleCommit {
                preview_idx: 256,
                ..commit
            },
            false,
        ),
        (commit, true),
    ] {
        host.send(&msg).unwrap();
        device.poll(&mut app, 1);
        let mut events = Vec::new();
        host.drain_events(&mut events).unwrap();
        assert!(
            events
                .iter()
                .any(|e| matches!(e,HostEvent::ModuleStatus{ok:answer,..} if *answer==ok))
        );
        assert_eq!(device.active_module_id(), installed);
        assert_eq!(device.reloads(), 1);
    }
    connect(&mut host, &mut device, &mut app);
    let current = host.next_transfer_id().unwrap();
    let begin = ModuleBegin {
        transfer: current,
        total_len: 64,
        crc32: 0,
        token: "counter",
    };
    host.send(&begin).unwrap();
    assert!(device.poll(&mut app, 2).transfer_active);
    host.send(&ModuleAbort { transfer: first }).unwrap();
    host.send(&ModuleChunk {
        transfer: first,
        offset: 0,
        data: b"stale",
    })
    .unwrap();
    host.send(&ModuleBegin {
        transfer: TransferId {
            number: 999,
            ..first
        },
        ..begin
    })
    .unwrap();
    host.send(&Hello {
        proto_version: PROTOCOL_VERSION.wrapping_add(1),
        max_frame: 300,
        window_size: 1,
    })
    .unwrap();
    assert!(device.poll(&mut app, 3).transfer_active);
    host.send(&ModuleChunk {
        transfer: current,
        offset: 0,
        data: b"current",
    })
    .unwrap();
    assert!(device.poll(&mut app, 4).transfer_active);
    host.send(&ModuleAbort { transfer: current }).unwrap();
    assert!(!device.poll(&mut app, 5).transfer_active);
    connect(&mut host, &mut device, &mut app);
    let current = host.next_transfer_id().unwrap();
    host.send(&ModuleBegin {
        transfer: current,
        ..begin
    })
    .unwrap();
    let seq = host
        .send(&ModuleChunk {
            transfer: current,
            offset: 0,
            data: b"new",
        })
        .unwrap();
    device.poll(&mut app, 6);
    assert_eq!(
        host.wait_ack(seq, ModuleChunk::ID, Duration::from_secs(1))
            .unwrap(),
        (StatusCode::Ok, 3)
    );
    assert_eq!(device.active_module_id(), installed);
    assert_eq!(device.reloads(), 1);
}

fn transfer(
    host: &mut HostClient<Link>,
    device: &mut LiveHost<Link>,
    app: &mut App<mirui::surface::framebuf::FramebufSurface<mirui::app::HeadlessFlush>>,
    token: &str,
    bytes: &[u8],
    dark: bool,
) -> Result<(), String> {
    transfer_at(host, device, app, token, bytes, dark, 0)
}

fn transfer_at(
    host: &mut HostClient<Link>,
    device: &mut LiveHost<Link>,
    app: &mut App<mirui::surface::framebuf::FramebufSurface<mirui::app::HeadlessFlush>>,
    token: &str,
    bytes: &[u8],
    dark: bool,
    preview_idx: u16,
) -> Result<(), String> {
    if host.device_info().is_none() {
        connect(host, device, app);
    }
    upload(host, token, bytes, dark, preview_idx, || {
        device.poll(app, 0)
    })
}

fn upload(
    host: &mut HostClient<Link>,
    token: &str,
    bytes: &[u8],
    dark: bool,
    preview_idx: u16,
    mut tick: impl FnMut() -> LivePollReport,
) -> Result<(), String> {
    use mirui_live::wire::{ModuleChunk, ModuleCommit, crc32};
    let transfer = host.next_transfer_id().unwrap();
    host.send(&ModuleBegin {
        transfer,
        total_len: bytes.len() as u32,
        crc32: crc32(bytes),
        token,
    })
    .unwrap();
    assert!(tick().transfer_active);
    for (i, data) in bytes.chunks(224).enumerate() {
        host.send(&ModuleChunk {
            transfer,
            offset: (i * 224) as u32,
            data,
        })
        .unwrap();
        tick();
    }
    host.send(&ModuleCommit {
        transfer,
        preview_idx,
        dark,
        theme: "",
    })
    .unwrap();
    let report = tick();
    assert!(!report.transfer_active);
    let mut events = Vec::new();
    host.drain_events(&mut events).unwrap();
    let outcome = events
        .into_iter()
        .find_map(|event| match event {
            HostEvent::ModuleStatus { ok, msg, .. } => Some(if ok { Ok(()) } else { Err(msg) }),
            _ => None,
        })
        .expect("module status");
    if outcome.is_ok() {
        assert!(report.force_full_render);
        assert_eq!(report.step, Some(Ok(mirui::app::StepOutcome::Presented)));
    }
    outcome
}

#[test]
fn warmed_model_polls_and_deltas_do_not_allocate_snapshots() {
    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut host = HostClient::new(Link::new(host_pipe));
    let limits = LiveLimits {
        model_sync: mirui_live::device::ModelSyncMode::Periodic(80),
        ..LiveLimits::default()
    };
    let mut device = LiveHost::new(Link::new(dev_pipe)).with_limits(limits);
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    device.attach(&mut app);
    app.spawn_root().id();
    transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        &compile_demo(SOURCE_V1),
        false,
    )
    .unwrap();
    let id = device.active_module_id().unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(id, "Counter")
        .unwrap();

    let mut events = Vec::new();
    device.poll(&mut app, 100);
    host.drain_events(&mut events).unwrap();
    for i in 1..=8 {
        VmRuntime::set_model_field(&mut app.world, slot, 0, Val::i32(i)).unwrap();
        // Only the first of two consecutive polls has a delta to transmit.
        let calls = tracking_allocator::tracked_allocations(|| {
            assert_eq!(device.poll(&mut app, 200 * i as u64).model_deltas_sent, 1);
            assert_eq!(
                device
                    .poll(&mut app, 200 * i as u64 + 100)
                    .model_deltas_sent,
                0
            );
        });
        assert_eq!(calls, 0);
        events.clear();
        host.drain_events(&mut events).unwrap();
        assert!(events.iter().any(|event| matches!(
            event,
            HostEvent::ModelDelta { slot: id, field_idx: 0, value: OwnedWireVal::I32(n) }
                if *id == slot.0 && *n == i
        )));
    }
    // An explicit read includes the current value even when the cache is fresh.
    events.clear();
    host.send(&mirui_live::wire::QueryModels).unwrap();
    device.poll(&mut app, 1800);
    host.drain_events(&mut events).unwrap();
    assert!(events.iter().any(|event| matches!(
        event,
        HostEvent::ModelDelta { slot: id, field_idx: 0, value: OwnedWireVal::I32(8) }
            if *id == slot.0
    )));
}

fn check_native_rejection(profile: mirvm::NativeProfile, partial: bool) {
    let plain = compile_demo(
        r#"
        use mirui::prelude::*;
        #[compose(export)]
        pub fn panel() -> Entity { ui! { Text(id: "out", "original") } }
    "#,
    );
    let needs_mirx = compile_demo(
        r#"
        use mirui::prelude::*;
        use mirui::render::texture::Region;
        #[compose(export)]
        pub fn panel() -> Entity {
            let r = Region::new(10, 20, 30, 40).unwrap();
            let total = r.x() as i32 + r.width() as i32;
            ui! { Text(id: "out", capacity: 32, "{}", total) }
        }
    "#,
    );

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut host = HostClient::new(Link::new(host_pipe));
    let limits = LiveLimits {
        model_sync: mirui_live::device::ModelSyncMode::Periodic(80),
        ..LiveLimits::default()
    };
    let mut device = LiveHost::new(Link::new(dev_pipe)).with_limits(limits);
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    let runtime = device.attach_with_profile(&mut app, profile);
    runtime.set_vm_limits(VmLimits::mcu_standard());
    assert!(runtime.registry.natives().dependency("mirui").is_none());
    runtime
        .registry
        .register_native::<mirui::api::Mirui>()
        .unwrap();
    let expected = if partial {
        let module = mirvm::Module::from_mirx(needs_mirx.clone()).unwrap();
        let view = module.view().unwrap();
        let id = (0..view.native_import_count())
            .find_map(|i| {
                let import = view.get_native_import(i)?;
                let dep = view.get_native_dep(import.dependency)?;
                (view.get_str(dep.namespace_str_idx)? == "mirx" && import.local_id != 0)
                    .then_some(import.local_id)
            })
            .expect("the rgb constructor is omitted from the device");
        format!("cannot link native call mirx#{id}")
    } else {
        "missing or incompatible native API mirx".to_string()
    };

    let splash = app.spawn_root().id();
    app.with_theme(mirui::ui::theme::Theme::light());
    let light = app.theme().resolve(ColorToken::Surface);
    let invalid = transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        b"bad data",
        true,
    )
    .unwrap_err();
    assert!(invalid.contains("invalid mirx"), "{invalid}");
    assert_eq!(app.root(), Some(splash));
    assert_eq!(app.theme().resolve(ColorToken::Surface), light);

    let err = transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        &needs_mirx,
        true,
    )
    .unwrap_err();
    assert_eq!(app.root(), Some(splash));
    assert_eq!(app.theme().resolve(ColorToken::Surface), light);
    assert_eq!(device.active_module_id(), None);
    assert_eq!(device.reloads(), 0);
    assert_eq!(err, expected);

    transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        &plain,
        false,
    )
    .unwrap();
    let active = device.active_module_id().unwrap();
    let root = app.root();
    let original = app.find_by_id("out").unwrap();
    for token in ["playground", "other"] {
        let err = transfer(&mut host, &mut device, &mut app, token, &needs_mirx, true).unwrap_err();
        assert_eq!(err, expected);
        assert_eq!(device.active_module_id(), Some(active));
        assert_eq!(device.reloads(), 1);
        assert_eq!(app.root(), root);
        assert_eq!(app.theme().resolve(ColorToken::Surface), light);
        assert_eq!(app.find_by_id("out"), Some(original));
        assert_eq!(app.text_of(original).as_deref(), Some("original"));
    }

    let retry = if partial {
        compile_demo(
            r#"
            use mirui::prelude::*;
            #[compose(export)]
            pub fn panel() -> Entity { ui! { Text(id: "out", "40") } }
        "#,
        )
    } else {
        app.world
            .resource_mut::<VmRuntime>()
            .unwrap()
            .registry
            .register_native::<mirui::api::Mirx>()
            .unwrap();
        needs_mirx
    };
    transfer(&mut host, &mut device, &mut app, "playground", &retry, true).unwrap();
    assert_eq!(device.reloads(), 2);
    assert_ne!(app.theme().resolve(ColorToken::Surface), light);
    assert_eq!(
        app.text_of(app.find_by_id("out").unwrap()).as_deref(),
        Some("40")
    );
}

#[test]
fn a_dedicated_preview_releases_project_caches_only_after_validation() {
    use std::cell::Cell;

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut device = LiveHost::new(Link::new(dev_pipe))
        .with_module_storage(mirui::core::storage::MemoryStorage::new(), 0);
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    device.attach(&mut app);
    app.spawn_root().id();
    let bytes = compile_demo(SOURCE_V1);
    transfer(&mut host, &mut device, &mut app, "playground", &bytes, true).unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(device.active_module_id().unwrap(), "Counter")
        .unwrap();
    VmRuntime::set_model_field(&mut app.world, slot, 0, Val::i32(73)).unwrap();

    let builds = Cell::new(0);
    let mut preview = LivePreview::new(app, |host: &mut LiveHost<Link>, backend| {
        builds.set(builds.get() + 1);
        let mut app = App::new(backend);
        app.add_resource(MonoClock::manual(0));
        host.attach(&mut app);
        app
    });
    let broken = compile_demo(&SOURCE_V1.replace(
        "ui! { counter_card(counter) }",
        r#"let n = counter.value(); let v = 4 / (n - n); ui! { Text("{}", v) }"#,
    ));
    let text_field = compile_demo(
        &SOURCE_V1
            .replace(
                "pub value: i32,",
                "pub value: i32, #[observe] pub note: String,",
            )
            .replace(
                "Self { value: 42 }",
                r#"Self { value: 42, note: "keep".to_string() }"#,
            ),
    );
    let another_model = compile_demo(&SOURCE_V1.replace("Counter", "Reading"));
    let stateless = compile_demo(
        r#"
        use mirui::prelude::*;

        #[preview(name = "Main", size = (128, 128))]
        pub fn preview_main() -> Entity {
            ui! { Text (id: "val", "idle") }
        }
        "#,
    );
    // Empty tokens resolve to the default project. Invalid candidates must
    // leave its World intact. A failed first frame restores its model.
    for (token, package, index, ok, expected_builds, value) in [
        ("", bytes.as_slice(), 0, true, 0, "73"),
        ("other", b"invalid", 0, false, 0, "73"),
        ("other", &bytes, 99, false, 0, "73"),
        // One fresh World for the candidate, another for rollback so
        // even a failed launch cannot strand its peak allocations.
        ("other", &broken, 0, false, 2, "73"),
        ("other", &bytes, 0, true, 3, "42"),
        ("other", &bytes, 0, true, 3, "42"),
        ("notes", &text_field, 0, true, 4, "42"),
        // The VM owns the string. Preserve the old module for rollback
        // in the same World until another project starts successfully.
        ("next", &broken, 0, false, 4, "42"),
        ("next", &bytes, 0, true, 4, "42"),
        // A user can replace all source while keeping the same project name.
        ("next", &another_model, 0, true, 5, "42"),
        ("next", &another_model, 0, true, 5, "42"),
        ("next", &stateless, 0, true, 6, "idle"),
        ("next", &stateless, 0, true, 6, "idle"),
        ("next", &bytes, 0, true, 7, "42"),
    ] {
        let result = upload(&mut host, token, package, true, index, || {
            preview.tick(&mut device, 20_000_000)
        });
        assert_eq!(result.is_ok(), ok, "{result:?}");
        if package == broken.as_slice() {
            assert!(result.as_ref().unwrap_err().contains("division"));
        }
        assert_eq!(builds.get(), expected_builds, "{token}: {result:?}");
        let app = preview.app_mut();
        let label = app.find_by_id("val").unwrap();
        assert_eq!(app.text_of(label).as_deref(), Some(value));
    }
    assert_eq!(device.reloads(), 11);
}

#[test]
fn a_dedicated_preview_can_reclaim_its_world_and_recover_an_interrupted_edit() {
    use mirui_live::wire::{
        Hello, ModuleAbort, ModuleChunk, ModuleCommit, PROTOCOL_VERSION, StatusCode, WireMessage,
        crc32,
    };
    use std::cell::Cell;
    use std::rc::Rc;

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let free = Rc::new(Cell::new(128 * 1024));
    struct PreviewHeap(Rc<Cell<usize>>);
    impl Drop for PreviewHeap {
        fn drop(&mut self) {
            self.0.set(128 * 1024);
        }
    }
    let probe = Rc::clone(&free);
    let mut device = LiveHost::new(Link::new(dev_pipe)).with_free_heap_fn(move || probe.get());
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    app.add_resource(PreviewHeap(free.clone()));
    device.attach(&mut app);
    app.spawn_root().id();
    transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        &compile_demo(SOURCE_V1),
        false,
    )
    .unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(device.active_module_id().unwrap(), "Counter")
        .unwrap();
    VmRuntime::set_model_field(&mut app.world, slot, 0, Val::i32(73)).unwrap();
    let edited = compile_demo(SOURCE_V2);
    let changed = compile_demo(
        &SOURCE_V2
            .replace(
                "pub value: i32,",
                "pub count: i32, #[observe] pub value: bool,",
            )
            .replace("value: 42", "count: 21, value: false")
            .replace(
                "self.value = self.value + 10",
                "self.count = self.count + 10",
            )
            .replace("counter.value()", "counter.count()"),
    );
    let mut now = 0;
    let mut rebuilds = 0;
    let mut preview = LivePreview::new(app, |host: &mut LiveHost<Link>, backend| {
        rebuilds += 1;
        let mut app = App::new(backend);
        app.add_resource(PreviewHeap(free.clone()));
        app.add_resource(MonoClock::manual(0));
        host.attach(&mut app);
        app
    });
    for scenario in [
        "abort",
        "timeout",
        "reconnect",
        "crc",
        "invalid",
        "edit",
        "schema",
    ] {
        let bytes = if scenario == "invalid" {
            &b"not a module"[..]
        } else if scenario == "schema" {
            &changed[..]
        } else {
            &edited[..]
        };
        free.set(LiveLimits::mcu_256k().min_free_heap_reserve);
        now += 20_000_000;
        host.poll().unwrap();
        let transfer = host.next_transfer_id().unwrap();
        let begin = ModuleBegin {
            transfer,
            total_len: bytes.len() as u32,
            crc32: crc32(bytes) ^ u32::from(scenario == "crc"),
            token: "playground",
        };
        let seq = host.send(&begin).unwrap();
        let report = preview.tick(&mut device, now);
        assert!(report.transfer_active, "{scenario}");
        assert_eq!(
            host.wait_ack(seq, ModuleBegin::ID, Duration::from_secs(1))
                .unwrap()
                .0,
            StatusCode::Ok
        );
        assert!(device.active_module_id().is_none());
        match scenario {
            "abort" => {
                host.send(&ModuleAbort { transfer }).unwrap();
            }
            "timeout" => {
                now += 3_000_000_000;
            }
            "reconnect" => {
                host.send(&Hello {
                    proto_version: PROTOCOL_VERSION,
                    max_frame: 300,
                    window_size: 4,
                })
                .unwrap();
            }
            _ => {
                for (i, data) in bytes.chunks(224).enumerate() {
                    host.send(&ModuleChunk {
                        transfer,
                        offset: (i * 224) as u32,
                        data,
                    })
                    .unwrap();
                    assert!(preview.tick(&mut device, now).transfer_active);
                }
                host.send(&ModuleCommit {
                    transfer,
                    preview_idx: 0,
                    dark: false,
                    theme: "",
                })
                .unwrap();
            }
        }
        let report = preview.tick(&mut device, now);
        assert!(
            !report.transfer_active && report.force_full_render,
            "{scenario}"
        );
        let reloads = match scenario {
            "edit" => 2,
            "schema" => 3,
            _ => 1,
        };
        assert_eq!(device.reloads(), reloads);
        let app = preview.app_mut();
        let title = app.find_by_id("title").unwrap();
        assert_eq!(
            app.text_of(title).unwrap(),
            if reloads > 1 { "RPM2" } else { "RPM" }
        );
        assert_eq!(
            app.text_of(app.find_by_id("val").unwrap()).unwrap(),
            if scenario == "schema" { "21" } else { "73" },
            "{scenario}"
        );
        host.drain_events(&mut Vec::new()).unwrap();
    }
    assert_eq!(
        VmRuntime::read_model_field_named(&preview.app_mut().world, slot, "value").unwrap(),
        Val::bool(false)
    );
    assert_eq!(rebuilds, 7);
}

#[test]
fn commit_and_selection_require_the_requested_preview_to_present() {
    use mirui_live::wire::{SelectPreview, StatusCode, WireMessage};
    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    let mut device = LiveHost::new(Link::new(dev_pipe))
        .with_module_storage(mirui::core::storage::MemoryStorage::new(), 0);
    device.attach(&mut app);
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let splash = app.spawn_root().id();
    app.with_theme(mirui::ui::theme::Theme::light());
    let light = app.theme().resolve(ColorToken::Surface);
    let broken = compile_demo(&SOURCE_V1.replace(
        "ui! { counter_card(counter) }",
        r#"let n = counter.value(); let v = 4 / (n - n); ui! { Text("{}", v) }"#,
    ));
    let err = transfer(&mut host, &mut device, &mut app, "run", &broken, true).unwrap_err();
    assert!(err.to_lowercase().contains("division"), "{err}");
    assert_eq!(app.root(), Some(splash));
    assert_eq!(app.theme().resolve(ColorToken::Surface), light);
    assert_eq!(device.active_module_id(), None);
    assert_eq!(device.reloads(), 0);
    let good = compile_demo(&format!(
        r#"{SOURCE_V1}
        #[preview(name = "Bug", size = (128, 128), theme = "light")]
        pub fn broken(counter: model!(Counter)) -> Entity {{
            let n = counter.value(); let v = 4 / (n - n); ui! {{ Text("{{}}", v) }}
        }}"#
    ));
    transfer(&mut host, &mut device, &mut app, "run", &good, true).unwrap();
    let active = device.active_module_id().unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(active, "Counter")
        .unwrap();
    VmRuntime::set_model_field(&mut app.world, slot, 0, Val::i32(86)).unwrap();
    let dark = app.theme().resolve(ColorToken::Surface);
    for (index, expected) in [(1, StatusCode::VmError), (65535, StatusCode::NotFound)] {
        let seq = host.select_preview(index).unwrap();
        device.poll(&mut app, 0);
        assert_eq!(
            host.wait_ack(seq, SelectPreview::ID, Duration::from_millis(10))
                .unwrap()
                .0,
            expected
        );
        assert_eq!(app.theme().resolve(ColorToken::Surface), dark);
        assert!(app.find_by_id("title").is_some());
    }
    for token in ["run", "different"] {
        transfer(&mut host, &mut device, &mut app, token, &broken, false).unwrap_err();
        assert_eq!(device.reloads(), 1);
        assert_eq!(app.theme().resolve(ColorToken::Surface), dark);
        assert_eq!(
            app.text_of(app.find_by_id("title").unwrap()).as_deref(),
            Some("RPM")
        );
        assert_eq!(
            VmRuntime::read_model_field_named(&app.world, slot, "value").unwrap(),
            Val::i32(86)
        );
    }
    transfer_at(&mut host, &mut device, &mut app, "run", &good, true, 2).unwrap_err();
    let failed_system = compile_demo(&format!(
        r#"{SOURCE_V2}
        #[system(order = Animation, export)]
        fn check(counter: model!(Counter)) {{
            let n=counter.value();
            assert!(n==0);
        }}"#
    ));
    let error = transfer(
        &mut host,
        &mut device,
        &mut app,
        "run",
        &failed_system,
        true,
    )
    .unwrap_err();
    assert!(
        error.contains("assert") || error.contains("trap"),
        "{error}"
    );
    assert_eq!(device.reloads(), 1);
    assert_eq!(
        app.text_of(app.find_by_id("title").unwrap()).as_deref(),
        Some("RPM")
    );
    // A module that verifies, links and mounts can still fail during drawing.
    let projected = compile_demo(&SOURCE_V2
        .replace("use mirui::info;", "use mirui::info; use mirui::types::Transform3D; use mirui::ui::widgets::WidgetTransform3D;")
        .replace("ui! { counter_card(counter) }",r#"ui! {
            Column (width: Dimension::FULL, height: Dimension::FULL)
                [WidgetTransform3D(Transform3D::rotate_y_perspective(12.into(), 160.into()))] {
                    counter_card(counter)
                }
        }"#));
    app.factory = mirui::app::SwRendererFactory::affine();
    for _ in 0..3 {
        let error =
            transfer(&mut host, &mut device, &mut app, "run", &projected, true).unwrap_err();
        assert!(error.contains("render:"), "{error}");
        assert_eq!(
            app.text_of(app.find_by_id("title").unwrap()).as_deref(),
            Some("RPM")
        );
        assert_eq!(device.reloads(), 1);
        assert_eq!(device.active_module_id(), Some(active));
        assert_eq!(
            app.world
                .resource::<VmRuntime>()
                .unwrap()
                .active_mount_count(),
            1
        );
    }
    app.suspend();
    transfer(
        &mut host,
        &mut device,
        &mut app,
        "run",
        &compile_demo(SOURCE_V2),
        true,
    )
    .unwrap_err();
    app.resume();
    assert_eq!(device.reloads(), 1);
    assert_eq!(
        app.text_of(app.find_by_id("title").unwrap()).as_deref(),
        Some("RPM")
    );
    transfer(
        &mut host,
        &mut device,
        &mut app,
        "run",
        &compile_demo(SOURCE_V2),
        true,
    )
    .unwrap();
    assert_eq!(device.reloads(), 2);
    assert_eq!(
        app.text_of(app.find_by_id("title").unwrap()).as_deref(),
        Some("RPM2")
    );
    assert_eq!(
        VmRuntime::read_model_field_named(&app.world, slot, "value").unwrap(),
        Val::i32(86)
    );
    transfer(&mut host, &mut device, &mut app, "other", &good, true).unwrap();
    let runtime = app.world.resource::<VmRuntime>().unwrap();
    let fresh = runtime
        .find_model_slot(device.active_module_id().unwrap(), "Counter")
        .unwrap();
    assert_eq!(runtime.active_mount_count(), 1);
    assert_eq!(
        VmRuntime::read_model_field_named(&app.world, fresh, "value").unwrap(),
        Val::i32(42)
    );
    // If even the original cannot be re-presented, keep its snapshot
    // accessible for a retry without claiming a working preview.
    app.factory = mirui::app::SwRendererFactory::projective();
    transfer(&mut host, &mut device, &mut app, "run", &projected, true).unwrap();
    let revision = device.reloads();
    let previous = device.active_module_id();
    app.factory = mirui::app::SwRendererFactory::affine();
    let error = transfer(&mut host, &mut device, &mut app, "run", &broken, true).unwrap_err();
    assert!(error.contains("recovery failed"), "{error}");
    assert!(device.active_module_id().is_none());
    assert!(device.poll(&mut app, 800).step.is_none());
    app.factory = mirui::app::SwRendererFactory::projective();
    let seq = host.select_preview(0).unwrap();
    let report = device.poll(&mut app, 850);
    assert_eq!(report.step, Some(Ok(mirui::app::StepOutcome::Presented)));
    assert_eq!(
        host.wait_ack(seq, SelectPreview::ID, Duration::from_millis(50))
            .unwrap()
            .0,
        StatusCode::Ok
    );
    assert_eq!(device.active_module_id(), previous);
    assert_eq!(device.reloads(), revision);
}

#[test]
fn repeated_edits_keep_only_one_mounted_entry_and_distinguish_same_function_previews() {
    use mirui_live::wire::{SelectPreview, StatusCode, WireMessage};
    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    let mut device = LiveHost::new(Link::new(dev_pipe))
        .with_module_storage(mirui::core::storage::MemoryStorage::new(), 0);
    device.attach(&mut app);
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let pair =
        [SOURCE_V1, SOURCE_V2].map(|source| {
            compile_demo(&source.replace("pub fn preview_main",
        "#[preview(name = \"Day\", size = (136, 136), theme = \"light\")]\npub fn preview_main"))
        });
    transfer(&mut host, &mut device, &mut app, "test", &pair[0], true).unwrap();
    let initial = app.theme().resolve(ColorToken::Surface);
    let id = device.active_module_id().unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(id, "Counter")
        .unwrap();
    VmRuntime::set_model_field(&mut app.world, slot, 0, Val::i32(97)).unwrap();
    for n in 1..=100 {
        let index = n % 2;
        let bytes = &pair[usize::from(index)];
        transfer_at(&mut host, &mut device, &mut app, "test", bytes, true, index).unwrap();
        assert_eq!(
            app.theme().resolve(ColorToken::Surface) == initial,
            index == 0
        );
        let seq = host.select_preview(1 - index).unwrap();
        let report = device.tick(&mut app, u64::from(n) * 20_000_000);
        assert_eq!(report.step, Some(Ok(mirui::app::StepOutcome::Presented)));
        assert_eq!(
            host.wait_ack(seq, SelectPreview::ID, Duration::from_millis(50))
                .unwrap()
                .0,
            StatusCode::Ok
        );
        assert_eq!(
            app.theme().resolve(ColorToken::Surface) == initial,
            index != 0
        );
        assert_eq!(device.active_module_id(), Some(id));
        assert_eq!(device.reloads(), n + 1);
        assert_eq!(
            VmRuntime::read_model_field_named(&app.world, slot, "value").unwrap(),
            Val::i32(97)
        );
        let vm = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(vm.active_mount_count(), 1);
        assert_eq!(vm.module_revision(id), Some(u64::from(n) + 1));
    }
}

#[test]
fn string_color_and_enum_model_fields_mirror_bidirectionally_without_poll_allocations() {
    use mirui_live::wire::{SetModelField, StatusCode, WireMessage};
    use mirvm::inspect::{ModelEditOp, ModelEditTarget};

    const RICH_SOURCE: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::Text;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Gear {
    Park,
    Drive,
    Sport,
}

#[model(export)]
pub struct RichState {
    #[observe]
    pub pilot: String,
    #[observe]
    pub tint: Color,
    #[observe]
    pub gear: Gear,
}

#[model]
impl RichState {
    pub fn new() -> Self {
        Self {
            pilot: String::from("Ada"),
            tint: Color::rgba(0x10, 0x20, 0x30, 0xff),
            gear: Gear::Park,
        }
    }
}

#[preview(name = "Main", size = (128, 128), theme = "dark")]
pub fn preview_main(state: model!(RichState)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL) {
            Text (id: "pilot", "{}", ${ state.pilot().clone() })
        }
    }
}
"#;

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let limits = LiveLimits {
        model_sync: mirui_live::device::ModelSyncMode::Periodic(80),
        ..LiveLimits::default()
    };
    let mut device = LiveHost::new(Link::new(dev_pipe)).with_limits(limits);
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    device.attach(&mut app);
    app.spawn_root().id();
    transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        &compile_demo(RICH_SOURCE),
        true,
    )
    .unwrap();

    let mid = device.active_module_id().unwrap();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .find_model_slot(mid, "RichState")
        .unwrap();

    // Warm up cache
    let mut events = Vec::new();
    device.poll(&mut app, 100);
    host.drain_events(&mut events).unwrap();

    // Host -> Device edits for String, Color (#rrggbbaa LE RGBA), and Enum (#disc)
    for (field_idx, wire_val) in [
        (0u16, WireVal::Str("Grace Hopper")),
        (1u16, WireVal::Str("#ff4080cc")),
        (2u16, WireVal::Str("#2")),
    ] {
        let seq = host
            .send(&SetModelField {
                slot: slot.0,
                field_idx,
                value: wire_val,
            })
            .unwrap();
        let report = device.poll(&mut app, 150 + u64::from(field_idx) * 10);
        if report.force_full_render {
            let _ = app.render();
        }
        assert_eq!(
            host.wait_ack(seq, SetModelField::ID, Duration::from_millis(50))
                .unwrap()
                .0,
            StatusCode::Ok
        );
    }

    let pilot_entity = app.find_by_id("pilot").unwrap();
    assert_eq!(app.text_of(pilot_entity).as_deref(), Some("Grace Hopper"));
    assert_eq!(
        VmRuntime::read_model_field_named(&app.world, slot, "tint").unwrap(),
        Val::color(Color::rgba(0xff, 0x40, 0x80, 0xcc))
    );

    // Echo suppression on host-originated edits
    events.clear();
    device.poll(&mut app, 400);
    host.drain_events(&mut events).unwrap();
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, HostEvent::ModelDelta { .. }))
    );

    // In-place String mutation on Device -> must emit ModelDelta with ZERO poll heap allocations!
    VmRuntime::edit_model(
        &mut app.world,
        mid,
        &ModelEditTarget::field(slot, None, 0),
        ModelEditOp::SetString(String::from("Margaret")),
    )
    .unwrap();
    let allocs = tracking_allocator::tracked_allocations(|| {
        assert_eq!(device.poll(&mut app, 600).model_deltas_sent, 1);
    });
    assert_eq!(allocs, 0);

    events.clear();
    host.drain_events(&mut events).unwrap();
    assert!(events.iter().any(|e| matches!(
        e,
        HostEvent::ModelDelta {
            slot: s,
            field_idx: 0,
            value: OwnedWireVal::Str(text),
        } if *s == slot.0 && text == "Margaret"
    )));
}

#[test]
fn loopback_differential_upload_full_base_chunk_base_fallback_and_mapped_storage() {
    use mirui_live::host::UploadKind;
    use mirui_live::wire::{StatusCode, WireMessage, crc32c};

    let bg_rgba: Vec<u8> = (0usize..64 * 64 * 4)
        .map(|i| ((i.wrapping_mul(37) ^ (i >> 2)) & 0xFF) as u8)
        .collect();
    let build_bundle = |source: &str| {
        let compiled = Compiler::new()
            .with_module_name("playground")
            .compile_str(source)
            .expect("compile bundle");
        ModulePackage::new(compiled.mrvm_bytes)
            .with_image_rgba("bg", 64, 64, &bg_rgba)
            .encode_mirx()
            .expect("encode bundle")
    };
    let mirx_v1 = build_bundle(SOURCE_V1);
    let mirx_v2 = build_bundle(SOURCE_V2);
    let mirx_v3 = build_bundle(&SOURCE_V2.replace("RPM2", "RPM3"));
    assert!(mirx_v1.len() > 16_000);
    assert_eq!(mirx_v2.len(), mirx_v3.len());
    assert_ne!(
        crc32c(&mirx_v2),
        crc32c(&mirx_v3),
        "equal-length MIRX bundles with different bytecode must produce distinct CRC-32C digests"
    );

    for use_mapped in [false, true] {
        let (host_pipe, dev_pipe) = memory_pipe_pair();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_dev = stop.clone();
        let dev_thread = thread::spawn(move || {
            let mut app = App::headless(128, 128);
            app.add_resource(MonoClock::manual(0));
            let mut device = LiveHost::new(Link::new(dev_pipe)).with_limits(LiveLimits::desktop());
            if use_mapped {
                device = device.with_module_storage(mirui::core::storage::MemoryStorage::new(), 16);
            }
            device.attach(&mut app);
            app.spawn_root().id();
            let mut now_ns = 0u64;
            while !stop_dev.load(Ordering::Relaxed) {
                let report = device.tick(&mut app, now_ns);
                if report.frames_handled == 0 {
                    thread::sleep(Duration::from_millis(1));
                    now_ns += 1_000_000;
                }
            }
            let title = app
                .find_by_id("title")
                .and_then(|id| app.text_of(id).map(|s| s.into_owned()))
                .unwrap_or_default();
            (device.reloads(), title)
        });

        // 1. Initial upload must be Full and populate Welcome active digest on reconnect.
        let mut host =
            HostClient::new(Link::new(host_pipe.clone())).with_poll_sleep(Duration::ZERO);
        let info1 = host.hello(Duration::from_secs(2)).unwrap();
        assert!(info1.caps.contains(Caps::DELTA_TRANSFER));
        assert_eq!(info1.active_mirx_len, 0);
        assert_eq!(info1.active_mirx_crc32, 0);

        let st1 = host
            .upload_module("playground", &mirx_v1, 0, true, "")
            .unwrap();
        assert!(matches!(st1, HostEvent::ModuleStatus { ok: true, .. }));
        let stats1 = host.last_upload_stats().unwrap();
        assert_eq!(stats1.kind, UploadKind::Full);
        assert_eq!(stats1.wire_bytes, mirx_v1.len());

        // 2. Second upload (1-line edit) uses Stage A+B DeltaFullBase with massive reduction.
        let st2 = host
            .upload_module("playground", &mirx_v2, 0, true, "")
            .unwrap();
        assert!(matches!(st2, HostEvent::ModuleStatus { ok: true, .. }));
        let stats2 = host.last_upload_stats().unwrap();
        assert_eq!(stats2.kind, UploadKind::DeltaFullBase);
        assert!(
            stats2.wire_bytes < mirx_v2.len() / 10,
            "expected >10x reduction, got {} / {} B (mapped={use_mapped})",
            stats2.wire_bytes,
            mirx_v2.len()
        );

        // 3. Fresh client (simulating new browser tab / CLI process without local base bytes)
        //    discovers active digest from Welcome, queries active chunks, and uses DeltaChunkBase.
        let mut fresh_host =
            HostClient::new(Link::new(host_pipe.clone())).with_poll_sleep(Duration::ZERO);
        let info2 = fresh_host.hello(Duration::from_secs(2)).unwrap();
        assert_eq!(info2.active_mirx_len, mirx_v2.len() as u32);
        assert_eq!(info2.active_mirx_crc32, crc32c(&mirx_v2));

        let chunks = fresh_host
            .query_active_chunks(Duration::from_secs(2))
            .unwrap();
        assert!(chunks.len() >= 2, "expected MODULE + IMAGE chunks");

        let st3 = fresh_host
            .upload_module("playground", &mirx_v3, 0, true, "")
            .unwrap();
        assert!(matches!(st3, HostEvent::ModuleStatus { ok: true, .. }));
        let stats3 = fresh_host.last_upload_stats().unwrap();
        assert_eq!(stats3.kind, UploadKind::DeltaChunkBase);
        assert!(
            stats3.wire_bytes < mirx_v3.len() / 4,
            "expected Stage A chunk reuse to skip 16 KiB image, got {} / {} B",
            stats3.wire_bytes,
            mirx_v3.len()
        );

        // 4. Verify rejected ModuleDeltaBegin leaves QueryActiveChunks usable (not Busy)
        //    and out-of-range start_index returns OutOfOrder, then exercise full + delta again.
        let mut stale_host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
        let info3 = stale_host.hello(Duration::from_secs(2)).unwrap();
        assert_eq!(info3.active_mirx_len, mirx_v3.len() as u32);
        let bad_tx = stale_host.next_transfer_id().unwrap();
        let bad_seq = stale_host
            .send(&mirui_live::wire::ModuleDeltaBegin {
                transfer: bad_tx,
                base_len: info3.active_mirx_len,
                base_crc32: info3.active_mirx_crc32 ^ 1,
                target_len: mirx_v2.len() as u32,
                target_crc32: crc32c(&mirx_v2),
                patch_len: 16,
                patch_crc32: 0,
                token: "playground",
            })
            .unwrap();
        let (rej_status, _) = stale_host
            .wait_ack(
                bad_seq,
                mirui_live::wire::ModuleDeltaBegin::ID,
                Duration::from_secs(2),
            )
            .unwrap();
        assert_eq!(rej_status, StatusCode::BaseMismatch);
        let oob_seq = stale_host
            .send(&mirui_live::wire::QueryActiveChunks { start_index: 99 })
            .unwrap();
        let (oob_status, _) = stale_host
            .wait_ack(
                oob_seq,
                mirui_live::wire::QueryActiveChunks::ID,
                Duration::from_secs(2),
            )
            .unwrap();
        assert_eq!(oob_status, StatusCode::OutOfOrder);

        // Explicit full upload followed by delta upload on the same HostClient.
        let st4 = stale_host
            .upload_module_full("playground", &mirx_v2, 0, true, "")
            .unwrap();
        assert!(matches!(st4, HostEvent::ModuleStatus { ok: true, .. }));
        assert_eq!(
            stale_host.last_upload_stats().unwrap().kind,
            UploadKind::Full
        );
        let st5 = stale_host
            .upload_module("playground", &mirx_v3, 0, true, "")
            .unwrap();
        assert!(matches!(st5, HostEvent::ModuleStatus { ok: true, .. }));
        assert_eq!(
            stale_host.last_upload_stats().unwrap().kind,
            UploadKind::DeltaFullBase
        );

        stop.store(true, Ordering::Relaxed);
        let (reloads, title) = dev_thread.join().unwrap();
        assert_eq!(reloads, 5);
        assert_eq!(title, "RPM3");
    }
}

#[test]
fn rejected_delta_begin_preserves_in_progress_upload_and_commit_receipt() {
    use mirui_live::wire::{
        Ack, LiveLink, ModuleAbort, ModuleChunk, ModuleCommit, ModuleDeltaBegin, QueryActiveChunks,
        StatusCode, TransferId, WireMessage, crc32, crc32c, decode_message,
    };

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut app = App::headless(128, 128);
    app.add_resource(MonoClock::manual(0));
    let mut device = LiveHost::new(Link::new(dev_pipe)).with_limits(LiveLimits::desktop());
    device.attach(&mut app);
    app.spawn_root().id();

    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let mirx_v1 = compile_demo(SOURCE_V1);
    transfer(
        &mut host,
        &mut device,
        &mut app,
        "playground",
        &mirx_v1,
        true,
    )
    .unwrap();
    let committed_transfer = TransferId {
        session: host.device_info().unwrap().session,
        number: 1,
    };

    // 1. Rejected ModuleDeltaBegin (BaseMismatch) must NOT clear transfer #1's commit receipt
    //    or advance TransferService::id.
    let bad_id = host.next_transfer_id().unwrap();
    let seq = host
        .send(&ModuleDeltaBegin {
            transfer: bad_id,
            base_len: mirx_v1.len() as u32,
            base_crc32: crc32c(&mirx_v1) ^ 0xFF,
            target_len: mirx_v1.len() as u32,
            target_crc32: crc32c(&mirx_v1),
            patch_len: 16,
            patch_crc32: 0,
            token: "playground",
        })
        .unwrap();
    device.poll(&mut app, 10);
    assert_eq!(
        host.wait_ack(seq, ModuleDeltaBegin::ID, Duration::from_millis(50))
            .unwrap()
            .0,
        StatusCode::BaseMismatch
    );
    assert_eq!(device.reloads(), 1);

    // Replaying commit for transfer #1 still returns the cached receipt without reloading!
    host.send(&ModuleCommit {
        transfer: committed_transfer,
        preview_idx: 0,
        dark: true,
        theme: "",
    })
    .unwrap();
    device.poll(&mut app, 20);
    let mut events = Vec::new();
    host.drain_events(&mut events).unwrap();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, HostEvent::ModuleStatus { ok: true, .. }))
    );
    assert_eq!(
        device.reloads(),
        1,
        "replayed receipt must not reload twice"
    );

    // 2. While a full upload (transfer #2) is active, a rejected ModuleDeltaBegin (#3)
    //    must NOT hijack self.id or break the active full upload!
    let active_tx = TransferId {
        session: committed_transfer.session,
        number: 2,
    };
    let begin_seq = host
        .send(&ModuleBegin {
            transfer: active_tx,
            total_len: mirx_v1.len() as u32,
            crc32: crc32(&mirx_v1),
            token: "playground",
        })
        .unwrap();
    device.poll(&mut app, 30);
    assert_eq!(
        host.wait_ack(begin_seq, ModuleBegin::ID, Duration::from_millis(50))
            .unwrap()
            .0,
        StatusCode::Ok
    );
    let bogus_tx = TransferId {
        session: committed_transfer.session,
        number: 3,
    };
    let bad2_seq = host
        .send(&ModuleDeltaBegin {
            transfer: bogus_tx,
            base_len: mirx_v1.len() as u32,
            base_crc32: crc32c(&mirx_v1) ^ 0x55,
            target_len: mirx_v1.len() as u32,
            target_crc32: crc32c(&mirx_v1),
            patch_len: 16,
            patch_crc32: 0,
            token: "playground",
        })
        .unwrap();
    device.poll(&mut app, 40);
    assert_eq!(
        host.wait_ack(bad2_seq, ModuleDeltaBegin::ID, Duration::from_millis(50))
            .unwrap()
            .0,
        StatusCode::BaseMismatch
    );
    // Streaming a chunk for the ORIGINAL active_tx (#2) still succeeds (proving self.id == #2),
    // and aborting #2 cleanly leaves QueryActiveChunks non-busy.
    let mut raw_buf = [0u8; 300];
    let chunk_seq = host
        .send(&ModuleChunk {
            transfer: active_tx,
            offset: 0,
            data: &mirx_v1[..32],
        })
        .unwrap();
    device.poll(&mut app, 50);
    let frame = host
        .link_mut()
        .poll_frame(&mut raw_buf)
        .unwrap()
        .expect("chunk ack");
    let (_, chunk_ack) = decode_message::<Ack>(frame).unwrap();
    assert_eq!(chunk_ack.req_seq, chunk_seq);
    assert_eq!(chunk_ack.transfer, active_tx);
    assert_eq!(chunk_ack.status, StatusCode::Ok);
    assert_eq!(chunk_ack.arg, 32);

    host.send(&ModuleAbort {
        transfer: active_tx,
    })
    .unwrap();
    device.poll(&mut app, 60);
    let _ = host.link_mut().poll_frame(&mut raw_buf).unwrap();

    // Non-zero start_index on empty/OOB range returns OutOfOrder cleanly (not Busy).
    let oob_seq = host.send(&QueryActiveChunks { start_index: 50 }).unwrap();
    device.poll(&mut app, 70);
    assert_eq!(
        host.wait_ack(oob_seq, QueryActiveChunks::ID, Duration::from_millis(50))
            .unwrap()
            .0,
        StatusCode::OutOfOrder
    );
}

#[test]
fn hello_v4_rejects_short_v3_welcome_immediately_with_version_mismatch() {
    use mirui_live::host::HostError;
    use mirui_live::wire::{LiveLink, PROTOCOL_VERSION, StatusCode, Welcome, WireMessage};

    let (host_pipe, dev_pipe) = memory_pipe_pair();
    let mut host = HostClient::new(Link::new(host_pipe)).with_poll_sleep(Duration::ZERO);
    let mut dev_link = Link::new(dev_pipe);

    // Pre-enqueue a legacy wire-v3 Welcome (shorter body lacking v4 runtime_mode/fw fields)
    // replying to seq=1 (the seq allocated by HostClient::hello).
    let mut frame = [0u8; 64];
    frame[0] = Welcome::ID;
    frame[1..3].copy_from_slice(&1u16.to_le_bytes());
    frame[3..7].copy_from_slice(&0u32.to_le_bytes()); // session = 0
    frame[7] = PROTOCOL_VERSION - 1; // legacy proto_version = 3
    // Truncated legacy body (16 bytes total) — fails full v4 decode_body.
    dev_link.send_frame(&frame[..16]).unwrap();

    let err = host
        .hello(Duration::from_secs(2))
        .expect_err("v3 Welcome must fail fast instead of hanging for timeout");
    match err {
        HostError::Rejected { status, msg } => {
            assert_eq!(status, StatusCode::Unsupported);
            assert!(
                msg.contains("device speaks v3")
                    && msg.contains(&format!("host expects v{PROTOCOL_VERSION}")),
                "unexpected mismatch message: {msg}"
            );
        }
        other => panic!("expected fast Rejected version mismatch, got {other:?}"),
    }
}
