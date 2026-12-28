use crate::support::{TestApp, encode_into};
use mirui_test_support::alloc_track as tracking_allocator;

use mirui::api::{Mirui, Mirx, NativeApi};
use mirui::app::{App, SwRendererFactory};
use mirui_live::device::LiveHost;
use mirui_live::wire::{
    API_FLAG_HAS_DESC, Ack, ApiDescPage, Caps, CapsManifest, Hello, LayoutSnapshot, LinkError,
    LiveLink, MANIFEST_VERSION, PROTOCOL_VERSION, QueryApiDesc, QueryCaps, QueryLayout, StatusCode,
    Welcome, WireMessage, crc32, decode_message,
};
use mirvm::{VmRuntime, native_profile};

#[derive(Default)]
struct Link {
    request: Vec<u8>,
    response: Vec<u8>,
    busy: bool,
    draw_warnings: usize,
    stall_at: Option<usize>,
    pages: Vec<(u16, usize, usize)>,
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
        // A frame can produce a renderer status and an independent log record.
        if let Some((_, log)) = decode_message::<mirui_live::wire::Log>(data) {
            if log.msg.contains("dirty frame render failed") {
                assert_eq!(log.level, mirui::core::log::Level::Warn as u8);
                self.draw_warnings += 1;
            }
            return Ok(());
        }
        if data[0] == LayoutSnapshot::ID {
            let (seq, page) = decode_message::<LayoutSnapshot>(data).unwrap();
            assert_eq!(seq, 51);
            self.pages
                .push((page.chunk_offset, page.nodes.len(), data.len()));
            if self.stall_at == Some(self.pages.len()) {
                return Err(LinkError::IncompleteWrite);
            }
            return Ok(());
        }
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
    encode_into(seq, msg, &mut link.request, 300);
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

fn with_layout() -> (LiveHost<Link>, TestApp) {
    use mirui::types::Dimension;
    use mirui::ui::{Style, layout::LayoutStyle};

    let (host, mut app) = setup();
    let root = app.spawn_root().id();
    app.compose(root, |tree| {
        for _ in 0..13 {
            tree.spawn((Style {
                layout: LayoutStyle {
                    width: Dimension::px(1),
                    height: Dimension::px(1),
                    ..Default::default()
                },
                ..Default::default()
            },));
        }
    });
    app.step();
    app.render().unwrap();
    (host, app)
}

fn fetch_layout(host: &mut LiveHost<Link>, app: &mut TestApp) {
    let link = host.link_mut();
    link.pages.clear();
    link.response.clear();
    encode_into(51, QueryLayout, &mut link.request, 300);
    assert_eq!(host.poll(app, 0).frames_handled, 1);
}

#[test]
fn layouts_use_the_current_handshake_including_exact_fit_and_larger_renegotiation() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut host, mut app) = with_layout();
    for (limit, nodes) in [(64, 2), (75, 3), (244, 11), (300, 12)] {
        hello(&mut host, &mut app, 50, limit);
        fetch_layout(&mut host, &mut app);
        assert!(host.link().response.is_empty());
        let mut next = 0;
        for &(offset, count, bytes) in &host.link().pages {
            assert_eq!(usize::from(offset), next);
            assert_eq!(count, nodes.min(13 - next));
            assert!(bytes <= usize::from(limit));
            next += count;
        }
        assert_eq!(next, 13);
    }
}

#[test]
fn layout_backpressure_stops_at_the_first_lost_page_and_reports_busy() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut host, mut app) = with_layout();
    hello(&mut host, &mut app, 50, 64);
    host.link_mut().stall_at = Some(2);
    fetch_layout(&mut host, &mut app);
    assert_eq!(host.link().pages.len(), 2);
    let (seq, ack) = decode_message::<Ack>(&host.link().response).unwrap();
    assert_eq!(
        (seq, ack.req_seq, ack.req_type, ack.status),
        (51, 51, QueryLayout::ID, StatusCode::Busy)
    );
    host.link_mut().stall_at = None;
    fetch_layout(&mut host, &mut app);
    assert_eq!(host.link().pages.len(), 7);
    assert_eq!(host.link().pages[0].0, 0);
}

#[test]
fn empty_layout_still_completes_with_one_header() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut host, mut app) = setup();
    hello(&mut host, &mut app, 50, 64);
    fetch_layout(&mut host, &mut app);
    assert_eq!(host.link().pages, [(0, 0, 12)]);
}

