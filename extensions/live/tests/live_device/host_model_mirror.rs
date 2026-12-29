use std::collections::VecDeque;

use mirui::api::NativeApi;
use mirui::app::App;
use mirui::prelude::*;
use mirui_live::device::{LiveHost, LiveLimits, ModelSyncMode};
use mirui_live::wire::{
    Ack, Hello, LinkError, LiveLink, ModelDelta, ModuleBegin, ModuleChunk, ModuleCommit,
    PROTOCOL_VERSION, QueryModels, SetModelField, StatusCode, TransferId, WireMessage, WireVal,
    crc32, decode_message, encode_message,
};
use mirvm::inspect::host_model_slot_id;
use mirvm::{MirvmAppExt, VmRuntime};

#[mirui::native(namespace = "bench_ext")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum BenchMode {
    #[default]
    Idle = 0,
    Active = 1,
    Boost = 2,
}

#[model(export, namespace = "bench_ext")]
pub struct BenchDisplay {
    #[observe]
    pub brightness: u8,
    #[observe]
    pub awake: bool,
    #[observe]
    pub mode: BenchMode,
    #[observe]
    pub label: String,
}

#[model]
impl BenchDisplay {
    pub fn set_brightness(&mut self, value: u8) {
        self.brightness = value.max(12);
    }

    pub fn toggle_awake(&mut self) {
        self.awake = !self.awake;
    }

    pub fn set_mode(&mut self, mode: BenchMode) {
        self.mode = mode;
    }
}

#[model(export, singleton, namespace = "bench_ext")]
pub struct BenchDevice {
    pub display: model!(owned BenchDisplay),
}

#[model]
impl BenchDevice {}

mod bench_ext_api {
    mirui::native_manifest! {
        pub BenchExtApi;
        namespace = "bench_ext";
        version = 1;
        types: [
            crate::host_model_mirror::BenchMode,
        ];
        models: [
            crate::host_model_mirror::BenchDisplay,
            crate::host_model_mirror::BenchDevice,
        ];
    }
}

use bench_ext_api::BenchExtApi;

struct MemoryLink {
    rx: VecDeque<Vec<u8>>,
    tx: VecDeque<Vec<u8>>,
}

impl MemoryLink {
    fn new() -> Self {
        Self {
            rx: VecDeque::new(),
            tx: VecDeque::new(),
        }
    }

    fn send_msg<'a>(&mut self, seq: u16, msg: &impl WireMessage<'a>) {
        let mut buf = [0u8; 300];
        let n = encode_message(seq, msg, &mut buf).unwrap();
        self.rx.push_back(buf[..n].to_vec());
    }
}

impl LiveLink for MemoryLink {
    type Error = ();

    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        let Some(frame) = self.rx.pop_front() else {
            return Ok(None);
        };
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
        self.tx.push_back(frame.to_vec());
        Ok(())
    }

    fn max_frame_bytes(&self) -> usize {
        300
    }
}

fn compile_mirx(src: &str, with_ext: bool) -> Vec<u8> {
    let mut compiler = mircc::Compiler::new().with_module_name("playground");
    if with_ext {
        compiler = compiler.with_api(BenchExtApi::BINDING.description);
    }
    let compiled = compiler.compile_str(src).expect("compile test module");
    mirvm::ModulePackage::new(compiled.mrvm_bytes)
        .encode_mirx()
        .expect("encode mirx")
}

