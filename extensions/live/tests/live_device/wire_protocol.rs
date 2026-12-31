use mirui_live::wire::{
    Ack, ByteStream, Caps, CobsLink, CobsStreamDecoder, DEFAULT_MAX_ENCODED_FRAME,
    DEFAULT_MAX_FRAME, DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, DevicePointer, Hello,
    LayoutSnapshot, LiveLink, Log, ModelDelta, ModuleAbort, ModuleBegin, ModuleChunk, ModuleCommit,
    ModuleStatus, PROTOCOL_VERSION, PacketLink, PacketStream, PinModule, Ping, Pointer,
    PointerEventKind, Pong, QueryLayout, QueryModels, ResetColorTokens, SelectPreview,
    SetColorToken, SetLocale, SetModelField, SetPlayback, SetPowerLevel, SetTheme, SetXray,
    StatusCode, Telemetry, Welcome, WireMessage, WireVal, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED,
    XrayBox, XrayFrame, XrayRect, XrayState, crc16, crc32, crc32c, decode_cobs_crc16,
    decode_message, encode_cobs_crc16, encode_layout_snapshot, encode_message,
};

fn assert_roundtrip<'a, M>(seq: u16, msg: M, buf: &'a mut [u8])
where
    M: WireMessage<'a> + PartialEq + core::fmt::Debug,
{
    let n = encode_message(seq, &msg, buf).expect("encode");
    let (dec_seq, dec_msg) = decode_message::<M>(&buf[..n]).expect("decode");
    assert_eq!(dec_seq, seq);
    assert_eq!(dec_msg, msg);
}

#[test]
fn cobs_canonical_boundaries_and_zeros() {
    let mut enc = [0u8; 400];
    let mut dec = [0u8; 400];

    let n = encode_cobs_crc16(&[], &mut enc).expect("empty");
    assert_eq!(enc[n - 1], 0);
    assert!(enc[..n - 1].iter().all(|&b| b != 0));
    assert_eq!(decode_cobs_crc16(&enc[..n - 1], &mut dec), Some(&[][..]));

    let mixed = [0x00, 0x11, 0x22, 0x00, 0x00, 0xFF, 0x00];
    let n = encode_cobs_crc16(&mixed, &mut enc).expect("mixed");
    assert_eq!(enc[n - 1], 0);
    assert!(enc[..n - 1].iter().all(|&b| b != 0));
    assert_eq!(decode_cobs_crc16(&enc[..n - 1], &mut dec), Some(&mixed[..]));

    let mut payload252 = [0x5Au8; 252];
    for candidate in 1u8..=255 {
        payload252.fill(candidate);
        let c = crc16(&payload252).to_le_bytes();
        if c[0] != 0 && c[1] != 0 {
            break;
        }
    }
    let n = encode_cobs_crc16(&payload252, &mut enc).expect("252");
    assert_eq!(n, 256);
    assert_eq!(enc[0], 0xFF);
    assert_eq!(enc[255], 0x00);
    assert_eq!(
        decode_cobs_crc16(&enc[..n - 1], &mut dec),
        Some(&payload252[..])
    );

    let payload260 = [0xA5u8; 260];
    let n = encode_cobs_crc16(&payload260, &mut enc).expect("260");
    assert_eq!(
        decode_cobs_crc16(&enc[..n - 1], &mut dec),
        Some(&payload260[..])
    );
}

#[test]
fn cobs_stream_decoder_discards_overflow_cleanly() {
    let mut decoder = CobsStreamDecoder::<32>::new();
    let mut out = [0u8; 32];

    for _ in 0..100 {
        assert!(decoder.push_byte(0xAA, &mut out).is_none());
    }
    assert!(decoder.push_byte(0x00, &mut out).is_none());

    let mut enc = [0u8; 32];
    let n = encode_cobs_crc16(b"mirui", &mut enc).unwrap();
    let mut got = None;
    for &b in &enc[..n] {
        if let Some(frame) = decoder.push_byte(b, &mut out) {
            got = Some(frame.to_vec());
        }
    }
    assert_eq!(got.as_deref(), Some(&b"mirui"[..]));
}

#[test]
fn crc_vectors_match_standard() {
    assert_eq!(crc16(b"123456789"), 0x29B1);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
}

