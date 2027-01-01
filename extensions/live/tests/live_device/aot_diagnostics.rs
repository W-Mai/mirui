//! End-to-end integration tests for pure AOT (`device` + `host`, zero `mirvm`)
//! diagnostics, framebuffer capture, pre-connect log history, `#[model(inspect)]`,
//! and crash persistence.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use mirui::app::App;
use mirui::prelude::*;
use mirui::ui::{FollowContour, IgnoreSafeArea};
use mirui_live::device::{CrashStore, LiveHost, LiveLimits, ModelSyncMode};
use mirui_live::host::{HostClient, HostError, HostEvent, unpack_wire_pixels_to_rgba};
use mirui_live::wire::{
    AOT_MODEL_SLOT_BASE, Caps, FirmwareMeta, FrameEncoding, LinkError, LiveLink, NODE_FLAG_CLIP,
    NODE_FLAG_FOLLOW_CONTOUR, NODE_FLAG_IGNORE_SAFE_AREA, RuntimeMode, StatusCode, WireColorFormat,
    WireVal,
};

use crate::LOG_LOCK;
use crate::support::TestApp;

#[model(inspect)]
struct SensorPanel {
    #[observe]
    pub gain: i32,
    #[observe]
    pub active: bool,
    #[observe]
    pub threshold: Fixed,
    #[observe]
    pub label: String,
    #[observe]
    pub accent: Color,
}

#[model]
impl SensorPanel {
    pub fn set_label(&mut self, next: &str) {
        self.label.clear();
        self.label.push_str(next);
    }
}

struct MemoryCrashStore {
    payload: Vec<u8>,
}

impl CrashStore for MemoryCrashStore {
    fn has_crash(&self) -> bool {
        !self.payload.is_empty()
    }

    fn read_crash(&self, offset: u32, out: &mut [u8]) -> Result<(usize, u32), StatusCode> {
        let total = u32::try_from(self.payload.len()).map_err(|_| StatusCode::TooLarge)?;
        let start = offset as usize;
        if start > self.payload.len() {
            return Err(StatusCode::InvalidPayload);
        }
        let avail = &self.payload[start..];
        let n = avail.len().min(out.len());
        out[..n].copy_from_slice(&avail[..n]);
        Ok((n, total))
    }

    fn clear_crash(&mut self) -> Result<(), StatusCode> {
        self.payload.clear();
        Ok(())
    }
}

#[derive(Default)]
struct SharedQueues {
    host_to_dev: VecDeque<Vec<u8>>,
    dev_to_host: VecDeque<Vec<u8>>,
}

struct DeviceSideLink(Rc<RefCell<SharedQueues>>);
struct HostSideLink {
    queues: Rc<RefCell<SharedQueues>>,
    pump: Rc<RefCell<dyn FnMut()>>,
}

impl LiveLink for DeviceSideLink {
    type Error = ();
    fn max_frame_bytes(&self) -> usize {
        300
    }
    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        let Some(frame) = self.0.borrow_mut().host_to_dev.pop_front() else {
            return Ok(None);
        };
        if frame.len() > buf.len() {
            return Err(LinkError::FrameTooLarge);
        }
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }
    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
        self.0.borrow_mut().dev_to_host.push_back(frame.to_vec());
        Ok(())
    }
}

impl LiveLink for HostSideLink {
    type Error = ();
    fn max_frame_bytes(&self) -> usize {
        300
    }
    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        (self.pump.borrow_mut())();
        let Some(frame) = self.queues.borrow_mut().dev_to_host.pop_front() else {
            return Ok(None);
        };
        if frame.len() > buf.len() {
            return Err(LinkError::FrameTooLarge);
        }
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }
    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
        self.queues
            .borrow_mut()
            .host_to_dev
            .push_back(frame.to_vec());
        (self.pump.borrow_mut())();
        Ok(())
    }
}

#[compose]
fn aot_card() -> Entity {
    ui! {
        Text (
            id: "sensor_card",
            width: 56,
            height: 28,
            padding: Padding::all(Fixed::from_int(3)),
            bg_color: Color::rgb(24, 96, 180),
            border_radius: 6,
            clip_children: true,
            "Hello AOT"
        ) [
            IgnoreSafeArea::all(),
            FollowContour::new(),
        ]
    }
}

fn build_aot_ui(app: &mut TestApp) -> Entity {
    let root = app.spawn_root().bg_color(Color::rgb(10, 14, 22)).id();
    app.compose(root, aot_card())
}

