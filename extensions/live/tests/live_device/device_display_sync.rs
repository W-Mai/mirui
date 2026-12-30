use std::collections::VecDeque;

use mirui::app::App;
use mirui::app::power::{PowerLevel, PowerPolicy};
use mirui::render::texture::ColorFormat;
use mirui::surface::framebuf::FramebufSurface;
use mirui::surface::{DisplayRotation, SafeAreaInsets};
use mirui::types::Fixed;
use mirui_live::device::{LiveHost, LiveLimits, ModelSyncMode, ModulePinStore};
use mirui_live::wire::{
    Ack, Caps, DeviceShell, DisplayChanged, Hello, LinkError, LiveLink, ModelDelta,
    PROTOCOL_VERSION, PinModule, PointerEventKind, SetPowerLevel, ShellFittings, ShellKind,
    StatusCode, Welcome, WireColorFormat, WireMessage, decode_message, encode_message,
};
use mirvm::{ModelSlotId, Val, VmRuntime};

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

    fn push_hello(&mut self, seq: u16) {
        let mut buf = [0u8; 64];
        let n = encode_message(
            seq,
            &Hello {
                proto_version: PROTOCOL_VERSION,
                max_frame: 300,
                window_size: 4,
            },
            &mut buf,
        )
        .unwrap();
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

#[test]
fn welcome_auto_populates_hidpi_scale_safe_insets_and_shell() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let surface = FramebufSurface::builder(480, 480, |_, _| {})
        .format(ColorFormat::RGB565)
        .scale(Fixed::from_int(2))
        .safe_area_insets(SafeAreaInsets {
            top: Fixed::from_int(10),
            right: Fixed::from_int(8),
            bottom: Fixed::from_int(12),
            left: Fixed::from_int(6),
        })
        .screen_radius(Fixed::from_int(36))
        .screen_insets(SafeAreaInsets {
            top: Fixed::from_int(1),
            right: Fixed::from_int(2),
            bottom: Fixed::from_int(3),
            left: Fixed::from_int(4),
        })
        .headless(true)
        .build();
    let mut app = App::new(surface);

    let shell = DeviceShell {
        kind: ShellKind::Parametric,
        bezel_insets: [14, 14, 14, 14],
        housing_radius: 48,
        ring_width: 6,
        housing_rgba: [232, 228, 216, 255],
        accent_rgba: [48, 52, 60, 255],
        fittings: ShellFittings::USB_BOTTOM.union(ShellFittings::SIDE_BUTTON_RIGHT),
    };

    let mut link = MemoryLink::new();
    link.push_hello(11);
    let mut live = LiveHost::new(link)
        .with_device_name("HiDPI Square DevKit")
        .with_shell(shell);
    live.attach(&mut app);

    live.poll(&mut app, 0);
    let raw = live.link_mut().tx.pop_front().expect("Welcome frame");
    let (seq, welcome) = decode_message::<Welcome>(&raw).expect("valid Welcome");
    assert_eq!(seq, 11);
    assert_eq!(welcome.viewport_w, 240);
    assert_eq!(welcome.viewport_h, 240);
    assert_eq!(welcome.scale_q8, 512);
    assert_eq!(welcome.color_format, WireColorFormat::Rgb565);
    assert_eq!(welcome.rotation, 0);
    assert_eq!(welcome.safe_insets, [10, 8, 12, 6]);
    assert_eq!(welcome.screen_radius, 36);
    assert_eq!(welcome.screen_insets, [1, 2, 3, 4]);
    assert_eq!(welcome.shell, Some(shell));
    assert_eq!(welcome.device_name, "HiDPI Square DevKit");

    // Live mid-session display rotation emits DisplayChanged with rotated safe insets & angle.
    assert!(app.set_display_rotation(DisplayRotation::Deg90));
    live.poll(&mut app, 10);
    let raw_dc = live
        .link_mut()
        .tx
        .pop_front()
        .expect("DisplayChanged frame");
    let (dc_seq, dc) = decode_message::<DisplayChanged>(&raw_dc).expect("valid DisplayChanged");
    assert_eq!(dc_seq, 11);
    assert_eq!(dc.logical_w, 240);
    assert_eq!(dc.logical_h, 240);
    assert_eq!(dc.rotation, 1);
    assert_eq!(dc.safe_insets, [8, 12, 6, 10]);
    assert_eq!(dc.screen_insets, [2, 3, 4, 1]);

    // No duplicate DisplayChanged when nothing changed.
    live.poll(&mut app, 20);
    assert!(live.link_mut().tx.is_empty());
}