#[test]
fn all_domain_wire_messages_roundtrip() {
    let mut buf = [0u8; DEFAULT_MAX_FRAME];

    assert_roundtrip(
        1,
        Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame: 300,
            window_size: 4,
        },
        &mut buf,
    );
    assert_roundtrip(2, Ping { timestamp_ms: 999 }, &mut buf);
    assert_roundtrip(
        3,
        ModuleBegin {
            transfer: mirui_live::wire::TransferId {
                session: 15,
                number: 2,
            },
            total_len: 4096,
            crc32: 0xDEAD_BEEF,
            token: "playground",
        },
        &mut buf,
    );
    assert_roundtrip(
        4,
        ModuleChunk {
            transfer: mirui_live::wire::TransferId {
                session: 15,
                number: 2,
            },
            offset: 224,
            data: &[1, 2, 3, 4],
        },
        &mut buf,
    );
    assert_roundtrip(
        5,
        ModuleCommit {
            transfer: mirui_live::wire::TransferId {
                session: 15,
                number: 2,
            },
            preview_idx: 2,
            dark: true,
            theme: "studio",
        },
        &mut buf,
    );
    assert_roundtrip(
        6,
        ModuleAbort {
            transfer: mirui_live::wire::TransferId {
                session: 15,
                number: 2,
            },
        },
        &mut buf,
    );
    assert_roundtrip(
        7,
        SelectPreview {
            session: 15,
            index: 300,
        },
        &mut buf,
    );
    assert_roundtrip(
        8,
        SetTheme {
            dark: false,
            theme: "nord",
        },
        &mut buf,
    );
    assert_roundtrip(
        9,
        SetColorToken {
            name: "Primary",
            rgba: [0x11, 0x22, 0x33, 0xFF],
        },
        &mut buf,
    );
    assert_roundtrip(10, ResetColorTokens, &mut buf);
    assert_roundtrip(11, SetLocale { tag: "zh-CN" }, &mut buf);

    let mut xray = XrayState::empty();
    xray.flags = XRAY_FLAG_ENABLED | XRAY_FLAG_ALL_BOXES;
    xray.selected = XrayRect {
        x: 4,
        y: 8,
        w: 64,
        h: 32,
    };
    xray.pad = [2, 4, 2, 4];
    xray.box_count = 1;
    xray.boxes[0] = XrayBox {
        rect: XrayRect {
            x: 10,
            y: 12,
            w: 40,
            h: 16,
        },
        kind: 2,
    };
    assert_roundtrip(12, SetXray(XrayFrame::from_state(&xray)), &mut buf);

    assert_roundtrip(
        13,
        Pointer {
            kind: PointerEventKind::Down,
            x: 42,
            y: 84,
        },
        &mut buf,
    );
    assert_roundtrip(
        14,
        SetModelField {
            slot: 1,
            field_idx: 3,
            value: WireVal::FixedBits(640),
        },
        &mut buf,
    );
    assert_roundtrip(
        15,
        SetPlayback {
            paused: true,
            time_scale_x100: 150,
        },
        &mut buf,
    );
    assert_roundtrip(16, QueryLayout, &mut buf);
    assert_roundtrip(17, QueryModels, &mut buf);
    assert_roundtrip(171, SetPowerLevel { level: 0 }, &mut buf);
    assert_roundtrip(172, SetPowerLevel { level: 2 }, &mut buf);
    assert_roundtrip(173, SetPowerLevel { level: 4 }, &mut buf);
    assert_roundtrip(174, PinModule { pin: true }, &mut buf);
    assert_roundtrip(175, PinModule { pin: false }, &mut buf);
    assert_roundtrip(
        176,
        mirui_live::wire::ModuleDeltaBegin {
            transfer: mirui_live::wire::TransferId {
                session: 4,
                number: 9,
            },
            base_len: 150_000,
            base_crc32: 0x1122_3344,
            target_len: 150_128,
            target_crc32: 0x5566_7788,
            patch_len: 420,
            patch_crc32: 0x99AA_BBCC,
            token: "delta_demo",
        },
        &mut buf,
    );
    assert_roundtrip(
        177,
        mirui_live::wire::QueryActiveChunks { start_index: 3 },
        &mut buf,
    );
    {
        let digests = [
            mirui_live::wire::ActiveChunkDigest {
                chunk_type: 0x0010,
                offset: 92,
                size: 1024,
                crc32: 0xAABB_CCDD,
            },
            mirui_live::wire::ActiveChunkDigest {
                chunk_type: 0x0002,
                offset: 1116,
                size: 40960,
                crc32: 0x1357_2468,
            },
        ];
        let n = mirui_live::wire::encode_active_chunks_page(
            178,
            42_076,
            0xCAFE_BABE,
            2,
            0,
            &digests,
            &mut buf,
        )
        .unwrap();
        let (seq, page) = decode_message::<mirui_live::wire::ActiveChunksPage>(&buf[..n]).unwrap();
        assert_eq!(seq, 178);
        assert_eq!(page.base_len, 42_076);
        assert_eq!(page.base_crc32, 0xCAFE_BABE);
        assert_eq!(page.total_chunks, 2);
        assert_eq!(page.start_index, 0);
        assert_eq!(page.chunks.iter().collect::<Vec<_>>(), digests);
    }

    assert_roundtrip(
        18,
        Welcome {
            session: 15,
            proto_version: PROTOCOL_VERSION,
            viewport_w: 128,
            viewport_h: 128,
            max_frame: 300,
            max_chunk: 224,
            max_module_bytes: 24 * 1024,
            window_size: 4,
            caps: Caps::HOT_RELOAD
                .union(Caps::MODEL_MIRROR)
                .union(Caps::LAYOUT_MIRROR),
            free_heap: 80_000,
            device_name: "ESP32-C3",
            scale_q8: 256,
            color_format: mirui_live::wire::WireColorFormat::Rgb565Swapped,
            rotation: 0,
            safe_insets: [0, 0, 0, 0],
            screen_radius: 0,
            screen_insets: [0, 0, 0, 0],
            shell: None,
            active_mirx_len: 0,
            active_mirx_crc32: 0,
            runtime_mode: mirui_live::wire::RuntimeMode::Mrvm,
            fw_version: "0.65.0",
            fw_build: "dev",
        },
        &mut buf,
    );
    assert_roundtrip(
        181,
        Welcome {
            session: 42,
            proto_version: PROTOCOL_VERSION,
            viewport_w: 240,
            viewport_h: 240,
            max_frame: 300,
            max_chunk: 224,
            max_module_bytes: 256 * 1024,
            window_size: 8,
            caps: Caps::HOT_RELOAD
                .union(Caps::MODEL_MIRROR)
                .union(Caps::DELTA_TRANSFER),
            free_heap: 2_000_000,
            device_name: "HiDPI Square DevKit",
            scale_q8: 512,
            color_format: mirui_live::wire::WireColorFormat::Rgb565,
            rotation: 1,
            safe_insets: [10, 10, 10, 10],
            screen_radius: 36,
            screen_insets: [1, 1, 1, 1],
            shell: Some(mirui_live::wire::DeviceShell {
                kind: mirui_live::wire::ShellKind::Parametric,
                bezel_insets: [14, 14, 14, 14],
                housing_radius: 48,
                ring_width: 6,
                housing_rgba: [232, 228, 216, 255],
                accent_rgba: [48, 52, 60, 255],
                fittings: mirui_live::wire::ShellFittings::USB_BOTTOM
                    .union(mirui_live::wire::ShellFittings::SIDE_BUTTON_RIGHT),
            }),
            active_mirx_len: 168_420,
            active_mirx_crc32: 0xDEAD_BEEF,
            runtime_mode: mirui_live::wire::RuntimeMode::Aot,
            fw_version: "0.65.0",
            fw_build: "g1d286b5-release",
        },
        &mut buf,
    );
    assert_roundtrip(
        19,
        Pong {
            timestamp_ms: 55,
            viewport_w: 128,
            viewport_h: 128,
            free_heap: 60_000,
            fps_x10: 598,
            reloads: 3,
            xray_on: true,
        },
        &mut buf,
    );
    assert_roundtrip(
        20,
        Ack {
            transfer: Default::default(),
            req_seq: 7,
            req_type: ModuleChunk::ID,
            status: StatusCode::Ok,
            arg: 448,
        },
        &mut buf,
    );
    assert_roundtrip(
        21,
        ModuleStatus {
            transfer: mirui_live::wire::TransferId {
                session: 15,
                number: 2,
            },
            ok: true,
            load_ms: 14,
            free_heap: 64_000,
            preview_count: 2,
            msg: "playground::main",
        },
        &mut buf,
    );
    assert_roundtrip(
        22,
        Telemetry {
            free_heap: 64_000,
            fps_x10: 600,
            reloads: 2,
            last_frame_us: 4200,
            mirx_bytes: 3200,
            xray_on: false,
        },
        &mut buf,
    );
    assert_roundtrip(
        23,
        Log {
            level: 1,
            msg: "ready",
        },
        &mut buf,
    );
    assert_roundtrip(
        24,
        ModelDelta {
            slot: 0,
            field_idx: 2,
            value: WireVal::Bool(true),
        },
        &mut buf,
    );
    assert_roundtrip(
        25,
        DevicePointer {
            kind: PointerEventKind::Up,
            x: 12,
            y: 34,
        },
        &mut buf,
    );

    // Paginated LayoutSnapshot roundtrip
    let nodes = [
        DeviceLayoutNode {
            entity_id: 7,
            parent_id: 1,
            rect: XrayRect {
                x: 0,
                y: 0,
                w: 128,
                h: 128,
            },
            pad: [4, 4, 4, 4],
            kind: 0,
        },
        DeviceLayoutNode {
            entity_id: 8,
            parent_id: 7,
            rect: XrayRect {
                x: 8,
                y: 12,
                w: 96,
                h: 20,
            },
            pad: [0, 0, 0, 0],
            kind: 1,
        },
    ];
    let n = encode_layout_snapshot(42, 128, 128, 2, 0, &nodes, &mut buf).expect("encode layout");
    assert_eq!(n, 12 + 2 * DEVICE_LAYOUT_NODE_BYTES);
    let (seq, snap) = decode_message::<LayoutSnapshot<'_>>(&buf[..n]).expect("decode layout");
    assert_eq!(seq, 42);
    assert_eq!(
        (
            snap.viewport_w,
            snap.viewport_h,
            snap.total_nodes,
            snap.chunk_offset
        ),
        (128, 128, 2, 0)
    );
    assert_eq!(snap.nodes.iter().collect::<Vec<_>>(), nodes);
}