fn upload_module(
    live: &mut LiveHost<MemoryLink>,
    app: &mut crate::support::TestApp,
    mirx_bytes: &[u8],
    transfer_num: u32,
) {
    let transfer = TransferId {
        session: 1,
        number: transfer_num,
    };
    live.link_mut().send_msg(
        10,
        &ModuleBegin {
            transfer,
            total_len: mirx_bytes.len() as u32,
            crc32: crc32(mirx_bytes),
            token: "test",
        },
    );
    let mut seq = 11u16;
    for (idx, chunk) in mirx_bytes.chunks(200).enumerate() {
        live.link_mut().send_msg(
            seq,
            &ModuleChunk {
                transfer,
                offset: (idx * 200) as u32,
                data: chunk,
            },
        );
        seq += 1;
    }
    live.link_mut().send_msg(
        seq,
        &ModuleCommit {
            transfer,
            preview_idx: 0,
            dark: false,
            theme: "studio",
        },
    );
    for t in 0..32u64 {
        live.poll(app, 10 + t);
    }
    let mut saw_status = false;
    while let Some(raw) = live.link_mut().tx.pop_front() {
        if let Some((_, ack)) = decode_message::<Ack>(&raw) {
            assert_eq!(
                ack.status,
                StatusCode::Ok,
                "upload message {} failed: {:?}",
                ack.req_type,
                ack.status
            );
        } else if let Some((_, st)) = decode_message::<mirui_live::wire::ModuleStatus>(&raw) {
            saw_status = true;
            assert!(st.ok, "ModuleCommit failed: {}", st.msg);
        }
    }
    assert!(saw_status, "upload_module did not receive ModuleStatus");
}

fn collect_deltas(frames: &mut VecDeque<Vec<u8>>) -> Vec<(u32, u16, String)> {
    let mut out = Vec::new();
    while let Some(raw) = frames.pop_front() {
        if let Some((_, delta)) = decode_message::<ModelDelta>(&raw) {
            let repr = match delta.value {
                WireVal::Bool(b) => format!("bool:{b}"),
                WireVal::I32(n) => format!("i32:{n}"),
                WireVal::FixedBits(b) => format!("fx:{b}"),
                WireVal::Str(s) => format!("str:{s}"),
            };
            out.push((delta.slot, delta.field_idx, repr));
        }
    }
    out
}

