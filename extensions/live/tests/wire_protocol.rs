use mirui_live::wire::{
    ByteStream, Caps, CobsLink, CobsStreamDecoder, DEFAULT_MAX_ENCODED_FRAME, DEFAULT_MAX_FRAME,
    DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, DeviceMsg, HostMsg, LiveLink, PROTOCOL_VERSION,
    PacketLink, PacketStream, PointerEventKind, WireVal, XRAY_FLAG_ALL_BOXES, XRAY_FLAG_ENABLED,
    XrayBox, XrayFrame, XrayRect, XrayState, crc16, crc32, decode_cobs_crc16, decode_device_msg,
    decode_host_msg, encode_cobs_crc16, encode_device_msg, encode_host_msg, encode_layout_snapshot,
};

#[test]
fn cobs_canonical_boundaries_and_zeros() {
    let mut enc = [0u8; 400];
    let mut dec = [0u8; 400];

    // 1. Empty payload
    let n = encode_cobs_crc16(&[], &mut enc).expect("empty");
    assert_eq!(enc[n - 1], 0);
    assert!(enc[..n - 1].iter().all(|&b| b != 0));
    assert_eq!(decode_cobs_crc16(&enc[..n - 1], &mut dec), Some(&[][..]));

    // 2. Zeros & mixed bytes
    let mixed = [0x00, 0x11, 0x22, 0x00, 0x00, 0xFF, 0x00];
    let n = encode_cobs_crc16(&mixed, &mut enc).expect("mixed");
    assert_eq!(enc[n - 1], 0);
    assert!(enc[..n - 1].iter().all(|&b| b != 0));
    assert_eq!(decode_cobs_crc16(&enc[..n - 1], &mut dec), Some(&mixed[..]));

    // 3. Exactly 252 non-zero payload bytes (+ 2 non-zero CRC16 bytes = 254 non-zero bytes)
    // Verify canonical encoding emits NO redundant trailing 0x01 after 0xFF.
    let mut payload252 = [0x5Au8; 252];
    // Pick a byte value whose CRC16 has no zero bytes to hit exact 254 non-zero length.
    for candidate in 1u8..=255 {
        payload252.fill(candidate);
        let c = crc16(&payload252).to_le_bytes();
        if c[0] != 0 && c[1] != 0 {
            break;
        }
    }
    let n = encode_cobs_crc16(&payload252, &mut enc).expect("252");
    assert_eq!(
        n, 256,
        "canonical COBS for 254 non-zero bytes must be 256 B including delimiter"
    );
    assert_eq!(enc[0], 0xFF);
    assert_eq!(enc[255], 0x00);
    assert_eq!(
        decode_cobs_crc16(&enc[..n - 1], &mut dec),
        Some(&payload252[..])
    );

    // 4. 260 non-zero bytes (crosses 254 boundary)
    let payload260 = [0xA5u8; 260];
    let n = encode_cobs_crc16(&payload260, &mut enc).expect("260");
    assert_eq!(enc[n - 1], 0);
    assert!(enc[..n - 1].iter().all(|&b| b != 0));
    assert_eq!(
        decode_cobs_crc16(&enc[..n - 1], &mut dec),
        Some(&payload260[..])
    );
}

#[test]
fn cobs_stream_decoder_discards_overflow_cleanly() {
    let mut decoder = CobsStreamDecoder::<32>::new();
    let mut out = [0u8; 32];

    // Feed 100 garbage non-zero bytes (exceeds 32-byte cap) followed by delimiter.
    for _ in 0..100 {
        assert!(decoder.push_byte(0xAA, &mut out).is_none());
    }
    assert!(decoder.push_byte(0x00, &mut out).is_none());

    // Next valid frame immediately after delimiter must decode cleanly!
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
}

#[test]
fn host_msg_enum_stays_compact_on_mcu_stack() {
    assert!(
        core::mem::size_of::<HostMsg<'_>>() <= 72,
        "HostMsg grew too large for MCU stacks: {} bytes",
        core::mem::size_of::<HostMsg<'_>>()
    );
}

