//! Stateful host protocol client built on generic [`WireMessage`] encoding.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use std::time::{Duration, Instant};

use super::events::{DeviceInfo, EventInbox, HostEvent, UploadStats};
use super::uploader;
use crate::wire::{
    Ack, ActiveChunkDigest, ActiveChunksPage, Caps, DEFAULT_MAX_CHUNK, DEFAULT_MAX_FRAME,
    DisplayChanged, FrameHeader, Hello, LinkError, LiveLink, Log, ModuleAbort, ModuleBegin,
    ModuleChunk, ModuleCommit, ModuleDeltaBegin, PROTOCOL_VERSION, PinModule, Ping, Pointer,
    PointerEventKind, QueryActiveChunks, QueryLayout, QueryModels, RenderStatus, ResetColorTokens,
    SelectPreview, SetColorToken, SetLocale, SetModelField, SetPlayback, SetPowerLevel, SetTheme,
    SetXray, StatusCode, TransferId, Welcome, WireMessage, WireReader, WireVal, XrayFrame,
    XrayState, crc32c, decode_header, encode_message,
};

/// Error returned by [`HostClient`] operations.
#[derive(Debug)]
pub enum HostError<E> {
    Transport(E),
    IncompleteWrite,
    FrameTooLarge,
    Timeout(String),
    Rejected { status: StatusCode, msg: String },
}

impl<E: fmt::Display> fmt::Display for HostError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => write!(f, "transport error: {e}"),
            Self::IncompleteWrite => write!(f, "incomplete frame write"),
            Self::FrameTooLarge => write!(f, "frame exceeds link MTU"),
            Self::Timeout(m) => write!(f, "timeout: {m}"),
            Self::Rejected { status, msg } => write!(f, "device rejected ({status:?}): {msg}"),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for HostError<E> {}

impl<E> From<LinkError<E>> for HostError<E> {
    fn from(e: LinkError<E>) -> Self {
        match e {
            LinkError::Transport(err) => Self::Transport(err),
            LinkError::IncompleteWrite => Self::IncompleteWrite,
            LinkError::FrameTooLarge => Self::FrameTooLarge,
        }
    }
}

/// Host client for driving any `mirui-live` device over any [`LiveLink`].
pub struct HostClient<L> {
    link: L,
    next_seq: u16,
    transfer: TransferId,
    negotiated_chunk: usize,
    negotiated_window: usize,
    device_info: Option<DeviceInfo>,
    pub(super) hello_seq: Option<u16>,
    inbox: EventInbox,
    rx_buf: Vec<u8>,
    tx_buf: Vec<u8>,
    poll_sleep: Duration,
    next_fb_token: u16,
    last_uploaded_mirx: Option<Vec<u8>>,
    cached_active_chunks: Option<(u32, u32, Vec<ActiveChunkDigest>)>,
    last_upload_stats: Option<UploadStats>,
}

impl<L: LiveLink> HostClient<L> {
    pub fn new(link: L) -> Self {
        let cap = link.max_frame_bytes().max(DEFAULT_MAX_FRAME);
        Self {
            link,
            next_seq: 1,
            transfer: TransferId::default(),
            negotiated_chunk: DEFAULT_MAX_CHUNK,
            negotiated_window: 1,
            device_info: None,
            hello_seq: None,
            inbox: EventInbox::new(),
            rx_buf: vec![0u8; cap],
            tx_buf: vec![0u8; cap],
            poll_sleep: Duration::from_millis(1),
            next_fb_token: 1,
            last_uploaded_mirx: None,
            cached_active_chunks: None,
            last_upload_stats: None,
        }
    }