#[test]
fn compact_calls_are_paged_from_the_live_registry_without_allocating() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
    assert_eq!(bytes[ui + 17], 0);
    assert_eq!(&bytes[ui + 18..ui + 23], &[1, 3, 0, 0, 0]);
    assert_eq!(&bytes[ui + 27..ui + 33], &[0, 0, 2, 0, 5, 0]);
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
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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

#[test]
fn live_frames_report_renderer_failure_and_recovery_only_when_the_result_changes() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use mirui::render::{RenderError, RenderFeature};
    use mirui::types::Transform3D;
    use mirui::ui::widgets::WidgetTransform3D;

    let (mut host, mut app) = setup();
    app.factory = SwRendererFactory::affine();
    let root = app.spawn_root().id();
    let transform = |angle| {
        WidgetTransform3D(Transform3D::rotate_y_perspective(
            mirui::types::Fixed::from_int(angle),
            120.into(),
        ))
    };
    hello(&mut host, &mut app, 18, 64);
    host.link_mut().response.clear();
    let expected = RenderError::Unsupported(RenderFeature::ProjectiveGeometry);
    app.world.insert(root, transform(10));
    assert_eq!(app.render(), Err(expected));
    app.world.insert(root, transform(12));
    let tick = |host: &mut LiveHost<Link>, app: &mut TestApp, ms| {
        host.link_mut().response.clear();
        host.tick(app, ms * 1_000_000_u64).step
    };
    let status = |host: &LiveHost<Link>| {
        let (session, msg) =
            decode_message::<mirui_live::wire::RenderStatus>(&host.link().response).unwrap();
        (session, msg.error.to_owned())
    };

    assert_eq!(tick(&mut host, &mut app, 20), Some(Err(expected)));
    assert_eq!(status(&host), (18, format!("{expected:?}")));
    app.world.insert(root, transform(15));
    assert_eq!(tick(&mut host, &mut app, 40), Some(Err(expected)));
    assert!(host.link().response.is_empty());

    assert!(host.link().draw_warnings > 0);
    hello(&mut host, &mut app, 19, 64);
    host.link_mut().busy = true;
    tick(&mut host, &mut app, 41);
    assert!(host.link().response.is_empty());
    let count = tracking_allocator::tracked_allocations(|| {
        assert_eq!(tick(&mut host, &mut app, 42), None);
    });
    assert_eq!(count, 0);
    assert_eq!(status(&host), (19, format!("{expected:?}")));

    app.world
        .insert(root, WidgetTransform3D(Transform3D::IDENTITY));
    assert_eq!(
        tick(&mut host, &mut app, 60),
        Some(Ok(mirui::app::StepOutcome::Presented))
    );
    assert_eq!(status(&host), (19, String::new()));
    assert_eq!(
        tick(&mut host, &mut app, 80),
        Some(Ok(mirui::app::StepOutcome::Idle))
    );
    assert!(host.link().response.is_empty());
    app.request_redraw();
    assert_eq!(
        tick(&mut host, &mut app, 100),
        Some(Ok(mirui::app::StepOutcome::Presented))
    );
    assert!(host.link().response.is_empty());

    assert_eq!(
        tick(&mut host, &mut app, 1000),
        Some(Ok(mirui::app::StepOutcome::Idle))
    );
    let (_, telemetry) =
        decode_message::<mirui_live::wire::Telemetry>(&host.link().response).unwrap();
    assert_eq!(telemetry.fps_x10, 20);
}

#[test]
fn a_device_without_a_script_runtime_reports_the_draw_error_too() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use mirui::types::Transform3D;
    use mirui::ui::widgets::WidgetTransform3D;
    use mirui_live::wire::RenderStatus;

    let mut app = App::headless(32, 32);
    app.factory = SwRendererFactory::affine();
    let root = app.spawn_root().id();
    app.world.insert(
        root,
        WidgetTransform3D(Transform3D::rotate_y_perspective(10.into(), 120.into())),
    );
    let mut host = LiveHost::new(Link {
        response: Vec::with_capacity(300),
        ..Default::default()
    });
    let response = request(
        &mut host,
        &mut app,
        23,
        Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame: 64,
            window_size: 1,
        },
    );
    let (_, welcome) = decode_message::<Welcome>(response).unwrap();
    assert!(!welcome.caps.contains(Caps::NATIVE_MANIFEST));
    host.link_mut().response.clear();
    let error = host.tick(&mut app, 20_000_000).step.unwrap().unwrap_err();
    let (seq, status) = decode_message::<RenderStatus>(&host.link().response).unwrap();
    assert_eq!(seq, 23);
    assert_eq!(status.error, format!("{error:?}"));
}