#[test]
fn pure_aot_diagnostics_end_to_end_tiers_1_2_3() {
    let _log_guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let queues = Rc::new(RefCell::new(SharedQueues::default()));
    let app = Rc::new(RefCell::new(App::headless(64, 48)));
    let card_entity = build_aot_ui(&mut app.borrow_mut());

    let panel_handle = app
        .borrow_mut()
        .add_model(SensorPanel {
            gain: 10,
            active: true,
            threshold: Fixed::from_int(3),
            label: String::from("idle"),
            accent: Color::rgba(0x11, 0x22, 0x33, 0xFF),
        })
        .finish();

    let crash_text = format!(
        "panic at src/main.rs:42: sensor bus timeout\n{}\nbacktrace end",
        "frame #0..#15 watchdog reset context ".repeat(14)
    );
    assert!(
        crash_text.len() > 400,
        "test multi-page crash transfer (> 256B page)"
    );

    let live = Rc::new(RefCell::new(
        LiveHost::new(DeviceSideLink(Rc::clone(&queues)))
            .with_device_name("AOT Sensor Hub")
            .with_firmware_meta(FirmwareMeta {
                version: "0.65.0",
                build: "gabcdef-rel",
            })
            .with_screenshot_enabled(true)
            .with_limits(LiveLimits {
                model_sync: ModelSyncMode::Periodic(10),
                ..LiveLimits::default()
            })
            .with_crash_store(MemoryCrashStore {
                payload: crash_text.as_bytes().to_vec(),
            }),
    ));
    live.borrow_mut().attach_diagnostics(&mut app.borrow_mut());
    live.borrow_mut()
        .register_inspect_model("SensorPanel", panel_handle.clone());

    // Emit boot logs BEFORE Hello to verify pre-connect history survives handshake.
    mirui::info!(target: "boot", "aot_boot_stage_1");
    mirui::warn!(target: "boot", "aot_boot_stage_2");

    // Render 2 initial frames so FrameStats, ComputedRect, and FramebufSurface are populated.
    {
        let mut a = app.borrow_mut();
        a.tick();
        a.tick();
    }

    let now_ms = Rc::new(RefCell::new(100u64));
    let pump_live = Rc::clone(&live);
    let pump_app = Rc::clone(&app);
    let pump_now = Rc::clone(&now_ms);
    let pump: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
        let t = {
            let mut n = pump_now.borrow_mut();
            *n += 20;
            *n
        };
        pump_live
            .borrow_mut()
            .poll_with_framebuffer(&mut *pump_app.borrow_mut(), t);
    }));

    let mut host = HostClient::new(HostSideLink {
        queues: Rc::clone(&queues),
        pump: Rc::clone(&pump),
    });
    let timeout = Duration::from_secs(2);

    // 1. Handshake verifies RuntimeMode::Aot, FirmwareMeta, and zero VM caps.
    let info = host.hello(timeout).expect("AOT Hello");
    assert_eq!(info.runtime_mode, RuntimeMode::Aot);
    assert_eq!(info.device_name, "AOT Sensor Hub");
    assert_eq!(info.fw_version, "0.65.0");
    assert_eq!(info.fw_build, "gabcdef-rel");
    assert!(!info.caps.contains(Caps::HOT_RELOAD));
    assert!(!info.caps.contains(Caps::DELTA_TRANSFER));
    assert!(info.caps.contains(Caps::PERF_STATS));
    assert!(info.caps.contains(Caps::PERF_TRACE));
    assert!(info.caps.contains(Caps::SCREENSHOT));
    assert!(info.caps.contains(Caps::NODE_INSPECT));
    assert!(info.caps.contains(Caps::LOG_HISTORY));
    assert!(info.caps.contains(Caps::CRASH_LOG));
    assert!(info.caps.contains(Caps::MODEL_SCHEMA));

    // 2. Tier 1: Pre-connect boot log history replay across Hello.
    let history = host.query_log_history(timeout).expect("QueryLogHistory");
    assert!(
        history.iter().any(|e| e.msg.contains("aot_boot_stage_1")),
        "expected boot stage 1 in {history:?}"
    );
    assert!(
        history.iter().any(|e| e.msg.contains("aot_boot_stage_2")),
        "expected boot stage 2 in {history:?}"
    );

    // 3. Tier 1: Performance snapshot + reset.
    let perf = host.query_perf(false, timeout).expect("QueryPerf");
    assert!(perf.entity_count >= 2);
    assert!(perf.layout_nodes >= 2);
    assert!(perf.stats_count >= 1);
    assert!(!perf.has_render_error);
    let perf_after_reset = host.query_perf(true, timeout).expect("QueryPerf reset");
    assert!(perf_after_reset.stats_count >= 1);

    // 4. Tier 1: Bounded Perfetto trace capture.
    host.trace_start(8192, false, timeout).expect("TraceStart");
    {
        let mut a = app.borrow_mut();
        a.tick();
        a.tick();
    }
    let buffered = host.trace_stop(timeout).expect("TraceStop");
    assert!(buffered > 0 && buffered <= 8192);
    let ndjson = host.query_trace(timeout).expect("QueryTrace");
    assert_eq!(ndjson.len(), buffered as usize);
    let trace_str = std::str::from_utf8(&ndjson).expect("valid UTF-8 trace");
    assert!(
        trace_str.contains("\"ph\""),
        "expected Perfetto span lines: {trace_str}"
    );

    // 5. Tier 1: Layout + NodeDetail inspection.
    let detail = host.query_node(card_entity.id, timeout).expect("QueryNode");
    assert_eq!(detail.entity_id, card_entity.id);
    assert_eq!(detail.named_id, "sensor_card");
    assert_eq!(detail.text_snippet, "Hello AOT");
    assert_eq!(detail.border_radius, 6);
    assert_eq!(detail.bg_rgba, [24, 96, 180, 255]);
    assert_eq!(detail.pad, [3, 3, 3, 3]);
    assert_ne!(detail.flags & NODE_FLAG_CLIP, 0);
    assert_ne!(detail.flags & NODE_FLAG_IGNORE_SAFE_AREA, 0);
    assert_ne!(detail.flags & NODE_FLAG_FOLLOW_CONTOUR, 0);

    // 6. Tier 2: Framebuffer capture in BOTH Raw and Rle with identical pixels + RLE shrinkage.
    let raw_fb = host
        .query_framebuffer(FrameEncoding::Raw, timeout)
        .expect("QueryFramebuffer Raw");
    let rle_fb = host
        .query_framebuffer(FrameEncoding::Rle, timeout)
        .expect("QueryFramebuffer Rle");
    assert_eq!(raw_fb.width, 64);
    assert_eq!(raw_fb.height, 48);
    assert_eq!(raw_fb.rgba, rle_fb.rgba);
    assert!(
        rle_fb.wire_bytes < raw_fb.wire_bytes,
        "expected RLE ({}) < Raw ({})",
        rle_fb.wire_bytes,
        raw_fb.wire_bytes
    );
    // Bottom-right corner pixel (63, 47) belongs to the root background (10, 14, 22, 255).
    let br = (47 * 64 + 63) * 4;
    assert_eq!(&raw_fb.rgba[br..br + 4], &[10, 14, 22, 255]);
    // Interior card pixel should contain the blue card background (24, 96, 180, 255).
    let has_card_blue = raw_fb
        .rgba
        .chunks_exact(4)
        .any(|px| px == [24, 96, 180, 255]);
    assert!(has_card_blue, "captured framebuffer missing rendered card");

    // 7. Tier 3: Zero-VM #[model(inspect)] schema + read + reactive write + ModelDelta push.
    let schemas = host.query_model_schema(timeout).expect("QueryModelSchema");
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0].slot, AOT_MODEL_SLOT_BASE);
    assert_eq!(schemas[0].name, "SensorPanel");
    let field_names: Vec<&str> = schemas[0].fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        field_names,
        ["gain", "active", "threshold", "label", "accent"]
    );

    host.query_models().expect("QueryModels");
    let mut events = Vec::new();
    host.drain_events(&mut events).expect("drain model dump");
    assert!(events.iter().any(|ev| matches!(
        ev,
        HostEvent::ModelDelta { slot, field_idx: 0, value }
        if *slot == AOT_MODEL_SLOT_BASE && value == &mirui_live::host::OwnedWireVal::I32(10)
    )));

    // Mutate gain + accent from host, including invalid non-ASCII hex safety check.
    host.set_model_field(AOT_MODEL_SLOT_BASE, 0, WireVal::I32(42))
        .expect("SetModelField gain");
    host.set_model_field(AOT_MODEL_SLOT_BASE, 4, WireVal::Str("#aabbcc"))
        .expect("SetModelField accent");
    host.set_model_field(AOT_MODEL_SLOT_BASE, 4, WireVal::Str("🦀🦀"))
        .expect("SetModelField invalid UTF-8 color should not panic");
    (pump.borrow_mut())();
    assert_eq!(panel_handle.gain(), 42);
    assert_eq!(panel_handle.accent(), Color::rgb(0xAA, 0xBB, 0xCC));

    // Mutate from Rust side and observe ModelDelta pushed back to host.
    panel_handle.set_label("calibrated");
    events.clear();
    host.drain_events(&mut events).expect("drain delta");
    assert!(events.iter().any(|ev| matches!(
        ev,
        HostEvent::ModelDelta { slot, field_idx: 3, value }
        if *slot == AOT_MODEL_SLOT_BASE
            && value == &mirui_live::host::OwnedWireVal::Str(String::from("calibrated"))
    )));

    // 8. Tier 3: Multi-page CrashStore readback + ClearCrash.
    let crash = host.query_crash(timeout).expect("QueryCrash");
    assert_eq!(crash.as_deref(), Some(crash_text.as_str()));
    host.clear_crash(timeout).expect("ClearCrash");
    let crash_after = host.query_crash(timeout).expect("QueryCrash after clear");
    assert_eq!(crash_after, None);
}

