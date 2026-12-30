use mirui_live::{
    host::{HostClient, HostError},
    wire::{
        Ack, Caps, DEFAULT_MAX_CHUNK, Hello, LinkError, LiveLink, ModuleAbort, ModuleBegin,
        ModuleChunk, ModuleCommit, ModuleStatus, PROTOCOL_VERSION, StatusCode, TransferId, Welcome,
        WireMessage, decode_header, decode_message, encode_message,
    },
};

#[derive(Default)]
struct UploadLink {
    frame: Option<Vec<u8>>,
    sent: Vec<u8>,
    offsets: Vec<u32>,
    fault: Option<u32>,
    lossy: bool,
}

impl LiveLink for UploadLink {
    type Error = ();

    fn max_frame_bytes(&self) -> usize {
        1024
    }

    fn poll_frame<'a>(&mut self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>, LinkError<()>> {
        let Some(frame) = self.frame.take() else {
            return Ok(None);
        };
        buf[..frame.len()].copy_from_slice(&frame);
        Ok(Some(&buf[..frame.len()]))
    }

    fn send_frame(&mut self, frame: &[u8]) -> Result<(), LinkError<()>> {
        let h = decode_header(frame).unwrap();
        self.sent.push(h.msg_id);
        let mut response = vec![0; 96];
        let transfer = TransferId {
            session: 17,
            number: 1,
        };
        let mut ack = Ack {
            transfer,
            req_seq: h.seq,
            req_type: h.msg_id,
            status: StatusCode::Ok,
            arg: 0,
        };
        let len = match h.msg_id {
            Hello::ID => encode_message(
                h.seq,
                &Welcome {
                    session: 17,
                    proto_version: PROTOCOL_VERSION,
                    viewport_w: 128,
                    viewport_h: 128,
                    max_frame: 300,
                    max_chunk: DEFAULT_MAX_CHUNK as u16,
                    max_module_bytes: 65536,
                    window_size: if self.lossy { 3 } else { 1 },
                    caps: Caps::empty(),
                    free_heap: 0,
                    device_name: "test",
                    scale_q8: 256,
                    color_format: mirui_live::wire::WireColorFormat::Rgba8888,
                    rotation: 0,
                    safe_insets: [0; 4],
                    screen_radius: 0,
                    screen_insets: [0; 4],
                    shell: None,
                    active_mirx_len: 0,
                    active_mirx_crc32: 0,
                },
                &mut response,
            ),
            ModuleBegin::ID => encode_message(h.seq, &ack, &mut response),
            ModuleChunk::ID => {
                let (_, chunk) = decode_message::<ModuleChunk>(frame).unwrap();
                self.offsets.push(chunk.offset);
                if self.lossy {
                    // Only the most recent ACK survives. Drop the third chunk
                    // and the ACK of its retry, which is the last fragment.
                    if self.offsets.len() == 3 || self.offsets.len() == 4 {
                        return Ok(());
                    }
                    ack.arg = chunk.offset + chunk.data.len() as u32;
                } else {
                    assert!(self.offsets.len() <= 4, "uploader stopped making progress");
                    // Request each piece once more, or keep returning an invalid offset.
                    if self.fault.is_some() || self.offsets.len() % 2 == 1 {
                        ack.status = StatusCode::OutOfOrder;
                        ack.arg = self.fault.unwrap_or(chunk.offset);
                    } else {
                        ack.arg = chunk.offset + chunk.data.len() as u32;
                    }
                }
                encode_message(h.seq, &ack, &mut response)
            }
            ModuleAbort::ID => return Ok(()),
            ModuleCommit::ID => encode_message(
                h.seq,
                &ModuleStatus {
                    transfer,
                    ok: true,
                    load_ms: 0,
                    free_heap: 0,
                    preview_count: 1,
                    msg: "loaded",
                },
                &mut response,
            ),
            _ => unreachable!(),
        }
        .unwrap();
        response.truncate(len);
        self.frame = Some(response);
        Ok(())
    }
}

#[test]
fn a_later_chunk_can_be_requested_again_after_progress() {
    let mut client = HostClient::new(UploadLink::default());
    client.hello(std::time::Duration::from_secs(1)).unwrap();
    client
        .upload_module("ui", &[0; DEFAULT_MAX_CHUNK + 1], 0, true, "")
        .unwrap();
    let chunk = DEFAULT_MAX_CHUNK as u32;
    assert_eq!(client.link().offsets, [0, 0, chunk, chunk]);
    assert_eq!(client.link().sent.last(), Some(&ModuleCommit::ID));
}

#[test]
fn stalled_or_forward_rewinds_abort_without_commit() {
    for offset in [0, 1, 32, u32::MAX] {
        let mut client = HostClient::new(UploadLink {
            fault: Some(offset),
            ..Default::default()
        });
        client.hello(std::time::Duration::from_secs(1)).unwrap();
        let result = client.upload_module("ui", &[0; 32], 0, true, "");
        assert!(matches!(
            result,
            Err(HostError::Rejected {
                status: StatusCode::OutOfOrder,
                ..
            })
        ));
        let link = client.link();
        assert_eq!(link.offsets.len(), if offset == 0 { 2 } else { 1 });
        assert_eq!(link.sent.last(), Some(&ModuleAbort::ID));
        assert!(!link.sent.contains(&ModuleCommit::ID));
    }
}

#[test]
fn a_lost_ack_and_a_dropped_tail_only_replay_unconfirmed_bytes() {
    let mut client = HostClient::new(UploadLink {
        lossy: true,
        ..Default::default()
    });
    client.hello(std::time::Duration::from_secs(1)).unwrap();
    client
        .upload_module("ui", &[1; DEFAULT_MAX_CHUNK * 2 + 7], 0, true, "")
        .unwrap();
    let chunk = DEFAULT_MAX_CHUNK as u32;
    assert_eq!(
        client.link().offsets,
        [0, chunk, 2 * chunk, 2 * chunk, 2 * chunk]
    );
    assert_eq!(
        client
            .link()
            .sent
            .iter()
            .filter(|&&id| id == ModuleBegin::ID)
            .count(),
        1
    );
    assert_eq!(client.link().sent.last(), Some(&ModuleCommit::ID));
}
