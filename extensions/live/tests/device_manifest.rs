#![cfg(feature = "device")]

#[path = "../../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

use mirui::api::{Mirui, Mirx, NativeApi};
use mirui::app::{App, HeadlessFlush, SwRendererFactory};
use mirui::surface::framebuf::FramebufSurface;
use mirui_live::device::LiveHost;
use mirui_live::wire::{
    Ack, Caps, CapsManifest, Hello, LinkError, LiveLink, MANIFEST_VERSION, PROTOCOL_VERSION,
    QueryCaps, StatusCode, Welcome, WireMessage, crc32, decode_message, encode_message,
};
use mirvm::{VmRuntime, native_profile};

type TestApp = App<FramebufSurface<HeadlessFlush>>;

#[derive(Default)]
struct Link {
    request: Vec<u8>,
    response: Vec<u8>,
    busy: bool,
}

impl LiveLink for Link {
    type Error = ();

    fn max_frame_bytes(&self) -> usize {
        300
    }

    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        let n = self.request.len();
        if n == 0 {
            return Ok(None);
        }
        buf[..n].copy_from_slice(&self.request);
        self.request.clear();
        Ok(Some(&buf[..n]))
    }

    fn send_frame(&mut self, data: &[u8]) -> Result<(), LinkError<()>> {
        if core::mem::take(&mut self.busy) {
            return Err(LinkError::Transport(()));
        }
        assert!(self.response.is_empty());
        self.response.extend_from_slice(data);
        Ok(())
    }
}

fn request<'host, 'm>(
    host: &'host mut LiveHost<Link>,
    app: &mut TestApp,
    seq: u16,
    msg: impl WireMessage<'m>,
) -> &'host [u8] {
    let link = host.link_mut();
    link.response.clear();
    link.request.resize(300, 0);
    let n = encode_message(seq, &msg, &mut link.request).unwrap();
    link.request.truncate(n);
    let allocations = tracking_allocator::tracked_allocations(|| {
        let report = host.poll(app, 0);
        assert_eq!(report.frames_handled, 1);
    });
    assert_eq!(allocations, 0);
    &host.link().response
}

fn setup() -> (LiveHost<Link>, TestApp) {
    let mut app = App::headless(32, 32);
    let mut host = LiveHost::new(Link {
        response: Vec::with_capacity(300),
        ..Default::default()
    });
    host.attach_with_profile(
        &mut app,
        native_profile! {
            Mirui => ("mirui", 1, Mirui::BINDING.description.fingerprint, [0, 2, 5]),
        },
    );
    (host, app)
}

fn hello(host: &mut LiveHost<Link>, app: &mut TestApp, seq: u16, max_frame: u16) {
    let frame = request(
        host,
        app,
        seq,
        Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame,
            window_size: 1,
        },
    );
    let (received, w) = decode_message::<Welcome>(frame).unwrap();
    assert_eq!(received, seq);
    assert_eq!(w.max_frame, max_frame);
    assert!(w.caps.contains(Caps::NATIVE_MANIFEST));
}

fn query(hello_seq: u16) -> QueryCaps {
    QueryCaps {
        hello_seq,
        token: 0xffff_1234,
        offset: 0,
    }
}

#[test]
fn compact_calls_are_paged_from_the_live_registry_without_allocating() {
    let (mut host, mut app) = setup();
    hello(&mut host, &mut app, 10, 64);
    let mut query = query(10);
    let mut bytes = Vec::new();
    let mut digest = None;
    loop {
        let frame = request(&mut host, &mut app, 12, query);
        assert!(frame.len() <= 64);
        let (seq, page) = decode_message::<CapsManifest>(frame).unwrap();
        assert_eq!(
            (seq, page.offset, page.token),
            (12, query.offset, query.token)
        );
        assert_eq!(*digest.get_or_insert(page.crc32), page.crc32);
        bytes.extend_from_slice(page.data);
        query.offset = bytes.len() as u32;
        if query.offset == page.total {
            break;
        }
    }
    assert_eq!(digest, Some(crc32(&bytes)));
    assert!(bytes.len() > 64 - CapsManifest::HEADER);
    assert_eq!(&bytes[..4], &[MANIFEST_VERSION, 2, 2, 0]);
    assert_eq!(&bytes[4..10], &[4, 0, b'l', b'a', b'n', b'g']);
    let ui = bytes.windows(5).position(|name| name == b"mirui").unwrap();
    assert_eq!(
        &bytes[ui + 9..ui + 17],
        &Mirui::BINDING.description.fingerprint.to_le_bytes()
    );
    assert_eq!(&bytes[ui + 17..ui + 22], &[1, 3, 0, 0, 0]);
    assert_eq!(&bytes[ui + 26..ui + 32], &[0, 0, 2, 0, 5, 0]);
    let frame = request(&mut host, &mut app, 13, query);
    assert_eq!(
        decode_message::<Ack>(frame).unwrap().1.status,
        StatusCode::OutOfOrder
    );

    app.factory = SwRendererFactory::affine();
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .registry
        .register_native::<Mirx>()
        .unwrap();
    hello(&mut host, &mut app, 20, 300);
    query.hello_seq = 20;
    query.offset = 0;
    let frame = request(&mut host, &mut app, 30, query);
    let (_, page) = decode_message::<CapsManifest>(frame).unwrap();
    assert_ne!(Some(page.crc32), digest);
    assert_eq!(&page.data[..4], &[MANIFEST_VERSION, 1, 3, 0]);
    assert!(page.data.windows(4).any(|name| name == b"mirx"));
}

#[test]
fn stale_sessions_are_rejected_and_busy_pages_can_be_retried() {
    let (mut host, mut app) = setup();
    let q = query(17);
    let ack = |frame: &[u8]| decode_message::<Ack>(frame).unwrap().1.status;
    assert_eq!(
        ack(request(&mut host, &mut app, 7, q)),
        StatusCode::Unsupported
    );
    hello(&mut host, &mut app, 17, 244);
    host.link_mut().busy = true;
    assert_eq!(ack(request(&mut host, &mut app, 8, q)), StatusCode::Busy);
    let first = request(&mut host, &mut app, 9, q).to_vec();
    assert_eq!(request(&mut host, &mut app, 9, q), first);
    let (_, page) = decode_message::<CapsManifest>(&first).unwrap();
    assert_eq!(page.total as usize, page.data.len());
    assert_eq!(page.crc32, crc32(page.data));
    hello(&mut host, &mut app, 18, 244);
    assert_eq!(
        ack(request(&mut host, &mut app, 11, q)),
        StatusCode::OutOfOrder
    );
}