#[test]
fn exported_api_description_streams_zero_alloc_and_sets_has_desc_flag() {
    let _lock = crate::LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::headless(32, 32);
    let mut host = LiveHost::new(Link {
        response: Vec::with_capacity(300),
        ..Default::default()
    })
    .export_api::<Mirx>();
    let vm = host.attach_with_profile(
        &mut app,
        native_profile! {
            Mirui => ("mirui", 1, Mirui::BINDING.description.fingerprint, [0, 2, 5]),
        },
    );
    vm.registry.register_native::<Mirx>().unwrap();

    // Negotiate a tiny 64-byte frame so streaming spans many pages with 0 heap allocations.
    hello(&mut host, &mut app, 41, 64);

    // 1. Verify DeviceManifest sets API_FLAG_HAS_DESC only on exported `mirx`, never `mirui` or `lang`.
    let mut q_caps = query(41);
    let mut manifest_bytes = Vec::new();
    loop {
        let frame = request(&mut host, &mut app, 42, q_caps);
        let (_, page) = decode_message::<CapsManifest>(frame).unwrap();
        manifest_bytes.extend_from_slice(page.data);
        q_caps.offset = manifest_bytes.len() as u32;
        if q_caps.offset == page.total {
            break;
        }
    }
    let manifest = mirui_live::manifest::DeviceManifest::decode(&manifest_bytes).unwrap();
    let lang = manifest
        .apis
        .iter()
        .find(|a| a.namespace == "lang")
        .unwrap();
    let mirui_api = manifest
        .apis
        .iter()
        .find(|a| a.namespace == "mirui")
        .unwrap();
    let mirx_api = manifest
        .apis
        .iter()
        .find(|a| a.namespace == "mirx")
        .unwrap();
    assert_eq!(lang.flags, 0);
    assert!(!mirui_api.has_desc());
    assert_eq!(mirx_api.flags, API_FLAG_HAS_DESC);
    assert!(mirx_api.has_desc());

    // 2. Non-exported namespace returns NotFound; stale hello_seq returns OutOfOrder.
    let not_found = request(
        &mut host,
        &mut app,
        43,
        QueryApiDesc {
            hello_seq: 41,
            token: 1,
            offset: 0,
            namespace: "mirui",
        },
    );
    assert_eq!(
        decode_message::<Ack>(not_found).unwrap().1.status,
        StatusCode::NotFound
    );
    let stale = request(
        &mut host,
        &mut app,
        44,
        QueryApiDesc {
            hello_seq: 40,
            token: 1,
            offset: 0,
            namespace: "mirx",
        },
    );
    assert_eq!(
        decode_message::<Ack>(stale).unwrap().1.status,
        StatusCode::OutOfOrder
    );

    // 3. Stream all pages of `mirx` via QueryApiDesc with 0 allocations per frame!
    let mut desc_bytes = Vec::new();
    let mut expected_crc = None;
    let mut offset = 0u32;
    let mut page_count = 0usize;
    loop {
        let frame = request(
            &mut host,
            &mut app,
            45,
            QueryApiDesc {
                hello_seq: 41,
                token: 0x00ab_cdef,
                offset,
                namespace: "mirx",
            },
        );
        assert!(frame.len() <= 64);
        let (seq, page) = decode_message::<ApiDescPage>(frame).unwrap();
        assert_eq!((seq, page.token, page.offset), (45, 0x00ab_cdef, offset));
        assert_eq!(*expected_crc.get_or_insert(page.crc32), page.crc32);
        desc_bytes.extend_from_slice(page.data);
        offset = desc_bytes.len() as u32;
        page_count += 1;
        if offset == page.total {
            break;
        }
    }
    assert!(page_count > 1);
    assert_eq!(expected_crc, Some(crc32(&desc_bytes)));
    assert_eq!(
        desc_bytes,
        mirui::api::wire::encode(Mirx::BINDING.description)
    );
    let decoded =
        mirui::api::wire::decode_checked(&desc_bytes, mirui::api::wire::DecodeLimits::EXTENSION)
            .unwrap();
    assert_eq!(decoded.namespace, "mirx");
    assert_eq!(decoded.fingerprint, Mirx::BINDING.description.fingerprint);

    // Offset at EOF returns OutOfOrder.
    let eof = request(
        &mut host,
        &mut app,
        46,
        QueryApiDesc {
            hello_seq: 41,
            token: 0x00ab_cdef,
            offset,
            namespace: "mirx",
        },
    );
    assert_eq!(
        decode_message::<Ack>(eof).unwrap().1.status,
        StatusCode::OutOfOrder
    );
}