#[test]
fn on_input_model_sync_mode_suppresses_idle_deltas_and_opens_window_on_input() {
    let mut app = App::headless(128, 128);
    let mut limits = LiveLimits::desktop();
    limits.telemetry_interval_ms = 0;
    limits.model_sync = ModelSyncMode::OnInput {
        interval_ms: 50,
        window_ms: 300,
    };
    let mut live = LiveHost::new(MemoryLink::new()).with_limits(limits);
    live.attach(&mut app);

    // Compile and load a minimal stateful model module via mircc + ModulePackage.
    let src = r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::Text;

        #[model(export)]
        pub struct Counter {
            #[observe]
            pub count: i32,
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self { count: 0 }
            }
        }

        #[compose(export)]
        pub fn root(c: model!(Counter)) -> Entity {
            ui! { Text("{}", ${ c.count() }) }
        }

        #[preview(name = "Main", size = (128, 128))]
        pub fn main(c: model!(Counter)) -> Entity {
            ui! { root(c) }
        }
    "#;
    let compiled = mircc::Compiler::new()
        .with_module_name("playground")
        .compile_str(src)
        .expect("compile counter");
    let mirx_bytes = mirvm::ModulePackage::new(compiled.mrvm_bytes)
        .encode_mirx()
        .expect("encode mirx");
    let module_id = {
        let _ = live;
        // Drive module installation through a real upload so LiveHost tracks active_module_id.
        let mut host_link = MemoryLink::new();
        host_link.push_hello(1);
        let mut live = LiveHost::new(host_link).with_limits(limits);
        live.attach(&mut app);
        live.poll(&mut app, 0);
        live.link_mut().tx.clear();

        let crc = mirui_live::wire::crc32(&mirx_bytes);
        let transfer = mirui_live::wire::TransferId {
            session: 1,
            number: 1,
        };
        let mut frame = [0u8; 300];
        let n = encode_message(
            2,
            &mirui_live::wire::ModuleBegin {
                transfer,
                total_len: mirx_bytes.len() as u32,
                crc32: crc,
                token: "test",
            },
            &mut frame,
        )
        .unwrap();
        live.link_mut().rx.push_back(frame[..n].to_vec());
        let mut seq = 3u16;
        for (idx, chunk) in mirx_bytes.chunks(200).enumerate() {
            let n = encode_message(
                seq,
                &mirui_live::wire::ModuleChunk {
                    transfer,
                    offset: (idx * 200) as u32,
                    data: chunk,
                },
                &mut frame,
            )
            .unwrap();
            live.link_mut().rx.push_back(frame[..n].to_vec());
            seq += 1;
        }
        let n = encode_message(
            seq,
            &mirui_live::wire::ModuleCommit {
                transfer,
                preview_idx: 0,
                dark: false,
                theme: "studio",
            },
            &mut frame,
        )
        .unwrap();
        live.link_mut().rx.push_back(frame[..n].to_vec());

        // Drain transfer and commit.
        for t in [10u64, 20, 30] {
            live.poll(&mut app, t);
        }
        live.link_mut().tx.clear();
        let loaded = live.active_module_id();
        assert!(loaded.is_some(), "module should be active");

        // 1. Mutate model while IDLE (no local input): zero ModelDelta frames emitted!
        VmRuntime::set_model_field(&mut app.world, ModelSlotId(0), 0, Val::i32(10)).unwrap();
        let report = live.poll(&mut app, 500);
        assert_eq!(report.model_deltas_sent, 0);
        assert!(live.link_mut().tx.is_empty());

        // 2. Notify local input -> opens 300ms window [500..=800] -> delta IS emitted!
        live.notify_local_input(500);
        let report = live.poll(&mut app, 550);
        assert_eq!(report.model_deltas_sent, 1);
        let raw = live.link_mut().tx.pop_front().expect("ModelDelta");
        let (_, delta) = decode_message::<ModelDelta>(&raw).expect("valid ModelDelta");
        assert_eq!(delta.slot, 0);
        assert_eq!(delta.field_idx, 0);

        // 3. Mutate AFTER window expires (now_ms = 900 > 800): silent again!
        VmRuntime::set_model_field(&mut app.world, ModelSlotId(0), 0, Val::i32(20)).unwrap();
        let report = live.poll(&mut app, 900);
        assert_eq!(report.model_deltas_sent, 0);
        assert!(live.link_mut().tx.is_empty());

        // 4. notify_device_pointer latches local input pending -> next poll emits delta!
        live.notify_device_pointer(PointerEventKind::Down, 10, 10);
        live.link_mut().tx.clear(); // clear DevicePointer frame
        let report = live.poll(&mut app, 1000);
        assert_eq!(report.model_deltas_sent, 1);
        let raw = live.link_mut().tx.pop_front().expect("ModelDelta");
        assert!(decode_message::<ModelDelta>(&raw).is_some());
        loaded
    };
    assert!(module_id.is_some());
}

