#![cfg(feature = "device")]

#[path = "../../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

use mirui::app::{App, HeadlessFlush};
use mirui::core::log::{Level, Sink};
use mirui::surface::framebuf::FramebufSurface;
use mirui_live::device::LiveHost;
use mirui_live::wire::{
    Hello, LinkError, LiveLink, Log, PROTOCOL_VERSION, WireMessage, decode_message, encode_message,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

type TestApp = App<FramebufSurface<HeadlessFlush>>;
static TEST: Mutex<()> = Mutex::new(());

#[derive(Default)]
struct Link {
    request: Vec<u8>,
    frame: Vec<u8>,
    writes: usize,
    busy: bool,
    mtu: Option<usize>,
}

impl LiveLink for Link {
    type Error = ();
    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        let n = self.request.len();
        if n == 0 {
            return Ok(None);
        }
        buf[..n].copy_from_slice(&self.request);
        self.request.clear();
        Ok(Some(&buf[..n]))
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
        if frame[0] == mirui_live::wire::Welcome::ID && self.busy {
            return Err(LinkError::IncompleteWrite);
        }
        if frame[0] == Log::ID {
            self.writes += 1;
            if self.busy {
                return Err(LinkError::IncompleteWrite);
            }
            assert!(frame.len() <= self.max_frame_bytes());
            self.frame.clear();
            self.frame.extend_from_slice(frame);
        }
        Ok(())
    }

    fn max_frame_bytes(&self) -> usize {
        self.mtu.unwrap_or(300)
    }
}

fn setup() -> (LiveHost<Link>, TestApp) {
    let mut app = App::headless(32, 32);
    let mut live = LiveHost::new(Link {
        frame: Vec::with_capacity(300),
        ..Link::default()
    });
    live.attach(&mut app);
    (live, app)
}

fn hello(live: &mut LiveHost<Link>, app: &mut TestApp, seq: u16, version: u8, max_frame: u16) {
    let link = live.link_mut();
    link.request.resize(300, 0);
    let n = encode_message(
        seq,
        &Hello {
            proto_version: version,
            max_frame,
            window_size: 1,
        },
        &mut link.request,
    )
    .unwrap();
    link.request.truncate(n);
    assert_eq!(live.poll(app, 0).frames_handled, 1);
}