#[test]
fn host_and_device_messages_roundtrip() {
    let mut buf = [0u8; DEFAULT_MAX_FRAME];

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

    let host_cases = [
        HostMsg::Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame: 300,
            window_size: 4,
        },
        HostMsg::Ping { timestamp_ms: 999 },
        HostMsg::ModuleBegin {
            total_len: 4096,
            crc32: 0xDEAD_BEEF,
            token: "playground",
        },
        HostMsg::ModuleChunk {
            offset: 224,
            data: &[1, 2, 3, 4],
        },
        HostMsg::ModuleCommit {
            preview_idx: 2,
            dark: true,
            theme: "studio",
        },
        HostMsg::ModuleAbort,
        HostMsg::SelectPreview { index: 1 },
        HostMsg::SetTheme {
            dark: false,
            theme: "nord",
        },
        HostMsg::SetColorToken {
            name: "Primary",
            rgba: [0x11, 0x22, 0x33, 0xFF],
        },
        HostMsg::ResetColorTokens,
        HostMsg::SetLocale { tag: "zh-CN" },
        HostMsg::SetXray(XrayFrame::from_state(&xray)),
        HostMsg::Pointer {
            kind: PointerEventKind::Down,
            x: 42,
            y: 84,
        },
        HostMsg::SetModelField {
            slot: 1,
            field_idx: 3,
            value: WireVal::FixedBits(640),
        },
        HostMsg::SetPlayback {
            paused: true,
            time_scale_x100: 150,
        },
        HostMsg::QueryLayout,
        HostMsg::QueryModels,
    ];

    for (i, msg) in host_cases.iter().enumerate() {
        let seq = (i as u16) + 1;
        let n = encode_host_msg(seq, msg, &mut buf).expect("encode host");
        let (dec_seq, dec_msg) = decode_host_msg(&buf[..n]).expect("decode host");
        assert_eq!(dec_seq, seq);
        assert_eq!(&dec_msg, msg);
    }

    // Device layout snapshot roundtrip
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
    let (seq, dec) = decode_device_msg(&buf[..n]).expect("decode layout");
    assert_eq!(seq, 42);
    match dec {
        DeviceMsg::LayoutSnapshot {
            viewport_w,
            viewport_h,
            total_nodes,
            chunk_offset,
            nodes: decoded_nodes,
        } => {
            assert_eq!(
                (viewport_w, viewport_h, total_nodes, chunk_offset),
                (128, 128, 2, 0)
            );
            let collected: Vec<_> = decoded_nodes.iter().collect();
            assert_eq!(collected, nodes);
        }
        other => panic!("unexpected msg: {other:?}"),
    }

    // DeviceMsg::Welcome + ModelDelta roundtrip
    let welcome = DeviceMsg::Welcome {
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
    };
    let n = encode_device_msg(1, &welcome, &mut buf).unwrap();
    assert_eq!(decode_device_msg(&buf[..n]), Some((1, welcome)));

    let delta = DeviceMsg::ModelDelta {
        slot: 0,
        field_idx: 2,
        value: WireVal::Bool(true),
    };
    let n = encode_device_msg(0, &delta, &mut buf).unwrap();
    assert_eq!(decode_device_msg(&buf[..n]), Some((0, delta)));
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

    // Corrupt a byte in-flight -> silently rejected by CRC16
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
fn cobs_link_ignores_spi_zero_idle_padding() {
    let mut link = CobsLink::<LoopbackBytes, DEFAULT_MAX_ENCODED_FRAME>::new(LoopbackBytes(
        std::collections::VecDeque::new(),
    ));
    // Simulate SPI idle 0x00 bytes before and after a frame
    link.inner_mut().0.extend([0x00, 0x00, 0x00]);
    link.send_frame(b"spi-ok").unwrap();
    link.inner_mut().0.extend([0x00, 0x00]);

    let mut rx = [0u8; DEFAULT_MAX_FRAME];
    assert_eq!(link.poll_frame(&mut rx).unwrap(), Some(&b"spi-ok"[..]));
    assert_eq!(link.poll_frame(&mut rx).unwrap(), None);
}
