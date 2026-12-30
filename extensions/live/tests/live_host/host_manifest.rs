use mirui_live::{
    host::{HostClient, HostError},
    manifest::{CallSet, DeviceManifest},
    wire::{
        API_FLAG_HAS_DESC, Ack, ApiDescPage, Caps, CapsManifest, Hello, LinkError, LiveLink,
        PROTOCOL_VERSION, QueryApiDesc, QueryCaps, StatusCode, Welcome, WireMessage, crc32,
        decode_message,
    },
};
use std::{collections::VecDeque, time::Duration};

fn fixture() -> Vec<u8> {
    include_str!("../fixtures/native-manifest.hex")
        .trim()
        .as_bytes()
        .chunks_exact(2)
        .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
        .collect()
}

#[test]
fn strict_manifest_shape_and_original_ids() {
    let bytes = fixture();
    let manifest = DeviceManifest::decode(&bytes).unwrap();
    assert_eq!(manifest.projective, Some(true));
    let api = &manifest.apis[1];
    assert_eq!(api.fingerprint, 0xb2b882e988e7d7b3);
    assert_eq!(api.flags, 0);
    assert!(!api.has_desc());
    assert_eq!(api.component_ids, [512]);
    assert_eq!(api.calls, CallSet::Selected(vec![0, 512, 1854]));
    let mut with_desc = bytes.clone();
    with_desc[51] = API_FLAG_HAS_DESC;
    assert!(DeviceManifest::decode(&with_desc).unwrap().apis[1].has_desc());
    for end in 0..bytes.len() {
        assert!(DeviceManifest::decode(&bytes[..end]).is_none());
    }
    for (offset, value) in [
        (0, 0),
        (1, 3),
        (2, 0),
        (4, 255),
        (6, b'L'),
        (22, API_FLAG_HAS_DESC),
        (34, 255),
        (51, 2),
        (52, 2),
        (56, 1),
        (57, 4),
        (64, 0),
        (66, 0),
        (68, 1),
    ] {
        let mut damaged = bytes.clone();
        damaged[offset] = value;
        assert!(DeviceManifest::decode(&damaged).is_none(), "byte {offset}");
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(DeviceManifest::decode(&trailing).is_none());
    let mut duplicate = bytes.clone();
    duplicate[2] = 3;
    duplicate.extend_from_slice(&bytes[32..]);
    assert!(DeviceManifest::decode(&duplicate).is_none());
    let mut empty = bytes[..61].to_vec();
    empty[53..61].fill(0);
    let manifest = DeviceManifest::decode(&empty).unwrap();
    assert_eq!(manifest.apis[1].calls, CallSet::Selected(vec![]));
}

#[derive(Default, PartialEq, Eq, Copy, Clone)]
enum Fault {
    #[default]
    None,
    Drop,
    Silent,
    Busy,
    Crc,
    Changed,
    Gap,
    Size,
    Old,
    Corrupt,
}

#[derive(Default)]
struct Link {
    frames: VecDeque<Vec<u8>>,
    hello: u16,
    fault: Fault,
    requests: Vec<QueryCaps>,
}

impl Link {
    fn emit<'a>(&mut self, seq: u16, msg: impl WireMessage<'a>) {
        self.frames
            .push_back(crate::support::encode_frame(seq, msg, 80));
    }
}

impl LiveLink for Link {
    type Error = ();
    fn max_frame_bytes(&self) -> usize {
        80
    }
    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        let Some(frame) = self.frames.pop_front() else {
            return Ok(None);
        };
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
        if let Some((seq, _)) = decode_message::<Hello>(frame) {
            let welcome = Welcome {
                session: 1,
                proto_version: PROTOCOL_VERSION,
                viewport_w: 32,
                viewport_h: 32,
                max_frame: 80,
                max_chunk: 40,
                max_module_bytes: 24576,
                window_size: 4,
                caps: if self.fault == Fault::Old {
                    Caps::empty()
                } else {
                    Caps::NATIVE_MANIFEST
                },
                free_heap: 120000,
                device_name: "device",
                scale_q8: 256,
                color_format: mirui_live::wire::WireColorFormat::Rgba8888,
                rotation: 0,
                safe_insets: [0; 4],
                screen_radius: 0,
                screen_insets: [0; 4],
                shell: None,
                active_mirx_len: 0,
                active_mirx_crc32: 0,
                runtime_mode: mirui_live::wire::RuntimeMode::Mrvm,
                fw_version: "",
                fw_build: "",
            };
            self.emit(
                self.hello,
                Welcome {
                    device_name: "stale",
                    ..welcome
                },
            );
            self.hello = seq;
            self.emit(seq, welcome);
            return Ok(());
        }
        if let Some((seq, query)) = decode_message::<QueryApiDesc>(frame) {
            assert_eq!(query.hello_seq, self.hello);
            if query.namespace != "demo_ext" {
                self.emit(
                    seq,
                    Ack {
                        transfer: Default::default(),
                        req_seq: seq,
                        req_type: QueryApiDesc::ID,
                        status: StatusCode::NotFound,
                        arg: 0,
                    },
                );
                return Ok(());
            }
            let payload: Vec<u8> = (0u8..96).collect();
            let start = query.offset as usize;
            let data = &payload[start..payload.len().min(start + 35)];
            let page = ApiDescPage {
                token: query.token,
                offset: query.offset,
                total: payload.len() as u32,
                crc32: crc32(&payload) ^ u32::from(self.fault == Fault::Crc),
                data,
            };
            self.emit(seq, page);
            return Ok(());
        }
        let (seq, query) = decode_message::<QueryCaps>(frame).unwrap();
        assert_eq!(query.hello_seq, self.hello);
        self.requests.push(query);
        match self.fault {
            Fault::Silent => return Ok(()),
            Fault::Drop if self.requests.len() == 1 => return Ok(()),
            Fault::Busy if self.requests.len() == 1 => {
                self.emit(
                    seq,
                    Ack {
                        transfer: Default::default(),
                        req_seq: seq,
                        req_type: QueryCaps::ID,
                        status: StatusCode::Busy,
                        arg: 0,
                    },
                );
                return Ok(());
            }
            _ => {}
        }
        let mut bytes = fixture();
        if self.fault == Fault::Corrupt {
            bytes[0] = 255;
        }
        let start = query.offset as usize;
        let data = &bytes[start..bytes.len().min(start + 35)];
        let page = CapsManifest {
            token: query.token,
            offset: query.offset + u32::from(self.fault == Fault::Gap && start == 0),
            total: bytes.len() as u32 + u32::from(self.fault == Fault::Size && start > 0),
            crc32: crc32(&bytes)
                ^ u32::from(
                    self.fault == Fault::Crc || (self.fault == Fault::Changed && start > 0),
                ),
            data,
        };
        self.emit(
            seq,
            CapsManifest {
                token: page.token.wrapping_sub(1),
                crc32: 0,
                ..page
            },
        );
        self.emit(seq.wrapping_sub(1), CapsManifest { crc32: 0, ..page });
        self.emit(seq, page);
        self.emit(seq, page);
        Ok(())
    }
}