struct Counter(Arc<AtomicUsize>);
impl Sink for Counter {
    fn emit(&self, event: &mirui::core::log::Event<'_>) {
        if event.meta.target == "sensor" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[test]
fn disabling_application_logs_leaves_explicit_protocol_diagnostics_available() {
    use mirui::core::log::{Metadata, STATIC_MAX_LEVEL, dispatch};
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut live, mut app) = setup();
    hello(&mut live, &mut app, 21, PROTOCOL_VERSION, 300);
    // Bypass the macro gate to exercise the attachment itself.
    dispatch(
        &Metadata {
            level: Level::Error,
            target: "test",
        },
        format_args!("application"),
    );
    live.poll(&mut app, 1);
    assert_eq!(live.link().writes, usize::from(STATIC_MAX_LEVEL != 0));
    live.send_log(0, "protocol");
    let (seq, record) = decode_message::<Log>(&live.link().frame).unwrap();
    assert_eq!((seq, record.level, record.msg), (21, 0, "protocol"));
}

#[test]
fn attached_listener_mirrors_accepted_events_once_and_leaves_app_sinks_alone() {
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::headless(32, 32);
    let count = Arc::new(AtomicUsize::new(0));
    app.with_log(Counter(count.clone()));
    mirui::info!(target: "sensor", "local");
    let mut live = LiveHost::new(Link::default());
    live.attach_with_profile(&mut app, mirvm::NativeProfile::default());
    mirui::info!(target: "sensor", "before welcome");
    hello(&mut live, &mut app, 9, PROTOCOL_VERSION, 300);
    mirui::debug!(target: "sensor", "filtered");
    mirui::warn!(target: "sensor", "value {}", 42);
    assert_eq!(live.link().writes, 0);
    live.tick(&mut app, 0);
    let (seq, record) = decode_message::<Log>(&live.link().frame).unwrap();
    assert_eq!(
        (seq, record.level, record.msg),
        (9, Level::Warn as u8, "[sensor] value 42")
    );
    live.poll(&mut app, 2);
    assert_eq!(live.link().writes, 1);
    drop(live);
    mirui::info!(target: "sensor", "after drop");
    assert_eq!(count.load(Ordering::Relaxed), 4);
    mirui::core::log::clear_sinks();
}

#[test]
fn new_or_invalid_hello_cannot_deliver_buffered_records_from_a_previous_peer() {
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut live, mut app) = setup();
    hello(&mut live, &mut app, 1, PROTOCOL_VERSION, 300);
    mirui::error!("private to first client");
    hello(&mut live, &mut app, 2, PROTOCOL_VERSION, 64);
    live.poll(&mut app, 3);
    assert_eq!(live.link().writes, 0);
    mirui::warn!("queued");
    hello(&mut live, &mut app, 3, PROTOCOL_VERSION.wrapping_add(1), 64);
    mirui::warn!("incompatible");
    live.poll(&mut app, 4);
    assert_eq!(live.link().writes, 0);
    live.link_mut().busy = true;
    hello(&mut live, &mut app, 4, PROTOCOL_VERSION, 64);
    live.link_mut().busy = false;
    mirui::error!("welcome failed");
    live.poll(&mut app, 5);
    assert_eq!(live.link().writes, 0);
    hello(&mut live, &mut app, 4, PROTOCOL_VERSION, 64);
    mirui::info!(target: "ok", "fresh");
    live.poll(&mut app, 5);
    let (seq, record) = decode_message::<Log>(&live.link().frame).unwrap();
    assert_eq!((seq, record.msg), (4, "[ok] fresh"));
}

#[test]
fn burst_overflow_mtu_changes_and_failed_writes_are_bounded_and_allocation_free() {
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut live, mut app) = setup();
    hello(&mut live, &mut app, 17, PROTOCOL_VERSION, 64);
    let long = "你好🦀".repeat(100);
    let requests = tracking_allocator::tracked_allocations(|| {
        mirui::info!(target: "t", "{}", long);
        live.poll(&mut app, 1);
        let (_, record) = decode_message::<Log>(&live.link().frame).unwrap();
        assert!(record.msg.starts_with("[t] 你好🦀"));
        assert!((60..=64).contains(&live.link().frame.len()));
        live.link_mut().mtu = Some(43);
        mirui::warn!(target: "t", "{}", long);
        live.poll(&mut app, 2);
        assert!((39..=43).contains(&live.link().frame.len()));
        assert!(decode_message::<Log>(&live.link().frame).is_some());
        live.link_mut().mtu = None;
        live.link_mut().busy = true;
        mirui::warn!("busy");
        live.poll(&mut app, 3);
        assert_eq!(live.link().writes, 3);
        for i in 0..32 {
            mirui::info!(target: "burst", "{i:02} {long}");
        }
        live.poll(&mut app, 100);
        assert_eq!(live.link().writes, 3);
        live.link_mut().busy = false;
        for i in 0..4 {
            live.poll(&mut app, 1000 + i);
            assert_eq!(live.link().writes, 4 + i as usize);
        }
        let (_, record) = decode_message::<Log>(&live.link().frame).unwrap();
        assert!(record.msg.starts_with("[burst] 31 "));
        live.link_mut().busy = true;
        live.poll(&mut app, 1004);
        live.link_mut().busy = false;
        live.poll(&mut app, 1254);
        let (_, warning) = decode_message::<Log>(&live.link().frame).unwrap();
        assert_eq!(warning.level, Level::Warn as u8);
        assert!(warning.msg.contains("29"));
        live.poll(&mut app, 1255);
        assert_eq!(live.link().writes, 9);
    });
    assert_eq!(requests, 0);
}