#[test]
fn host_singleton_models_mirror_bidirectionally_and_respect_opt_in() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::headless(128, 128);
    let dev_handle = app
        .add_model(BenchDevice {
            display: BenchDisplay {
                brightness: 200,
                awake: true,
                mode: BenchMode::Active,
                label: String::from("rev-b"),
            }
            .into(),
        })
        .finish();
    app.add_resource(
        VmRuntime::new()
            .with_native_api::<BenchExtApi>()
            .expect("register BenchExtApi"),
    );

    let mut limits = LiveLimits::desktop();
    limits.telemetry_interval_ms = 0;
    limits.model_sync = ModelSyncMode::Periodic(50);

    let mut link = MemoryLink::new();
    link.send_msg(
        1,
        &Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame: 300,
            window_size: 4,
        },
    );
    let mut live = LiveHost::new(link)
        .with_limits(limits)
        .export_api::<BenchExtApi>();
    live.attach(&mut app);
    live.poll(&mut app, 0);
    live.link_mut().tx.clear();

    // Canonical slot IDs match `mircc::stub::StubModelStore` without slot_base coordination.
    let display_slot = host_model_slot_id("bench_ext", 1).0;
    let stub = mircc::stub::stub_extension_from_description(BenchExtApi::BINDING.description);
    let stub_roots = mirvm::inspect::HostModelReflector::snapshot_host_models(
        stub.store.as_ref(),
        &app.world,
        &mirvm::inspect::ActiveNativeImports::empty(),
    );
    assert!(stub_roots.is_empty(), "empty imports must omit host models");

    // 1. Strict opt-in: module not importing BenchDevice emits zero host deltas and rejects edits.
    let plain_mirx = compile_mirx(
        r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::Text;

        #[preview(name = "Plain", size = (128, 128))]
        pub fn main() -> Entity {
            ui! { Text("plain") }
        }
        "#,
        false,
    );
    upload_module(&mut live, &mut app, &plain_mirx, 1);
    live.link_mut().send_msg(20, &QueryModels);
    live.poll(&mut app, 60);
    let deltas = collect_deltas(&mut live.link_mut().tx);
    assert!(deltas.is_empty(), "unreferenced host model must not sync");

    live.link_mut().send_msg(
        21,
        &SetModelField {
            slot: display_slot,
            field_idx: 0,
            value: WireVal::I32(100),
        },
    );
    live.poll(&mut app, 70);
    let ack_frame = live.link_mut().tx.pop_front().expect("Ack");
    let (_, ack) = decode_message::<Ack>(&ack_frame).expect("decode Ack");
    assert_eq!(ack.status, StatusCode::NotFound);
    assert_eq!(dev_handle.display().brightness(), 200);

    // 2. Module importing BenchDevice mirrors real live state on QueryModels.
    let bound_mirx = compile_mirx(
        r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::Text;
        use bench_ext::BenchDevice;

        #[preview(name = "Bound", size = (128, 128))]
        pub fn main(dev: model!(BenchDevice)) -> Entity {
            ui! { Text("{}", ${ dev.display().brightness() }) }
        }
        "#,
        true,
    );
    upload_module(&mut live, &mut app, &bound_mirx, 2);

    live.link_mut().send_msg(30, &QueryModels);
    live.poll(&mut app, 100);
    let deltas = collect_deltas(&mut live.link_mut().tx);
    assert!(
        deltas.contains(&(display_slot, 0, String::from("i32:200"))),
        "missing brightness delta: {deltas:?}"
    );
    assert!(
        deltas.contains(&(display_slot, 1, String::from("bool:true"))),
        "missing awake delta: {deltas:?}"
    );
    assert!(
        deltas.contains(&(display_slot, 2, String::from("str:#1"))),
        "missing enum mode delta: {deltas:?}"
    );
    assert!(
        deltas.contains(&(display_slot, 3, String::from("str:rev-b"))),
        "missing label delta: {deltas:?}"
    );

    // 2b. Verify the exact same built-in mirvm NativeHostApi powers `App::inspect_models`
    // and `VmRuntime::edit_model` directly (zero duplicate reflection layer in mirui-live).
    let active_id = live.active_module_id().expect("active bound module");
    let inspected_roots = app.inspect_models(active_id);
    assert_eq!(inspected_roots.len(), 1);
    assert_eq!(inspected_roots[0].name, "BenchDevice");
    let inspected_display = match &inspected_roots[0].children[0] {
        mirvm::inspect::InspectedChild::Model { node, .. } => node,
        other => panic!("expected owned child model, got {other:?}"),
    };
    assert_eq!(inspected_display.slot.0, display_slot);
    assert!(
        inspected_display.fields[0].editable,
        "brightness has setter"
    );
    assert!(
        inspected_display.fields[1].editable,
        "awake has toggle fallback"
    );
    assert!(!inspected_display.fields[3].editable, "label is read-only");
    assert!(
        VmRuntime::edit_model(
            &mut app.world,
            active_id,
            &mirvm::inspect::ModelEditTarget::field(mirvm::ModelSlotId(display_slot), Some(1), 0),
            mirvm::inspect::ModelEditOp::SetScalar(mirvm::inspect::ScalarInput::Unsigned(188)),
        )
        .expect("native edit_model"),
    );
    assert_eq!(dev_handle.display().brightness(), 188);
    dev_handle.display().set_brightness(200);

    // 3. Remote SetModelField calls set_brightness(140) without redundant echo.
    live.link_mut().send_msg(
        31,
        &SetModelField {
            slot: display_slot,
            field_idx: 0,
            value: WireVal::I32(140),
        },
    );
    live.poll(&mut app, 110);
    assert_eq!(dev_handle.display().brightness(), 140);
    let ack_frame = live.link_mut().tx.pop_front().expect("Ack");
    assert_eq!(
        decode_message::<Ack>(&ack_frame).unwrap().1.status,
        StatusCode::Ok
    );
    assert!(collect_deltas(&mut live.link_mut().tx).is_empty());

    // 4. Clamping setter (2 -> 12) returns Ok and emits corrective ModelDelta(12).
    live.link_mut().send_msg(
        32,
        &SetModelField {
            slot: display_slot,
            field_idx: 0,
            value: WireVal::I32(2),
        },
    );
    live.poll(&mut app, 120);
    assert_eq!(dev_handle.display().brightness(), 12);
    let ack_frame = live.link_mut().tx.pop_front().expect("Ack");
    assert_eq!(
        decode_message::<Ack>(&ack_frame).unwrap().1.status,
        StatusCode::Ok
    );
    let deltas = collect_deltas(&mut live.link_mut().tx);
    assert_eq!(deltas, vec![(display_slot, 0, String::from("i32:12"))]);

    // 5. Boolean toggle_<field> fallback toggles awake from true -> false.
    live.link_mut().send_msg(
        33,
        &SetModelField {
            slot: display_slot,
            field_idx: 1,
            value: WireVal::Bool(false),
        },
    );
    live.poll(&mut app, 130);
    assert!(!dev_handle.display().awake());
    let ack_frame = live.link_mut().tx.pop_front().expect("Ack");
    assert_eq!(
        decode_message::<Ack>(&ack_frame).unwrap().1.status,
        StatusCode::Ok
    );
    live.link_mut().tx.clear();

    // 6. Unit enum setter updates mode via "#2" wire tag.
    live.link_mut().send_msg(
        34,
        &SetModelField {
            slot: display_slot,
            field_idx: 2,
            value: WireVal::Str("#2"),
        },
    );
    live.poll(&mut app, 140);
    assert_eq!(dev_handle.display().mode(), BenchMode::Boost);
    let ack_frame = live.link_mut().tx.pop_front().expect("Ack");
    assert_eq!(
        decode_message::<Ack>(&ack_frame).unwrap().1.status,
        StatusCode::Ok
    );
    live.link_mut().tx.clear();

    // 7. Read-only field (no setter) returns Unsupported, preserves value,
    //    and emits a corrective ModelDelta so Studio snaps back to the live value.
    live.link_mut().send_msg(
        35,
        &SetModelField {
            slot: display_slot,
            field_idx: 3,
            value: WireVal::Str("tamper"),
        },
    );
    live.poll(&mut app, 145);
    let ack_frame = live.link_mut().tx.pop_front().expect("Ack");
    assert_eq!(
        decode_message::<Ack>(&ack_frame).unwrap().1.status,
        StatusCode::Unsupported
    );
    assert_eq!(dev_handle.display().label(), "rev-b");
    let rollback = collect_deltas(&mut live.link_mut().tx);
    assert_eq!(rollback, vec![(display_slot, 3, String::from("str:rev-b"))]);

    // 8. Local device mutation emits exactly one periodic ModelDelta, then stays silent.
    dev_handle.display().set_brightness(90);
    let report = live.poll(&mut app, 250);
    assert_eq!(report.model_deltas_sent, 1);
    assert_eq!(
        collect_deltas(&mut live.link_mut().tx),
        vec![(display_slot, 0, String::from("i32:90"))]
    );
    let idle = live.poll(&mut app, 350);
    assert_eq!(idle.model_deltas_sent, 0);
}

