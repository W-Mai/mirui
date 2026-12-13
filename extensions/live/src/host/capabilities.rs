//! Read an immutable snapshot, keeping unrelated telemetry in the host inbox.

use super::{HostClient, HostError};
use crate::{
    manifest::DeviceManifest,
    wire::{
        Ack, Caps, CapsManifest, FrameHeader, LiveLink, PROTOCOL_VERSION, QueryCaps, StatusCode,
        WireMessage, WireReader, crc32,
    },
};
use alloc::{format, vec::Vec};
use core::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

static NEXT_TOKEN: AtomicU32 = AtomicU32::new(1);

#[derive(Default)]
struct Snapshot {
    contents: Vec<u8>,
    identity: Option<(u32, u32)>,
}

impl Snapshot {
    fn accept(&mut self, page: CapsManifest<'_>, frame_limit: usize) -> Result<bool, StatusCode> {
        if page.data.len() + CapsManifest::HEADER > frame_limit {
            return Err(StatusCode::TooLarge);
        }
        if page.offset as usize != self.contents.len() {
            return Err(StatusCode::OutOfOrder);
        }
        let key = (page.total, page.crc32);
        if *self.identity.get_or_insert(key) != key {
            return Err(StatusCode::Incomplete);
        }
        self.contents.extend_from_slice(page.data);
        if self.contents.len() != page.total as usize {
            return Ok(false);
        }
        if crc32(&self.contents) != page.crc32 {
            return Err(StatusCode::CrcMismatch);
        }
        DeviceManifest::decode(&self.contents).ok_or(StatusCode::InvalidPayload)?;
        Ok(true)
    }

    fn receive(
        &mut self,
        hdr: &FrameHeader<'_>,
        seq: u16,
        token: u32,
        limit: usize,
    ) -> Option<Result<bool, StatusCode>> {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            Ack::ID => {
                let ack = Ack::decode_body(&mut r)?;
                (ack.req_seq == seq && ack.req_type == QueryCaps::ID && !ack.status.is_ok())
                    .then_some(Err(ack.status))
            }
            CapsManifest::ID if hdr.seq == seq => {
                let Some(page) = CapsManifest::decode_body(&mut r) else {
                    return Some(Err(StatusCode::InvalidPayload));
                };
                (page.token == token).then(|| self.accept(page, limit))
            }
            _ => None,
        }
    }
}

impl<L: LiveLink> HostClient<L> {
    /// Fetch a validated manifest from the current Hello session. The timeout
    /// covers all pages together. A lost or busy page gets two retries.
    /// The original bytes can be forwarded to a browser without converting
    /// 64-bit fingerprints to floating point.
    pub fn query_caps(&mut self, timeout: Duration) -> Result<Vec<u8>, HostError<L::Error>> {
        let rejected = |status, offset| HostError::Rejected {
            status,
            msg: format!("native manifest at byte {offset}"),
        };
        let Some((info, hello_seq)) = self.device_info().zip(self.hello_seq).filter(|(info, _)| {
            info.proto_version == PROTOCOL_VERSION && info.caps.contains(Caps::NATIVE_MANIFEST)
        }) else {
            return Err(rejected(StatusCode::Unsupported, 0));
        };
        let limit = usize::from(info.max_frame).min(self.link().max_frame_bytes());
        let mut snapshot = Snapshot::default();
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        let deadline = Instant::now() + timeout;
        let page_timeout = (timeout / 3).min(Duration::from_millis(800));
        let mut retries = 0;
        while Instant::now() < deadline && retries < 3 {
            let offset = snapshot.contents.len() as u32;
            let seq = self.send(&QueryCaps {
                hello_seq,
                token,
                offset,
            })?;
            let until = deadline.min(Instant::now() + page_timeout);
            let mut reply = None;
            loop {
                self.poll_filtered(|hdr| {
                    if reply.is_none() {
                        reply = snapshot.receive(hdr, seq, token, limit);
                        if reply.is_some() {
                            return true;
                        }
                    }
                    hdr.msg_id == CapsManifest::ID
                })?;
                if reply.is_some() || Instant::now() >= until {
                    break;
                }
                std::thread::sleep(
                    self.poll_sleep()
                        .min(until.saturating_duration_since(Instant::now())),
                );
            }
            match reply {
                Some(Ok(true)) => return Ok(snapshot.contents),
                Some(Ok(false)) => retries = 0,
                Some(Err(StatusCode::Busy)) | None => retries += 1,
                Some(Err(status)) => return Err(rejected(status, offset)),
            }
        }
        Err(HostError::Timeout(format!(
            "waiting for native manifest at byte {}",
            snapshot.contents.len()
        )))
    }
}