#[test]
fn screenshot_disabled_omits_cap_and_rejects_query() {
    let _log_guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let queues = Rc::new(RefCell::new(SharedQueues::default()));
    let app = Rc::new(RefCell::new(App::headless(16, 16)));
    let live = Rc::new(RefCell::new(
        LiveHost::new(DeviceSideLink(Rc::clone(&queues))).with_screenshot_enabled(false),
    ));
    live.borrow_mut().attach_diagnostics(&mut app.borrow_mut());

    let pump_live = Rc::clone(&live);
    let pump_app = Rc::clone(&app);
    let pump: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
        pump_live
            .borrow_mut()
            .poll_with_framebuffer(&mut *pump_app.borrow_mut(), 100);
    }));
    let mut host = HostClient::new(HostSideLink {
        queues: Rc::clone(&queues),
        pump,
    });
    let timeout = Duration::from_secs(1);
    let info = host.hello(timeout).expect("Hello");
    assert!(!info.caps.contains(Caps::SCREENSHOT));
    let err = host
        .query_framebuffer(FrameEncoding::Rle, timeout)
        .unwrap_err();
    assert!(matches!(
        err,
        HostError::Rejected {
            status: StatusCode::Unsupported,
            ..
        }
    ));

    // Verify wire pixel unpacking across all 5 WireColorFormat variants.
    assert_eq!(
        unpack_wire_pixels_to_rgba(&[1, 2, 3, 4], WireColorFormat::Rgba8888),
        [1, 2, 3, 4]
    );
    assert_eq!(
        unpack_wire_pixels_to_rgba(&[3, 2, 1, 4], WireColorFormat::Bgra8888),
        [1, 2, 3, 4]
    );
    assert_eq!(
        unpack_wire_pixels_to_rgba(&[10, 20, 30], WireColorFormat::Rgb888),
        [10, 20, 30, 255]
    );
    // Pure white in RGB565 LE & BE -> [255, 255, 255, 255].
    assert_eq!(
        unpack_wire_pixels_to_rgba(&[0xFF, 0xFF], WireColorFormat::Rgb565),
        [255, 255, 255, 255]
    );
    // Pure red (0xF800) in RGB565Swapped BE -> [0xF8, 0x00] -> [255, 0, 0, 255].
    assert_eq!(
        unpack_wire_pixels_to_rgba(&[0xF8, 0x00], WireColorFormat::Rgb565Swapped),
        [255, 0, 0, 255]
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
enum CustomDomainChange {
    Calibrated,
}

#[model(inspect, change = CustomDomainChange)]
struct CustomChangeModel {
    #[observe]
    pub offset: i32,
}

#[model]
impl CustomChangeModel {}

#[model(inspect)]
struct EmptyInspectModel;

#[model]
impl EmptyInspectModel {}

struct SparseFieldModel;

impl mirui::core::model::InspectModel for SparseFieldModel {
    fn type_name(&self) -> &'static str {
        "SparseFieldModel"
    }
    fn field_count(&self) -> u16 {
        2
    }
    fn field_info(&self, idx: u16) -> Option<mirui::core::model::InspectFieldInfo> {
        (idx == 0).then_some(mirui::core::model::InspectFieldInfo {
            name: "present",
            kind: mirui::core::model::InspectFieldKind::I32,
            writable: true,
        })
    }
    fn read_field<'a>(
        &self,
        idx: u16,
        _scratch: &'a mut String,
    ) -> Option<mirui::core::model::InspectVal<'a>> {
        (idx == 0).then_some(mirui::core::model::InspectVal::I32(7))
    }
    fn write_field(
        &self,
        _idx: u16,
        _val: mirui::core::model::InspectVal<'_>,
    ) -> Result<(), mirui::core::model::InspectError> {
        Ok(())
    }
}