struct LoopbackPacket {
    queue: std::collections::VecDeque<Vec<u8>>,
    mtu: usize,
}

impl PacketStream for LoopbackPacket {
    type Error = ();

    fn recv_packet(&mut self, buf: &mut [u8]) -> Result<Option<usize>, ()> {
        let Some(pkt) = self.queue.pop_front() else {
            return Ok(None);
        };
        buf[..pkt.len()].copy_from_slice(&pkt);
        Ok(Some(pkt.len()))
    }

    fn send_packet(&mut self, packet: &[u8]) -> Result<(), ()> {
        self.queue.push_back(packet.to_vec());
        Ok(())
    }

    fn mtu(&self) -> usize {
        self.mtu
    }
}

#[test]
fn packet_link_for_ble_or_udp_verifies_crc() {
    let mut link = PacketLink::<LoopbackPacket, 256>::new(LoopbackPacket {
        queue: std::collections::VecDeque::new(),
        mtu: 244,
    });
    assert_eq!(link.max_frame_bytes(), 242);

    link.send_frame(b"hello-ble").expect("send");
    let mut rx = [0u8; 256];
    assert_eq!(link.poll_frame(&mut rx).unwrap(), Some(&b"hello-ble"[..]));

    link.send_frame(b"hello-ble").expect("send");
    link.inner_mut().queue.front_mut().unwrap()[2] ^= 0xFF;
    assert_eq!(link.poll_frame(&mut rx).unwrap(), None);
}

struct LoopbackBytes(std::collections::VecDeque<u8>);

impl ByteStream for LoopbackBytes {
    type Error = ();

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> Result<usize, ()> {
        let mut n = 0;
        while n < buf.len() {
            let Some(b) = self.0.pop_front() else {
                break;
            };
            buf[n] = b;
            n += 1;
        }
        Ok(n)
    }

