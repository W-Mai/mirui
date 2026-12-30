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
        ) [IgnoreSafeArea::all(), FollowContour::new()]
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