#[test]
fn short_bursts_survive_a_busy_link_in_order_without_allocating() {
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut live, mut app) = setup();
    hello(&mut live, &mut app, 19, PROTOCOL_VERSION, 300);
    let requests = tracking_allocator::tracked_allocations(|| {
        live.link_mut().busy = true;
        for i in 0..9 {
            mirui::info!(target: "burst", "record {i}");
        }
        for ms in [0, 250, 500] {
            live.poll(&mut app, ms);
        }
        live.link_mut().busy = false;
        live.poll(&mut app, 749);
        assert_eq!(live.link().writes, 3);
        for i in 0..9 {
            live.poll(&mut app, 750 + i);
            let (seq, line) = decode_message::<Log>(&live.link().frame).unwrap();
            assert_eq!(seq, 19);
            assert_eq!(line.level, Level::Info as u8);
            assert_eq!(
                line.msg
                    .strip_prefix("[burst] record ")
                    .unwrap()
                    .parse::<u64>(),
                Ok(i)
            );
        }
        live.poll(&mut app, 1000);
        assert_eq!(live.link().writes, 12);
    });
    assert_eq!(requests, 0);
}

#[test]
fn concurrent_hosts_have_independent_queues_and_reuse_only_released_slots() {
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut first, mut a) = setup();
    let (mut second, mut b) = setup();
    hello(&mut first, &mut a, 1, PROTOCOL_VERSION, 300);
    hello(&mut second, &mut b, 2, PROTOCOL_VERSION, 300);
    mirui::info!(target: "source", "first");
    first.poll(&mut a, 1);
    assert_eq!(first.link().writes, 1);
    assert_eq!(second.link().writes, 0);
    drop(first);
    let (mut third, mut c) = setup();
    hello(&mut third, &mut c, 3, PROTOCOL_VERSION, 300);
    mirui::info!(target: "source", "second");
    second.poll(&mut b, 2);
    third.poll(&mut c, 2);
    let (seq, record) = decode_message::<Log>(&second.link().frame).unwrap();
    assert_eq!((seq, record.msg), (2, "[source] first"));
    let (seq, record) = decode_message::<Log>(&third.link().frame).unwrap();
    assert_eq!((seq, record.msg), (3, "[source] second"));
    third.poll(&mut c, 3);
    assert_eq!(third.link().writes, 1);
}

#[test]
fn active_upload_defers_logs_until_the_control_transaction_is_finished() {
    use mirui_live::wire::{ModuleAbort, ModuleBegin};
    let _lock = TEST.lock().unwrap_or_else(|e| e.into_inner());
    let (mut live, mut app) = setup();
    hello(&mut live, &mut app, 1, PROTOCOL_VERSION, 300);
    mirui::info!(target: "upload", "wait");
    let link = live.link_mut();
    link.request.resize(300, 0);
    let n = encode_message(
        2,
        &ModuleBegin {
            transfer: mirui_live::wire::TransferId {
                session: 1,
                number: 1,
            },
            total_len: 32,
            crc32: 0,
            token: "test",
        },
        &mut link.request,
    )
    .unwrap();
    link.request.truncate(n);
    assert!(live.tick(&mut app, 1_000_000).transfer_active);
    assert!(live.poll(&mut app, 2).transfer_active);
    assert_eq!(live.link().writes, 0);
    let link = live.link_mut();
    link.request.resize(300, 0);
    let n = encode_message(
        3,
        &ModuleAbort {
            transfer: mirui_live::wire::TransferId {
                session: 1,
                number: 1,
            },
        },
        &mut link.request,
    )
    .unwrap();
    link.request.truncate(n);
    assert!(!live.poll(&mut app, 3).transfer_active);
    let (_, result) = decode_message::<Log>(&live.link().frame).unwrap();
    assert_eq!(result.msg, "[upload] wait");
}
