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
    for t in [10u64, 20, 30, 40] {
        live.poll(app, t);
    }
    live.link_mut().tx.clear();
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