#[test]
fn live_host_inhibits_deep_sleep_on_hello_and_applies_set_power_level() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::headless(128, 128);
    app.set_power_policy(
        PowerPolicy::manual()
            .standby_after_ms(Some(1_000))
            .deep_sleep_after_ms(Some(2_000)),
    );
    assert!(!app.power_policy().inhibit_deep_sleep);

    let mut link = MemoryLink::new();
    link.push_hello(5);
    let mut live = LiveHost::new(link);
    live.attach(&mut app);

    // Hello automatically engages debug deep-sleep inhibit so USB/Serial stays reachable.
    live.poll(&mut app, 0);
    assert!(app.power_policy().inhibit_deep_sleep);

    // Host SetPowerLevel frame transitions the device App cleanly.
    let mut frame = [0u8; 64];
    let n = encode_message(6, &SetPowerLevel { level: 2 }, &mut frame).unwrap();
    live.link_mut().rx.push_back(frame[..n].to_vec());
    live.poll(&mut app, 10);
    assert_eq!(app.power_level(), PowerLevel::Ambient);

    let n = encode_message(7, &SetPowerLevel { level: 0 }, &mut frame).unwrap();
    live.link_mut().rx.push_back(frame[..n].to_vec());
    live.poll(&mut app, 20);
    assert_eq!(app.power_level(), PowerLevel::Active);

    // Ending the debug session restores the application's original inhibit_deep_sleep setting.
    live.end_session(&mut app);
    assert!(!app.power_policy().inhibit_deep_sleep);
}