#[test]
fn inspect_model_handles_custom_change_zero_fields_retired_and_q24_8_overflow() {
    use mirui::core::model::{InspectError, InspectModel, InspectVal};

    let mut app = App::headless(32, 32);
    let custom = app.add_model(CustomChangeModel { offset: 9 }).finish();
    let empty = app.add_model(EmptyInspectModel).finish();
    let panel = app
        .add_model(SensorPanel {
            gain: 1,
            active: false,
            threshold: Fixed::ZERO,
            label: String::new(),
            accent: Color::rgb(0, 0, 0),
        })
        .finish();

    // 1. Custom non-Default Change compiles, is readable, and refuses untyped writes (`ReadOnly`).
    let mut scratch = String::new();
    assert!(!custom.field_info(0).unwrap().writable);
    assert_eq!(custom.read_field(0, &mut scratch), Some(InspectVal::I32(9)));
    assert_eq!(
        custom.write_field(0, InspectVal::I32(10)),
        Err(InspectError::ReadOnly)
    );
    assert_eq!(
        custom.write_field(5, InspectVal::I32(10)),
        Err(InspectError::NotFound)
    );

    // 2. 0-field #[model(inspect)] compiles cleanly and returns None / NotFound.
    assert_eq!(empty.field_count(), 0);
    assert_eq!(empty.read_field(0, &mut scratch), None);
    assert_eq!(
        empty.write_field(0, InspectVal::I32(0)),
        Err(InspectError::NotFound)
    );

    // 3. Q24.8 out-of-range integer rejected cleanly without silent bit truncation.
    assert_eq!(
        panel.write_field(2, InspectVal::I32(i32::MAX)),
        Err(InspectError::InvalidType)
    );
    assert_eq!(panel.threshold(), Fixed::ZERO);

    // 4. Retired model handle returns None / Unavailable without panicking.
    drop(app);
    assert_eq!(panel.read_field(0, &mut scratch), None);
    assert_eq!(
        panel.write_field(0, InspectVal::I32(5)),
        Err(InspectError::Unavailable)
    );
}

