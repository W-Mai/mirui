//! Transmit helper and extensible custom-message handler trait for [`super::LiveHost`].

use mirui::app::{App, RendererFactory};
use mirui::surface::Surface;

use super::LivePollReport;
use crate::wire::{
    Ack, DEVICE_LAYOUT_NODE_BYTES, DeviceLayoutNode, FrameHeader, LayoutSnapshot, LiveLink, Log,
    MAX_LAYOUT_NODES_PER_FRAME, StatusCode, WireMessage, encode_layout_snapshot, encode_message,
};

/// Lightweight transmit façade passed to device domain services and custom handlers.
pub struct DeviceTx<'a, L: LiveLink + ?Sized> {
    link: &'a mut L,
    tx_buf: &'a mut [u8],
    page_limit: u16,
}

impl<'a, L: LiveLink + ?Sized> DeviceTx<'a, L> {
    pub(crate) fn new(link: &'a mut L, tx_buf: &'a mut [u8], page_limit: u16) -> Self {
        Self {
            link,
            tx_buf,
            page_limit,
        }
    }

    pub fn max_frame_bytes(&self) -> usize {
        self.link.max_frame_bytes()
    }

    /// Write a response in place, respecting both the negotiated and current
    /// transport limits. A busy link leaves the request safe to repeat.
    pub(super) fn send_encoded(
        &mut self,
        encode: impl FnOnce(&mut [u8]) -> Result<usize, StatusCode>,
    ) -> Result<(), StatusCode> {
        use crate::wire::LinkError;
        let capacity = usize::from(self.page_limit)
            .min(self.link.max_frame_bytes())
            .min(self.tx_buf.len());
        let frame = &mut self.tx_buf[..capacity];
        let n = encode(frame)?;
        self.link
            .send_frame(frame.get(..n).ok_or(StatusCode::TooLarge)?)
            .map_err(|error| match error {
                LinkError::FrameTooLarge => StatusCode::TooLarge,
                LinkError::Transport(_) | LinkError::IncompleteWrite => StatusCode::Busy,
            })
    }

    /// Encode and send any [`WireMessage`] over the active link.
    pub fn send<'m, M: WireMessage<'m>>(&mut self, seq: u16, msg: &M) {
        if let Some(n) = encode_message(seq, msg, self.tx_buf) {
            let _ = self.link.send_frame(&self.tx_buf[..n]);
        }
    }

    pub fn ack(&mut self, req_seq: u16, req_type: u8, status: StatusCode, arg: u32) {
        self.send(
            req_seq,
            &Ack {
                req_seq,
                req_type,
                status,
                arg,
            },
        );
    }

    pub fn log(&mut self, level: u8, msg: &str) {
        self.send(0, &Log { level, msg });
    }

    /// Send one complete snapshot in negotiated pages. Stop at the first lost
    /// page so the receiver can retry the snapshot from offset zero.
    pub fn send_layout_pages(
        &mut self,
        seq: u16,
        viewport_w: u16,
        viewport_h: u16,
        nodes: &[DeviceLayoutNode],
    ) -> Result<(), StatusCode> {
        let total = u16::try_from(nodes.len()).map_err(|_| StatusCode::TooLarge)?;
        let mut offset = 0;
        loop {
            self.send_encoded(|buf| {
                let count = (buf.len().saturating_sub(LayoutSnapshot::HEADER)
                    / DEVICE_LAYOUT_NODE_BYTES)
                    .min(MAX_LAYOUT_NODES_PER_FRAME);
                if count == 0 && !nodes.is_empty() {
                    return Err(StatusCode::TooLarge);
                }
                let end = (offset + count).min(nodes.len());
                let n = encode_layout_snapshot(
                    seq,
                    viewport_w,
                    viewport_h,
                    total,
                    offset as u16,
                    &nodes[offset..end],
                    buf,
                )
                .ok_or(StatusCode::TooLarge)?;
                offset = end;
                Ok(n)
            })?;
            if offset == nodes.len() {
                return Ok(());
            }
        }
    }
}

/// Extension hook allowing applications to handle custom protocol message IDs
/// (e.g. `0x40..=0x7F`) on [`super::LiveHost`] without forking `mirui-live`.
pub trait DeviceHandler<B: Surface, F: RendererFactory<B>, L: LiveLink> {
    /// Inspect `hdr` and return `true` if handled.
    fn handle(
        &mut self,
        app: &mut App<B, F>,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        report: &mut LivePollReport,
    ) -> bool;
}