    pub fn with_poll_sleep(mut self, sleep: Duration) -> Self {
        self.poll_sleep = sleep;
        self
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub fn link_mut(&mut self) -> &mut L {
        &mut self.link
    }

    pub fn device_info(&self) -> Option<&DeviceInfo> {
        self.device_info.as_ref()
    }

    /// Seed the host's local base `.mirx` cache (for example loaded from a local
    /// CLI disk cache matching `Welcome::active_mirx_len / active_mirx_crc32`).
    pub fn seed_base_mirx(&mut self, bytes: Vec<u8>) {
        self.last_uploaded_mirx = (!bytes.is_empty()).then_some(bytes);
    }

    /// Transfer statistics recorded for the most recent module upload.
    pub fn last_upload_stats(&self) -> Option<UploadStats> {
        self.last_upload_stats
    }

    pub(crate) fn set_last_upload_stats(&mut self, stats: UploadStats) {
        self.last_upload_stats = Some(stats);
    }

    pub(crate) fn matching_base_mirx(&self, active_len: u32, active_crc32: u32) -> Option<&[u8]> {
        let base = self.last_uploaded_mirx.as_deref()?;
        if base.len() as u32 == active_len && crc32c(base) == active_crc32 {
            Some(base)
        } else {
            None
        }
    }

    pub(crate) fn cached_active_chunks(
        &self,
        active_len: u32,
        active_crc32: u32,
    ) -> Option<&[ActiveChunkDigest]> {
        let (len, crc, chunks) = self.cached_active_chunks.as_ref()?;
        (*len == active_len && *crc == active_crc32).then_some(chunks.as_slice())
    }

    pub(crate) fn set_cached_active_chunks(
        &mut self,
        active_len: u32,
        active_crc32: u32,
        chunks: Vec<ActiveChunkDigest>,
    ) {
        self.cached_active_chunks = Some((active_len, active_crc32, chunks));
    }

    pub(crate) fn invalidate_base_cache(&mut self, clear_digest: bool) {
        self.last_uploaded_mirx = None;
        self.cached_active_chunks = None;
        if clear_digest && let Some(info) = self.device_info.as_mut() {
            info.active_mirx_len = 0;
            info.active_mirx_crc32 = 0;
        }
    }

    pub(crate) fn record_active_mirx(&mut self, bytes: Vec<u8>) {
        let len = bytes.len() as u32;
        let crc = crc32c(&bytes);
        self.last_uploaded_mirx = Some(bytes);
        self.cached_active_chunks = None;
        if let Some(info) = self.device_info.as_mut() {
            info.active_mirx_len = len;
            info.active_mirx_crc32 = crc;
        }
    }

    pub(crate) fn negotiated_chunk(&self) -> usize {
        self.negotiated_chunk
    }

    pub(crate) fn negotiated_window(&self) -> usize {
        self.negotiated_window
    }

    pub(crate) fn poll_sleep(&self) -> Duration {
        self.poll_sleep
    }

    pub(crate) fn next_fb_token(&mut self) -> u16 {
        let tok = self.next_fb_token;
        self.next_fb_token = self.next_fb_token.wrapping_add(1).max(1);
        tok
    }

    pub(crate) fn clear_acks(&mut self) {
        self.inbox.acks.clear();
    }

    pub(crate) fn take_event(&mut self, pred: impl Fn(&HostEvent) -> bool) -> Option<HostEvent> {
        let pos = self.inbox.events.iter().position(pred)?;
        self.inbox.events.remove(pos)
    }

    fn alloc_seq(&mut self) -> u16 {
        let s = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        if self.next_seq == 0 {
            self.next_seq = 1;
        }
        s
    }

    /// Encode and send any [`WireMessage`] (built-in or user-defined custom message).
    pub fn send<'m, M: WireMessage<'m>>(&mut self, msg: &M) -> Result<u16, HostError<L::Error>> {
        let seq = self.alloc_seq();
        let n = encode_message(seq, msg, &mut self.tx_buf).ok_or(HostError::FrameTooLarge)?;
        if M::ID == Hello::ID {
            self.hello_seq = None;
            self.device_info = None;
            self.negotiated_chunk = DEFAULT_MAX_CHUNK;
            self.negotiated_window = 1;
            self.inbox = EventInbox::new();
            self.transfer = TransferId::default();
        }
        self.link.send_frame(&self.tx_buf[..n])?;
        if M::ID == Hello::ID {
            self.hello_seq = Some(seq);
        } else if M::ID == ModuleBegin::ID
            && let Some((_, begin)) = crate::wire::decode_message::<ModuleBegin>(&self.tx_buf[..n])
        {
            self.transfer = begin.transfer;
            self.inbox.pending_commit = None;
        } else if M::ID == ModuleDeltaBegin::ID
            && let Some((_, begin)) =
                crate::wire::decode_message::<ModuleDeltaBegin>(&self.tx_buf[..n])
        {
            self.transfer = begin.transfer;
            self.inbox.pending_commit = None;
        } else if M::ID == ModuleCommit::ID
            && let Some((_, commit)) =
                crate::wire::decode_message::<ModuleCommit>(&self.tx_buf[..n])
        {
            self.inbox.pending_commit = Some((commit.transfer, seq));
            self.inbox
                .events
                .retain(|e| !matches!(e, HostEvent::ModuleStatus { .. }));
        } else if M::ID == QueryLayout::ID {
            self.inbox.begin_layout(seq);
        }
        Ok(seq)
    }

    /// Drain all pending frames from the transport into the event inbox.
    pub fn poll(&mut self) -> Result<(), HostError<L::Error>> {
        self.poll_filtered(|_| false)
    }

    pub(super) fn poll_filtered(
        &mut self,
        mut consumed: impl FnMut(&FrameHeader<'_>) -> bool,
    ) -> Result<(), HostError<L::Error>> {
        let mut rx_buf = core::mem::take(&mut self.rx_buf);
        let res = loop {
            match self.link.poll_frame(&mut rx_buf) {
                Ok(Some(frame)) => {
                    let Some(hdr) = decode_header(frame) else {
                        continue;
                    };
                    if hdr.msg_id == Welcome::ID
                        && (self.hello_seq != Some(hdr.seq) || self.device_info.is_some())
                    {
                        continue;
                    }
                    // A direct device diagnostic before the first handshake uses sequence zero.
                    let bootstrap = self.hello_seq.is_none() && hdr.seq == 0;
                    if (hdr.msg_id == RenderStatus::ID
                        || hdr.msg_id == DisplayChanged::ID
                        || (hdr.msg_id == Log::ID && !bootstrap))
                        && (self.hello_seq != Some(hdr.seq) || self.device_info.is_none())
                    {
                        continue;
                    }
                    if !consumed(&hdr)
                        && let Some(info) = self.inbox.ingest(hdr)
                    {
                        self.negotiated_chunk =
                            usize::from(info.max_chunk).clamp(32, DEFAULT_MAX_CHUNK);
                        self.negotiated_window = usize::from(info.window_size).clamp(1, 16);
                        self.transfer = TransferId {
                            session: info.session,
                            number: 0,
                        };
                        self.device_info = Some(info);
                    }
                }
                Ok(None) => break Ok(()),
                Err(err) => break Err(err.into()),
            }
        };
        self.rx_buf = rx_buf;
        res
    }

    pub fn pop_event(&mut self) -> Result<Option<HostEvent>, HostError<L::Error>> {
        self.poll()?;
        Ok(self.inbox.events.pop_front())
    }

    pub fn drain_events(&mut self, out: &mut Vec<HostEvent>) -> Result<(), HostError<L::Error>> {
        self.poll()?;
        out.extend(self.inbox.events.drain(..));
        Ok(())
    }

    pub fn wait_ack(
        &mut self,
        expected_seq: u16,
        expected_type: u8,
        timeout: Duration,
    ) -> Result<(StatusCode, u32), HostError<L::Error>> {
        let ack = self.wait_for_ack(expected_type, timeout, |seq| seq == expected_seq)?;
        Ok((ack.status, ack.arg))
    }

    pub(super) fn wait_for_ack(
        &mut self,
        expected_type: u8,
        timeout: Duration,
        matches: impl Fn(u16) -> bool,
    ) -> Result<Ack, HostError<L::Error>> {
        let deadline = Instant::now() + timeout;
        let transfer = match expected_type {
            ModuleBegin::ID | ModuleDeltaBegin::ID | ModuleChunk::ID | ModuleAbort::ID => {
                self.transfer
            }
            SelectPreview::ID => TransferId {
                session: self.transfer.session,
                number: 0,
            },
            _ => TransferId::default(),
        };
        loop {
            if let Some(pos) = self.inbox.acks.iter().position(|a| {
                a.req_type == expected_type && a.transfer == transfer && matches(a.req_seq)
            }) {
                let ack = self.inbox.acks.remove(pos).unwrap();
                return Ok(ack);
            }
            if Instant::now() >= deadline {
                return Err(HostError::Timeout(format!(
                    "waiting for ACK type={expected_type:#x}"
                )));
            }
            self.poll()?;
            if !self.poll_sleep.is_zero() {
                std::thread::sleep(self.poll_sleep);
            }
        }
    }

    /// Perform `Hello` / `Welcome` capability negotiation.
    pub fn hello(&mut self, timeout: Duration) -> Result<DeviceInfo, HostError<L::Error>> {
        self.hello_seq = None;
        self.device_info = None;
        self.link.send_sync_pulse()?;
        let max_frame = self.link.max_frame_bytes().min(usize::from(u16::MAX)) as u16;
        self.send(&Hello {
            proto_version: PROTOCOL_VERSION,
            max_frame,
            window_size: 8,
        })?;
        let deadline = Instant::now() + timeout;
        loop {
            self.poll()?;
            if let Some(HostEvent::Welcome(info)) =
                self.take_event(|e| matches!(e, HostEvent::Welcome(_)))
            {
                if info.proto_version != PROTOCOL_VERSION {
                    self.device_info = None;
                    self.hello_seq = None;
                    return Err(HostError::Rejected {
                        status: StatusCode::Unsupported,
                        msg: format!(
                            "protocol version mismatch: device speaks v{}, host expects v{} (rebuild and flash device firmware)",
                            info.proto_version, PROTOCOL_VERSION
                        ),
                    });
                }
                if info.session == 0 {
                    self.device_info = None;
                    self.hello_seq = None;
                    return Err(HostError::Rejected {
                        status: StatusCode::Unsupported,
                        msg: "incompatible handshake".into(),
                    });
                }
                return Ok(info);
            }
            if Instant::now() >= deadline {
                self.hello_seq = None;
                return Err(HostError::Timeout(String::from("waiting for Welcome")));
            }
            if !self.poll_sleep.is_zero() {
                std::thread::sleep(self.poll_sleep);
            }
        }
    }

    /// Identity for the next manually streamed upload. Sending a Begin
    /// advances the number. A new Hello starts a separate session.
    pub fn next_transfer_id(&self) -> Option<TransferId> {
        Some(TransferId {
            session: self.device_info.as_ref()?.session,
            number: self.transfer.number.checked_add(1)?,
        })
    }

    pub fn upload_module(
        &mut self,
        token: &str,
        bytes: &[u8],
        preview_idx: u16,
        dark: bool,
        theme: &str,
    ) -> Result<HostEvent, HostError<L::Error>> {
        uploader::upload_module(self, token, bytes, preview_idx, dark, theme, true)
    }

    /// Force a full `ModuleBegin` upload without attempting differential transfer.
    pub fn upload_module_full(
        &mut self,
        token: &str,
        bytes: &[u8],
        preview_idx: u16,
        dark: bool,
        theme: &str,
    ) -> Result<HostEvent, HostError<L::Error>> {
        uploader::upload_module(self, token, bytes, preview_idx, dark, theme, false)
    }

    /// Query the device's resident `.mirx` chunk digest table for cross-session
    /// Stage A differential uploads.
    pub fn query_active_chunks(
        &mut self,
        timeout: Duration,
    ) -> Result<Vec<ActiveChunkDigest>, HostError<L::Error>> {
        let Some(info) = self.device_info().cloned() else {
            return Err(HostError::Rejected {
                status: StatusCode::Unsupported,
                msg: String::from("Hello required before querying active chunks"),
            });
        };
        if !info.caps.contains(Caps::DELTA_TRANSFER) {
            return Err(HostError::Rejected {
                status: StatusCode::Unsupported,
                msg: String::from("device does not advertise DELTA_TRANSFER"),
            });
        }
        let deadline = Instant::now() + timeout;
        let page_timeout = (timeout / 3).min(Duration::from_millis(600));
        let mut out: Vec<ActiveChunkDigest> = Vec::new();
        let mut expected_identity: Option<(u32, u32, u16)> = None;
        let mut retries = 0u8;

        struct ActiveChunksReply {
            base_len: u32,
            base_crc32: u32,
            total_chunks: u16,
            items: Vec<ActiveChunkDigest>,
        }
        while Instant::now() < deadline && retries < 3 {
            let start_index = out.len() as u16;
            let seq = self.send(&QueryActiveChunks { start_index })?;
            let until = deadline.min(Instant::now() + page_timeout);
            let mut reply: Option<Result<ActiveChunksReply, StatusCode>> = None;
            loop {
                self.poll_filtered(|hdr| {
                    if reply.is_none() {
                        let mut r = WireReader::new(hdr.body);
                        match hdr.msg_id {
                            Ack::ID => {
                                if let Some(ack) = Ack::decode_body(&mut r)
                                    && ack.req_seq == seq
                                    && ack.req_type == QueryActiveChunks::ID
                                    && !ack.status.is_ok()
                                {
                                    reply = Some(Err(ack.status));
                                    return true;
                                }
                            }
                            ActiveChunksPage::ID if hdr.seq == seq => {
                                reply = Some(match ActiveChunksPage::decode_body(&mut r) {
                                    Some(page) if page.start_index == start_index => {
                                        Ok(ActiveChunksReply {
                                            base_len: page.base_len,
                                            base_crc32: page.base_crc32,
                                            total_chunks: page.total_chunks,
                                            items: page.chunks.iter().collect(),
                                        })
                                    }
                                    Some(_) => Err(StatusCode::OutOfOrder),
                                    None => Err(StatusCode::InvalidPayload),
                                });
                                return true;
                            }
                            _ => {}
                        }
                    }
                    hdr.msg_id == ActiveChunksPage::ID
                })?;
                if reply.is_some() || Instant::now() >= until {
                    break;
                }
                if !self.poll_sleep.is_zero() {
                    std::thread::sleep(
                        self.poll_sleep
                            .min(until.saturating_duration_since(Instant::now())),
                    );
                }
            }
            match reply {
                Some(Ok(ActiveChunksReply {
                    base_len,
                    base_crc32,
                    total_chunks,
                    items: page_items,
                })) => {
                    let id = (base_len, base_crc32, total_chunks);
                    if *expected_identity.get_or_insert(id) != id {
                        return Err(HostError::Rejected {
                            status: StatusCode::BaseMismatch,
                            msg: String::from("resident module changed during chunk digest query"),
                        });
                    }
                    if total_chunks == 0 {
                        self.set_cached_active_chunks(base_len, base_crc32, Vec::new());
                        return Ok(Vec::new());
                    }
                    if page_items.is_empty() {
                        return Err(HostError::Rejected {
                            status: StatusCode::InvalidPayload,
                            msg: String::from("empty ActiveChunksPage before total reached"),
                        });
                    }
                    out.extend(page_items);
                    retries = 0;
                    if out.len() >= usize::from(total_chunks) {
                        out.truncate(usize::from(total_chunks));
                        self.set_cached_active_chunks(base_len, base_crc32, out.clone());
                        if let Some(dev) = self.device_info.as_mut() {
                            dev.active_mirx_len = base_len;
                            dev.active_mirx_crc32 = base_crc32;
                        }
                        return Ok(out);
                    }
                }
                Some(Err(StatusCode::Busy)) | None => retries += 1,
                Some(Err(status)) => {
                    return Err(HostError::Rejected {
                        status,
                        msg: format!("QueryActiveChunks rejected at index {start_index}"),
                    });
                }
            }
        }
        Err(HostError::Timeout(String::from(
            "waiting for ActiveChunksPage",
        )))
    }

    pub fn ping(&mut self, timestamp_ms: u32) -> Result<u16, HostError<L::Error>> {
        self.send(&Ping { timestamp_ms })
    }

    pub fn abort_module(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send(&ModuleAbort {
            transfer: self.transfer,
        })
    }

    pub fn select_preview(&mut self, index: u16) -> Result<u16, HostError<L::Error>> {
        self.send(&SelectPreview {
            session: self.transfer.session,
            index,
        })
    }

    pub fn set_theme(&mut self, dark: bool, theme: &str) -> Result<u16, HostError<L::Error>> {
        self.send(&SetTheme { dark, theme })
    }

    pub fn set_color_token(
        &mut self,
        name: &str,
        rgba: [u8; 4],
    ) -> Result<u16, HostError<L::Error>> {
        self.send(&SetColorToken { name, rgba })
    }

    pub fn reset_color_tokens(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send(&ResetColorTokens)
    }

    pub fn set_locale(&mut self, tag: &str) -> Result<u16, HostError<L::Error>> {
        self.send(&SetLocale { tag })
    }

    pub fn set_xray(&mut self, state: &XrayState) -> Result<u16, HostError<L::Error>> {
        self.send(&SetXray(XrayFrame::from_state(state)))
    }

    pub fn send_pointer(
        &mut self,
        kind: PointerEventKind,
        x: i16,
        y: i16,
    ) -> Result<u16, HostError<L::Error>> {
        self.send(&Pointer { kind, x, y })
    }

    pub fn set_model_field(
        &mut self,
        slot: u32,
        field_idx: u16,
        value: WireVal<'_>,
    ) -> Result<u16, HostError<L::Error>> {
        self.send(&SetModelField {
            slot,
            field_idx,
            value,
        })
    }

    pub fn set_playback(
        &mut self,
        paused: bool,
        time_scale: f32,
    ) -> Result<u16, HostError<L::Error>> {
        let time_scale_x100 = (time_scale.clamp(0.0, 4.0) * 100.0).round() as u16;
        self.send(&SetPlayback {
            paused,
            time_scale_x100,
        })
    }

    pub fn set_power_level(&mut self, level: u8) -> Result<u16, HostError<L::Error>> {
        self.send(&SetPowerLevel { level })
    }

    pub fn pin_module(&mut self, pin: bool) -> Result<u16, HostError<L::Error>> {
        self.send(&PinModule { pin })
    }

    pub fn pin_module_wait(
        &mut self,
        pin: bool,
        timeout: Duration,
    ) -> Result<(StatusCode, u32), HostError<L::Error>> {
        let seq = self.pin_module(pin)?;
        self.wait_ack(seq, PinModule::ID, timeout)
    }

    pub fn query_layout(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send(&QueryLayout)
    }

    pub fn query_models(&mut self) -> Result<u16, HostError<L::Error>> {
        self.send(&QueryModels)
    }
}