#[test]
fn diagnostics_resist_wrap_tight_mtu_small_trace_budget_errors_and_steady_allocs() {
    use mirui::ui::{InteractionState, UserState};
    use mirui_live::wire::{NODE_FLAG_DISABLED, NODE_FLAG_HOVERED, NODE_FLAG_PRESSED};
    use mirui_test_support::alloc_track as tracking_allocator;

    let _log_guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let queues = Rc::new(RefCell::new(SharedQueues::default()));
    let app = Rc::new(RefCell::new(App::headless(32, 24)));
    let card_entity = build_aot_ui(&mut app.borrow_mut());
    {
        let mut a = app.borrow_mut();
        // Spawn an extra non-layout entity so live_entity_count > layout_nodes.
        let _extra = a.world.spawn(mirui::ui::NamedId::from("extra_entity"));
        a.tick();
        a.tick();
        // Attach interaction + disabled markers after tick so hover_system does not clear them.
        a.world.insert(card_entity, InteractionState::Hovered);
        a.world.insert(card_entity, UserState::Disabled);
    }

    // Tight 128-byte MTU + small trace budget (512 B < 1024 B) + sparse custom InspectModel + crash.
    let limits = LiveLimits {
        max_trace_budget: 512,
        ..LiveLimits::default()
    };
    let live = Rc::new(RefCell::new(
        LiveHost::new(DeviceSideLink(Rc::clone(&queues)))
            .with_limits(limits)
            .with_screenshot_enabled(true)
            .with_crash_store(MemoryCrashStore {
                payload: b"wdt reset".to_vec(),
            }),
    ));
    live.borrow_mut().attach_diagnostics(&mut app.borrow_mut());
    live.borrow_mut()
        .register_inspect_model("SparseFieldModel", SparseFieldModel);

    // Overflow the 2048 B log history ring with multibyte UTF-8 records before Hello.
    for i in 0..40 {
        mirui::info!(target: "wrap", "汉字日志#{i:02} 🦀 {}", "甲乙丙丁".repeat(8));
    }

    let pump_live = Rc::clone(&live);
    let pump_app = Rc::clone(&app);
    let pump: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
        pump_live
            .borrow_mut()
            .poll_with_framebuffer(&mut *pump_app.borrow_mut(), 200);
    }));
    let mut host = HostClient::new(HostSideLink {
        queues: Rc::clone(&queues),
        pump: Rc::clone(&pump),
    });
    let timeout = Duration::from_secs(2);
    let _ = host.hello(timeout).expect("Hello");

    // 1. Wrapped multibyte UTF-8 history replays cleanly without panicking.
    let history = host
        .query_log_history(timeout)
        .expect("wrapped log history");
    assert!(!history.is_empty());
    assert!(history.iter().any(|e| e.msg.contains("汉字日志#39")));

    // 2. SparseFieldModel (with a None field_info slot) encodes a valid schema.
    let schemas = host.query_model_schema(timeout).expect("sparse schema");
    assert_eq!(schemas.len(), 1);
    assert_eq!(schemas[0].fields.len(), 2);
    assert_eq!(schemas[0].fields[0].name, "present");
    assert_eq!(schemas[0].fields[1].name, "");

    // 3. QueryNode reports Hovered, Pressed, and Disabled flags and NotFound on missing entity.
    let detail = host.query_node(card_entity.id, timeout).expect("QueryNode");
    assert_ne!(detail.flags & NODE_FLAG_HOVERED, 0);
    assert_eq!(detail.flags & NODE_FLAG_PRESSED, 0);
    assert_ne!(detail.flags & NODE_FLAG_DISABLED, 0);
    app.borrow_mut()
        .world
        .insert(card_entity, InteractionState::Pressed);
    let pressed_detail = host
        .query_node(card_entity.id, timeout)
        .expect("QueryNode pressed");
    assert_eq!(pressed_detail.flags & NODE_FLAG_HOVERED, 0);
    assert_ne!(pressed_detail.flags & NODE_FLAG_PRESSED, 0);
    assert_ne!(pressed_detail.flags & NODE_FLAG_DISABLED, 0);
    let nf = host.query_node(999_999, timeout).unwrap_err();
    assert!(matches!(
        nf,
        HostError::Rejected {
            status: StatusCode::NotFound,
            ..
        }
    ));

    // 4. QueryPerf reports true live_entity_count > layout_nodes.
    let perf = host.query_perf(false, timeout).expect("QueryPerf");
    assert!(perf.entity_count > u32::from(perf.layout_nodes));

    // 5. TraceStart with max_trace_budget = 512 does NOT panic (returns OutOfMemory cleanly),
    //    and TraceStop when inactive returns NotFound.
    let small_err = host.trace_start(8192, false, timeout).unwrap_err();
    assert!(matches!(
        small_err,
        HostError::Rejected {
            status: StatusCode::OutOfMemory,
            ..
        }
    ));
    let stop_err = host.trace_stop(timeout).unwrap_err();
    assert!(matches!(
        stop_err,
        HostError::Rejected {
            status: StatusCode::NotFound,
            ..
        }
    ));

    // 6. Steady-state zero-alloc device check for QueryPerf { reset: true }, QueryNode,
    //    QueryFramebuffer, and QueryCrash (after initial warm-up).
    let _ = host.query_perf(true, timeout).expect("warmup perf reset");
    let _ = host
        .query_node(card_entity.id, timeout)
        .expect("warmup node");
    let _ = host.query_crash(timeout).expect("warmup crash");

    // Directly inject encoded device frames and measure ONLY device-side poll_with_framebuffer!
    struct StaticReplyLink {
        in_frame: Option<Vec<u8>>,
        out_count: usize,
    }
    impl LiveLink for StaticReplyLink {
        type Error = ();
        fn max_frame_bytes(&self) -> usize {
            300
        }
        fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
            let Some(f) = self.in_frame.take() else {
                return Ok(None);
            };
            buf[..f.len()].copy_from_slice(&f);
            Ok(Some(&buf[..f.len()]))
        }
        fn send_frame(&mut self, _frame: &[u8]) -> Result<(), LinkError<()>> {
            self.out_count += 1;
            Ok(())
        }
    }

    use mirui_live::wire::{QueryCrash, QueryFramebuffer, QueryNode, QueryPerf};
    let mut zapp = App::headless(24, 16);
    let zcard = build_aot_ui(&mut zapp);
    let mut zlive = LiveHost::new(StaticReplyLink {
        in_frame: None,
        out_count: 0,
    })
    .with_screenshot_enabled(true)
    .with_crash_store(MemoryCrashStore {
        payload: b"zero-alloc crash".to_vec(),
    });
    zlive.attach_diagnostics(&mut zapp);
    zapp.tick();

    let hello_f = crate::support::encode_frame(
        1,
        mirui_live::wire::Hello {
            proto_version: mirui_live::wire::PROTOCOL_VERSION,
            max_frame: 300,
            window_size: 1,
        },
        64,
    );
    zlive.link_mut().in_frame = Some(hello_f);
    zlive.poll_with_framebuffer(&mut zapp, 10);

    let frames = [
        crate::support::encode_frame(2, QueryPerf { reset: true }, 64),
        crate::support::encode_frame(
            3,
            QueryNode {
                entity_id: zcard.id,
            },
            64,
        ),
        crate::support::encode_frame(
            4,
            QueryFramebuffer {
                token: 1,
                offset: 0,
                encoding: FrameEncoding::Rle,
            },
            64,
        ),
        crate::support::encode_frame(5, QueryCrash { offset: 0 }, 64),
    ];
    // Warm up once, then assert ZERO heap allocations on steady-state device handling!
    for f in &frames {
        zlive.link_mut().in_frame = Some(f.clone());
        zlive.poll_with_framebuffer(&mut zapp, 20);
    }
    let pre_frames = [
        crate::support::encode_frame(6, QueryPerf { reset: true }, 64),
        crate::support::encode_frame(
            7,
            QueryNode {
                entity_id: zcard.id,
            },
            64,
        ),
        crate::support::encode_frame(
            8,
            QueryFramebuffer {
                token: 2,
                offset: 0,
                encoding: FrameEncoding::Rle,
            },
            64,
        ),
        crate::support::encode_frame(9, QueryCrash { offset: 0 }, 64),
    ];
    for f in pre_frames {
        zlive.link_mut().in_frame = Some(f);
        let allocs = tracking_allocator::tracked_allocations(|| {
            zlive.poll_with_framebuffer(&mut zapp, 30);
        });
        assert_eq!(
            allocs, 0,
            "steady-state device diagnostic handler must allocate 0 times on heap"
        );
    }

    // 7. end_session cleans up an active trace so a fresh Capture succeeds immediately.
    let mut zapp2 = App::headless(16, 16);
    let mut zlive2 = LiveHost::new(StaticReplyLink {
        in_frame: None,
        out_count: 0,
    });
    zlive2.attach_diagnostics(&mut zapp2);
    zlive2.link_mut().in_frame = Some(crate::support::encode_frame(
        1,
        mirui_live::wire::TraceStart {
            budget_bytes: 16_384,
            cpu_time: false,
        },
        64,
    ));
    zlive2.poll(&mut zapp2, 10);
    // Starting a second global Capture must fail while trace is active, then succeed after end_session!
    assert!(mirui::core::perf::Capture::new(16_384).is_err());
    zlive2.end_session(&mut zapp2);
    assert!(
        mirui::core::perf::Capture::new(16_384).is_ok(),
        "end_session must release active TraceService Capture"
    );

    // 8. Tight negotiated MTU (96 B) trims PerfSnapshot caches cleanly instead of dropping,
    //    and non-tight framebuffer stride (stride > width * bpp) streams exact pixels in Raw & RLE.
    {
        struct PaddedFbSurface {
            width: u16,
            height: u16,
            stride: usize,
            pixels: Vec<u8>,
        }
        impl mirui::surface::Surface for PaddedFbSurface {
            fn display_info(&self) -> mirui::surface::DisplayInfo {
                mirui::surface::DisplayInfo {
                    width: self.width,
                    height: self.height,
                    scale: Fixed::ONE,
                    pixel_aspect: Fixed::ONE,
                    format: mirui::render::texture::ColorFormat::RGBA8888,
                }
            }
            fn flush(
                &mut self,
                _area: mirui::types::PhysicalRect,
            ) -> Result<(), mirui::render::RenderError> {
                Ok(())
            }
            fn poll_event(&mut self) -> Option<mirui::surface::InputEvent> {
                None
            }
        }
        impl mirui::surface::FramebufferAccess for PaddedFbSurface {
            fn framebuffer(&mut self) -> mirui::render::texture::Texture<'_> {
                mirui::render::texture::Texture::new(
                    &mut self.pixels,
                    self.width,
                    self.height,
                    mirui::render::texture::ColorFormat::RGBA8888,
                )
                .expect("padded texture")
                .with_stride(self.stride)
                .expect("padded stride")
            }
        }

        // 8x4 RGBA8888 with padded stride = 48 bytes (> 8*4 = 32 bytes; 16 junk padding bytes/row).
        let w = 8u16;
        let h = 4u16;
        let stride = 48usize;
        let mut pixels = vec![0xEEu8; stride * usize::from(h)];
        let mut expected_tight = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for y in 0..usize::from(h) {
            for x in 0..usize::from(w) {
                let px = if x < 4 {
                    [10 + y as u8 * 20, 40, 200, 255]
                } else {
                    [200, 120, 30 + x as u8 * 10, 255]
                };
                let off = y * stride + x * 4;
                pixels[off..off + 4].copy_from_slice(&px);
                expected_tight.extend_from_slice(&px);
            }
        }

        let pqueues = Rc::new(RefCell::new(SharedQueues::default()));
        let papp = Rc::new(RefCell::new(
            App::builder(PaddedFbSurface {
                width: w,
                height: h,
                stride,
                pixels,
            })
            .renderer(mirui::render::SwRendererFactory::affine())
            .build(),
        ));
        let plive = Rc::new(RefCell::new(
            LiveHost::new(DeviceSideLink(Rc::clone(&pqueues))).with_screenshot_enabled(true),
        ));
        plive
            .borrow_mut()
            .attach_diagnostics(&mut papp.borrow_mut());

        // Tight MTU 96 B on host side ensures PerfSnapshot trims caches instead of silently dropping!
        struct TightMtuHostLink {
            queues: Rc<RefCell<SharedQueues>>,
            pump: Rc<RefCell<dyn FnMut()>>,
        }
        impl LiveLink for TightMtuHostLink {
            type Error = ();
            fn max_frame_bytes(&self) -> usize {
                96
            }
            fn poll_frame<'a>(
                &mut self,
                buf: &'a mut [u8],
            ) -> Result<Option<&'a [u8]>, LinkError<()>> {
                (self.pump.borrow_mut())();
                let Some(f) = self.queues.borrow_mut().dev_to_host.pop_front() else {
                    return Ok(None);
                };
                if f.len() > buf.len() {
                    return Err(LinkError::FrameTooLarge);
                }
                buf[..f.len()].copy_from_slice(&f);
                Ok(Some(&buf[..f.len()]))
            }
            fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
                self.queues
                    .borrow_mut()
                    .host_to_dev
                    .push_back(frame.to_vec());
                (self.pump.borrow_mut())();
                Ok(())
            }
        }

        let p_live = Rc::clone(&plive);
        let p_app = Rc::clone(&papp);
        let ppump: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
            p_live
                .borrow_mut()
                .poll_with_framebuffer(&mut *p_app.borrow_mut(), 50);
        }));
        let mut phost = HostClient::new(TightMtuHostLink {
            queues: Rc::clone(&pqueues),
            pump: ppump,
        });
        let _ = phost.hello(timeout).expect("tight MTU Hello");
        let tight_perf = phost
            .query_perf(false, timeout)
            .expect("tight MTU QueryPerf");
        assert!(
            tight_perf.caches.len() <= 1,
            "expected caches trimmed to fit 96 B MTU"
        );

        let raw_padded = phost
            .query_framebuffer(FrameEncoding::Raw, timeout)
            .expect("padded stride Raw");
        let rle_padded = phost
            .query_framebuffer(FrameEncoding::Rle, timeout)
            .expect("padded stride Rle");
        assert_eq!(raw_padded.rgba, expected_tight);
        assert_eq!(rle_padded.rgba, expected_tight);
    }
}