    fn write_nonblocking(&mut self, data: &[u8]) -> Result<usize, ()> {
        self.0.extend(data);
        Ok(data.len())
    }
}

#[test]
fn cobs_link_decodes_a_full_manifest_page_in_the_advertised_buffer() {
    use mirui_live::wire::CapsManifest;

    let mut link = CobsLink::<_, DEFAULT_MAX_ENCODED_FRAME>::new(LoopbackBytes(Default::default()));
    let limit = link.max_frame_bytes();
    let data = vec![0x71; limit - CapsManifest::HEADER];
    let page = CapsManifest {
        token: 42,
        offset: 0,
        total: 445,
        crc32: 0x191f2ab7,
        data: &data,
    };
    let mut frame = vec![0; limit];
    assert_eq!(encode_message(8, &page, &mut frame), Some(limit));
    link.send_frame(&frame).unwrap();
    let mut rx = vec![0; limit];
    assert_eq!(link.poll_frame(&mut rx).unwrap(), Some(frame.as_slice()));
}

#[test]
fn cobs_crc_trailer_does_not_consume_frame_capacity() {
    let mut enc = [0; DEFAULT_MAX_ENCODED_FRAME];
    let mut out = [0; DEFAULT_MAX_FRAME];
    for value in [0, 1, 0xff] {
        let source = [value; DEFAULT_MAX_FRAME];
        for n in 0..=DEFAULT_MAX_FRAME {
            let payload = &source[..n];
            let len = encode_cobs_crc16(payload, &mut enc).unwrap();
            let packet = &enc[..len - 1];
            assert_eq!(decode_cobs_crc16(packet, &mut out[..n]), Some(payload));
            if n > 0 {
                assert!(decode_cobs_crc16(packet, &mut out[..n - 1]).is_none());
            }
        }
    }
    for packet in [
        &[0][..],
        &[2, 0, 1],
        &[5, 1, 2, 3],
        &[1, 2, 0xff],
        &[1, 1, 1],
    ] {
        assert!(decode_cobs_crc16(packet, &mut out).is_none());
    }
}

#[test]
fn cobs_link_ignores_spi_zero_idle_padding() {
    let mut link = CobsLink::<LoopbackBytes, DEFAULT_MAX_ENCODED_FRAME>::new(LoopbackBytes(
        std::collections::VecDeque::new(),
    ));
    link.inner_mut().0.extend([0x00, 0x00, 0x00]);
    link.send_frame(b"spi-ok").unwrap();
    link.inner_mut().0.extend([0x00, 0x00]);

    let mut rx = [0u8; DEFAULT_MAX_FRAME];
    assert_eq!(link.poll_frame(&mut rx).unwrap(), Some(&b"spi-ok"[..]));
    assert_eq!(link.poll_frame(&mut rx).unwrap(), None);
}

#[test]
fn capability_pages_preserve_tokens_and_reject_invalid_ranges() {
    use mirui_live::wire::{CapsManifest, MAX_MANIFEST_BYTES, QueryCaps};
    let mut buf = [0; 24];
    let query = QueryCaps {
        hello_seq: 0x1234,
        token: 0xfff0a010,
        offset: 2,
    };
    let n = encode_message(0xabcd, &query, &mut buf).unwrap();
    assert_eq!(
        &buf[..n],
        &[
            0x12, 0xcd, 0xab, 0x34, 0x12, 0x10, 0xa0, 0xf0, 0xff, 2, 0, 0, 0
        ]
    );
    assert_eq!(
        decode_message::<QueryCaps>(&buf[..n]),
        Some((0xabcd, query))
    );
    assert!(decode_message::<QueryCaps>(&buf[..n + 1]).is_none());
    assert!(decode_message::<QueryCaps>(&buf[..n - 1]).is_none());
    let page = CapsManifest {
        token: query.token,
        offset: 2,
        total: 5,
        crc32: 0xdebaf123,
        data: &[5, 6, 7],
    };
    let n = encode_message(7, &page, &mut buf).unwrap();
    assert_eq!(n, CapsManifest::HEADER + 3);
    assert_eq!(
        &buf[..n],
        &[
            0x8a, 7, 0, 0x10, 0xa0, 0xf0, 0xff, 2, 0, 0, 0, 5, 0, 0, 0, 0x23, 0xf1, 0xba, 0xde, 5,
            6, 7
        ]
    );
    assert_eq!(decode_message::<CapsManifest>(&buf[..n]), Some((7, page)));
    for bad in [
        CapsManifest { data: &[], ..page },
        CapsManifest {
            offset: u32::MAX,
            ..page
        },
        CapsManifest {
            total: MAX_MANIFEST_BYTES + 1,
            ..page
        },
        CapsManifest { total: 4, ..page },
    ] {
        assert!(encode_message(7, &bad, &mut buf).is_none());
    }
    assert!(encode_message(7, &page, &mut buf[..n - 1]).is_none());
    encode_message(7, &page, &mut buf).unwrap();
    assert!(decode_message::<CapsManifest>(&buf[..CapsManifest::HEADER]).is_none());
    assert!(decode_message::<CapsManifest>(&buf[..n + 1]).is_none());
    buf[7..11].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_message::<CapsManifest>(&buf[..n]).is_none());

    use mirui_live::wire::{ApiDescPage, MAX_API_DESC_BYTES, QueryApiDesc};
    let mut desc_buf = [0u8; 40];
    let dq = QueryApiDesc {
        hello_seq: 0x2233,
        token: 0x0102_0304,
        offset: 64,
        namespace: "ext_ns",
    };
    let dn = encode_message(0x0042, &dq, &mut desc_buf).unwrap();
    assert_eq!(
        decode_message::<QueryApiDesc>(&desc_buf[..dn]),
        Some((0x0042, dq))
    );
    assert!(decode_message::<QueryApiDesc>(&desc_buf[..dn - 1]).is_none());
    assert!(
        encode_message(
            1,
            &QueryApiDesc {
                namespace: "",
                ..dq
            },
            &mut desc_buf
        )
        .is_none()
    );
    let dp = ApiDescPage {
        token: dq.token,
        offset: 64,
        total: 100,
        crc32: 0x1122_3344,
        data: &[1, 2, 3, 4],
    };
    let pn = encode_message(9, &dp, &mut desc_buf).unwrap();
    assert_eq!(pn, ApiDescPage::HEADER + 4);
    assert_eq!(
        decode_message::<ApiDescPage>(&desc_buf[..pn]),
        Some((9, dp))
    );
    for bad in [
        ApiDescPage { data: &[], ..dp },
        ApiDescPage {
            total: MAX_API_DESC_BYTES + 1,
            ..dp
        },
        ApiDescPage { total: 64, ..dp },
    ] {
        assert!(encode_message(9, &bad, &mut desc_buf).is_none());
    }
}