#[test]
fn live_host_advertises_pin_module_cap_and_handles_pin_and_clear_commands() {
    use std::cell::RefCell;
    use std::rc::Rc;

    struct MemPinStore(Rc<RefCell<Option<Vec<u8>>>>);
    impl ModulePinStore for MemPinStore {
        fn save_pinned(&mut self, mirx: &[u8]) -> Result<(), StatusCode> {
            *self.0.borrow_mut() = Some(mirx.to_vec());
            Ok(())
        }
        fn clear_pinned(&mut self) -> Result<(), StatusCode> {
            *self.0.borrow_mut() = None;
            Ok(())
        }
        fn load_pinned(&mut self) -> Result<Option<Vec<u8>>, StatusCode> {
            Ok(self.0.borrow().clone())
        }
    }

    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let backing = Rc::new(RefCell::new(None));
    let mut app = App::headless(128, 128);
    let mut link = MemoryLink::new();
    link.push_hello(10);
    let mut live = LiveHost::new(link).with_pin_store(MemPinStore(Rc::clone(&backing)));
    live.attach(&mut app);
    live.poll(&mut app, 0);

    let welcome_raw = live.link_mut().tx.pop_front().expect("Welcome");
    let (_, welcome) = decode_message::<Welcome>(&welcome_raw).expect("decode Welcome");
    assert!(welcome.caps.contains(Caps::PIN_MODULE));

    // Pinning before any module is mounted returns StatusCode::NotFound cleanly.
    let mut frame = [0u8; 64];
    let n = encode_message(11, &PinModule { pin: true }, &mut frame).unwrap();
    live.link_mut().rx.push_back(frame[..n].to_vec());
    live.poll(&mut app, 10);
    let ack_raw = live.link_mut().tx.pop_front().expect("PinModule Ack");
    let (_, ack) = decode_message::<Ack>(&ack_raw).expect("decode Ack");
    assert_eq!(ack.req_seq, 11);
    assert_eq!(ack.req_type, PinModule::ID);
    assert_eq!(ack.status, StatusCode::NotFound);

    // Clearing pinned storage succeeds cleanly.
    *backing.borrow_mut() = Some(vec![1, 2, 3, 4]);
    let n = encode_message(12, &PinModule { pin: false }, &mut frame).unwrap();
    live.link_mut().rx.push_back(frame[..n].to_vec());
    live.poll(&mut app, 20);
    let ack_raw = live.link_mut().tx.pop_front().expect("Clear PinModule Ack");
    let (_, ack) = decode_message::<Ack>(&ack_raw).expect("decode Ack");
    assert_eq!(ack.req_seq, 12);
    assert_eq!(ack.status, StatusCode::Ok);
    assert!(backing.borrow().is_none());
}

#[test]
fn live_host_pointer_frame_coalesces_step_without_forcing_full_redraw() {
    use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
    use mirui::prelude::*;
    use mirui_live::wire::Pointer;

    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::headless(128, 128);
    let root = app.spawn_root().id();
    let scroller = app.compose(root, |cx| {
        ui! {
            Column (width: 128, height: 128, clip_children: true) [
                ScrollConfig::default(),
                ScrollOffset::default(),
            ] {
                View (width: 128, height: 120, shrink: 0, bg_color: Color::rgb(40, 80, 120))
                View (width: 128, height: 120, shrink: 0, bg_color: Color::rgb(80, 120, 160))
            }
        }
    });

    let mut link = MemoryLink::new();
    link.push_hello(1);
    let mut live = LiveHost::new(link);
    live.attach(&mut app);
    // Initial tick at t = 20 ms (>= default 16.6 ms interval) renders initial frame and sets pacing baseline.
    let init = live.tick(&mut app, 20_000_000);
    assert!(init.step.is_some());

    // Push a Touch Down + Move burst 4 ms later (< default 16.6 ms frame interval).
    let mut frame = [0u8; 64];
    for (seq, kind, y) in [
        (2u16, PointerEventKind::Down, 100i16),
        (3u16, PointerEventKind::Move, 60i16),
    ] {
        let n = encode_message(seq, &Pointer { kind, x: 64, y }, &mut frame).unwrap();
        live.link_mut().rx.push_back(frame[..n].to_vec());
    }

    let report = live.tick(&mut app, 24_000_000);
    assert_eq!(report.frames_handled, 2);
    assert!(
        !report.force_full_render,
        "Pointer frames must not force full-screen redraw"
    );
    assert!(
        report.step.is_some(),
        "Pointer frames must schedule one immediate step via pending_input_step"
    );
    assert!(
        app.world.get::<ScrollOffset>(scroller).unwrap().y > Fixed::ZERO,
        "coalesced Pointer frames must advance scroll offset"
    );

    // 1 ms later with no new frames: pending_input_step was consumed, so no redundant step runs.
    let idle = live.tick(&mut app, 25_000_000);
    assert!(idle.step.is_none());
}