const WAIT: Duration = Duration::from_millis(150);

#[test]
fn lost_busy_stale_and_duplicate_responses_never_mix_sessions() {
    for fault in [Fault::None, Fault::Busy, Fault::Drop] {
        let mut client = HostClient::new(Link {
            fault,
            ..Link::default()
        });
        assert!(client.query_caps(WAIT).is_err());
        for _ in 0..2 {
            assert_eq!(client.hello(WAIT).unwrap().device_name, "device");
            assert_eq!(client.query_caps(WAIT).unwrap(), fixture());
        }
        let requests = &client.link().requests;
        assert_ne!(requests[0].token, requests.last().unwrap().token);
        if fault != Fault::None {
            assert_eq!(requests[0], requests[1]);
        }
    }
}

#[test]
fn invalid_snapshots_are_discarded_and_a_new_query_can_recover() {
    for (fault, expected) in [
        (Fault::Old, StatusCode::Unsupported),
        (Fault::Crc, StatusCode::CrcMismatch),
        (Fault::Gap, StatusCode::OutOfOrder),
        (Fault::Changed, StatusCode::Incomplete),
        (Fault::Size, StatusCode::Incomplete),
        (Fault::Corrupt, StatusCode::InvalidPayload),
    ] {
        let mut client = HostClient::new(Link {
            fault,
            ..Link::default()
        });
        client.hello(WAIT).unwrap();
        assert!(
            matches!(client.query_caps(WAIT), Err(HostError::Rejected {status, ..}) if status == expected)
        );
        client.link_mut().fault = Fault::None;
        client.hello(WAIT).unwrap();
        assert_eq!(client.query_caps(WAIT).unwrap(), fixture());
    }
    let mut client = HostClient::new(Link {
        fault: Fault::Silent,
        ..Link::default()
    });
    client.hello(WAIT).unwrap();
    assert!(matches!(
        client.query_caps(WAIT),
        Err(HostError::Timeout(_))
    ));
}

#[test]
fn renderer_diagnostics_and_logs_belong_to_the_accepted_hello() {
    use mirui_live::{
        host::HostEvent,
        wire::{Log, RenderStatus},
    };

    let mut client = HostClient::new(Link::default());
    client.hello(WAIT).unwrap();
    let first = client.link().hello;
    client.hello(WAIT).unwrap();
    let second = client.link().hello;
    assert_ne!(first, second);
    client.link_mut().emit(
        first,
        Log {
            level: 1,
            msg: "delayed",
        },
    );
    client.link_mut().emit(
        second,
        Log {
            level: 2,
            msg: "active",
        },
    );
    client.link_mut().emit(first, RenderStatus { error: "old" });
    client
        .link_mut()
        .emit(second, RenderStatus { error: "current" });
    client.link_mut().emit(second, RenderStatus { error: "" });
    let mut events = Vec::new();
    client.drain_events(&mut events).unwrap();
    let states: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            HostEvent::RenderStatus { error } => Some(error.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(states, [Some("current"), None]);
    let logs: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            HostEvent::Log { level, msg } => Some((*level, msg.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(logs, [(2, "active")]);
}

#[test]
fn host_client_streams_api_desc_and_verifies_crc_and_not_found() {
    let mut client = HostClient::new(Link::default());
    client.hello(WAIT).unwrap();
    let expected: Vec<u8> = (0u8..96).collect();
    assert_eq!(client.query_api_desc("demo_ext", WAIT).unwrap(), expected);
    assert!(matches!(
        client.query_api_desc("unknown", WAIT),
        Err(HostError::Rejected {
            status: StatusCode::NotFound,
            ..
        })
    ));
    client.link_mut().fault = Fault::Crc;
    assert!(matches!(
        client.query_api_desc("demo_ext", WAIT),
        Err(HostError::Rejected {
            status: StatusCode::CrcMismatch,
            ..
        })
    ));
}