struct LimitedStream {
    bytes: LoopbackBytes,
    budget: usize,
    fail: bool,
    flush_error: bool,
}

impl ByteStream for LimitedStream {
    type Error = &'static str;

    fn read_nonblocking(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        Ok(self.bytes.read_nonblocking(buf).unwrap())
    }

    fn write_nonblocking(&mut self, data: &[u8]) -> Result<usize, Self::Error> {
        if self.budget == 0 && self.fail {
            return Err("busy");
        }
        let n = self.budget.min(64).min(data.len());
        self.budget -= n;
        self.bytes.0.extend(&data[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        if self.flush_error {
            Err("flush")
        } else {
            Ok(())
        }
    }
}

fn limited_link(budget: usize, fail: bool) -> CobsLink<LimitedStream> {
    CobsLink::new(LimitedStream {
        bytes: LoopbackBytes(Default::default()),
        budget,
        fail,
        flush_error: false,
    })
}

#[test]
fn cobs_stalled_writes_fail_and_preserve_the_next_frame_at_every_cut() {
    // Include runs crossing a 254-byte boundary and a cut just before
    // the delimiter, when a bare zero would deliver the abandoned command.
    let mut buf = [0; 308];
    for payload in [&[7; 299][..], &[0; 299], b"prefix\0next\0end", b""] {
        let len = encode_cobs_crc16(payload, &mut buf).unwrap();
        for cut in 0..len {
            for fail in [false, true] {
                let mut link = limited_link(cut, fail);
                let result = link.send_frame(payload);
                let expected = if fail {
                    mirui_live::wire::LinkError::Transport("busy")
                } else {
                    mirui_live::wire::LinkError::IncompleteWrite
                };
                assert_eq!(result, Err(expected), "cut {cut}/{len}");
                assert_eq!(link.inner().bytes.0.len(), cut);
                link.inner_mut().budget = 512;
                link.send_frame(b"fresh").unwrap();
                assert_eq!(
                    link.poll_frame(&mut buf).unwrap(),
                    Some(&b"fresh"[..]),
                    "cut {cut}/{len}, fail={fail}",
                );
                assert_eq!(link.poll_frame(&mut buf).unwrap(), None);
            }
        }
    }
}

#[test]
fn cobs_sync_resumes_after_another_stall_and_checks_flush() {
    let mut buf = [0; 128];
    let len = encode_cobs_crc16(b"old", &mut buf).unwrap();
    for cut in 1..len {
        let mut link = limited_link(cut, true);
        assert!(link.send_frame(b"old").is_err());
        assert!(link.send_sync_pulse().is_err());
        link.inner_mut().budget = 1;
        assert!(link.send_frame(b"also old").is_err());
        link.inner_mut().budget = 128;
        link.send_sync_pulse().unwrap();
        link.send_frame(b"current").unwrap();
        assert_eq!(link.poll_frame(&mut buf).unwrap(), Some(&b"current"[..]));
        assert_eq!(link.poll_frame(&mut buf).unwrap(), None);
    }
    let mut link = limited_link(0, false);
    assert!(link.send_sync_pulse().is_err());
    link.inner_mut().budget = 512;
    link.inner_mut().flush_error = true;
    assert!(link.send_sync_pulse().is_err());
    assert!(link.send_frame(b"unconfirmed").is_err());
}

#[cfg(feature = "host")]
#[test]
fn a_stalled_host_send_returns_before_waiting_for_a_reply() {
    use mirui_live::host::{HostClient, HostError};
    let mut host = HostClient::new(limited_link(0, false));
    assert!(matches!(host.ping(1), Err(HostError::IncompleteWrite)));
    assert!(matches!(
        host.hello(std::time::Duration::ZERO),
        Err(HostError::IncompleteWrite)
    ));
    host.link_mut().inner_mut().budget = 256;
    host.ping(2).unwrap();
    let mut buf = [0; 128];
    let frame = host.link_mut().poll_frame(&mut buf).unwrap().unwrap();
    assert_eq!(decode_message::<Ping>(frame).unwrap().1.timestamp_ms, 2);
}

#[test]
fn layout_pages_must_fit_the_declared_snapshot_and_make_progress() {
    let mut buf = [0; 64];
    let mut n =
        encode_layout_snapshot(6, 30, 40, 2, 1, &[DeviceLayoutNode::default()], &mut buf).unwrap();
    buf[9..11].copy_from_slice(&2u16.to_le_bytes());
    assert!(decode_message::<LayoutSnapshot>(&buf[..n]).is_none());
    buf[9..11].copy_from_slice(&1u16.to_le_bytes());
    buf[11] = 0;
    n = 12;
    assert!(decode_message::<LayoutSnapshot>(&buf[..n]).is_none());
}

#[cfg(feature = "host")]
#[test]
fn host_layout_only_accepts_contiguous_pages_from_the_latest_query_once() {
    use mirui_live::host::{HostClient, HostEvent};
    let mut host = HostClient::new(PacketLink::<LoopbackPacket, 256>::new(LoopbackPacket {
        queue: Default::default(),
        mtu: 244,
    }));
    let old = host.query_layout().unwrap();
    let seq = host.send(&QueryLayout).unwrap();
    let link = host.link_mut();
    link.inner_mut().queue.clear();
    let mut page = |id, viewport, total, offset, entity_id| {
        let mut buf = [0; 64];
        let node = DeviceLayoutNode {
            entity_id,
            ..Default::default()
        };
        let n = encode_layout_snapshot(
            id,
            viewport,
            30,
            total,
            offset,
            if total == 0 {
                &[]
            } else {
                core::slice::from_ref(&node)
            },
            &mut buf,
        )
        .unwrap();
        link.send_frame(&buf[..n]).unwrap();
    };
    page(old, 40, 0, 0, 0);
    page(seq, 40, 2, 1, 3);
    page(seq, 40, 2, 0, 1);
    page(seq, 40, 2, 0, 9);
    page(old, 40, 1, 0, 5);
    page(seq, 41, 2, 1, 8);
    page(seq, 40, 3, 1, 7);
    page(seq, 40, 2, 1, 2);
    page(seq, 40, 0, 0, 0);
    let Some(HostEvent::LayoutSnapshot(snapshot)) = host.pop_event().unwrap() else {
        panic!("missing snapshot");
    };
    assert_eq!(
        snapshot
            .nodes
            .iter()
            .map(|n| n.entity_id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(host.pop_event().unwrap().is_none());
    let seq = host.query_layout().unwrap();
    let link = host.link_mut();
    link.inner_mut().queue.clear();
    let mut buf = [0; 64];
    let n = encode_layout_snapshot(seq, 50, 60, 0, 0, &[], &mut buf).unwrap();
    link.send_frame(&buf[..n]).unwrap();
    assert!(
        matches!(host.pop_event().unwrap(), Some(HostEvent::LayoutSnapshot(s)) if s.nodes.is_empty() && s.viewport_w == 50)
    );
}

#[cfg(feature = "host")]
#[test]
fn rejected_queries_and_successful_reloads_retire_pending_layouts() {
    use mirui_live::host::{HostClient, HostEvent};
    for reload in [false, true] {
        let mut host = HostClient::new(PacketLink::<LoopbackPacket, 256>::new(LoopbackPacket {
            queue: Default::default(),
            mtu: 244,
        }));
        let seq = host.query_layout().unwrap();
        let commit_seq = host
            .send(&ModuleCommit {
                transfer: mirui_live::wire::TransferId {
                    session: 15,
                    number: 2,
                },
                preview_idx: 0,
                dark: false,
                theme: "",
            })
            .unwrap();
        let link = host.link_mut();
        link.inner_mut().queue.clear();
        let mut buf = [0; 64];
        let n = if reload {
            encode_message(
                commit_seq,
                &ModuleStatus {
                    transfer: mirui_live::wire::TransferId {
                        session: 15,
                        number: 2,
                    },
                    ok: true,
                    load_ms: 0,
                    free_heap: 0,
                    preview_count: 1,
                    msg: "ready",
                },
                &mut buf,
            )
        } else {
            encode_message(
                seq,
                &Ack {
                    transfer: Default::default(),
                    req_seq: seq,
                    req_type: QueryLayout::ID,
                    status: StatusCode::Busy,
                    arg: 0,
                },
                &mut buf,
            )
        }
        .unwrap();
        link.send_frame(&buf[..n]).unwrap();
        let n = encode_layout_snapshot(seq, 30, 40, 0, 0, &[], &mut buf).unwrap();
        link.send_frame(&buf[..n]).unwrap();
        let mut events = Vec::new();
        host.drain_events(&mut events).unwrap();
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, HostEvent::LayoutSnapshot(_)))
        );
    }
}

#[test]
fn render_status_preserves_utf8_and_rejects_truncated_or_padded_frames() {
    use mirui_live::wire::RenderStatus;
    let mut buf = [0; 64];
    for error in ["", "例子", "BackendFailure"] {
        let msg = RenderStatus { error };
        let n = encode_message(3, &msg, &mut buf).unwrap();
        assert_eq!(decode_message::<RenderStatus>(&buf[..n]), Some((3, msg)));
        assert!(decode_message::<RenderStatus>(&buf[..n - 1]).is_none());
        assert!(decode_message::<RenderStatus>(&buf[..=n]).is_none());
    }
}

#[test]
fn log_frames_preserve_utf8_and_reject_bad_lengths_or_padding() {
    let text = "🦀a中".repeat(24);
    let mut buf = [0; 300];
    let n = encode_message(
        32,
        &Log {
            level: 3,
            msg: &text,
        },
        &mut buf,
    )
    .unwrap();
    let (seq, record) = decode_message::<Log>(&buf[..n]).unwrap();
    assert_eq!(seq, 32);
    assert_eq!(record.msg, &text[..180]);
    assert!(decode_message::<Log>(&buf[..n - 1]).is_none());
    assert!(decode_message::<Log>(&buf[..n + 1]).is_none());
    buf[4] = 181;
    assert!(decode_message::<Log>(&buf[..n + 1]).is_none());
    buf[4] = 1;
    assert!(decode_message::<Log>(&buf[..6]).is_none());
}

#[test]
fn welcome_rejects_invalid_scale_shell_flag_or_shell_kind() {
    use mirui_live::wire::{DeviceShell, ShellFittings, ShellKind, WireColorFormat};
    let mut buf = [0u8; 300];
    let msg = Welcome {
        session: 7,
        proto_version: PROTOCOL_VERSION,
        viewport_w: 240,
        viewport_h: 240,
        max_frame: 300,
        max_chunk: 224,
        max_module_bytes: 65536,
        window_size: 4,
        caps: Caps::HOT_RELOAD,
        free_heap: 100_000,
        device_name: "SquareKit",
        scale_q8: 512,
        color_format: WireColorFormat::Rgb565,
        rotation: 2,
        safe_insets: [10, 10, 10, 10],
        screen_radius: 36,
        screen_insets: [1, 2, 3, 4],
        shell: Some(DeviceShell {
            kind: ShellKind::Parametric,
            bezel_insets: [14, 14, 14, 14],
            housing_radius: 48,
            ring_width: 6,
            housing_rgba: [232, 228, 216, 255],
            accent_rgba: [48, 52, 60, 255],
            fittings: ShellFittings::USB_BOTTOM,
        }),
        active_mirx_len: 12_345,
        active_mirx_crc32: 0x1234_5678,
        runtime_mode: mirui_live::wire::RuntimeMode::Aot,
        fw_version: "0.65.0",
        fw_build: "release",
    };
    let n = encode_message(9, &msg, &mut buf).unwrap();
    assert_eq!(decode_message::<Welcome>(&buf[..n]), Some((9, msg)));

    // Header (3) + fixed Welcome prefix (26) + name len (1) + "SquareKit" (9) = 39.
    let scale_off = 3 + 26 + 1 + "SquareKit".len();
    let fmt_off = scale_off + 2;
    let rot_off = fmt_off + 1;
    let has_shell_off = rot_off + 1 + 8 + 2 + 8;
    let shell_kind_off = has_shell_off + 1;

    // scale_q8 == 0 rejected
    let mut bad = buf;
    bad[scale_off] = 0;
    bad[scale_off + 1] = 0;
    assert!(decode_message::<Welcome>(&bad[..n]).is_none());

    // invalid color_format == 99 rejected
    let mut bad = buf;
    bad[fmt_off] = 99;
    assert!(decode_message::<Welcome>(&bad[..n]).is_none());

    // invalid rotation == 4 rejected
    let mut bad = buf;
    bad[rot_off] = 4;
    assert!(decode_message::<Welcome>(&bad[..n]).is_none());

    // has_shell == 2 rejected
    let mut bad = buf;
    bad[has_shell_off] = 2;
    assert!(decode_message::<Welcome>(&bad[..n]).is_none());

    // invalid ShellKind == 99 rejected
    let mut bad = buf;
    bad[shell_kind_off] = 99;
    assert!(decode_message::<Welcome>(&bad[..n]).is_none());

    // truncated shell payload rejected
    assert!(decode_message::<Welcome>(&buf[..n - 1]).is_none());

    // DisplayChanged roundtrip and validation
    use mirui_live::wire::DisplayChanged;
    let dc = DisplayChanged {
        logical_w: 240,
        logical_h: 320,
        scale_q8: 512,
        color_format: WireColorFormat::Rgb565,
        rotation: 3,
        safe_insets: [4, 8, 12, 16],
        screen_radius: 20,
        screen_insets: [1, 2, 3, 4],
    };
    let dn = encode_message(14, &dc, &mut buf).unwrap();
    assert_eq!(decode_message::<DisplayChanged>(&buf[..dn]), Some((14, dc)));
    assert!(decode_message::<DisplayChanged>(&buf[..dn - 1]).is_none());
    assert!(encode_message(14, &DisplayChanged { rotation: 4, ..dc }, &mut buf).is_none());
}

#[test]
fn diag_wire_messages_and_pixel_rle_roundtrip() {
    use mirui_live::wire::{
        ClearCrash, CrashPage, FrameEncoding, FramebufferPage, ModelSchemaPage, NodeDetail,
        PerfCacheEntry, PerfSnapshot, QueryCrash, QueryFramebuffer, QueryLogHistory,
        QueryModelSchema, QueryNode, QueryPerf, QueryTracePage, TracePage, TraceStart, TraceStop,
        WireColorFormat, decode_rle_pixels, stream_rle_pixels,
    };

    let mut buf = [0u8; 512];
    assert_roundtrip(1, QueryPerf { reset: true }, &mut buf);
    assert_roundtrip(
        2,
        TraceStart {
            budget_bytes: 8192,
            cpu_time: true,
        },
        &mut buf,
    );
    assert_roundtrip(3, TraceStop, &mut buf);
    assert_roundtrip(4, QueryTracePage { offset: 128 }, &mut buf);
    assert_roundtrip(5, QueryLogHistory, &mut buf);
    assert_roundtrip(6, QueryNode { entity_id: 99 }, &mut buf);
    assert_roundtrip(
        7,
        QueryFramebuffer {
            token: 3,
            offset: 256,
            encoding: FrameEncoding::Rle,
        },
        &mut buf,
    );
    assert_roundtrip(8, QueryModelSchema { offset: 0 }, &mut buf);
    assert_roundtrip(9, QueryCrash { offset: 0 }, &mut buf);
    assert_roundtrip(10, ClearCrash, &mut buf);

    let mut caches = [PerfCacheEntry::default(); mirui_live::wire::MAX_PERF_CACHES];
    caches[0] = PerfCacheEntry {
        name: "glyph",
        len: 42,
        max_size: 128,
        hits: 900,
        misses: 10,
    };
    assert_roundtrip(
        11,
        PerfSnapshot {
            phase_mask: 0x1F,
            phase_us: [120, 450, 800, 2100, 950, 0],
            stats_count: 60,
            avg_us: 4400,
            min_us: 3900,
            max_us: 6100,
            p99_us: 5800,
            jitter_us: 420,
            entity_count: 88,
            layout_nodes: 74,
            free_heap: 91234,
            has_render_error: false,
            cache_count: 1,
            caches,
        },
        &mut buf,
    );

    assert_roundtrip(
        12,
        TracePage {
            offset: 0,
            total: 12,
            eof: true,
            data: b"{\"ph\":\"X\"}\n",
        },
        &mut buf,
    );
    assert_roundtrip(
        13,
        NodeDetail {
            entity_id: 42,
            parent_id: 7,
            kind: 1,
            named_id: "status_bar",
            rect: XrayRect {
                x: 4,
                y: 8,
                w: 120,
                h: 24,
            },
            pad: [2, 4, 2, 4],
            border_radius: 6,
            bg_rgba: [10, 20, 30, 255],
            opacity: 220,
            flags: 0x0015,
            scroll_x: -12,
            scroll_y: 48,
            text_snippet: "Ready",
        },
        &mut buf,
    );
    assert_roundtrip(
        14,
        FramebufferPage {
            token: 5,
            width: 64,
            height: 64,
            color_format: WireColorFormat::Rgb565,
            encoding: FrameEncoding::Rle,
            offset: 0,
            total: 100,
            crc32c: 0xAABB_CCDD,
            data: &[0x82, 0x12, 0x34],
        },
        &mut buf,
    );
    assert_roundtrip(
        15,
        ModelSchemaPage {
            offset: 0,
            total: 6,
            eof: true,
            data: &[1, 2, 3, 4, 5, 6],
        },
        &mut buf,
    );
    assert_roundtrip(
        16,
        CrashPage {
            offset: 0,
            total: 10,
            crc32c: 0x1122_3344,
            data: b"panic: oom",
        },
        &mut buf,
    );

    // Pixel-width RLE round-trips across 2/3/4 BPP (long runs > 128 + mixed literals).
    for bpp in [2usize, 3, 4] {
        let mut raw = Vec::new();
        // 150 identical pixels (splits across 128 + 22 run packets)
        for _ in 0..150 {
            raw.extend_from_slice(&[0x11, 0x22, 0x33, 0xFF][..bpp]);
        }
        // 135 distinct literal pixels (splits across 128 + 7 literal packets)
        for i in 0u8..135 {
            raw.extend_from_slice(&[i, i.wrapping_mul(3), i.wrapping_add(7), 0xFF][..bpp]);
        }
        // 5 identical trailing pixels
        for _ in 0..5 {
            raw.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD][..bpp]);
        }
        let mut encoded = Vec::new();
        stream_rle_pixels(&raw, bpp, |chunk| {
            encoded.extend_from_slice(chunk);
            true
        });
        assert!(
            encoded.len() < raw.len(),
            "RLE should compress repeated spans for bpp={bpp}"
        );
        let mut decoded = vec![0u8; raw.len()];
        let written = decode_rle_pixels(&encoded, bpp, &mut decoded).expect("decode RLE");
        assert_eq!(written, raw.len());
        assert_eq!(decoded, raw);
        // Truncated RLE stream must be rejected cleanly.
        assert!(decode_rle_pixels(&encoded[..encoded.len() - 1], bpp, &mut decoded).is_none());
        // Early-exit callback stops streaming immediately without traversing the rest.
        let mut chunks_seen = 0usize;
        stream_rle_pixels(&raw, bpp, |_| {
            chunks_seen += 1;
            false
        });
        assert_eq!(chunks_seen, 1);
    }

    // Negative diagnostics malformed-frame checks: invalid enums, cache_count > 8, trailing bytes.
    let qperf_n = encode_message(1, &QueryPerf { reset: false }, &mut buf).unwrap();
    buf[qperf_n] = 0xFF;
    assert!(decode_message::<QueryPerf>(&buf[..qperf_n + 1]).is_none());

    let qfb_n = encode_message(
        2,
        &QueryFramebuffer {
            token: 1,
            offset: 0,
            encoding: FrameEncoding::Rle,
        },
        &mut buf,
    )
    .unwrap();
    let mut bad_qfb = buf;
    bad_qfb[qfb_n - 1] = 99; // invalid FrameEncoding
    assert!(decode_message::<QueryFramebuffer>(&bad_qfb[..qfb_n]).is_none());

    let perf_n = encode_message(
        3,
        &PerfSnapshot {
            cache_count: 1,
            caches,
            ..PerfSnapshot::default()
        },
        &mut buf,
    )
    .unwrap();
    let mut bad_perf = buf;
    bad_perf[61] = 9; // cache_count > MAX_PERF_CACHES (8)
    assert!(decode_message::<PerfSnapshot>(&bad_perf[..perf_n]).is_none());
}