#[test]
fn animated_screenshot_freezes_atomically_across_rle_pages_and_send_log_records_history() {
    let _log_guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use mirui::surface::FramebufferAccess;
    use mirui::types::Color;
    use mirui_live::host::HostClient;
    use mirui_live::wire::FrameEncoding;
    use std::cell::Cell;

    let queues = Rc::new(RefCell::new(SharedQueues::default()));
    let frame_counter = Rc::new(Cell::new(0u32));
    let surface = FramebufSurface::headless(64, 64);
    let app = Rc::new(RefCell::new(
        App::builder(surface)
            .renderer(mirui::render::SwRendererFactory::affine())
            .config(mirui::app::AppConfig::desktop())
            .manual_clock()
            .build(),
    ));
    let box_entity = {
        let mut a = app.borrow_mut();
        let root = a.spawn_root().bg_color(Color::rgb(20, 40, 80)).id();
        a.step();
        root
    };

    let live = Rc::new(RefCell::new(
        LiveHost::new(DeviceSideLink(Rc::clone(&queues))).with_screenshot_enabled(true),
    ));
    live.borrow_mut().attach_diagnostics(&mut app.borrow_mut());
    // Explicit `send_log` before Hello must be retained in the bounded history ring.
    live.borrow_mut().send_log(0, "boot-diag-line-ok");

    let clock_ms = Rc::new(Cell::new(100u64));
    let pump_live = Rc::clone(&live);
    let pump_app = Rc::clone(&app);
    let pump_clock = Rc::clone(&clock_ms);
    let pump_frames = Rc::clone(&frame_counter);
    let pump: Rc<RefCell<dyn FnMut()>> = Rc::new(RefCell::new(move || {
        // Advance clock by 20ms every poll so `should_step` would fire between every page
        // unless `LiveHost::finish_tick` freezes frame advancement during active capture!
        let now_ms = pump_clock.get() + 20;
        pump_clock.set(now_ms);
        let mut a = pump_app.borrow_mut();
        let n = pump_frames.get();
        if let Some(s) = a.world.get_mut::<mirui::ui::Style>(box_entity) {
            s.bg_color = Some(mirui::ui::theme::ThemedColor::Raw(Color::rgb(
                ((n * 17) & 0xFF) as u8,
                ((n * 31) & 0xFF) as u8,
                ((n * 53) & 0xFF) as u8,
            )));
        }
        let report = pump_live
            .borrow_mut()
            .tick_with_framebuffer(&mut a, now_ms * 1_000_000);
        if matches!(report.step, Some(Ok(mirui::app::StepOutcome::Presented))) {
            pump_frames.set(n + 1);
        }
    }));

    // Paint a non-trivial multi-page RLE pattern directly into the framebuffer (64x64 RGBA = 16KB).
    let expected_rgba = {
        let mut a = app.borrow_mut();
        let mut tex = a.backend.framebuffer();
        let mut px = tex.pixels_mut().expect("fb pixels");
        let bytes = px.bytes_mut();
        for y in 0..64usize {
            for x in 0..64usize {
                let i = (y * 64 + x) * 4;
                // Mix repeated runs and distinct literals so RLE spans 10+ wire pages.
                if x < 20 {
                    bytes[i..i + 4].copy_from_slice(&[12, 34, 56, 255]);
                } else {
                    bytes[i..i + 4].copy_from_slice(&[
                        (x * 3) as u8,
                        (y * 4) as u8,
                        ((x ^ y) * 2) as u8,
                        255,
                    ]);
                }
            }
        }
        bytes.to_vec()
    };

    let mut host = HostClient::new(HostSideLink {
        queues: Rc::clone(&queues),
        pump: Rc::clone(&pump),
    });
    let timeout = Duration::from_secs(2);
    let info = host.hello(timeout).expect("Hello");
    assert!(info.caps.contains(Caps::SCREENSHOT));
    assert!(info.caps.contains(Caps::LOG_HISTORY));

    // Verify `send_log` pre-connect boot line is replayed via QueryLogHistory.
    let history = host.query_log_history(timeout).expect("QueryLogHistory");
    assert!(
        history.iter().any(|entry| entry.msg == "boot-diag-line-ok"),
        "expected send_log line in history, got: {history:?}"
    );

    // Re-seed exact expected framebuffer right before starting capture.
    {
        let mut a = app.borrow_mut();
        let mut tex = a.backend.framebuffer();
        tex.pixels_mut()
            .expect("fb")
            .bytes_mut()
            .copy_from_slice(&expected_rgba);
    }
    let frames_before = frame_counter.get();
    let shot = host
        .query_framebuffer(FrameEncoding::Rle, timeout)
        .expect("multi-page RLE screenshot must freeze animation atomically without CRC mismatch");
    assert_eq!(shot.rgba, expected_rgba);
    // Once final page completed, the very next tick must resume rendering normally.
    (pump.borrow_mut())();
    assert!(
        frame_counter.get() > frames_before,
        "animation must resume immediately after screenshot finishes"
    );
}