#[test]
fn host_singleton_handle_lifecycle_does_not_leak_handles() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::headless(128, 128);
    let dev_handle = app
        .add_model(BenchDevice {
            display: BenchDisplay {
                brightness: 200,
                awake: true,
                mode: BenchMode::Active,
                label: String::from("rev-b"),
            }
            .into(),
        })
        .finish();
    app.add_resource(
        VmRuntime::new()
            .with_native_api::<BenchExtApi>()
            .expect("register BenchExtApi"),
    );

    let script = compile_mirx(
        r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::{Button, Column, Text};
        use bench_ext::{BenchDevice, BenchMode};

        #[model(export)]
        pub struct UiState {
            #[observe]
            pub page: i32,
            #[observe]
            pub opt_page: Option<i32>,
            #[observe]
            pub ticks: i32,
        }

        #[model]
        impl UiState {
            pub fn new() -> Self { Self { page: 0, opt_page: None, ticks: 0 } }
            pub fn set_page(&mut self, p: i32) {
                self.page = p;
                self.opt_page = if p == 0 { None } else { Some(p) };
            }
            pub fn bump(&mut self) { self.ticks += 1; }
        }

        #[system(order = Animation, export)]
        fn tick_sys(state: model!(UiState), dev: model!(BenchDevice)) {
            let _ = dev.display().brightness();
            let want = match dev.display().mode() {
                BenchMode::Boost => 1,
                _ => 0,
            };
            if state.page() != want {
                state.set_page(want);
            }
        }

        #[timer(every = 16, export)]
        fn poll_timer(dev: model!(BenchDevice)) {
            let _ = dev.display().awake();
        }

        #[install(export)]
        fn setup(app: &mut Setup<'_>, state: model!(UiState), dev: model!(BenchDevice)) {
            app.add_system(tick_sys::system(state, dev));
            app.add_timer(poll_timer::timer(dev));
        }

        #[compose]
        fn sub_page(state: model!(UiState), dev: model!(BenchDevice)) -> Entity {
            let local_sig = Signal::new(0i32);
            ui! {
                Column (width: Dimension::FULL, height: Dimension::FULL) {
                    Text (capacity: 12, ${ format_args!("br={}", dev.display().brightness()) })
                    Button (width: 60, height: 24, "SET90") on Tap {
                        local_sig.set(local_sig.get() + 1);
                        dev.display().set_brightness(90);
                        state.set_page(1);
                    }
                }
            }
        }

        #[preview(name = "Main", size = (128, 128))]
        pub fn main(state: model!(UiState), dev: model!(BenchDevice)) -> Entity {
            ui! {
                Column (width: Dimension::FULL, height: Dimension::FULL) {
                    Text (capacity: 12, ${ format_args!("top={}", dev.display().brightness()) })
                    match $ state.opt_page() {
                        Some(n) => {
                            Button (width: 60, height: 24, "BACK") on Tap {
                                state.set_page(n - n);
                            }
                        }
                        None => { sub_page (state, dev) }
                    }
                }
            }
        }
        "#,
        true,
    );

    let mut link = MemoryLink::new();
    link.send_msg(
        1,
        &Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame: 300,
            window_size: 4,
        },
    );
    let mut live = LiveHost::new(link).export_api::<BenchExtApi>();
    live.attach(&mut app);
    live.poll(&mut app, 0);
    upload_module(&mut live, &mut app, &script, 1);

    let counts = |app: &App<_, _>| {
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
    };
    // Exactly 1 live opaque handle is expected while page 0 is mounted: `local_sig`
    // inside `sub_page`, owned by `claim_captures` for the mounted subtree.
    let (live_after_mount, slots_after_mount) = counts(&app);
    assert_eq!(
        live_after_mount, 1,
        "mount + setup leaked native handles: live={live_after_mount}, slots={slots_after_mount}"
    );

    for _ in 0..100 {
        app.step();
    }
    let (live_after_idle, slots_after_idle) = counts(&app);
    assert_eq!(
        live_after_idle, 1,
        "idle system/timer ticks leaked native handles: live={live_after_idle}, slots={slots_after_idle}"
    );

    for i in 0..50 {
        dev_handle.display().set_brightness((100 + i) as u8);
        app.step();
    }
    let (live_after_reactive, slots_after_reactive) = counts(&app);
    assert_eq!(
        live_after_reactive, 1,
        "reactive host updates leaked native handles: live={live_after_reactive}, slots={slots_after_reactive}"
    );

    fn count_tree(w: &mirui::ecs::World, e: mirui::ecs::Entity) -> usize {
        1 + w
            .get::<mirui::ui::Children>(e)
            .map_or(0, |c| c.0.iter().map(|&ch| count_tree(w, ch)).sum())
    }
    let nodes_page0 = app.root().map_or(0, |r| count_tree(&app.world, r));

    // Toggle pages repeatedly via `tick_sys` + `UiState::set_page`, forcing the
    // `RebuildBranch` (`match state.non_zero_page()`) to mount and unmount
    // `sub_page` (which allocates `local_sig`, captures it in `on Tap`, and
    // reads the host singleton) 30 times.
    for i in 0..30 {
        let mode = if i % 2 == 0 {
            BenchMode::Boost
        } else {
            BenchMode::Active
        };
        dev_handle.display().set_mode(mode);
        app.step();
        app.step();
    }
    // Loop ends on BenchMode::Active (page 0 -> `sub_page` mounted -> 1 live `local_sig`).
    let (live_after_pages, slots_after_pages) = counts(&app);
    assert_eq!(
        app.root().map_or(0, |r| count_tree(&app.world, r)),
        nodes_page0
    );
    assert_eq!(
        live_after_pages, 1,
        "page switches with captured signals + host singletons leaked handles: live={live_after_pages}, slots={slots_after_pages}"
    );

    // Dispatch a real Tap on `sub_page`'s `SET90` button to exercise
    // `CaptureRecord::with_args` lending `local_sig` after `*slot = Val::UNIT`
    // and mutating the host singleton (`brightness -> 90`).
    let _ = app.prepare_text_layout();
    app.step();
    fn find_interactive_rect(
        w: &mirui::ecs::World,
        e: mirui::ecs::Entity,
    ) -> Option<mirui::types::Rect> {
        if w.get::<mirui::ui::InteractionFeedback>(e).is_some()
            && let Some(rect) = w.get::<mirui::ui::ComputedRect>(e)
            && rect.0.w > Fixed::ZERO
            && rect.0.h > Fixed::ZERO
        {
            return Some(rect.0);
        }
        if let Some(children) = w.get::<mirui::ui::Children>(e) {
            for &ch in &children.0 {
                if let Some(found) = find_interactive_rect(w, ch) {
                    return Some(found);
                }
            }
        }
        None
    }
    let btn_rect = app
        .root()
        .and_then(|r| find_interactive_rect(&app.world, r))
        .expect("interactive SET90 button rect on page 0");
    let btn_center = (btn_rect.x + btn_rect.w / 2, btn_rect.y + btn_rect.h / 2);
    app.send_input(mirui::surface::InputEvent::PointerDown {
        kind: mirui::surface::PointerKind::Touch,
        id: 0,
        button: mirui::surface::PointerButton::Primary,
        x: btn_center.0,
        y: btn_center.1,
    });
    app.step();
    app.send_input(mirui::surface::InputEvent::PointerUp {
        kind: mirui::surface::PointerKind::Touch,
        id: 0,
        button: mirui::surface::PointerButton::Primary,
        x: btn_center.0,
        y: btn_center.1,
    });
    app.step();
    assert_eq!(
        dev_handle.display().brightness(),
        90,
        "tapping SET90 button must execute on Tap capture handler cleanly"
    );
    let (live_after_tap, _) = counts(&app);
    assert!(
        live_after_tap <= 1,
        "tapping button with captured local_sig + host singleton leaked handles: live={live_after_tap}"
    );

    // Switching to page 1 unmounts `sub_page` and releases `local_sig` -> 0 live handles.
    dev_handle.display().set_mode(BenchMode::Boost);
    app.step();
    app.step();
    assert!(
        app.root().map_or(0, |r| count_tree(&app.world, r)) < nodes_page0,
        "expected RebuildBranch to unmount sub_page on page 1"
    );
    let (live_on_page1, slots_on_page1) = counts(&app);
    assert_eq!(
        live_on_page1, 0,
        "unmounting sub_page did not release local_sig handle: live={live_on_page1}, slots={slots_on_page1}"
    );
    assert!(
        slots_on_page1 <= 16,
        "handle table grew unboundedly despite reuse: slots={slots_on_page1}"
    );
}
